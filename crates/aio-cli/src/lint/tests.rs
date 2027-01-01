use super::*;

/// A project in a temp dir: `(path, contents)` pairs.
fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for (p, text) in files {
        let p = d.path().join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

/// `(area, file:line)` of every finding.
fn found(r: &Report) -> Vec<(&'static str, String)> {
    r.issues.iter().map(|i| (i.area, format!("{}:{}", i.file.as_deref().unwrap_or(""), i.line.unwrap_or(0)))).collect()
}

#[test]
fn a_credential_named_cell_field_every_client_gets_is_an_error() {
    let d = project(&[(
        "src/cell.rs",
        r#"
#[aio::cell(persist)]
pub struct Vault {
    pub label: String,
    pub api_key: String,
    #[server]
    pub password: String,
    pub public_key: String,
    /// aio-ok(security): a demo, the words are on the box
    pub mnemonic: String,
}

#[cell(visible = only_mine)]
pub struct Filtered {
    pub private_key: String,
}
"#,
    )]);
    let r = lint(d.path());
    let sec: Vec<_> = r.issues.iter().filter(|i| i.area == "security").collect();
    assert_eq!(sec.len(), 1, "{:?}", r.issues);
    assert_eq!((sec[0].severity, sec[0].line), (Severity::Error, Some(5)));
    assert!(sec[0].message.contains("`Vault` field `api_key`"), "{}", sec[0].message);
    assert!(sec[0].fix.as_deref().unwrap().contains("#[server]"));
}

#[test]
fn a_shared_cell_no_client_may_call_is_a_hint() {
    let cell = |flags: &str, methods: &str, client: &str, above: &str| {
        let d = project(&[(
            "src/cell.rs",
            &format!(
                "{above}\n#[cell({flags})]\npub struct Board {{ pub n: u32 }}\n\n#[{methods}]\nimpl Board {{\n    {client}\n    pub fn add(&mut self) {{ self.n += 1; }}\n    pub fn clear(&mut self) {{ self.n = 0; }}\n}}\n"
            ),
        )]);
        let r = lint(d.path());
        r.issues
            .iter()
            .filter(|i| i.message.contains("no method of it is #[client]"))
            .map(|i| (i.severity, i.line))
            .collect::<Vec<_>>()
    };
    assert_eq!(cell("persist, shared", "methods", "", ""), [(Severity::Hint, Some(3))]);
    assert_eq!(cell("shared", "aio::methods", "#[client]", ""), [], "one is open");
    assert_eq!(cell("shared", "methods", "#[client(role = \"admin\")]", ""), []);
    assert_eq!(cell("shared", "methods(client)", "", ""), [], "all are");
    assert_eq!(cell("persist", "methods", "", ""), [], "not shared");
    assert_eq!(cell("shared", "methods", "", "// aio-ok(cells): clients only read"), []);
}

#[test]
fn a_cells_attribute_is_read_whole_and_public_fields_are_meant() {
    let d = project(&[(
        "src/cell.rs",
        r#"
#[cell(persist(exclude = ["draft"]), id = "board")]
pub struct Kanban {
    pub draft: String,
}

#[cell(id = "kanban")]
pub struct Other {
    #[public]
    pub api_key: String,
}

#[cell(transaction(retries = 3), visible = only_mine)]
pub struct Mine {
    pub token: String,
}
"#,
    )]);
    let r = lint(d.path());
    assert!(r.issues.iter().all(|i| i.area != "security" && i.area != "cells"), "{:?}", r.issues);
}

#[test]
fn code_built_without_tests_is_checked() {
    let d = project(&[(
        "src/lib.rs",
        "#[cfg(not(test))]\npub fn key() -> &'static str { \"AKIAIOSFODNN7EXAMPLE\" }\n#[cfg(any(test, feature = \"x\"))]\npub fn other() -> &'static str { \"AKIAIOSFODNN7EXAMPLF\" }\n",
    )]);
    let r = lint(d.path());
    assert_eq!(found(&r), [("security", "src/lib.rs:2".into()), ("security", "src/lib.rs:4".into())], "{:?}", r.issues);
}

#[test]
fn methods_that_reach_io_the_clock_randomness_or_threads_are_errors() {
    let d = project(&[(
        "src/cell.rs",
        r#"
#[methods]
impl Notes {
    pub fn add(&mut self, cx: &Cx, t: String) -> Result {
        let at = std::time::SystemTime::now();
        let x = std::fs::read_to_string("a");
        let n = rand::random::<u64>();
        std::thread::spawn(|| {});
        let ok = cx.now();
        cx.run(Effect::new("save", move |h| async move { std::fs::write("a", "b").unwrap(); }));
        let later = || Instant::now();
        // aio-ok(cells): read once at boot, never replayed
        let v = std::env::var("X");
        Ok(())
    }
}

impl Plain {
    fn io(&self) { std::fs::read("x"); }
}
"#,
    )]);
    let r = lint(d.path());
    let cells: Vec<_> =
        r.issues.iter().filter(|i| i.area == "cells").map(|i| (i.line.unwrap(), i.message.clone())).collect();
    assert_eq!(cells.iter().map(|c| c.0).collect::<Vec<_>>(), [5, 6, 7, 8, 11], "a closure it keeps too: {cells:?}");
    assert!(cells[0].1.contains("`Notes::add` uses the clock (`std::time::SystemTime::now`)"), "{}", cells[0].1);
    assert!(r.issues.iter().filter(|i| i.area == "cells").all(|i| i.severity == Severity::Error));
    assert!(r.issues[0].fix.as_deref().unwrap().contains("cx.now()"));
}

/// A closure the method runs (an iterator's, one it keeps and calls) is
/// the method's own code; one handed to `Effect::new`, there or kept in a
/// name only ever handed to it, runs after the commit, and an async block
/// is a future: those are effects.
#[test]
fn closures_a_method_runs_are_checked_and_an_effects_are_not() {
    let d = project(&[(
        "src/cell.rs",
        r#"
#[methods]
impl Dice {
    pub fn roll(&mut self, cx: &Cx, n: usize) {
        self.rolls = (0..n).map(|_| rand::random::<u8>()).collect();
        let stamp = || std::time::SystemTime::now();
        self.at = stamp();
        cx.run(Effect::new("save", move |h| {
            let started = std::time::Instant::now();
            async move { std::fs::write("a", "b").unwrap(); }
        }));
        let later = async { std::fs::read("a") };
        let kept = move |h| {
            let started = std::time::Instant::now();
            async move { std::fs::write("b", "c").unwrap(); }
        };
        cx.then(Effect::new("keep", kept));
        let called = || std::time::SystemTime::now();
        cx.run(Effect::new("twice", called));
        self.at = called();
    }
}
"#,
    )]);
    let cells: Vec<_> =
        lint(d.path()).issues.into_iter().filter(|i| i.area == "cells").map(|i| (i.line.unwrap(), i.message)).collect();
    assert_eq!(
        cells.iter().map(|c| c.0).collect::<Vec<_>>(),
        [5, 6, 18],
        "kept for an effect and called too: {cells:?}"
    );
    assert!(cells[0].1.contains("`Dice::roll` uses randomness (`rand::random`)"), "{}", cells[0].1);
    assert!(cells[1].1.contains("uses the clock (`std::time::SystemTime::now`)"), "{}", cells[1].1);
}

#[test]
fn impure_paths() {
    let p = |s: &str| rust::impure(&s.split("::").map(String::from).collect::<Vec<_>>());
    assert_eq!(p("Utc::now"), Some("the clock"));
    assert_eq!(p("chrono::Local::now"), Some("the clock"));
    assert_eq!(p("jiff::Timestamp::now"), Some("the clock"));
    assert_eq!(p("jiff::Zoned::now"), Some("the clock"));
    assert_eq!(p("fastrand::i64"), Some("randomness"));
    assert_eq!(p("Uuid::new_v4"), Some("randomness"));
    assert_eq!(p("aio::uuid_v7"), Some("randomness"));
    assert_eq!(p("tokio::spawn"), Some("a task"));
    assert_eq!(p("fs::write"), Some("file I/O"));
    assert_eq!(p("File::open"), Some("file I/O"));
    assert_eq!(p("Command::new"), Some("network or process I/O"));
    assert_eq!(p("ureq::get"), Some("network or process I/O"));
    assert_eq!(p("std::io::stdin"), Some("terminal I/O"));
    assert_eq!(p("std::process::Command::new"), Some("network or process I/O"));
    let mine = ["Command::Add", "File::new", "crate::File::name"];
    for pure in
        ["Vec::new", "fs", "now", "self::now", "chrono::NaiveDate::from_ymd_opt", "String::from"].iter().chain(&mine)
    {
        assert_eq!(p(pure), None, "{pure}");
    }
}

#[test]
fn hooks_under_a_branch_a_loop_or_a_closure_are_errors() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    let a = use_signal(|| 0);
    if let Some(c) = use_context::<C>() {}
    if a() > 1 {
        let b = use_signal(|| 1);
    }
    for i in 0..3 { use_memo(move || i); }
    let f = move |_| { let s = use_signal(|| 2); };
    let ok = a() > 0 && use_hook(|| true);
    match a() { 0 => {}, _ => { use_effect(|| {}); } }
    rsx! {}
}
fn use_thing() -> Signal<i32> {
    if true { use_signal(|| 0) } else { use_signal(|| 1) }
}
fn helper() { if x { use_signal(|| 0); } }
fn Early(id: Option<u32>) -> Element {
    let a = use_signal(|| 0);
    let f = move || -> Option<u32> { let v = id?; return Some(v); };
    let Some(id) = id else { return rsx! {} };
    let b = use_signal(|| 1);
    rsx! {}
}
fn Tried() -> Element {
    let n = parse()?;
    let fresh = Signal::new(0);
    let kept = use_hook(|| Signal::new(1));
    use_memo(move || n);
    rsx! {}
}
"#,
    )]);
    let r = lint(d.path());
    let lines: Vec<_> = r.issues.iter().filter(|i| i.area == "hooks").map(|i| i.line.unwrap()).collect();
    assert_eq!(lines, [6, 8, 9, 10, 11, 15, 15, 22, 27, 28, 29], "{:?}", r.issues);
    assert!(r.issues.iter().any(|i| i.message.starts_with("`Signal::new` in the body of `Tried` makes a new signal")));
    assert!(r.issues.iter().any(|i| i.message.starts_with("`use_signal` in `App` runs only sometimes")));
}

#[test]
fn rsx_without_accessible_names_is_an_error() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        img { src: "a.png" }
        img { src: "a.png", alt: "" }
        button { onclick: move |_| {} }
        button { "Save" }
        button { aria_label: "Close", "✕" }
        button { {icon()} }
        button { span { class: "icon" } }
        input { r#type: "text" }
        input { }
        input { r#type: "hidden" }
        input { r#type: "{kind}" }
        input { placeholder: "Name" }
        input { "aria-label": "Name" }
        label { "Name" input { } }
        textarea { }
        select { option { "a" } }
        if x { img { src: "b" } } else { img { src: "c", alt: "c" } }
        for i in 0..2 { Card { img { src: "d" } } }
        div { {rsx! { button { } }} }
        img { src: "e", aria_hidden: "true" }
        input { r#type: "image", src: "go.png" }
        input { r#type: "submit" }
        // aio-ok(a11y): a canvas island draws its own label
        button { class: "x" }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let lines: Vec<_> = r.issues.iter().filter(|i| i.area == "a11y").map(|i| i.line.unwrap()).collect();
    assert_eq!(lines, [4, 6, 10, 11, 12, 18, 19, 20, 21, 22, 24], "{:?}", r.issues);
    let msg = |l: usize| r.issues.iter().find(|i| i.line == Some(l)).unwrap().message.clone();
    assert_eq!(msg(4), "<img> has no alt text: screen readers and agents can't name it");
    assert_eq!(msg(6), "<button> has no accessible name: screen readers and agents can't name it");
    assert_eq!(msg(11), "<input> has no label: screen readers and agents can't name it");
}

#[test]
fn a_match_arm_is_linted_as_a_branch() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        match page.get() {
            Page::Home => { img { src: "a.png" } }
            Page::Item(id) if id > 9 => p { key: "{id}", "big" },
            _ => { for x in xs { li { "{x}" } } }
        }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let found: Vec<_> = r.issues.iter().map(|i| (i.area, i.line.unwrap())).collect();
    // The arm's `key:` remakes its `p` when `id` changes: nothing to say.
    assert_eq!(found, [("a11y", 5), ("render", 7)], "{:?}", r.issues);
}

#[test]
fn a_click_without_keys_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        div { onclick: move |_| {}, "Open" }
        li { role: "option", onclick: pick, "A" }
        span { tabindex: 0, onclick: pick, onkeydown: key, "B" }
        button { onclick: pick, "C" }
        a { href: "/d", onclick: pick, "D" }
    }
}
"#,
    )]);
    let r = lint(d.path());
    assert_eq!(found(&r), [("a11y", "src/ui.rs:4".into())], "{:?}", r.issues);
    assert_eq!(r.issues[0].severity, Severity::Warn, "a backdrop's click has Esc elsewhere: advice, not a failure");
    assert!(r.issues[0].message.starts_with("<div> takes clicks but no keys"));
}

#[test]
fn markup_that_does_what_its_author_did_not_mean_is_a_warning() {
    // aio tests/dev-a11y*.test.ts.
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        form { button { "Save" } button { r#type: "button", "Cancel" } }
        button { "Outside a form" }
        a { onclick: go, "Go" }
        a { href: "/x", onclick: go, "X" }
        div { tabindex: 2, role: "button", onkeydown: key, onclick: go, "A" }
        div { tabindex: "0", onkeydown: key, "B" }
        button { aria_hidden: "true", "C" }
        div { aria_hidden: "true", "D" }
        span { aria_disabled: "true", role: "tab", onclick: go, "E" }
        button { aria_disabled: "true", disabled: true, onclick: go, "F" }
        button { aria_disabled: "true", "data-aio-explains": true, onclick: say_why, "F2" }
        div { role: "button", onclick: go, "G" }
        ul { role: "listbox", aria_activedescendant: "o1", onclick: go, "H" }
        div { role: "{r}", onclick: go, "I" }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<(usize, &str)> =
        r.issues.iter().filter(|i| i.area == "a11y").map(|i| (i.line.unwrap(), i.message.as_str())).collect();
    assert_eq!(
        got,
        [
            (4, "<button> in a form without a type submits it"),
            (6, "<a> with onclick and no href can't be focused or announced"),
            (8, "tabindex 2 reorders the whole page's tab sequence"),
            (10, "<button> is aria-hidden but focusable: the keyboard lands on what a reader hides"),
            (12, "<span> is aria-disabled but its onclick still runs"),
            (15, "<div> takes clicks but no keys: keyboard users and agents can't use it"),
        ],
        "{:?}",
        r.issues
    );
    assert!(r.issues.iter().all(|i| i.severity == Severity::Warn));
}

#[test]
fn a_list_item_without_a_key_is_an_error() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        ul {
            for t in todos() { li { "{t.title}" } }
            for t in todos() { li { key: "{t.id}", "{t.title}" } }
            for t in todos() { Row { t } }
            for t in todos() { Row { key: "{t.id}", t } }
        }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), i.message.as_str())).collect();
    assert_eq!(
        got,
        [
            (
                5,
                "<li> in a for loop has no key: its rows are keyed by their place, so a removed, moved or edited row hands its state to the next"
            ),
            (
                7,
                "<Row> in a for loop has no key: its rows are keyed by their place, so a removed, moved or edited row hands its state to the next"
            ),
        ],
        "{:?}",
        r.issues
    );
    // It compiles (rows keyed by their place): a warning, never silent.
    assert!(r.issues.iter().filter(|i| i.area == "render").all(|i| i.severity == Severity::Warn));
}

#[test]
fn aio_ui_hooks_off_the_top_level_are_errors_too() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> View {
    let a = signal(|| 0);
    if a.get() > 1 {
        let b = signal(|| 1);
        effect(move || {});
    }
    let f = move |_| { let m = memo(|| 2); };
    let kept = once(|| Signal::new(1));
    let fresh = Signal::new(0);
    for i in 0..3 { watch(i, |_| {}); }
    rsx! {}
}
"#,
    )]);
    let r = lint(d.path());
    let lines: Vec<_> = r.issues.iter().filter(|i| i.area == "hooks").map(|i| i.line.unwrap()).collect();
    assert_eq!(lines, [5, 6, 8, 10, 11], "{:?}", r.issues);
    assert!(r.issues.iter().any(|i| i.message.starts_with("`signal` in `App` runs only sometimes")));
    assert!(r.issues.iter().any(|i| i.message.starts_with("`Signal::new` in the body of `App` makes a new signal")));
}

#[test]
fn naming_the_renderer_behind_aio_ui_is_an_error() {
    let d = project(&[
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\n\n[dependencies]\naio = { path = \"a\" }\ndioxus = \"0.7\"\n# dioxus = \"0.7\"\ndioxus-document = \"0.7\"\n",
        ),
        (
            "src/ui.rs",
            r#"
use dioxus::prelude::*;
use aio::ui::prelude::*;
fn App() -> View {
    let t = dioxus_document::eval("dioxus.send(1)");
    // dioxus in a comment is prose
    let dioxus = 1;
    rsx! {}
}
"#,
        ),
        ("tests/ui.rs", "use dioxus::prelude::Key;\n"),
    ]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "renderer").map(|i| (i.file.clone().unwrap(), i.line.unwrap())).collect();
    let at = |f: &str, l: usize| (f.to_string(), l);
    let (path, script) = (at("src/ui.rs", 5), at("src/ui.rs", 5));
    assert_eq!(
        got,
        [at("Cargo.toml", 6), at("Cargo.toml", 8), at("src/ui.rs", 2), path, script, at("tests/ui.rs", 1)],
        "{:?}",
        r.issues
    );
    assert!(r.issues.iter().all(|i| i.area != "renderer" || i.severity == Severity::Error));
    assert!(r.issues.iter().any(|i| i.message.contains("its page object is `aio`")), "a page script's dioxus.send");
}

#[test]
fn a_for_loop_over_a_block_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        ul {
            for t in todos() { { let n = t.n; rsx! { li { key: "{t.id}", "{n}" } } } }
            {todos().into_iter().map(|t| rsx! { li { key: "{t.id}", "{t.n}" } })}
        }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> = r.issues.iter().filter(|i| i.area == "render").map(|i| i.line.unwrap()).collect();
    assert_eq!(got, [5], "{:?}", r.issues);
    assert!(r.issues[0].message.contains("keys nothing"), "{:?}", r.issues);
}

#[test]
fn a_key_on_a_rows_later_node_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        for g in groups() {
            if g.first { h2 { "{g.name}" } }
            Row { key: "{g.id}", g }
        }
        for g in groups() {
            Fragment { key: "{g.id}", if g.first { h2 { "{g.name}" } } Row { g } }
        }
        if open() { Dialog { key: "{open_id()}" } }
        for k in [open_id()] { Dialog { key: "{k}" } }
        ul { li { key: "{x}" } }
        {items().map(|t| rsx! { li { key: "{t.id}", "{t.name}" } })}
    }
}

fn Avatar(src: String) -> Element {
    let rows: Vec<_> = items().iter().map(|t| rsx! { li { key: "{t.id}" } }).collect();
    rsx! { img { key: "{src}", src: "{src}", alt: "" } }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), i.message.as_str())).collect();
    assert_eq!(
        got,
        [(
            6,
            "key on <Row>, not its row's first node: it keys no row (the first node keys the row), it makes <Row> \
             again when it changes"
        )],
        "a key in no list remounts what it is on, no warning: {:?}",
        r.issues
    );
}

#[test]
fn a_literal_handle_on_two_elements_that_show_together_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> View {
    rsx! {
        nav { button { "data-t": "fleet", "Fleet" } }
        table { "data-t": "fleet" }
        if open() { p { "data-t": "note" } } else { p { "data-t": "note" } }
        match tab() { Tab::A => { Card { "data-t": "card" } } _ => { Card { "data-t": "card" } } }
        for r in rows() { li { key: "{r.id}", "data-t": "row" } }
        p { "data-t": "row-{n}" }
        p { "data-t": "row-{n}" }
    }
}

fn Other() -> View {
    rsx! { Card { "data-t": "card" } }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), i.message.as_str())).collect();
    assert_eq!(
        got,
        [(5, "data-t \"fleet\" is on 2 elements that show together: a test naming it can't tell them apart")],
        "{:?}",
        r.issues
    );
}

#[test]
fn drag_data_set_in_a_views_dragstart_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        div { draggable: true, ondragstart: move |e| { _ = e.data_transfer().set_data("text/plain", "a"); }, "A" }
        div { draggable: true, "data-drag": "b", ondragstart: move |_| log("b"), "B" }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), i.fix.clone())).collect();
    assert_eq!(got.len(), 1, "{:?}", r.issues);
    assert_eq!(got[0].0, 4);
    assert!(got[0].1.as_deref().is_some_and(|f| f.contains("data-drag")), "{got:?}");
}

#[test]
fn a_property_no_attribute_sets_is_a_warning_and_one_air_sets_is_not() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn App() -> Element {
    rsx! {
        video { src_object: stream, muted: true, volume: 0.5, current_time: 3 }
        p { "textContent": "hi" }
    }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> =
        r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), i.message.as_str())).collect();
    assert_eq!(got.len(), 2, "{:?}", r.issues);
    assert_eq!(got[0].0, 4);
    assert!(got[0].1.contains("srcObject") && got[1].1.contains("textContent"), "{got:?}");
}

#[test]
fn a_signal_read_kept_through_a_block_that_writes_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
fn on_key(k: Key) {
    if k == Key::Escape {
    } else if let Some(id) = TOAST.read_untracked().as_ref().map(|t| t.id) {
        dismiss(id);
    }
    while let Some(n) = queue.write().pop() { log(n) }
    match MODE.read().kind { Kind::A => *MODE.write() = Mode::B, _ => {} }
    let id = TOAST.read_untracked().as_ref().map(|t| t.id);
    if let Some(id) = id { dismiss(id) }
    if let Some(t) = TOAST.read().as_ref() { let _ = Some(t.id); }
    if let Some(t) = TOAST.cloned() { dismiss(t.id) }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> = r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), &i.message)).collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [4, 7, 8], "{:?}", r.issues);
    assert!(
        got[0].1.contains("`TOAST.read_untracked()` in this `if let`") && got[0].1.contains("`dismiss()`"),
        "{}",
        got[0].1
    );
    // It says why it took the value for a signal, and what to write if it isn't one.
    assert!(got[0].1.contains("taken for a signal's guard: an argument-less `.read_untracked()`"), "{}", got[0].1);
    let fix = r.issues.iter().find(|i| i.area == "render").and_then(|i| i.fix.as_deref()).unwrap_or_default();
    assert!(fix.contains("take the value first") && fix.contains("aio-ok(render)"), "{fix}");
}

/// A parser's cursor in a crate with no aio-rs (an emulator's crate):
/// `.peek()` is no signal's (air has none), and the view checks don't run
/// on a crate that can't hold views.
const CURSOR: &str = r#"
impl Parser {
    fn ws(&mut self) {
        while let Some(c) = self.peek() { self.bump(c) }
        while let Some(t) = self.toks.peek() { self.take(t) }
        while let Some(b) = self.read() { self.push(b) }
    }
}
fn use_buffer() { if x { let _ = signal(|| 0); } }
fn table() -> View { rsx! { for r in rows { tr { "{r}" } } } }
"#;

#[test]
fn view_checks_run_only_on_crates_that_can_hold_views() {
    let lib = |deps: &str| format!("[package]\nname = \"x\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}\n");
    let render = |files: &[(&str, &str)]| {
        let r = lint(project(files).path());
        let mut got: Vec<_> = r
            .issues
            .iter()
            .filter(|i| ["render", "hooks"].contains(&i.area))
            .map(|i| i.file.clone().unwrap())
            .collect();
        got.dedup();
        got
    };
    // A pure library: nothing.
    assert!(render(&[("sim/Cargo.toml", &lib("")), ("sim/src/lib.rs", CURSOR)]).is_empty());
    // Its own `self.peek()`/`self.read()` are no signal's anywhere: the
    // hook and the keyless row are found in a crate on aio-rs.
    let found = lint(
        project(&[
            ("app/Cargo.toml", &lib("aio = { package = \"aio-rs\", version = \"0.5\" }")),
            ("app/src/lib.rs", CURSOR),
        ])
        .path(),
    );
    let areas: Vec<_> = found
        .issues
        .iter()
        .filter(|i| ["render", "hooks"].contains(&i.area))
        .map(|i| (i.area, i.line.unwrap()))
        .collect();
    assert_eq!(areas, [("hooks", 9), ("render", 10)], "{:?}", found.issues);
    // On aio-rs by every road: renamed, the workspace's, through a path
    // crate of the app; air too; an example by a dev-dependency; no manifest.
    let ws = "[workspace]\nmembers = [\"app\", \"views\"]\n\n[workspace.dependencies]\nui = { package = \"aio-rs\", path = \"aio\" }\n";
    for files in [
        vec![
            ("app/Cargo.toml", lib("air = { package = \"aio-rs-air\", version = \"0.5\" }")),
            ("app/src/lib.rs", CURSOR.into()),
        ],
        vec![
            ("Cargo.toml", ws.into()),
            ("app/Cargo.toml", lib("ui = { workspace = true }")),
            ("app/src/lib.rs", CURSOR.into()),
        ],
        vec![
            ("Cargo.toml", ws.into()),
            ("views/Cargo.toml", lib("ui.workspace = true")),
            ("app/Cargo.toml", lib("views = { path = \"../views\" }")),
            ("app/src/lib.rs", CURSOR.into()),
        ],
        vec![
            ("app/Cargo.toml", lib("") + "\n[dev-dependencies]\naio-rs = \"0.5\"\n"),
            ("app/examples/demo.rs", CURSOR.into()),
        ],
        vec![("src/lib.rs", CURSOR.into())],
    ] {
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        assert_eq!(render(&files).len(), 1, "{files:?}");
    }
    // A dev-dependency alone gives a library's own source no views.
    assert!(
        render(&[
            ("sim/Cargo.toml", &(lib("") + "\n[dev-dependencies]\naio-rs = \"0.5\"\n")),
            ("sim/src/lib.rs", CURSOR)
        ])
        .is_empty()
    );
    // `ax dev`'s check of a saved file takes the same gate.
    let d = project(&[
        ("sim/Cargo.toml", &lib("")),
        ("sim/src/lib.rs", CURSOR),
        ("app/Cargo.toml", &lib("aio-rs = \"0.5\"")),
        ("app/src/lib.rs", CURSOR),
    ]);
    let saved = changed(&[d.path().join("sim/src/lib.rs"), d.path().join("app/src/lib.rs")], d.path());
    assert!(!saved.is_empty() && saved.iter().all(|l| l.contains("app/src/lib.rs")), "{saved:?}");
}

#[test]
fn a_kit_tab_id_equal_to_a_data_t_of_its_view_is_a_warning() {
    let d = project(&[(
        "src/ui.rs",
        r#"
#[component]
fn Gpu() -> View {
    let tabs = vec![Tab::new("gpu", "GPU", rsx! { p { "data-t": "gpu-panel" } }), Tab::new("cpu", "CPU", rsx! {})];
    rsx! {
        Tabs { tabs: tabs }
        Select { "data-t": "gpu" }
        Tabs { tabs: vec![aio::kit::Tab::new("log", "Log", rsx! { pre { "data-t": "log" } })] }
        p { "data-t": "cpu-load" }
    }
}

#[component]
fn Other() -> View {
    rsx! { p { "data-t": "cpu" } }
}
"#,
    )]);
    let r = lint(d.path());
    let got: Vec<_> = r
        .issues
        .iter()
        .filter(|i| i.message.contains("kit Tab"))
        .map(|i| (i.line.unwrap(), i.message.as_str()))
        .collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [7, 8], "{:?}", r.issues);
    assert!(
        got[0].1.starts_with("data-t \"gpu\" is also the id of a kit Tab in this view (Tab::new(\"gpu\", …))"),
        "{}",
        got[0].1
    );
    assert!(got[1].1.contains("\"log\""), "a tab's panel shows with its tab list: {}", got[1].1);
}

#[test]
fn credentials_in_source_and_assets() {
    let d = project(&[
        (
            "src/lib.rs",
            "pub const API_KEY: &str = \"0123456789abcdef\";\npub fn f() -> &'static str { \"AKIAIOSFODNN7EXAMPLE\" }\n#[cfg(test)]\nmod t { const PASSWORD: &str = \"hunter22\"; }\n",
        ),
        ("assets/config.json", "{\"token\": \"abcdefghij0123456789xyz\"}\n"),
        ("aio.toml", "[app]\nid = \"demo\"\nname = \"Demo\"\n"),
        ("tests/fixture.json", "{\"token\": \"abcdefghij0123456789xyz\"}\n"),
        ("tests/it.rs", "const PASSWORD: &str = \"hunter22\";\n#[test]\nfn t() { assert_eq!(PASSWORD.len(), 8) }\n"),
        ("assets/logo.png", "\u{0}\u{159}PNG"),
    ]);
    let r = lint(d.path());
    assert_eq!(
        found(&r),
        [
            ("security", "assets/config.json:1".into()),
            ("security", "src/lib.rs:1".into()),
            ("security", "src/lib.rs:2".into())
        ],
        "{:?}",
        r.issues
    );
    assert_eq!(r.issues[2].severity, Severity::Error, "a known key format is no guess");
    assert!(r.passed.contains(&"aio.toml: app demo".to_string()), "{:?}", r.passed);
    assert_eq!(r.tests, 1);
}

#[test]
fn a_bad_aio_toml_and_a_committed_env_file() {
    let d = project(&[("aio.toml", "[app]\nname = \"No id\"\n"), (".env", "TOKEN=x\n"), (".gitignore", "target\n")]);
    let r = lint(d.path());
    let areas: Vec<_> = r.issues.iter().map(|i| (i.area, i.severity)).collect();
    assert!(areas.contains(&("config", Severity::Error)), "{:?}", r.issues);
    assert!(areas.contains(&("security", Severity::Warn)), "{:?}", r.issues);
    std::fs::write(d.path().join(".gitignore"), "target\n.env\n").unwrap();
    assert!(!lint(d.path()).issues.iter().any(|i| i.area == "security"));
}

/// What git ignores is never read; a big file (an island's bundle) is
/// read as any other, with no "not checked" note.
#[test]
fn ignored_files_are_left_out_and_big_ones_checked() {
    let key = "const k = \"AKIA0123456789ABCDEF\";\n";
    let big = format!("{}{key}", "x;\n".repeat(600_000));
    let d = project(&[(".gitignore", "harness/\n"), ("harness/build-1.js", key), ("assets/bundle.js", &big)]);
    let Ok(git) = std::process::Command::new("git").arg("-C").arg(d.path()).args(["init", "-q"]).status() else {
        eprintln!("no git on this machine: what it ignores can't be tested");
        return;
    };
    assert!(git.success());
    let r = lint(d.path());
    assert_eq!(found(&r), [("security", "assets/bundle.js:600001".into())], "{:?}", r.issues);
}

/// With no git installed nothing is taken for ignored: every file is read.
#[test]
fn with_no_git_every_file_is_read() {
    let d = project(&[(".gitignore", "a.txt\n"), ("a.txt", "x")]);
    assert!(git_ignored("no-such-git-here", d.path(), &["a.txt".into()]).is_empty());
}

#[test]
fn duplicate_cell_ids_and_untested_cells() {
    let d = project(&[
        ("src/a.rs", "#[cell]\npub struct TodoList { pub n: u32 }\n"),
        (
            "src/b.rs",
            "#[aio::cell(id = \"todo_list\")]\npub struct Other { pub n: u32 }\n#[cell(persist)]\npub struct Lone { pub n: u32 }\n",
        ),
        ("tests/cells.rs", "#[test]\nfn t() { let h = Handle::<TodoList>::open(p); let o = Other::default(); }\n"),
    ]);
    let r = lint(d.path());
    let dup = r.issues.iter().find(|i| i.area == "cells").unwrap();
    assert_eq!((dup.severity, dup.file.as_deref(), dup.line), (Severity::Error, Some("src/b.rs"), Some(2)));
    assert!(dup.message.contains("`Other` has the id `todo_list` of `TodoList` (src/a.rs:2)"), "{}", dup.message);
    let hints: Vec<_> = r.issues.iter().filter(|i| i.severity == Severity::Hint).map(|i| i.message.as_str()).collect();
    assert_eq!(
        hints,
        [
            "no test names cell `Lone`",
            "no test keeps the shape cell `Lone` saves: a renamed field starts empty in the next release"
        ]
    );
    std::fs::write(
        d.path().join("tests/shape.rs"),
        "#[test]\nfn s() { aio::testing::saved_shape(\"s.json\").cell::<Lone>().check(); }\n",
    )
    .unwrap();
    assert!(lint(d.path()).issues.iter().all(|i| i.severity != Severity::Hint), "both said by the one test");
    assert_eq!((r.cells, r.tests), (3, 1));
}

#[test]
fn a_mostly_transient_cell_that_logs_its_calls_is_a_hint() {
    let cell = |flags: &str, live: usize| {
        let fields: String = (0..live).map(|i| format!("#[transient] pub l{i}: u32, ")).collect();
        format!("#[cell({flags})]\npub struct Probe {{ pub kept: u32, pub more: u32, {fields} }}\n")
    };
    let hints = |src: String| {
        let d = project(&[("src/a.rs", &src)]);
        lint(d.path())
            .issues
            .into_iter()
            .filter(|i| i.area == "perf" || i.area == "state")
            .map(|i| i.message)
            .collect::<Vec<_>>()
    };
    let said = hints(cell("persist", 3));
    assert!(said.len() == 1 && said[0].starts_with("cell `Probe`: 3 of its 5 fields are #[transient]"), "{said:?}");
    let one = hints(cell("persist", 1));
    assert_eq!(one.len(), 1, "even one live field is hinted: {one:?}");
    for fine in [cell("persist, log_changes", 5), cell("persist = false", 5)] {
        assert!(hints(fine.clone()).is_empty(), "{fine}");
    }
    let live = "#[cell(persist)]\npub struct Probe { pub kept: u32, pub sig: Signal<u32> }\n";
    let said = hints(live.into());
    assert!(said.len() == 1 && said[0].contains("sig: Signal"), "{said:?}");
}

#[test]
fn a_file_that_does_not_parse_is_said_not_skipped() {
    let r = lint(project(&[("src/lib.rs", "fn broken( {")]).path());
    assert_eq!(r.issues[0].area, "scan");
    assert!(r.issues[0].message.starts_with("not checked"));
}

#[test]
fn build_output_dot_dirs_and_test_modules_are_not_app_code() {
    let d = project(&[
        ("target/x.rs", "const PASSWORD: &str = \"hunter22\";"),
        (".git/x.toml", "password = \"hunter22\""),
        (
            "src/lib.rs",
            "#[cfg(test)]\nmod tests { #[test] fn a() { assert!(1 < 2) } #[aio::test] fn b() { assert!(1 < 2) } fn App() -> Element { rsx! { img {} } } }\n",
        ),
        ("src/tests.rs", "fn x() -> Element { rsx! { img {} } }"),
    ]);
    let r = lint(d.path());
    assert!(r.issues.is_empty(), "{:?}", r.issues);
    assert_eq!((r.files, r.tests), (2, 2));
}

#[test]
fn the_marker_needs_a_reason_its_area_and_no_blank_line() {
    fn l(s: &str) -> Vec<&str> {
        s.lines().collect()
    }
    assert!(suppressed(&l("x // aio-ok: why"), 0, "a11y"));
    assert!(suppressed(&l("// aio-ok(a11y): why\nx"), 1, "a11y"));
    assert!(suppressed(&l("// aio-ok(cells, a11y): why\n#[attr]\n/// doc\nx"), 3, "a11y"));
    assert!(!suppressed(&l("// aio-ok(cells): why\nx"), 1, "a11y"), "another area's");
    assert!(!suppressed(&l("// aio-ok\nx"), 1, "a11y"), "no reason");
    assert!(!suppressed(&l("// aio-ok:   \nx"), 1, "a11y"), "an empty reason");
    assert!(!suppressed(&l("// aio-ok: why\n\nx"), 2, "a11y"), "a blank line ends the block");
    assert!(!suppressed(&l("// aio-ok: why\nlet y = 1;\nx"), 2, "a11y"), "code ends the block");
    assert!(!suppressed(&l("x // no-aio-ok: why"), 0, "a11y"), "a word, not a substring");
    assert!(suppressed(&l("# aio-ok(security): a public demo key\ntoken = \"…\""), 1, "security"));
}

#[test]
fn clippy_json_becomes_findings_once_each_in_the_project() {
    let root = Path::new("/ws");
    let msg = |level: &str, file: &str, code: &str| {
        serde_json::json!({"reason": "compiler-message", "message": {"level": level, "message": "m", "code": {"code": code},
            "spans": [{"file_name": file, "line_start": 3, "is_primary": true}]}})
        .to_string()
    };
    let out = [
        msg("warning", "app/src/lib.rs", "clippy::dbg_macro"),
        msg("warning", "app/src/lib.rs", "clippy::dbg_macro"),
        msg("error", "app/src/ui.rs", "unused_imports"),
        msg("note", "app/src/ui.rs", ""),
        msg("warning", "other/src/lib.rs", "clippy::todo"),
        r#"{"reason":"compiler-artifact"}"#.into(),
        r#"{"reason":"compiler-message","message":{"level":"warning","message":"2 warnings emitted","spans":[]}}"#
            .into(),
        "not json".into(),
    ]
    .join("\n");
    let got = clippy_issues(&out, root, &root.join("app"));
    assert_eq!(
        got.iter().map(|i| (i.severity, i.area, i.file.clone().unwrap(), i.fix.clone().unwrap())).collect::<Vec<_>>(),
        [
            (Severity::Warn, "clippy", "src/lib.rs".into(), "see clippy::dbg_macro".into()),
            (Severity::Error, "rustc", "src/ui.rs".into(), "see unused_imports".into()),
        ]
    );
    // An error whose fix is aio's says it instead.
    let page = serde_json::json!({"reason": "compiler-message", "message": {"level": "error",
        "message": "cannot find function `part` in this scope", "code": {"code": "E0425"},
        "spans": [{"file_name": "app/src/page.rs", "line_start": 4, "is_primary": true}]}});
    let fix = clippy_issues(&page.to_string(), root, &root.join("app")).remove(0).fix.unwrap();
    assert!(fix.contains("use crate::prelude::*;"), "{fix}");
}

#[test]
fn json_has_aios_shape_and_human_hides_hints_on_request() {
    let r = Report {
        issues: vec![
            Issue::new(Severity::Error, "a11y", "e".into(), "src/a.rs", 2).fix("f"),
            Issue::new(Severity::Hint, "testing", "h".into(), "src/a.rs", 0),
        ],
        passed: vec!["ok".into()],
        files: 3,
        cells: 1,
        tests: 0,
    };
    let v = json(&r);
    assert_eq!(v["stats"], serde_json::json!({"filesScanned": 3, "cellsFound": 1, "testsFound": 0}));
    assert_eq!(v["summary"], serde_json::json!({"errors": 1, "warnings": 0, "hints": 1}));
    assert_eq!(
        v["issues"][0],
        serde_json::json!({"severity": "error", "area": "a11y", "message": "e", "file": "src/a.rs", "line": 2, "fix": "f"})
    );
    assert_eq!(v["issues"][1].get("line"), None);
    let h = human(&r, Path::new("/p"), true);
    assert!(h.contains("✗ error src/a.rs:2  [a11y] e\n      fix: f") && h.contains("✓ ok"), "{h}");
    assert!(!h.contains("[testing]") && h.contains("1 error · 0 warnings · 1 hint (hidden"), "{h}");
    assert!(human(&r, Path::new("/p"), false).contains("[testing] h"));
}

#[test]
fn usage_errors_exit_2_and_a_missing_dir_exits_1() {
    let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(main(&a(&["--safefix"])), ExitCode::from(2));
    assert_eq!(main(&a(&["a", "b"])), ExitCode::from(2));
    let d = project(&[("f.txt", "")]);
    assert_eq!(main(&a(&[d.path().join("f.txt").to_str().unwrap()])), ExitCode::from(2));
    assert_eq!(main(&a(&[d.path().join("none").to_str().unwrap()])), ExitCode::FAILURE);
    assert_eq!(main(&a(&["--help"])), ExitCode::SUCCESS);
}

#[test]
fn the_usage_lists_every_flag() {
    for f in super::FLAGS.iter().filter(|f| **f != "--help") {
        assert!(super::USAGE.lines().next().unwrap().contains(f), "{f} missing from the usage line");
    }
}

#[test]
fn exit_is_1_on_errors_only() {
    let a = |p: &Path| vec![p.to_string_lossy().into_owned(), "--no-clippy".into(), "--json".into()];
    let bad = project(&[("Cargo.toml", ""), ("src/ui.rs", "fn A() -> Element { rsx! { img {} } }")]);
    assert_eq!(main(&a(bad.path())), ExitCode::FAILURE);
    let hinted = project(&[("Cargo.toml", ""), ("src/a.rs", "#[cell]\npub struct Lone { pub n: u32 }")]);
    assert_eq!(main(&a(hinted.path())), ExitCode::SUCCESS);
    // ax's global --text and --quiet, as every verb takes them (a script adds them to each).
    let plain = |p: &Path, f: &str| vec![p.to_string_lossy().into_owned(), "--no-clippy".into(), f.into()];
    for f in ["--text", "--quiet"] {
        assert_eq!(main(&plain(hinted.path(), f)), ExitCode::SUCCESS, "{f}");
        assert_eq!(main(&plain(bad.path(), f)), ExitCode::FAILURE, "{f}");
    }
}

#[test]
fn the_project_is_the_nearest_cargo_toml() {
    let d = project(&[("app/Cargo.toml", ""), ("app/src/ui/x.rs", ""), (".git/HEAD", "")]);
    assert_eq!(project_root(&d.path().join("app/src/ui")), d.path().join("app"));
    assert_eq!(project_root(&d.path().join("app")), d.path().join("app"));
    let none = project(&[("x/y.rs", ""), (".git/HEAD", "")]);
    assert_eq!(project_root(&none.path().join("x")), none.path().join("x"), "stops at the repository root");
}

#[test]
fn page_css_kept_in_a_hook_is_an_error_because_edits_never_show() {
    let d = project(&[(
        "src/lib.rs",
        r#"
#[component]
pub fn App() -> View {
    let css = once(|| aio::ui::page_css(&[CSS], false));
    let live = aio::use_css!(false; "assets/style.css");
    let fine = aio::ui::page_css(&[CSS], false);
    let n = once(|| 1);
    let old = use_hook(|| aio::ui::page_css(&[CSS], false));
    rsx! { style { {css} } }
}
"#,
    )]);
    let r = lint(d.path());
    let stale: Vec<_> = r.issues.iter().filter(|i| i.message.contains("made in `once`")).collect();
    assert_eq!(stale.len(), 2, "{:?}", r.issues);
    assert_eq!((stale[0].severity, stale[0].line, stale[1].line), (Severity::Error, Some(4), Some(8)));
    assert!(stale[0].fix.as_deref().unwrap().contains("aio::use_css!"));
}

const OLD_ROOT: &str = r#"[package]
name = "sky"

[dependencies]
aio = { package = "aio-rs", path = "../aio/crates/aio", default-features = false, features = ["kit"] }
dioxus = { version = "=0.7.10" }

[dev-dependencies]
aio = { package = "aio-rs", path = "../aio/crates/aio", default-features = false, features = ["testing"] }

[profile.release]
lto = true
"#;

const OLD_APP: &str = r#"[package]
name = "sky-app"

[dependencies]
app = { package = "sky", path = ".." }
aio = { package = "aio-rs", path = "../../aio/crates/aio", default-features = false }

# build.rs parses aio.toml: the binary holds it, without a TOML parser.
[build-dependencies]
aio = { package = "aio-rs", path = "../../aio/crates/aio", default-features = false }
"#;

const OLD_BUILD: &str =
    "// aio.toml, parsed as the app builds.\nfn main() {\n    aio::config::build(\"../aio.toml\");\n}\n";

#[test]
fn an_app_of_the_older_layout_is_told_and_moved_by_fix() {
    let main = "fn main() -> std::io::Result<()> {\n    let cfg = aio::config!()?;\n    Ok(())\n}\n";
    let d = project(&[
        ("Cargo.toml", OLD_ROOT),
        ("app/Cargo.toml", OLD_APP),
        ("app/build.rs", OLD_BUILD),
        ("app/src/main.rs", main),
    ]);
    let r = lint(d.path());
    let got: Vec<_> = found(&r).into_iter().filter(|(a, _)| *a == "migrate").map(|(_, at)| at).collect();
    assert_eq!(got, ["app/Cargo.toml:10", "app/build.rs:1", "app/src/main.rs:2"], "{:?}", r.issues);
    assert!(r.issues.iter().filter(|i| i.area == "migrate").all(|i| i.fix.as_deref() == Some("ax lint --fix")));

    let files = |d: &Path| {
        let mut v = Vec::new();
        walk(d, &mut v);
        v
    };
    assert_eq!(layout::fix(d.path(), &files(d.path()), true).unwrap().len(), 3);
    let read = |p: &str| std::fs::read_to_string(d.path().join(p)).unwrap();
    assert_eq!(read("app/src/main.rs"), main.replace("aio::config!()?", "aio::config!()"));
    assert_eq!(read("Cargo.toml"), OLD_ROOT, "the tests' `testing` dev-dependency is today's layout");
    assert_eq!(
        read("app/Cargo.toml"),
        "[package]\nname = \"sky-app\"\n\n[dependencies]\napp = { package = \"sky\", path = \"..\" }\naio = { package = \
         \"aio-rs\", path = \"../../aio/crates/aio\", default-features = false }\n"
    );
    assert!(!d.path().join("app/build.rs").exists());
    assert!(lint(d.path()).issues.iter().all(|i| i.area != "migrate"), "nothing left to move");
    assert!(layout::fix(d.path(), &files(d.path()), true).unwrap().is_empty(), "a second --fix does nothing");
}

#[test]
fn a_build_rs_that_does_more_than_parse_aio_toml_is_left_alone() {
    assert!(layout::old_build_rs(OLD_BUILD));
    assert!(!layout::old_build_rs("fn main() {\n    aio::config::build(\"../aio.toml\");\n    cc::Build::new();\n}\n"));
    assert!(!layout::old_build_rs("fn main() { println!(\"cargo::rerun-if-changed=x\"); }"));
    let kept = "[dev-dependencies]\naio = { package = \"aio-rs\", path = \"a\", features = [\"video\", \"kit\"] }\n";
    assert_eq!(
        layout::migrate_manifest(kept, false).as_deref(),
        Some("[dev-dependencies]\naio = { package = \"aio-rs\", path = \"a\", features = [\"kit\"] }\n")
    ); // Nothing to migrate: as it is (cargo new's empty [dependencies], CRLF).
    assert_eq!(layout::migrate_manifest("[package]\nname = \"x\"\n\n[dependencies]\n", false), None);
    let own = "[package]\nname = \"x\"\n\n[build-dependencies]\naio = { package = \"aio-rs\", version = \"1\" }\n";
    assert_eq!(layout::migrate_manifest(own, true), None, "its own build.rs uses it");
    let d = tempfile::tempdir().unwrap();
    let files = [d.path().join("build.rs"), d.path().join("Cargo.toml")];
    std::fs::write(&files[0], "fn main() {\n    aio::config::build(\"../aio.toml\");\n    cc::Build::new();\n}\n")
        .unwrap();
    std::fs::write(&files[1], own).unwrap();
    assert!(layout::fix(d.path(), &files, true).unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), own);
    assert_eq!(layout::migrate_manifest("[package]\r\nname = \"x\"\r\n", false), None);
    let crlf =
        "[package]\r\nname = \"x\"\r\n\r\n[build-dependencies]\r\naio = { package = \"aio-rs\", path = \"a\" }\r\n";
    assert_eq!(layout::migrate_manifest(crlf, false).as_deref(), Some("[package]\r\nname = \"x\"\r\n"));
}

#[test]
fn a_typed_newline_is_told_it_no_longer_presses_enter() {
    let src = "fn t(ui: &mut TestUi) {\n    ui.set_value(\"a\", \"x\\n\");\n    ui.type_text(\"a\", \"x\");\n}\n";
    let d = project(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("tests/ui.rs", src)]);
    let r = lint(d.path());
    let got: Vec<_> = found(&r).into_iter().filter(|(a, _)| *a == "migrate").map(|(_, at)| at).collect();
    assert_eq!(got, ["tests/ui.rs:2"], "{:?}", r.issues);
    // aio's `am migrate --tests`: the test shapes alone.
    let shapes: Vec<&Issue> = r.issues.iter().filter(|i| test_shape(i)).collect();
    assert_eq!(shapes.len(), 1, "{:?}", r.issues);
}

#[test]
fn from_a_version_only_what_changed_after_it() {
    // aio's `am migrate --from`: an app made with a release has its layout
    // and the paths renamed before it.
    let src = "fn f() {\n    let _ = aio::retry;\n}\n";
    let d = project(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("src/lib.rs", src)]);
    let found = |from| breaks_found(&crate::breaks::plan(d.path(), &rows(from)).0, "ax lint --fix");
    assert_eq!(found(None).len(), 1);
    assert_eq!(found(Some("0.0.9")).len(), 1);
    assert!(found(Some(layout::SINCE)).is_empty(), "made with it: nothing to move");
    let old = "[package]\nname = \"x\"\n[build-dependencies]\naio = { package = \"aio-rs\", path = \"a\" }\n";
    let d = project(&[("Cargo.toml", old)]);
    let before = migrate_from(lint(d.path()).issues, "0.0.9").unwrap();
    assert!(!before.is_empty() && before.iter().all(|i| i.area == "migrate"), "{before:?}");
    assert!(migrate_from(lint(d.path()).issues, layout::SINCE).unwrap().is_empty());
    assert!(migrate_from(vec![], "soon").unwrap_err().contains("an aio-rs version"));
}

#[test]
fn renamed_paths_are_told_and_moved_by_fix() {
    let old = "use aio::testing::Call;\nfn f() {\n    let _d = aio::hold::deciding();\n    let _ = aio::retry;\n    let _ = (aio::retry_later, aio::retry);\n    let _ = Call::new();\n}\n";
    let d = project(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("src/lib.rs", old)]);
    let plan = crate::breaks::plan(d.path(), &rows(None)).0;
    let got: Vec<_> = breaks_found(&plan, "ax lint --fix").into_iter().map(|i| (i.line, i.fix, i.fixable)).collect();
    let fix = (Some("ax lint --fix".to_string()), Some("--fix"));
    assert_eq!(got, [1, 3, 4, 5].map(|l| (Some(l), fix.0.clone(), fix.1)), "a longer name is not a rename");
    let dir = d.path().to_string_lossy().into_owned();
    assert_eq!(main(&[dir, "--fix".into(), "--no-clippy".into(), "--quiet".into()]), ExitCode::SUCCESS);
    assert_eq!(
        std::fs::read_to_string(d.path().join("src/lib.rs")).unwrap(),
        "use aio::testing::RandomCall as Call;\nfn f() {\n    let _d = aio::deciding::start();\n    let _ = aio::effect::retry;\n    let _ = (aio::retry_later, aio::effect::retry);\n    let _ = Call::new();\n}\n"
    );
}

#[test]
fn build_folders_are_left_out_and_folders_named_like_them_are_not() {
    let d = project(&[
        ("src/targeting/a.rs", ""),
        ("target/debug/b.rs", ""),
        ("target-wasm/CACHEDIR.TAG", ""),
        ("target-wasm/c.rs", ""),
    ]);
    let mut files = Vec::new();
    walk(d.path(), &mut files);
    assert_eq!(files, [d.path().join("src/targeting/a.rs")]);
}

#[test]
fn tests_that_check_nothing_are_named() {
    let d = project(&[
        (
            "tests/notes.rs",
            r#"
#[test]
fn adds() {
    let n = Notes::default();
    n.add("a".into());
}

#[test]
fn compares_itself() {
    let n = 1 + 1;
    assert_eq!(n, n);
}

#[test]
#[should_panic(expected = "full")]
fn refuses() {
    Notes::full().add("a".into());
}

#[test]
fn checks() -> Result<(), String> {
    let mut t = TestCells::new();
    t.cell::<Notes>().add("a".into())?;
    assert_eq!(t.effects(), ["Notes.save"]);
    Ok(())
}
"#,
        ),
        (
            "src/lib.rs",
            r#"
pub fn f() -> u8 { 1 }

#[cfg(test)]
mod tests {
    #[test]
    fn calls_only() {
        super::f();
    }

    #[test]
    fn unwraps() {
        "1".parse::<u8>().unwrap();
    }
}
"#,
        ),
    ]);
    let r = lint(d.path());
    let t: Vec<_> = r
        .issues
        .iter()
        .filter(|i| i.area == "testing" && i.message.contains("("))
        .map(|i| (i.file.clone().unwrap(), i.line.unwrap(), i.message.clone()))
        .collect();
    assert_eq!(
        t.iter().map(|(f, l, _)| format!("{f}:{l}")).collect::<Vec<_>>(),
        ["src/lib.rs:7", "tests/notes.rs:3", "tests/notes.rs:11"],
        "{t:?}"
    );
    assert!(t[1].2.contains("test `adds` checks nothing") && t[2].2.contains("compares `n` with itself"), "{t:?}");
}

/// A test whose check is a helper's: one that asserts in its body or
/// calls one that does (in any file), or one marked `#[track_caller]`.
#[test]
fn a_test_that_calls_a_helper_that_asserts_checks_something() {
    let helpers = r#"
pub fn close(a: f64, b: f64, tol: f64) { assert!((a - b).abs() < tol, "{a} vs {b}") }
#[track_caller]
pub fn near(a: f64, b: f64) { check(a, b) }
pub fn check(a: f64, b: f64) -> bool { a == b }
pub fn wraps(a: f64) { close(a, a, 1.0) }
pub struct Cam;
impl Cam { pub fn must_see(&self, x: f64) { assert!(x > 0.0) } }
"#;
    let t = r#"
use crate::help::*;
#[test]
fn by_helper() { close(1.0, 1.0, 0.1); }
#[test]
fn by_tracked() { near(1.0, 1.0); }
#[test]
fn by_method() { Cam.must_see(1.0); }
#[test]
fn two_hops() { wraps(1.0); }
#[test]
fn by_the_kept_shape() { aio::testing::saved_shape("saved-shape.json").cell::<Cam>().check(); }
#[test]
fn by_none() { check(1.0, 1.0); }
"#;
    let d = project(&[("src/help.rs", helpers), ("tests/geom.rs", t)]);
    let r = lint(d.path());
    let idle: Vec<_> = r.issues.iter().filter(|i| i.message.contains("checks nothing")).map(|i| &i.message).collect();
    assert_eq!(idle.len(), 1, "{idle:?}");
    assert!(idle[0].contains("`by_none`"), "{idle:?}");
}

/// The findings of `rule` in a test file of `body`s tests, by test name.
fn weak_tests(body: &str, rule: &str) -> Vec<String> {
    let d = project(&[("tests/notes.rs", body), ("src/help.rs", "pub fn all_good(x: &[u8]) { assert!(x[0] == 1) }\n")]);
    let r = lint(d.path());
    let of = r.issues.iter().filter(|i| i.message.contains(&format!("({rule})")));
    of.map(|i| {
        assert_eq!((i.area, i.severity), ("testing", Severity::Hint));
        i.message.split('`').nth(1).unwrap_or_default().to_string()
    })
    .collect()
}

#[test]
fn a_test_that_asserts_only_in_a_loop_that_may_not_run_is_hinted() {
    let weak = r#"
#[test]
fn over_a_call() { for n in notes() { assert!(n.ok); } }
#[test]
fn over_a_local() { let all = scan("x").unwrap(); for n in &all { assert_eq!(n.len(), 2); } }
#[test]
fn over_a_range() { let n = count(); for i in 0..n { assert!(at(i)); } }
#[test]
fn for_each() { notes().iter().for_each(|n| assert!(n.ok)); }
#[test]
fn while_some() { let mut it = notes(); while let Some(n) = it.next() { assert!(n.ok); } }
#[test]
fn the_inner_one() { for a in [1, 2] { for n in of(a) { assert!(n.ok); } } }
"#;
    let want = ["over_a_call", "over_a_local", "over_a_range", "for_each", "while_some", "the_inner_one"];
    assert_eq!(weak_tests(weak, "empty-loop"), want);
    let sound = r#"
const CASES: [(u8, u8); 1] = [(1, 2)];
#[test]
fn a_table() { for (a, b) in CASES { assert_eq!(a + 1, b); } }
#[test]
fn a_literal() { for a in [1, 2].iter().enumerate() { assert!(a.0 < 2); } }
#[test]
fn a_local_table() { let t = vec![("a", 1)]; for (a, n) in &t { assert_eq!(a.len(), *n); } }
#[test]
fn a_typed_table() { let t: &[(&str, usize)] = &[("a", 1)]; for (a, n) in t { assert_eq!(a.len(), *n); } }
#[test]
fn of_a_table() { let ids: Vec<u8> = CASES.iter().map(|c| c.0).collect(); for i in &ids { assert!(*i > 0); } }
#[test]
fn a_range() { for i in 0..8 { assert!(at(i)); } }
#[test]
fn a_tables_list() { for (a, steps) in [(1, ["x"])] { for s in steps { assert!(does(a, s)); } } }
#[test]
fn its_length_first() { let all = notes(); assert_eq!(all.len(), 3); for n in all { assert!(n.ok); } }
#[test]
fn counted() { let mut n = 0; for x in notes() { assert!(x.ok); n += 1; } assert_eq!(n, 3); }
#[test]
fn a_wait_too() { let mut ui = TestUi::new(App); ui.until_text("n", "3"); for t in ui.handles() { assert!(ui.present(&t)); } }
#[test]
fn a_helper_asserts() { all_good(&notes()); for n in notes() { assert!(n.ok); } }
#[test]
fn until_it_ends() { loop { assert!(now() < end); if done() { break; } } }
#[test]
#[should_panic]
fn meant_to() { for n in notes() { assert!(n.ok); } }
"#;
    assert!(weak_tests(sound, "empty-loop").is_empty(), "{:?}", weak_tests(sound, "empty-loop"));
}

#[test]
fn a_test_that_checks_only_that_something_is_not_empty_is_hinted() {
    let weak = r#"
#[test]
fn not_empty() { let out = render().unwrap(); assert!(!out.is_empty(), "{out}"); }
#[test]
fn len_over_zero() { assert!(render().len() > 0); }
#[test]
fn len_of_one() { assert!(a().len() >= 1); assert_ne!(b().len(), 0); }
"#;
    assert_eq!(weak_tests(weak, "nonempty-only"), ["not_empty", "len_over_zero", "len_of_one"]);
    let sound = r#"
#[test]
fn says_more() { let out = render(); assert!(!out.is_empty()); assert!(out.contains("<p>")); }
#[test]
fn is_empty() { assert!(render().is_empty()); }
#[test]
fn how_many() { assert!(render().len() > 3); }
#[test]
fn one_claim_of_two() { assert!(!a().is_empty() && a()[0] == 1); }
"#;
    assert!(weak_tests(sound, "nonempty-only").is_empty(), "{:?}", weak_tests(sound, "nonempty-only"));
}

#[test]
fn a_test_that_swallows_the_error_around_its_only_assert_is_hinted() {
    let weak = r#"
#[test]
fn if_ok() { if let Ok(n) = parse("1") { assert_eq!(n, 1); } }
#[test]
fn match_ok() { match parse("1") { Ok(n) => assert_eq!(n, 1), Err(_) => {} } }
#[test]
fn let_ok() { let Ok(n) = parse("1") else { return }; assert_eq!(n, 1); }
#[test]
fn caught() { let _ = std::panic::catch_unwind(|| assert_eq!(one(), 1)); }
#[test]
fn caught_ok() { std::panic::catch_unwind(|| assert_eq!(one(), 1)).ok(); }
"#;
    assert_eq!(weak_tests(weak, "swallowed-error"), ["if_ok", "match_ok", "let_ok", "caught", "caught_ok"]);
    let sound = r#"
#[test]
fn else_fails() { if let Ok(n) = parse("1") { assert_eq!(n, 1); } else { panic!("no number"); } }
#[test]
fn err_checked() { match parse("1") { Ok(n) => assert_eq!(n, 1), Err(e) => panic!("{e}") } }
#[test]
fn beside() { if let Ok(n) = parse("1") { assert_eq!(n, 1); } assert!(parse("x").is_err()); }
#[test]
fn run_when_asked() { let Ok(p) = std::env::var("CHILD") else { return }; assert!(does(&p)); }
#[test]
fn skips_aloud() { let Ok(n) = tool() else { return skipped("no tool") }; assert_eq!(n, 1); }
#[test]
fn looked_at() { let r = std::panic::catch_unwind(|| assert_eq!(one(), 2)); assert!(r.is_err()); }
"#;
    assert!(weak_tests(sound, "swallowed-error").is_empty(), "{:?}", weak_tests(sound, "swallowed-error"));
}

#[test]
fn ax_dev_lints_each_saved_file_alone() {
    let ui = "use aio::ui::prelude::*;\nfn Ui() -> Element {\n    rsx! {\n        div { onclick: move |_| {}, \"Open\" }\n    }\n}\n";
    let d = project(&[("src/ui.rs", ui), ("src/half.rs", "fn x( {"), ("tests/t.rs", ui), ("assets/a.css", "x")]);
    let files: Vec<PathBuf> =
        ["src/ui.rs", "src/half.rs", "tests/t.rs", "assets/a.css"].map(|f| d.path().join(f)).into();
    let said = changed(&files, d.path());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("warn src/ui.rs:4 [a11y] <div> takes clicks but no keys"), "{said:?}");
}

#[test]
fn tests_that_use_the_test_kit_without_its_feature_are_told_the_line() {
    let lib = "pub fn f() {}\n#[cfg(test)]\nmod tests {\n    use aio::testing::TestCells;\n    #[test]\n    fn t() { assert!(TestCells::new().effects().is_empty()) }\n}\n";
    let bare = "[package]\nname = \"notes\"\n[dependencies]\naio = { package = \"aio-rs\", path = \"../aio\", features = [\"kit\"] }\n";
    let r = lint(project(&[("src/lib.rs", lib), ("Cargo.toml", bare)]).path());
    let kit: Vec<_> = r.issues.iter().filter(|i| i.message.contains("`testing` feature")).collect();
    assert_eq!(kit.len(), 1, "{:?}", r.issues);
    assert_eq!((kit[0].severity, kit[0].file.as_deref(), kit[0].line), (Severity::Error, Some("src/lib.rs"), Some(4)));
    assert!(kit[0].fix.as_deref().unwrap().contains("features = [\"testing\"]"));
    let given = format!(
        "{bare}[dev-dependencies]\naio = {{ package = \"aio-rs\", path = \"../aio\", features = [\"testing\"] }}\n"
    );
    let r = lint(project(&[("src/lib.rs", lib), ("Cargo.toml", &given)]).path());
    assert!(!r.issues.iter().any(|i| i.message.contains("`testing` feature")), "{:?}", r.issues);
    assert!(!gives_testing(&["[features]\ntesting = []\n"]), "its own feature list is not aio-rs's");
}

#[test]
fn the_test_kit_given_through_the_workspace_counts() {
    let ws = |dep: &str| format!("[workspace]\nmembers = [\"app\"]\n[workspace.dependencies]\n{dep}\n");
    let member = |dep: &str| format!("[package]\nname = \"notes\"\n[dev-dependencies]\n{dep}\n");
    let renamed = ws("aio = { package = \"aio-rs\", path = \"../aio\" }");
    let plain = ws("aio-rs = { path = \"../aio\" }");
    let inherit = |k: &str| member(&format!("{k} = {{ workspace = true, features = [\"testing\"] }}"));
    // The member asks for it, renamed or not.
    assert!(gives_testing(&[renamed.clone(), inherit("aio")]));
    assert!(gives_testing(&[plain.clone(), inherit("aio-rs")]));
    // The workspace gives it every member that inherits.
    assert!(gives_testing(&[ws("aio = { package = \"aio-rs\", path = \"../aio\", features = [\"testing\"] }")]));
    assert!(gives_testing(&[ws("aio-rs = { version = \"0.2\", features = [\"kit\", \"testing\"] }")]));
    // A dotted table and a target's dev-dependencies are dependencies too.
    assert!(gives_testing(&[
        "[dev-dependencies.aio]\npackage = \"aio-rs\"\npath = \"../aio\"\nfeatures = [\"testing\"]\n"
    ]));
    assert!(gives_testing(&[format!(
        "{renamed}[target.'cfg(unix)'.dev-dependencies]\naio = {{ workspace = true, features = [\"testing\"] }}\n"
    )]));
    // Not aio-rs's: another crate's `aio` key, no testing, or no such workspace dep.
    assert!(!gives_testing(&[renamed.clone(), member("aio = { workspace = true }")]));
    assert!(!gives_testing(&[ws("aio = { path = \"../other\", features = [\"testing\"] }"), inherit("aio")]));
    assert!(!gives_testing(&[plain, inherit("aio")]), "`aio` is not the workspace's aio-rs");
    assert!(!gives_testing(&[inherit("aio")]), "no workspace manifest seen");
    // Through `ax lint`: the error goes.
    let lib = "#[cfg(test)]\nmod tests {\n    use aio::testing::TestCells;\n}\n";
    let r =
        lint(project(&[("Cargo.toml", &renamed), ("app/Cargo.toml", &inherit("aio")), ("app/src/lib.rs", lib)]).path());
    assert!(!r.issues.iter().any(|i| i.message.contains("`testing` feature")), "{:?}", r.issues);
}

#[test]
fn a_class_two_stylesheets_set_differently_is_a_warning_on_the_later_rule() {
    let d = project(&[
        ("assets/a.css", ".track { height: 3rem; color: red }\n.row { gap: 1px }\n"),
        (
            "assets/b.css",
            "/* a comment\n */\n.track {\n  color: red;\n  height: 1lh;\n  &:hover { height: 9px }\n}\n\
             .track:hover { height: 2px }\n@media (width < 9px) { .track { height: 0 } }\n.row { --gap: 2px; padding: 0 }\n\
             /* aio-ok(css): print sizes */\n.row, .cell { gap: 4px }\n",
        ),
        ("assets/vendor.css", "/*! generated */\n.track { height: 0 }\n"),
    ]);
    let r = lint(d.path());
    let css: Vec<_> = r.issues.iter().filter(|i| i.area == "css").collect();
    assert_eq!(css.len(), 1, "{css:?}");
    assert_eq!((css[0].severity, css[0].file.as_deref(), css[0].line), (Severity::Warn, Some("assets/b.css"), Some(3)));
    assert!(css[0].message.contains(".track") && css[0].message.contains("`height`"), "{}", css[0].message);
    assert!(css[0].message.contains("assets/a.css:1 says `3rem`, here `1lh`"), "{}", css[0].message);
}

/// aio's perf hint: sync I/O in async code stalls the runtime thread.
#[test]
fn blocking_std_io_in_async_code_is_a_perf_warning() {
    let d = project(&[(
        "src/fx.rs",
        r#"
use std::fs;
use std::thread::sleep;

pub async fn load(p: &str) -> Vec<u8> {
    fs::read(p).unwrap()
}

pub fn effect() -> impl std::future::Future<Output = ()> {
    async {
        sleep(std::time::Duration::from_millis(5));
        let _ = tokio::fs::read("x").await;
        let _ = tokio::task::spawn_blocking(|| std::fs::read("y")).await;
        // aio-ok(perf): a tiny file, once at start
        let _ = std::fs::read_to_string("z");
    }
}

pub fn plain() -> Vec<u8> {
    std::fs::read("w").unwrap()
}
"#,
    )]);
    let r = lint(d.path());
    let perf: Vec<_> = r.issues.iter().filter(|i| i.area == "perf").collect();
    assert_eq!(
        perf.iter().map(|i| (i.line.unwrap(), i.message.split('`').nth(1).unwrap())).collect::<Vec<_>>(),
        [(6, "fs::read"), (11, "sleep")],
        "{perf:?}"
    );
    assert!(
        perf.iter()
            .all(|i| i.severity == Severity::Warn && i.fix.as_deref().unwrap().contains("aio::effect::blocking"))
    );
}

/// aio's `[fixable]`: a finding a flag fixes says which.
#[test]
fn a_finding_a_flag_fixes_is_marked_fixable() {
    let root = Path::new("/ws");
    let fixed = serde_json::json!({"reason": "compiler-message", "message": {"level": "warning", "message": "m",
        "code": {"code": "unused_imports"}, "spans": [{"file_name": "src/a.rs", "line_start": 1, "is_primary": true}],
        "children": [{"spans": [{"suggestion_applicability": "MachineApplicable"}]}]}});
    let asked = serde_json::json!({"reason": "compiler-message", "message": {"level": "warning", "message": "n",
        "code": {"code": "clippy::x"}, "spans": [{"file_name": "src/a.rs", "line_start": 2, "is_primary": true,
        "suggestion_applicability": "MaybeIncorrect"}]}});
    let got = clippy_issues(&format!("{fixed}\n{asked}"), root, root);
    assert_eq!(got.iter().map(|i| i.fixable).collect::<Vec<_>>(), [Some("--safe-fix"), None]);
    let d = project(&[("build.rs", "fn main() { aio::config::build(\"aio.toml\"); }\n")]);
    let mut r = lint(d.path());
    assert!(r.issues.iter().any(|i| i.area == "migrate" && i.fixable == Some("--fix")), "{:?}", r.issues);
    r.issues.extend(got);
    let h = human(&r, Path::new("/p"), false);
    assert!(
        h.contains("[rustc] m  [fixable: --safe-fix]") && h.contains("1 finding fixable: ax lint --safe-fix"),
        "{h}"
    );
    assert!(h.contains("1 finding fixable: ax lint --fix"), "{h}");
    assert_eq!(json(&r)["issues"].as_array().unwrap().iter().filter(|i| i["fixable"] == "--safe-fix").count(), 1);
}

#[test]
fn a_crate_too_big_to_edit_fast_is_a_perf_warning_at_its_manifest_saying_how_to_split() {
    let view = "fn v() {}\n".repeat(CRATE_LINES / 2);
    let d = project(&[
        ("Cargo.toml", "[package]\nname = \"a\"\n"),
        ("src/lib.rs", &view),
        ("src/more.rs", &(view.clone() + "fn w() {}\n")),
        ("tests/big.rs", &view.repeat(3)),
        ("pages/p/Cargo.toml", "[package]\nname = \"p\"\n"),
        ("pages/p/src/lib.rs", &view),
    ]);
    let r = lint(d.path());
    let perf: Vec<&Issue> = r.issues.iter().filter(|i| i.area == "perf").collect();
    assert_eq!(perf.len(), 1, "the root crate alone: {:?}", found(&r));
    assert_eq!(perf[0].file.as_deref(), Some("Cargo.toml"));
    assert_eq!(perf[0].severity, Severity::Warn);
    assert!(
        perf[0].message.starts_with(&format!("{} lines of Rust in one crate", CRATE_LINES + 1)),
        "{}",
        perf[0].message
    );
    let fix = perf[0].fix.as_deref().unwrap();
    assert!(fix.contains("ax add <app> page <name> --from src/ui/<module>.rs"), "{fix}");
    assert_eq!(perf[0].line, Some(1), "at [package]");
    // One crate on purpose: said once, above [package].
    std::fs::write(d.path().join("Cargo.toml"), "# aio-ok(perf): one crate on purpose\n[package]\nname = \"a\"\n")
        .unwrap();
    assert!(lint(d.path()).issues.iter().all(|i| i.area != "perf"), "{:?}", found(&lint(d.path())));
}

#[test]
fn the_persons_folders_read_raw_from_the_environment_warn_in_app_code() {
    let src = r#"
fn adopt() {
    let home = std::env::var("HOME").unwrap();
    let xdg = std::env::var_os("XDG_DATA_HOME");
    let fine = std::env::var("RUST_LOG");
    // aio-ok(paths): the person's own shell, shown as it is
    let shown = env::var("XDG_CONFIG_HOME");
}

#[cfg(test)]
mod tests {
    fn t() { let h = std::env::var("HOME"); }
}
"#;
    let d = project(&[("src/lib.rs", src), ("tests/it.rs", "fn t() { std::env::var(\"HOME\"); }")]);
    let r = lint(d.path());
    let raw: Vec<_> = r.issues.iter().filter(|i| i.area == "paths").collect();
    assert_eq!(raw.iter().map(|i| i.line).collect::<Vec<_>>(), [Some(3), Some(4)], "{:?}", r.issues);
    assert_eq!(raw[0].severity, Severity::Warn);
    assert!(raw[0].message.starts_with("HOME read from the environment"), "{}", raw[0].message);
    assert!(raw[1].fix.as_deref().unwrap().contains("aio::paths::xdg_data_home()"));
    let var = super::rust::user_dir_var;
    assert!(["HOME", "USERPROFILE", "XDG_DATA_HOME", "XDG_STATE_HOME"].iter().all(|k| var(k)));
    assert!(!["XDG_RUNTIME_DIR", "HOMEBREW", "PATH"].iter().any(|k| var(k)));
}

#[test]
fn a_target_folder_a_plain_cargo_made_is_pointed_at_with_its_size() {
    let d = project(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"app\"]\n"),
        ("app/Cargo.toml", "[package]\nname = \"app\"\n"),
        ("target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55"),
        ("target/debug/libbig.rlib", &"x".repeat(3 << 20)),
    ]);
    let ax = tempfile::tempdir().unwrap();
    let i = stray_target(&d.path().join("app"), ax.path()).unwrap();
    assert_eq!((i.severity, i.area), (Severity::Hint, "build"));
    assert!(i.message.contains("target/ holds 3.0 MB a plain cargo built"), "{}", i.message);
    assert!(i.fix.unwrap().contains("include = [{ path = \"local.toml\", optional = true }]"));
    // ax's own folder, or a `target` that isn't cargo's: nothing to say.
    assert_eq!(stray_target(d.path(), &d.path().join("target")), None);
    std::fs::remove_file(d.path().join("target/CACHEDIR.TAG")).unwrap();
    assert_eq!(stray_target(d.path(), ax.path()), None);
}

/// A future tokio makes at once (a timer, a task) built in `block_on`'s
/// argument is made before the runtime is entered: a panic at run time.
#[test]
fn a_timer_made_before_block_on_enters_the_runtime_is_an_error() {
    let d = project(&[(
        "src/stop.rs",
        r#"
use tokio::time::{sleep, timeout};
use std::time::Duration;

pub fn stop(f: impl std::future::Future<Output = ()>) {
    _ = aio::rt().block_on(tokio::time::timeout(Duration::from_secs(5), f));
    aio::rt().block_on(sleep(Duration::from_secs(1)));
    _ = aio::rt().block_on(tokio::spawn(async {}));
    _ = aio::rt().block_on(async { timeout(Duration::from_secs(5), async {}).await });
    _ = aio::rt().block_on(load());
    // aio-ok(runtime): called inside rt().enter()
    aio::rt().block_on(sleep(Duration::from_secs(1)));
}

async fn load() {}
"#,
    )]);
    let r = lint(d.path());
    let found: Vec<_> = r.issues.iter().filter(|i| i.area == "runtime").collect();
    assert_eq!(
        found.iter().map(|i| (i.line.unwrap(), i.message.split('`').nth(1).unwrap())).collect::<Vec<_>>(),
        [(6, "tokio::time::timeout(..)"), (7, "sleep(..)"), (8, "tokio::spawn(..)")],
        "{found:?}"
    );
    assert!(found.iter().all(|i| i.severity == Severity::Error && i.fix.as_deref().unwrap().contains("async {")));
}

#[test]
fn from_takes_a_version_or_else_the_apps_pin() {
    let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    let (a, b, c) = (words("--from 0.5.0 app"), words("--from app --fix"), words("--from=v0.5.0"));
    assert_eq!(read_args(&a).unwrap(), (Some("0.5.0"), vec![], vec!["app"]));
    assert_eq!(read_args(&b).unwrap(), (Some(""), vec!["--fix"], vec!["app"]), "no version: the pin");
    assert_eq!(read_args(&c).unwrap().0, Some("v0.5.0"));
}

/// aio's `am migrate` + `aiol --safe-fix`: what a release changed that the
/// app uses, each fixable or with its page; `--dry` shows, `--fix` rewrites.
#[test]
fn from_a_release_its_breaks_are_found_and_fixed() {
    let src =
        "fn n() -> String {\n    aio::patch::js_number(1.0)\n}\nfn k() -> &'static str {\n    aio::page::KEYS\n}\n";
    let d = project(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("src/lib.rs", src)]);
    let plan = crate::breaks::plan(d.path(), &crate::breaks::between("0.5.0", None)).0;
    let got: Vec<_> =
        breaks_found(&plan, "ax lint --fix --from 0.5.0").into_iter().map(|i| (i.line, i.fixable, i.fix)).collect();
    let page = "by hand: https://github.com/riagentic/aio-rs/blob/main/docs/migration/0.5-to-0.6.md";
    assert_eq!(
        got,
        [(Some(2), Some("--fix"), Some("ax lint --fix --from 0.5.0".into())), (Some(5), None, Some(page.into()))]
    );
    let run = |extra: &[&str]| {
        let dir = d.path().to_string_lossy().into_owned();
        let args: Vec<&str> = [&[dir.as_str(), "--from", "0.5.0", "--fix", "--quiet"], extra].concat();
        main(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    };
    assert_eq!(run(&["--dry"]), ExitCode::SUCCESS);
    assert_eq!(std::fs::read_to_string(d.path().join("src/lib.rs")).unwrap(), src, "--dry writes nothing");
    assert_eq!(run(&[]), ExitCode::FAILURE, "the TODO is left: an error until done");
    let now = std::fs::read_to_string(d.path().join("src/lib.rs")).unwrap();
    assert!(now.contains("    aio::compat::js::number(1.0)\n") && now.contains("// TODO(aio-rs 0.6.0)"), "{now}");
}

/// The `builtin` findings of a project: `file:line` and the fix.
fn by_hand(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let d = project(files);
    let r = lint(d.path());
    let mut v: Vec<_> = r
        .issues
        .iter()
        .filter(|i| i.area == "builtin")
        .map(|i| (format!("{}:{}", i.file.as_deref().unwrap(), i.line.unwrap_or(0)), i.fix.clone().unwrap()))
        .collect();
    v.sort();
    v
}

const AIO_TOML: &str = "[app]\nid = \"x\"\nname = \"x\"\nversion = \"0.1\"\n";

#[test]
fn a_page_script_for_what_aio_rs_does_is_a_hint_naming_the_built_in_way() {
    let ui = r#"
fn copy(text: &str) {
    aio::ui::eval(&format!("navigator.clipboard.writeText({text:?})"));
}
fn quit() {
    aio::ui::eval("window.close()");
}
fn download() {
    aio::ui::eval("const u = URL.createObjectURL(new Blob([b])); a.href = u; a.click()");
}
// navigator.clipboard.writeText in a comment; window.close() too
fn fine() {
    let _ = aio_shell::page::copy("x");
    aio_shell::page::close();
}
"#;
    let found = by_hand(&[("src/ui.rs", ui), ("tests/e2e.rs", "fn t() { eval(\"window.close()\"); }\n")]);
    let at: Vec<&str> = found.iter().map(|(a, _)| a.as_str()).collect();
    assert_eq!(at, ["src/ui.rs:3", "src/ui.rs:6", "src/ui.rs:9"], "{found:?}");
    assert!(found[0].1.contains("aio_shell::page::copy(text).await"), "{found:?}");
    assert!(found[1].1.contains("aio_shell::page::close()"), "{found:?}");
    assert!(found[2].1.contains("aio::ui::save_file(name, mime, &bytes)"), "{found:?}");
    // The island's own script is the page's: its clipboard call is no workaround.
    assert_eq!(by_hand(&[("web/island.js", "navigator.clipboard.writeText(t); window.close()")]), []);
    let ok = "fn quit() {\n    // aio-ok(builtin): a popup this page opened itself\n    aio::ui::eval(\"window.close()\");\n}\n";
    assert_eq!(by_hand(&[("src/ui.rs", ok)]), []);
}

#[test]
fn the_packages_version_beside_app_version_is_a_hint() {
    let about = "fn about() -> &'static str {\n    env!(\"CARGO_PKG_VERSION\")\n}\n";
    let found = by_hand(&[("aio.toml", AIO_TOML), ("src/about.rs", about)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "src/about.rs:2");
    assert!(found[0].1.contains("aio::app_version!()"));
    // No `[app] version`: the package's is the only one. The macro itself: fine.
    assert_eq!(by_hand(&[("aio.toml", "[app]\nid = \"x\"\nname = \"x\"\n"), ("src/about.rs", about)]), []);
    assert_eq!(
        by_hand(&[("aio.toml", AIO_TOML), ("src/a.rs", "fn v() -> &'static str {\n    aio::app_version!()\n}\n")]),
        []
    );
}

#[test]
fn an_aio_apps_lock_record_read_by_hand_is_a_hint() {
    let peer = r#"
fn home(app: &str) -> Option<String> {
    let dir = std::env::var("XDG_RUNTIME_DIR").ok()?;
    std::fs::read_to_string(format!("{dir}/aio/{app}.lock")).ok()
}
"#;
    let found = by_hand(&[("src/peer.rs", peer)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "src/peer.rs:4");
    assert!(found[0].1.contains("aio::compat::AioPeer::find(app)"));
    // The app's own lock file, no aio folder in sight: its business.
    assert_eq!(by_hand(&[("src/own.rs", "fn l() {\n    let _ = std::fs::File::create(\"import.lock\");\n}\n")]), []);
}

#[test]
fn an_own_ureq_in_an_aio_app_is_a_hint() {
    let manifest =
        "[package]\nname = \"x\"\n\n[dependencies]\naio = { package = \"aio-rs\", version = \"0.6\" }\nureq = \"3\"\n";
    let found = by_hand(&[("aio.toml", AIO_TOML), ("Cargo.toml", manifest)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "Cargo.toml:6");
    assert!(found[0].1.contains("aio::fetch(url).await") && found[0].1.contains("aio::capabilities::agent"));
    // Not an aio app (no aio.toml), or only its tests use it.
    assert_eq!(by_hand(&[("Cargo.toml", manifest)]), []);
    let dev = "[package]\nname = \"x\"\n\n[dev-dependencies]\nureq = \"3\"\n";
    assert_eq!(by_hand(&[("aio.toml", AIO_TOML), ("Cargo.toml", dev)]), []);
}

#[test]
fn own_handover_code_beside_port_of_is_a_warning() {
    let port = "[app]\nid = \"x\"\nname = \"x\"\nport_of = \"old\"\n";
    let own = "fn started(dir: &std::path::Path) {\n    let _ = std::fs::remove_file(dir.join(\"update-pending.json\"));\n}\n";
    let d = project(&[("aio.toml", port), ("src/v1.rs", own)]);
    let r = lint(d.path());
    let w: Vec<_> = r.issues.iter().filter(|i| i.area == "builtin").collect();
    assert_eq!(w.len(), 1, "{:?}", r.issues);
    assert_eq!((w[0].severity, w[0].line), (Severity::Warn, Some(2)));
    assert!(w[0].message.contains("`[app] port_of`") && w[0].fix.as_deref().unwrap().contains("port_of"));
    // Not a port: the file is the app's own.
    assert_eq!(by_hand(&[("aio.toml", "[app]\nid = \"x\"\nname = \"x\"\n"), ("src/v1.rs", own)]), []);
}

#[test]
fn a_bundler_in_build_css_is_a_hint() {
    let bundles =
        format!("{AIO_TOML}\n[build]\ncss = \"npx esbuild web/src/main.ts --bundle --outfile=web/dist/scene.js\"\n");
    let found = by_hand(&[("aio.toml", &bundles)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "aio.toml:7");
    assert!(found[0].1.contains("[build.islands.<name>] run ="));
    let argv = format!("{AIO_TOML}\n[build]\ncss = [\"bun\", \"build\", \"web/main.ts\"]\n");
    assert_eq!(by_hand(&[("aio.toml", &argv)]).len(), 1);
    let tailwind = format!("{AIO_TOML}\n[build]\ncss = \"tailwindcss -i src/app.css -o assets/style.css\"\n");
    assert_eq!(by_hand(&[("aio.toml", &tailwind)]), []);
}

#[test]
fn the_migration_pages_retire_sections_are_the_gains_ax_pin_prints() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/migration");
    let mut pages: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    pages.sort();
    let mut listed = vec![];
    for page in pages {
        let text = std::fs::read_to_string(&page).unwrap();
        let Some((_, retire)) = text.split_once("\n## Retire\n") else { continue };
        let section = retire.split("\n## ").next().unwrap();
        listed.extend(section.lines().filter_map(|l| l.strip_prefix("- **")).map(String::from));
    }
    let mut gains: Vec<String> =
        builtin::GAINS.iter().flat_map(|(v, l)| l.iter().map(move |g| format!("{v}** {g}"))).collect();
    listed.sort();
    gains.sort();
    assert_eq!(listed, gains, "docs/migration/*.md `## Retire` bullets (`- **<version>** …`) and lint::builtin::GAINS");
}

#[test]
fn every_gain_names_what_this_aio_rs_has() {
    // Each `aio::…`/`aio_shell::…` path a gain or a fix names is in this release's API listings.
    let api: String = ["aio-rs", "aio-rs-shell"]
        .iter()
        .map(|c| std::fs::read_to_string(format!("{}/../../scripts/api/{c}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap())
        .collect();
    let items = crate::pin::api_items(&api);
    let named = |text: &str| -> Vec<String> {
        text.split('`')
            .filter(|w| w.starts_with("aio::") || w.starts_with("aio_shell::"))
            .map(|w| w.split(['(', '!', '?']).next().unwrap().to_string())
            .collect()
    };
    let mut seen = 0;
    for g in builtin::GAINS.iter().flat_map(|(_, l)| l.iter()) {
        for path in named(g) {
            assert!(items.contains(&path), "{path}: named by a gain, not in scripts/api");
            seen += 1;
        }
    }
    assert!(seen >= 8, "{seen}");
    assert_eq!(builtin::gains("0.5.0", Some("v0.6.6")).iter().filter(|(v, _)| *v == "0.6.0").count(), 6);
    assert!(builtin::gains("0.6.6", None).iter().all(|(v, _)| *v == "0.7.0"));
    assert_eq!(builtin::gains("0.7.0", None), [], "nothing newer yet");
    assert_eq!(builtin::gains("0.1.0", Some("0.2.0")).len(), 3);
}

#[test]
fn an_effect_reading_a_signal_it_writes_is_told_to_read_untracked() {
    let code = r#"
static COUNT: aio::ui::Global<u32> = aio::ui::Global::new(|| 0);
fn setup() {
    effect(move || {
        let n = COUNT.get();
        COUNT.set(n + 1);
    });
    effect(move || {
        let n = COUNT.get_untracked();
        if n < 3 {
            COUNT.set(n + 1);
        }
    });
}
"#;
    let d = project(&[("src/ui.rs", code)]);
    let r = lint(d.path());
    let hits: Vec<_> =
        r.issues.iter().filter(|i| i.message.contains("read tracked in an effect that also writes")).collect();
    assert_eq!(hits.len(), 1, "{:?}", r.issues);
    assert_eq!((hits[0].severity, hits[0].area, hits[0].line), (Severity::Hint, "render", Some(5)));
    assert!(hits[0].fix.as_deref().unwrap().contains("COUNT.get_untracked()"), "{:?}", hits[0].fix);
}

#[test]
fn reacts_spelling_of_an_attribute_is_a_warning() {
    let view = r#"
use aio::ui::prelude::*;
fn view() -> Element {
    rsx! {
        div { className: "box",
            label { htmlFor: "n", "Name" }
            input { id: "n", tabIndex: 0 }
            svg { viewBox: "0 0 1 1" }
            label { r#for: "n", class: "ok", "Fine" }
        }
    }
}
"#;
    let d = project(&[("src/ui.rs", view)]);
    let r = lint(d.path());
    let w: Vec<_> = r.issues.iter().filter(|i| i.message.contains("React's spelling")).collect();
    let at: Vec<_> = w.iter().map(|i| (i.line.unwrap(), i.fix.as_deref().unwrap())).collect();
    assert_eq!(at.len(), 2, "{at:?}");
    assert!(at[0].0 == 5 && at[0].1.contains("class:"), "{at:?}");
    assert!(at[1].0 == 6 && at[1].1.contains("r#for"), "{at:?}");
    assert!(w.iter().all(|i| i.severity == Severity::Warn && i.area == "render"));
}

#[test]
fn a_rule_for_a_class_of_the_kits_look_is_a_hint_only_where_the_look_is_taken() {
    let look = css::look_classes();
    let names: Vec<&str> = look.iter().map(|(n, _)| n.as_str()).collect();
    for c in ["card", "stack", "row", "grid", "muted", "badge", "container"] {
        assert!(names.contains(&c), "{c}: {names:?}");
    }
    let sheet = ".row { border-bottom: 1px solid gray }\n.stack { display: grid; flex-direction: row; gap: 0 }\n.mine { display: flex }\n";
    let full = "[app]\nid = \"x\"\nname = \"x\"\n\n[ui]\ntheme = \"full\"\n";
    let hints = |files: &[(&str, &str)]| -> Vec<(usize, String)> {
        let d = project(files);
        lint(d.path())
            .issues
            .into_iter()
            .filter(|i| i.area == "css" && i.severity == Severity::Hint)
            .map(|i| (i.line.unwrap(), i.message))
            .collect()
    };
    let found = hints(&[("aio.toml", full), ("assets/style.css", sheet)]);
    assert_eq!(found.len(), 1, "a rule that sets all the look sets is its own: {found:?}");
    assert_eq!(found[0].0, 1);
    assert!(found[0].1.contains(".row is a class of the kit's look too") && found[0].1.contains("`display`"));
    // A class's rules count as one: what another of them sets is set.
    let split = ".head, .row { display: grid; gap: 0 }\n.row { width: 100% }\n.row { align-items: center }\n";
    let found = hints(&[("aio.toml", full), ("assets/style.css", split)]);
    assert_eq!(
        found,
        [(1, ".row is a class of the kit's look too: its `flex-wrap` still applies to this rule's elements".into())]
    );
    // The default (`auto`) drops the look once the app ships CSS; `layout = false` its classes.
    assert_eq!(hints(&[("aio.toml", AIO_TOML), ("assets/style.css", sheet)]), []);
    let bare = format!("{full}layout = false\n");
    assert_eq!(hints(&[("aio.toml", &bare), ("assets/style.css", sheet)]), []);
    let rust = "fn css() -> String {\n    aio::kit::theme_css(200) + aio::kit::theme::LOOK\n}\n";
    assert_eq!(hints(&[("src/ui.rs", rust), ("assets/style.css", sheet)]).len(), 1);
}

#[test]
fn many_integration_test_binaries_are_a_perf_warning_saying_how_to_make_them_one() {
    let t = "#[test]\nfn t() { assert!(true) }\n";
    let mut files: Vec<(String, String)> = (0..=TEST_BINARIES).map(|i| (format!("tests/t{i}.rs"), t.into())).collect();
    files.extend([
        ("Cargo.toml".into(), "[package]\nname = \"a\"\n".into()),
        ("src/lib.rs".into(), "pub fn f() {}\n".into()),
        ("tests/common/mod.rs".into(), "pub fn h() {}\n".into()),
        ("pages/p/Cargo.toml".into(), "[package]\nname = \"p\"\n".into()),
        ("pages/p/tests/one.rs".into(), t.into()),
    ]);
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let d = project(&refs);
    let perf = |d: &Path| lint(d).issues.into_iter().filter(|i| i.area == "perf").collect::<Vec<_>>();
    let p = perf(d.path());
    assert_eq!(p.len(), 1, "the root crate alone: {p:?}");
    assert_eq!((p[0].file.as_deref(), p[0].line, p[0].severity), (Some("Cargo.toml"), Some(1), Severity::Warn));
    assert!(p[0].message.starts_with(&format!("{} integration test binaries", TEST_BINARIES + 1)), "{}", p[0].message);
    assert!(p[0].fix.as_deref().unwrap().contains("tests/it/main.rs"));
    // One binary (tests/it/main.rs with modules): no warning.
    for i in 0..=TEST_BINARIES {
        let (from, to) = (d.path().join(format!("tests/t{i}.rs")), d.path().join(format!("tests/it/t{i}.rs")));
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::rename(from, to).unwrap();
    }
    std::fs::write(d.path().join("tests/it/main.rs"), "mod t0;\n").unwrap();
    assert!(perf(d.path()).is_empty(), "{:?}", perf(d.path()));
}

#[test]
fn test_targets_follow_cargos_rules() {
    let texts: HashMap<String, String> =
        ["tests/a.rs", "tests/b/main.rs", "tests/b/helper.rs", "tests/common/mod.rs", "x/tests/c.rs"]
            .iter()
            .map(|k| (k.to_string(), String::new()))
            .collect();
    assert_eq!(test_targets("", "[package]\nname = \"a\"\n", &texts), ["a", "b"]);
    let explicit = "[package]\nname = \"a\"\nautotests = false\n[[test]]\nname = \"all\"\npath = \"tests/all.rs\"\n";
    assert_eq!(test_targets("", explicit, &texts), ["all"], "autotests = false: the [[test]]s alone");
    assert_eq!(test_targets("x/", "[package]\nname = \"x\"\n", &texts), ["c"]);
}

#[test]
fn many_tests_says_the_cost_where_built() {
    assert_eq!(many_tests(90, &[]).0, "90 integration test binaries: each one links the whole app");
    let (m, _) = many_tests(90, &[200 << 20, 240 << 20]);
    assert!(m.contains("each") && m.contains("written per test build"), "{m}");
}

#[test]
fn built_finds_cargos_test_binaries_in_both_layouts_and_nothing_like_them() {
    let d = tempfile::tempdir().unwrap();
    let put = |rel: &str, n: usize| {
        let p = d.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![0u8; n]).unwrap();
    };
    put("desktop-dev/deps/ui_flow-0123456789abcdef", 10);
    put("desktop-dev/deps/ui_flow-0123456789abcdef.d", 99);
    put("desktop-dev/deps/ui_flow_more-0123456789abcdef", 99);
    put("desktop-dev/build/app/fedcba9876543210/out/ui_flow-fedcba9876543210", 30);
    let b = built(d.path());
    assert_eq!(size_of(&b, "ui-flow"), Some(30), "the largest, either layout");
    assert_eq!(size_of(&b, "other"), None);
    assert!(build_of("ui_flow-0123456789abcdef", "ui-flow") && !build_of("ui_flow-0123", "ui-flow"));
}

#[test]
fn a_signal_read_in_a_views_body_and_shown_is_a_warning() {
    let src = r#"
#[component]
fn A() -> View {
    let n = signal(|| 0);
    let shown = n.get();
    rsx! { button { onclick: move |_| n.set(n.get() + 1), "{shown}" } }
}
#[component]
fn B(name: Prop<String>) -> View {
    let long = name.with(|n| n.len() > 9);
    rsx! { if long { "long" } }
}
#[component]
fn D() -> View {
    let on = signal(|| false);
    if on.get() {
        return rsx! { "on" };
    }
    rsx! { "off" }
}
// Read where it is shown, in a memo or a handler, on purpose, or never shown.
#[component]
fn Fine(map: BTreeMap<String, u32>) -> View {
    let n = signal(|| 0);
    let twice = memo(move || n.get() * 2);
    let first = n.get_untracked();
    let logged = n.get();
    println!("{logged}");
    let count = map.get("a");
    let save = move |_| { let now = n.get(); store(now) };
    rsx! { button { onclick: save, "{n} {twice} {first} {count:?}", if n.get() > 1 { "many" } } }
}
"#;
    let d = project(&[("src/lib.rs", src)]);
    let r = lint(d.path());
    let got: Vec<_> = r.issues.iter().filter(|i| i.area == "render").map(|i| (i.line.unwrap(), &*i.message)).collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [5, 10, 16], "{got:?}");
    assert!(got[0].1.starts_with("`n.get()` in the body of `A` is read once"), "{got:?}");
    assert!(got[1].1.starts_with("`name.with(..)`"), "{got:?}");
}

#[test]
fn stds_clock_in_code_a_page_runs_is_found() {
    let src = r#"
use std::time::{Duration, Instant};
fn a() -> Instant { Instant::now() }
fn b() { let t = std::time::SystemTime::now(); }
fn fine() { let t = aio::ui::clock::Instant::now(); }
#[cfg(not(target_arch = "wasm32"))]
fn native() { Instant::now(); }
#[cfg(test)]
mod tests { fn t() { std::time::Instant::now(); } }
mod inner { fn c() { std::time::Instant::now(); } }
"#;
    let got = super::rust::std_clocks(src);
    assert_eq!(got, [(3, "Instant".to_string()), (4, "SystemTime".into()), (10, "Instant".into())]);
    assert!(super::rust::std_clocks("use aio::ui::clock::Instant;\nfn a() { Instant::now(); }").is_empty());
}
