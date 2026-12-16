//! A streamed request body read by a blocking handler ([`BodyReader`]).
use axum::body::Body;

/// A streamed route's body as it arrives: a blocking [`std::io::Read`].
pub struct BodyReader {
    rx: tokio::sync::mpsc::Receiver<std::io::Result<axum::body::Bytes>>,
    at: axum::body::Bytes,
    idle: Option<std::time::Duration>,
}

/// A [`BodyReader`] for `body`, failing past `max` bytes as it reads.
#[doc(hidden)]
pub fn body_reader(body: Body, max: usize) -> BodyReader {
    use futures_util::StreamExt;
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        let (mut chunks, mut n) = (body.into_data_stream(), 0);
        while let Some(c) = chunks.next().await {
            let c = c.map_err(std::io::Error::other).and_then(|c| {
                n += c.len();
                let big = || format!("the body is too big: the limit is {max} bytes");
                if n > max { Err(std::io::Error::new(std::io::ErrorKind::InvalidData, big())) } else { Ok(c) }
            });
            let end = c.is_err();
            if tx.send(c).await.is_err() || end {
                return;
            }
        }
    });
    BodyReader { rx, at: Default::default(), idle: None }
}

impl BodyReader {
    /// A read that gets no byte for `d` fails (`TimedOut`), so a client
    /// that stalls mid-upload doesn't hold a blocking thread for good.
    /// Dropping the reader then closes the request. On the wall clock,
    /// also under a test's virtual one. Unset: a read waits as long as the
    /// connection lives.
    pub fn idle(mut self, d: std::time::Duration) -> Self {
        self.idle = Some(d);
        self
    }

    /// The next chunk (`None`: the body's end), waited for at most the
    /// idle deadline.
    fn next(&mut self) -> std::io::Result<Option<axum::body::Bytes>> {
        let Some(idle) = self.idle else { return self.rx.blocking_recv().transpose() };
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::sync::Arc::new(Unpark(std::thread::current())).into();
        let mut cx = std::task::Context::from_waker(&waker);
        let until = std::time::Instant::now() + idle;
        loop {
            if let std::task::Poll::Ready(c) = self.rx.poll_recv(&mut cx) {
                return c.transpose();
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                let why = format!("the body stalled: no byte for {}", aio_config::config::span_text(idle));
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, why));
            }
            std::thread::park_timeout(left);
        }
    }
}

impl std::io::Read for BodyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.at.is_empty() {
            match self.next()? {
                Some(c) => self.at = c,
                None => return Ok(0),
            }
        }
        let n = buf.len().min(self.at.len());
        buf[..n].copy_from_slice(&self.at.split_to(n));
        Ok(n)
    }
}
