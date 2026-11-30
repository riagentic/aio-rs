//! Written by `ax testgen` for one run, then removed.
#[test]
fn aio_testgen() {
    let mut ui = aio::testing::TestUi::new(crate::testgen::tests::Shown);
    let names = ui.names();
    let mut handles = std::collections::BTreeMap::new();
    for h in ui.handles() {
        let inner = ui.eval(&format!("__aioTest('names', {})", aio::serde_json::json!({ "path": h })));
        handles.insert(h, inner["ok"].clone());
    }
    println!("\n--- ax testgen ---\n{}\n--- ax testgen end ---", aio::serde_json::json!({ "names": names, "handles": handles }));
}
