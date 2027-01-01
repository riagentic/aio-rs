//! The UI kit, driven like a person: what each control renders, says to
//! assistive tech, and does on a click or a key.
#![cfg(feature = "kit")]
use aio::kit::*;
use aio::testing::TestUi;
use aio::ui::prelude::*;
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(s: impl Into<String>) {
    LOG.with(|l| l.borrow_mut().push(s.into()));
}

/// What the handlers said since the last look.
fn said() -> Vec<String> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// Wait until the handlers said as many things as `want`, then that they
/// said those: as soon as they do, however slow the machine.
#[track_caller]
fn hears(ui: &mut TestUi, want: &[&str], why: &str) {
    ui.until(why, || LOG.with_borrow(|l| l.len() >= want.len()));
    assert_eq!(said(), want, "{why}");
}

fn styled(body: View) -> View {
    rsx! {
        style { {aio::ui::page_css(&[&theme_css(theme::hue("kit")), ""], false)} }
        {body}
    }
}

/// Move focus to `t` with Tab, as a keyboard user does (a click focuses
/// only some controls on some systems).
fn tab_to(ui: &mut TestUi, t: &str) {
    for _ in 0..80 {
        if ui.count(&format!("[data-t=\"{t}\"]:focus")) == 1 {
            return;
        }
        ui.press_key(Key::Tab, Modifiers::empty());
    }
    panic!("Tab never reached {t}");
}

fn press(ui: &mut TestUi, t: &str, key: Key) {
    tab_to(ui, t);
    ui.press_key(key, Modifiers::empty());
}

fn buttons_and_inputs() -> View {
    let text = signal(String::new);
    let on = signal(|| false);
    styled(rsx! {
        Button { variant: Variant::Primary, "data-t": "save", onclick: move |_| log("save"), "Save" }
        Button { size: Size::Sm, class: "mine", "data-t": "plain", "Plain" }
        Input { "data-t": "name", value: text.get(), oninput: move |v| text.set(v), invalid: text.get().len() > 3 }
        p { "data-t": "echo", "{text}" }
        Checkbox { "data-t": "agree", label: "Email me", checked: on.get(), onchange: move |c| on.set(c) }
        p { "data-t": "on", "{on}" }
        Select { "data-t": "pick", options: vec!["a".into(), Opt { value: "b".into(), label: "Bee".into(), disabled: false, view: None }], value: "b" }
        Textarea { "data-t": "bio", value: "hi", rows: 5 }
    })
}

#[test]
fn a_button_has_its_classes_and_a_click_reaches_it() {
    let mut ui = TestUi::new(buttons_and_inputs);
    assert_eq!(ui.count("button[data-t=save][type=button].aio-btn.aio-btn--primary.aio-btn--md"), 1);
    assert_eq!(ui.count("[data-t=plain].aio-btn--secondary.aio-btn--sm.mine"), 1, "the caller's class is appended");
    ui.click("save");
    assert_eq!(said(), ["save"]);
}

#[test]
fn an_input_hands_over_its_value_and_says_when_it_is_invalid() {
    let mut ui = TestUi::new(buttons_and_inputs);
    ui.type_text("name", "abc");
    assert_eq!(ui.text("echo"), "abc");
    assert_eq!(ui.count("[data-t=name][aria-invalid]"), 0);
    ui.type_text("name", "d");
    assert_eq!(ui.count("[data-t=name].aio-input--invalid[aria-invalid=true]"), 1, "painted and said");
}

/// What the one element `sel` is named by: its `aria-label`, else the text
/// of what its `aria-labelledby` names, else its `<label>`'s.
fn named(ui: &mut TestUi, sel: &str) -> String {
    let js = format!(
        "(() => {{ const e = [...document.querySelectorAll({sel:?})]; if (e.length !== 1) return `${{e.length}} matches`;
           const l = e[0].getAttribute('aria-label'); if (l) return l;
           const by = e[0].getAttribute('aria-labelledby'); if (by) return by.split(' ').map((id) => document.getElementById(id)?.textContent ?? '').join(' ').trim();
           return (e[0].labels?.[0]?.textContent ?? '').trim(); }})()"
    );
    ui.eval(&js).as_str().unwrap_or_default().to_string()
}

#[test]
fn a_checkbox_reports_its_state_and_is_named_by_its_label() {
    let mut ui = TestUi::new(buttons_and_inputs);
    assert_eq!(named(&mut ui, "label.aio-checkbox-row input[type=checkbox]"), "Email me");
    ui.click("agree");
    assert_eq!(ui.text("on"), "true");
    ui.click("agree");
    assert_eq!(ui.text("on"), "false");
}

#[test]
fn a_select_lists_its_options_and_a_textarea_its_rows() {
    let ui = TestUi::new(buttons_and_inputs);
    assert_eq!(ui.count("select[data-t=pick].aio-select option"), 2);
    assert_eq!(ui.count("select[data-t=pick] option[value=b]:checked"), 1);
    assert_eq!(ui.count("textarea[data-t=bio].aio-textarea[rows='5']"), 1);
}

fn fields() -> View {
    let email = signal(String::new);
    rsx! {
        Field { label: "Email", error: email.get().is_empty().then(|| "Required".to_string()), required: true, "data-t": "email-field",
            Input { "data-t": "email", value: email.get(), oninput: move |v| email.set(v) }
        }
        Field { label: "Name", hint: "As on your card",
            Input { "data-t": "name", id: "mine" }
        }
        Field { label: "Notify",
            Checkbox { "data-t": "notify", label: "Email me" }
        }
        Field { label: "Size",
            RadioGroup { "data-t": "size", options: vec!["s".into(), "m".into()], value: "s" }
        }
    }
}

#[test]
fn a_field_wires_its_label_error_and_required_to_its_control() {
    let mut ui = TestUi::new(fields);
    let email = "[data-t=email-field]";
    assert_eq!(
        ui.count(&format!("{email} label.aio-field__label[for$='-control']")),
        1,
        "the label targets the control"
    );
    assert_eq!(ui.count(&format!("{email} .aio-field__req")), 1);
    let input =
        format!("{email} input[id$='-control'][aria-invalid=true][aria-required=true][aria-describedby$='-error']");
    assert_eq!(ui.count(&input), 1, "the error is said, not only shown");
    assert_eq!(ui.text("email-field"), "Email *Required");
    ui.type_text("email", "a@b.c");
    assert_eq!(
        ui.count(&format!("{email} [aria-invalid]")),
        0,
        "the control follows the field, though its props didn't change"
    );
    assert_eq!(ui.count(&format!("{email} .aio-field__error")), 0);
}

#[test]
fn a_hint_describes_and_the_callers_own_say_wins() {
    let ui = TestUi::new(fields);
    assert_eq!(ui.count("[data-t=name][id=mine][aria-describedby$='-hint']"), 1);
    assert_eq!(ui.count("[data-t=name][aria-invalid]"), 0);
}

#[test]
fn no_for_onto_a_group_or_a_self_labelled_checkbox() {
    let mut ui = TestUi::new(fields);
    assert_eq!(ui.count("label.aio-field__label[for]"), 2, "only the two text inputs are targeted");
    assert_eq!(named(&mut ui, "[data-t=notify]:not([id])"), "Email me");
    assert_eq!(named(&mut ui, "[data-t=size][role=group]"), "Size", "the field names the group");
}

fn choices() -> View {
    let size = signal(|| "s".to_string());
    let dark = signal(|| false);
    rsx! {
        RadioGroup { label: "Size", options: vec!["s".into(), "m".into(), Opt { value: "l".into(), label: "l".into(), disabled: true, view: None }],
            value: size.get(), onchange: move |v| size.set(v)
        }
        p { "data-t": "size", "{size}" }
        Switch { "data-t": "dark", label: "Dark mode", checked: dark.get(), onchange: move |v| dark.set(v) }
        p { "data-t": "dark-on", "{dark}" }
    }
}

#[test]
fn radios_share_one_name_and_each_is_named() {
    let ui = TestUi::new(choices);
    assert_eq!(ui.count("[role=group][aria-label=Size] input[type=radio][name^='aio-radio-']"), 3);
    assert_eq!(ui.count("input[type=radio][aria-label=m]"), 1);
    assert_eq!(ui.count("input[type=radio][value=s]:checked"), 1);
    assert_eq!(ui.count(".aio-radio-row[data-disabled] input[disabled]"), 1);
}

#[test]
fn a_switch_is_a_real_checkbox_and_reports_the_new_state() {
    let mut ui = TestUi::new(choices);
    assert_eq!(named(&mut ui, "input[type=checkbox][role=switch].aio-switch"), "Dark mode");
    ui.click("dark");
    assert_eq!(ui.text("dark-on"), "true");
}

fn tabs() -> View {
    let on = signal(|| true);
    let mut tabs = vec![
        Tab::new("general settings", "General", rsx! { p { "data-t": "p1", "one" } }),
        Tab::new("b", "Beta", rsx! { p { "data-t": "p2", "two" } }).disabled(),
        Tab::new("c", "Gamma", rsx! { p { "data-t": "p3", "three" } }),
    ];
    if !on.get() {
        tabs.remove(0);
    }
    rsx! {
        Tabs { "data-t": "tabs", label: "Sections", tabs, onchange: log }
        Tabs { "data-t": "stale", value: "gone", tabs: vec![Tab::new("x", "X", rsx! {}), Tab::new("y", "Y", rsx! {})] }
        button { "data-t": "drop", onclick: move |_| on.set(false), "drop" }
    }
}

#[test]
fn exactly_one_tab_is_in_the_tab_order_and_the_panel_is_its() {
    let ui = TestUi::new(tabs);
    let t = "[data-t=tabs]";
    assert_eq!(ui.count(&format!("{t} [role=tablist][aria-label=Sections] [role=tab]")), 3);
    assert_eq!(ui.count(&format!("{t} [role=tab][tabindex='0']")), 1);
    assert_eq!(ui.count(&format!("{t} [role=tab][aria-selected=true][tabindex='0'][data-t='general settings']")), 1);
    assert_eq!(ui.count(&format!("{t} [role=tab][id$='-tab-general%20settings']")), 1, "a spaced id is one DOM id");
    assert_eq!(ui.count(&format!("{t} [role=tabpanel][aria-labelledby$='-tab-general%20settings'][tabindex='0']")), 1);
    assert_eq!(ui.count(&format!("{t} [role=tab][aria-controls$='-panel']")), 3, "every tab names the one panel");
    assert!(ui.present("p1") && ui.absent("p3"), "only the active panel renders");
}

#[test]
fn arrows_move_home_and_end_jump_and_disabled_tabs_are_skipped() {
    // One key from tab `from` (made active by a click), on a fresh page.
    let step = |from: &str, key: Key| {
        let mut ui = TestUi::new(tabs);
        ui.click(from);
        said();
        press(&mut ui, from, key);
        (said(), ui.present("p3"))
    };
    assert_eq!(step("general settings", Key::ArrowRight), (vec!["c".into()], true), "Beta is disabled");
    assert_eq!(step("general settings", Key::ArrowDown).0, ["c"]);
    assert_eq!(step("c", Key::ArrowRight).0, ["general settings"], "wraps");
    assert_eq!(step("general settings", Key::ArrowLeft).0, ["c"], "wraps back");
    assert_eq!(step("general settings", Key::End).0, ["c"]);
    assert_eq!(step("c", Key::Home).0, ["general settings"]);
    let mut ui = TestUi::new(tabs);
    ui.click("b");
    assert_eq!(said(), Vec::<String>::new(), "a disabled tab can't be chosen");
}

fn mirrored() -> View {
    let rtl = signal(|| true);
    let three = |p: &str| ["a", "b", "c"].map(|t| Tab::new(format!("{p}{t}"), t, rsx! {})).to_vec();
    rsx! {
        Direction { rtl: rtl.get(),
            Tabs { "data-t": "read", tabs: three(""), onchange: log }
            Tabs { "data-t": "said", rtl: false, tabs: three("x"), onchange: log }
        }
        button { "data-t": "ltr", onclick: move |_| rtl.set(false), "ltr" }
    }
}

#[test]
fn tabs_mirror_in_a_right_to_left_part_of_the_page() {
    // aio tests: Tabs reads the closest [dir].
    let mut ui = TestUi::new(mirrored);
    assert_eq!(ui.count("div[dir=rtl] [data-t=read]"), 1);
    press(&mut ui, "a", Key::ArrowLeft);
    assert_eq!(said(), ["b"], "ArrowLeft is forward right to left");
    ui.click("ltr");
    assert_eq!(ui.count("div[dir=ltr] [data-t=read]"), 1);
    press(&mut ui, "b", Key::ArrowLeft);
    assert_eq!(said(), ["a"], "it follows a change of direction");
    let mut ui = TestUi::new(mirrored);
    press(&mut ui, "xa", Key::ArrowLeft);
    assert_eq!(said(), ["xc"], "a tab list's own rtl wins");
}

#[test]
fn a_tab_that_is_gone_falls_back_to_the_first_enabled_one() {
    let mut ui = TestUi::new(tabs);
    press(&mut ui, "general settings", Key::End);
    ui.click("drop");
    assert_eq!(ui.count("[data-t=tabs] [role=tab][tabindex='0'][data-t=c]"), 1);
    assert!(ui.present("p3"));
    assert_eq!(
        ui.count("[data-t=stale] [role=tab][tabindex='0'][data-t=x]"),
        1,
        "a stale controlled value keeps a tab stop"
    );
}

#[test]
fn a_disabled_controlled_tab_leaves_the_tab_stop_on_an_enabled_one() {
    let disabled = || {
        let tabs = vec![
            Tab::new("a", "Alpha", rsx! {}),
            Tab::new("b", "Beta", rsx! {}).disabled(),
            Tab::new("c", "Gamma", rsx! {}),
        ];
        styled(rsx! { Tabs { value: "b", tabs } })
    };
    let ui = TestUi::new(disabled);
    assert_eq!(ui.count("[role=tab][tabindex='0']"), 1);
    assert_eq!(ui.count("[role=tab][tabindex='0'][data-t=a]"), 1, "not the disabled active tab");
    assert_eq!(ui.count("[role=tab][tabindex='0'][data-t=b]"), 0);
}

fn crowded() -> View {
    let six = |p: &str| {
        ["Overview", "Memory", "Compute", "Power", "Clocks", "History"]
            .map(|t| Tab::new(format!("{p}{t}"), t, rsx! {}))
            .to_vec()
    };
    styled(rsx! {
        div { style: "width: 420px",
            Tabs { "data-t": "wrapped", tabs: six("") }
            Tabs { "data-t": "scrolled", scroll: true, tabs: six("s") }
        }
    })
}

#[test]
fn tabs_that_do_not_fit_wrap_unless_asked_to_scroll() {
    let mut ui = TestUi::new(crowded);
    let fits = |ui: &mut TestUi, t: &str| {
        ui.eval(&format!("(() => {{ const l = document.querySelector('[data-t={t}] [role=tablist]'); return l.scrollWidth <= l.clientWidth }})()"))
    };
    assert_eq!(fits(&mut ui, "wrapped"), true, "no scrollbar under the tabs");
    assert!(ui.rect("History").y > ui.rect("Overview").y, "a second row");
    assert_eq!(fits(&mut ui, "scrolled"), false, "one row that scrolls");
    assert_eq!(ui.rect("sHistory").y, ui.rect("sOverview").y);
    assert_eq!(ui.style("wrapped/Overview", "box-shadow"), "none", "the look's button stays out of a tab");
}

/// How far `t`'s label starts from its box's left edge, in px.
fn label_start(ui: &mut TestUi, t: &str) -> f64 {
    let js = format!(
        "(() => {{ const b = document.querySelector('[data-t={t}]'), r = document.createRange(); \
         r.selectNodeContents(b); return r.getBoundingClientRect().left - b.getBoundingClientRect().left }})()"
    );
    ui.eval(&js).as_f64().unwrap()
}

fn rail() -> View {
    let page = signal(|| "home".to_string());
    styled(rsx! {
        button { "data-t": "before", "before" }
        NavList { "data-t": "rail", label: "Pages", value: page.get(), onchange: move |id: String| { log(id.clone()); page.set(id) },
            items: vec![
                NavItem::new("home", "Home"),
                NavItem::new("jobs", rsx! { span { "aria-hidden": "true", "▶" } "Jobs" }),
                NavItem::new("logs", "Logs").disabled(),
                NavItem::new("settings", "Settings"),
            ],
        }
        NavList { "data-t": "own", items: vec![NavItem::new("x", "X").disabled(), NavItem::new("y", "Y")] }
        button { "data-t": "after", "after" }
    })
}

#[test]
fn a_nav_list_marks_the_current_page_and_is_one_tab_stop() {
    let mut ui = TestUi::new(rail);
    assert_eq!(ui.count("nav[aria-label=Pages][data-t=rail] > ul > li > button"), 4);
    assert_eq!(ui.count("[data-t=rail] [aria-current]"), 1);
    assert_eq!(ui.attr("home", "aria-current").as_deref(), Some("page"));
    assert_eq!(ui.count("[data-t=rail] [tabindex='0']"), 1);
    assert_eq!(ui.attr("home", "tabindex").as_deref(), Some("0"));
    assert_eq!(ui.attr("y", "aria-current").as_deref(), Some("page"), "uncontrolled: the first enabled item");
    let (item, rail) = (ui.rect("home"), ui.rect("rail"));
    assert_eq!(item.width, rail.width, "an item fills the rail");
    let start = label_start(&mut ui, "home");
    assert!(start < 20.0, "its label starts at the start: {start}");
}

#[test]
fn arrows_move_focus_through_a_nav_list_and_enter_opens_the_page() {
    let mut ui = TestUi::new(rail);
    press(&mut ui, "home", Key::ArrowDown);
    assert_eq!(ui.focused().as_deref(), Some("jobs"));
    assert_eq!(said(), Vec::<String>::new(), "focus moves, the page doesn't");
    ui.press_key(Key::ArrowDown, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("settings"), "the disabled item is skipped");
    ui.press_key(Key::ArrowDown, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("home"), "wraps");
    ui.press_key(Key::End, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("settings"));
    ui.press_key(Key::Home, Modifiers::empty());
    ui.press_key(Key::ArrowUp, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("settings"), "wraps back");
    ui.press_key(Key::Enter, Modifiers::empty());
    assert_eq!(said(), ["settings"]);
    assert_eq!(ui.attr("settings", "aria-current").as_deref(), Some("page"));
    ui.click("y");
    assert_eq!(ui.attr("y", "aria-current").as_deref(), Some("page"));
    ui.click("x");
    assert_eq!((ui.attr("x", "aria-current"), said()), (None, vec![]), "a disabled item opens nothing");
}

#[test]
fn tab_leaves_a_nav_list_and_comes_back_where_it_left() {
    let mut ui = TestUi::new(rail);
    press(&mut ui, "home", Key::ArrowDown);
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("y"), "one stop per list");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.focused().as_deref(), Some("jobs"), "back on the item last left");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.focused().as_deref(), Some("before"));
    ui.click("settings");
    tab_to(&mut ui, "settings");
    assert_eq!(ui.count("[data-t=rail] [tabindex='0']"), 1, "the new page is the stop");
}

fn plain() -> View {
    styled(rsx! {
        aside { style: "width: 240px",
            button { "data-t": "row", class: "aio-plain", style: "display: flex; width: 100%", "Row" }
            button { "data-t": "look", style: "width: 100%", "Look" }
        }
        Menu { "data-t": "acts", label: "Actions", trigger: rsx! { "⋯" }, items: vec![MenuItem::new("edit", "Edit")] }
    })
}

#[test]
fn a_plain_button_and_the_kits_quiet_ones_keep_the_looks_button_out() {
    let mut ui = TestUi::new(plain);
    assert!(label_start(&mut ui, "look") > 40.0, "the look centres a bare button");
    assert!(label_start(&mut ui, "row") < 1.0, "a plain one starts at the start");
    for (p, v) in [
        ("box-shadow", "none"),
        ("padding-top", "0px"),
        ("border-top-width", "0px"),
        ("min-height", "0px"),
        ("background-color", "rgba(0, 0, 0, 0)"),
    ] {
        assert_eq!(ui.style("row", p), v, "{p}");
    }
    ui.click("menuTrigger");
    assert!(label_start(&mut ui, "edit") < 20.0, "a menu item's label starts at the start");
    assert_eq!(ui.style("edit", "box-shadow"), "none");
}

/// Under the look, a button's label is centred as a flex box's: a row
/// takes `.aio-plain` or an app's rule; `text-align` moves nothing.
#[test]
fn under_the_look_a_list_row_of_buttons_starts_where_the_app_says() {
    let mut ui = TestUi::new(|| {
        let css = theme_css(theme::hue("kit")) + theme::LOOK;
        rsx! {
            style { {aio::ui::page_css(&[&css], false)} }
            style { ".hit {{ justify-content: flex-start; box-shadow: none }} .left {{ text-align: left }}" }
            aside { style: "width: 240px",
                button { "data-t": "look", style: "width: 100%", "Look" }
                button { "data-t": "left", class: "left", style: "width: 100%", "Left" }
                button { "data-t": "row", class: "aio-plain", style: "width: 100%", "Row" }
                button { "data-t": "own", class: "hit", style: "width: 100%", "Own" }
            }
        }
    });
    assert!(label_start(&mut ui, "look") > 40.0, "a button's label is centred");
    assert!(label_start(&mut ui, "left") > 40.0, "text-align moves no flex box's label");
    assert!(label_start(&mut ui, "row") < 1.0, "a plain row starts at the start");
    assert!(label_start(&mut ui, "own") < 20.0, "an app's rule beats the look's");
    assert_eq!(
        ["look", "row", "own"].map(|t| ui.style(t, "box-shadow") == "none"),
        [false, true, true],
        "and its shadow"
    );
}

// Unstyled: the menu as markup, its placement not under test.
fn menu() -> View {
    rsx! {
        Menu { "data-t": "actions", label: "Actions", trigger: rsx! { "⋯" }, onselect: log,
            items: vec![MenuItem::new("edit", "Edit"), MenuItem::new("lock", "Lock").disabled(), MenuItem::new("delete", "Delete").danger()]
        }
    }
}

#[test]
fn a_menu_is_closed_and_says_so() {
    let ui = TestUi::new(menu);
    assert_eq!(ui.count("[role=menu]"), 0);
    assert_eq!(ui.count("[data-t=menuTrigger][aria-haspopup=menu][aria-expanded=false]:not([aria-controls])"), 1);
}

#[test]
fn a_click_opens_it_and_escape_and_tab_close_it() {
    let mut ui = TestUi::new(menu);
    ui.click("menuTrigger");
    assert_eq!(ui.count("[role=menu][aria-label=Actions] [role=menuitem][tabindex='-1']"), 3);
    assert_eq!(
        ui.count("[data-t=menuTrigger][aria-expanded=true][aria-controls^='aio-menu-']"),
        1,
        "names the list while it exists"
    );
    assert_eq!(ui.count("[data-t=delete].aio-menu__item--danger"), 1);
    press(&mut ui, "menuTrigger", Key::Escape);
    assert_eq!(ui.count("[role=menu]"), 0);
    press(&mut ui, "menuTrigger", Key::ArrowDown);
    assert_eq!(ui.count("[role=menu]"), 1, "ArrowDown opens it");
    press(&mut ui, "menuTrigger", Key::Tab);
    assert_eq!(ui.count("[role=menu]"), 0, "Tab leaves");
    ui.click("menuTrigger");
    ui.click("menuTrigger");
    assert_eq!(ui.count("[role=menu]"), 0, "the trigger toggles it");
}

#[test]
fn the_arrows_carry_focus_through_the_items_and_escape_brings_it_back() {
    let mut ui = TestUi::new(menu);
    press(&mut ui, "menuTrigger", Key::ArrowDown);
    assert_eq!(ui.focused().as_deref(), Some("edit"), "opened on the first item");
    ui.press_key(Key::ArrowDown, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("delete"), "the disabled one is skipped");
    ui.press_key(Key::Home, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("edit"));
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!((ui.count("[role=menu]"), ui.focused().as_deref()), (0, Some("menuTrigger")), "closed, focus back");
    press(&mut ui, "menuTrigger", Key::ArrowUp);
    assert_eq!(ui.focused().as_deref(), Some("delete"), "ArrowUp opens on the last");
}

#[test]
fn a_click_outside_closes_it_and_leaves_focus_where_it_lands() {
    // The scrim covers the window (the kit's `position: fixed; inset: 0`, under the list).
    let mut ui = TestUi::new(|| styled(menu()));
    press(&mut ui, "menuTrigger", Key::ArrowDown);
    ui.click("menuScrim");
    assert_eq!(ui.count("[role=menu]"), 0);
    assert_ne!(ui.focused().as_deref(), Some("menuTrigger"), "focus isn't pulled back, unlike Escape");
    assert_eq!(said(), Vec::<String>::new(), "nothing chosen");
}

#[test]
fn the_tab_arrows_move_focus_with_the_choice() {
    let mut ui = TestUi::new(tabs);
    press(&mut ui, "general settings", Key::ArrowRight);
    assert_eq!(ui.focused().as_deref(), Some("c"));
}

/// An arrow's focus move is the page's, inside the key event: no round
/// trip to the views before the next key.
#[test]
fn tabs_and_a_nav_list_move_the_focus_in_the_key_event_itself() {
    let arrow = |t: &str| {
        format!(
            "(() => {{ const el = document.querySelector('[data-t=\"{t}\"]'); el.focus(); \
             el.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'ArrowDown', bubbles: true, cancelable: true }})); \
             return document.activeElement.dataset.t }})()"
        )
    };
    assert_eq!(TestUi::new(tabs).eval(&arrow("general settings")), "c");
    assert_eq!(TestUi::new(rail).eval(&arrow("home")), "jobs");
}

#[test]
fn choosing_reports_the_id_and_a_disabled_item_does_nothing() {
    let mut ui = TestUi::new(menu);
    ui.click("menuTrigger");
    ui.click("lock");
    assert_eq!(said(), Vec::<String>::new());
    ui.click("edit");
    assert_eq!(said(), ["edit"]);
    assert_eq!(ui.count("[role=menu]"), 0, "choosing closes it");
}

fn statuses() -> View {
    let shown = signal(|| true);
    styled(rsx! {
        div { "data-t": "half-row", Progress { "data-t": "half", value: 42.0, label: "Upload", show_value: true } }
        Progress { "data-t": "busy", label: "Working" }
        Progress { "data-t": "nan", value: f64::NAN, show_value: true }
        div { "data-t": "over-row", Progress { "data-t": "over", value: 150.0, show_value: true } }
        Alert { "data-t": "saved", tone: Tone::Success, title: "Saved", "All good" }
        if shown.get() {
            Alert { "data-t": "failed", tone: Tone::Error, ondismiss: move |_| shown.set(false), "Broke" }
        }
        Tooltip { "data-t": "tip", text: "Copies the link",
            Button { "data-t": "copy", "Copy" }
        }
        Tooltip { "data-t": "tip2", text: "Your address", bubble_id: "mail-tip",
            Field { label: "Mail", hint: "Never shared", Input { "data-t": "mail" } }
            button { "data-t": "plain", "aria-describedby": "mail-tip", "?" }
        }
        Breadcrumb { "data-t": "crumbs", items: vec![Crumb::new("Home").href("/"), Crumb::new("Docs").href("/docs"), Crumb::new("Kit")] }
        Skeleton { "data-t": "one", width: "4em" }
        Skeleton { "data-t": "three", lines: 3 }
        EmptyState { "data-t": "empty", icon: "📭", title: "No mail", description: "Nothing arrived yet.",
            action: rsx! { Button { "Refresh" } }
        }
    })
}

#[test]
fn progress_carries_a_value_or_none_and_its_label_never_contradicts_the_bar() {
    let ui = TestUi::new(statuses);
    assert_eq!(ui.count("progress[data-t=half][value='42'][max='100'][aria-label=Upload]"), 1);
    assert_eq!(ui.count("progress[data-t=busy]:not([value])"), 1, "indeterminate");
    assert_eq!(ui.count("progress[data-t=nan]:not([value])"), 1, "a non-finite value degrades to indeterminate");
    assert_eq!(ui.count(".aio-progress__value"), 2, "no number beside an unknown");
    let shown: Vec<String> = ["half", "over"].map(|t| ui.text(&format!("{t}-row"))).into();
    assert_eq!(shown, ["42%", "100%"], "the label clamps as the bar does");
}

#[test]
fn only_an_error_interrupts_and_dismiss_exists_only_when_it_does_something() {
    let mut ui = TestUi::new(statuses);
    assert_eq!(ui.count("[data-t=saved][role=note].aio-alert--success .aio-alert__title"), 1);
    assert_eq!(ui.count("[data-t=saved] .aio-alert__x"), 0);
    assert_eq!(ui.count("[data-t=failed][role=alert]"), 1);
    ui.click("alertDismiss");
    assert!(ui.absent("failed"));
}

/// The theme's status colours (`--aio-ok`, `--aio-warn`) reach the kit's
/// marks, as `--aio-danger` does.
#[test]
fn success_and_warning_marks_take_the_themes_status_colours() {
    let ui = TestUi::new(|| {
        styled(rsx! {
            style { ":root {{ --aio-ok: rgb(1, 2, 3); --aio-warn: rgb(4, 5, 6) }}" }
            Alert { "data-t": "ok", tone: Tone::Success, "Saved" }
            Alert { "data-t": "warn", tone: Tone::Warn, "Slow" }
            ConnectionStatus { status: aio::Status { conn: aio::Conn::Offline, ..aio::Status::LOCAL } }
        })
    });
    assert_eq!(ui.style("ok", "border-inline-start-color"), "rgb(1, 2, 3)");
    assert_eq!(ui.style("warn", "border-inline-start-color"), "rgb(4, 5, 6)");
    assert_eq!(ui.style("connStatus", "color"), "rgb(4, 5, 6)");
}

#[test]
fn a_tooltip_shows_on_hover_and_escape_puts_it_away() {
    let mut ui = TestUi::new(statuses);
    let bubble = ui.attr("copy", "aria-describedby").expect("the control is described, not its wrapper");
    assert_eq!(ui.count(&format!("[data-t=tip] [role=tooltip][id^='aio-tip-'][id='{bubble}']")), 1);
    assert_eq!(ui.count("[data-t=tip] .aio-tip__trigger[aria-describedby]"), 0);
    assert_eq!(ui.count("[data-t=tip2] [role=tooltip]#mail-tip"), 1);
    assert!(
        ui.attr("mail", "aria-describedby").is_some_and(|d| d.ends_with("-hint mail-tip")),
        "the hint, then the tip"
    );
    assert_eq!(ui.count("[data-t=tip][data-hidden]"), 0);
    press(&mut ui, "copy", Key::Escape);
    assert_eq!(ui.count("[data-t=tip][data-hidden]"), 1);
}

#[test]
fn hints_labels_separators_and_icons_take_any_view_or_state() {
    // aio's Field.hint, RadioOption.label, Breadcrumb.separator, EmptyState.icon: any view.
    let mut ui = TestUi::new(|| {
        let n = signal(|| 1u32);
        rsx! {
            button { "data-t": "more", onclick: move |_| n += 1, "more" }
            Field { label: "Name", hint: rsx! { b { "data-t": "bold-hint", "Bold" } }, Input { "data-t": "a" } }
            Field { label: "Count", hint: "{n} left", Input { "data-t": "b" } }
            RadioGroup { label: "Size", options: vec![Opt::from("s").view(rsx! { i { "data-t": "small", "Small" } })] }
            Breadcrumb { "data-t": "crumbs", separator: rsx! { span { "data-t": "sep", "›" } }, items: vec![Crumb::new("A").href("/"), Crumb::new("B")] }
            EmptyState { "data-t": "empty", icon: rsx! { svg { "data-t": "pic" } }, title: "None" }
        }
    });
    assert_eq!(ui.text("bold-hint"), "Bold");
    let hint = |ui: &mut TestUi| {
        ui.eval("document.querySelectorAll('.aio-field__hint')[1].textContent").as_str().unwrap_or_default().to_string()
    };
    assert_eq!(hint(&mut ui), "1 left");
    ui.click("more");
    assert_eq!(hint(&mut ui), "2 left", "a hint that reads state follows it");
    assert_eq!(ui.text("small"), "Small");
    assert_eq!(ui.count("input[type=radio][aria-label=s]"), 1, "the label still names it");
    assert_eq!(ui.text("sep"), "›");
    assert_eq!(ui.count("[data-t=empty] [aria-hidden=true] svg[data-t=pic]"), 1);
}

#[test]
fn a_window_listener_hears_any_event_type_until_it_goes() {
    // aio's onWindowEvent(type): any DOM event, its plain fields, each one.
    let mut ui = TestUi::new(|| {
        let (heard, on) = (signal(Vec::<String>::new), signal(|| true));
        rsx! {
            button { "data-t": "off", onclick: move |_| on.set(false), "off" }
            if on.get() {
                Listener { heard }
            }
            p { "data-t": "heard", {heard.get().join(",")} }
        }
    });
    ui.eval("dispatchEvent(new CustomEvent('ping', { detail: 1 })); dispatchEvent(new MouseEvent('pong', { clientX: 3 })); dispatchEvent(new MouseEvent('pong', { clientX: 4 }))");
    let want = "ping,pong 3,pong 4";
    for _ in 0..200 {
        if ui.text("heard") == want {
            break;
        }
        ui.eval("0");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ui.text("heard"), want);
    ui.click("off");
    ui.eval("dispatchEvent(new CustomEvent('ping'))");
    std::thread::sleep(Duration::from_millis(300));
    ui.eval("0");
    assert_eq!(ui.text("heard"), "ping,pong 3,pong 4", "removed with its component");
    assert_eq!(
        ui.eval("Object.keys(window.__aioOff || {}).length"),
        serde_json::json!(0),
        "its page listener went too"
    );
}

#[component]
fn Listener(heard: Signal<Vec<String>>) -> View {
    let say = move |e: serde_json::Value| {
        let x = e["clientX"].as_f64().map_or(String::new(), |x| format!(" {x}"));
        heard.write().push(format!("{}{x}", e["type"].as_str().unwrap_or_default()))
    };
    use_window_listener("ping", say);
    use_window_listener("pong", say);
    rsx! {}
}

#[test]
fn a_tooltip_sits_on_the_side_it_is_placed() {
    let mut ui = TestUi::new(|| {
        styled(rsx! {
            div { style: "padding: 80px 200px",
                for (t, p) in [("top", Placement::Top), ("bottom", Placement::Bottom), ("left", Placement::Left), ("right", Placement::Right)] {
                    Tooltip { key: "{t}", "data-t": t, text: "Tip", placement: p, button { "{t}" } }
                }
            }
        })
    });
    let boxes = |ui: &mut TestUi, t: &str| {
        let r = ui.eval(&format!(
            "(() => {{ const w = document.querySelector('[data-t={t}]'), a = w.firstElementChild.getBoundingClientRect(), \
             b = w.lastElementChild.getBoundingClientRect(); return [a.left, a.right, a.top, a.bottom, b.left, b.right, b.top, b.bottom] }})()"
        ));
        let n: Vec<f64> = r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        ([n[0], n[1], n[2], n[3]], [n[4], n[5], n[6], n[7]])
    };
    let mid = |a: f64, b: f64| (a + b) / 2.0;
    let (a, b) = boxes(&mut ui, "top");
    assert!(b[3] <= a[2], "above: {a:?} {b:?}");
    let (a, b) = boxes(&mut ui, "bottom");
    assert!(b[2] >= a[3], "below: {a:?} {b:?}");
    for (side, left) in [("left", true), ("right", false)] {
        let (a, b) = boxes(&mut ui, side);
        assert!(if left { b[1] <= a[0] } else { b[0] >= a[1] }, "{side}: {a:?} {b:?}");
        assert!((mid(a[2], a[3]) - mid(b[2], b[3])).abs() < 1.0, "{side}: centred on the trigger's height");
    }
}

#[test]
fn a_tooltip_leaves_a_clipping_box_and_flips_where_it_has_no_room() {
    let mut ui = TestUi::new(|| {
        styled(rsx! {
            div { "data-t": "box", style: "overflow: auto; width: 120px; height: 40px; margin: 0 0 0 200px",
                Tooltip { "data-t": "up", text: "A long hint that is wider than its box", button { "up" } }
            }
            div { style: "padding: 200px 200px 0",
                Tooltip { "data-t": "room", text: "Room above", button { "room" } }
            }
        })
    });
    let rects = |ui: &mut TestUi, t: &str| {
        let r = ui.eval(&format!(
            "(() => {{ const w = document.querySelector('[data-t={t}]'), a = w.firstElementChild.getBoundingClientRect(), \
             b = w.lastElementChild.getBoundingClientRect(); return [a.left, a.right, a.top, a.bottom, b.left, b.right, b.top, b.bottom] }})()"
        ));
        r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<f64>>()
    };
    let n = rects(&mut ui, "up");
    assert!(n[6] >= n[3], "no room above at the window's top: it shows below: {n:?}");
    assert!(n[5] - n[4] > 120.0, "wider than the box around it: {n:?}");
    assert!(((n[4] + n[5]) / 2.0 - (n[0] + n[1]) / 2.0).abs() < 1.0, "still centred on its trigger: {n:?}");
    ui.hover("up");
    let seen = ui.eval(
        "(() => { const b = document.querySelector('[data-t=up] [role=tooltip]'), r = b.getBoundingClientRect(); \
         b.style.pointerEvents = 'auto'; const hit = [r.left + 2, r.right - 2].map(x => document.elementFromPoint(x, r.top + r.height / 2) === b); \
         b.style.pointerEvents = ''; return hit })()",
    );
    assert_eq!(seen, serde_json::json!([true, true]), "both ends show: the box clips none of it");
    let n = rects(&mut ui, "room");
    assert!(n[7] <= n[2], "with room it stays above: {n:?}");
}

fn trail() -> View {
    rsx! {
        Breadcrumb { "data-t": "trail",
            items: vec![Crumb::new("Docs").href("#docs"), Crumb::new("Kit").onclick(EventHandler::new(|_| log("kit"))), Crumb::new("Here")]
        }
    }
}

#[test]
fn a_crumb_with_an_href_follows_it_and_one_with_onclick_calls_it() {
    let mut ui = TestUi::new(trail);
    ui.click("css=[data-t=trail] li:nth-child(1) a");
    assert_eq!(ui.eval("location.hash"), serde_json::json!("#docs"));
    ui.click("css=[data-t=trail] li:nth-child(2) a");
    assert_eq!(said(), ["kit"]);
}

#[test]
fn the_current_crumb_is_no_link_and_skeletons_are_not_announced() {
    let ui = TestUi::new(statuses);
    assert_eq!(ui.count("nav[data-t=crumbs][aria-label=Breadcrumb] a"), 2);
    assert_eq!(ui.count("[data-t=crumbs] li:last-child span[aria-current=page]"), 1);
    assert_eq!(ui.count("[data-t=crumbs] .aio-crumbs__sep[aria-hidden=true]"), 2);
    assert_eq!(
        ui.count("span[data-t=one].aio-skel[aria-hidden=true][style*='width']"),
        1,
        "one line is the component, attributes and all"
    );
    assert_eq!(ui.count("[data-t=three][aria-hidden=true] .aio-skel"), 3);
    assert_eq!(ui.text("empty"), "📭No mailNothing arrived yet.Refresh");
    assert_eq!(ui.count("[data-t=empty] .aio-empty__icon[aria-hidden=true]"), 1);
}

#[derive(Clone, PartialEq)]
struct Person {
    name: &'static str,
    age: u32,
}

fn data() -> View {
    let page = signal(|| 1u32);
    let stale = signal(|| 9u32);
    let rows = vec![Person { name: "Ada", age: 36 }, Person { name: "Alan", age: 41 }];
    let cols = vec![
        Column::text("Name", |p: &Person| p.name.into()),
        Column::view("Age", |p: &Person, _| {
            let (name, age) = (p.name, p.age);
            rsx! { input { "data-t": "age-{name}", value: "{age}" } }
        })
        .align(Align::End),
    ];
    rsx! {
        Table { "data-t": "people", columns: cols.clone(), rows, key_of: |p: Person| p.name.to_string(), onrow: move |(p, i): (Person, usize)| log(format!("{} {i}", p.name)) }
        Table { "data-t": "nobody", columns: Vec::<Column<Person>>::new(), rows: vec![], empty: rsx! { "Nobody yet" } }
        Pagination { "data-t": "pager", page: page.get(), pages: 10, onpage: move |p| page.set(p) }
        Pagination { "data-t": "stale", page: stale.get(), pages: 3, onpage: move |p| stale.set(p) }
        p { "data-t": "stale-page", "{stale}" }
        Card { "data-t": "card", title: rsx! { "Title" }, footer: rsx! { "Foot" }, "Body" }
        Stack { "data-t": "stack", gap: "4px", "a" }
        Row { "data-t": "row", "b" }
        Spinner { "data-t": "spin" }
        Avatar { "data-t": "ada", name: "Ada Lovelace" }
        Avatar { "data-t": "pic", name: "Ada", src: "a.png", size: 48 }
    }
}

#[test]
fn a_table_renders_its_columns_and_a_row_opens_by_click_or_key() {
    let mut ui = TestUi::new(data);
    assert_eq!(ui.count("[data-t=people] th.aio-th"), 2);
    assert_eq!(ui.count("[data-t=people] tbody tr.aio-tr--click[tabindex='0']"), 2);
    assert_eq!(ui.count("[data-t=people] td[style*='text-align:end'] input"), 2);
    assert!(ui.text("people").contains("Ada") && ui.text("people").contains("Alan"));
    ui.click("age-Alan");
    assert_eq!(said(), ["Alan 1"]);
    press(&mut ui, "age-Ada", Key::Enter);
    assert_eq!(said(), Vec::<String>::new(), "Enter in a cell's input is the input's");
    assert_eq!(ui.count("[data-t=nobody] td.aio-table__empty[colspan='1']"), 1, "the empty row spans a column");
    assert_eq!(ui.text("nobody"), "Nobody yet");
}

#[test]
fn the_pager_windows_marks_the_current_page_and_clamps() {
    let mut ui = TestUi::new(data);
    let p = "[data-t=pager]";
    assert_eq!(ui.count(&format!("nav{p}[aria-label=Pagination] [aria-label^='Page ']")), 5);
    assert_eq!(ui.count(&format!("{p} [aria-current=page][aria-label='Page 1'].aio-page__btn--current")), 1);
    assert_eq!(ui.count(&format!("{p} [data-t=pagePrev][disabled]")), 1);
    ui.click("pager/pageNext");
    ui.click("pager/page3");
    assert_eq!(ui.count(&format!("{p} [aria-current=page][aria-label='Page 3']")), 1);
    assert_eq!(ui.count(&format!("{p} [aria-label^='Page ']")), 5);
    // Out of range (page 9 of 3): every enabled button leads back in.
    assert_eq!(ui.count("[data-t=stale] [data-t=pagePrev]:not([disabled])"), 1);
}

#[test]
fn cards_stacks_spinners_and_avatars() {
    let ui = TestUi::new(data);
    assert_eq!(ui.count("[data-t=card] .aio-card__title + .aio-card__body + .aio-card__footer"), 1);
    assert_eq!(ui.count("[data-t=stack][style*='flex-direction:column'][style*='gap:4px']"), 1);
    assert_eq!(ui.count("[data-t=row][style*='flex-wrap:wrap']"), 1);
    assert_eq!(ui.count("[data-t=spin][role=status][aria-label=Loading]"), 1);
    assert_eq!(ui.text("ada"), "AL");
    assert_eq!(ui.count("[data-t=ada][role=img][aria-label='Ada Lovelace'][style*='hsl(']"), 1);
    assert_eq!(ui.count("[data-t=pic] img.aio-avatar__img[alt=Ada][width='48']"), 1);
}

fn dialogs() -> View {
    let a = signal(|| false);
    let b = signal(|| false);
    let stuck = signal(|| false);
    // Only room around each dialog: the headless layout misplaces the kit's fixed overlay.
    rsx! {
        style { ".aio-modal-backdrop{{padding:20px}}" }
        button { "data-t": "open-a", onclick: move |_| a.set(true), "a" }
        Modal { open: a.get(), title: "Settings", onclose: move |_| { log("close a"); a.set(false) },
            button { "data-t": "in-a", onclick: move |_| b.set(true), "open b" }
            button { "data-t": "stuck", onclick: move |_| stuck.set(true), "stuck" }
        }
        Modal { open: b.get(), title: "Sure?", "data-t": "b-backdrop", onclose: move |_| { log("close b"); b.set(false) },
            button { "data-t": "in-b", "b" }
        }
        Modal { open: stuck.get(), dismissable: false, onclose: move |_| log("close stuck"),
            button { "data-t": "in-stuck", "saving" }
        }
    }
}

#[test]
fn a_modal_renders_only_when_open_and_its_backdrop_closes_it() {
    let mut ui = TestUi::new(dialogs);
    assert_eq!(ui.count("[role=dialog]"), 0);
    ui.click("open-a");
    assert_eq!(
        ui.count(
            ".aio-modal-backdrop[role=presentation] .aio-modal[role=dialog][aria-modal=true][aria-labelledby$='-title']"
        ),
        1
    );
    ui.click("in-a");
    ui.click("in-b");
    assert_eq!(said(), Vec::<String>::new(), "a click inside a dialog is not a backdrop click");
    ui.click_at("b-backdrop", 0.01, 0.01);
    assert_eq!(said(), ["close b"], "the caller's handle names the backdrop");
    ui.click_at("modalBackdrop", 0.01, 0.01);
    assert_eq!(said(), ["close a"]);
}

#[test]
fn escape_closes_the_most_recently_opened_dialog_only() {
    let mut ui = TestUi::new(dialogs);
    ui.click("open-a");
    ui.click("in-a");
    // The dialog on top holds the keyboard (the page's focus trap).
    assert_eq!(ui.focused().as_deref(), Some("in-b"));
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), ["close b"], "the one on top goes");
    assert_eq!(ui.focused().as_deref(), Some("in-a"), "focus back where it was before it opened");
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), ["close a"]);
}

#[test]
fn a_dialog_that_cannot_be_dismissed_blocks_escape() {
    let mut ui = TestUi::new(dialogs);
    ui.click("open-a");
    ui.click("stuck");
    assert_eq!(ui.focused().as_deref(), Some("in-stuck"));
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), Vec::<String>::new(), "the one behind doesn't close either");
}

fn tip_in_a_dialog() -> View {
    let open = signal(|| true);
    rsx! {
        Modal { open: open.get(), "aria-label": "Share", "aria-describedby": "share-why", onclose: move |_| { log("closed"); open.set(false) },
            p { id: "share-why", "Anyone with the link sees it." }
            Tooltip { "data-t": "tip", text: "Copies the link", Button { "data-t": "copy", "Copy" } }
        }
    }
}

#[test]
fn a_dialog_with_no_title_is_named_by_its_aria_label() {
    let ui = TestUi::new(tip_in_a_dialog);
    assert_eq!(
        ui.count("[role=dialog][aria-label=Share][aria-describedby=share-why]"),
        1,
        "the dialog, not its backdrop"
    );
    assert_eq!(ui.count("[role=presentation][aria-label]"), 0);
}

/// Escape puts a tooltip away first, as it does an open menu: the dialog
/// around it is the next Escape's.
#[test]
fn escape_puts_a_tooltip_away_before_its_dialog() {
    let mut ui = TestUi::new(tip_in_a_dialog);
    ui.focus("copy");
    ui.press("copy", "Escape");
    assert_eq!((ui.count("[data-t=tip][data-hidden]"), said()), (1, vec![]));
    ui.press("copy", "Escape");
    assert_eq!(said(), ["closed"]);
}

// Unstyled: the headless layout misplaces a styled dialog's footer.
fn confirming() -> View {
    rsx! {
        ConfirmButton { "data-t": "delete", variant: Variant::Danger, confirm: "Delete it?", onconfirm: move |_| log("deleted"), "Delete" }
    }
}

#[test]
fn a_confirm_button_acts_only_once_confirmed() {
    let mut ui = TestUi::new(confirming);
    assert_eq!(ui.count("button[data-t=delete].aio-btn--danger"), 1);
    ui.click("delete");
    assert_eq!(ui.count("[role=dialog] .aio-confirm__msg"), 1);
    assert_eq!(ui.count("[data-t=confirmOk].aio-btn--danger"), 1, "a danger button confirms with danger");
    ui.click("confirmCancel");
    assert_eq!((said(), ui.count("[role=dialog]")), (vec![], 0));
    ui.click("delete");
    ui.click("confirmOk");
    assert_eq!((said(), ui.count("[role=dialog]")), (vec!["deleted".to_string()], 0));
}

/// A toast is a statement: a match arm, a function's last line.
fn told(ok: bool) {
    match ok {
        true => toast_for("Saved", Tone::Success, None),
        false => toast_for("Failed", Tone::Error, None),
    }
}

fn toaster() -> View {
    let saving = signal(|| None::<Toast>);
    rsx! {
        ToastHost { "data-t": "toasts" }
        button { "data-t": "ok", onclick: move |_| told(true), "ok" }
        button { "data-t": "bad", onclick: move |_| told(false), "bad" }
        button { "data-t": "save", onclick: move |_| saving.set(Some(toast_handle("Saving", Tone::Info, None))), "save" }
        button { "data-t": "saved", onclick: move |_| if let Some(t) = saving.get() { t.dismiss() }, "saved" }
        button { "data-t": "brief", onclick: move |_| toast_for("Brief", Tone::Info, Some(std::time::Duration::from_millis(300))), "brief" }
        button { "data-t": "rich", onclick: move |_| saving.set(Some(toast_view(rsx! { b { "Saving" } }, Tone::Info, None))), "rich" }
    }
}

#[test]
fn a_toast_shows_in_the_host_until_dismissed_or_its_time_is_up() {
    let mut ui = TestUi::new(toaster);
    assert_eq!(ui.count("[data-t=toasts][role=status][aria-live=polite] .aio-toast"), 0);
    ui.click("ok");
    ui.click("bad");
    assert_eq!(ui.count(".aio-toast--success:not([role])"), 1);
    assert_eq!(ui.count(".aio-toast--error[role=alert]"), 1);
    ui.click("css=.aio-toast--success [data-t=toastDismiss]");
    assert_eq!(ui.text("toasts"), "Failed×");
    ui.click("brief");
    assert!(ui.text("toasts").contains("Brief"));
    ui.until("its timer dismisses it", || aio::kit::toasts() == ["Failed"]);
    assert_eq!(ui.text("toasts"), "Failed×");
    ui.click("save");
    assert_eq!(aio::kit::toasts(), ["Failed", "Saving"]);
    ui.click("saved");
    assert_eq!(aio::kit::toasts(), ["Failed"], "its handle dismisses it");
    ui.click("rich");
    assert_eq!(ui.count(".aio-toast b"), 1);
    ui.click("saved");
    assert_eq!(ui.count(".aio-toast b"), 0, "a markup toast's handle dismisses it too");
}

fn mixed_chart() -> View {
    let said = signal(String::new);
    let day = 86_400_000.0;
    // The middle point sits mid-plot: under the pointer of a hover.
    let pts: Vec<(f64, f64)> =
        (0..=10).map(|i| (i as f64 * day, if i == 5 { 4.0 } else { 2.0 + (i % 3) as f64 })).collect();
    let range: Vec<(f64, f64, f64)> = pts.iter().map(|&(x, y)| (x, y - 1.0, y + 1.0)).collect();
    rsx! {
        div { style: "width: 600px",
            Chart { "data-t": "mix", label: "Mixed",
                series: vec![
                    Series::band("range", range),
                    Series::bar("count", pts.iter().map(|&(x, y)| (x, y / 2.0)).collect::<Vec<_>>()),
                    Series::area("load", pts.clone()),
                    Series::line("mean", pts.clone()),
                ],
                refs: vec![RefLine::y(8.0, "limit").color("red"), RefLine::x(4.0 * day, "now")],
                x: Axis::time("when"),
                onhover: move |h: Option<ChartHover>| said.set(h.map_or("none".into(), |h| format!("{} {} {}", h.series, h.name, h.y))),
            }
        }
        p { "data-t": "said", "{said}" }
    }
}

#[test]
fn a_chart_mixes_marks_with_reference_lines_a_time_axis_and_a_hover_readout() {
    let mut ui = TestUi::new(mixed_chart);
    ui.until("drawn", || true);
    assert_eq!(ui.count("[data-t=mix] svg path"), 5, "a band, bars, an area's fill and line, a line");
    assert_eq!(ui.count("[data-t=mix] .aio-chart__legend > span"), 4);
    let refs = ui.eval("[...document.querySelectorAll('[data-t=mix] .aio-chart__ref')].map(g => [g.textContent, g.querySelector('line').style.stroke])");
    assert_eq!(refs, serde_json::json!([["limit", "red"], ["now", "var(--aio-muted, currentColor)"]]));
    let ticks = ui.eval("[...document.querySelectorAll('[data-t=mix] svg > g > g > text')].map(t => t.textContent)");
    let ticks: Vec<String> = serde_json::from_value(ticks).unwrap();
    assert!(ticks.contains(&"8".to_string()), "the y axis reaches the limit: {ticks:?}");
    let dates = ticks.iter().filter(|t| t.len() == 5 && t.as_bytes()[2] == b'-').count();
    assert!(dates >= 3, "days on the time axis read as dates: {ticks:?}");
    let desc = ui.text("css=[data-t=mix] desc");
    assert!(desc.contains("limit (reference): y 8. now (reference): when 1970-01-0"), "{desc}");
    ui.hover("mix");
    ui.until_text("said", "2 load 4");
    assert_eq!(ui.within("mix", |ui| ui.text("chartTip")).split(": ").last(), Some("4"), "the kit's own tip too");
    ui.hover("said");
    ui.until_text("said", "none");
}

fn volume() -> View {
    let v = signal(|| 150.0);
    styled(rsx! {
        Field { label: "Volume", hint: "In percent",
            Slider { "data-t": "vol", value: v.get(), max: 200.0, step: 10.0,
                oninput: move |x: f64| { log(format!("input {x}")); v.set(x) },
                onchange: move |x: f64| log(format!("change {x}")),
            }
        }
        Slider { "data-t": "off", "aria-label": "Balance", min: -1.0, max: 1.0, step: 0.1, disabled: true }
        p { "data-t": "shown", "{v}" }
        button { "data-t": "reset", onclick: move |_| v.set(20.0), "reset" }
    })
}

#[test]
fn a_slider_is_a_named_range_input_that_keys_move() {
    let mut ui = TestUi::new(volume);
    assert_eq!(ui.count("input.aio-slider[type=range][data-t=vol][min='0'][max='200'][step='10']"), 1);
    assert_eq!(ui.value("vol"), "150", "a value past 100 is kept: the range is set first");
    let labelled = ui.eval("(() => { const i = document.querySelector('[data-t=vol]'); return [i.labels[0]?.textContent, document.getElementById(i.getAttribute('aria-describedby'))?.textContent] })()");
    assert_eq!(labelled, serde_json::json!(["Volume", "In percent"]), "named and described by its field");
    assert_eq!(
        ui.eval("getComputedStyle(document.querySelector('[data-t=vol]')).accentColor !== 'auto'"),
        true,
        "themed"
    );
    tab_to(&mut ui, "vol");
    ui.press_key(Key::ArrowRight, Modifiers::empty());
    ui.until_text("shown", "160");
    ui.press_key(Key::Home, Modifiers::empty());
    ui.until_text("shown", "0");
    assert!(said().contains(&"input 160".to_string()));
    ui.click("reset");
    assert_eq!(ui.value("vol"), "20", "the view's value moves the thumb");
    assert!(ui.disabled("off") && ui.value("off") == "0");
}

/// A slider in an app whose accent is pale.
fn pale_volume() -> View {
    rsx! {
        style { {aio::ui::page_css(&[&theme_css(theme::hue("kit")), ":root{--aio-accent:#ffe9a8}"], aio::ui::Scheme::System)} }
        Slider { "data-t": "vol", "aria-label": "Volume", value: 40.0 }
        Slider { "data-t": "rtl", "aria-label": "Volume", dir: "rtl", value: 40.0 }
        div { "data-t": "line", style: "height: 20px; background: var(--aio-ui-line)" }
    }
}

/// The colour `t` has at `x` (0 to 1) of its width, as drawn.
fn colour_at(ui: &mut TestUi, t: &str, x: f64) -> [i32; 3] {
    let png = serde_json::Value::from(ui.shot());
    let c = ui.eval(&format!(
        "(async () => {{ const b = await createImageBitmap(new Blob([new Uint8Array({png})])); \
         const c = new OffscreenCanvas(b.width, b.height).getContext('2d'); c.drawImage(b, 0, 0); \
         const r = document.querySelector('[data-t={t}]').getBoundingClientRect(), k = b.width / innerWidth; \
         return [...c.getImageData((r.x + r.width * {x}) * k, (r.y + r.height / 2) * k, 1, 1).data].slice(0, 3) }})()"
    ));
    serde_json::from_value(c).unwrap()
}

#[test]
fn a_sliders_track_is_the_themes_line_and_its_fill_the_accent_however_pale() {
    // A gradient's plain part is off by a step of rounding.
    let near = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 2);
    let mut lines = vec![];
    for dark in [false, true] {
        let m = aio::testing::Mount::default().size(320, 120);
        let mut ui = if dark { m.dark() } else { m }.app(pale_volume);
        let (line, accent) = (colour_at(&mut ui, "line", 0.5), [255, 233, 168]);
        lines.push(line);
        for (t, x, want) in [("vol", 0.9, line), ("vol", 0.1, accent), ("rtl", 0.1, line), ("rtl", 0.9, accent)] {
            let got = colour_at(&mut ui, t, x);
            assert!(near(got, want), "{t} at {x}, dark: {dark}: {got:?}, not {want:?}");
        }
    }
    assert!(!near(lines[0], lines[1]), "each scheme its own track: {lines:?}");
}

fn docs() -> View {
    rsx! {
        Markdown { "data-t": "md", source: "# Hi\n\nSee [site](https://e.com) and [home](/h). <script>alert(1)</script> [x](javascript:alert(1))\n\n- a\n- b" }
    }
}

#[test]
fn markdown_renders_elements_never_live_html() {
    let ui = TestUi::new(docs);
    assert_eq!(ui.count(".aio-md h1"), 1);
    assert_eq!(ui.count(".aio-md a.aio-md__a[target=_blank][rel='noopener noreferrer'][href='https://e.com']"), 1);
    assert_eq!(ui.count(".aio-md a[href='/h']:not([target])"), 1);
    assert_eq!(ui.count(".aio-md script"), 0, "raw HTML is text");
    assert_eq!(ui.count(".aio-md a"), 2, "the javascript: link is dropped");
    assert_eq!(ui.count(".aio-md ul.aio-md__list li"), 2);
}

fn rich_docs() -> View {
    let src = "| Item | Qty |\n|:--|--:|\n| **Milk** | 2 |\n| <b>x</b> | 1 |\n\n- [x] bought\n- [ ] paid\n\n```rust\nlet a = 1;\n```";
    styled(rsx! {
        div { style: "width: 120px",
            Markdown { "data-t": "md", source: src,
                highlight: move |(lang, text): (String, String)| rsx! { span { class: "kw", "data-lang": lang, "let" } {text[3..].to_string()} },
            }
        }
    })
}

#[test]
fn markdown_renders_tables_task_boxes_and_highlighted_fences() {
    let mut ui = TestUi::new(rich_docs);
    assert_eq!(ui.count(".aio-md table thead th[scope=col]"), 2);
    assert_eq!(ui.count(".aio-md table tbody tr"), 2);
    assert_eq!(ui.count(".aio-md table tbody td strong"), 1, "a cell is inline Markdown");
    assert_eq!(ui.count(".aio-md table b"), 0, "raw HTML in a cell is text");
    let aligns = ui.eval("Array.from(document.querySelectorAll('.aio-md tbody tr:first-child td')).map(c => getComputedStyle(c).textAlign)");
    assert_eq!(aligns, serde_json::json!(["left", "right"]));
    let fits = ui.eval("(() => { const s = document.querySelector('.aio-md__scroll'); return s.getBoundingClientRect().width <= 121 && getComputedStyle(s).overflowX === 'auto' })()");
    assert_eq!(fits, true, "a wide table scrolls in its own box");
    assert_eq!(ui.count(".aio-md li input[type=checkbox][disabled]"), 2);
    assert_eq!(ui.count(".aio-md li input[type=checkbox][aria-label=Done]:checked"), 1);
    assert_eq!(ui.count(".aio-md li input[aria-label='To do']:not(:checked)"), 1);
    assert_eq!(
        ui.count(".aio-md pre code[data-lang=rust] span.kw[data-lang=rust]"),
        1,
        "the app's highlighter made the code"
    );
    assert_eq!(ui.eval("document.querySelector('.aio-md pre code').textContent"), "let a = 1;");
}

fn nested_docs() -> View {
    let src = "1. Get the file\n\n   Then check it.\n   - by name\n   - by size\n2. Run it:\n   ```rust\n   let a = 1;\n   ```\n3. Todo\n   - [x] bought\n     - [ ] paid\n   - [ ] shipped\n4. Done";
    styled(rsx! {
        Markdown { "data-t": "md", source: src,
            highlight: move |(_, text): (String, String)| rsx! { span { class: "kw", {text} } },
        }
    })
}

#[test]
fn markdown_renders_a_list_in_an_items_list_and_what_else_an_item_holds() {
    let mut ui = TestUi::new(nested_docs);
    assert_eq!(ui.count(".aio-md > ol"), 1, "one list, its numbers going on");
    assert_eq!(ui.count(".aio-md > ol > li"), 4);
    assert_eq!(ui.count(".aio-md > ol > li:first-child > p + ul > li"), 2);
    assert_eq!(ui.count(".aio-md > ol > li:nth-child(2) > pre span.kw"), 1, "highlighted as any fence");
    assert_eq!(ui.count(".aio-md > ol > li > ul > li > ul input[aria-label='To do']"), 1);
    let x = ui.eval("[...document.querySelectorAll('.aio-md input')].map(i => i.getBoundingClientRect().x)");
    let x: Vec<f64> = serde_json::from_value(x).unwrap();
    assert!(x[1] > x[0] + 10.0 && x[2] == x[0], "a nested box is indented: {x:?}");
}

fn viewport() -> View {
    rsx! {
        ZoomPan { "data-t": "zp", onview: move |v: ZoomView| log(format!("{}", v.scale)),
            div { "data-t": "content", onclick: |_| log("content"), "map" }
        }
    }
}

#[test]
fn the_zoom_buttons_zoom_and_a_click_still_reaches_the_content() {
    let mut ui = TestUi::new(viewport);
    assert_eq!(ui.count("[data-t=zoomStage][style*='scale(1)']"), 1);
    ui.click("zoomIn");
    assert_eq!(said(), ["1.25"]);
    assert_eq!(ui.count("[data-t=zoomStage][style*='scale(1.25)']"), 1);
    ui.click("zoomOut");
    assert_eq!(said(), ["1"]);
    ui.click("content");
    assert_eq!(said(), ["content"], "a plain click is not a drag");
}

fn camera() -> View {
    rsx! {
        ZoomPan { "data-t": "zp", style: "width: 400px; height: 300px",
            onview: move |v: ZoomView| log(format!("{:.1} {:.1} {:.3}", v.x, v.y, v.scale)),
            div { "data-t": "content", style: "height: 100px", onclick: |_| log("content"), "map" }
        }
    }
}

#[test]
fn the_wheel_zooms_at_the_cursor_and_a_drag_pans_without_clicking() {
    let mut ui = TestUi::new(camera);
    ui.wheel("zp", 0.0, -120.0);
    let k = (120.0f64 * 0.0015).exp();
    let want = zoom_at(ZoomView::default(), k, (200.0, 150.0), (0.1, 8.0));
    assert_eq!(said(), [format!("{:.1} {:.1} {:.3}", want.x, want.y, want.scale)], "the centre stays put");
    ui.click("zoomOut");
    said();
    let mut ui = TestUi::new(|| styled(camera()));
    ui.drag_by("content", 50.0, 20.0);
    assert_eq!(said(), ["50.0 20.0 1.000"], "panned, and the release is no click on the content");
    ui.drag_by("zp", 2.0, 0.0);
    assert!(said().is_empty(), "inside the slop a press is a click, not a pan");
}

#[test]
fn a_pan_follows_the_pointer_out_of_the_box_and_ends_there() {
    // aio's pointer capture: the box is 400x300 at the window's corner.
    let mut ui = TestUi::new(|| styled(camera()));
    ui.drag_along("content", &[(10.0, 0.0), (600.0, 100.0)]);
    assert_eq!(said(), ["10.0 0.0 1.000", "600.0 100.0 1.000"], "moves outside the box still pan");
    assert_eq!(ui.count(".aio-zoompan__capture"), 0, "released outside: the drag is over");
    ui.click("content");
    assert_eq!(said(), ["content"], "and a click reaches the content again");
}

/// Focused, the keys move the camera: arrows pan, + and - zoom about the
/// centre, 0 puts it back; nothing is announced as it moves.
#[test]
fn the_keys_pan_zoom_and_reset_a_focused_viewport() {
    let mut ui = TestUi::new(|| styled(camera()));
    tab_to(&mut ui, "zp");
    assert_ne!(ui.style("zp", "outline-style"), "none", "a visible focus ring");
    ui.press("zp", "ArrowRight");
    ui.press("zp", "ArrowDown");
    assert_eq!(said(), ["-40.0 0.0 1.000", "-40.0 -40.0 1.000"], "the view moves on, its content the other way");
    ui.press("zp", "+");
    let want = zoom_at(ZoomView { x: -40.0, y: -40.0, scale: 1.0 }, 1.25, (200.0, 150.0), (0.1, 10.0));
    assert_eq!(said(), [format!("{:.1} {:.1} {:.3}", want.x, want.y, want.scale)]);
    ui.press("zp", "-");
    ui.press("zp", "0");
    assert_eq!(said().last().map(String::as_str), Some("0.0 0.0 1.000"), "back where it started");
    assert_eq!(ui.count("[data-t=zp] [aria-live], [data-t=zp][aria-live], [data-t=zp] [role=status]"), 0);
}

#[test]
fn fit_shows_the_content_whole_and_centred() {
    let mut ui = TestUi::new(camera);
    ui.click("zoomFit");
    let want = fit_view((400.0, 100.0), (400.0, 300.0), 16.0, (0.1, 8.0));
    assert_eq!(said(), [format!("{:.1} {:.1} {:.3}", want.x, want.y, want.scale)], "measured from the laid-out boxes");
}

/// Cameras that say what they do, opening in 10 ms.
fn cameras() -> &'static aio::held::Held<&'static str, String> {
    static CAMS: std::sync::OnceLock<aio::held::Held<&'static str, String>> = std::sync::OnceLock::new();
    CAMS.get_or_init(|| {
        let said = |s: String| SAID.lock().unwrap().push(s);
        aio::held::Held::new(
            move |k| async move {
                said(format!("open {k}"));
                tokio::time::sleep(Duration::from_millis(10)).await;
                Ok::<_, String>(format!("cam {k}"))
            },
            move |v, _| async move { said(format!("close {v}")) },
        )
    })
}

/// What the cameras did (they run off the view's thread).
static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn camera_view() -> View {
    let key = signal(|| Some("front"));
    let shown = signal(|| true);
    rsx! {
        button { "data-t": "back", onclick: move |_| key.set(Some("back")), "back" }
        button { "data-t": "off", onclick: move |_| key.set(None), "off" }
        button { "data-t": "hide", onclick: move |_| shown.set(false), "hide" }
        if shown.get() {
            Preview { cam: key.get() }
        }
    }
}

fn shown(cam: &Option<aio::held::State<String>>) -> String {
    match cam {
        None => "none".to_string(),
        Some(aio::held::State::Open(v)) => v.to_string(),
        Some(_) => "…".to_string(),
    }
}

/// On air a body runs once: the key follows its prop, the state is read in a hole.
#[component]
fn Preview(cam: Prop<Option<&'static str>>) -> View {
    let cam = use_held(cameras(), cam);
    rsx! { p { "data-t": "preview", {cam.with(shown)} } }
}

#[test]
fn a_view_holds_one_camera_per_key_and_lets_go_on_a_change_and_at_unmount() {
    // The cameras open and close off the view's thread: waited for, not timed.
    let mut ui = TestUi::new(camera_view);
    ui.until_text("preview", "cam front");
    ui.click("back");
    ui.until_text("preview", "cam back");
    ui.click("off");
    ui.until_text("preview", "none");
    ui.until("the back camera closed", || cameras().is_empty());
    assert_eq!(cameras().len(), 0, "nothing held without a key");
    ui.click("back");
    ui.until_text("preview", "cam back");
    ui.click("hide");
    ui.until("the camera closed with its view", || SAID.lock().unwrap().len() == 6);
    assert_eq!(
        *SAID.lock().unwrap(),
        ["open front", "close cam front", "open back", "close cam back", "open back", "close cam back"],
        "one open per key across re-renders, the old closed before the new opens, closed at unmount"
    );
    assert_eq!(cameras().len(), 0);
}

fn screens() -> View {
    let mut screen = signal(|| 2);
    let dialog = signal(|| true);
    use_back_button(move || {
        if screen.get() == 0 {
            return false;
        }
        screen -= 1;
        true
    });
    rsx! {
        p { "data-t": "screen", "{screen}" }
        if dialog.get() {
            Dialog { close: move |_| dialog.set(false) }
        }
    }
}

#[component]
fn Dialog(close: EventHandler) -> View {
    use_back_button(move || {
        close.call(());
        true
    });
    rsx! { div { "data-t": "dialog" } }
}

#[test]
fn back_closes_the_dialog_first_then_goes_up_then_leaves() {
    use futures_util::FutureExt;
    let mut ui = TestUi::new(screens);
    let back = |ui: &mut TestUi| {
        let asked = aio::ui::back_pressed();
        ui.settle();
        asked.now_or_never().expect("answered by the views")
    };
    assert!(back(&mut ui));
    assert!(ui.absent("dialog"), "the dialog, mounted last, took it");
    assert_eq!(ui.text("screen"), "2");
    assert!(back(&mut ui) && back(&mut ui));
    assert_eq!(ui.text("screen"), "0");
    assert!(!back(&mut ui), "at home nobody takes it: the app leaves");
}

fn window_app() -> View {
    let on = signal(|| true);
    rsx! {
        GlobalKeys { style: "height: 300px",
            button { "data-t": "stop", onclick: move |e| e.stop_propagation(), "stop" }
            button { "data-t": "unmount", onclick: move |_| on.set(false), "unmount" }
            div { "data-t": "box", style: "width: 50px; height: 50px" }
            if on.get() {
                Tracker {}
            }
        }
    }
}

#[component]
fn Tracker() -> View {
    let mut n = signal(|| 0);
    use_global_key("ctrl+s", |_| log("saved"));
    use_window_event(move |e| {
        n += 1;
        log(match e {
            WindowEvent::MouseMove(_) => format!("move {n}"),
            WindowEvent::KeyDown(k) => format!("key {}", k.key()),
            WindowEvent::Resize { width, height } => format!("size {width}x{height}"),
            WindowEvent::Click(_) => "click".into(),
            _ => return,
        })
    });
    rsx! { p { "data-t": "n", "{n}" } }
}

#[test]
fn window_listeners_hear_what_reaches_the_root_with_the_latest_render_until_unmounted() {
    // aio tests/on-window-event.test.tsx.
    // What the other window test tells (`told`) reaches every window of this process.
    let _world = aio::testing::exclusive();
    let mut ui = TestUi::new(|| styled(window_app()));
    said();
    let moved = |least: usize| move || LOG.with_borrow(|l| l.iter().filter(|m| m.starts_with("move")).count() >= least);
    ui.hover("box");
    ui.until("a move told", moved(1));
    ui.hover("n");
    ui.until("the next one too", moved(2));
    // The browser may move the pointer of its own once a page is laid out
    // (its hover upkeep): each move counted, by the latest render's count.
    let moves = said();
    let n: Vec<u32> = moves.iter().filter_map(|m| m.strip_prefix("move ")?.parse().ok()).collect();
    assert!(
        n.len() == moves.len() && n.len() >= 2 && n.windows(2).all(|w| w[1] == w[0] + 1),
        "anywhere in the window; the latest render's state: {moves:?}"
    );
    // No move still to be told (the last one waits MOVE_MS at most).
    ui.wait(Duration::from_millis(MOVE_MS as u64 + 50));
    said();
    ui.press_key(Key::Character("x".into()), Modifiers::empty());
    ui.press_key(Key::Character("s".into()), Modifiers::CONTROL);
    hears(&mut ui, &["key x", "saved"], "a key a global binding took doesn't reach the window");
    ui.resize(640, 480);
    hears(&mut ui, &["size 640x480"], "the window's new size, whatever the root's");
    ui.click("stop");
    assert!(said().iter().all(|s| s != "click"), "an event stopped on its way up never reaches the window");
    ui.click("unmount");
    assert_eq!(said().last().map(String::as_str), Some("click"));
    ui.hover("box");
    ui.click("box");
    assert!(said().is_empty(), "unmounted: nothing listens any more");
}

/// Grows by a line for each size it hears.
#[component]
fn Grows() -> View {
    let mut lines = signal(|| 1);
    use_window_event(move |e| {
        if let WindowEvent::Resize { width, height } = e {
            lines += 1;
            log(format!("size {width}x{height}"));
        }
    });
    rsx! { div { "data-t": "tall", style: "height: {lines.get() * 700}px" } }
}

#[test]
fn the_windows_size_is_the_viewports_and_content_that_grows_on_it_is_no_resize() {
    let _world = aio::testing::exclusive();
    let mut ui = TestUi::new(|| styled(rsx! { GlobalKeys { Grows {} } }));
    ui.until("its first size", || LOG.with_borrow(|l| !l.is_empty()));
    ui.wait(Duration::from_millis(300));
    let first = said();
    assert_eq!(first.len(), 1, "told once, though the content grew: {first:?}");
    ui.resize(640, 480);
    hears(&mut ui, &["size 640x480"], "the window's own size");
    ui.eval("dispatchEvent(new Event('resize')); true");
    ui.wait(Duration::from_millis(300));
    assert_eq!(said(), Vec::<String>::new(), "the same size is not told again");
}

#[component]
fn Sight() -> View {
    use_window_event(|e| {
        log(match e {
            WindowEvent::Shown => "shown".into(),
            WindowEvent::Hidden => "hidden".into(),
            WindowEvent::CloseRequested => "close?".into(),
            WindowEvent::Dropped { paths, x, y } => format!("dropped {paths:?} at {x},{y}"),
            WindowEvent::Touch(_) => "touch".into(),
            _ => return,
        })
    });
    rsx! { p { "data-t": "p", "here" } }
}

#[test]
fn a_window_that_starts_hidden_is_told_hidden() {
    let _world = aio::testing::exclusive();
    let mut ui = aio::testing::Mount::default()
        .before(|| {
            let _ = eval("Object.defineProperty(document, 'hidden', { value: true, configurable: true }); true");
        })
        .app(|| styled(rsx! { GlobalKeys { Sight {} } }));
    hears(&mut ui, &["hidden"], "the page was already in the background at start");
}

#[test]
fn window_listeners_hear_the_window_leave_and_come_back_a_close_asked_and_dropped_files() {
    use aio::ui::window::{Told, told};
    let _world = aio::testing::exclusive();
    let mut ui = TestUi::new(|| styled(rsx! { GlobalKeys { Sight {} } }));
    said();
    // The page's own (a phone app in the background, another tab): each change once.
    let sight = |hidden: bool| {
        format!(
            "Object.defineProperty(document, 'hidden', {{ value: {hidden}, configurable: true }}); \
             document.dispatchEvent(new Event('visibilitychange')); true"
        )
    };
    ui.eval(&sight(true));
    ui.eval(&sight(true));
    hears(&mut ui, &["hidden"], "told once");
    // The shell's (hidden to the tray, shown again), the same state told once.
    told(Told::Hidden);
    told(Told::Shown);
    ui.eval(&sight(false));
    told(Told::CloseRequested);
    told(Told::Dropped { paths: vec!["/tmp/a.png".into()], x: 10.0, y: 20.0 });
    hears(&mut ui, &["shown", "close?", "dropped [\"/tmp/a.png\"] at 10,20"], "each, in order");
    ui.eval(
        "document.querySelector('[data-t=p]').dispatchEvent(new TouchEvent('touchstart', { bubbles: true })); true",
    );
    hears(&mut ui, &["touch"], "a finger");
}

#[test]
fn the_pointers_moves_reach_the_window_at_most_once_per_move_ms_the_last_too() {
    let mut ui = TestUi::new(|| styled(window_app()));
    ui.hover("box");
    ui.wait(Duration::from_millis(MOVE_MS as u64 * 2));
    said();
    let t = std::time::Instant::now();
    for i in 0..30 {
        ui.hover(if i % 2 == 0 { "n" } else { "box" });
    }
    ui.hover("n");
    ui.wait(Duration::from_millis(MOVE_MS as u64 * 2));
    let (moves, took) = (said().into_iter().filter(|m| m.starts_with("move")).count(), t.elapsed());
    let most = (took.as_millis() / MOVE_MS as u128) as usize + 2;
    assert!((1..=most).contains(&moves), "{moves} moves told for 31 in {took:?} (at most {most})");
    assert_eq!(ui.eval("document.elementFromPoint(1, 1) !== null"), true);
}

#[component]
fn Repeats() -> View {
    use_global_key("ctrl+s", |_| log("save"));
    use_global_key("ArrowDown", |_| log("down"));
    use_global_key(Chord::parse("ctrl+z").unwrap().repeating(true), |_| log("undo"));
    rsx! { p { "keys" } }
}

fn repeats() -> View {
    rsx! {
        GlobalKeys { style: "height: 100px", Repeats {} }
    }
}

#[test]
fn a_held_keys_repeats_fire_only_movement_and_bindings_that_say_so() {
    // aio key-handler REPEATABLE_KEYS: a held shortcut fires once.
    let mut ui = TestUi::new(|| styled(repeats()));
    said();
    let send = |key: &str, ctrl: bool, repeat: bool| {
        format!(
            "document.querySelector('[data-aio-keys]').dispatchEvent(new KeyboardEvent('keydown', \
             {{ key: '{key}', code: 'Key{}', ctrlKey: {ctrl}, repeat: {repeat}, bubbles: true }}))",
            key.to_uppercase()
        )
    };
    for (key, ctrl) in [("s", true), ("ArrowDown", false), ("z", true)] {
        ui.eval(&send(key, ctrl, false));
        for _ in 0..3 {
            ui.eval(&send(key, ctrl, true));
        }
    }
    ui.settle();
    let n = |w: &str, got: &[String]| got.iter().filter(|s| *s == w).count();
    let got = said();
    assert_eq!((n("save", &got), n("down", &got), n("undo", &got)), (1, 4, 4), "{got:?}");
}

#[component]
fn Taps() -> View {
    use_global_key(Chord::parse("super").unwrap().tapped(), |_| log("launcher"));
    use_global_key("super", |_| log("down"));
    rsx! { button { "data-t": "b", "b" } }
}

#[test]
fn a_modifier_tapped_alone_fires_as_it_is_let_go() {
    let mut ui = TestUi::new(|| styled(rsx! { GlobalKeys { style: "height: 100px", Taps {} } }));
    let (meta, none) = (Modifiers::META, Modifiers::empty());
    ui.key_down("b", "Meta", meta);
    assert_eq!(said(), ["down"], "a plain chord fires as it goes down");
    ui.key_up("b", "Meta", none);
    assert_eq!(said(), ["launcher"]);
    ui.key_down("b", "Meta", meta);
    ui.press_key(Key::Character("a".into()), meta);
    ui.key_up("b", "Meta", none);
    ui.key_down("b", "Meta", meta | Modifiers::CONTROL);
    ui.key_up("b", "Meta", Modifiers::CONTROL);
    ui.key_down("b", "Meta", meta);
    ui.click("b");
    ui.key_up("b", "Meta", none);
    assert_eq!(said(), ["down", "down"], "with a key, a modifier or a click: no tap");
}

fn forms() -> View {
    let sent = signal(|| 0);
    let name = signal(String::new);
    let picked = signal(|| false);
    rsx! {
        p { "data-t": "sent", "{sent}" }
        form { onsubmit: move |e| { e.prevent_default(); sent += 1 },
            input { "data-t": "to" }
            input { "data-t": "amount" }
        }
        form { onsubmit: move |e| { e.prevent_default(); if !name.get().is_empty() { sent += 10 } },
            input { "data-t": "name", value: "{name}", oninput: move |e| name.set(e.value()) }
            button { r#type: "submit", disabled: name.get().is_empty(), "Create" }
        }
        // Enter in an open combobox picks (the view enables Send): it never submits.
        form { onsubmit: move |e| { e.prevent_default(); sent += 100 },
            input { "data-t": "country", role: "combobox", aria_expanded: (!picked.get()).to_string(),
                onkeydown: move |e: KeyboardEvent| if e.key() == Key::Enter { picked.set(true) },
            }
            button { r#type: "submit", disabled: !picked.get(), "Send" }
        }
    }
}

#[test]
fn enter_submits_a_form_with_no_submit_button_and_one_whose_button_the_view_is_enabling() {
    let mut ui = TestUi::new(forms);
    ui.type_text("to", "alice");
    ui.press("amount", "Enter");
    assert_eq!(ui.text("sent"), "1", "two fields, no button: aio requestSubmit");
    // Typed, and Enter at once: the view hasn't enabled the button yet.
    ui.eval(
        "const f = document.querySelector('[data-t=name]'); f.focus(); f.value = 'v'; \
         f.dispatchEvent(new Event('input', { bubbles: true })); \
         f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))",
    );
    ui.settle();
    assert_eq!(ui.text("sent"), "11", "submitted once the view's answer enabled the button");
    ui.press("name", "Enter");
    assert_eq!(ui.text("sent"), "21", "an enabled button: the browser's own submit");
    ui.press("country", "Enter");
    ui.wait(std::time::Duration::from_millis(600));
    assert_eq!(ui.attr("country", "aria-expanded").as_deref(), Some("false"), "Enter picked");
    assert_eq!(ui.text("sent"), "21", "an open combobox's Enter picks, never submits");
}

fn portals() -> View {
    let open = signal(|| false);
    let menu = signal(|| true);
    let n = signal(|| 0);
    rsx! {
        PortalHost {
            div { "data-t": "clip", style: "overflow: hidden; height: 10px",
                button { "data-t": "open", onclick: move |_| open.toggle(), "open" }
                button { "data-t": "menu", onclick: move |_| menu.toggle(), "menu" }
                if open.get() {
                    Portal {
                        div { "data-t": "dialog",
                            button { "data-t": "inc", onclick: move |_| n += 1, "{n}" }
                            if menu.get() {
                                Portal { ul { "data-t": "dropdown", "menu" } }
                            }
                            Counter {}
                        }
                    }
                }
                Portal { disabled: true, i { "data-t": "inline", "here" } }
            }
        }
    }
}

#[component]
fn Counter() -> View {
    let c = signal(|| 0);
    rsx! { button { "data-t": "own", onclick: move |_| c += 1, "own {c}" } }
}

#[test]
fn a_portal_draws_in_the_host_its_target_names() {
    // aio's Portal target: a place of the page's own, not only the root's end.
    let mut ui = TestUi::new(|| {
        let shown = signal(|| true);
        rsx! {
            PortalHost {
                aside { "data-t": "side", PortalHost { name: "side" } }
                main { "data-t": "body",
                    button { "data-t": "toggle", onclick: move |_| shown.toggle(), "toggle" }
                    if shown.get() {
                        Portal { target: "side", b { "data-t": "badge", "3" } }
                    }
                    Portal { target: "nowhere", i { "data-t": "stays", "here" } }
                }
            }
        }
    });
    assert_eq!(ui.count("[data-t=side] .aio-portals [data-t=badge]"), 1);
    assert_eq!(ui.count("[data-t=body] [data-t=badge]"), 0);
    assert_eq!(ui.count("[data-t=body] [data-t=stays]"), 1, "no such host: in place");
    ui.click("toggle");
    assert!(ui.absent("badge"), "gone with its component");
}

#[test]
fn a_portal_draws_at_the_root_keeps_its_state_and_handlers_and_leaves_nothing() {
    let mut ui = TestUi::new(portals);
    assert_eq!(ui.count("[data-t=clip] [data-t=inline]"), 1, "disabled: in place");
    ui.click("open");
    assert_eq!(ui.count("[data-t=clip] [data-t=dialog]"), 0, "out of the clipping box");
    assert_eq!(ui.count(".aio-portals > [data-t=dialog] + [data-t=dropdown]"), 1, "the inner one after, not inside");
    ui.click("inc");
    ui.click("own");
    assert_eq!((ui.text("inc"), ui.text("own")), ("1".into(), "own 1".into()), "its handlers and state work there");
    ui.click("menu");
    assert!(ui.absent("dropdown"));
    ui.click("menu");
    ui.click("inc");
    assert_eq!((ui.text("inc"), ui.text("own")), ("2".into(), "own 1".into()), "a re-render keeps the inner state");
    ui.click("open");
    assert_eq!(ui.count(".aio-portals > *"), 0, "closed: nothing left behind");
}

thread_local!(static PLAYED: RefCell<Vec<(f64, f64)>> = const { RefCell::new(Vec::new()) });

/// aio's TransitionFn tick(t, u): each frame while it plays, ending exactly.
#[test]
fn a_transition_ticks_each_frame_while_it_plays() {
    fn tick(t: f64, u: f64) {
        PLAYED.with(|l| l.borrow_mut().push((t, u)));
    }
    let mut ui = TestUi::new(|| {
        let show = signal(|| false);
        let m = Motion::FADE.ms(120).ticking(tick);
        rsx! {
            button { "data-t": "toggle", onclick: move |_| show.toggle(), "toggle" }
            Transition { show: show.get(), enter: m, exit: m, p { "hi" } }
        }
    });
    ui.click("toggle");
    ui.advance(Duration::from_millis(250));
    let entered = PLAYED.with(|l| std::mem::take(&mut *l.borrow_mut()));
    assert!(entered.len() >= 3, "{entered:?}");
    assert!(entered.windows(2).all(|w| w[0].0 <= w[1].0) && entered.iter().all(|(t, u)| (t + u - 1.0).abs() < 1e-9));
    assert_eq!(entered.last(), Some(&(1.0, 0.0)), "entering ends at 1");
    ui.click("toggle");
    ui.advance(Duration::from_millis(250));
    let left = PLAYED.with(|l| std::mem::take(&mut *l.borrow_mut()));
    assert_eq!(left.last(), Some(&(0.0, 1.0)), "leaving ends at 0: {left:?}");
}

const FX: &str = "msg";

fn fading() -> View {
    let show = signal(|| true);
    rsx! {
        button { "data-t": "toggle", onclick: move |_| show.toggle(), "toggle" }
        Transition { show: show.get(), enter: Motion::FADE, exit: Motion::FADE.ms(100),
            p { "data-t": "msg", style: "color: #123456", "hello" }
        }
    }
}

/// The animation `FX` plays: its name, length and direction.
fn played(ui: &mut TestUi) -> String {
    let js = format!(
        "(() => {{ const s = getComputedStyle(document.querySelector('[data-t={FX}]'));
           return `${{s.animationName}} ${{s.animationDuration}} ${{s.animationDirection}}`; }})()"
    );
    ui.eval(&js).as_str().unwrap_or_default().to_string()
}

#[test]
fn a_transition_plays_its_enter_and_keeps_the_content_until_its_exit_is_over() {
    let mut ui = TestUi::new(fading);
    assert_eq!(played(&mut ui), "aio-fade 0.3s normal");
    ui.click("toggle");
    assert!(ui.present("msg"), "still there while it leaves");
    assert_eq!(played(&mut ui), "aio-fade 0.1s reverse");
    ui.wait(Duration::from_millis(150));
    assert!(ui.absent("msg"), "gone once the exit is over");
    ui.click("toggle");
    ui.click("toggle");
    ui.click("toggle");
    ui.wait(Duration::from_millis(150));
    assert!(ui.present("msg"), "show, hide, show: a cancelled exit removes nothing");
    assert_eq!(played(&mut ui), "aio-fade 0.3s normal");
    {
        let color = ui.eval("getComputedStyle(document.querySelector('[data-t=msg]')).color");
        assert_eq!(color.as_str(), Some("rgb(18, 52, 86)"), "no box: the content's own style kept");
        assert_eq!(ui.count(".aio-transition"), 0);
    }
}

/// aio's `options`: one timing for both motions, shared by many transitions.
#[test]
fn a_transitions_options_time_its_enter_and_exit() {
    const QUICK: Timing = Timing { ms: Some(100), delay_ms: None, easing: None };
    let mut ui = TestUi::new(|| {
        let show = signal(|| true);
        rsx! {
            button { "data-t": "toggle", onclick: move |_| show.toggle(), "toggle" }
            Transition { show: show.get(), enter: Motion::FADE, exit: Motion::SCALE, options: QUICK,
                p { "data-t": "msg", "hello" }
            }
        }
    });
    assert_eq!(played(&mut ui), "aio-fade 0.1s normal");
    ui.click("toggle");
    assert_eq!(played(&mut ui), "aio-scale 0.1s reverse");
    ui.wait(Duration::from_millis(150));
    assert!(ui.absent("msg"), "gone once its 100 ms exit is over");
}

/// A motion written as a function plays the frames it gives.
#[test]
fn a_motion_written_as_a_function_plays_its_frames() {
    let mut ui = TestUi::new(|| {
        rsx! {
            Transition { show: true, enter: Motion::of("aio-test-grow", |t| format!("opacity:{t};transform:scale({t})")).ms(5000),
                p { "data-t": "msg", "hello" }
            }
        }
    });
    assert_eq!(played(&mut ui), "aio-test-grow 5s normal");
    let rule = ui.eval("[...document.styleSheets].flatMap((s) => [...s.cssRules]).find((r) => r.name === 'aio-test-grow')?.cssRules.length");
    assert_eq!(rule.as_u64(), Some(21), "sampled in 20 steps");
}

fn list() -> View {
    let items = signal(|| vec!["a", "b", "c"]);
    // Read in the prop, so the group follows on either renderer.
    rsx! {
        button { "data-t": "drop-b", onclick: move |_| items.set(vec!["a", "c", "d"]), "drop b" }
        TransitionGroup { items: list_rows(&items.get()), enter: Motion::FADE, exit: Motion::FADE.ms(1000), flip: true, flip_ms: 100 }
    }
}

fn list_rows(items: &[&'static str]) -> Vec<(String, View)> {
    items
        .iter()
        .map(|&k| (k.to_string(), rsx! { p { "data-t": "{k}", style: "height: 20px; margin: 0", "{k}" } }))
        .collect()
}

/// The rows' handles in drawn order.
fn order(ui: &TestUi) -> String {
    (1..=5)
        .filter_map(|i| {
            ["a", "b", "c", "d"]
                .into_iter()
                .find(|t| ui.count(&format!(".aio-tgroup__row:nth-child({i}) [data-t={t}]")) == 1)
        })
        .collect()
}

#[test]
fn a_group_keeps_a_leaving_row_in_its_place_until_it_is_gone_and_slides_moved_rows() {
    let mut ui = TestUi::new(list);
    ui.wait(Duration::from_millis(20));
    // Each phase lasts a while or a frame in real time: the page notes each
    // order its rows take and every style each row takes, as they are set,
    // so none is missed however late the test looks on a loaded machine.
    ui.eval(
        "(() => { const g = document.querySelector('.aio-tgroup'), w = window.__tg = { orders: [], styles: {} };
          const key = (row) => row.querySelector('[data-t]')?.dataset.t;
          const note = (k, s) => { const l = (w.styles[k] ||= []); if (l[l.length - 1] !== s) l.push(s); };
          const snap = () => {
            const rows = [...g.children].filter((r) => r.classList.contains('aio-tgroup__row'));
            const o = rows.map(key).join('');
            if (w.orders[w.orders.length - 1] !== o) w.orders.push(o);
            for (const r of rows) note(key(r), r.getAttribute('style') || '');
          };
          new MutationObserver((ms) => {
            for (const m of ms) if (m.type === 'attributes' && m.target.classList.contains('aio-tgroup__row')) note(key(m.target), m.oldValue || '');
            snap();
          }).observe(g, { subtree: true, childList: true, attributes: true, attributeFilter: ['style'], attributeOldValue: true });
          snap();
        })()",
    );
    ui.click("drop-b");
    let orders = |ui: &mut TestUi| -> Vec<String> { serde_json::from_value(ui.eval("window.__tg.orders")).unwrap() };
    // Row `t`'s styles in the order it took them.
    let styles = |ui: &mut TestUi, t: &str| -> Vec<String> {
        serde_json::from_value(ui.eval(&format!("window.__tg.styles['{t}'] || []"))).unwrap()
    };
    let slid = |ss: &[String]| {
        let from = ss.iter().position(|s| s.contains("translate(0px,20px)"));
        let back =
            from.and_then(|i| ss[i..].iter().position(|s| s.contains("transform:none;transition:transform 100ms")));
        let now = ss.last().unwrap();
        back.is_some() && !now.contains("translate") && !now.contains("transition:transform")
    };
    // A hang guard, not a measure: done when it is done.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !(order(&ui) == "acd" && slid(&styles(&mut ui, "c")) && slid(&styles(&mut ui, "d"))) {
        assert!(
            std::time::Instant::now() < end,
            "b gone once its exit is over, and the rows below slid up from where they were, played back and landed: \
             orders {:?}, c {:?}, d {:?}",
            orders(&mut ui),
            styles(&mut ui, "c"),
            styles(&mut ui, "d")
        );
        ui.wait(Duration::from_millis(10));
    }
    assert_eq!(orders(&mut ui), ["abc", "abcd", "acd"], "b leaves where it was; d enters at the end; then b is gone");
    assert!(styles(&mut ui, "b").iter().any(|s| s.contains("reverse")), "b plays its exit");
    assert!(styles(&mut ui, "d").iter().any(|s| s.contains("normal")), "d plays its enter");
    assert!(styles(&mut ui, "a").iter().all(|s| !s.contains("translate")), "a stays");
}

fn readded() -> View {
    let items = signal(|| vec!["a", "b"]);
    rsx! {
        button { "data-t": "drop-b", onclick: move |_| items.set(vec!["a"]), "drop b" }
        button { "data-t": "add-b", onclick: move |_| items.set(vec!["a", "b"]), "add b" }
        TransitionGroup { items: list_rows(&items.get()), enter: Motion::FADE, exit: Motion::FADE.ms(100) }
    }
}

#[test]
fn a_row_readded_before_its_exit_ends_leaves_again_with_its_exit() {
    let mut ui = TestUi::new(readded);
    ui.wait(Duration::from_millis(20));
    ui.click("drop-b");
    assert!(ui.present("b"));
    ui.click("add-b");
    assert!(ui.present("b"));
    // The first leave's timer has passed while the row is shown again.
    ui.wait(Duration::from_millis(150));
    ui.click("drop-b");
    assert!(ui.present("b"), "the earlier exit timer does not remove the second leave");
    ui.wait(Duration::from_millis(150));
    assert!(ui.absent("b"), "its own exit is over");
}

#[component]
fn Deferred(trigger: Trigger, t: &'static str) -> View {
    rsx! {
        Defer { trigger, "data-t": "{t}", placeholder: rsx! { Waiting { t } },
            Drawn { t }
        }
    }
}

/// The placeholder and the content, each saying when it is drawn.
#[component]
fn Waiting(t: &'static str) -> View {
    log(format!("{t} wait"));
    rsx! { span { "data-t": "{t}-wait", "…" } }
}

#[component]
fn Drawn(t: &'static str) -> View {
    log(format!("{t} shown"));
    rsx! { p { "data-t": "{t}-shown", "chart" } }
}

fn deferred() -> View {
    rsx! {
        Deferred { trigger: Trigger::Now, t: "now" }
        Deferred { trigger: Trigger::After(Duration::from_millis(300)), t: "timer" }
        Deferred { trigger: Trigger::Idle, t: "idle" }
        Deferred { trigger: Trigger::Hover, t: "hover" }
        Deferred { trigger: Trigger::Interaction, t: "tap" }
        div { "data-t": "list", style: "height: 100px; overflow: auto",
            div { style: "height: 300px" }
            Deferred { trigger: Trigger::Viewport, t: "seen" }
        }
    }
}

#[test]
fn deferred_content_waits_for_its_trigger_then_stays() {
    // aio tests/defer.test.ts.
    let mut ui = TestUi::new(deferred);
    assert!(ui.present("now-shown"));
    for t in ["hover", "tap", "seen"] {
        assert!(ui.present(&format!("{t}-wait")) && ui.absent(&format!("{t}-shown")), "{t}: the placeholder first");
    }
    // The timer's may be over by now on a loaded machine: told by what was drawn.
    ui.until("the timer's content", || LOG.with(|l| l.borrow().iter().any(|s| s == "timer shown")));
    let mut timer: Vec<String> = said().into_iter().filter(|s| s.starts_with("timer")).collect();
    timer.dedup();
    assert_eq!(timer, ["timer wait", "timer shown"], "timer: the placeholder first");
    ui.wait(Duration::from_millis(30));
    assert!(ui.present("idle-shown"), "idle: after the first frame");
    assert!(ui.present("timer-shown"));
    ui.hover("hover");
    assert!(ui.present("hover-shown"));
    ui.hover("tap");
    assert!(ui.absent("tap-shown"), "a hover is no interaction");
    ui.click("tap");
    assert!(ui.present("tap-shown"));
    assert!(ui.absent("seen-shown"), "scrolled out of its box: not in view");
    ui.scroll("list", 210.0, 0.0);
    assert!(ui.present("seen-shown"), "scrolled into view");
    ui.scroll("list", 0.0, 0.0);
    assert!(ui.present("seen-shown"), "one-shot: it stays");
}

#[derive(Clone, Default, PartialEq)]
struct Signup {
    name: String,
    age: Option<u32>,
    password: String,
    confirm: String,
    tags: Vec<String>,
}

fn signup_check(s: &Signup) -> Problems {
    let mut p = vec![];
    if s.name.trim().is_empty() {
        p.push(("name", "Required".to_string()));
    }
    if s.age.is_none_or(|a| a < 18) {
        p.push(("age", "18 or over".to_string()));
    }
    if s.password != s.confirm {
        p.push(("confirm", "Passwords differ".to_string()));
    }
    if s.tags.len() > 2 {
        p.push(("", "At most two tags".to_string()));
    }
    p
}

thread_local! {
    /// Whether the name check may answer: a test holds it to see the wait
    /// (each test, and its views, on a thread of its own).
    static ANSWERS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

fn signup() -> View {
    let f = use_form(Signup::default, signup_check);
    use_async_rule(
        f,
        "name",
        |s| s.name.clone(),
        Duration::from_millis(300),
        |name: String| async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            while !ANSWERS.get() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            (name == "taken").then(|| "That name is taken".to_string())
        },
    );
    rsx! {
        Field { label: "Name", error: f.error("name"), "data-t": "name-field",
            Input { value: f.values().name, "data-t": "name", oninput: move |n| f.edit("name", |s| s.name = n), onchange: move |_| f.touch("name") }
        }
        Field { label: "Age", error: f.error("age"),
            Input { r#type: "number", "data-t": "age", oninput: move |n: String| f.edit("age", |s| s.age = n.parse().ok()) }
        }
        Field { label: "Password",
            Input { r#type: "password", "data-t": "pw", oninput: move |n| f.edit("password", |s| s.password = n) }
        }
        Field { label: "Confirm", error: f.error("confirm"),
            Input { r#type: "password", "data-t": "confirm", oninput: move |n| f.edit("confirm", |s| s.confirm = n) }
        }
        p { "data-t": "tags", {f.values().tags.join(",")} }
        button { "data-t": "add-tag", onclick: move |_| f.edit("tags", |s| s.tags.push(format!("t{}", s.tags.len()))), "add" }
        button { "data-t": "move-tag", onclick: move |_| f.edit("tags", |s| move_item(&mut s.tags, 0, 1)), "move" }
        {f.form_error().map(|e| rsx! { p { "data-t": "form-error", "{e}" } })}
        p { "data-t": "state", "{f.valid()} {f.dirty()} {f.checking(\"name\")}" }
        button { "data-t": "submit", onclick: move |_| if let Some(s) = f.submit() { log(format!("sent {} {:?}", s.name, s.age)) }, "submit" }
        button { "data-t": "reset", onclick: move |_| f.reset(), "reset" }
    }
}

/// Let `ms` pass in 10 ms steps, so timers started on the way run too.
fn pass(ui: &mut TestUi, ms: u64) {
    for _ in 0..ms / 10 {
        ui.wait(Duration::from_millis(10));
    }
}

#[test]
fn a_form_shows_errors_once_left_or_submitted_and_sends_only_valid_values() {
    // aio tests/form-*.test.ts.
    let mut ui = TestUi::new(signup);
    assert_eq!(ui.text("state"), "false false false");
    assert!(ui.absent("form-error") && !ui.text("name-field").contains("Required"), "nothing shown before a touch");
    ui.type_text("name", "ana");
    // A field left as it was found fires no `change` (the browser's rule):
    // left once with a value, then emptied and left again.
    ui.blur("name");
    ui.set_value("name", "");
    ui.blur("name");
    assert!(ui.text("name-field").contains("Required"), "left empty: its own error shows");
    ui.click("submit");
    assert!(said().is_empty(), "invalid: nothing sent");
    assert!(ui.html().contains("18 or over"), "a submit shows every error");
    ui.type_text("name", "ana");
    ui.type_text("age", "42");
    ui.type_text("pw", "secret");
    ui.type_text("confirm", "secreT");
    assert!(ui.html().contains("Passwords differ"), "a cross-field rule lands on the field it names");
    ui.set_value("confirm", "secret");
    pass(&mut ui, 500);
    assert_eq!(ui.text("state"), "true true false");
    ui.click("submit");
    assert_eq!(said(), ["sent ana Some(42)"], "the typed values, the number parsed");
    for _ in 0..3 {
        ui.click("add-tag");
    }
    ui.click("submit");
    assert_eq!(ui.text("form-error"), "At most two tags");
    ui.click("move-tag");
    assert_eq!(ui.text("tags"), "t1,t0,t2", "a row moved");
    ui.click("reset");
    assert_eq!((ui.text("tags"), ui.text("state")), (String::new(), "false false false".into()));
    assert!(ui.absent("form-error"));
}

#[test]
fn a_waiting_rule_answers_the_latest_value_after_its_debounce_and_yields_to_the_fields_own() {
    // aio tests/form-async.test.ts, form-async-superseded-by-sync-error.test.ts.
    let mut ui = TestUi::new(signup);
    ANSWERS.set(false);
    ui.type_text("name", "taken");
    ui.blur("name");
    assert!(ui.text("state").ends_with("true"), "checking");
    ANSWERS.set(true);
    pass(&mut ui, 500);
    assert!(ui.text("name-field").contains("That name is taken"));
    ui.type_text("name", "x");
    assert!(!ui.text("name-field").contains("taken"), "an edit makes the answer stale");
    pass(&mut ui, 500);
    assert!(!ui.text("name-field").contains("taken"), "takenx is free");
    // The answer for 'taken' held until the field is emptied: it comes late.
    ANSWERS.set(false);
    ui.set_value("name", "taken");
    ui.set_value("name", "");
    ANSWERS.set(true);
    pass(&mut ui, 500);
    assert!(
        ui.text("name-field").contains("Required") && !ui.text("name-field").contains("taken"),
        "the sync error wins; the late answer for 'taken' is dropped"
    );
}

#[derive(Clone, PartialEq)]
struct ProfileName {
    name: String,
}

fn profile_check(_: &ProfileName) -> Problems {
    vec![]
}

fn name_form() -> View {
    let f = use_form(|| ProfileName { name: "ada".into() }, profile_check);
    use_async_rule(
        f,
        "name",
        |s| s.name.clone(),
        Duration::from_millis(100),
        |name: String| async move {
            while !ANSWERS.get() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            (name == "taken").then(|| "That name is taken".to_string())
        },
    );
    rsx! {
        Input { "data-t": "name", value: f.values().name, oninput: move |n| f.edit("name", |s| s.name = n) }
        p { "data-t": "state", {format!("{} {} {}", f.valid(), f.dirty(), f.checking("name"))} }
        p { "data-t": "error", {f.error("name").unwrap_or_default()} }
        button { "data-t": "reset", onclick: move |_| f.reset(), "reset" }
        button { "data-t": "reset-name", onclick: move |_| f.reset_field(aio::field!(name)), "reset name" }
    }
}

/// Reset puts a field back without asking its waiting rule for the old or reset value;
/// a check still running for the old value never lands.
#[test]
fn resetting_a_form_drops_a_waiting_check() {
    let mut ui = TestUi::new(name_form);
    ANSWERS.set(false);
    ui.set_value("name", "taken");
    pass(&mut ui, 180);
    assert_eq!(ui.text("state"), "false true true", "the waiting rule holds the form");
    ui.click("reset");
    assert_eq!(ui.text("state"), "true false false", "reset is not an edit to check again");
    ANSWERS.set(true);
    pass(&mut ui, 300);
    assert_eq!((ui.text("state"), ui.text("error")), ("true false false".into(), String::new()));
    // The same for one field.
    ANSWERS.set(false);
    ui.set_value("name", "taken");
    pass(&mut ui, 180);
    assert_eq!(ui.text("state"), "false true true");
    ui.click("reset-name");
    assert_eq!(ui.text("state"), "true false false");
    ANSWERS.set(true);
    pass(&mut ui, 300);
    assert_eq!((ui.text("state"), ui.text("error")), ("true false false".into(), String::new()));
}

/// The refused value set again stays refused: its rule isn't asked again.
#[test]
fn a_waiting_rules_refusal_outlives_an_edit_to_the_same_value() {
    let mut ui = TestUi::new(name_form);
    ui.set_value("name", "taken");
    pass(&mut ui, 300);
    assert_eq!(ui.text("state"), "false true false");
    ui.set_value("name", "taken");
    pass(&mut ui, 300);
    assert_eq!(ui.text("state"), "false true false", "still refused");
    ui.set_value("name", "free");
    pass(&mut ui, 300);
    assert_eq!(ui.text("state"), "true true false");
}

fn shortcuts() -> View {
    let on = signal(|| true);
    rsx! {
        GlobalKeys {
            Bindings {}
            if on.get() {
                Scoped {}
            }
            button { "data-t": "btn", "focus me" }
            button { "data-t": "drop", onclick: move |_| on.set(false), "drop" }
            Input { "data-t": "field" }
        }
    }
}

#[component]
fn Bindings() -> View {
    use_global_key("ctrl+s", |_| log("save"));
    use_global_key("ctrl+shift+s", |_| log("save-as"));
    use_global_key("mod+k", |_| log("palette"));
    use_global_key("ctrl+/", |_| log("comment"));
    use_global_key("ctrl+shift+/", |_| log("help"));
    use_global_key(Chord::parse("ctrl+i").unwrap().in_fields(), |_| log("in-field"));
    rsx! {}
}

#[component]
fn Scoped() -> View {
    use_global_key("escape", |_| log("escape"));
    rsx! {}
}

fn keys(ui: &mut TestUi, t: &str, presses: &[(&str, Modifiers)]) -> Vec<String> {
    tab_to(ui, t);
    for (k, m) in presses {
        ui.press_key(Key::Character((*k).into()), *m);
    }
    said()
}

#[test]
fn a_global_chord_fires_on_its_exact_keys() {
    let mut ui = TestUi::new(shortcuts);
    let (c, s, m) = (Modifiers::CONTROL, Modifiers::SHIFT, Modifiers::META);
    assert_eq!(
        keys(&mut ui, "btn", &[("s", Modifiers::empty()), ("s", c), ("s", c | Modifiers::ALT), ("s", m)]),
        ["save"]
    );
    assert_eq!(keys(&mut ui, "btn", &[("S", c | s)]), ["save-as"]);
    assert_eq!(keys(&mut ui, "btn", &[("k", c), ("k", m), ("k", c | s)]), ["palette", "palette"]);
}

#[test]
fn on_a_shift_held_press_the_binding_naming_shift_wins() {
    let mut ui = TestUi::new(shortcuts);
    let (c, s) = (Modifiers::CONTROL, Modifiers::SHIFT);
    // German Ctrl+Shift+7 types "/": both bindings match, only the one naming Shift runs.
    assert_eq!(keys(&mut ui, "btn", &[("/", c | s)]), ["help"]);
    assert_eq!(keys(&mut ui, "btn", &[("/", c)]), ["comment"]);
}

#[test]
fn a_field_keeps_its_keys_unless_the_binding_says_otherwise() {
    let mut ui = TestUi::new(shortcuts);
    let c = Modifiers::CONTROL;
    assert_eq!(keys(&mut ui, "field", &[("s", c), ("i", c)]), ["in-field"]);
    assert_eq!(keys(&mut ui, "btn", &[("s", c)]), ["save"], "the field's keystroke doesn't stick to the next one");
}

#[test]
fn a_binding_goes_with_its_component() {
    let mut ui = TestUi::new(shortcuts);
    tab_to(&mut ui, "btn");
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), ["escape"]);
    ui.click("drop");
    tab_to(&mut ui, "btn");
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), Vec::<String>::new());
}

fn typing() -> View {
    rsx! {
        GlobalKeys {
            Pages {}
            input { "data-t": "search", aria_label: "search" }
            input { r#type: "checkbox", "data-t": "tick", aria_label: "tick" }
            div { "data-t": "editor", tabindex: "0", onkeydown: |e| field_key(&e), "an editor of its own" }
        }
    }
}

#[component]
fn Pages() -> View {
    use_global_keys(["1", "2"].map(|k| (k, move |_| log(format!("page {k}")))));
    use_global_key("space", |_| log("pause"));
    rsx! {}
}

#[test]
fn typing_in_a_plain_field_fires_no_binding() {
    let mut ui = TestUi::new(typing);
    ui.type_text("search", "Night 2");
    assert_eq!(ui.value("search"), "Night 2");
    assert_eq!(said(), Vec::<String>::new(), "the field took 2 and space, as typed");
    ui.press("tick", "2");
    ui.press("tick", "1");
    assert_eq!(said(), ["page 2", "page 1"], "a checkbox types nothing: the bindings hear its keys");
    ui.press("editor", "2");
    assert_eq!(said(), Vec::<String>::new(), "an element that types says so with field_key");
}

#[component]
fn Flip() -> View {
    let on = signal(|| false);
    use_global_key("space", move |_| on.toggle());
    use_global_key("enter", move |_| on.toggle());
    use_global_key(Chord::parse("shift+space").unwrap().in_fields(), |_| log("everywhere"));
    rsx! {
        button { "data-t": "flip", onclick: move |_| on.toggle(), "flip" }
        a { "data-t": "link", href: "#", "link" }
        div { "data-t": "switch", role: "switch", tabindex: "0", "switch" }
        p { "data-t": "on", "{on}" }
    }
}

/// Space and Enter on a control the browser presses with them are the
/// control's: a binding for the same key doesn't fire as well (a toggle
/// flipped twice did nothing), unless it says `in_fields`.
#[test]
fn space_and_enter_on_a_focused_control_press_it_and_fire_no_binding() {
    let mut ui = TestUi::new(|| rsx! { GlobalKeys { Flip {} } });
    ui.focus("flip");
    ui.press_key(Key::Character(" ".into()), Modifiers::empty());
    assert_eq!(ui.text("on"), "true", "pressed once, by the button");
    ui.press_key(Key::Enter, Modifiers::empty());
    assert_eq!(ui.text("on"), "false");
    for t in ["link", "switch"] {
        ui.focus(t);
        ui.press_key(Key::Character(" ".into()), Modifiers::empty());
        ui.press_key(Key::Enter, Modifiers::empty());
        assert_eq!(ui.text("on"), "false", "{t}: the binding left them to it");
    }
    ui.focus("flip");
    ui.press_key(Key::Character(" ".into()), Modifiers::SHIFT);
    assert_eq!(said(), ["everywhere"], "a binding that says in_fields fires there too");
    assert_eq!(ui.text("on"), "true", "and the button is pressed");
    ui.focus("window");
    ui.press_key(Key::Character(" ".into()), Modifiers::empty());
    assert_eq!(ui.text("on"), "false", "nothing focused: the binding's");
}

/// A plain element on a page with the kit's theme looks as the browser
/// draws it; the look restyles it only when the page takes it.
#[test]
fn the_theme_styles_the_kit_and_leaves_plain_html_alone() {
    fn page(look: bool) -> View {
        let css = theme_css(theme::hue("kit")) + if look { theme::LOOK } else { "" };
        rsx! {
            style { {aio::ui::page_css(&[&css], false)} }
            button { "data-t": "plain", "Plain" }
            button { "data-t": "kit", class: aio::ui::btn("primary"), "Kit" }
            kbd { "data-t": "key", "K" }
        }
    }
    let probe = "((s) => [s('plain').justifyContent, s('plain').display, s('key').borderTopStyle, s('kit').display])\
                 ((t) => getComputedStyle(document.querySelector(`[data-t=${t}]`)))";
    let plain = TestUi::new(|| page(false)).eval(probe);
    assert_eq!(
        plain,
        aio::serde_json::json!(["normal", "inline-block", "none", "inline-flex"]),
        "the kit styled, no more"
    );
    let look = TestUi::new(|| page(true)).eval(probe);
    assert_eq!(look, aio::serde_json::json!(["center", "inline-flex", "solid", "inline-flex"]), "with the look");
}

/// A save is the page's download of the bytes, under the name given.
#[test]
fn save_file_hands_the_page_a_download_of_the_bytes() {
    fn app() -> View {
        rsx! { button { "data-t": "save", onclick: |_| aio::ui::save_file("a \"b\".svg", "image/svg+xml", &[0, 1, 255, b'<']), "Save" } }
    }
    let mut ui = TestUi::new(app);
    ui.eval(
        "const made = URL.createObjectURL; URL.createObjectURL = (b) => { window.blob = b; return made(b) }; \
         HTMLAnchorElement.prototype.click = function () { window.name_ = this.download; window.href = this.href }",
    );
    ui.click("save");
    let got = ui.eval(
        "(async (b) => [window.name_, b.type, [...new Uint8Array(await b.arrayBuffer())], \
         window.href.startsWith('blob:'), document.querySelectorAll('a').length])(window.blob)",
    );
    assert_eq!(got, aio::serde_json::json!(["a \"b\".svg", "image/svg+xml", [0, 1, 255, 60], true, 0]));
    assert_eq!(aio::ui::data_url("image/png", b"\x89PNG"), "data:image/png;base64,iVBORw==");
}

/// `aio::theme!()` (the template's) is what `[ui]` in `aio.toml` asks as
/// the app builds: another key there, another sheet.
#[test]
fn the_templates_theme_is_what_ui_in_aio_toml_asks() {
    use aio::config::{Look, Neutral, Ui};
    let full = Ui { theme: Look::Full, hue: Some(200), neutral: Neutral::Soft, ..Ui::default() };
    assert_eq!(aio::theme!("tests/fixtures/every.toml"), theme::sheet(&full, "lit", true));
    assert!(aio::theme!("tests/fixtures/every.toml").contains("--aio-hue:200;"));
    assert_eq!(aio::theme!("tests/fixtures/ui-tokens.toml"), theme_css(theme::hue("plain")), "the kit's alone");
}

/// `aio::use_css!("file.css")` (the template's) takes aio's CSS from
/// `[ui]` too, and under `theme = "auto"` looks at the files: the look is
/// whole while they hold no rule, and steps aside once they do.
#[test]
fn the_convention_form_of_use_css_steps_the_look_aside_for_the_apps_rules() {
    let rule = |css: &str| vec![css.to_string()];
    let (head, look, auto): (&str, &str, bool) = aio::__theme_parts!("tests/fixtures/ui-auto.toml");
    assert!(auto && look == theme::LOOK && head.contains("--aio-hue"), "auto: the look, for now");
    let whole = theme::before(head, look, auto, &rule(include_str!("fixtures/no-rule.css")));
    let ui = aio::config::Ui { theme: aio::config::Look::Auto, ..Default::default() };
    assert_eq!(whole, theme::sheet(&ui, "plain", false), "no rule yet: as a page that ships no CSS");
    let aside = theme::before(head, look, auto, &rule("main { max-width: 40rem }"));
    assert_eq!(aside, theme_css(theme::hue("plain")), "a rule: the tokens and the kit alone");
    let (_, look, auto): (&str, &str, bool) = aio::__theme_parts!("tests/fixtures/every.toml");
    assert!(!auto && !look.is_empty(), "full: the look stays under the app's rules");
    let (head, look, auto): (&str, &str, bool) = aio::__theme_parts!("tests/fixtures/ui-tokens.toml");
    assert!(!head.is_empty() && look.is_empty() && !auto, "tokens: never the look");
    // The macro itself, in a crate with no aio.toml: its name's hue, the kit, then the file.
    let page = aio::use_css!("tests/fixtures/no-rule.css");
    assert!(page.contains(".aio-btn") && page.contains("The app has no rule yet"), "{page}");
    assert!(page.find(".aio-btn") < page.find("The app has no rule yet"), "aio's first, then the app's");
}

#[test]
fn the_kit_stylesheet_is_the_theme_and_every_component_class() {
    for class in [
        ".aio-btn--primary",
        ".aio-tablist",
        ".aio-menu__scrim",
        ".aio-toast--error",
        ".aio-md__pre",
        ".aio-zoompan__stage",
    ] {
        assert!(CSS.contains(class), "{class}");
    }
    let css = theme_css(115);
    assert!(css.starts_with("@layer aio {\n:root{\n  --aio-hue:115;"), "tokens first, then the kit");
    assert!(css.ends_with(CSS));
}

thread_local! {
    static CONN: RefCell<Option<Signal<aio::Status>>> = const { RefCell::new(None) };
}

fn connection() -> View {
    let conn = signal(|| aio::Status::LOCAL);
    CONN.with(|c| *c.borrow_mut() = Some(conn));
    rsx! { ConnectionStatus { status: conn.get() } }
}

#[test]
fn the_connection_pill_says_reconnecting_then_connected() {
    let mut ui = TestUi::new(connection);
    let at = |ui: &mut TestUi, s: aio::Status| {
        ui.run(|| CONN.with(|c| c.borrow_mut().as_mut().unwrap().set(s)));
        ui.settle();
    };
    let to = |ui: &mut TestUi, conn: aio::Conn| at(ui, aio::Status { conn, ..aio::Status::LOCAL });
    // Up from the start: nothing to say, nothing shown, but the live region
    // is there, so what comes into it is read out.
    let quiet = |ui: &TestUi| (ui.text("connStatus"), ui.attr("connStatus", "role"), ui.attr("connStatus", "class"));
    assert_eq!(quiet(&ui), (String::new(), Some("status".into()), None));
    to(&mut ui, aio::Conn::Syncing);
    assert_eq!(quiet(&ui), (String::new(), Some("status".into()), None));
    to(&mut ui, aio::Conn::Offline);
    assert_eq!(ui.text("connStatus"), "Reconnecting…");
    assert_eq!(ui.attr("connStatus", "role").as_deref(), Some("status"));
    assert!(ui.attr("connStatus", "class").unwrap().contains("aio-conn--warn"));
    // A queue near its end says so before it is full, and full, that new changes are refused.
    at(&mut ui, aio::Status { conn: aio::Conn::Offline, pending: 4_001, degraded: true, ..aio::Status::LOCAL });
    assert_eq!(ui.text("connStatus"), "Reconnecting… 4001 changes wait, nearly as many as can");
    let full = aio::Status { conn: aio::Conn::Blocked, pending: 5_000, degraded: true, ..aio::Status::LOCAL };
    at(&mut ui, full);
    assert!(
        ui.text("connStatus").starts_with("5000 changes wait for the server, as many as can: new ones are refused")
    );
    assert!(ui.attr("connStatus", "class").unwrap().contains("aio-conn--error"));
    to(&mut ui, aio::Conn::Online);
    assert_eq!(ui.text("connStatus"), "Connected");
    assert!(ui.attr("connStatus", "class").unwrap().contains("aio-conn--success"));
    assert!(CSS.contains(".aio-conn--success") && CSS.contains("aio-conn-out"));
    ui.advance(Duration::from_secs(1));
    assert_eq!(ui.text("connStatus"), "Connected", "still shown before two seconds");
    ui.advance(Duration::from_secs(1));
    assert_eq!(quiet(&ui), (String::new(), Some("status".into()), None), "gone after two seconds");
}

fn springy() -> View {
    let x = use_spring(0.0, Spring::default());
    let mut ticks = signal(|| 0);
    let on = signal(|| true);
    let mut frames = signal(|| 0);
    // On air a hook's body runs once: `active` is the signal, followed.
    let active = on;
    use_interval(Duration::from_millis(5), active, move || ticks += 1);
    use_frame(active, move |_, _| frames += 1);
    effect(move || log(format!("{:.2}", x.value())));
    rsx! {
        p { "data-t": "x", "{x.value():.2} {x.animating()}" }
        p { "data-t": "ticks", "{ticks}" }
        p { "data-t": "frames", "{frames}" }
        button { "data-t": "go", onclick: move |_| x.to(100.0), "go" }
        button { "data-t": "jump", onclick: move |_| x.set(7.0), "jump" }
        button { "data-t": "stop", onclick: move |_| on.set(false), "stop" }
    }
}

/// A view that polls: a countdown, a second at a time.
fn polling() -> View {
    let left = signal(|| 30u32);
    use_interval(Duration::from_secs(1), true, move || left.set(left.get_untracked().saturating_sub(1)));
    rsx! { p { "data-t": "left", "{left}" } }
}

#[test]
fn advance_until_moves_the_views_clock_on_until_what_it_waits_for_shows() {
    let mut ui = TestUi::new(polling);
    let t0 = std::time::Instant::now();
    ui.advance_until(Duration::from_secs(1), Duration::from_secs(60), "the countdown ends", |ui| {
        ui.text("left") == "0"
    });
    assert!(t0.elapsed() < Duration::from_secs(25), "30 s of the views' time, not of the test's");
    let why = aio::testing::fails(|| {
        ui.advance_until(Duration::from_secs(1), Duration::from_secs(3), "it goes below zero", |ui| {
            ui.text("left") == "-1"
        })
    });
    assert!(why.contains("still not after 3s of the views' time: it goes below zero"), "{why}");
}

#[test]
fn a_spring_moves_to_its_target_and_rests_there() {
    let mut ui = TestUi::new(springy);
    assert_eq!(ui.text("x"), "0.00 false");
    said();
    ui.click("go");
    // Every value it was drawn at, however late the test looks.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while ui.text("x") != "100.00 false" {
        assert!(std::time::Instant::now() < end, "never at rest: {}", ui.text("x"));
        ui.wait(Duration::from_millis(10));
    }
    let seen: Vec<f64> = said().iter().map(|v| v.parse().unwrap()).collect();
    assert!(seen.iter().any(|&v| v > 1.0 && v < 99.0), "it moved through the way: {seen:?}");
    assert!(seen.windows(2).all(|w| w[1] >= w[0]), "toward the target only: {seen:?}");
    ui.click("jump");
    assert_eq!(ui.text("x"), "7.00 false", "set is immediate");
}

#[test]
fn loops_tick_while_active_and_stop_after() {
    let mut ui = TestUi::new(springy);
    let n = |ui: &TestUi, t: &str| ui.text(t).parse::<u32>().unwrap();
    for _ in 0..500 {
        if n(&ui, "ticks") >= 3 && n(&ui, "frames") >= 3 {
            break;
        }
        ui.wait(Duration::from_millis(10));
    }
    assert!(n(&ui, "ticks") >= 3 && n(&ui, "frames") >= 3, "they tick");
    ui.click("stop");
    let (ticks, frames) = (n(&ui, "ticks"), n(&ui, "frames"));
    ui.wait(Duration::from_millis(60));
    assert_eq!((n(&ui, "ticks"), n(&ui, "frames")), (ticks, frames), "inactive loops are stopped");
}

thread_local! {
    static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[component]
fn Ticker() -> View {
    use_interval(Duration::from_millis(5), true, || TICKS.with(|t| t.set(t.get() + 1)));
    rsx! { "ticking" }
}

fn mounted_ticker() -> View {
    let on = signal(|| true);
    rsx! {
        if on.get() { Ticker {} }
        button { "data-t": "unmount", onclick: move |_| on.set(false), "x" }
    }
}

#[test]
fn a_loop_stops_with_its_component() {
    let mut ui = TestUi::new(mounted_ticker);
    ui.wait(Duration::from_millis(40));
    assert!(TICKS.with(|t| t.get()) > 0);
    ui.click("unmount");
    let n = TICKS.with(|t| t.get());
    ui.wait(Duration::from_millis(40));
    assert_eq!(TICKS.with(|t| t.get()), n);
}

#[derive(Default)]
struct Look {
    color: &'static str,
    size: u32,
}

thread_local! {
    static RENDERS: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
}

#[component]
fn ColorOf() -> View {
    let c = use_context_select(|l: &Look| l.color);
    effect(move || {
        c.get();
        RENDERS.with(|r| r.borrow_mut().push("color"))
    });
    rsx! { p { "data-t": "color", "{c}" } }
}

#[component]
fn SizeOf() -> View {
    let s = use_context_select(|l: &Look| l.size);
    effect(move || {
        s.get();
        RENDERS.with(|r| r.borrow_mut().push("size"))
    });
    rsx! { p { "data-t": "size", "{s}" } }
}

fn looks() -> View {
    let look = provide(|| Signal::new(Look { color: "red", size: 1 }));
    rsx! {
        ColorOf {}
        SizeOf {}
        button { "data-t": "recolor", onclick: move |_| look.write().color = "blue", "x" }
    }
}

#[test]
fn a_context_selection_follows_only_its_part() {
    let mut ui = TestUi::new(looks);
    RENDERS.with(|r| r.borrow_mut().clear());
    ui.click("recolor");
    assert_eq!((ui.text("color"), ui.text("size")), ("blue".into(), "1".into()));
    assert_eq!(RENDERS.with(|r| r.take()), ["color"], "what reads the size didn't run again");
    let ui = TestUi::new(|| rsx! { SizeOf {} });
    assert_eq!(ui.text("size"), "0", "no provider: the default");
}

#[test]
fn a_kit_control_on_a_page_nothing_styles_is_said() {
    // aio tests: _kitStyled.
    assert!(unstyled("", "aio-btn").is_some_and(|w| w.contains("Any rule naming .aio-btn counts")));
    assert_eq!(
        unstyled(&aio::ui::page_css(&[&theme_css(theme::hue("kit"))], false), "aio-btn"),
        None,
        "the kit's sheet"
    );
    assert_eq!(unstyled("@layer app{.aio-btn{color:red}}", "aio-btn"), None, "the app's own rule");
    assert_eq!(unstyled("", "aio-stack"), None, "a class the kit doesn't style can't lack it");
}

fn long_list() -> View {
    let to = signal(|| None::<usize>);
    rsx! {
        VirtualList { "data-t": "list", len: 1000, row_height: 20.0, height: 100.0, overscan: 1, scroll_to: to.get(),
            row: |i| rsx! { span { "data-t": "row{i}", "#{i}" } }
        }
        button { "data-t": "jump", onclick: move |_| to.set(Some(500)), "jump" }
    }
}

#[test]
fn a_virtual_list_renders_only_the_rows_its_scroll_shows() {
    let mut ui = TestUi::new(long_list);
    assert_eq!(ui.count("[data-t=list] [data-t^=row]"), 7, "5 in view and overscan (2 at the top)");
    assert_eq!((ui.count("[data-t=row0]"), ui.count("[data-t=row7]")), (1, 0));
    ui.scroll("list", 2010.0, 0.0);
    assert_eq!(ui.count("[data-t=row99]"), 1, "the one above, as overscan");
    assert_eq!(ui.count("[data-t=row106]"), 1, "the one cut at the bottom, then overscan");
    assert_eq!((ui.count("[data-t=row0]"), ui.count("[data-t=row107]")), (0, 0));
    ui.click("jump");
    assert_eq!((ui.text("row500"), ui.count("[data-t=row499]")), ("#500".into(), 1), "scroll_to moves the scrollbar");
}

#[test]
fn a_virtual_list_opens_at_its_scroll_to() {
    let ui = TestUi::new(|| {
        rsx! {
            VirtualList { "data-t": "list", len: 1000, row_height: 20.0, height: 100.0, overscan: 1, scroll_to: Some(500),
                row: |i| rsx! { span { "data-t": "row{i}", "#{i}" } }
            }
        }
    });
    assert_eq!((ui.count("[data-t=row500]"), ui.count("[data-t=row0]")), (1, 0), "drawn at row 500, not the top");
}

thread_local!(static ROWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

fn counted_list() -> View {
    rsx! {
        VirtualList { "data-t": "list", len: 1000, row_height: 20.0, height: 100.0, overscan: 3,
            row: |i| {
                ROWS.set(ROWS.get() + 1);
                rsx! { span { "data-t": "row{i}", "#{i}" } }
            }
        }
    }
}

#[test]
fn a_scroll_within_the_rows_drawn_renders_nothing() {
    let mut ui = TestUi::new(counted_list);
    ui.scroll("list", 5.0, 0.0);
    let n = ROWS.get();
    ui.scroll("list", 12.0, 0.0);
    ui.scroll("list", 17.0, 0.0);
    assert_eq!(ROWS.get(), n, "still the same window of rows");
    ui.scroll("list", 400.0, 0.0);
    assert!(ROWS.get() > n && ui.count("[data-t=row20]") == 1, "a new window");
}

mod travel {
    use super::*;
    use aio::prelude::*;

    #[cell]
    pub struct Count {
        pub n: u32,
    }

    #[methods]
    impl Count {
        pub fn inc(&mut self) {
            self.n += 1;
        }
    }

    aio::client!(Count, count);

    fn app() -> View {
        use_live();
        let tl = use_time_travel();
        rsx! {
            GlobalKeys {
                p { "data-t": "n", "{count().n}" }
                p { "data-t": "hist", {tl.get().map_or("none".into(), |t| t.steps.len().to_string())} }
                button { "data-t": "inc", onclick: |_| _ = act!(inc()), "inc" }
                TimeTravelPanel { timeline: tl.get(), onask: |a| if let Err(e) = time_travel(a) { log(e.why) } }
            }
        }
    }

    #[test]
    fn the_panel_steps_back_holds_the_cell_and_goes_anywhere() {
        // aio tests/time-travel-real-page.test.ts, time-travel-paused-dispatch.
        let mut ui = TestUi::new(app);
        ui.click("inc");
        ui.click("inc");
        assert_eq!((ui.text("n"), ui.text("hist")), ("2".into(), "2".into()), "the hook reads the history");
        assert!(ui.absent("timeTravel"), "hidden until Ctrl+.");
        tab_to(&mut ui, "inc");
        ui.press_key(Key::Character(".".into()), Modifiers::CONTROL);
        assert!(ui.present("timeTravel"));
        assert!(ui.disabled("ttRedo"), "nothing to redo yet");
        let first = ui.run(|| time_travel(aio::TimeAsk::Pause).unwrap().steps[0].seq);
        ui.click("ttPause");
        assert!(!ui.text("ttWhere").contains("paused"), "resumed");
        ui.click("ttUndo");
        assert_eq!(ui.text("n"), "1", "undo");
        assert!(ui.text("ttWhere").contains("paused") && ui.text("ttPause") == "Resume");
        ui.click("inc");
        assert_eq!(ui.text("n"), "1", "a step holds the cell: calls are refused, never dropped as if they ran");
        assert_eq!(ui.failures().len(), 1);
        ui.click("ttRedo");
        assert_eq!(said(), Vec::<String>::new(), "the step was taken");
        assert_eq!(ui.text("n"), "2", "redo");
        ui.click(&format!("ttStep{first}"));
        assert_eq!(ui.text("n"), "1", "a step of the list");
        assert_eq!(ui.attr(&format!("ttStep{first}"), "aria-current").as_deref(), Some("step"));
        ui.click("ttPause");
        ui.click("inc");
        assert_eq!(ui.text("n"), "2", "resumed: calls run again");
        tab_to(&mut ui, "inc");
        ui.press_key(Key::Character(".".into()), Modifiers::CONTROL);
        assert!(ui.absent("timeTravel"));
    }

    /// An app that mounts no panel, as a dev build's window mounts it: the
    /// panel is there all the same (aio's in every dev app, `dev`).
    #[cfg(feature = "dev")]
    fn bare() -> View {
        use_live();
        rsx! {
            p { "data-t": "n", "{count().n}" }
            button { r#type: "button", "data-t": "inc", onclick: |_| _ = act!(inc()), "inc" }
        }
    }

    /// As `aio_shell`'s dev window draws: the app, then the panel beside it.
    #[cfg(feature = "dev")]
    fn dev_window() -> View {
        let app = bare();
        rsx! { {app} DevTimeTravel {} }
    }

    #[cfg(feature = "dev")]
    #[test]
    fn a_dev_window_steps_every_client_cell_with_no_panel_of_the_apps() {
        let mut ui = TestUi::new(dev_window);
        ui.click("inc");
        ui.click("inc");
        assert!(ui.absent("timeTravel"), "hidden until Ctrl+.");
        ui.run(aio::kit::travel::toggle); // the page's Ctrl+. (page::TRAVEL_KEY)
        assert!(ui.present("timeTravel"));
        ui.click("ttUndo");
        assert_eq!(ui.text("n"), "1", "undo");
        ui.click("ttRedo");
        assert_eq!(ui.text("n"), "2", "redo");
        ui.click("ttPause");
        ui.run(aio::kit::travel::toggle);
        assert!(ui.absent("timeTravel"));
    }

    fn own_and_dev() -> View {
        let app = app();
        rsx! { {app} DevTimeTravel {} }
    }

    #[test]
    fn an_apps_own_panel_keeps_the_dev_one_out() {
        let mut ui = TestUi::new(own_and_dev);
        ui.click("inc");
        ui.run(aio::kit::travel::toggle);
        assert!(ui.absent("timeTravel"), "one panel: the app's, still on its Ctrl+.");
    }
}

/// The Redux DevTools bridge on the real engine, against a stand-in of the
/// extension's page API (`connect`: `init`, `send`, `subscribe`).
#[cfg(feature = "dev")]
mod redux {
    use super::*;
    use aio::prelude::*;
    use aio::serde_json::{Value, json};

    #[cell]
    pub struct Tally {
        pub n: i64,
    }

    #[methods]
    impl Tally {
        pub fn add(&mut self, by: i64) {
            self.n += by;
        }
    }

    aio::client!(Tally, tally);

    const EXTENSION: &str = "window.__rd = { sent: [], subs: [] };
        window.__REDUX_DEVTOOLS_EXTENSION__ = { connect: (o) => (window.__rd.opts = o, {
          init: (s) => window.__rd.sent.push(['init', s]),
          send: (a, s) => window.__rd.sent.push([a, s]),
          subscribe: (f) => window.__rd.subs.push(f),
          unsubscribe: () => { window.__rd.subs = [] },
        }) }; true";

    fn app() -> View {
        use_live();
        let on = signal(|| false);
        rsx! {
            p { "data-t": "n", "{tally().n}" }
            button { r#type: "button", "data-t": "add", onclick: |_| _ = act!(add(2)), "add" }
            button { r#type: "button", "data-t": "bridge", onclick: move |_| on.set(true), "bridge" }
            if on.get() { ReduxDevTools {} }
        }
    }

    fn sent(ui: &mut TestUi) -> Vec<Value> {
        ui.eval("window.__rd.sent").as_array().cloned().unwrap_or_default()
    }

    fn ext_says(ui: &mut TestUi, m: Value) {
        ui.eval(&format!("window.__rd.subs.forEach((f) => f({m})), true"));
    }

    /// Wait (real time: the page answers on its own) until `n` messages were sent.
    fn until_sent(ui: &mut TestUi, n: usize) -> Vec<Value> {
        for _ in 0..200 {
            let s = sent(ui);
            if s.len() >= n {
                return s;
            }
            ui.wait(Duration::from_millis(25));
        }
        panic!("{n} messages never sent: {:?}", sent(ui));
    }

    fn jump(id: u64) -> Value {
        json!({ "type": "DISPATCH", "payload": { "type": "JUMP_TO_ACTION", "actionId": id }, "state": "{}" })
    }

    #[test]
    fn a_dev_builds_cells_show_in_redux_devtools_and_its_jumps_travel() {
        let mut ui = TestUi::new(app);
        ui.click("add");
        ui.eval(EXTENSION);
        ui.click("bridge");
        let s = until_sent(&mut ui, 1);
        assert_eq!(s[0], json!(["init", { "n": 2 }]), "the state as it is when it connects");
        let opts = ui.eval("window.__rd.opts");
        assert_eq!((opts["name"].clone(), opts["features"]["jump"].clone()), (json!("tally"), json!(true)));
        ui.click("add");
        ui.click("add");
        let s = until_sent(&mut ui, 3);
        assert_eq!(s[1], json!([{ "type": "add", "args": [2] }, { "n": 4 }]), "the view's call, its arguments");
        assert_eq!(s[2][1], json!({ "n": 6 }));

        // A jump travels: the store's state after that action, held.
        ext_says(&mut ui, jump(1));
        ui.until_text("n", "4");
        ui.click("add");
        assert_eq!(ui.text("n"), "4", "held where the jump put it");
        assert_eq!(ui.failures().len(), 1, "the call was refused, not dropped as if it ran");
        ext_says(&mut ui, jump(0));
        ui.until_text("n", "2");
        // The newest action: there, and calls are taken again.
        ext_says(&mut ui, jump(2));
        ui.until_text("n", "6");
        ui.click("add");
        let s = until_sent(&mut ui, 4);
        assert_eq!(s.len(), 4, "the jumps are no actions: {s:?}");
        assert_eq!(s[3][1], json!({ "n": 8 }));

        // Its dispatcher calls a method; its pause stops the sending.
        ext_says(&mut ui, json!({ "type": "ACTION", "payload": r#"{"type":"add","args":[10]}"# }));
        ui.until_text("n", "18");
        let s = until_sent(&mut ui, 5);
        assert_eq!(s[4], json!([{ "type": "add", "args": [10] }, { "n": 18 }]));
        ext_says(&mut ui, json!({ "type": "DISPATCH", "payload": { "type": "PAUSE_RECORDING", "status": true } }));
        ui.click("add");
        ui.wait(Duration::from_millis(300));
        assert_eq!(sent(&mut ui).len(), 5, "paused: not recorded");
        // Its commit: the history starts again from the state now.
        ext_says(&mut ui, json!({ "type": "DISPATCH", "payload": { "type": "COMMIT" } }));
        let s = until_sent(&mut ui, 6);
        assert_eq!(s[5], json!(["init", { "n": 20 }]));
    }

    /// aio's `disconnectReduxDevTools`: off, the extension is let go and
    /// told nothing more; on again, it starts from the state then.
    #[test]
    fn the_bridge_turns_off_and_on_again_at_run_time() {
        let mut ui = TestUi::new(app);
        ui.eval(EXTENSION);
        ui.click("bridge");
        until_sent(&mut ui, 1);
        ui.run(|| aio::kit::redux_devtools(false));
        for _ in 0..40 {
            if ui.eval("window.__rd.subs.length") == json!(0) {
                break;
            }
            ui.wait(Duration::from_millis(25));
        }
        assert_eq!(ui.eval("window.__rd.subs.length"), json!(0), "let go of the extension");
        ui.click("add");
        ui.wait(Duration::from_millis(400));
        assert_eq!(sent(&mut ui).len(), 1, "nothing sent while off");
        ui.run(|| aio::kit::redux_devtools(true));
        let s = until_sent(&mut ui, 2);
        assert_eq!(s[1], json!(["init", { "n": 2 }]), "connected again from the state now");
        ui.click("add");
        let s = until_sent(&mut ui, 3);
        assert_eq!(s[2][1], json!({ "n": 4 }));
    }

    /// A call made while the bridge connects (a dev page's first click,
    /// before its eval answered): its action is told after the state the
    /// bridge started from, never folded into it.
    #[test]
    fn a_call_while_the_bridge_connects_is_an_action_of_its_own() {
        let mut ui = TestUi::new(app);
        ui.eval(EXTENSION);
        // The ordering forced: a click the page sends while the bridge's
        // script connects, so the view hears it before the bridge is told
        // the extension is there.
        ui.eval(
            "const connect = window.__REDUX_DEVTOOLS_EXTENSION__.connect; \
                 window.__REDUX_DEVTOOLS_EXTENSION__.connect = (o) => \
                 (document.querySelector('[data-t=add]').click(), connect(o)); true",
        );
        ui.click("bridge");
        ui.click("add");
        let s = until_sent(&mut ui, 3);
        let add = |n: i64| json!([{ "type": "add", "args": [2] }, { "n": n }]);
        assert_eq!(s, [json!(["init", { "n": 0 }]), add(2), add(4)]);
    }

    /// No extension in the page (a desktop window's): nothing is sent, nothing breaks.
    #[test]
    fn without_the_extension_the_bridge_stays_quiet() {
        let mut ui = TestUi::new(app);
        ui.click("bridge");
        ui.click("add");
        ui.wait(Duration::from_millis(300));
        assert_eq!(ui.text("n"), "2");
        assert!(ui.failures().is_empty(), "{:?}", ui.failures());
    }

    /// No extension: once the page said so, a commit never turns the state
    /// into JSON (a big cell's took tens of ms per commit in every dev build).
    #[test]
    fn without_the_extension_a_commit_never_reads_the_state() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static READS: AtomicUsize = AtomicUsize::new(0);
        fn counted() -> View {
            aio::kit::redux::register(aio::kit::redux::Bridged {
                cell: "counted",
                state: || {
                    READS.fetch_add(1, Ordering::SeqCst);
                    json!(tally().n)
                },
                steps: || None,
                jump: |_, _, _| Ok(()),
                dispatch: |_, _| Ok(()),
            });
            app()
        }
        let mut ui = TestUi::new(counted);
        ui.click("bridge");
        ui.wait(Duration::from_millis(300));
        let before = READS.load(Ordering::SeqCst);
        for _ in 0..3 {
            ui.click("add");
        }
        ui.settle();
        assert_eq!(ui.text("n"), "6");
        assert_eq!(READS.load(Ordering::SeqCst) - before, 0, "the state read on a commit with no extension");
    }
}

#[derive(aio::serde::Serialize, Clone, PartialEq)]
#[serde(crate = "aio::serde")]
struct Chart {
    series: Vec<i32>,
}

const CHART: Island = Island::js("return (el, p) => { el.textContent = p.series.join(','); };");

fn island() -> View {
    rsx! {
        WebIsland::<Chart, ()> {
            island: CHART,
            props: Chart { series: vec![1, 2] },
            class: "wide",
            "data-t": "chart",
            loading: rsx! { span { "data-t": "chart-wait", "loading" } },
        }
    }
}

#[test]
fn an_island_is_a_box_of_its_own_with_its_placeholder_until_the_page_mounts_it() {
    // aio tests/island.test.ts: a box the view places, its placeholder shown
    // until the page mounts it, then the island's own drawing of its props.
    let mut ui = TestUi::new(island);
    assert_eq!(ui.attr("chart", "class").as_deref(), Some("aio-island wide"));
    assert!(ui.attr("chart", "data-aio-island").is_some_and(|id| id.starts_with("aio-island-")));
    ui.until_text("chart", "1,2");
    assert!(ui.absent("chart-wait"), "the placeholder went once it mounted");
}

/// A game's frame loop that throws on its second line for three frames (a
/// name it never declared), after it drew.
const THROWS: Island = Island::js(
    "return (el) => { el.textContent = 'drawn'; let n = 0; const frame = () => { if (++n > 3) return el.dataset.done = 1;
       requestAnimationFrame(frame); s.hover = n; }; requestAnimationFrame(frame); };",
);

fn throws() -> View {
    rsx! { WebIsland::<Chart, ()> { island: THROWS, props: Chart { series: vec![] }, "data-t": "game" } }
}

#[test]
fn an_islands_uncaught_throw_fails_the_test_with_where_it_was_thrown() {
    let mut ui = TestUi::new(throws);
    ui.until_text("game", "drawn");
    let mut got = Vec::new();
    for _ in 0..200 {
        got.extend(ui.failures());
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Named by where the island was made, at its script's own line.
    let (head, at) =
        ("page threw: Uncaught ReferenceError: s is not defined (aio-island/", "crates/aio/tests/kit.rs-L");
    assert!(got.first().is_some_and(|t| t.starts_with(head) && t.contains(at) && t.contains(".js:2)")), "{got:?}");
}

#[test]
#[should_panic(
    expected = "never looked at (take them with `failures`): page threw: Uncaught ReferenceError: s is not defined"
)]
fn an_uncaught_throw_nobody_took_fails_the_test_at_its_end() {
    let mut ui = TestUi::new(throws);
    ui.until_text("game", "drawn");
    // Three throws, said once, counted.
    for _ in 0..200 {
        if ui.attr("game", "data-done").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    let got = ui.failures();
    assert!(got.len() == 1 && got[0].ends_with(".js:2) ×3"), "{got:?}");
    // A throw after the last take is the test's end's.
    ui.eval("setTimeout(() => s.again, 0)");
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// A library the app doesn't vouch for: a frame of its own, events typed.
const PROBE: Island = Island::js(
    "return (el, p, emit) => { el.textContent = 'drawn'; let page = true; try { parent.document.title; } catch (e) { page = false; }
       emit({ series: [p.series.length, page ? 1 : 0] });
       return { update: (q) => emit({ series: q.series }), on: (d) => emit({ series: d instanceof Uint8Array ? Array.from(d) : [d.v] }) }; };",
)
.sandboxed();

#[derive(aio::serde::Deserialize)]
#[serde(crate = "aio::serde")]
struct Said {
    series: Vec<i32>,
}

fn sandboxed() -> View {
    let said = signal(String::new);
    let n = signal(|| 2);
    let port = aio::kit::use_island_port();
    let (a, b) = (port.clone(), port.clone());
    rsx! {
        WebIsland {
            island: PROBE,
            props: Chart { series: vec![0; n.get()] },
            onevent: move |s: Said| said.set(format!("{:?}", s.series)),
            port: port,
            "data-t": "probe",
        }
        button { "data-t": "tick", onclick: move |_| a.send(&aio::serde_json::json!({ "v": 7 })), "tick" }
        button { "data-t": "bytes", onclick: move |_| b.send_bytes(&[4, 5]), "bytes" }
        button { "data-t": "more", onclick: move |_| n += 1, "more" }
        p { "data-t": "said", "{said}" }
    }
}

#[test]
fn a_sandboxed_island_runs_in_a_frame_of_its_own_and_still_talks_through_its_props_and_emit() {
    let mut ui = TestUi::new(sandboxed);
    ui.until_text("said", "[2, 0]");
    assert_eq!(ui.count("[data-t=probe] iframe[sandbox=allow-scripts]"), 1, "its own frame, its own origin");
    ui.click("more");
    ui.until_text("said", "[0, 0, 0]");
    ui.click("tick");
    ui.until_text("said", "[7]");
    ui.click("bytes");
    ui.until_text("said", "[4, 5]");
}

/// An island fed by a port: it counts what it is sent and its `update`s,
/// and says and takes what `ax` and a test ask of it.
const FEED: Island = Island::js(
    "return (el) => { let n = 0, sum = 0, updates = 0; const draw = () => { el.querySelector('output').textContent = n + ':' + sum + ':' + updates; };
       el.innerHTML = '<output class=\"tally\"></output>'; draw();
       return { update: () => { updates++; draw(); },
         on: (d) => { n++; sum += d instanceof Uint8Array ? d.reduce((a, b) => a + b, 0) : d.v; draw(); },
         state: () => ({ n, sum }),
         call: (m, args) => { if (m === 'reset') { n = sum = 0; draw(); return 'done'; }
           if (m === 'later') return Promise.resolve(args[0] * 2); throw new Error('no method ' + m); } }; };",
);

fn fed() -> View {
    let port = use_island_port();
    // Sent before the island mounted: it waits for it.
    once({
        let p = port.clone();
        move || p.send(&aio::serde_json::json!({ "v": 1 }))
    });
    let (a, b) = (port.clone(), port.clone());
    rsx! {
        WebIsland::<Chart, ()> { island: FEED, props: Chart { series: vec![] }, port: port, "data-t": "feed" }
        button { "data-t": "tick", onclick: move |_| a.send(&aio::serde_json::json!({ "v": 10 })), "tick" }
        button { "data-t": "bytes", onclick: move |_| b.send_bytes(&[1, 2, 3, 250]), "bytes" }
    }
}

#[test]
fn a_port_hands_an_island_messages_and_bytes_and_never_touches_its_props() {
    let mut ui = TestUi::new(fed);
    ui.until_text("feed/css=.tally", "1:1:0");
    ui.click("tick");
    ui.until_text("feed/css=.tally", "2:11:0");
    ui.click("bytes");
    ui.until_text("feed/css=.tally", "3:267:0");
    assert!(ui.failures().is_empty());
}

#[test]
fn an_islands_state_and_methods_are_read_and_called_by_its_handle() {
    use aio::serde_json::json;
    let mut ui = TestUi::new(fed);
    ui.until_text("feed/css=.tally", "1:1:0");
    assert_eq!(ui.island_state("feed"), json!({ "n": 1, "sum": 1 }));
    assert_eq!(ui.island_call("feed", "reset", &[]), json!("done"));
    assert_eq!(ui.island_state("feed/css=.tally"), json!({ "n": 0, "sum": 0 }), "from inside it too");
    assert_eq!(ui.island_call("feed", "later", &[json!(21)]), json!(42), "a promise is awaited");
    let why = aio::testing::fails(|| _ = ui.island_call("feed", "nope", &[]));
    assert!(why.contains("threw in call: no method nope"), "{why}");
    let mut ui = TestUi::new(island);
    ui.until_text("chart", "1,2");
    let why = aio::testing::fails(|| _ = ui.island_state("chart"));
    assert!(why.contains("has no state(): its mount returns none"), "{why}");
}

/// An island that counts what reaches it, by its port and by its props.
const SINK: Island = Island::js(
    "return () => { let on = 0, updates = 0, bytes = 0;
       return { on: (d) => { on++; bytes += d instanceof Uint8Array ? d.length : d.frame.length; },
         update: (p) => { updates++; bytes += p.frame.length; }, state: () => ({ on, updates, bytes }) }; };",
);

#[derive(aio::serde::Serialize, Clone, PartialEq)]
#[serde(crate = "aio::serde")]
struct Frame {
    frame: String,
}

thread_local! {
    /// The stream test's way in: its view's port, and the signal its props read.
    static STREAM: RefCell<Option<(IslandPort, Signal<String>)>> = const { RefCell::new(None) };
}

fn stream() -> View {
    let port = use_island_port();
    let frame = signal(String::new);
    once(|| STREAM.set(Some((port.clone(), frame))));
    rsx! { WebIsland::<Frame, ()> { island: SINK, props: Frame { frame: frame.get() }, port: port, "data-t": "sink" } }
}

/// What docs/ui/islands.md states of a port: a message costs its bytes on
/// the wire and one `on`, never an `update`.
/// `cargo test -p aio-rs -F kit --test kit a_ports_message -- --nocapture` prints the times.
#[test]
fn a_ports_message_costs_its_own_bytes_on_the_wire_and_no_update() {
    const N: usize = 200;
    const SIZE: usize = 8 * 1024;
    let mut ui = TestUi::new(stream);
    ui.until("the island mounted", || true);
    let (port, frame) = STREAM.take().expect("the view ran");
    let timed = |ui: &mut TestUi, send: &dyn Fn(usize)| {
        let sent = ui.wire_bytes();
        let mut took: Vec<Duration> = (0..N)
            .map(|i| {
                let t = std::time::Instant::now();
                ui.run(|| send(i));
                t.elapsed()
            })
            .collect();
        took.sort();
        (took[N / 2], (ui.wire_bytes() - sent) / N)
    };
    let text = |i: usize| format!("{i:08}").repeat(SIZE / 8);
    // Each way once before it is timed: the page's first parse, its first `on`.
    ui.run(|| port.send(&Frame { frame: text(N) }));
    ui.run(|| port.send_bytes(&vec![0; SIZE]));
    ui.run(|| frame.set(text(N)));
    let json = timed(&mut ui, &|i| port.send(&Frame { frame: text(i) }));
    let bytes = timed(&mut ui, &|i| port.send_bytes(&vec![i as u8; SIZE]));
    let props = timed(&mut ui, &|i| frame.set(text(i)));
    println!(
        "a {SIZE} byte message, median of {N}: port JSON {json:?}, port bytes {bytes:?}, props {props:?} (time, wire bytes)"
    );
    assert_eq!(
        ui.island_state("sink"),
        aio::serde_json::json!({ "on": 2 * N + 2, "updates": N + 1, "bytes": 3 * (N + 1) * SIZE }),
        "each message reached `on` once, whole; only a prop change is an `update`"
    );
    assert!(bytes.1 < SIZE + 32, "bytes go as they are: {} on the wire for {SIZE}", bytes.1);
    assert!(json.1 < SIZE + 64, "JSON goes once: {} on the wire for {SIZE}", json.1);
}

/// A version 2 code of "https://example.org/r/42", as python-qrcode drew it.
const CODE: [&str; 25] = [
    "#######.##.###....#######",
    "#.....#.#..#..#.#.#.....#",
    "#.###.#.#.#..#....#.###.#",
    "#.###.#..###.#.##.#.###.#",
    "#.###.#.#####.#.#.#.###.#",
    "#.....#...##.##.#.#.....#",
    "#######.#.#.#.#.#.#######",
    "..........#.##.##........",
    "#..######.#.#...##..#.###",
    ".####..#####.#####.#####.",
    ".##.########.#.###.###..#",
    ".####...##....#..###.####",
    "#...#.#.##.#...##.##....#",
    "#..#...#.#..##.##...#..#.",
    "###...##.##....##.#.#####",
    "#...##.##...#.#..###.##.#",
    "#..#.##########.#####.##.",
    "........##.#.#..#...#.##.",
    "#######.#...#...#.#.#...#",
    "#.....#.####.#.##...#...#",
    "#.###.#.#.###..######....",
    "#.###.#.#.#.#...###....##",
    "#.###.#...###..#.#..#####",
    "#.....#...#.#..#...##.###",
    "#######.##.#..#.#.#..#..#",
];

/// A stand-in camera: `getUserMedia` answers with a canvas showing `CODE`
/// (re-drawn so the stream keeps sending frames), and its track's stop is
/// counted. `detector`: `"none"` takes the browser's own reader away.
fn fake_camera(ui: &mut TestUi, detector: &str) {
    let rows = aio::serde_json::to_string(&CODE).unwrap();
    ui.eval(&format!(
        "const rows = {rows}, c = document.createElement('canvas'), m = 8, q = 4;
         c.width = c.height = (rows.length + 2 * q) * m;
         const g = c.getContext('2d');
         const draw = () => {{ g.fillStyle = '#eee'; g.fillRect(0, 0, c.width, c.height); g.fillStyle = '#111';
           rows.forEach((r, y) => [...r].forEach((d, x) => d === '#' && g.fillRect((x + q) * m, (y + q) * m, m, m))); }};
         draw(); setInterval(draw, 50);
         window.__stopped = window.__cams = 0;
         const camera = async () => {{ window.__cams++; const s = c.captureStream(20);
           s.getTracks().forEach((t) => {{ const stop = t.stop.bind(t); t.stop = () => {{ window.__stopped++; stop(); }};
             t.getCapabilities = () => ({{ torch: true }});
             t.applyConstraints = async (c) => {{ window.__torch = c.advanced[0].torch; }}; }});
           window.__buzzed = 0;
           navigator.vibrate = () => {{ window.__buzzed++; return true; }};
           return s; }};
         Object.defineProperty(navigator, 'mediaDevices', {{ configurable: true, value: {{ getUserMedia: camera }} }});
         if ({detector:?} === 'none') delete window.BarcodeDetector;
         if ({detector:?} === 'fake') window.BarcodeDetector = class {{
           static async getSupportedFormats() {{ return ['qr_code']; }}
           async detect() {{ return [{{ rawValue: 'read by the browser' }}]; }} }};
         true"
    ));
}

/// A scanner shown on a click, what it read and where its camera is.
fn scanner() -> View {
    let shown = signal(|| false);
    let said = signal(Vec::<String>::new);
    let state = signal(|| "-".to_string());
    rsx! {
        button { "data-t": "show", onclick: move |_| shown.toggle(), "Scan" }
        if shown.get() {
            QrScanner {
                onscan: move |t: String| said.update(|s| s.push(t)),
                onstate: move |s: QrState| state.set(format!("{s:?}")),
                "data-t": "qr",
            }
        }
        p { "data-t": "said", {said.get().join(" | ")} }
        p { "data-t": "state", "{state}" }
    }
}

#[test]
fn a_qr_scanner_reads_the_cameras_frames_itself_says_each_code_once_and_lets_the_camera_go() {
    let mut ui = TestUi::new(scanner);
    fake_camera(&mut ui, "none");
    ui.click("show");
    ui.until_text("state", "Scanning");
    // Nothing to say, but the live region is there: what comes into it is read out.
    assert_eq!(ui.count("[data-t=qr] [role=status]"), 1);
    assert_eq!(ui.text("css=[data-t=qr] [role=status]"), "");
    ui.until_text("said", "https://example.org/r/42");
    assert_eq!(ui.count("[data-t=qr] video"), 1);
    assert_eq!(ui.attr("qr", "class").as_deref(), Some("aio-qr"));
    // The code stays in view: it was said once.
    ui.wait(Duration::from_millis(600));
    assert_eq!(ui.text("said"), "https://example.org/r/42");
    ui.click("show");
    ui.wait(Duration::from_millis(400));
    assert_eq!(ui.eval("window.__stopped"), 1, "the camera let go with the view");
}

/// A scanner that goes once it read a code, as a pay screen's does.
fn scan_once() -> View {
    let shown = signal(|| false);
    let said = signal(String::new);
    rsx! {
        button { "data-t": "show", onclick: move |_| shown.set(true), "Scan" }
        if shown.get() {
            QrScanner {
                onscan: move |t: String| {
                    said.set(t);
                    shown.set(false);
                },
            }
        }
        p { "data-t": "said", "{said}" }
    }
}

#[test]
fn a_qr_scanner_its_own_scan_takes_away_lets_the_camera_go() {
    let mut ui = TestUi::new(scan_once);
    fake_camera(&mut ui, "none");
    ui.click("show");
    ui.until_text("said", "https://example.org/r/42");
    assert_eq!(ui.count(".aio-qr"), 0);
    ui.wait(Duration::from_millis(400));
    assert_eq!(ui.eval("window.__stopped"), 1);
    assert!(ui.failures().is_empty(), "{:?}", ui.failures());
}

/// A scanner whose torch a button turns on, with the haptic.
fn lit_scanner() -> View {
    let (shown, lit) = (signal(|| false), signal(|| false));
    let said = signal(String::new);
    rsx! {
        button { "data-t": "show", onclick: move |_| shown.set(true), "Scan" }
        button { "data-t": "torch", onclick: move |_| lit.toggle(), "Light" }
        if shown.get() {
            QrScanner { onscan: move |t: String| said.set(t), torch: lit.get(), haptic: true }
        }
        p { "data-t": "said", "{said}" }
    }
}

#[test]
fn a_qr_scanner_turns_the_torch_on_and_off_and_vibrates_once_per_code() {
    for reader in ["none", "fake"] {
        let mut ui = TestUi::new(lit_scanner);
        fake_camera(&mut ui, reader);
        ui.click("show");
        ui.until_text("said", if reader == "none" { "https://example.org/r/42" } else { "read by the browser" });
        // The code stays in view: one buzz, and the torch untouched until asked.
        ui.wait(Duration::from_millis(500));
        assert_eq!(ui.eval("window.__buzzed"), 1, "{reader}");
        assert_eq!(ui.eval("window.__torch === undefined"), true, "{reader}");
        for on in [true, false] {
            ui.click("torch");
            for _ in 0..50 {
                if ui.eval("window.__torch") == on {
                    break;
                }
                ui.wait(Duration::from_millis(100));
            }
            assert_eq!(ui.eval("window.__torch"), on, "{reader}");
        }
        assert_eq!(ui.eval("window.__cams"), 1, "{reader}: the light starts no second camera");
    }
}

#[test]
fn a_qr_scanner_hears_a_new_code_after_its_torch_changed() {
    let mut ui = TestUi::new(lit_scanner);
    fake_camera(&mut ui, "fake");
    ui.eval("window.BarcodeDetector.prototype.detect = async () => [{ rawValue: window.__code || 'first' }]; true");
    ui.click("show");
    ui.until_text("said", "first");
    for code in ["second", "third"] {
        ui.click("torch");
        ui.eval(&format!("window.__code = '{code}'; true"));
        ui.until_text("said", code);
    }
}

#[test]
fn a_qr_scanner_takes_the_browsers_own_reader_where_there_is_one() {
    let mut ui = TestUi::new(scanner);
    fake_camera(&mut ui, "fake");
    ui.click("show");
    ui.until_text("said", "read by the browser");
}

/// No test turns the person's camera on; one can stand in for it.
#[test]
fn a_tests_page_has_no_camera_until_it_is_given_one() {
    let mut ui = TestUi::new(scanner);
    ui.click("show");
    ui.until_text("state", "Denied");
    let mut ui = TestUi::new(scanner);
    ui.camera_shows("solana:abc?amount=1");
    ui.click("show");
    ui.until_text("said", "solana:abc?amount=1");
}

#[test]
fn a_quiet_qr_scanner_leaves_the_words_to_the_app() {
    fn app() -> View {
        let state = signal(|| "-".to_string());
        rsx! {
            QrScanner { "data-t": "qr", quiet: true, onscan: |_| {}, onstate: move |s: QrState| state.set(format!("{s:?}")) }
            p { "data-t": "state", "{state}" }
        }
    }
    let mut ui = TestUi::new(app);
    ui.until_text("state", "Denied");
    assert_eq!(ui.text("css=[data-t=qr] .aio-qr__note"), "");
}

#[test]
fn a_qr_scanner_without_a_camera_says_why() {
    for (asked, state, note) in [
        ("NotFoundError", "NoCamera", "No camera found."),
        ("NotAllowedError", "Denied", "The camera is not allowed. Allow it in the system's settings, then try again."),
        (
            "NotReadableError",
            "Failed(\"Could not start video source\")",
            "The camera failed: Could not start video source",
        ),
    ] {
        let mut ui = TestUi::new(scanner);
        ui.eval(&format!(
            "Object.defineProperty(navigator, 'mediaDevices', {{ configurable: true, value: {{ getUserMedia: async () => {{
               throw new DOMException('Could not start video source', '{asked}'); }} }} }}); true"
        ));
        ui.click("show");
        ui.until_text("state", state);
        assert_eq!(ui.text("css=[data-t=qr] .aio-qr__note"), note, "{asked}");
        assert_eq!(ui.attr("css=[data-t=qr] .aio-qr__note", "role").as_deref(), Some("status"));
    }
    // A page with no camera API at all (plain http).
    let mut ui = TestUi::new(scanner);
    ui.eval("Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined }); true");
    ui.click("show");
    ui.until_text("state", "NoCamera");
}

fn browser() -> View {
    rsx! {
        Browser { src: "https://a.example/", class: "pane", "data-t": "web", host_keys: vec!["Escape".into()] }
    }
}

#[test]
fn a_browser_is_a_box_of_the_view_that_the_page_fills_with_its_guest() {
    // aio tests/ui-browser.test.ts "it renders a plain <webview>": the box is
    // the view's, the guest the page's (headless there is none, and nothing fails).
    let mut ui = TestUi::new(browser);
    ui.wait(Duration::from_millis(30));
    assert_eq!(ui.attr("web", "class").as_deref(), Some("aio-island aio-browser pane"));
    assert!(ui.attr("web", "data-aio-island").is_some());
    // Its own look with no kit sheet on the page: the guest fills its box.
    assert_eq!(ui.style("web", "display"), "flex");
    assert_eq!(ui.style("css=[data-t=web] > webview", "flex-grow"), "1");
    assert_eq!(unstyled("", "aio-browser"), None, "nothing to warn of");
}

fn guest_events() -> View {
    let said = signal(Vec::<String>::new);
    rsx! {
        Browser { src: "https://a.example/", "data-t": "web", onevent: move |e: GuestEvent| said.write().push(format!("{e:?}")) }
        p { "data-t": "said", {said.get().join("; ")} }
    }
}

#[test]
fn a_test_stands_in_for_a_browser_s_guest() {
    let mut ui = TestUi::new(guest_events);
    let failed = GuestEvent::LoadFailed {
        url: "https://nothing.example/".into(),
        code: -105,
        description: "ERR_NAME_NOT_RESOLVED".into(),
    };
    ui.emit("web", &failed);
    let moved = GuestEvent::Navigated { url: "https://a.example/#b".into(), back: true, forward: false, in_page: true };
    ui.emit("web", &moved);
    assert_eq!(ui.text("said"), format!("{failed:?}; {moved:?}"));
    // Not an island: said, naming it.
    assert!(aio::testing::fails(|| ui.emit("said", &moved)).contains("data-t=\"said\" is in no mounted island"));
}

fn coached() -> View {
    let coach = signal(|| false);
    rsx! {
        GlobalKeys {
            Escapes {}
            if coach.get() {
                Coach {}
            }
            button { "data-t": "coach", onclick: move |_| coach.toggle(), "coach" }
            div {
                "data-t": "dialog",
                onkeydown: move |e| log(format!("dialog {}", e.key())),
                button { "data-t": "ok", "OK" }
                input { "data-t": "memo", aria_label: "memo" }
            }
        }
    }
}

#[component]
fn Escapes() -> View {
    use_global_key("escape", |_| log("escape"));
    use_window_event(|e| {
        if let WindowEvent::KeyDown(k) = e {
            log(format!("window {}", k.key()));
        }
    });
    rsx! {}
}

#[component]
fn Coach() -> View {
    use_key_claim("enter", |e| log(format!("coach {}", e.key())));
    use_key_claim(Chord::parse("f1").unwrap().in_fields(), |_| log("hint"));
    rsx! {}
}

#[test]
fn a_key_pressed_with_nothing_focused_reaches_the_root() {
    let mut ui = TestUi::new(coached);
    ui.focus("window");
    ui.press_key(Key::Escape, Modifiers::empty());
    assert_eq!(said(), ["escape"]);
    ui.press_key(Key::Character("x".into()), Modifiers::empty());
    assert_eq!(said(), ["window x"]);
    ui.press("ok", "x");
    assert_eq!(said(), ["dialog x", "window x"], "once, from where it was pressed");
}

/// The page's own listeners (a game's, on the window, capture or bubble)
/// hear each key once, the person's: the root hears one pressed with
/// nothing focused with no second event in the page; a claimed key nobody.
#[test]
fn a_key_reaches_the_pages_own_listeners_once() {
    let mut ui = TestUi::new(coached);
    ui.eval("window.H = []; for (const c of [true, false]) for (const t of ['keydown', 'keyup']) addEventListener(t, (e) => H.push(`${c ? 'capture' : 'bubble'} ${t} ${e.key} ${e.isTrusted}`), c)");
    let heard = |ui: &mut TestUi| ui.eval("H.splice(0)");
    ui.focus("window");
    ui.press_key(Key::Character("x".into()), Modifiers::empty());
    assert_eq!(said(), ["window x"]);
    let once = |k: &str| {
        aio::serde_json::json!([
            format!("capture keydown {k} true"),
            format!("bubble keydown {k} true"),
            format!("capture keyup {k} true"),
            format!("bubble keyup {k} true")
        ])
    };
    assert_eq!(heard(&mut ui), once("x"), "nothing focused");
    ui.press("ok", "x");
    assert_eq!(said(), ["dialog x", "window x"]);
    assert_eq!(heard(&mut ui), once("x"), "focused");
    ui.click("coach");
    heard(&mut ui);
    ui.focus("window");
    ui.press_key(Key::Enter, Modifiers::empty());
    assert_eq!(said(), ["coach Enter"]);
    assert_eq!(
        heard(&mut ui),
        aio::serde_json::json!(["capture keyup Enter true", "bubble keyup Enter true"]),
        "claimed: its keydown nobody's"
    );
}

#[test]
fn a_claimed_key_goes_to_its_claim_before_anything_hears_it() {
    let mut ui = TestUi::new(coached);
    ui.press("ok", "Enter");
    assert_eq!(said(), ["dialog Enter", "window Enter"], "no claim: the dialog's");
    ui.click("coach");
    ui.press("ok", "Enter");
    assert_eq!(said(), ["coach Enter"], "claimed: nobody else hears it");
    ui.focus("window");
    ui.press_key(Key::Enter, Modifiers::empty());
    assert_eq!(said(), ["coach Enter"], "with nothing focused too");
    ui.press("ok", "Enter");
    ui.press_with("ok", "Enter", Modifiers::CONTROL);
    assert_eq!(said(), ["coach Enter", "dialog Enter", "window Enter"], "its exact chord only");
    ui.press("memo", "Enter");
    assert_eq!(said(), ["dialog Enter", "window Enter"], "a field keeps its keys");
    ui.press("memo", "F1");
    assert_eq!(said(), ["hint"], "unless the chord says in_fields");
    ui.click("coach");
    ui.press("ok", "Enter");
    assert_eq!(said(), ["dialog Enter", "window Enter"], "the claim went with its component");
}

#[component]
fn Undo() -> View {
    use_key_claim("mod+z", |_| log("undo"));
    rsx! {}
}

#[component]
fn SpaceAsEnter() -> View {
    use_key_claim(Chord::parse("space").unwrap().in_fields(), |_| log("enter"));
    rsx! {}
}

#[component]
fn Echo(text: String) -> View {
    rsx! { p { "data-t": "echo", "{text}" } }
}

/// A claim that comes and goes as a line is typed in (Space is Enter on
/// an empty line) leaves the page when it goes, with a component redrawn
/// beside it (`GlobalKeys` watches its size): typed text keeps its spaces.
#[test]
fn a_claim_that_comes_and_goes_leaves_the_page_when_it_goes() {
    let mut ui = TestUi::new(|| {
        let text = signal(String::new);
        rsx! {
            GlobalKeys {
                Undo {}
                if text.get().is_empty() {
                    SpaceAsEnter {}
                }
                input { "data-t": "line", aria_label: "line", value: text.get(), oninput: move |e| text.set(e.value()) }
                Echo { text: text.get() }
            }
        }
    });
    let claimed = |ui: &mut TestUi| ui.eval("window.__aioClaims.map((c) => c.key)");
    for _ in 0..3 {
        assert_eq!(claimed(&mut ui), serde_json::json!(["z", " "]));
        ui.type_text("line", " ");
        assert_eq!((said(), ui.value("line")), (vec!["enter".to_string()], String::new()), "Space on an empty line");
        ui.type_text("line", "a");
        assert_eq!(claimed(&mut ui), serde_json::json!(["z"]), "the claim went with its component");
        ui.press("line", "Backspace");
    }
    ui.type_text("line", "save drawing");
    assert_eq!((ui.value("line"), ui.text("echo")), ("save drawing".into(), "save drawing".into()));
    assert_eq!(said(), Vec::<String>::new());
}

/// Labels and titles take any content on air (aio's `string | VNode`): a
/// view where text would go, text that follows state, a toast with a link.
#[test]
fn labels_and_titles_take_any_content() {
    let mut ui = TestUi::new(|| {
        let n = signal(|| 1u32);
        rsx! {
            Field { label: rsx! { b { "data-t": "bold", "Name" } }, Input { "data-t": "name" } }
            Checkbox { label: "{n} picked", "data-t": "box" }
            Alert { title: rsx! { em { "data-t": "em", "Heads up" } }, "body" }
            Tabs { tabs: vec![Tab::new("a", rsx! { i { "data-t": "tab-i", "Alpha" } }, rsx! { p { "A" } })] }
            EmptyState { title: rsx! { span { "data-t": "empty-t", "Nothing" } } }
            button { "data-t": "more", onclick: move |_| n += 1, "more" }
            button { "data-t": "toast", onclick: move |_| { toast_view(rsx! { a { "data-t": "undo", href: "#", "Undo" } }, Tone::Info, None); }, "toast" }
            ToastHost {}
        }
    });
    assert_eq!(named(&mut ui, "[data-t=name]"), "Name", "a view labels the field's control");
    assert!(ui.present("bold") && ui.present("em") && ui.present("tab-i") && ui.present("empty-t"));
    assert_eq!(named(&mut ui, "[data-t=box]"), "1 picked");
    ui.click("more");
    assert_eq!(named(&mut ui, "[data-t=box]"), "2 picked", "text given a label follows state");
    ui.click("toast");
    assert!(ui.present("undo"), "a toast shows a view");
}

#[derive(Clone, Default, PartialEq)]
struct Sign {
    name: String,
    city: String,
}

fn sign_check(s: &Sign) -> Problems {
    if s.name.is_empty() { vec![("name", "Required".into())] } else { vec![] }
}

/// A bound input (aio's `form.bind`): its value, edits and blur in one
/// prop; its error shows once it was left; one field resets alone.
#[test]
fn a_bound_input_shows_its_error_once_left_and_one_field_resets_alone() {
    let mut ui = TestUi::new(|| {
        let form = use_form(|| Sign { name: String::new(), city: "Rome".into() }, sign_check);
        rsx! {
            Field { label: "Name", error: form.error("name"), Input { "data-t": "name", bind: form.bind(aio::field!(name)) } }
            Input { "data-t": "city", bind: form.bind(aio::field!(city)) }
            p { "data-t": "said", {form.values().city} }
            p { "data-t": "touched", {form.touched("city").to_string()} }
            p { "data-t": "changed", {format!("{} {}", form.changed(aio::field!(city)), form.edited("city"))} }
            button { "data-t": "reset-city", onclick: move |_| form.reset_field(aio::field!(city)), "reset" }
            button { "data-t": "rome", onclick: move |_| form.set_field(aio::field!(city), "Rome".into()), "Rome" }
        }
    });
    let value = |ui: &mut TestUi, t: &str| {
        ui.eval(&format!("document.querySelector('[data-t={t}]').value")).as_str().unwrap_or_default().to_string()
    };
    assert_eq!(value(&mut ui, "city"), "Rome", "the field's value");
    assert_eq!(ui.count(".aio-field__error"), 0, "not left yet: no error");
    ui.click("name");
    ui.click("city");
    assert_eq!(ui.text("css=.aio-field__error"), "Required", "left: its error shows");
    assert_eq!(ui.count("[data-t=name][aria-invalid=true]"), 1);
    ui.type_text("city", "x");
    assert_eq!(ui.text("said"), "Romex", "an edit writes the field");
    assert_eq!(ui.text("changed"), "true true");
    ui.click("rome");
    assert_eq!(ui.text("changed"), "false true", "edited back: not changed (aio's `field.dirty`), still edited");
    ui.click("reset-city");
    assert_eq!(
        (ui.text("said"), value(&mut ui, "city"), ui.text("touched")),
        ("Rome".into(), "Rome".into(), "false".into())
    );
    assert_eq!(ui.text("css=.aio-field__error"), "Required", "the other field keeps its state");
}

#[derive(Clone, Default, PartialEq)]
struct Order {
    agree: bool,
    gift: bool,
    count: u32,
    size: String,
}

/// aio's `form.bind` of a boolean and a number field, and a bound radio group.
#[test]
fn checkboxes_switches_numbers_and_radios_bind_to_their_fields() {
    let mut ui = TestUi::new(|| {
        let form = use_form(|| Order { count: 2, size: "s".into(), ..Default::default() }, |_| vec![]);
        rsx! {
            Checkbox { "data-t": "agree", bind: form.bind_check(aio::field!(agree)) }
            Switch { "data-t": "gift", bind: form.bind_check(aio::field!(gift)) }
            Input { "data-t": "count", bind: form.bind_parsed(aio::field!(count)) }
            RadioGroup { label: "Size", options: vec!["s".into(), "m".into()], bind: form.bind(aio::field!(size)) }
            p { "data-t": "said", {let v = form.values(); format!("{} {} {} {}", v.agree, v.gift, v.count, v.size)} }
            p { "data-t": "touched", {form.touched("agree").to_string()} }
        }
    });
    assert_eq!(ui.text("said"), "false false 2 s");
    assert_eq!(ui.count("input[type=radio][value=s]:checked"), 1, "the field's value is the checked one");
    ui.click("agree");
    ui.click("gift");
    assert_eq!((ui.text("said"), ui.text("touched")), ("true true 2 s".into(), "true".into()));
    assert!(ui.checked("agree") && ui.checked("gift"));
    ui.type_text("count", "5");
    assert_eq!(ui.text("said"), "true true 25 s", "an edit that parses writes the field");
    ui.type_text("count", "x");
    assert_eq!(ui.text("said"), "true true 25 s", "one that doesn't leaves it");
    ui.click("css=input[type=radio][value=m]");
    assert_eq!(ui.text("said"), "true true 25 m");
}

/// A list of rows (aio's `useFieldArray`): push, move, set, remove, reset;
/// out of range changes nothing.
#[test]
fn a_field_array_edits_its_rows() {
    let mut ui = TestUi::new(|| {
        let rows = use_field_array(|| vec!["a".to_string()]);
        let r = rows.clone();
        rsx! {
            p { "data-t": "rows", {rows.items().join(",")} }
            button { "data-t": "go", onclick: move |_| {
                r.push("b".into());
                r.push("c".into());
                r.move_item(0, 2);
                r.set(0, "B".into());
                r.remove(1);
                r.remove(9);
            }, "go" }
            button { "data-t": "reset", onclick: move |_| rows.reset(), "reset" }
        }
    });
    ui.click("go");
    assert_eq!(ui.text("rows"), "B,a");
    ui.click("reset");
    assert_eq!(ui.text("rows"), "a");
}

/// aio's `useOptimistic`: the actions show on the value at once, and go
/// when the value they were added on changes (the answer came); `clear`
/// drops them when nothing changed (a refusal).
#[test]
fn an_optimistic_value_shows_its_actions_until_the_answer_comes() {
    let mut ui = TestUi::new(|| {
        let sent = signal(Vec::<String>::new);
        let shown = use_optimistic(
            move || sent.get(),
            |v: &Vec<String>, a: &String| {
                let mut v = v.clone();
                v.push(format!("{a}…"));
                v
            },
        );
        rsx! {
            p { "data-t": "shown", {shown.get().join(",")} }
            p { "data-t": "pending", {shown.pending().to_string()} }
            button { "data-t": "send", onclick: move |_| shown.add("hi".to_string()), "send" }
            button { "data-t": "more", onclick: move |_| shown.add("yo".to_string()), "more" }
            button { "data-t": "answer", onclick: move |_| sent.write().push("hi".into()), "answer" }
            button { "data-t": "refused", onclick: move |_| shown.clear(), "refused" }
        }
    });
    assert_eq!(ui.text("shown"), "");
    ui.click("send");
    ui.click("more");
    assert_eq!(ui.text("shown"), "hi…,yo…");
    ui.click("answer");
    assert_eq!(ui.text("shown"), "hi", "the answer replaces them, never shown twice");
    assert_eq!(ui.text("pending"), "false");
    ui.click("more");
    assert_eq!(ui.text("shown"), "hi,yo…");
    assert_eq!(ui.text("pending"), "true");
    ui.click("refused");
    assert_eq!(ui.text("shown"), "hi", "a refusal that changed nothing drops them");
    assert_eq!(ui.text("pending"), "false");
}

/// A reaction to a change (aio's `onChange`): only the selector is
/// followed, it waits for a change, and its cleanup runs before the next
/// change and when the view goes.
#[test]
fn a_reaction_runs_on_a_change_with_the_previous_value_and_cleans_up() {
    let mut ui = TestUi::new(|| {
        let n = signal(|| 0u32);
        let other = signal(|| 0u32);
        let open = signal(|| true);
        rsx! {
            button { "data-t": "inc", onclick: move |_| n += 1, "inc" }
            button { "data-t": "other", onclick: move |_| other += 1, "other" }
            button { "data-t": "close", onclick: move |_| open.set(false), "close" }
            if open.get() {
                Reacts { n, other }
            }
        }
    });
    assert_eq!(said(), Vec::<String>::new(), "it waits for a change");
    ui.click("inc");
    assert_eq!(said(), Vec::<String>::new(), "0 / 2 is still 0: no change");
    ui.click("inc");
    assert_eq!(said(), ["1 after Some(0) (other 0)"]);
    ui.click("other");
    assert_eq!(said(), Vec::<String>::new(), "what f reads is not followed");
    ui.click("inc");
    ui.click("inc");
    assert_eq!(said(), ["cleanup 1", "2 after Some(1) (other 1)"]);
    ui.click("close");
    assert_eq!(said(), ["cleanup 2"]);
}

#[component]
fn Reacts(n: Signal<u32>, other: Signal<u32>) -> View {
    use_on_change(
        move || n.get() / 2,
        move |v, prev| {
            log(format!("{v} after {prev:?} (other {})", other.get()));
            let v = *v;
            move || log(format!("cleanup {v}"))
        },
    );
    rsx! {}
}

thread_local! {
    static GATE: RefCell<Option<tokio::sync::oneshot::Receiver<Result<u32, String>>>> = const { RefCell::new(None) };
}

/// Deferred content that loads (aio's `Defer` `load`, `loading`, `error`,
/// `loadingMinMs`): the loading view while it runs, then what it made, or
/// the error it said.
#[test]
fn deferred_content_loads_shows_its_loading_view_then_the_content_or_its_error() {
    let app = || {
        rsx! {
            Defer { trigger: Trigger::Interaction, "data-t": "box",
                placeholder: rsx! { p { "data-t": "wait", "click me" } },
                loading: rsx! { p { "data-t": "loading", "…" } },
                error: |e: String| rsx! { p { "data-t": "failed", "{e}" } },
                loading_min_ms: 50,
                load: load(|| async {
                    let rx = GATE.with_borrow_mut(Option::take).expect("the test's gate");
                    let n = rx.await.map_err(|e| e.to_string())??;
                    Ok(rsx! { p { "data-t": "loaded", "{n} rows" } })
                }),
            }
        }
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    GATE.set(Some(rx));
    let mut ui = TestUi::new(app);
    assert!(ui.present("wait") && ui.absent("loading"));
    ui.click("box");
    assert!(ui.present("loading"), "triggered: loading while it runs");
    tx.send(Ok(3)).unwrap();
    ui.until_text("loaded", "3 rows");
    let (tx, rx) = tokio::sync::oneshot::channel();
    GATE.set(Some(rx));
    let mut ui = TestUi::new(app);
    ui.click("box");
    tx.send(Err("the disk is gone".into())).unwrap();
    ui.until_text("failed", "the disk is gone");
}

static CONNECT_DATA: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn connect_page() -> View {
    let data = CONNECT_DATA.get().unwrap().clone();
    styled(rsx! { ConnectPage { data, app: "board" } })
}

/// aio's thin client's connect page: an address (a bad one said), the
/// recent servers, one forgotten.
#[test]
fn the_connect_page_takes_an_address_and_keeps_the_recent_servers() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().to_path_buf();
    aio::connect::remember(
        &data,
        aio::connect::Server { addr: "192.0.2.9:8100".into(), title: Some("Board".into()), ..Default::default() },
    )
    .unwrap();
    _ = CONNECT_DATA.set(data.clone());
    let mut ui = TestUi::new(connect_page);
    assert!(ui.text("recent0").contains("Board"), "{}", ui.text("recent0"));
    ui.type_text("connectAddr", "nope");
    ui.click("connectGo");
    shows(&mut ui, |ui| ui.present("connectError"));
    assert!(ui.text("connectError").contains("host:port"), "{}", ui.text("connectError"));
    ui.type_text("connectAddr", ":8100");
    ui.click("connectGo");
    let kept = || std::fs::read_to_string(data.join("paired.json")).unwrap_or_default();
    shows(&mut ui, |ui| ui.text("recent0").contains("nope:8100"));
    assert!(kept().contains("nope:8100") && !kept().contains("192.0.2"), "{}", kept());
    ui.click("forget1");
    assert_eq!(aio::connect::recent(&data).len(), 1, "192.0.2.9 forgotten");
    shows(&mut ui, |ui| ui.absent("recent1"));
}

/// Wait (20 s at most) until the page shows what `f` asks.
fn shows(ui: &mut TestUi, f: impl Fn(&TestUi) -> bool) {
    for _ in 0..800 {
        if f(ui) {
            return;
        }
        ui.wait(Duration::from_millis(25));
    }
    panic!("never shown:\n{}", ui.surface());
}

#[derive(Clone, Default, PartialEq)]
struct Join {
    name: String,
    age: String,
    site: String,
}

#[derive(Debug, PartialEq)]
struct Member {
    name: String,
    age: u8,
    site: Option<String>,
}

fn join_schema() -> Schema<Join, Member> {
    let name = text().trim().required("Your name, please");
    let age = text().parse::<u8>("A number").range(18..=130, "18 or more");
    let site = optional(text().trim().check(|s| s.starts_with("https://"), "An https:// address"));
    Schema::new(move |p: &mut Parse<Join>| {
        let (name, age, site) =
            (p.field(aio::field!(name), &name), p.field(aio::field!(age), &age), p.field(aio::field!(site), &site));
        Some(Member { name: name?, age: age?, site: site? })
    })
    .wait(aio::field!(name), Duration::from_millis(300), |name: String| async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        (name.trim() == "taken").then(|| "That name is taken".to_string())
    })
}

/// aio's `useForm` with a Standard Schema (Zod, Valibot): each field's rule
/// declared once, its problem on its field, `parsed()` the typed value, a
/// check that waits.
#[test]
fn a_schema_form_says_each_fields_problem_and_parses_into_the_apps_type() {
    let mut ui = TestUi::new(|| {
        let form = use_form_schema(Join::default, join_schema());
        rsx! {
            Field { label: "Name", error: form.error("name"), "data-t": "name-field", Input { "data-t": "name", bind: form.bind(aio::field!(name)) } }
            Field { label: "Age", error: form.error("age"), "data-t": "age-field", Input { "data-t": "age", bind: form.bind(aio::field!(age)) } }
            Field { label: "Site", error: form.error("site"), "data-t": "site-field", Input { "data-t": "site", bind: form.bind(aio::field!(site)) } }
            p { "data-t": "parsed", {format!("{:?}", form.parsed())} }
            button { "data-t": "submit", onclick: move |_| if let Some(m) = form.submit_parsed() { log(format!("{m:?}")) }, "join" }
        }
    });
    ui.click("submit");
    assert!(said().is_empty());
    assert!(ui.text("name-field").contains("Your name, please") && ui.text("age-field").contains("A number"));
    ui.type_text("name", "ada");
    ui.type_text("age", "12");
    ui.type_text("site", "http://x");
    assert!(ui.text("age-field").contains("18 or more") && ui.text("site-field").contains("An https:// address"));
    ui.set_value("age", "36");
    ui.set_value("site", "");
    pass(&mut ui, 500);
    assert_eq!(ui.text("parsed"), "Some(Member { name: \"ada\", age: 36, site: None })", "the typed value");
    ui.set_value("name", "taken");
    assert_eq!(ui.text("parsed"), "None", "a waiting check holds it");
    pass(&mut ui, 500);
    assert!(ui.text("name-field").contains("That name is taken"));
    ui.set_value("name", "  Ada ");
    pass(&mut ui, 500);
    ui.click("submit");
    assert_eq!(said(), ["Member { name: \"Ada\", age: 36, site: None }"]);
}

/// aio's `<UiStyles/>`: the kit's sheet as an element.
#[test]
fn ui_styles_put_the_kits_sheet_on_the_page() {
    let mut ui = TestUi::new(|| {
        rsx! {
            UiStyles { hue: 200, scheme: aio::ui::Scheme::Dark }
            Button { "data-t": "b", "Save" }
        }
    });
    assert_eq!(ui.count("style[data-aio-ui]"), 1);
    assert_eq!(ui.style("b", "cursor"), "pointer", "the kit's button rule applies");
    let bg = ui
        .eval("getComputedStyle(document.querySelector('[data-theme]') ?? document.body).getPropertyValue('--aio-bg')");
    assert!(!bg.as_str().unwrap_or_default().trim().is_empty(), "the tokens are set: {bg}");
}

/// aio's `TransitionFn` was given the element: a motion here reads its box
/// as `--aio-w` and `--aio-h`, measured before its first frame.
#[test]
fn a_motion_reads_the_box_of_what_it_moves() {
    let mut ui = TestUi::new(|| {
        let show = signal(|| false);
        rsx! {
            button { "data-t": "show", onclick: move |_| show.set(true), "show" }
            Transition { show: show.get(), enter: Motion::of("aio-test-drop", |t| format!("height:calc(var(--aio-h) * {t});overflow:hidden")).ms(60_000),
                div { "data-t": "box", style: "height: 40px", "hi" }
            }
        }
    });
    ui.click("show");
    assert_eq!(ui.style("box", "--aio-h").trim(), "40px", "its own height, without the animation");
    let h = ui.rect("box").height;
    assert!(h < 20.0, "the frames scale by it: {h}");
}

/// aio's `h()`: SVG built without `rsx!` is SVG.
#[test]
fn an_svg_built_without_rsx_draws_in_svgs_namespace() {
    let mut ui = TestUi::new(|| {
        h("svg")
            .attr("data-t", "pic")
            .attr("width", "20")
            .attr("height", "20")
            .child(h("circle").attr("data-t", "dot").attr("r", "4").attr("cx", "10").attr("cy", "10"))
            .view()
    });
    let ns = ui.eval("document.querySelector('[data-t=dot]').namespaceURI");
    assert_eq!(ns.as_str(), Some("http://www.w3.org/2000/svg"));
    assert_eq!(ui.rect("dot").width, 8.0, "drawn: a circle of radius 4");
}

/// A toy highlighter, as an app's would be: `let` is a keyword.
fn toy(text: &str) -> Vec<Vec<(String, String)>> {
    let run = |w: &str| (if w.trim() == "let" { "kw" } else { "" }.to_string(), w.to_string());
    text.split('\n').map(|l| l.split_inclusive(' ').map(run).collect()).collect()
}

fn editor() -> View {
    let code = signal(|| "let a = 1\n    let b = 2\nc".to_string());
    let ran = signal(|| 0);
    let field = signal(|| None::<std::rc::Rc<MountedData>>);
    styled(rsx! {
        Field { label: "Source",
            CodeArea { "data-t": "code", style: "height: 150px", value: code.get(), oninput: move |v| code.set(v),
                spans: toy(&code.get()), marks: vec![(0, "error".to_string()), (2, "current".to_string())],
                onkeydown: move |e: KeyboardEvent| if e.key() == Key::Enter && e.modifiers().ctrl() { ran += 1 },
                onmounted: move |e: MountedEvent| *field.write() = Some(e.data()),
            }
        }
        p { "data-t": "ran", "{ran}" }
        button { "data-t": "pick", onclick: move |_| async move {
            field.get().unwrap().set_selection(TextSelection::range(4, 5)).await.expect("set")
        }, "pick" }
    })
}

/// The textarea's selection, as the page counts it.
fn sel(ui: &mut TestUi) -> (u64, u64) {
    let s = ui.eval(
        "(() => { const t = document.querySelector('[data-t=code]'); return [t.selectionStart, t.selectionEnd]; })()",
    );
    (s[0].as_u64().unwrap(), s[1].as_u64().unwrap())
}

fn select(ui: &mut TestUi, a: usize, z: usize) {
    ui.focus("code");
    ui.eval(&format!("document.querySelector('[data-t=code]').setSelectionRange({a}, {z})"));
}

#[test]
fn a_code_area_shows_the_apps_highlighting_and_marks_under_a_labelled_field() {
    let mut ui = TestUi::new(editor);
    assert_eq!(ui.count(".aio-code__lines[aria-hidden=true] > .aio-code__line"), 3);
    assert_eq!(ui.count(".aio-code__line:nth-child(1).error") + ui.count(".aio-code__line:nth-child(3).current"), 2);
    assert_eq!(
        ui.eval("[...document.querySelectorAll('.kw')].map((e) => e.textContent)"),
        serde_json::json!(["let ", "let "])
    );
    assert_eq!(ui.eval("document.querySelector('[data-t=code]').labels[0].textContent"), serde_json::json!("Source"));
    assert_eq!(
        ui.eval("document.querySelector('[data-t=code]').tagName"),
        serde_json::json!("TEXTAREA"),
        "the real control"
    );
    ui.type_text("code", " + let");
    assert_eq!(ui.value("code"), "let a = 1\n    let b = 2\nc + let");
    assert_eq!(ui.count(".kw"), 3, "highlighted as typed");
    assert_eq!(ui.text("ran"), "0");
    ui.press("code", "ctrl+Enter");
    assert_eq!((ui.text("ran"), ui.value("code").lines().count()), ("1".into(), 3), "the app's key; no line put in");
    ui.click("pick");
    assert_eq!(sel(&mut ui), (4, 5), "its handle selects in it");
}

#[test]
fn tab_indents_in_a_code_area_and_shift_tab_outdents_without_leaving_it() {
    let mut ui = TestUi::new(editor);
    select(&mut ui, 1, 1);
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(ui.value("code").lines().next(), Some("l   et a = 1"), "spaces to the next stop");
    assert_eq!((ui.focused().as_deref(), sel(&mut ui)), (Some("code"), (4, 4)));
    ui.eval("document.execCommand('undo')");
    ui.settle();
    assert_eq!(ui.value("code"), "let a = 1\n    let b = 2\nc", "Ctrl+Z takes it back, and the app hears it");
    // The first two lines, the second's end on the third's start: two lines.
    select(&mut ui, 0, 24);
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(ui.value("code"), "    let a = 1\n        let b = 2\nc");
    assert_eq!(sel(&mut ui), (0, 32), "the lines stay selected");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.value("code"), "let a = 1\nlet b = 2\nc", "out to the margin, no further");
    assert_eq!(sel(&mut ui), (0, 20));
    select(&mut ui, 13, 13);
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.value("code"), "let a = 1\nlet b = 2\nc", "a caret's line with no indent: nothing");
    assert_eq!(ui.focused().as_deref(), Some("code"));
    ui.press_key(Key::Escape, Modifiers::empty());
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("pick"), "Escape, then Tab, leaves");
    tab_to(&mut ui, "code");
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(ui.focused().as_deref(), Some("code"), "and Tab indents again once back");
}

fn long() -> View {
    let wrap = signal(|| false);
    let code = signal(|| (0..60).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n") + &"x".repeat(300));
    styled(rsx! {
        button { "data-t": "wrap", onclick: move |_| wrap.set(true), "wrap" }
        CodeArea { "data-t": "code", "aria-label": "Code", style: "height: 120px; width: 300px", wrap: wrap.get(), tab_size: 2,
            value: code.get(), oninput: move |v| code.set(v), marks: vec![(59, "heat".to_string())] }
    })
}

/// How the textarea lies over the copy: [its text's top and left minus the
/// first row's text, how far line 60's row is from the first, a line's
/// height, whether the textarea scrolls itself, the box's scroll top, how
/// much taller the field's text is than the copy (its lines wrapped alike)].
const LAYOUT: &str = "(() => {
  const t = document.querySelector('[data-t=code]'), rows = document.querySelectorAll('.aio-code__text');
  const a = t.getBoundingClientRect(), r0 = rows[0].getBoundingClientRect(), last = rows[rows.length - 1].getBoundingClientRect();
  const s = getComputedStyle(t), lh = parseFloat(s.lineHeight), top = parseFloat(s.paddingTop);
  const scrolls = !!(t.scrollTop || t.scrollLeft || t.scrollHeight > t.clientHeight + 1);
  t.style.blockSize = '0px';
  const text = t.scrollHeight - top;
  t.style.blockSize = '';
  return [Math.round(a.top + top - r0.top), Math.round(a.left - r0.left), Math.round(last.top - r0.top), lh, scrolls,
    t.closest('.aio-code').scrollTop, Math.round(text - t.parentElement.querySelector('.aio-code__lines').getBoundingClientRect().height)];
})()";

#[test]
fn a_code_areas_field_lies_on_its_copy_in_one_scroller_wrapped_or_not() {
    use serde_json::json;
    let mut ui = TestUi::new(long);
    let same = ui.eval(
        "(() => { const a = getComputedStyle(document.querySelector('[data-t=code]')), b = getComputedStyle(document.querySelector('.aio-code__text'));
          return ['fontFamily', 'fontSize', 'lineHeight', 'letterSpacing', 'tabSize', 'whiteSpace'].filter((k) => a[k] !== b[k]); })()",
    );
    assert_eq!(same, serde_json::json!([]), "the same metrics in both layers");
    let l = ui.eval(LAYOUT);
    let lh = l[3].as_f64().unwrap();
    assert_eq!((&l[0], &l[1], &l[4], &l[6]), (&json!(0), &json!(0), &json!(false), &json!(0)), "{l}");
    assert!((l[2].as_f64().unwrap() - 59.0 * lh).abs() < 1.0, "row 60 where the field's line 60 is: {l}");
    assert_eq!(ui.attr("code", "wrap").as_deref(), Some("off"));
    assert!(
        ui.eval("(() => { const b = document.querySelector('.aio-code'); return b.scrollWidth > b.clientWidth; })()")
            == true,
        "the long line scrolls sideways"
    );
    assert_eq!(ui.count(".aio-code__line:last-child.heat"), 1, "an app's own mark");
    // Typing at the end: the box scrolls to the caret, the field never scrolls itself.
    ui.focus("code");
    ui.eval("(() => { const t = document.querySelector('[data-t=code]'); t.setSelectionRange(t.value.length, t.value.length); })()");
    ui.press_key(Key::Enter, Modifiers::empty());
    ui.type_text("code", "end");
    let l = ui.eval(LAYOUT);
    assert_eq!((&l[0], &l[4], &l[6]), (&json!(0), &json!(false), &json!(0)), "{l}");
    assert!(l[5].as_f64().unwrap() > 60.0 * lh - 120.0, "the box shows the caret: {l}");
    ui.click("wrap");
    let l = ui.eval(LAYOUT);
    assert_eq!(ui.attr("code", "wrap").as_deref(), Some("soft"));
    assert_eq!((&l[0], &l[1], &l[4], &l[6]), (&json!(0), &json!(0), &json!(false), &json!(0)), "wrapped alike: {l}");
    assert!(
        ui.eval("(() => { const b = document.querySelector('.aio-code'); return b.scrollWidth <= b.clientWidth; })()")
            == true,
        "wrapped: no sideways scroll"
    );
    let tall =
        ui.eval("document.querySelectorAll('.aio-code__line')[59].getBoundingClientRect().height").as_f64().unwrap();
    assert!(tall > 3.0 * lh, "the long line wraps: {tall}");
}

#[test]
fn an_ime_composition_shows_the_fields_own_text_while_it_lasts() {
    let mut ui = TestUi::new(editor);
    let hidden = "getComputedStyle(document.querySelector('.aio-code__text')).visibility";
    ui.eval("document.querySelector('[data-t=code]').dispatchEvent(new CompositionEvent('compositionstart'))");
    assert_eq!((ui.attr("code", "data-ime").as_deref(), ui.eval(hidden)), (Some(""), serde_json::json!("hidden")));
    ui.eval("document.querySelector('[data-t=code]').dispatchEvent(new CompositionEvent('compositionend'))");
    assert_eq!((ui.attr("code", "data-ime"), ui.eval(hidden)), (None, serde_json::json!("visible")));
}

#[test]
fn a_page_with_a_scoped_table_header_is_readable() {
    // `th.scope` is a DOM property: the surface took the header for one of its own scopes and threw.
    let ui = TestUi::new(|| rsx! { table { thead { tr { th { scope: "col", "data-t": "head", "Name" } } } } });
    assert_eq!(ui.text("head"), "Name");
}

/// The app's root and a dialog take the focus as they are drawn, but not
/// from a field inside them.
#[test]
fn the_root_and_a_dialog_leave_the_focus_of_a_field_inside() {
    fn inside() -> View {
        let open = signal(|| false);
        rsx! { GlobalKeys {
            input { "data-t": "first", "aria-label": "First", autofocus: true }
            button { "data-t": "ask", onclick: move |_| open.set(true), "Ask" }
            Modal { open: open.get(), title: "Name", input { "data-t": "name", "aria-label": "Name", autofocus: true } }
        } }
    }
    let mut ui = TestUi::new(inside);
    let at = "document.activeElement.dataset.t";
    ui.settle();
    assert_eq!(ui.eval(at), "first");
    ui.click("ask");
    ui.settle();
    assert_eq!(ui.eval(at), "name");
}

#[path = "common/mod.rs"]
mod test_env;
