//! The desktop's own surfaces (aio's `notify()`, `ui.tray`): notifications and
//! a tray menu, both drawn by the runtime's main process, and what their
//! clicks ask of the app. A click lands in the app's views through
//! [`use_asks`], so a tray item runs where every button runs (cells,
//! signals, the router) and a route goes through the app's own router.
use aio::serde_json::{Value, json};
use std::io;
use tokio::sync::broadcast;

pub use crate::login::{start_at_login, starts_at_login};

/// A desktop notification. A click brings the window forward (also from
/// the tray) and goes to `route`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// A later notice with the same tag replaces this one.
    pub tag: Option<String>,
    pub silent: bool,
    pub route: Option<String>,
}

/// Show `n`, with the app's icon. The runtime needs no permission for it
/// (the page's own `Notification` is refused: one door). Never silent: a
/// blank title or no window is an error here, and a desktop that shows no
/// notifications is said once in the app's log. In the test world
/// (`aio::paths::in_sandbox`) nothing is shown and it is `Ok`: a test has
/// no window, and the app's code needs no guard.
pub async fn notify(n: &Notice) -> io::Result<()> {
    notify_in(n, aio::paths::in_sandbox()).await
}

/// [`notify`], in the test world (`test`) or not.
async fn notify_in(n: &Notice, test: bool) -> io::Result<()> {
    let line = notice_line(n)?;
    if test {
        return Ok(());
    }
    match crate::send_runtime(line).await {
        true => Ok(()),
        false => Err(io::Error::new(io::ErrorKind::NotConnected, format!("no window to show \"{}\"", n.title))),
    }
}

/// The control line asking the runtime for `n`.
fn notice_line(n: &Notice) -> io::Result<String> {
    if n.title.trim().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a notification needs a non-empty title"));
    }
    Ok(json!({ "t": "notify", "title": n.title, "body": n.body, "tag": n.tag, "silent": n.silent, "route": n.route })
        .to_string())
}

/// The tray icon (the window's icon) and its menu. The menu ends with
/// Show, Hide and Quit; a click on the icon shows or hides the window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tray {
    /// Unset: the window's title.
    pub tooltip: Option<&'static str>,
    /// Closing the window hides it to the tray; Quit (or the app stopping)
    /// still closes it. A desktop with no tray minimizes it instead.
    pub close_to_tray: bool,
    pub menu: &'static [Item],
}

/// A tray menu item: `run` in the app's views, then the window forward and
/// `route`, as a click on a notice. No label: a separator.
#[derive(Clone, Copy, Debug, Default)]
pub struct Item {
    pub label: &'static str,
    pub run: Option<fn()>,
    pub route: Option<&'static str>,
}

impl Item {
    pub const SEPARATOR: Item = Item { label: "", run: None, route: None };

    pub const fn run(label: &'static str, run: fn()) -> Self {
        Item { label, run: Some(run), route: None }
    }

    pub const fn go(label: &'static str, route: &'static str) -> Self {
        Item { label, run: None, route: Some(route) }
    }
}

/// The tray's text when the pointer rests on it, from now on. In the test
/// world it is only kept ([`icon_state`]), as an [`icon`] is.
pub fn tooltip(text: &str) {
    lock(&STATE).tooltip = Some(text.into());
    tell_tray(json!({ "t": "tooltip", "text": text }).to_string());
}

/// A tray or icon line to the runtime; in the test world, to no one.
fn tell_tray(line: String) {
    if !aio::paths::in_sandbox() {
        crate::tell_runtime(line);
    }
}

/// Which icon [`icon`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// The window's and its taskbar entry's.
    Window,
    /// The tray's (a declared `Window::tray`).
    Tray,
}

/// At most this many frames in an animation, and bytes in each.
pub const ICON_FRAMES: usize = 64;
pub const ICON_BYTES: usize = 512 * 1024;
/// The fastest animation: tray panels lag above it.
pub const ICON_FPS: u8 = 12;

/// `which` icon from now on (aio's `appIcon`): one PNG, or PNG frames looped
/// at `fps` (at most [`ICON_FPS`]) by the runtime, so a frame costs no
/// message; none: the app's own icon again. Kept, so a window that opens
/// later shows it too. A bad image is refused here, where it is passed.
pub fn icon(which: Icon, frames: &[&[u8]], fps: u8) -> io::Result<()> {
    let line = icon_line(which, frames, fps)?;
    let mut kept = lock(&ICONS);
    kept.retain(|(w, _)| *w != which);
    kept.push((which, line.clone()));
    let mut state = lock(&STATE);
    let now = match frames.len() {
        0 => Showing::Own,
        1 => Showing::Still,
        n => Showing::Animated { frames: n, fps: fps.clamp(1, ICON_FPS) },
    };
    *match which {
        Icon::Window => &mut state.window,
        Icon::Tray => &mut state.tray,
    } = now;
    tell_tray(line);
    Ok(())
}

/// What an icon shows ([`IconState`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Showing {
    /// The app's own icon.
    #[default]
    Own,
    /// One image [`icon`] gave.
    Still,
    /// Frames, looped.
    Animated { frames: usize, fps: u8 },
}

/// What the app's icons and its tray's tooltip are now (aio's
/// `iconState()`); `tooltip`: none set since the start (the tray's own).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IconState {
    pub window: Showing,
    pub tray: Showing,
    pub tooltip: Option<String>,
}

/// The icons and the tooltip as [`icon`] and [`tooltip`] set them.
pub fn icon_state() -> IconState {
    lock(&STATE).clone()
}

static STATE: std::sync::Mutex<IconState> =
    std::sync::Mutex::new(IconState { window: Showing::Own, tray: Showing::Own, tooltip: None });

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The icons set so far, as their control lines.
static ICONS: std::sync::Mutex<Vec<(Icon, String)>> = std::sync::Mutex::new(Vec::new());

/// The icons and the tray's tooltip set so far, as their control lines:
/// said again to a runtime that connects later.
pub(crate) fn look_lines() -> Vec<String> {
    let tip = lock(&STATE).tooltip.clone().map(|t| json!({ "t": "tooltip", "text": t }).to_string());
    lock(&ICONS).iter().map(|(_, l)| l.clone()).chain(tip).collect()
}

/// The global shortcuts held, as their control lines: taken again by a
/// runtime that connects later.
pub(crate) fn shortcut_lines() -> Vec<String> {
    lock(&SHORTCUTS).iter().map(|(.., l)| l.clone()).collect()
}

/// What a cell's call told the people using the app (`cx.tell`), as this
/// desktop shows it.
#[derive(Debug, PartialEq)]
pub enum Shown {
    Notice(Notice),
    /// Each icon to change and its frames, at the fps; the tray's tooltip.
    Icons(Vec<(Icon, Vec<Vec<u8>>)>, u8, Option<String>),
}

/// `t` as this desktop shows it: an icon's frames decoded, or read from
/// the app's built-in files.
pub fn shown(t: &aio::tell::Tell) -> io::Result<Shown> {
    use aio::tell::Tell;
    Ok(match t {
        Tell::Notify { title, body, tag, silent, route } => Shown::Notice(Notice {
            title: title.clone(),
            body: body.clone(),
            tag: tag.clone(),
            silent: *silent,
            route: route.clone(),
        }),
        Tell::Icon { window, tray, tooltip, fps } => {
            let assets = crate::instance::ASSETS.get().copied().unwrap_or_default();
            let decode = |frames: &Vec<String>| frames.iter().map(|f| frame(f, assets)).collect::<io::Result<Vec<_>>>();
            let mut icons = vec![];
            for (which, frames) in [(Icon::Window, window), (Icon::Tray, tray)] {
                if let Some(f) = frames {
                    icons.push((which, decode(f)?));
                }
            }
            Shown::Icons(icons, *fps, tooltip.clone())
        }
    })
}

/// One icon frame's PNG bytes: base64, a `data:` URL, or an app URL path
/// (`"/icons/busy.png"`) of `assets` (`[build] assets`, aio's app URL).
fn frame(f: &str, assets: &[(&str, &[u8])]) -> io::Result<Vec<u8>> {
    use base64::Engine;
    let bad = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
    match f.strip_prefix('/') {
        Some(_) => assets
            .iter()
            .find(|(p, _)| *p == f)
            .map(|(_, b)| b.to_vec())
            .ok_or_else(|| bad(format!("icon {f}: no such file in [build] assets"))),
        None => base64::engine::general_purpose::STANDARD
            .decode(f.trim_start_matches("data:image/png;base64,"))
            .map_err(|e| bad(e.to_string())),
    }
}

/// Show `t` here (how `run` shows what cells tell): a notice through the
/// runtime, on `rt`; icons and the tooltip at once. What can't be shown is
/// said in the log.
pub fn show(rt: &tokio::runtime::Handle, t: &aio::tell::Tell) {
    match shown(t) {
        Ok(Shown::Notice(n)) => {
            _ = rt.spawn(aio::task(async move {
                if let Err(e) = notify(&n).await {
                    eprintln!("WARN  [aio-shell] notify: {e}");
                }
            }))
        }
        Ok(Shown::Icons(icons, fps, tip)) => {
            for (which, frames) in icons {
                let frames: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
                if let Err(e) = icon(which, &frames, fps) {
                    eprintln!("WARN  [aio-shell] icon: {e}");
                }
            }
            if let Some(t) = tip {
                tooltip(&t);
            }
        }
        Err(e) => eprintln!("WARN  [aio-shell] icon: {e}"),
    }
}

/// The control line for [`icon`]: each frame a PNG `data:` URL.
fn icon_line(which: Icon, frames: &[&[u8]], fps: u8) -> io::Result<String> {
    let bad = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
    if frames.len() > ICON_FRAMES {
        return Err(bad(format!("an icon of {} frames: at most {ICON_FRAMES}", frames.len())));
    }
    for (i, f) in frames.iter().enumerate() {
        if crate::place::icon_size(f).is_none() {
            return Err(bad(format!("icon frame {i} is not a PNG")));
        }
        if f.len() > ICON_BYTES {
            return Err(bad(format!("icon frame {i} is {} KB: at most {} KB", f.len() >> 10, ICON_BYTES >> 10)));
        }
    }
    let urls: Vec<String> = frames.iter().map(|f| aio::ui::data_url("image/png", f)).collect();
    let target = match which {
        Icon::Window => "window",
        Icon::Tray => "tray",
    };
    Ok(json!({ "t": "icon", "target": target, "frames": urls, "fps": fps.clamp(1, ICON_FPS) }).to_string())
}

/// The tray as the runtime reads it (`tray.json`): labels and indices; the
/// functions stay here.
pub(crate) fn tray_json(t: Option<&Tray>, title: &str) -> String {
    let Some(t) = t else { return "null".into() };
    let menu: Vec<Value> = (t.menu.iter().enumerate())
        .map(|(i, it)| match it.label {
            "" => json!("-"),
            l => json!({ "label": l, "i": i, "show": it.route.is_some() }),
        })
        .collect();
    json!({ "tooltip": t.tooltip.unwrap_or(title), "closeToTray": t.close_to_tray, "menu": menu }).to_string()
}

/// An OS-wide shortcut (Electron's `globalShortcut`): `keys`, an Electron
/// accelerator (`"Super+Space"`, `"CommandOrControl+Shift+K"`, `"Alt+F1"`),
/// runs `run` in the app's views ([`use_asks`]) wherever the focus is, the
/// window hidden or not; `None` lets the keys go. An error when the desktop
/// keeps them (it or another app holds them; a Wayland desktop with no
/// GlobalShortcuts portal), they are no accelerator, or there is no window.
/// Kept for a window that opens later. In the test world it is only kept: no
/// desktop's keys are taken.
pub async fn global_shortcut(keys: &str, run: Option<fn()>) -> io::Result<()> {
    let id = crate::guest::next_id();
    let line = json!({ "t": "shortcut", "id": id, "keys": keys, "on": run.is_some() }).to_string();
    if !aio::paths::in_sandbox() {
        crate::guest::asked(id, line.clone(), "global shortcut refused", "no window to take a global shortcut").await?;
    }
    let mut all = lock(&SHORTCUTS);
    all.retain(|(k, ..)| k != keys);
    if let Some(f) = run {
        all.push((keys.into(), f, line));
    }
    Ok(())
}

/// A global shortcut held: its keys, what it runs, its control line.
type Shortcut = (String, fn(), String);
static SHORTCUTS: std::sync::Mutex<Vec<Shortcut>> = std::sync::Mutex::new(Vec::new());

/// What a click asks of the app.
#[derive(Clone, Debug)]
pub enum Ask {
    Run(fn()),
    Go(String),
}

/// The asks in the runtime's `m`: a clicked notice (`{"t":"clicked"}`), a
/// tray item (`{"t":"tray","i":0}`) or a global shortcut pressed
/// (`{"t":"shortcut","keys":"Super+Space"}`).
pub(crate) fn asks(m: &Value, tray: Option<&Tray>) -> Vec<Ask> {
    let go = |r: Option<&str>| r.filter(|r| !r.is_empty()).map(|r| Ask::Go(r.into()));
    match m["t"].as_str() {
        Some("clicked") => go(m["route"].as_str()).into_iter().collect(),
        Some("tray") => {
            let it = m["i"].as_u64().and_then(|i| tray?.menu.get(usize::try_from(i).ok()?));
            it.filter(|it| !it.label.is_empty())
                .map(|it| it.run.map(Ask::Run).into_iter().chain(go(it.route)).collect())
                .unwrap_or_default()
        }
        Some("shortcut") => {
            let all = lock(&SHORTCUTS);
            all.iter().filter(|(k, ..)| m["keys"] == k.as_str()).map(|(_, f, _)| Ask::Run(*f)).collect()
        }
        _ => vec![],
    }
}

pub(crate) fn channel() -> &'static broadcast::Sender<Ask> {
    static TX: std::sync::OnceLock<broadcast::Sender<Ask>> = std::sync::OnceLock::new();
    TX.get_or_init(|| broadcast::channel(16).0)
}

/// Hand `a` to the views; said when none takes it.
pub(crate) fn deliver(a: Ask) {
    if let Err(e) = channel().send(a) {
        eprintln!(
            "WARN  [aio] a click asked {:?}, but no view takes it: call aio_shell::desktop::use_asks in the root",
            e.0
        );
    }
}

/// Take the clicks' asks while this component lives (the app's root):
/// items run here, routes go through `go` (the app's `router!` `go`).
pub fn use_asks(go: fn(&str) -> bool) {
    aio::ui::prelude::once(|| {
        let mut rx = channel().subscribe();
        aio::ui::prelude::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(Ask::Run(f)) => f(),
                    Ok(Ask::Go(r)) => _ = go(&r),
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that set or read the process-wide icons and tooltip take turns
    /// and start from a clean look, so one test's tooltip is not another's.
    static LOOK_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn clean_look() -> std::sync::MutexGuard<'static, ()> {
        let g = LOOK_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        lock(&ICONS).clear();
        *lock(&STATE) = IconState::default();
        g
    }

    #[test]
    fn a_notice_is_one_line_and_a_blank_title_is_refused_where_it_is_written() {
        // aio tests/notify.test.ts: the effect's shape, "non-empty".
        let n = Notice {
            title: "Done".into(),
            body: "3 files".into(),
            route: Some("/exports".into()),
            ..Default::default()
        };
        assert_eq!(
            notice_line(&n).unwrap(),
            r#"{"body":"3 files","route":"/exports","silent":false,"t":"notify","tag":null,"title":"Done"}"#
        );
        let e = notice_line(&Notice { title: "  ".into(), ..Default::default() }).unwrap_err();
        assert_eq!((e.kind(), e.to_string().contains("non-empty")), (io::ErrorKind::InvalidInput, true));
    }

    /// A test has no window and no tray: a notice is not an error there, a
    /// tooltip and an icon are only kept, and nothing waits for a runtime.
    #[tokio::test]
    async fn the_test_world_shows_nothing_and_fails_nothing() {
        let n = Notice { title: "Done".into(), ..Default::default() };
        // No window stands in while it runs (as below), so nothing else tells the runtime.
        let _turn = crate::WINDOW_TURN.lock().await;
        let _world = aio::paths::sandbox().unwrap();
        let told = || crate::TOLD.lock().unwrap().len();
        let before = told();
        notify_in(&n, true).await.unwrap();
        let blank = notify_in(&Notice { title: " ".into(), ..Default::default() }, true).await;
        assert_eq!(blank.unwrap_err().kind(), io::ErrorKind::InvalidInput, "still checked");
        let _look = clean_look();
        tooltip("3 jobs");
        icon(Icon::Tray, &[], 1).unwrap();
        assert_eq!(icon_state().tooltip.as_deref(), Some("3 jobs"));
        assert_eq!(told(), before);
    }

    #[test]
    fn what_a_cell_tells_is_shown_as_a_notice_or_an_icon() {
        use aio::tell::Tell;
        let n = shown(&Tell::notify("Done", "3 files")).unwrap();
        assert_eq!(n, Shown::Notice(Notice { title: "Done".into(), body: "3 files".into(), ..Default::default() }));
        let png = base64_of(b"\x89PNG");
        // aio's appIcon(): the window, the tray and the tooltip in one; what
        // is left out stays as it is.
        let frames = vec![png.clone(), format!("data:image/png;base64,{png}")];
        let t = Tell::Icon { window: Some(vec![]), tray: Some(frames), tooltip: Some("Syncing".into()), fps: 4 };
        let both = vec![(Icon::Window, vec![]), (Icon::Tray, vec![b"\x89PNG".to_vec(); 2])];
        assert_eq!(shown(&t).unwrap(), Shown::Icons(both, 4, Some("Syncing".into())));
        let tip = Tell::Icon { window: None, tray: None, tooltip: Some("Idle".into()), fps: 1 };
        assert_eq!(shown(&tip).unwrap(), Shown::Icons(vec![], 1, Some("Idle".into())));
        let bad = Tell::Icon { window: Some(vec!["not base64!".into()]), tray: None, tooltip: None, fps: 1 };
        assert_eq!(shown(&bad).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn an_icon_frame_may_be_an_app_url_of_its_assets() {
        // aio's appIcon("/icons/busy.png"): the app's own file, by its URL path.
        let assets: &[(&str, &[u8])] = &[("/icons/busy.png", b"\x89PNG busy")];
        assert_eq!(frame("/icons/busy.png", assets).unwrap(), b"\x89PNG busy");
        let e = frame("/icons/gone.png", assets).unwrap_err();
        assert_eq!(
            (e.kind(), e.to_string()),
            (io::ErrorKind::InvalidInput, "icon /icons/gone.png: no such file in [build] assets".into())
        );
        assert_eq!(frame(&base64_of(b"\x89PNG"), assets).unwrap(), b"\x89PNG");
    }

    #[test]
    fn an_icon_is_png_frames_within_the_caps_and_is_kept_for_a_later_window() {
        // aio tests/app-icon.test.ts: the caps, refused where passed; fps clamped.
        let _look = clean_look();
        let png = |w: u32| {
            let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            p.extend(w.to_be_bytes());
            p.extend(w.to_be_bytes());
            p
        };
        let (a, b) = (png(16), png(32));
        let v: Value = aio::serde_json::from_str(&icon_line(Icon::Tray, &[&a, &b], 30).unwrap()).unwrap();
        assert_eq!((v["t"].as_str(), v["target"].as_str(), v["fps"].as_u64()), (Some("icon"), Some("tray"), Some(12)));
        assert!(v["frames"][1].as_str().unwrap().starts_with("data:image/png;base64,iVBORw0KGgo"));
        let back: Value = aio::serde_json::from_str(&icon_line(Icon::Window, &[], 0).unwrap()).unwrap();
        assert_eq!(
            (back["frames"].as_array().map(Vec::len), back["fps"].as_u64()),
            (Some(0), Some(1)),
            "none: the app's own"
        );
        assert!(icon_line(Icon::Window, &[b"GIF89a"], 8).unwrap_err().to_string().contains("not a PNG"));
        let many: Vec<&[u8]> = vec![&a; ICON_FRAMES + 1];
        assert!(icon_line(Icon::Tray, &many, 8).unwrap_err().to_string().contains("at most 64"));
        let big = [a.clone(), vec![0; ICON_BYTES]].concat();
        assert!(icon_line(Icon::Tray, &[&big], 8).unwrap_err().to_string().contains("at most 512 KB"));
        // The newest of each kind is kept, to say again.
        icon(Icon::Tray, &[&a], 8).unwrap();
        icon(Icon::Tray, &[&b], 8).unwrap();
        icon(Icon::Window, &[&a], 8).unwrap();
        let kept = look_lines();
        assert_eq!(kept.len(), 2);
        assert!(kept[0].contains(r#""target":"tray""#) && kept[0].contains(&base64_of(&b)));
        // aio's iconState(): what each shows, and the tooltip.
        icon(Icon::Tray, &[&a, &b], 30).unwrap();
        tooltip("Syncing");
        let s = icon_state();
        assert_eq!((s.window, s.tray), (Showing::Still, Showing::Animated { frames: 2, fps: 12 }));
        assert_eq!(s.tooltip.as_deref(), Some("Syncing"));
        // A tooltip set before the window connected is said to it too.
        assert_eq!(look_lines().last().map(String::as_str), Some(r#"{"t":"tooltip","text":"Syncing"}"#));
        icon(Icon::Window, &[], 1).unwrap();
        assert_eq!(icon_state().window, Showing::Own, "none: the app's own again");
    }

    fn base64_of(b: &[u8]) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(b)
    }

    #[tokio::test]
    async fn without_a_window_a_notice_is_an_error_never_silence() {
        // No window while it runs (a test that stands in for one takes the turn).
        let _turn = crate::WINDOW_TURN.lock().await;
        let e = notify_in(&Notice { title: "x".into(), ..Default::default() }, false).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotConnected);
    }

    fn pause() {}
    static MENU: [Item; 3] = [Item::run("Pause", pause), Item::SEPARATOR, Item::go("Library", "/lib")];

    #[test]
    fn the_runtime_gets_labels_and_indices_and_the_title_as_tooltip() {
        // aio tests/electron-tray.test.ts: the menu, closeToTray, no tray at all.
        let t = Tray { close_to_tray: true, menu: &MENU, ..Default::default() };
        let v: Value = aio::serde_json::from_str(&tray_json(Some(&t), "Player")).unwrap();
        assert_eq!(
            v,
            json!({ "tooltip": "Player", "closeToTray": true, "menu": [
                { "label": "Pause", "i": 0, "show": false }, "-", { "label": "Library", "i": 2, "show": true } ] })
        );
        assert!(tray_json(Some(&Tray { tooltip: Some("Hi"), ..t }), "P").contains(r#""tooltip":"Hi""#));
        // One the app set before the tray was made is the tray's first.
        let js = include_str!("main.js");
        assert!(
            js.contains("if (m.t === 'tooltip') return tooltip(m.text)")
                && js.contains("tray.setToolTip(tip ?? TRAY.tooltip)")
        );
        assert_eq!(tray_json(None, "P"), "null");
    }

    /// The asks, readable: `run pause`, `go /lib`.
    fn said(a: Vec<Ask>) -> Vec<String> {
        let name = |f| if std::ptr::fn_addr_eq(f, pause as fn()) { "run pause".into() } else { "run ?".into() };
        a.into_iter()
            .map(|a| match a {
                Ask::Run(f) => name(f),
                Ask::Go(r) => format!("go {r}"),
            })
            .collect()
    }

    #[test]
    fn a_click_runs_its_item_or_goes_to_its_route_and_junk_asks_nothing() {
        // aio tests/desktop-notify-client.test.ts: a method is dispatched, a route navigates, junk is ignored.
        let t = Tray { menu: &MENU, ..Default::default() };
        let a = |m| said(asks(&m, Some(&t)));
        assert_eq!(a(json!({ "t": "tray", "i": 0 })), ["run pause"]);
        assert_eq!(a(json!({ "t": "tray", "i": 2 })), ["go /lib"]);
        assert_eq!(a(json!({ "t": "clicked", "route": "/exports" })), ["go /exports"]);
        for junk in [json!({ "t": "tray", "i": 1 }), json!({ "t": "tray", "i": 9 }), json!({ "t": "tray", "i": "0" })] {
            assert!(a(junk).is_empty());
        }
        assert!(a(json!({ "t": "clicked" })).is_empty(), "a notice with no route only comes forward");
        assert!(a(json!({ "t": "clicked", "route": "" })).is_empty());
        assert!(asks(&json!({ "t": "tray", "i": 0 }), None).is_empty(), "no tray, no items");
        static BOTH: [Item; 1] = [Item { label: "Both", run: Some(pause), route: Some("/b") }];
        let t = Tray { menu: &BOTH, ..Default::default() };
        assert_eq!(said(asks(&json!({ "t": "tray", "i": 0 }), Some(&t))), ["run pause", "go /b"]);
    }

    #[test]
    fn a_global_shortcut_pressed_runs_what_it_was_given_and_others_run_nothing() {
        lock(&SHORTCUTS).push(("Super+Space".into(), pause, "{}".into()));
        let a = |keys: &str| said(asks(&json!({ "t": "shortcut", "keys": keys }), None));
        assert_eq!(a("Super+Space"), ["run pause"]);
        assert!(a("Alt+F7").is_empty() && a("").is_empty());
        assert_eq!(shortcut_lines(), ["{}"], "taken again by a runtime that connects later");
        lock(&SHORTCUTS).clear();
    }

    /// The real shell with a tray and no display on Linux (Chromium's headless
    /// ozone, `ax build --smoke` without Xvfb): GTK would abort the runtime on the
    /// tray, so it is skipped, said once, and the window still opens.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    async fn with_no_display_the_tray_is_skipped_and_the_window_opens() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let rt = crate::runtime::dir();
        if !crate::runtime::exe(&rt).exists() {
            return eprintln!("skipped: no Electron runtime in {}", rt.display());
        }
        let d = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
        let dir = d.path().join("shell");
        let tray = Tray { close_to_tray: true, menu: &MENU, ..Default::default() };
        crate::install(&dir, "trayed", &crate::Window { title: "Trayed", tray: Some(tray), ..Default::default() })
            .unwrap();
        let (mut child, _wires, mut ctls) = crate::splash::tests::headless(&rt, d.path(), &dir, "Trayed");
        let ctl = tokio::time::timeout(std::time::Duration::from_secs(60), ctls.accept()).await.unwrap().unwrap();
        let (r, mut ctl) = tokio::io::split(ctl);
        ctl.write_all(b"{\"t\":\"place\",\"width\":640,\"height\":480}\n").await.unwrap();
        let mut told = tokio::io::BufReader::new(r).lines();
        crate::splash::tests::until(&mut told, r#""state":"loaded""#, &mut vec![]).await;
        _ = child.kill().await;
        let mut said = String::new();
        tokio::io::AsyncReadExt::read_to_string(child.stderr.as_mut().unwrap(), &mut said).await.unwrap();
        assert_eq!(said.matches("[aio-shell] tray: ").count(), 1, "said once: {said}");
        assert!(said.contains("[aio-shell] tray: skipped, no display"), "{said}");
    }
}
