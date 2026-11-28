//! `ax components <app>` (aio DevTools: `tree`, the per-component profile
//! and `renders`): the running app's mounted components, nested, each with
//! its key, how many times its body ran and how many times its holes wrote
//! (air: a body runs once, a change runs only the holes that read it); with
//! `--renders`, its last renders as they happened, timed: each body's run
//! (`mount`, or `signal` when a wait or a `follow` ran it again) and each
//! hole's rewrite (`signal`) and each effect's run (`effect`), then its last
//! keys' spans: where each keydown's time went.
//! A dev build's `ui` door answers `Aio.components`.
use crate::cdp::Session;
use aio::serde_json::{Value, json};

/// The tree, one component a line (pure): `Row[42] ×1 3 updates`, with
/// `1.25 ms` where the app timed its renders, children indented under
/// their parent.
pub fn lines(tree: &Value) -> Vec<String> {
    fn walk(v: &Value, depth: usize, out: &mut Vec<String>) {
        for c in v.as_array().into_iter().flatten() {
            let mut l = format!("{}{}", "  ".repeat(depth), c["name"].as_str().unwrap_or("?"));
            if let Some(k) = c["key"].as_str() {
                l += &format!("[{k}]");
            }
            l += &format!(" ×{}", c["renders"].as_u64().unwrap_or(0));
            if let Some(u) = c["updates"].as_u64() {
                l += &format!(" {u} update{}", if u == 1 { "" } else { "s" });
            }
            if let Some(ms) = c["ms"].as_f64() {
                l += &format!(" {ms:.2} ms");
            }
            out.push(l);
            walk(&c["children"], depth + 1, out);
        }
    }
    let mut out = vec![];
    walk(tree, 0, &mut out);
    out
}

/// The last renders, one a line, then how many in all (pure):
/// `2026-10-29T10:00:00.000Z Row[42] signal 0.05 ms`.
pub fn render_lines(renders: &Value, total: u64) -> Vec<String> {
    let mut out: Vec<String> = renders
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let key = r["key"].as_str().map(|k| format!("[{k}]")).unwrap_or_default();
            format!(
                "{} {}{key} {} {:.2} ms",
                aio::log::stamp(r["at"].as_i64().unwrap_or(0)),
                r["component"].as_str().unwrap_or("?"),
                r["trigger"].as_str().unwrap_or("?"),
                r["ms"].as_f64().unwrap_or(0.0)
            )
        })
        .collect();
    out.push(format!("{} of {total} renders", out.len()));
    out
}

/// The last keys' spans, one a line (pure): `… key ArrowDown 310.20 ms:
/// handler 2.10, call notes.step 39.00 (clone 0.0, apply 21.0, check 18.0,
/// commit 0.0), effects 92.00 (Panel 88.00), renders 0.50, flush 1.00`.
pub fn key_lines(keys: &Value) -> Vec<String> {
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    keys.as_array()
        .into_iter()
        .flatten()
        .map(|k| {
            let mut parts = vec![format!("handler {:.2}", f(&k["handler"]))];
            for c in k["calls"].as_array().into_iter().flatten() {
                let [clone, apply, check, commit] = ["clone", "apply", "check", "commit"].map(|p| f(&c[p]));
                parts.push(format!(
                    "call {} {:.2} (clone {clone:.1}, apply {apply:.1}, check {check:.1}, commit {commit:.1})",
                    c["call"].as_str().unwrap_or("?"),
                    clone + apply + check + commit
                ));
            }
            let effects: Vec<_> = k["effects"].as_array().into_iter().flatten().collect();
            if !effects.is_empty() {
                let each: Vec<_> = effects
                    .iter()
                    .map(|e| format!("{} {:.2}", e["component"].as_str().unwrap_or("?"), f(&e["ms"])))
                    .collect();
                parts.push(format!(
                    "effects {:.2} ({})",
                    effects.iter().map(|e| f(&e["ms"])).sum::<f64>(),
                    each.join(", ")
                ));
            }
            parts.push(format!("renders {:.2}, flush {:.2}", f(&k["renders"]), f(&k["flush"])));
            format!(
                "{} key {} {:.2} ms: {}",
                aio::log::stamp(k["at"].as_i64().unwrap_or(0)),
                k["key"].as_str().unwrap_or("?"),
                f(&k["ms"]),
                parts.join(", ")
            )
        })
        .collect()
}

/// Ask the window's door: the tree (or with `renders`, the last renders and
/// keys) as
/// lines, or all of it as JSON with `json`.
pub async fn run(s: &mut Session, json: bool, renders: bool) -> Result<String, String> {
    let r = s.call(aio_shell::inspect::COMPONENTS, json!({})).await.map_err(|e| {
        format!("{e} (the tree is a dev build's, through its own door: start it with `ax dev` or `ax start`, no --cdp)")
    })?;
    if json {
        return Ok(r.to_string());
    }
    if renders {
        let mut out = render_lines(&r["renders"], r["total"].as_u64().unwrap_or(0));
        out.extend(key_lines(&r["keys"]));
        return Ok(out.join("\n"));
    }
    let l = lines(&r["components"]);
    Ok(if l.is_empty() { "no components mounted yet".into() } else { l.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_is_one_component_a_line_nested_with_its_renders_and_time() {
        let row = |n| json!({ "name": "Row", "renders": n, "ms": 0.5, "children": [] });
        let tree = json!([{ "name": "root", "renders": 2, "ms": 1.234, "children": [
            { "name": "List", "renders": 1, "ms": 0.2, "children": [row(1), row(3)] }
        ] }]);
        assert_eq!(lines(&tree), ["root ×2 1.23 ms", "  List ×1 0.20 ms", "    Row ×1 0.50 ms", "    Row ×3 0.50 ms"]);
        assert!(lines(&json!([])).is_empty());
        let air = json!([{ "name": "Row", "key": "42", "renders": 1, "updates": 3, "children": [
            { "name": "Cell", "key": null, "renders": 1, "updates": 1, "children": [] }
        ] }]);
        assert_eq!(lines(&air), ["Row[42] ×1 3 updates", "  Cell ×1 1 update"], "air's: key and updates, no time");
        let r = json!([{ "component": "Row", "at": 0, "ms": 0.051, "trigger": "signal" }]);
        assert_eq!(render_lines(&r, 7), ["1970-01-01T00:00:00.000Z Row signal 0.05 ms", "1 of 7 renders"]);
        let r = json!([{ "component": "Row", "key": "42", "at": 0, "ms": 0.0, "trigger": "mount" }]);
        assert_eq!(render_lines(&r, 1)[0], "1970-01-01T00:00:00.000Z Row[42] mount 0.00 ms", "keyed, as in the tree");
    }

    #[test]
    fn a_keys_span_says_where_its_time_went() {
        let k = json!([{ "key": "ArrowDown", "at": 0, "ms": 310.2, "handler": 2.1,
            "calls": [{ "call": "notes.step", "clone": 0.0, "apply": 21.0, "check": 18.0, "commit": 22.0 }],
            "effects": [{ "component": "Panel", "ms": 88.0 }, { "component": "root", "ms": 4.0 }],
            "renders": 0.5, "flush": 1.0 }]);
        assert_eq!(
            key_lines(&k),
            [
                "1970-01-01T00:00:00.000Z key ArrowDown 310.20 ms: handler 2.10, call notes.step 61.00 (clone 0.0, apply \
              21.0, check 18.0, commit 22.0), effects 92.00 (Panel 88.00, root 4.00), renders 0.50, flush 1.00"
            ]
        );
        let none = json!([{ "key": "a", "at": 0, "ms": 0.3, "handler": 0.1, "calls": [], "effects": [], "renders": 0.1, "flush": 0.1 }]);
        assert_eq!(
            key_lines(&none)[0],
            "1970-01-01T00:00:00.000Z key a 0.30 ms: handler 0.10, renders 0.10, flush 0.10"
        );
        assert!(key_lines(&Value::Null).is_empty(), "an older app's door has none");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_windows_door_answers_with_its_tree() {
        let tree = json!([{ "name": "root", "renders": 1, "ms": 0.1, "children": [] }]);
        let all = json!({ "components": tree, "renders": [], "total": 1 });
        let answers = crate::cdp::tests::Answers::from([(aio_shell::inspect::COMPONENTS.to_string(), all.clone())]);
        let (at, _d) = crate::cdp::tests::door_endpoint(answers).await;
        let mut s = crate::cdp::window(&at, 0).await.unwrap();
        assert_eq!(run(&mut s, false, false).await.unwrap(), "root ×1 0.10 ms");
        assert_eq!(run(&mut s, false, true).await.unwrap(), "0 of 1 renders");
        assert_eq!(run(&mut s, true, false).await.unwrap(), all.to_string());
    }
}
