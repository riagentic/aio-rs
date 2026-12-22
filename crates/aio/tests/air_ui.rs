//! `TestUi` on air (feature `air`): the app's views drawn by air in the
//! page the window shows (the pinned Electron, headless), driven like a
//! person. Gate 3 of docs/design/air.md: a renderer fault planted in air
//! (`air::__fault`) fails the same test that passes on the sound one.
#![cfg(feature = "kit")]
use aio::testing::{TestUi, fails};
use aio::ui::prelude::*;

fn counter() -> View {
    let n = signal(|| 0u32);
    let rows = signal(|| vec![1u32, 2]);
    let name = signal(String::new);
    rsx! {
        main {
            button { "data-t": "add", onclick: move |_| { n += 1; rows.update(|r| r.push(r.len() as u32 + 1)) }, "Add" }
            p { "data-t": "n", "{n}" }
            ul { "data-t": "rows", for r in rows.get() { li { key: r, "row {r}" } } }
            input { "data-t": "name", value: name, oninput: move |e: FormEvent| name.set(e.value()) }
            p { "data-t": "hello", if name.with(String::is_empty) { "Who are you?" } else { "Hello, {name}!" } }
        }
    }
}

/// What a person sees after two clicks and some typing.
fn the_test() {
    let mut ui = TestUi::new(counter);
    ui.click("add");
    ui.click("add");
    assert_eq!(ui.text("n"), "2", "the count follows the clicks");
    assert_eq!(ui.count("[data-t=rows] li"), 4, "every row is shown");
    ui.type_text("name", "Ada");
    assert_eq!(ui.text("hello"), "Hello, Ada!");
    assert_eq!(ui.value("name"), "Ada", "typing is never undone by an older echo");
}

#[test]
fn a_view_on_air_is_driven_in_the_windows_page() {
    the_test();
}

#[test]
fn gate_3_an_unbound_hole_fails_the_ui_test() {
    air::__fault::plant(air::__fault::Fault::UnboundHole);
    let e = fails(the_test);
    air::__fault::plant(air::__fault::Fault::None);
    assert!(e.contains("the count follows the clicks"), "{e}");
}

#[test]
fn gate_3_a_lost_row_fails_the_ui_test() {
    air::__fault::plant(air::__fault::Fault::LostRow);
    let e = fails(the_test);
    air::__fault::plant(air::__fault::Fault::None);
    assert!(e.contains("every row is shown"), "{e}");
}

#[test]
fn keys_bubble_and_a_page_script_answers_its_view() {
    fn app() -> View {
        let got = signal(|| 0i64);
        let keys = signal(Vec::<String>::new);
        task(move || async move {
            let mut e = eval("aio.send(41 + 1); const back = await aio.recv(); aio.send(back * 2);");
            if let Ok(v) = e.recv::<i64>().await {
                _ = e.send(v);
            }
            if let Ok(v) = e.recv::<i64>().await {
                got.set(v);
            }
        });
        rsx! {
            div { "data-t": "box", tabindex: "0", onkeydown: move |e: KeyboardEvent| keys.update(|k| k.push(format!("outer {}", e.key()))),
                input { "data-t": "field", onkeydown: move |e: KeyboardEvent| keys.update(|k| k.push(format!("field {} {}", e.key(), e.modifiers().contains(Modifiers::SHIFT)))) }
            }
            p { "data-t": "got", "{got}" }
            p { "data-t": "keys", {keys.get().join(", ")} }
        }
    }
    let mut ui = TestUi::new(app);
    ui.until_text("got", "84");
    ui.press_with("field", "ArrowDown", Modifiers::SHIFT);
    assert_eq!(ui.text("keys"), "field ArrowDown true, outer ArrowDown", "innermost first, then up");
}

/// A script that set a listener and returned: what the view sends reaches
/// the listener's `aio.recv()` while the view holds the script.
#[test]
fn a_page_script_that_returned_still_takes_what_its_view_sends() {
    fn app() -> View {
        let got = signal(|| 0i64);
        task(move || async move {
            let mut e = eval("setTimeout(async () => aio.send((await aio.recv()) * 2), 0); return 1;");
            _ = e.clone().join::<i64>().await;
            _ = e.send(21);
            if let Ok(v) = e.recv::<i64>().await {
                got.set(v);
            }
        });
        rsx! { p { "data-t": "got", "{got}" } }
    }
    let mut ui = TestUi::new(app);
    ui.until_text("got", "42");
}

#[test]
fn a_page_script_sends_bytes_to_its_view_as_they_are() {
    fn app() -> View {
        let got = signal(String::new);
        task(move || async move {
            let mut e = eval(
                "aio.sendBytes(new Uint8Array([0, 1, 255])); aio.sendBytes(new Float32Array([1.5]).buffer); \
                 aio.sendBytes(new Uint16Array([1, 2, 3]).subarray(1)); aio.send(7);",
            );
            let mut said = vec![];
            for _ in 0..3 {
                said.push(format!("{:?}", e.recv_bytes().await));
            }
            said.push(format!("{:?}", e.recv_bytes().await));
            got.set(said.join(" "));
        });
        rsx! { p { "data-t": "got", "{got}" } }
    }
    let mut ui = TestUi::new(app);
    ui.until_text(
        "got",
        "Ok([0, 1, 255]) Ok([0, 0, 192, 63]) Ok([2, 0, 3, 0]) \
         Err(Serialization(\"the script sent a value (aio.send): recv takes it\"))",
    );
}

static PICKED: Global<u32> = Global::new(|| 0);

#[test]
fn globals_live_in_the_apps_root_and_a_test_reads_and_runs_there() {
    fn app() -> View {
        rsx! { button { "data-t": "pick", onclick: move |_| PICKED.set(7), "{PICKED}" } }
    }
    let mut ui = TestUi::new(app);
    assert!(!in_views(), "a test's own code");
    assert!(ui.run(in_views));
    ui.click("pick");
    assert_eq!(ui.read(&PICKED), 7);
    ui.run(|| PICKED.set(9));
    assert_eq!(ui.text("pick"), "9");
}

/// `components()` on air: each component by name and key, its body runs
/// and its holes' updates. A view reading one field of a cell (`part`) is
/// updated for that field only (aio's `trackCell`); no body runs again.
mod tree {
    use super::*;
    use aio::testing::MountedComponent;

    #[aio::cell]
    pub struct Board {
        pub rows: Vec<String>,
        pub cursor: u32,
    }

    #[aio::methods]
    impl Board {
        pub fn down(&mut self) {
            self.cursor += 1;
        }

        pub fn add(&mut self, row: String) {
            self.rows.push(row);
        }

        pub fn same(&mut self) {}
    }

    aio::client!(Board, board);

    #[component]
    fn Cursor() -> View {
        let at = part(|b| &b.cursor);
        rsx! { span { "data-t": "cursor", "{at}" } }
    }

    #[component]
    fn Row(name: String) -> View {
        rsx! { li { "{name}" } }
    }

    #[component]
    fn Rows() -> View {
        let rows = part(|b| &b.rows);
        rsx! { ul { "data-t": "rows", for r in rows.get() { Row { key: r.clone(), name: r } } } }
    }

    fn app() -> View {
        rsx! { Cursor {} Rows {} }
    }

    fn get<'a>(c: &'a [MountedComponent], name: &str) -> &'a MountedComponent {
        c.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no {name}: {c:?}"))
    }

    #[test]
    fn components_on_air_count_body_runs_and_the_updates_a_change_cost() {
        let mut ui = TestUi::new(app);
        let tree = ui.components();
        assert_eq!(tree.iter().map(|c| c.name).collect::<Vec<_>>(), ["Cursor", "Rows"]);
        for _ in 0..5 {
            ui.run(|| act!(down()));
        }
        assert_eq!(ui.text("cursor"), "5");
        let tree = ui.components();
        let (c, r) = (get(&tree, "Cursor"), get(&tree, "Rows"));
        assert_eq!((c.renders, c.updates), (1, 5), "its text, once a step");
        assert_eq!((r.renders, r.updates), (1, 0), "the rows' reader stayed");
        ui.run(|| act!(add("one".into())));
        ui.run(|| act!(add("two".into())));
        let tree = ui.components();
        let r = get(&tree, "Rows");
        assert_eq!(r.updates, 2, "its list, once a commit");
        let keys: Vec<_> = r.children.iter().map(|c| (c.name, c.key.as_deref(), c.renders)).collect();
        assert_eq!(keys, [("Row", Some("one"), 1), ("Row", Some("two"), 1)], "row one kept, not made again");
        assert_eq!(get(&tree, "Cursor").updates, 5, "the cursor's reader stayed");
        ui.run(|| act!(same()));
        assert_eq!(ui.components(), tree, "a call that changes nothing updates nothing");
    }
}

#[test]
fn surface_and_shot_on_air_read_the_page_a_person_sees() {
    fn app() -> View {
        rsx! {
            main { style: "background: rgb(0, 128, 0); width: 100vw; height: 100vh",
                h1 { "Hello" }
                button { "data-t": "go", "Go" }
            }
        }
    }
    let ui = aio::testing::Mount::default().size(200, 100).no_scrollbars().app(app);
    let s = ui.surface();
    assert!(s.contains("heading \"Hello\"") && s.contains("button \"Go\" [go]"), "{s}");
    let png = ui.shot();
    assert_eq!(&png[1..4], b"PNG");
    let dim = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert_eq!((dim(16), dim(20)), (200, 100), "the window's size");
}

/// aio's `find(component, key)` and the surface as a tree of components:
/// rows that draw the same names are told apart by their component and key.
mod scopes {
    use super::*;

    #[component]
    fn Todo(id: u32, title: String, done: Signal<Vec<u32>>) -> View {
        rsx! {
            li {
                span { "{title}" }
                button { onclick: move |_| done.update(|d| d.push(id)), "Done" }
                input { r#type: "checkbox", checked: done.with(|d| d.contains(&id)) }
            }
        }
    }

    #[component]
    fn Empty() -> View {
        rsx! {}
    }

    fn app() -> View {
        let done = signal(Vec::<u32>::new);
        let todos = [(1u32, "milk"), (2, "bread")];
        rsx! {
            h1 { "Todos" }
            ul { for (id, title) in todos { Todo { key: id, id, title: title.to_string(), done } } }
            p { "data-t": "done", {format!("{:?}", done.get())} }
            Empty {}
        }
    }

    #[test]
    fn a_component_is_found_by_its_key_and_a_test_acts_inside_it() {
        let mut ui = TestUi::new(app);
        let bread = ui.find("Todo", Some("2"));
        assert_eq!(bread, "comp=Todo[2]");
        assert_eq!(ui.text(&bread), "breadDone");
        ui.within(&bread, |ui| ui.click("DoneButton"));
        assert_eq!(ui.text("done"), "[2]", "the bread row's button, not the first one");
        assert!(ui.checked("comp=Todo[2]/css=input") && !ui.checked("comp=Todo[1]/css=input"));
        assert!(ui.present("comp=Todo[1]"));
        assert!(ui.absent("comp=Empty"), "a component that drew nothing doesn't show");
        drop(ui); // one window's views per thread
        let e = fails(|| _ = TestUi::new(app).find("Todo", None));
        assert!(e.contains("2 components match comp=Todo"), "{e}");
        let e = fails(|| _ = TestUi::new(app).find("Todo", Some("9")));
        assert!(e.contains("the components are: Todo[1], Todo[2], Empty"), "{e}");
    }

    #[test]
    fn the_surface_tree_says_what_each_component_drew() {
        let ui = TestUi::new(app);
        let s = ui.surface_tree();
        assert_eq!((s.component.as_str(), s.path.as_str()), ("app", "app"));
        let own: Vec<_> = s.elements.iter().map(|e| (e.role.as_str(), e.name.as_str())).collect();
        assert_eq!(own, [("heading", "TodosHeading"), ("generic", "done")], "the app's own, not its rows'");
        let rows: Vec<_> = s.children.iter().map(|c| (c.path.as_str(), c.key.as_deref(), c.text.as_str())).collect();
        assert_eq!(
            rows,
            [("app/Todo[1]", Some("1"), "milkDone"), ("app/Todo[2]", Some("2"), "breadDone"), ("app/Empty", None, "")]
        );
        let row = &s.children[1].elements;
        assert_eq!(row.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["DoneButton2", "Checkbox2"]);
        assert_eq!((row[1].checked, row[0].disabled), (Some(false), false));
    }
}

#[test]
fn advance_moves_the_views_clock_and_fires_their_timers_in_order() {
    fn app() -> View {
        let log = signal(Vec::<String>::new);
        task(move || async move {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            log.update(|l| l.push("10 s".into()));
        });
        task(move || async move {
            for i in 1..=3 {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                log.update(|l| l.push(format!("tick {i}")));
            }
        });
        rsx! { p { "data-t": "log", {log.get().join(", ")} } }
    }
    let mut ui = TestUi::new(app);
    let t = std::time::Instant::now();
    ui.advance(std::time::Duration::from_secs(5));
    assert_eq!(ui.text("log"), "tick 1");
    ui.advance(std::time::Duration::from_secs(5));
    assert_eq!(ui.text("log"), "tick 1, tick 2, tick 3, 10 s", "in their order");
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "virtual: {:?}", t.elapsed());
}

#[test]
fn a11y_says_what_fails_a_keyboard_or_a_screen_reader() {
    fn app() -> View {
        rsx! {
            div { "data-t": "card", onclick: move |_| {}, "Open" }
            div { "data-t": "row", role: "option", onclick: move |_| {}, "Item" }
            button { r#type: "button", onclick: move |_| {}, "Fine" }
            form { button { "data-t": "bare", "Submit?" } }
            button { "data-t": "loose", onclick: move |_| {}, "Outside a form" }
            input { "data-t": "who" }
            label { "Name" input { r#type: "text" } }
            img { "data-t": "pic", src: "data:," }
            a { "data-t": "fake", onclick: move |_| {}, "Go" }
            span { "data-t": "skip", tabindex: "3", "x" }
            button { r#type: "button", "data-t": "ghost", "aria-hidden": "true", "Hidden" }
            button { r#type: "button", "data-t": "grey", "aria-disabled": "true", onclick: move |_| {}, "Grey" }
            button { r#type: "button", "data-t": "why", "aria-disabled": "true", "data-aio-explains": true, onclick: move |_| {}, "Why" }
        }
    }
    let ui = TestUi::new(app);
    let got = ui.a11y();
    let has = |t: &str, why: &str| got.iter().any(|f| f.starts_with(&format!("<{t}\">: ")) && f.contains(why));
    for (t, why) in [
        ("div data-t=\"card", "no keyboard one"),
        ("button data-t=\"bare", "no type"),
        ("input data-t=\"who", "no label"),
        ("img data-t=\"pic", "missing \"alt\""),
        ("a data-t=\"fake", "no href"),
        ("span data-t=\"skip", "tabindex 3"),
        ("button data-t=\"ghost", "aria-hidden but focusable"),
        ("button data-t=\"grey", "aria-disabled but its click still runs"),
    ] {
        assert!(has(t, why), "{t}: {why} in {got:#?}");
    }
    assert_eq!(
        got.len(),
        8,
        "an option's keyboard is its list's; a labelled field, a typed button, an untyped one outside a form, a \
         greyed one whose click says why pass: {got:#?}"
    );
}

#[test]
fn a_saved_stylesheet_redraws_its_hole_on_air() {
    // `use_css!` in a hole (an effect: no hooks there), as the template has it.
    static SHEETS: std::sync::OnceLock<&'static [aio::ui::Sheet]> = std::sync::OnceLock::new();
    let dir = std::env::temp_dir().join(format!("aio-air-css-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("style.css");
    std::fs::write(&file, "h1{color:red}").unwrap();
    let path: &'static str = Box::leak(file.to_string_lossy().into_owned().into_boxed_str());
    SHEETS.set(Box::leak(Box::new([(path, "")]))).unwrap();
    fn app() -> View {
        let sheets = *SHEETS.get().unwrap();
        rsx! {
            p { "data-t": "css", {{ aio::ui::follow_sheets(sheets); aio::ui::sheet_texts(sheets).concat() }} }
        }
    }
    let mut ui = TestUi::new(app);
    // The sheet as built until it is edited: ax dev's live CSS is inert till then.
    assert_eq!(ui.text("css"), "", "as built, as a release build draws it");
    std::fs::write(&file, "h1{color:blue}").unwrap();
    ui.until_text("css", "h1{color:blue}");
    std::fs::remove_dir_all(&dir).unwrap();
    // The template's own line, in its hole.
    fn template() -> View {
        let theme = aio::kit::theme_css(aio::hue!());
        rsx! { style { "data-t": "page", {aio::use_css!(aio::ui::scheme(), &theme; "assets/kit.css")} } }
    }
    assert!(TestUi::new(template).text("page").contains("box-sizing"));
}

#[test]
fn svg_made_by_a_component_a_row_or_a_branch_is_svgs() {
    const DOT: &str = "M0,0h1";
    #[component]
    fn Dot(r: u32) -> View {
        rsx! { circle { r: "{r}" } }
    }
    fn app() -> View {
        let n = signal(|| 2u32);
        rsx! {
            svg { "data-t": "pic", view_box: "0 0 9 9",
                Dot { r: 1 }
                for i in 0..n.get() { line { key: i, x1: "{i}" } }
                if n.get() > 1 { title { "two" } }
                // A constant alone as a value is read where it is.
                path { d: DOT }
                foreignObject { div { b { "html" } } }
            }
            p { "data-t": "html", title { "page" } }
        }
    }
    let mut ui = TestUi::new(app);
    let ns = ui.eval("[...document.querySelectorAll('[data-t=pic] *, [data-t=html] *')].map(e => e.localName + ':' + e.namespaceURI.split('/').pop()).join(' ')");
    assert_eq!(ns, "circle:svg line:svg line:svg title:svg path:svg foreignObject:svg div:xhtml b:xhtml title:xhtml");
}

#[test]
fn style_attributes_set_css_properties() {
    fn app() -> View {
        let n = signal(|| 2u32);
        let wide = signal(|| true);
        rsx! {
            div { "data-t": "box", style: "color: red", display: "flex", gap: "{n}px", min_width: wide.get().then_some("10px"),
                button { "data-t": "narrow", onclick: move |_| wide.set(false), "narrow" }
            }
            img { "data-t": "img", width: "3" }
            svg { "data-t": "svg", width: "4" }
            span { "data-t": "quoted", "display": "x" }
            // A string after the properties keeps them (the viewer's backdrop).
            div { "data-t": "over", position: "fixed", color: "blue", style: "inset: 0; color: red; pointer-events: none" }
        }
    }
    let mut ui = TestUi::new(app);
    assert_eq!(
        ui.eval(
            "(s => s.position + ' ' + s.top + ' ' + s.color)(getComputedStyle(document.querySelector('[data-t=over]')))"
        ),
        "fixed 0px rgb(255, 0, 0)"
    );
    let read = "[...document.querySelectorAll('[data-t=box], [data-t=img], [data-t=svg], [data-t=quoted]')].map(e => (e.getAttribute('style') || '') + '|' + (e.getAttribute('width') || '') + '|' + (e.getAttribute('display') || '')).join(' / ')";
    assert_eq!(ui.eval(read), "color: red; display: flex; gap: 2px; min-width: 10px;|| / |3| / |4| / ||x");
    ui.click("narrow");
    assert_eq!(
        ui.eval("document.querySelector('[data-t=box]').getAttribute('style')"),
        "color: red; display: flex; gap: 2px;"
    );
}

#[test]
fn html_reads_what_the_page_shows_without_airs_anchors() {
    fn app() -> View {
        let who = signal(|| "Alice".to_string());
        let shown = signal(|| true);
        rsx! { p { "Remove " b { "{who}" } " from your address book?" if shown.get() { i { "!" } } } }
    }
    let ui = TestUi::new(app);
    assert!(ui.html().contains("<p>Remove <b>Alice</b> from your address book?<i>!</i></p>"), "{}", ui.html());
}

#[test]
fn a_file_input_hands_its_files_to_change_and_to_the_forms_submit() {
    fn app() -> View {
        let picked = signal(String::new);
        let sent = signal(String::new);
        let say = |files: Vec<FileData>| {
            let one = |f: &FileData| {
                format!("{}:{} {} {}", f.field(), f.name(), f.size(), f.content_type().unwrap_or_default())
            };
            files.iter().map(one).collect::<Vec<_>>().join(", ")
        };
        rsx! {
            form { "data-t": "form", onsubmit: move |e: FormEvent| sent.set(format!("{} / {:?}", say(e.files()), e.values())),
                input { "data-t": "pick", r#type: "file", name: "photo", multiple: true, onchange: move |e: FormEvent| picked.set(say(e.files())) }
                input { name: "title", value: "Trip" }
                button { "data-t": "send", r#type: "submit", "Send" }
            }
            p { "data-t": "picked", "{picked}" }
            p { "data-t": "sent", "{sent}" }
        }
    }
    let mut ui = TestUi::new(app);
    ui.pick_files("pick", &[("a.png", "image/png", &[137, 80, 78, 71]), ("b.txt", "text/plain", "hé".as_bytes())]);
    assert_eq!(ui.text("picked"), ":a.png 4 image/png, :b.txt 3 text/plain", "the input's change carries its files");
    ui.click("send");
    assert_eq!(
        ui.text("sent"),
        r#"photo:a.png 4 image/png, photo:b.txt 3 text/plain / [("photo", "a.png"), ("photo", "b.txt"), ("title", "Trip")]"#,
        "the form's submit carries them by field, its values by name"
    );
}

fn hidden_file_inputs() -> View {
    let picked = signal(String::new);
    rsx! {
        label { "Pick",
            input { "data-t": "pick", r#type: "file", hidden: true,
                onchange: move |e: FormEvent| picked.set(e.files().iter().map(|f| f.name()).collect()) }
        }
        input { "data-t": "unlabelled", r#type: "file", hidden: true }
        p { "data-t": "picked", "{picked}" }
    }
}

/// A file input hidden behind its label (the label opens the picker) is
/// picked as a person picks it, through the label.
#[test]
fn a_hidden_file_input_is_picked_through_its_label() {
    let mut ui = TestUi::new(hidden_file_inputs);
    ui.pick_files("pick", &[("a.txt", "text/plain", b"a")]);
    assert_eq!(ui.text("picked"), "a.txt");
}

/// One with no label showing: nothing a person sees opens it.
#[test]
#[should_panic(expected = "it is hidden")]
fn a_hidden_file_input_with_no_label_cant_be_picked() {
    TestUi::new(hidden_file_inputs).pick_files("unlabelled", &[("a.txt", "text/plain", b"a")]);
}

/// A step waits for the files its event reads (a submit's, read as the
/// event goes out), however long the read takes (a loaded machine's).
#[test]
fn a_submit_whose_files_read_slowly_is_heard_before_the_step_ends() {
    fn app() -> View {
        let sent = signal(String::new);
        rsx! {
            form { "data-t": "form", onsubmit: move |e: FormEvent| sent.set(e.files().iter().map(|f| f.name()).collect()),
                input { "data-t": "pick", r#type: "file", name: "photo" }
                button { "data-t": "send", r#type: "submit", "Send" }
            }
            p { "data-t": "sent", "{sent}" }
        }
    }
    let mut ui = TestUi::new(app);
    ui.pick_files("pick", &[("a.txt", "text/plain", b"a")]);
    // Every read from here on takes 300 ms.
    let slow = "const read = Blob.prototype.arrayBuffer; Blob.prototype.arrayBuffer = function () { \
                return new Promise((r) => setTimeout(r, 300)).then(() => read.call(this)) }; true";
    ui.eval(slow);
    ui.click("send");
    assert_eq!(ui.text("sent"), "a.txt");
}

// Every event a handler takes (`rsx!`'s own list).
include!("../../air-rsx/src/events.rs");

#[test]
fn every_event_a_handler_takes_reaches_it_bubbling_or_not() {
    thread_local! {
        static HEARD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn listening(tag: &'static str, t: &'static str) -> H {
        let names = EVENTS.iter().map(|&(n, _)| n).filter(|n| !matches!(*n, "mounted" | "doubleclick"));
        names.fold(h(tag).attr("data-t", t), |el, n| {
            el.on(n, move |_: Event<PlainData>| HEARD.with(|h| h.borrow_mut().push(format!("{t} {n}"))))
        })
    }
    fn app() -> View {
        listening("div", "outer").child(listening("span", "inner").child("in")).view()
    }
    let mut ui = TestUi::new(app);
    // What the observers tell once they start (`onresize`, `onvisible`).
    ui.until("the observers' first word", || HEARD.with(|h| h.borrow().len()) == 4);
    HEARD.with(|h| h.borrow_mut().clear());
    let names: Vec<&str> =
        EVENTS.iter().map(|&(n, _)| n).filter(|n| !matches!(*n, "mounted" | "doubleclick")).collect();
    // Each as the DOM sends it, then as the other kind: a handler hears
    // both; an outer one only what bubbles.
    ui.eval(&format!(
        "for (const n of {names:?}) for (const bubbles of [false, true])
           document.querySelector('[data-t=inner]').dispatchEvent(new Event(n, {{ bubbles, cancelable: true }}))"
    ));
    ui.until("every event to reach its views", || HEARD.with(|h| h.borrow().len()) >= names.len() * 3);
    let want: Vec<String> =
        names.iter().flat_map(|n| [format!("inner {n}"), format!("inner {n}"), format!("outer {n}")]).collect();
    assert_eq!(HEARD.with(|h| h.take()), want);
}

/// A tenth of a second of silence, as a WAV (8 kHz, 8 bits, mono).
fn silence() -> String {
    use base64::Engine;
    let n = 800u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    for v in [16u32, 1 | 1 << 16, 8000, 8000, 1 | 8 << 16] {
        b.extend(v.to_le_bytes());
    }
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    b.extend(std::iter::repeat_n(128u8, n as usize));
    format!("data:audio/wav;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

#[test]
fn a_media_element_tells_its_load_and_takes_its_properties() {
    fn app() -> View {
        let loaded = signal(|| false);
        let muted = signal(|| true);
        rsx! {
            audio { "data-t": "clip", src: silence(), preload: "auto", muted: true, volume: 0.5, onloadeddata: move |_| loaded.set(true) }
            video { "data-t": "film", muted: muted, playback_rate: 2 }
            span { "data-t": "plain", muted: muted }
            button { "data-t": "loud", onclick: move |_| muted.set(false), "Loud" }
            p { "data-t": "loaded", "{loaded}" }
        }
    }
    let mut ui = TestUi::new(app);
    ui.until_text("loaded", "true");
    assert_eq!(ui.prop("film", "muted"), true, "muted mutes, not only by default");
    assert_eq!(ui.prop("clip", "muted"), true);
    assert_eq!(ui.prop("clip", "volume"), 0.5);
    assert_eq!(ui.prop("film", "playbackRate"), 2);
    assert!(ui.prop("film", "nothing").is_null());
    assert_eq!(ui.attr("plain", "muted").as_deref(), Some(""), "an element without the property takes the attribute");
    ui.click("loud");
    assert_eq!(ui.prop("film", "muted"), false, "a signal's muted follows it");
    assert_eq!(ui.attr("plain", "muted"), None);
}

#[test]
fn a_canvas_gets_webgl() {
    let mut ui = TestUi::new(|| rsx! { canvas { "data-t": "c" } });
    // Each context, or why the page has none (its creation error).
    let gl = "const why = (c, kind) => { let e = 'no context'; c.addEventListener('webglcontextcreationerror', (x) => e = x.statusMessage || e); return c.getContext(kind) ? 'ok' : e; }; \
              [why(document.querySelector('[data-t=c]'), 'webgl2'), why(document.createElement('canvas'), 'webgl')]";
    assert_eq!(ui.eval(gl), serde_json::json!(["ok", "ok"]), "WebGL 2 and 1, drawn by SwiftShader");
}

/// The file `f`'s failure points at (its panic's location).
fn failed_in(f: impl FnOnce()) -> String {
    thread_local!(static AT: std::cell::RefCell<String> = Default::default());
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let was = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |p| {
            AT.set(p.location().map(|l| l.file().to_string()).unwrap_or_default());
            was(p)
        }));
    });
    aio::testing::fails(f);
    AT.take()
}

/// A step that fails points at the test's line, not into aio.
#[test]
fn a_failed_step_points_at_the_test() {
    let mut ui = TestUi::new(counter);
    let short = std::time::Duration::from_millis(50);
    let steps = [
        ("click", failed_in(|| ui.click("nope"))),
        ("text", failed_in(|| _ = ui.text("nope"))),
        ("checked", failed_in(|| _ = ui.checked("add"))),
        ("type_text", failed_in(|| ui.type_text("nope", "x"))),
        ("press", failed_in(|| ui.press("name", "Nokey"))),
        ("chord", failed_in(|| ui.press("name", "hyper+k"))),
        ("scroll", failed_in(|| ui.scroll("rows", 500.0, 0.0))),
        ("eval", failed_in(|| _ = ui.eval("throw new Error('x')"))),
        ("until", failed_in(|| ui.until_within(short, "never", || false))),
        ("until_text", {
            aio::testing::patience_for_this_test(short);
            failed_in(|| ui.until_text("nope", "x"))
        }),
    ];
    for (step, at) in steps {
        assert_eq!(at, file!(), "{step}");
    }
}

#[test]
fn a_wait_that_times_out_names_the_component_still_rendering() {
    static DONE: Global<u32> = Global::new(|| 0);
    #[component]
    fn Field(n: u32) -> View {
        rsx! { p { "field {n}" } }
    }
    fn app() -> View {
        rsx! {
            p { "data-t": "state", "loading" }
            for n in [DONE.get()] { Field { key: n, n } }
        }
    }
    // Each look of the wait remounts the field (a new key). A step as long
    // as the wait itself, as on a slow machine, still names it.
    let patience = std::time::Duration::from_secs(1);
    for step in [std::time::Duration::ZERO, patience] {
        let got = fails(|| {
            let mut ui = TestUi::new(app);
            ui.until_within(patience, "the field to settle", || {
                DONE.set(DONE.get_untracked() + 1);
                std::thread::sleep(step);
                false
            });
        });
        assert!(
            got.contains("waiting for: the field to settle\n  still rendering: Field"),
            "a step of {step:?}: {got}"
        );
    }
    let mut ui = TestUi::new(counter);
    let got = fails(|| ui.until_within(std::time::Duration::from_secs(1), "nothing", || false));
    assert!(!got.contains("still rendering"), "a still page names none: {got}");
}

#[test]
fn views_that_remount_on_their_own_mount_name_the_component() {
    static DONE: Global<u32> = Global::new(|| 0);
    #[component]
    fn Thumb(n: u32) -> View {
        rsx! { img { alt: "", onmounted: move |_| DONE.set(n + 1) } }
    }
    fn app() -> View {
        rsx! { for n in [DONE.get()] { Thumb { key: n, n } } }
    }
    let got = fails(|| _ = TestUi::new(app));
    assert!(got.contains("air: views still drawn again") && got.ends_with("still mounting: Thumb"), "{got}");
}

#[test]
fn views_whose_tasks_never_settle_name_the_component() {
    static DONE: Global<u32> = Global::new(|| 0);
    // Remounts on its own task's end, without the page.
    #[component]
    fn Thumb(n: u32) -> View {
        task(move || async move { DONE.set(n + 1) });
        rsx! { span { "{n}" } }
    }
    fn app() -> View {
        rsx! { for n in [DONE.get()] { Thumb { key: n, n } } }
    }
    let got = fails(|| _ = TestUi::new(app));
    assert!(got.contains("air: tasks still making each other ready") && got.ends_with("still running: Thumb"), "{got}");
}

/// Once virtual, the views' clock stands still but for `advance`: a wait
/// that polls the page (`until`, `until_text`) moves no timer.
#[test]
fn a_wait_after_advance_moves_no_timer() {
    use std::time::Duration;
    fn app() -> View {
        let fired = signal(|| "no");
        let arm = move |_| {
            _ = spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                fired.set("yes");
            });
        };
        rsx! {
            p { "data-t": "fired", {fired.get()} }
            button { "data-t": "arm", onclick: arm, "Arm" }
        }
    }
    let mut ui = TestUi::new(app);
    ui.advance(Duration::ZERO);
    ui.click("arm");
    let start = std::time::Instant::now();
    ui.until_within(Duration::from_millis(600), "a real 600 ms", || start.elapsed() >= Duration::from_millis(600));
    aio::testing::patience_for_this_test(Duration::from_millis(600));
    fails(|| ui.until_text("fired", "never"));
    assert_eq!(ui.text("fired"), "no", "no advance, no timer");
    ui.advance(Duration::from_millis(300));
    assert_eq!(ui.text("fired"), "yes");
}

#[test]
fn a_countdown_on_the_views_clock_moves_with_advance() {
    use aio::ui::clock::{Instant, sleep};
    use std::time::Duration;
    fn app() -> View {
        let left = signal(|| 8u64);
        task(move || async move {
            let start = Instant::now();
            while left.get_untracked() > 0 {
                sleep(Duration::from_millis(250)).await;
                left.set(8u64.saturating_sub((Instant::now() - start).as_secs()));
            }
        });
        rsx! { p { "data-t": "left", "{left}" } }
    }
    let mut ui = TestUi::new(app);
    let t = std::time::Instant::now();
    ui.advance(Duration::from_millis(1300));
    assert_eq!(ui.text("left"), "7");
    ui.advance(Duration::from_secs(10));
    assert_eq!(ui.text("left"), "0");
    assert!(t.elapsed() < Duration::from_secs(5), "virtual: {:?}", t.elapsed());
}

#[test]
fn a_handle_two_showing_elements_share_is_refused_naming_both() {
    fn app() -> View {
        rsx! {
            nav { "data-t": "side", button { "data-t": "fleet", "Fleet" } }
            table { "data-t": "fleet", tr { td { "gpu 1" } } }
            p { "data-t": "note", hidden: true, "old" }
            p { "data-t": "note", "new" }
        }
    }
    let ui = TestUi::new(app);
    let got = fails(|| _ = ui.text("fleet"));
    assert!(
        got.starts_with(r#"2 elements have data-t="fleet": <button> "Fleet" at side/fleet, <table> "gpu 1" (no path of handles names it): give each its own handle"#),
        "{got}"
    );
    assert_eq!(ui.text("side/fleet"), "Fleet", "a path names one");
    assert_eq!(ui.text("note"), "new", "a hidden one doesn't count while one shows");
    assert_eq!(ui.count("[data-t=fleet]"), 2);
    assert!(ui.present("fleet"));
}

fn links() -> View {
    let n = signal(|| 0u32);
    rsx! {
        div { "data-t": "box", onclick: move |_| n += 1,
            a { "data-t": "plain", href: "#plain", "plain" }
            a { "data-t": "routed", href: "#routed", onclick: move |_| {}, "routed" }
            p { "data-t": "n", "{n}" }
        }
    }
}

#[test]
fn a_link_in_a_box_that_hears_clicks_follows_and_one_with_its_own_handler_does_not() {
    let mut ui = TestUi::new(links);
    ui.click("plain");
    assert_eq!(ui.eval("location.hash"), serde_json::json!("#plain"), "the box's handler is not the link's");
    assert_eq!(ui.text("n"), "1", "and the box heard it");
    ui.click("routed");
    assert_eq!(ui.eval("location.hash"), serde_json::json!("#plain"), "a link with a handler is the app's to follow");
}

static LOADED: Global<Option<String>> = Global::new(|| None);

#[component]
fn Proc(pid: u32, data: Option<String>) -> View {
    let shown = data.unwrap_or_else(|| "no data".into());
    rsx! {
        li {
            input { "data-t": "note-{pid}" }
            span { "data-t": "data-{pid}", "{shown}" }
        }
    }
}

/// A row whose props read state takes new props when it changes, drawn in
/// the page's own nodes: the field a person types in keeps its focus and text.
#[test]
fn a_component_taking_new_props_keeps_the_pages_focus_and_typed_text() {
    let mut ui = TestUi::new(|| rsx! { ul { for pid in [1u32] { Proc { key: "{pid}", pid, data: LOADED.get() } } } });
    ui.type_text("note-1", "half a thought");
    ui.run(|| LOADED.set(Some("cpu 5%".into())));
    assert_eq!(ui.text("data-1"), "cpu 5%");
    assert_eq!(ui.focused().as_deref(), Some("note-1"), "the focus stays");
    assert_eq!(ui.value("note-1"), "half a thought", "and what was typed");
}

/// A component drawn again with new props takes them when the page also
/// observes a size (`onresize` anywhere): its text nodes are no observer's.
#[test]
fn a_component_taking_new_props_beside_a_resize_listener_takes_them() {
    let mut ui = TestUi::new(|| {
        rsx! {
            div { onresize: move |_| {} }
            ul { for pid in [1u32] { Proc { key: "{pid}", pid, data: LOADED.get() } } }
        }
    });
    ui.run(|| LOADED.set(Some("cpu 7%".into())));
    assert_eq!(ui.text("data-1"), "cpu 7%");
}

/// A value set by a thread is shown within a frame or so, never held for
/// the 150 ms a background commit may wait; of a burst, the last.
#[test]
fn a_live_value_is_followed_from_any_thread_and_let_go_with_its_view() {
    static LEVEL: aio::ui::LiveValue<u32> = aio::ui::LiveValue::new(1);
    fn meter() -> View {
        let level = LEVEL.follow();
        rsx! { p { "data-t": "level", "{level}" } }
    }
    fn app() -> View {
        let on = signal(|| true);
        rsx! {
            button { "data-t": "hide", onclick: move |_| on.set(false), "Hide" }
            if on.get() { {comp(meter, ())} }
        }
    }
    let mut ui = TestUi::new(app);
    assert_eq!(ui.text("level"), "1");
    for last in [500, 900] {
        std::thread::spawn(move || (0..=last).for_each(|n| LEVEL.set(n))).join().unwrap();
        ui.settle();
        assert_eq!(ui.text("level"), last.to_string(), "the last of a burst");
    }
    ui.click("hide");
    LEVEL.set(3);
    ui.settle();
    assert!(ui.absent("level"));
    assert_eq!(LEVEL.get(), 3);
}

#[path = "common/mod.rs"]
mod test_env;
