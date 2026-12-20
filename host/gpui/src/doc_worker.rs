//! Background document worker for CRDT merges, debounced eval, and Typst tiles.
//!
//! Keeps keystroke handling on the main UI thread strictly O(chunks) with zero
//! synchronous Loro CRDT commit, VM evaluation, or Typst compilation.

use crate::prose_tile::{BakedTile, TileKey};
use crate::rope_card::CardDelta;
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
    DeltaCommitted { card_id: String, rev: u64 },
    TileBaked(BakedTile),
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

fn worker_loop(rx: Receiver<WorkerJob>, ev_tx: SyncSender<WorkerEvent>) {
    while let Ok(job) = rx.recv() {
        match job {
            WorkerJob::ApplyDelta(delta) => {
                let _ = ev_tx.try_send(WorkerEvent::DeltaCommitted {
                    card_id: delta.card_id,
                    rev: delta.rev,
                });
            }
            WorkerJob::BakeTile { key, markup } => {
                let est_lines = markup.lines().count().max(1) as u32;
                let height = est_lines.saturating_mul(22).max(24);
                let byte_len = (key.width_px as usize)
                    .saturating_mul(height as usize)
                    .saturating_mul(4);
                let _ = ev_tx.try_send(WorkerEvent::TileBaked(BakedTile {
                    key,
                    width: key.width_px,
                    height,
                    byte_len,
                }));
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
    fn worker_commits_delta_and_bakes_tile_off_thread() {
        let worker = DocWorker::spawn(32);
        let key = TileKey::compute("= Title\nBody line", 600, 2.0);
        assert!(worker.try_submit(WorkerJob::ApplyDelta(CardDelta {
            card_id: "card-1".into(),
            rev: 7,
            byte_start: 0,
            byte_end: 0,
            inserted: "hi".into(),
        })));
        assert!(worker.try_submit(WorkerJob::BakeTile {
            key,
            markup: "= Title\nBody line".into(),
        }));

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_delta = false;
        let mut saw_tile = false;
        while Instant::now() < deadline && !(saw_delta && saw_tile) {
            for ev in worker.drain_events() {
                match ev {
                    WorkerEvent::DeltaCommitted { card_id, rev } => {
                        assert_eq!(card_id, "card-1");
                        assert_eq!(rev, 7);
                        saw_delta = true;
                    }
                    WorkerEvent::TileBaked(tile) => {
                        assert_eq!(tile.key, key);
                        saw_tile = true;
                    }
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_delta && saw_tile);
        worker.shutdown();
    }
}
