//! The `<head>` hook views call (`use_head`): the data and merge rules stay
//! in `aio_core::head`; this writes the merged head to the page.
#[cfg(target_arch = "wasm32")]
use aio_core::head::Tag;
use aio_core::head::{HeadOf, Merged, Shared};

/// Own part of the page's `<head>` while this view lives (aio's `useHead`):
/// the innermost owner's title (the window's title follows it) and the
/// tags, merged by identity ([`aio_core::head::Heads`]); the last owner gone gives the page
/// its own title back. A hook (call it at a view's top level); a closure
/// is followed, the page written only when the merged head changed.
#[cfg(feature = "kit")]
pub fn use_head(head: impl HeadOf) {
    let heads = air::try_context::<Shared>().unwrap_or_else(|| air::provide_root(Shared::default()));
    let id = air::once(|| heads.borrow_mut().owner());
    let h = heads.clone();
    air::effect(move || {
        let head = head.head();
        if h.borrow_mut().set(id, head) {
            write(&h.borrow().merged());
        }
    });
    air::on_cleanup(move || {
        heads.borrow_mut().remove(id);
        write(&heads.borrow().merged());
    });
}

/// `m` written to the page: through its DOM in a browser (its policy runs
/// no code from the app), as a page script in a window.
#[cfg(feature = "kit")]
fn write(m: &Merged) {
    #[cfg(target_arch = "wasm32")]
    write_page(m);
    #[cfg(not(target_arch = "wasm32"))]
    air::exec(&head_js(m));
}

/// `m` written to the page as [`head_js`] writes it, through its DOM.
#[cfg(all(target_arch = "wasm32", feature = "kit"))]
fn write_page(m: &Merged) {
    thread_local! {
        /// The page's own title while an owner sets one.
        static OWN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }
    let Some(d) = web_sys::window().and_then(|w| w.document()) else { return };
    match &m.title {
        Some(t) => {
            OWN.with_borrow_mut(|own| _ = own.get_or_insert_with(|| d.title()));
            d.set_title(t);
        }
        None => {
            if let Some(own) = OWN.with_borrow_mut(Option::take) {
                d.set_title(&own);
            }
        }
    }
    let Some(head) = d.head() else { return };
    let Ok(old) = head.query_selector_all("[data-aio-head]") else { return };
    let old: Vec<web_sys::Element> =
        (0..old.length()).filter_map(|i| old.item(i)).filter_map(|n| wasm_bindgen::JsCast::dyn_into(n).ok()).collect();
    // The tags a server's first paint wrote stay (hydration): nothing to redo.
    let same = |e: &web_sys::Element, (kind, attrs): &(&str, Tag)| {
        e.local_name() == *kind
            && e.get_attribute_names().length() as usize == attrs.len() + 1
            && attrs.iter().all(|(k, v)| e.get_attribute(k).as_deref() == Some(v.as_str()))
    };
    if old.len() == m.tags.len() && old.iter().zip(&m.tags).all(|(e, t)| same(e, t)) {
        return;
    }
    old.iter().for_each(|n| _ = head.remove_child(n));
    for (kind, attrs) in &m.tags {
        let Ok(e) = d.create_element(kind) else { continue };
        attrs.iter().for_each(|(k, v)| _ = e.set_attribute(k, v));
        _ = e.set_attribute("data-aio-head", "");
        _ = head.append_child(&e);
    }
}

/// The script writing `m` to the page: the title (the page's own kept, and
/// restored when no owner sets one) and aio's tags (`data-aio-head`)
/// replaced; tags the page came with are never touched.
#[cfg(any(all(feature = "kit", not(target_arch = "wasm32")), test))]
fn head_js(m: &Merged) -> String {
    let tags: Vec<_> = m.tags.iter().map(|(kind, attrs)| serde_json::json!([kind, attrs])).collect();
    format!(
        "const h={},d=document;\
         if(h.title!==null){{if(d.__aioTitle===undefined)d.__aioTitle=d.title;d.title=h.title}}\
         else if(d.__aioTitle!==undefined){{d.title=d.__aioTitle;delete d.__aioTitle}}\
         for(const e of d.head.querySelectorAll('[data-aio-head]'))e.remove();\
         for(const [k,attrs] of h.tags){{const e=d.createElement(k);for(const [n,v] of attrs)e.setAttribute(n,v);\
         e.setAttribute('data-aio-head','');d.head.appendChild(e)}}",
        serde_json::json!({ "title": m.title, "tags": tags })
    )
}

#[cfg(test)]
mod tests {
    use aio_core::head::{Head, Heads};

    /// The head written to a document, in Node: the page's own title back
    /// when no owner sets one, its own tags untouched, aio's replaced.
    #[test]
    fn the_merged_head_is_written_and_the_pages_title_comes_back() {
        let mut hs = Heads::default();
        let (layout, page) = (hs.owner(), hs.owner());
        hs.set(layout, Head::title("Blog").meta(&[("name", "description"), ("content", "all")]));
        hs.set(page, Head::title("</script>\"Post\"").link(&[("rel", "canonical"), ("href", "/p")]));
        let set = super::head_js(&hs.merged());
        hs.remove(page);
        let back = super::head_js(&hs.merged());
        hs.remove(layout);
        let gone = super::head_js(&hs.merged());
        let js = format!(
            "class El {{ constructor(k) {{ this.k = k; this.a = []; }} setAttribute(n, v) {{ this.a.push(n + '=' + v); }}
               remove() {{ head.kids = head.kids.filter((e) => e !== this); }} }}
             const head = {{ kids: [Object.assign(new El('meta'), {{ own: true }})],
               querySelectorAll: () => head.kids.filter((e) => e.a.includes('data-aio-head=')),
               appendChild: (e) => head.kids.push(e) }};
             globalThis.document = {{ title: 'Own', head, createElement: (k) => new El(k) }};
             const show = () => document.title + ' | ' + head.kids.map((e) => e.own ? 'own' : e.k + ':' + e.a.join(',')).join(' ');
             const out = [];
             (() => {{ {set} }})(); out.push(show());
             (() => {{ {set} }})(); out.push(show());
             (() => {{ {back} }})(); out.push(show());
             (() => {{ {gone} }})(); out.push(show());
             console.log(JSON.stringify(out));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
        let meta = "meta:name=description,content=all,data-aio-head=";
        assert_eq!(
            got,
            [
                format!("</script>\"Post\" | own {meta} link:rel=canonical,href=/p,data-aio-head="),
                format!("</script>\"Post\" | own {meta} link:rel=canonical,href=/p,data-aio-head="),
                format!("Blog | own {meta}"),
                "Own | own".to_string(),
            ]
        );
    }
}
