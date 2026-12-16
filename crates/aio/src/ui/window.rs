//! What a view asks of its window and the page around it, with no script
//! of the app's own: copy text, scroll and focus an element, a text
//! field's selection, the window's verbs (minimize, close, quit, size and
//! place), the system's open and save dialogs, a file in its app or its
//! folder. An app's library crate that depends only on `aio` reaches all
//! of it here; `aio_shell::page` names the same functions.
//!
//! The page's part is one small script each, the same on the desktop, in a
//! browser and on Android. The window's part goes to the shell that shows
//! the app ([`host`]): with none (a headless test, a page in a browser)
//! the verbs do nothing and a dialog answers an error, never a cancel.
use crate::serde_json::json;
use crate::ui::prelude::{Eval, EvalError, EvalExt, TextSelection, eval};
use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::OnceLock;

/// A dialog's or the OS's answer, later.
pub type Later<T> = Pin<Box<dyn Future<Output = io::Result<T>>>>;

/// What the shell that shows the app does for [`self`](crate::ui::window)
/// (aio-shell gives it as it starts; a host of another kind may).
pub struct Host {
    /// One control line to the window (`"minimize"`, `{"t":"bounds",…}`).
    pub tell: fn(String),
    /// An open dialog: the paths picked (`many`: several), `None` if cancelled.
    pub pick: fn(Pick, bool) -> Later<Option<Vec<String>>>,
    /// A save dialog: the path to write, `None` if cancelled.
    pub save: fn(Save) -> Later<Option<String>>,
    /// A file or folder in its default app, or (`true`) shown in its folder.
    pub open: fn(PathBuf, bool) -> Later<()>,
    /// The folder of the app's logs.
    pub logs: fn() -> Option<PathBuf>,
    /// Another window of the app's own views, at [`NewWindow::route`].
    pub open_window: fn(NewWindow) -> Later<()>,
}

static HOST: OnceLock<Host> = OnceLock::new();

/// The shell's part of this module, given once (the first stays).
pub fn host(h: Host) {
    _ = HOST.set(h);
}

fn no_host<T>() -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "no window shows this app (a test, a page in a browser)"))
}

fn tell(line: impl Into<String>) {
    if let Some(h) = HOST.get() {
        (h.tell)(line.into());
    }
}

fn run(js: &str) {
    _ = eval(js);
}

/// `text` on the clipboard; false if the page was refused it.
pub async fn copy(text: &str) -> bool {
    let js = format!("try{{await navigator.clipboard.writeText({});return true}}catch(e){{return false}}", json!(text));
    eval(&js).join::<bool>().await.unwrap_or(false)
}

/// The element with this id, scrolled into view (to the top, or centred).
pub fn reveal_id(id: &str, center: bool) {
    run(&format!(
        "document.getElementById({})?.scrollIntoView({{block:'{}',behavior:'smooth'}})",
        json!(id),
        block(center)
    ));
}

/// The first element matching `selector`, scrolled into view.
pub fn reveal(selector: &str, center: bool) {
    run(&format!(
        "document.querySelector({})?.scrollIntoView({{block:'{}',behavior:'smooth'}})",
        json!(selector),
        block(center)
    ));
}

fn block(center: bool) -> &'static str {
    if center { "center" } else { "start" }
}

/// Scroll the element matching `selector` to `y` once its content is tall
/// enough (a document still laying out), trying for up to ten frames.
pub fn set_scroll(selector: &str, y: f64) {
    run(&format!(
        "let n=0;const go=()=>{{const el=document.querySelector({});if(!el)return;el.scrollTop={y};\
         if(el.scrollTop<{y}*0.9&&++n<10)requestAnimationFrame(go)}};requestAnimationFrame(go)",
        json!(selector)
    ));
}

/// Scroll the first element matching `selector` into view at its nearest
/// edge, without smooth scrolling (a list moving to its cursor line, a
/// page keeping a focused line visible). [`reveal`] scrolls it to the top
/// or centre smoothly.
pub fn scroll_into_view(selector: &str) {
    run(&format!(
        "document.querySelector({})?.scrollIntoView({{block:'nearest',inline:'nearest',behavior:'auto'}})",
        json!(selector)
    ));
}

/// Scroll the element matching `selector` to `(x, y)` px from its content's
/// top left (a sheet's pan, a list's cursor position; both axes).
pub fn scroll_to(selector: &str, x: f64, y: f64) {
    run(&format!(
        "requestAnimationFrame(()=>{{const el=document.querySelector({});if(el){{el.scrollLeft={x};el.scrollTop={y}}}}})",
        json!(selector)
    ));
}

/// The keyboard's focus on the first element matching `selector` (one
/// drawn by this change too: it waits a frame).
pub fn focus(selector: &str) {
    run(&format!("requestAnimationFrame(()=>document.querySelector({})?.focus())", json!(selector)));
}

/// Wait until the page has drawn its next frame (after a change that needs
/// layout, or to let a scroll or a transition begin).
pub async fn next_frame() {
    let _ = eval("new Promise((r) => requestAnimationFrame(() => r(true)))").join::<bool>().await;
}

/// Where the caret is in the text field matching `selector` (in UTF-16
/// units, as the page counts), if there is one. [`selection`] gives it in
/// bytes of the value, as Rust indexes it.
pub async fn caret(selector: &str) -> Option<usize> {
    let js = format!("return document.querySelector({})?.selectionStart ?? null", json!(selector));
    eval(&js).join::<Option<usize>>().await.ok().flatten()
}

/// A field script on the element matching `selector`.
fn on_field(selector: &str, js: &str) -> Eval {
    eval(&format!(
        "const el = document.querySelector({0}); if (!el) throw new Error('no element matches ' + {0});\n{js}",
        json!(selector)
    ))
}

/// The selection of the text field matching `selector`
/// ([`MountedData::selection`](crate::ui::prelude::MountedData::selection)'s,
/// for a field the view didn't draw).
pub async fn selection(selector: &str) -> Result<TextSelection, EvalError> {
    let (start, end, backward) = on_field(selector, &TextSelection::read_js()).join().await?;
    Ok(TextSelection { start, end, backward })
}

/// Select `s` in the text field matching `selector` (`MountedData::set_selection`'s).
pub async fn set_selection(selector: &str, s: TextSelection) -> Result<(), EvalError> {
    on_field(selector, &s.set_js()).join().await
}

/// `text` in place of the selection of the text field matching `selector`,
/// as typed (`MountedData::insert_text`'s: undoable while it has focus).
pub async fn insert_text(selector: &str, text: &str) -> Result<(), EvalError> {
    on_field(selector, &TextSelection::insert_js(text)).join().await
}

/// The system print dialog for the page (the window opens it; Electron
/// ignores the page's own `window.print()`).
pub fn print() {
    tell("print");
}

/// The window minimized.
pub fn minimize() {
    tell("minimize");
}

/// The window maximized, or back from maximized (a toggle).
pub fn maximize() {
    tell("maximize");
}

/// The window closed as its title bar's button closes it: a close-to-tray
/// app hides, another stops; one that holds its close ([`hold_close`]) is
/// asked first. The page's own `window.close()` takes this path too.
pub fn close() {
    tell("close");
}

/// The app's run ended from a view (a Quit item, a game's Exit): the
/// window closes past close-to-tray and a held close, and the app stops
/// as when its last window closes (its cells finish their work).
pub fn quit() {
    tell("quit");
}

/// The window fullscreen, or back: the window's own, which Escape never
/// leaves (a game keeps Escape for its menu); the page's
/// `requestFullscreen` is the one Escape leaves.
pub fn fullscreen(on: bool) {
    tell(if on { "fullscreen" } else { "windowed" });
}

/// Every other screen covered, or uncovered: on each display but the
/// window's, a blank window in the app's background, fullscreen and above
/// all, that takes no focus and can't be closed (a break, a kiosk, a
/// presentation's other screens). With [`fullscreen`] the window takes its
/// own screen.
pub fn cover(on: bool) {
    tell(if on { "cover" } else { "uncover" });
}

/// The window hidden (it stays in the tray and the app runs).
pub fn hide() {
    tell("hide");
}

/// The window shown: restored, to the front and focused.
pub fn show() {
    tell("show");
}

/// The window's size in px (its content's and frame's, as `Window {
/// width, height }`), kept on its screen; a maximized or fullscreen
/// window leaves that state first.
pub fn set_size(width: u32, height: u32) {
    tell(json!({ "t": "bounds", "width": width, "height": height }).to_string());
}

/// The window's top left corner, in the desktop's px (a second screen's
/// are past the first's).
pub fn set_position(x: i32, y: i32) {
    tell(json!({ "t": "bounds", "x": x, "y": y }).to_string());
}

/// The window in the middle of its screen.
pub fn center() {
    tell("center");
}

/// The page's zoom in percent (25 to 500; 100: as designed), as Ctrl with
/// `+` and `-` sets it: for a zoom control of the app's own. Remembered
/// with the window's place.
pub fn set_zoom(percent: u32) {
    tell(json!({ "t": "zoom", "pct": percent }).to_string());
}

/// The window's close asks the app first (`true`), or closes as ever
/// (`false`): while held, the title bar's button, Alt+F4, the tray's Quit
/// and [`close`] close nothing and the views hear
/// [`WindowEvent::CloseRequested`](crate::kit::WindowEvent) ("unsaved
/// changes: save, discard or stay?"). The app then ends its run with
/// [`quit`], or lets go and closes (`hold_close(false)`, [`close`]). The
/// app stopping on its own (a signal, `ax stop`) is never held.
pub fn hold_close(hold: bool) {
    tell(if hold { "hold-close" } else { "free-close" });
}

/// What the shell tells the views about their window; they hear it as a
/// [`WindowEvent`](crate::kit::WindowEvent).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    CloseRequested,
    Shown,
    Hidden,
    Dropped { paths: Vec<String>, x: f64, y: f64 },
    Menu(String),
}

/// The views listening ([`hear`]): each with the window it belongs to.
static HEARD: std::sync::Mutex<Vec<(u64, tokio::sync::mpsc::UnboundedSender<Told>)>> =
    std::sync::Mutex::new(Vec::new());

/// The shell's news of the window, to every view listening (a test's or a
/// host that has one window).
#[doc(hidden)]
pub fn told(t: Told) {
    told_to(0, t);
}

/// The shell's news of window `win` (`0`: every window) to its views.
#[doc(hidden)]
pub fn told_to(win: u64, t: Told) {
    HEARD.lock().unwrap_or_else(|e| e.into_inner()).retain(|(w, v)| {
        if win != 0 && *w != win {
            return true;
        }
        v.send(t.clone()).is_ok()
    });
}

/// What the shell tells from now on ([`told`]), for a view's root.
#[doc(hidden)]
pub fn hear() -> tokio::sync::mpsc::UnboundedReceiver<Told> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    HEARD.lock().unwrap_or_else(|e| e.into_inner()).push((id(), tx));
    rx
}

thread_local! {
    /// This views thread's window: its runtime id and the route it opened at.
    static CURRENT: RefCell<Option<(u64, String)>> = const { RefCell::new(None) };
}

/// The shell's handshake for a window's views thread (aio-shell's views pump):
/// its window id and the place the window opened at.
#[doc(hidden)]
pub fn enter(win: u64, route: String) {
    CURRENT.with(|c| *c.borrow_mut() = Some((win, route)));
}

/// This window's id in the shell runtime: 1 is the app's main window, a
/// secondary window gets the next; 0 in a browser tab, a test, or Android
/// (one window).
pub fn id() -> u64 {
    CURRENT.with(|c| c.borrow().as_ref().map_or(0, |(win, _)| *win))
}

/// The place this window opened at (a secondary window's route, as
/// [`NewWindow::route`] gave it); empty for the main window and outside the
/// desktop runtime.
pub fn route() -> String {
    CURRENT.with(|c| c.borrow().as_ref().map_or_else(String::new, |(_, route)| route.clone()))
}

/// A second window of the app's own views: another window on the app's
/// pages, with its own view tree, its own connection to the app's state
/// (the cells are shared), at its own place.
///
/// ```ignore
/// use aio::ui::window::{NewWindow, new_window};
/// new_window(&NewWindow::route("/settings").title("Settings").width(900).height(600)).await?;
/// ```
///
/// The new window's views render the same root; [`route`] tells it where
/// it opened (a router starts there), and [`id`] names its window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewWindow {
    /// The place it opens at (`/settings`, query and hash kept); empty: `/`.
    pub route: String,
    /// Inner size in px; 0: the shell's default.
    pub width: u32,
    /// Inner height in px; 0: the shell's default.
    pub height: u32,
    /// The title bar text; empty: the app's title.
    pub title: String,
}

impl NewWindow {
    /// A window at `route`.
    pub fn route(route: impl Into<String>) -> Self {
        Self { route: route.into(), ..Self::default() }
    }
    /// Set its width in px.
    pub fn width(mut self, px: u32) -> Self {
        self.width = px;
        self
    }
    /// Set its height in px.
    pub fn height(mut self, px: u32) -> Self {
        self.height = px;
        self
    }
    /// Set its title bar text.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
}

/// Open another window of the app's own views (the desktop shell; elsewhere
/// an error: `Unsupported`, or `NotConnected` with no window showing the
/// app). The new window's own views see [`id`] and [`route`].
pub async fn new_window(o: &NewWindow) -> io::Result<()> {
    match HOST.get() {
        Some(h) => (h.open_window)(o.clone()).await,
        None => no_host(),
    }
}

/// An open dialog's question: files (of these types) or a folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// Empty: "Choose a file" / "Choose a folder".
    pub title: String,
    pub folder: bool,
    /// A folder, or a file (its folder is used: where the last pick was).
    pub start_in: Option<String>,
    /// A name and its extensions, without the dot.
    pub filters: Vec<(String, Vec<String>)>,
}

/// A save dialog's question.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Save {
    /// Empty: "Save as".
    pub title: String,
    /// What to suggest: a file name (`draft.md`), a folder to open in, or
    /// both as one path (`/home/me/docs/draft.md`).
    pub suggest: Option<String>,
    /// A name and its extensions, without the dot.
    pub filters: Vec<(String, Vec<String>)>,
}

/// The path the user picked in the system's open dialog; `None` if
/// cancelled. An error is never a cancel: no window, no dialog tool, a
/// dialog that failed.
pub async fn pick(p: &Pick) -> io::Result<Option<String>> {
    Ok(pick_many_of(p, false).await?.and_then(|v| v.into_iter().next()))
}

/// [`pick`] for several files (or folders, where the dialog can): at least
/// one path, or `None` if cancelled.
pub async fn pick_many(p: &Pick) -> io::Result<Option<Vec<String>>> {
    pick_many_of(p, true).await
}

/// [`pick`] with nothing to say: any one file.
pub async fn pick_file() -> io::Result<Option<String>> {
    pick(&Pick::default()).await
}

async fn pick_many_of(p: &Pick, many: bool) -> io::Result<Option<Vec<String>>> {
    match HOST.get() {
        Some(h) => (h.pick)(p.clone(), many).await,
        None => no_host(),
    }
}

/// The path to write to, which may not exist yet; `None` if cancelled.
/// Every dialog asks before replacing a file, so a path that comes back is
/// one the user agreed to write; writing it is the caller's. To hand the
/// person bytes without knowing where they went: [`save_file`](super::save_file).
pub async fn save(s: &Save) -> io::Result<Option<String>> {
    match HOST.get() {
        Some(h) => (h.save)(s.clone()).await,
        None => no_host(),
    }
}

/// The file or folder at `path` in the OS's default app for it: a folder
/// in the file manager. Only a path the app made or the person picked,
/// never a string from the network.
pub async fn open_path(path: impl AsRef<Path>) -> io::Result<()> {
    match HOST.get() {
        Some(h) => (h.open)(path.as_ref().to_path_buf(), false).await,
        None => no_host(),
    }
}

/// The file manager on `path`'s folder, with `path` selected.
pub async fn reveal_path(path: impl AsRef<Path>) -> io::Result<()> {
    match HOST.get() {
        Some(h) => (h.open)(path.as_ref().to_path_buf(), true).await,
        None => no_host(),
    }
}

/// The folder of the app's logs in the file manager ("Show logs" in a
/// Help menu or an error screen): a person finds them without knowing
/// where the framework keeps them.
pub async fn show_logs() -> io::Result<()> {
    match HOST.get().and_then(|h| Some((h, (h.logs)()?))) {
        Some((h, dir)) => (h.open)(dir, false).await,
        None => no_host(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static NEWS: Mutex<()> = Mutex::new(());

    #[test]
    fn the_shells_news_reaches_every_view_listening_and_no_view_that_left() {
        let _news = NEWS.lock().unwrap_or_else(|e| e.into_inner());
        let (mut a, b) = (hear(), hear());
        drop(b);
        told(Told::CloseRequested);
        told(Told::Dropped { paths: vec!["/a.png".into()], x: 1.0, y: 2.0 });
        assert_eq!(a.try_recv(), Ok(Told::CloseRequested));
        assert_eq!(a.try_recv(), Ok(Told::Dropped { paths: vec!["/a.png".into()], x: 1.0, y: 2.0 }));
        assert!(HEARD.lock().unwrap().iter().all(|v| !v.1.is_closed()), "a view that left is forgotten");
    }

    #[test]
    fn window_news_goes_to_the_window_it_names() {
        let _news = NEWS.lock().unwrap_or_else(|e| e.into_inner());
        enter(1, String::new());
        let mut a = hear();
        enter(2, "/settings".into());
        let mut c = hear();
        assert_eq!((id(), route()), (2, "/settings".to_string()));
        told_to(1, Told::Menu("main".into()));
        assert_eq!(a.try_recv(), Ok(Told::Menu("main".into())));
        assert!(c.try_recv().is_err(), "the secondary window did not hear the main window's news");
        told_to(2, Told::CloseRequested);
        assert_eq!(c.try_recv(), Ok(Told::CloseRequested));
        told(Told::Shown);
        assert_eq!(a.try_recv(), Ok(Told::Shown), "broadcast reaches every window");
        assert_eq!(c.try_recv(), Ok(Told::Shown));
        enter(0, String::new());
    }

    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Without a host the verbs do nothing and a dialog is an error, never
    /// a cancel; with one each verb is its line and each ask reaches it.
    #[tokio::test]
    async fn the_window_verbs_and_dialogs_go_to_the_host_that_shows_the_app() {
        minimize();
        let none = pick_file().await.unwrap_err();
        assert_eq!(none.kind(), io::ErrorKind::Unsupported, "{none}");
        assert!(show_logs().await.is_err() && open_path("/x").await.is_err());
        host(Host {
            tell: |l| TOLD.lock().unwrap().push(l),
            pick: |p, many| Box::pin(async move { Ok(Some(vec![format!("{}:{many}", p.title)])) }),
            save: |s| Box::pin(async move { Ok(s.suggest) }),
            open: |p, reveal| {
                Box::pin(async move {
                    TOLD.lock().unwrap().push(format!("open {} {reveal}", p.display()));
                    Ok(())
                })
            },
            logs: || Some("/logs".into()),
            open_window: |o| {
                Box::pin(async move {
                    TOLD.lock().unwrap().push(format!("window {} {:?} {}x{}", o.route, o.title, o.width, o.height));
                    Ok(())
                })
            },
        });
        for verb in [print, minimize, maximize, close, quit, hide, show, center] {
            verb();
        }
        for (verb, on) in [(fullscreen as fn(bool), true), (fullscreen, false), (cover, true), (cover, false)] {
            verb(on);
        }
        hold_close(true);
        hold_close(false);
        set_size(900, 600);
        set_position(-10, 20);
        set_zoom(125);
        new_window(&NewWindow::route("/settings").title("Settings").width(900).height(600)).await.unwrap();
        assert_eq!(
            pick(&Pick { title: "Open".into(), ..Default::default() }).await.unwrap(),
            Some("Open:false".into())
        );
        assert_eq!(pick_many(&Pick::default()).await.unwrap(), Some(vec![":true".into()]));
        let s = Save { suggest: Some("a.md".into()), ..Default::default() };
        assert_eq!(save(&s).await.unwrap(), Some("a.md".into()));
        open_path("/a").await.unwrap();
        reveal_path("/b").await.unwrap();
        show_logs().await.unwrap();
        assert_eq!(
            *TOLD.lock().unwrap(),
            [
                "print",
                "minimize",
                "maximize",
                "close",
                "quit",
                "hide",
                "show",
                "center",
                "fullscreen",
                "windowed",
                "cover",
                "uncover",
                "hold-close",
                "free-close",
                r#"{"height":600,"t":"bounds","width":900}"#,
                r#"{"t":"bounds","x":-10,"y":20}"#,
                r#"{"pct":125,"t":"zoom"}"#,
                "window /settings \"Settings\" 900x600",
                "open /a false",
                "open /b true",
                "open /logs false",
            ]
        );
    }
}
