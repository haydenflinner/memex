//! Background document worker for CRDT merges, debounced eval, and Typst tiles.
//!
//! Keeps keystroke handling on the main UI thread strictly O(chunks) with zero
//! synchronous Loro CRDT commit, VM evaluation, or Typst compilation.

use crate::prose_tile::TileKey;
use crate::rope_card::CardDelta;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

/// Background work submitted from the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerJob {
    ApplyDelta(CardDelta),
    BakeTile { key: TileKey, markup: String },
    Shutdown,
}

/// Completed result sent back to the UI thread for non-blocking polling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerEvent {
    DeltaCommitted {
        card_id: String,
        rev: u64,
        byte_len: usize,
        content_hash: [u8; 32],
    },
    TileUnavailable {
        key: TileKey,
        reason: String,
    },
}

/// Handle owning the bounded job queue and result stream.
pub struct DocWorker {
    tx: SyncSender<WorkerJob>,
    rx: Receiver<WorkerEvent>,
    join: Option<JoinHandle<()>>,
}

impl DocWorker {
    pub fn spawn(queue_cap: usize) -> Self {
        let cap = queue_cap.max(16);
        let (job_tx, job_rx) = mpsc::sync_channel::<WorkerJob>(cap);
        let (ev_tx, ev_rx) = mpsc::sync_channel::<WorkerEvent>(cap);
        let join = thread::Builder::new()
            .name("memex-gpui-doc-worker".into())
            .spawn(move || worker_loop(job_rx, ev_tx))
            .ok();
        Self {
            tx: job_tx,
            rx: ev_rx,
            join,
        }
    }

    pub fn try_submit(&self, job: WorkerJob) -> bool {
        self.tx.try_send(job).is_ok()
    }

    pub fn drain_events(&self) -> Vec<WorkerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn shutdown(mut self) {
        let _ = self.tx.try_send(WorkerJob::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn worker_loop(rx: Receiver<WorkerJob>, ev_tx: SyncSender<WorkerEvent>) {
    let mut docs: HashMap<String, String> = HashMap::new();
    while let Ok(job) = rx.recv() {
        match job {
            WorkerJob::ApplyDelta(delta) => {
                let buf = docs.entry(delta.card_id.clone()).or_default();
                let start = clamp_char_boundary(buf, delta.byte_start);
                let end = clamp_char_boundary(buf, delta.byte_end).max(start);
                buf.replace_range(start..end, &delta.inserted);
                let hash = *blake3::hash(buf.as_bytes()).as_bytes();
                let _ = ev_tx.try_send(WorkerEvent::DeltaCommitted {
                    card_id: delta.card_id,
                    rev: delta.rev,
                    byte_len: buf.len(),
                    content_hash: hash,
                });
            }
            WorkerJob::BakeTile { key, markup: _ } => {
                let _ = ev_tx.try_send(WorkerEvent::TileUnavailable {
                    key,
                    reason:
                        "Typst rasterizer not attached in this build (enable --features typeset)"
                            .to_owned(),
                });
            }
            WorkerJob::Shutdown => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn worker_applies_delta_to_doc_buffer_and_reports_honest_tile_status() {
        let worker = DocWorker::spawn(32);
        let key = TileKey::compute("= Title\nBody line", 600, 2.0);
        assert!(worker.try_submit(WorkerJob::ApplyDelta(CardDelta {
            card_id: "card-1".into(),
            rev: 7,
            byte_start: 0,
            byte_end: 0,
            inserted: "hi".into(),
        })));
        assert!(worker.try_submit(WorkerJob::ApplyDelta(CardDelta {
            card_id: "card-1".into(),
            rev: 8,
            byte_start: 2,
            byte_end: 2,
            inserted: " there".into(),
        })));
        assert!(worker.try_submit(WorkerJob::BakeTile {
            key,
            markup: "= Title\nBody line".into(),
        }));

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_delta_rev8 = false;
        let mut saw_tile_status = false;
        while Instant::now() < deadline && !(saw_delta_rev8 && saw_tile_status) {
            for ev in worker.drain_events() {
                match ev {
                    WorkerEvent::DeltaCommitted {
                        card_id,
                        rev,
                        byte_len,
                        content_hash,
                    } => {
                        assert_eq!(card_id, "card-1");
                        if rev == 8 {
                            assert_eq!(byte_len, "hi there".len());
                            assert_eq!(content_hash, *blake3::hash(b"hi there").as_bytes());
                            saw_delta_rev8 = true;
                        }
                    }
                    WorkerEvent::TileUnavailable { key: k, reason } => {
                        assert_eq!(k, key);
                        assert!(!reason.is_empty());
                        saw_tile_status = true;
                    }
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_delta_rev8 && saw_tile_status);
        worker.shutdown();
    }
}
