//! A page's `<head>` as its components ask for it (aio's `air/head.ts`): the
//! title and the `<meta>`/`<link>` tags each owner wants, merged. Plain
//! data; the shell writes the merged head to the window
//! (`use_head`).

/// One tag's attributes, in order: `[("name", "description"), ("content", "…")]`.
/// An empty value is a bare attribute.
pub type Tag = Vec<(String, String)>;

/// What one owner (a page, a layout) wants in `<head>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// The title while it owns the head; the innermost owner's wins.
    pub title: Option<String>,
    /// One per identity (`name`, `property`, `http-equiv`, `charset` or
    /// `itemprop`, with its value): a page's `description` replaces a layout's.
    pub meta: Vec<Tag>,
    /// One per `rel` + `href`; one per page for `canonical`, `manifest`, `icon`.
    pub link: Vec<Tag>,
}

impl Head {
    pub fn title(t: impl Into<String>) -> Self {
        Self { title: Some(t.into()), ..Default::default() }
    }

    /// With `<meta {k}="{v}" …>`.
    pub fn meta(mut self, attrs: &[(&str, &str)]) -> Self {
        self.meta.push(tag(attrs));
        self
    }

    /// With `<link {k}="{v}" …>`.
    pub fn link(mut self, attrs: &[(&str, &str)]) -> Self {
        self.link.push(tag(attrs));
        self
    }
}

fn tag(attrs: &[(&str, &str)]) -> Tag {
    attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The merged head: the title (none: the page's own) and the tags, `meta`
/// or `link` with their attributes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    pub title: Option<String>,
    pub tags: Vec<(&'static str, Tag)>,
}

/// The live owners of a window's head, by the order they were first seen:
/// views render outside in, so that is depth order, and a layout that
/// re-renders keeps its place (it never takes the page's title).
#[derive(Clone, Debug, Default)]
pub struct Heads {
    next: u64,
    owners: std::collections::BTreeMap<u64, Head>,
}

impl Heads {
    /// A new owner's place.
    pub fn owner(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Owner `id` wants `head` now; true if that changed anything.
    pub fn set(&mut self, id: u64, head: Head) -> bool {
        self.owners.insert(id, head.clone()) != Some(head)
    }

    /// Owner `id` is gone.
    pub fn remove(&mut self, id: u64) {
        self.owners.remove(&id);
    }

    /// Later owners win: the title, and a tag of the same identity, which
    /// takes the first one's place (a layout's order, a page's value). A tag
    /// with an attribute name no document can hold is left out, loudly.
    pub fn merged(&self) -> Merged {
        let mut title = None;
        let mut tags: Vec<(String, (&'static str, Tag))> = vec![];
        for h in self.owners.values() {
            title = h.title.clone().or(title);
            let all = h.meta.iter().map(|t| ("meta", t)).chain(h.link.iter().map(|t| ("link", t)));
            for (kind, t) in all {
                if let Some((bad, _)) = t.iter().find(|(k, _)| !attr_name(k)) {
                    eprintln!(
                        "WARN  [aio] head: <{kind}> attribute {bad:?} is not an attribute name; the tag is left out"
                    );
                    continue;
                }
                let key = identity(kind, t);
                match tags.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = (kind, t.clone()),
                    None => tags.push((key, (kind, t.clone()))),
                }
            }
        }
        Merged { title, tags: tags.into_iter().map(|(_, t)| t).collect() }
    }
}

/// A tag's identity: which attribute names a `<meta>` and what it says
/// (`name=description` and `itemprop=description` are two tags); a `<link>`
/// by `rel` and `href`. A `<meta>` with none of those is its whole self.
fn identity(kind: &str, t: &Tag) -> String {
    let get = |a: &str| t.iter().find(|(k, _)| k.eq_ignore_ascii_case(a)).map(|(_, v)| v.as_str());
    if kind == "meta" {
        let by = ["name", "property", "http-equiv", "charset", "itemprop"].into_iter().find_map(|a| Some((a, get(a)?)));
        return by.map_or_else(|| format!("meta:{t:?}"), |(a, v)| format!("meta:{a}={v}"));
    }
    match get("rel").unwrap_or("") {
        rel @ ("canonical" | "manifest" | "icon") => format!("link:{rel}"),
        rel => format!("link:{rel}:{}", get("href").unwrap_or("")),
    }
}

/// The merged tags as markup for a page's `<head>` (a first paint on the
/// server), each marked aio's as the page's head writer marks them (pure).
pub fn html(m: &Merged) -> String {
    let esc = |v: &str| v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    m.tags
        .iter()
        .map(|(kind, attrs)| {
            let a: String = attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
            format!("<{kind}{a} data-aio-head>")
        })
        .collect()
}

/// What a view owns of the head: a [`Head`], or a closure making one from
/// state (`move || Head::title(format!("{} · Shop", name.get()))`), followed.
pub trait HeadOf: 'static {
    fn head(&self) -> Head;
}

impl HeadOf for Head {
    fn head(&self) -> Head {
        self.clone()
    }
}

impl<F: Fn() -> Head + 'static> HeadOf for F {
    fn head(&self) -> Head {
        self()
    }
}

/// A root's heads, its views' [`use_head`]s (a server's first paint
/// provides its own and reads it back: aio's `collectHead`).
#[cfg(feature = "kit")]
#[doc(hidden)]
pub type Shared = std::rc::Rc<std::cell::RefCell<Heads>>;

/// An attribute name a document can hold (HTML: no space, quote, `>`, `/`,
/// `=` or control): a name made from data must not write markup.
pub fn attr_name(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| !c.is_control() && !c.is_whitespace() && !"\"'>/=<".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_innermost_owner_has_the_title_and_unmounting_hands_it_back() {
        // aio tests/use-head.test.tsx.
        let mut hs = Heads::default();
        let (layout, page) = (hs.owner(), hs.owner());
        hs.set(layout, Head::title("Blog").meta(&[("name", "description"), ("content", "all posts")]));
        hs.set(page, Head::title("Post").meta(&[("name", "description"), ("content", "one post")]));
        let m = hs.merged();
        assert_eq!(m.title.as_deref(), Some("Post"));
        assert_eq!(m.tags, [("meta", tag(&[("name", "description"), ("content", "one post")]))]);
        // The layout re-renders: it keeps its place, the page keeps the title.
        assert!(!hs.set(layout, Head::title("Blog").meta(&[("name", "description"), ("content", "all posts")])));
        hs.set(layout, Head::title("Blog (1)"));
        assert_eq!(hs.merged().title.as_deref(), Some("Post"));
        hs.remove(page);
        assert_eq!(hs.merged().title.as_deref(), Some("Blog (1)"));
        hs.remove(layout);
        assert_eq!(hs.merged(), Merged::default(), "the page's own title is back");
        // A page that owns only tags leaves the title to its layout.
        let (l, p) = (hs.owner(), hs.owner());
        hs.set(l, Head::title("L"));
        hs.set(p, Head::default().link(&[("rel", "canonical"), ("href", "/p")]));
        assert_eq!(hs.merged().title.as_deref(), Some("L"));
    }

    #[test]
    fn a_meta_is_named_by_its_attribute_and_its_value() {
        // aio tests/use-head-meta-identity.test.tsx.
        let mut hs = Heads::default();
        let id = hs.owner();
        hs.set(
            id,
            Head::default()
                .meta(&[("name", "description"), ("content", "a")])
                .meta(&[("itemprop", "description"), ("content", "b")])
                .meta(&[("property", "description"), ("content", "c")])
                .meta(&[("http-equiv", "refresh"), ("content", "5")])
                .meta(&[("NAME", "description"), ("content", "d")]),
        );
        let m = hs.merged();
        let contents: Vec<&str> = m.tags.iter().map(|(_, t)| t[1].1.as_str()).collect();
        assert_eq!(contents, ["d", "b", "c", "5"], "three descriptions; the later one by name takes the first place");
    }

    #[test]
    fn links_are_one_per_rel_and_href_and_canonical_one_per_page() {
        let mut hs = Heads::default();
        let (a, b) = (hs.owner(), hs.owner());
        hs.set(
            a,
            Head::default().link(&[("rel", "canonical"), ("href", "/a")]).link(&[("rel", "preload"), ("href", "/x")]),
        );
        hs.set(
            b,
            Head::default().link(&[("rel", "canonical"), ("href", "/b")]).link(&[("rel", "preload"), ("href", "/y")]),
        );
        let m = hs.merged();
        let hrefs: Vec<&str> = m.tags.iter().map(|(_, t)| t[1].1.as_str()).collect();
        assert_eq!(hrefs, ["/b", "/x", "/y"]);
    }

    #[test]
    fn an_attribute_name_that_would_write_markup_is_refused() {
        // aio tests/use-head-attr-name-guard.test.tsx.
        let mut hs = Heads::default();
        let id = hs.owner();
        hs.set(
            id,
            Head::default().meta(&[("x onload=alert(1)//", "1"), ("name", "a")]).meta(&[
                ("name", "ok"),
                ("data-x", ""),
                ("aria-label", "y"),
            ]),
        );
        let m = hs.merged();
        assert_eq!(m.tags.len(), 1);
        assert_eq!(m.tags[0].1[0], ("name".into(), "ok".into()));
        for bad in ["", "a b", "a\"", "a>", "a/", "a=b", "a'", "\u{7}"] {
            assert!(!attr_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_first_paints_head_is_markup_with_its_values_kept_in_their_attributes() {
        let mut hs = Heads::default();
        let id = hs.owner();
        hs.set(id, Head::title("T").meta(&[("name", "description"), ("content", "\"><script>x")]));
        assert_eq!(
            html(&hs.merged()),
            r#"<meta name="description" content="&quot;&gt;&lt;script&gt;x" data-aio-head>"#
        );
    }
}
