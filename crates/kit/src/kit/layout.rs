//! Surfaces, layout and data (aio's `Card`, `Stack`, `Row`, `Spinner`, `Avatar`,
//! `Pagination`, `Table`).
use super::join;
use aio_core::ui::prelude::*;

/// A bordered surface with an optional title and footer.
#[component]
pub fn Card(
    title: Option<View>,
    footer: Option<View>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    rsx! {
        div { class: join("aio-card", &class.get()), ..attributes,
            if title.is_some() {
                div { class: "aio-card__title", {title.clone()} }
            }
            div { class: "aio-card__body", {children} }
            if footer.is_some() {
                div { class: "aio-card__footer", {footer.clone()} }
            }
        }
    }
}

/// The inline style of a [`Stack`] or [`Row`].
fn flex(row: bool, gap: &str, align: &str) -> String {
    let wrap = if row { "row;flex-wrap:wrap" } else { "column;flex-wrap:nowrap" };
    let align = if align.is_empty() { String::new() } else { format!(";align-items:{align}") };
    format!("display:flex;flex-direction:{wrap};gap:{gap}{align}")
}

/// Children in a column, `gap` apart (any CSS length; 12px by default).
#[component]
pub fn Stack(
    #[props(default = String::from("12px"), into)] gap: Prop<String>,
    #[props(default, into)] align: Prop<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    rsx! {
        div { class: join("aio-stack", &class.get()), style: flex(false, &gap.get(), &align.get()), ..attributes, {children} }
    }
}

/// Children in a row that wraps, `gap` apart.
#[component]
pub fn Row(
    #[props(default = String::from("12px"), into)] gap: Prop<String>,
    #[props(default, into)] align: Prop<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    rsx! {
        div { class: join("aio-stack", &class.get()), style: flex(true, &gap.get(), &align.get()), ..attributes, {children} }
    }
}

/// A loading spinner, announced as `label`.
#[component]
pub fn Spinner(
    #[props(default = String::from("Loading"), into)] label: Prop<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    rsx! {
        span { class: join("aio-spinner", &class.get()), role: "status", "aria-label": label, ..attributes }
    }
}

/// Up to two initials: the first character of the first and last word
/// (whole characters, so an emoji or 𠮷 is never cut in half).
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let lead = |w: &str| w.chars().next().map(String::from).unwrap_or_default();
    match words.as_slice() {
        [] => "?".into(),
        [one] => lead(one).to_uppercase(),
        [first, .., last] => (lead(first) + &lead(last)).to_uppercase(),
    }
}

/// A stable hue for a name (aio's, so a person keeps their colour).
fn avatar_hue(name: &str) -> u16 {
    const HUES: [u16; 8] = [210, 12, 145, 275, 32, 190, 330, 95];
    let h = name.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
    HUES[h as usize % HUES.len()]
}

/// A round avatar: the image at `src`, or initials on a colour from the name.
#[component]
pub fn Avatar(
    #[props(into)] name: Prop<String>,
    #[props(into)] src: Prop<Option<String>>,
    #[props(default = 32)] size: Prop<u32>,
    /// Any CSS colour instead of the one from the name.
    #[props(into)]
    color: Prop<Option<String>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let style = memo(move || {
        let size = size.get();
        let bg = color.get().unwrap_or_else(|| format!("hsl({}, 55%, 45%)", avatar_hue(&name.get())));
        let font = (f64::from(size) * 0.4).round();
        format!("width:{size}px;height:{size}px;font-size:{font}px;background:{bg}")
    });
    rsx! {
        span {
            class: join("aio-avatar", &class.get()),
            style,
            role: "img",
            "aria-label": "{name}",
            title: "{name}",
            ..attributes,
            if src.with(Option::is_some) {
                img { class: "aio-avatar__img", src: src.get(), alt: "{name}", width: size, height: size }
            } else {
                {initials(&name.get())}
            }
        }
    }
}

/// The page numbers a pager shows: `win` of them around `page`, clamped to 1..=pages.
fn page_window(page: u32, pages: u32, win: u32) -> Vec<u32> {
    if win == 0 {
        return Vec::new();
    }
    if pages <= win {
        return (1..=pages).collect();
    }
    let lo = page.saturating_sub(win / 2).max(1);
    let hi = lo.saturating_add(win - 1).min(pages);
    (hi - (win - 1)..=hi).collect()
}

/// Prev, the numbered pages around the current one, next. Every enabled
/// button goes somewhere: targets are clamped, and a button whose target is
/// the page shown is disabled (a stale `page` past the end still leads back).
#[component]
pub fn Pagination(
    /// The current page, from 1.
    page: Prop<u32>,
    pages: Prop<u32>,
    onpage: EventHandler<u32>,
    #[props(default = 5)] window: Prop<u32>,
    #[props(default = String::from("Pagination"), into)] label: Prop<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let clamp = move |p: u32| p.clamp(1, pages.get().max(1));
    let prev = memo(move || clamp(page.get().saturating_sub(1)));
    let next = memo(move || clamp(page.get().saturating_add(1)));
    let go = move |p: u32| {
        if p != page.get_untracked() {
            onpage.call(p)
        }
    };
    rsx! {
        nav { class: join("aio-page", &class.get()), "aria-label": label, ..attributes,
            button { r#type: "button", class: "aio-page__btn", disabled: prev.get() == page.get(), "aria-label": "Previous page", "data-t": "pagePrev",
                onclick: move |_| go(prev.get_untracked()), "‹"
            }
            for p in page_window(clamp(page.get()), pages.get(), window.get()) {
                button {
                    key: "{p}",
                    r#type: "button",
                    class: if p == page.get() { "aio-page__btn aio-page__btn--current" } else { "aio-page__btn" },
                    "aria-label": "Page {p}",
                    "data-t": "page{p}",
                    "aria-current": (p == page.get()).then_some("page"),
                    onclick: move |_| go(p),
                    "{p}"
                }
            }
            button { r#type: "button", class: "aio-page__btn", disabled: next.get() == page.get(), "aria-label": "Next page", "data-t": "pageNext",
                onclick: move |_| go(next.get_untracked()), "›"
            }
        }
    }
}

/// Where a column's cells sit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// One column of a [`Table`]: its header and how a row shows in it.
#[derive(Clone, PartialEq)]
pub struct Column<R: 'static> {
    /// Text or any view.
    pub header: View,
    pub cell: Callback<(R, usize), View>,
    pub align: Align,
    /// Any CSS width.
    pub width: Option<String>,
}

impl<R: 'static> Column<R> {
    /// A column of text.
    pub fn text<M>(header: impl ::air::IntoViewValue<M>, f: impl Fn(&R) -> String + 'static) -> Self {
        Self::view(header, move |r, _| {
            let s = f(r);
            rsx! { {s} }
        })
    }

    /// A column of anything (`f` gets the row and its index).
    pub fn view<M>(header: impl ::air::IntoViewValue<M>, f: impl Fn(&R, usize) -> View + 'static) -> Self {
        Self {
            header: header.into_view_value(),
            cell: Callback::new(move |(r, i)| f(&r, i)),
            align: Align::Start,
            width: None,
        }
    }

    pub fn align(self, align: Align) -> Self {
        Self { align, ..self }
    }

    pub fn width(self, width: impl Into<String>) -> Self {
        Self { width: Some(width.into()), ..self }
    }

    /// Its cells' inline style; none for a start-aligned column of no set
    /// width (the sheet's look): most columns, a style attribute a cell fewer.
    fn style(&self) -> Option<String> {
        let align = match self.align {
            Align::Start => String::new(),
            a => format!("text-align:{};", ["start", "center", "end"][a as usize]),
        };
        let width = self.width.as_ref().map(|w| format!("width:{w}")).unwrap_or_default();
        Some(align + &width).filter(|s| !s.is_empty())
    }
}

/// Enter or Space: what presses a button.
fn press(e: &KeyboardEvent) -> bool {
    e.key() == Key::Enter || e.key() == Key::Character(" ".into())
}

/// A table of `rows` (each row's handle is `row-{key}`). With `onrow`, a row
/// is a button too: in the tab order, Enter or Space on it (not on a control
/// inside it) opens it.
#[component]
pub fn Table<R: Clone + PartialEq + 'static>(
    columns: Vec<Column<R>>,
    #[props(into)] rows: Prop<Vec<R>>,
    /// A stable key per row (the index by default).
    key_of: Option<Callback<R, String>>,
    /// Shown when there are no rows.
    #[props(default = rsx! { "No rows" })]
    empty: View,
    onrow: Option<EventHandler<(R, usize)>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let span = columns.len().max(1);
    let keyed = memo(move || {
        rows.get()
            .into_iter()
            .enumerate()
            .map(|(i, r)| (key_of.map_or_else(|| i.to_string(), |k| k.call(r.clone())), i, r))
            .collect::<Vec<_>>()
    });
    let cols: Vec<(usize, Column<R>)> = columns.into_iter().enumerate().collect();
    let heads = cols.clone();
    let cells = callback(move |(row, i): (R, usize)| {
        rsx! {
            for (k, c) in cols.clone() {
                td {
                    key: k,
                    class: "aio-td",
                    style: c.style(),
                    // Enter or Space on a control in a cell is the control's, not the row's.
                    onkeydown: move |e| if onrow.is_some() && press(&e) { e.stop_propagation() },
                    {c.cell.call((row.clone(), i))}
                }
            }
        }
    });
    rsx! {
        table { class: join("aio-table", &class.get()), ..attributes,
            thead {
                tr {
                    for (k, c) in heads {
                        th { key: k, class: "aio-th", style: c.style(), {c.header.clone()} }
                    }
                }
            }
            tbody {
                if keyed.with(Vec::is_empty) {
                    tr {
                        td { class: "aio-td aio-table__empty", colspan: "{span}", {empty.clone()} }
                    }
                }
                if onrow.is_none() {
                    for (key, i, row) in keyed.get() {
                        tr { key: "{key}", "data-t": "row-{key}", class: "aio-tr", {cells.call((row.clone(), i))} }
                    }
                } else {
                    for (key, i, row) in keyed.get() {
                        tr {
                            key: "{key}",
                            "data-t": "row-{key}",
                            class: "aio-tr aio-tr--click",
                            tabindex: "0",
                            onclick: {
                                let r = row.clone();
                                move |e| {
                                    e.stop_propagation();
                                    if let Some(f) = onrow { f.call((r.clone(), i)) }
                                }
                            },
                            onkeydown: {
                                let r = row.clone();
                                move |e: KeyboardEvent| if press(&e) {
                                    e.prevent_default();
                                    e.stop_propagation();
                                    if let Some(f) = onrow { f.call((r.clone(), i)) }
                                }
                            },
                            {cells.call((row.clone(), i))}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_are_whole_characters_of_the_first_and_last_word() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("root"), "R");
        assert_eq!(initials("  Grace  Brewster  Hopper "), "GH");
        assert_eq!(initials("   "), "?");
        assert_eq!(initials("𠮷野 家"), "𠮷家");
        assert_eq!(initials("🦀 crab"), "🦀C");
    }

    #[test]
    fn a_name_keeps_its_colour() {
        assert_eq!(avatar_hue("Ada Lovelace"), avatar_hue("Ada Lovelace"));
        assert_ne!(avatar_hue("Ada Lovelace"), avatar_hue("Alan Turing"));
    }

    #[test]
    fn the_page_window_centres_and_clamps_at_the_ends() {
        assert_eq!(page_window(1, 3, 5), [1, 2, 3]);
        assert_eq!(page_window(5, 10, 5), [3, 4, 5, 6, 7]);
        assert_eq!(page_window(1, 10, 5), [1, 2, 3, 4, 5]);
        assert_eq!(page_window(10, 10, 5), [6, 7, 8, 9, 10]);
        assert_eq!(
            page_window(u32::MAX, u32::MAX, 5),
            [u32::MAX - 4, u32::MAX - 3, u32::MAX - 2, u32::MAX - 1, u32::MAX]
        );
        assert!(page_window(1, 10, 0).is_empty());
    }
}
