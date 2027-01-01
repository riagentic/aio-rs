//! `aio::report` in a page: the calls an app makes natively, so one that
//! builds for both needs no `cfg`. A browser has no folder for a report:
//! a problem goes to the page's console and the app's hook.
use std::io;
use std::path::PathBuf;

type Hook = std::rc::Rc<dyn Fn(&str, &str)>;
thread_local!(static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) });

/// The app's error hook: it hears each [`problem`] the app says, as its
/// kind and message.
pub fn on_problem(hook: impl Fn(&str, &str) + Send + Sync + 'static) {
    HOOK.set(Some(std::rc::Rc::new(hook)));
}

/// Something went wrong: an error on the console, and the
/// [hook](on_problem)'s. Never a file here.
pub fn problem(kind: &str, message: &str) -> Option<PathBuf> {
    crate::error!(kind = kind, "{message}");
    // Out of its cell first: the hook may say a problem itself.
    let hook = HOOK.with_borrow(Option::clone);
    if let Some(h) = hook {
        h(kind, message);
    }
    None
}

/// A report the user files: an error here, where a report has no folder
/// (send it to a server of yours with a server function).
pub fn file(_title: &str, _body: &str) -> io::Result<PathBuf> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "a page keeps no report files"))
}

/// [`fn@file`], with how to reach the user.
pub fn file_from(title: &str, body: &str, _contact: Option<&str>) -> io::Result<PathBuf> {
    file(title, body)
}
