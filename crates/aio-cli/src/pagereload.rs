//! `ax reload <app>`: the window's page loaded again, past its cache, over
//! the window's DevTools protocol (`Page.reload`). The app renders the new
//! page from its cells; what lived only in the page (an island's state,
//! a script's variables) starts anew.
use aio::serde_json::json;

/// Reload the page of the app's window `window` reached `at`.
pub fn run(at: &crate::cdp::Reach, window: usize) -> Result<String, String> {
    aio::rt().block_on(async {
        let mut s = crate::cdp::window(at, window).await?;
        s.call("Page.reload", json!({ "ignoreCache": true })).await?;
        Ok("reloaded".into())
    })
}
