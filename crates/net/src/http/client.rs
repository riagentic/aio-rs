//! A small HTTP/1.1 client over any stream, used by the auth and pairing
//! clients in `aio-rs-core`.
#[doc(hidden)]
pub trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<X: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Io for X {}

/// The most of an answer [`request`] reads.
const ANSWER: u64 = 1 << 20;

/// One HTTP request on `s`: a POST of `body`, or a GET without; the status
/// and the JSON answer (at most [`ANSWER`] bytes of it are read).
#[doc(hidden)]
pub async fn request(
    mut s: Box<dyn Io>,
    host: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<&serde_json::Value>,
) -> std::io::Result<(u16, serde_json::Value)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let auth = bearer.map(|k| format!("Authorization: Bearer {k}\r\n")).unwrap_or_default();
    let req = match body.map(|b| b.to_string()) {
        Some(body) => format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
        None => format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Connection: close\r\n\r\n"),
    };
    s.write_all(req.as_bytes()).await?;
    // An answer is a few KiB: a server that sends on and on is cut at 1 MiB.
    let mut out = Vec::new();
    _ = tokio::time::timeout(std::time::Duration::from_secs(15), s.take(ANSWER).read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out);
    let bad = || std::io::Error::other("not an HTTP answer");
    let (head, rest) = text.split_once("\r\n\r\n").ok_or_else(bad)?;
    let status = head.get(9..12).and_then(|c| c.parse().ok()).ok_or_else(bad)?;
    Ok((status, serde_json::from_str(rest).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that answers on and on is read up to the cap, at once.
    #[tokio::test]
    async fn an_endless_answer_is_cut_at_its_cap() {
        use tokio::io::AsyncWriteExt;
        let (c, mut srv) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            _ = srv.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
            while srv.write_all(&[b' '; 4096]).await.is_ok() {}
        });
        let t = std::time::Instant::now();
        let (status, _) = request(Box::new(c), "h", "/", None, None).await.unwrap();
        assert_eq!(status, 200);
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    }
}
