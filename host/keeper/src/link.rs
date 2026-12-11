//! One link's outbound queue (K-5): encoded frames, bounded by bytes.
//! A client that stops reading can't grow keeper memory. The push that
//! would cross `LINK_QUEUE_CAP` fails, the caller kills the writer, and
//! every later push is swallowed while the link tears down.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};

/// Unsent bytes one link may hold before the keeper drops it. Sized
/// over the largest legitimate burst: a split `pages` + `names` on `hi`
/// plus one paced sealed chunk (`BULK_LOW_WATER` + `FRAME_BUDGET`).
pub const LINK_QUEUE_CAP: usize = 64 << 20;

/// The sender half: encoded frames (each `encode_bounded`, so never
/// over the transport ceiling), the unsent-byte tally the cap and the
/// world's pacing read, and the kill switch for an overflow.
#[derive(Clone)]
pub struct LinkTx {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    /// Bytes queued and not yet written (frame + 4-byte prefix). The
    /// writer subtracts after each write.
    pub queued: Arc<AtomicUsize>,
    /// Notified once at the first overflow, the writer exits on it.
    pub kill: Arc<Notify>,
    /// Set at the first overflow, later frames drop silently while the
    /// writer dies and the serve loop tears the link down (which is
    /// what runs `on_leave`, so the slot stays until then).
    dead: Arc<AtomicBool>,
}

impl LinkTx {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Vec<u8>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                tx,
                queued: Arc::new(AtomicUsize::new(0)),
                kill: Arc::new(Notify::new()),
                dead: Arc::new(AtomicBool::new(false)),
            },
            rx,
        )
    }

    /// Queue an encoded frame. `false` = this push would cross
    /// `LINK_QUEUE_CAP`: nothing was queued, the link is marked dead and
    /// its writer is told to stop (`kill`). A dead link swallows frames
    /// and returns `true`, so the overflow is reported once.
    pub fn push(&self, body: Vec<u8>) -> bool {
        if self.dead.load(Ordering::Relaxed) {
            return true;
        }
        let n = body.len() + 4;
        if self.queued.load(Ordering::Relaxed) + n > LINK_QUEUE_CAP {
            self.dead.store(true, Ordering::Relaxed);
            self.kill.notify_one();
            return false;
        }
        self.queued.fetch_add(n, Ordering::Relaxed);
        if self.tx.send(body).is_err() {
            self.queued.fetch_sub(n, Ordering::Relaxed);
        }
        true
    }

    /// The writer wrote (or gave up on) a body of `len` bytes.
    pub fn wrote(queued: &AtomicUsize, len: usize) {
        queued.fetch_sub(len + 4, Ordering::Relaxed);
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link nobody reads fills to the cap, the crossing push fails
    /// and kills the writer, and nothing after it grows the queue.
    #[tokio::test]
    async fn slow_link_drops_at_the_queue_cap() {
        let (tx, rx) = LinkTx::new();
        let frame = vec![b'x'; 1 << 20];
        let mut pushed = 0usize;
        let crossed = loop {
            if !tx.push(frame.clone()) {
                break true;
            }
            pushed += 1;
            assert!(
                pushed <= LINK_QUEUE_CAP / (1 << 20),
                "never crossed the cap"
            );
        };
        assert!(crossed && tx.is_dead());
        let q = tx.queued.load(Ordering::Relaxed);
        assert!(q <= LINK_QUEUE_CAP, "queued {q} over the cap");
        assert_eq!(pushed, LINK_QUEUE_CAP / ((1 << 20) + 4));
        // Swallowed from here on, the queue stays where it was.
        assert!(tx.push(frame.clone()));
        assert_eq!(tx.queued.load(Ordering::Relaxed), q);
        // The writer's kill switch is armed (a stored permit).
        tokio::time::timeout(std::time::Duration::from_millis(100), tx.kill.notified())
            .await
            .expect("kill notified");
        drop(rx);
    }

    /// A reading link drains: the tally follows the writer.
    #[test]
    fn drained_bytes_leave_the_tally() {
        let (tx, mut rx) = LinkTx::new();
        assert!(tx.push(vec![0; 100]));
        assert_eq!(tx.queued.load(Ordering::Relaxed), 104);
        let b = rx.try_recv().unwrap();
        LinkTx::wrote(&tx.queued, b.len());
        assert_eq!(tx.queued.load(Ordering::Relaxed), 0);
    }
}
