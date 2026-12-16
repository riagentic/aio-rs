//! `[capabilities] network` held on aio's own outbound requests, in a process
//! of its own (the list is the process's).
use aio::prelude::*;
use std::io::{Read, Write};

#[cell(shared)]
pub struct Note {
    pub text: String,
}

#[methods]
impl Note {
    pub fn set(&mut self, text: String) -> Result {
        self.text = text;
        Ok(())
    }
}

/// A loopback HTTP server that answers every request with a redirect to `to`.
fn redirecting(to: &'static str) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0; 4096];
            _ = s.read(&mut buf);
            let r = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            _ = s.write_all(r.as_bytes());
        }
    });
    addr
}

/// A server the person picks (the connect page, a pairing, `--server-url`,
/// `[client] server`) is reached without a `network` entry: that host and
/// port, nothing else.
#[test]
fn a_picked_server_is_reached_and_nothing_beside_it() {
    aio::capabilities::set(&["api.example.org".into()]);
    assert!(aio::capabilities::check("sync", "198.51.100.9:8443").is_err());
    aio::capabilities::grant("198.51.100.9:8443");
    assert!(aio::capabilities::check("sync", "wss://198.51.100.9:8443/ws").is_ok());
    assert!(aio::capabilities::check("sync", "198.51.100.9:22").is_err(), "its port alone");
    assert!(aio::capabilities::check("sync", "198.51.100.10:8443").is_err());
}

/// A host `aio.toml` names for a use of its own is reached for that use,
/// by no other request.
#[test]
fn a_host_named_for_one_use_is_reached_for_that_use_alone() {
    let c = aio::config::Config::parse(
        "[app]\nid = \"t\"\n[feedback]\nurl = \"https://reports.example.net/t\"\n[capabilities]\nnetwork = [\"api.example.org\"]",
    )
    .unwrap();
    aio::capabilities::set(&c.capabilities.network);
    aio::capabilities::imply(&c.implied_network());
    let reach = |what, url| aio::capabilities::check(what, url).is_ok();
    assert!(reach("feedback", "https://reports.example.net/t"));
    assert!(!reach("feedback", "https://other.example.net/t"), "a redirect elsewhere needs the list");
    assert!(!reach("fetch", "https://reports.example.net/t"), "the app's own request does too");
    assert_eq!(aio::capabilities::network().unwrap(), ["api.example.org"], "the page's policy: as written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_outside_the_list_is_refused_before_a_byte_is_sent() {
    aio::capabilities::set(&["api.example.org".into()]);
    // Sync to a server the list leaves out: refused at once, never dialled.
    let e = aio::sync::Remote::<Note>::connect("198.51.100.7:8443", "k", "u").await.err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(e.to_string().starts_with("sync: 198.51.100.7 is not in this app's [capabilities] network"), "{e}");
    // HTTPS (updates, feedback, OIDC): the first host, and every redirect.
    let agent = || aio::capabilities::agent("updates", ureq::Agent::config_builder().build());
    let e = agent().get("https://dl.example.org/x.json").call().unwrap_err().to_string();
    assert!(e.contains("updates: dl.example.org is not in") && e.contains("add \"dl.example.org\""), "{e}");
    let hop = redirecting("http://dl.example.org/x.json");
    let e = agent().get(&format!("http://{hop}/x.json")).call().unwrap_err().to_string();
    assert!(e.contains("dl.example.org is not in"), "a redirect is held too: {e}");
    // Behind a proxy (`HTTPS_PROXY`, as ureq reads it), the target is held,
    // not only the proxy: one on this machine must not let every host through.
    let proxy = ureq::Proxy::new(&format!("http://{}", redirecting("/"))).unwrap();
    let via = aio::capabilities::agent("updates", ureq::Agent::config_builder().proxy(Some(proxy)).build());
    let e = via.get("https://dl.example.org/x.json").call().unwrap_err().to_string();
    assert!(e.contains("updates: dl.example.org is not in"), "the target behind a proxy: {e}");
    // This machine is always reachable.
    let r = agent().get(&format!("http://{}/", redirecting("/"))).call();
    assert!(!r.is_err_and(|e| e.to_string().contains("[capabilities]")), "loopback is never refused");
}

/// A loopback HTTP server answering `GET /ok` with `hello`, anything else 404.
fn answering() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let r = match buf[..n].starts_with(b"GET /ok ") {
                true => "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                false => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            };
            _ = s.write_all(r.as_bytes());
        }
    });
    addr
}

#[cell]
pub struct Page {
    pub body: String,
}

#[methods]
impl Page {
    /// An app's HTTP call: the await of an async method, its answer kept.
    pub async fn pull(&mut self, url: String) -> Result {
        let body: String = aio::fetch(&url).await?;
        self.body = body;
        Ok(())
    }
}

/// `aio::fetch`: a GET's text, a status other than 2xx an error, and held
/// to the list as aio's own requests; awaited in an async method as is.
#[tokio::test(flavor = "multi_thread")]
async fn fetch_gets_text_held_to_the_list() {
    aio::capabilities::set(&["api.example.org".into()]);
    let at = answering();
    assert_eq!(aio::fetch(&format!("http://{at}/ok")).await, Ok("hello".into()));
    let e = aio::fetch(&format!("http://{at}/gone")).await.unwrap_err();
    assert!(e.starts_with(&format!("http://{at}/gone: ")) && e.contains("404"), "{e}");
    let e = aio::fetch("https://dl.example.org/x.json").await.unwrap_err();
    assert!(e.contains("fetch: dl.example.org is not in"), "{e}");
    let h = Handle::<Page>::memory();
    h.pull(format!("http://{at}/ok")).unwrap();
    h.done("pull").await;
    assert_eq!(h.state().body, "hello");
    h.pull(format!("http://{at}/gone")).unwrap();
    h.done("pull").await;
    assert_eq!(h.state().body, "hello", "a refusal changes nothing");
}

#[path = "common/mod.rs"]
mod test_env;
