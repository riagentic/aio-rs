//! A page and its view joined by frames (the Android host's: the page's
//! side is a port in the activity). Dropped, it ends both: a page that
//! takes its place never hears the old view.
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use tokio::io::DuplexStream;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

pub struct Link {
    tx: UnboundedSender<bytes::Bytes>,
    /// Held while a frame is handed to the page: an end waits for it.
    live: Arc<Mutex<bool>>,
    tasks: [tokio::task::AbortHandle; 2],
}

impl Link {
    /// Each frame the view writes to the other end of `view` goes to `page`.
    pub fn new(rt: &tokio::runtime::Handle, view: DuplexStream, page: impl Fn(&[u8]) + Send + 'static) -> Link {
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let (mut sink, mut frames) = StreamExt::split::<bytes::Bytes>(Framed::new(view, codec));
        let (tx, mut rx) = unbounded_channel::<bytes::Bytes>();
        let live = Arc::new(Mutex::new(true));
        let on = live.clone();
        let out = rt.spawn(async move {
            while let Some(Ok(f)) = frames.next().await {
                // Ended while this ran: an abort waits for its next pause.
                let on = on.lock().unwrap_or_else(|e| e.into_inner());
                if !*on {
                    break;
                }
                page(&f);
            }
        });
        let back = rt.spawn(async move {
            while let Some(m) = rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        });
        Link { tx, live, tasks: [out.abort_handle(), back.abort_handle()] }
    }

    /// A frame from the page.
    pub fn to_view(&self, frame: bytes::Bytes) {
        _ = self.tx.send(frame);
    }
}

/// Both halves of the stream go, so the view reads its end and stops.
impl Drop for Link {
    fn drop(&mut self) {
        *self.live.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.tasks.iter().for_each(|t| t.abort());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn a_page_that_takes_anothers_place_hears_only_its_own_view_and_the_old_one_ends() {
        let (heard, mut page) = unbounded_channel::<String>();
        let connect = || {
            let (view, ours) = tokio::io::duplex(1 << 16);
            let heard = heard.clone();
            let link = Link::new(&tokio::runtime::Handle::current(), ours, move |f| {
                _ = heard.send(String::from_utf8_lossy(f).into_owned());
            });
            (Framed::new(view, LengthDelimitedCodec::new()), link)
        };
        let soon = Duration::from_secs(10);
        let (mut old, link) = connect();
        old.send(bytes::Bytes::from("first")).await.unwrap();
        assert_eq!(tokio::time::timeout(soon, page.recv()).await.unwrap().unwrap(), "first");
        link.to_view(bytes::Bytes::from("tap"));
        assert_eq!(&tokio::time::timeout(soon, old.next()).await.unwrap().unwrap().unwrap()[..], b"tap");

        let (mut new, second) = connect();
        drop(link);
        assert!(tokio::time::timeout(soon, old.next()).await.unwrap().is_none(), "the old view reads its end");
        _ = old.send(bytes::Bytes::from("stale")).await;
        new.send(bytes::Bytes::from("second")).await.unwrap();
        assert_eq!(tokio::time::timeout(soon, page.recv()).await.unwrap().unwrap(), "second", "nothing of the old");
        drop(second);
    }
}
