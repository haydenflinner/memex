//! Durable capture queue for Nina Quick.
//!
//! Captures typed while the sync client is down must survive a panel or
//! process restart. The queue is one JSON document beside the thin state
//! (`quick-queue.json`), rewritten atomically on every mutation: write a
//! temp file, rename it over the old one. Queues are a few small entries,
//! so a whole-file rewrite stays cheap and keeps exactly one truth — the
//! Nina page is the truth for synced cards; this file is only the truth
//! for captures not yet sent.
//!
//! A malformed journal is never deleted: it is moved aside to
//! `quick-queue.corrupt-<millis>` so the user can still recover text by
//! hand, and the surface starts with an empty queue.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::QueuedCapture;

const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Journal {
    version: u32,
    captures: Vec<QueuedCapture>,
}

/// Load the durable queue. A missing file is a fresh queue; a malformed
/// one is preserved aside and yields an empty queue so the surface still
/// opens honestly rather than looping on a file it cannot read.
pub fn load(path: &Path) -> VecDeque<QueuedCapture> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return VecDeque::new();
    };
    match serde_json::from_str::<Journal>(&text) {
        Ok(journal) => {
            let mut queue: VecDeque<_> = journal.captures.into_iter().collect();
            let mut migrated = false;
            for capture in &mut queue {
                if capture.idempotency_key.is_empty() {
                    capture.idempotency_key = uuid::Uuid::now_v7().to_string();
                    migrated = true;
                }
            }
            if migrated {
                if let Err(e) = save(path, &queue) {
                    crate::logline(&format!("queue-migration-error={e}"));
                }
            }
            queue
        },
        Err(_) => {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let aside = path.with_extension(format!("corrupt-{stamp}"));
            let _ = std::fs::rename(path, &aside);
            VecDeque::new()
        }
    }
}

/// Persist the queue atomically. Returns an error string so the caller can
/// log that durability is degraded rather than pretending it saved.
pub fn save(path: &Path, queue: &VecDeque<QueuedCapture>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let journal = Journal {
        version: FORMAT_VERSION,
        captures: queue.iter().cloned().collect(),
    };
    let text = serde_json::to_string(&journal).map_err(|e| format!("encode queue: {e}"))?;
    let tmp = tmp_path(path);
    std::fs::write(&tmp, format!("{text}\n"))
        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| format!("install {} over {}: {e}", tmp.display(), path.display()))
}

fn tmp_path(path: &Path) -> PathBuf {
    path.with_extension("json.tmp")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::PendingFile;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nina-quick-journal-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn capture(text: &str) -> QueuedCapture {
        QueuedCapture {
            idempotency_key: uuid::Uuid::new_v4().to_string(),
            page: Some("quick-notes".into()),
            orca_target: None,
            stages: crate::timing::Stages::default(),
            text: text.to_string(),
            attachment: None,
            remote_file_trust: false,
        }
    }

    #[test]
    fn queue_round_trips_in_fifo_order_across_restart() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("quick-queue.json");
        // First process lifetime: two captures queue while sync is down.
        let mut first: VecDeque<QueuedCapture> = VecDeque::new();
        first.push_back(capture("older thought"));
        first[0].orca_target = Some("run:pinned".into());
        first.push_back(QueuedCapture {
            idempotency_key: uuid::Uuid::new_v4().to_string(),
            page: Some("quick-notes".into()),
            orca_target: None,
            stages: crate::timing::Stages::default(),
            text: "with a file".into(),
            attachment: Some(PendingFile {
                path: PathBuf::from("/tmp/report.pdf"),
                name: "report.pdf".into(),
                mime: "application/pdf".into(),
                bytes: 42,
            }),
            remote_file_trust: false,
        });
        save(&path, &first).unwrap();
        // Restart: the journal is the only queue source.
        let second = load(&path);
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].idempotency_key, first[0].idempotency_key);
        assert_eq!(second[1].idempotency_key, first[1].idempotency_key);
        assert_eq!(second[0].page.as_deref(), Some("quick-notes"));
        assert_eq!(second[0].orca_target.as_deref(), Some("run:pinned"));
        assert!(second[1].orca_target.is_none());
        let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let attachment = stored["captures"][1]["attachment"].as_object().unwrap();
        assert_eq!(attachment.len(), 4);
        assert!(attachment.contains_key("path"));
        assert!(attachment.contains_key("name"));
        assert!(attachment.contains_key("mime"));
        assert!(attachment.contains_key("bytes"));
        assert_eq!(second[0].text, "older thought");
        assert_eq!(second[1].text, "with a file");
        assert_eq!(
            second[1].attachment.as_ref().map(|f| f.name.as_str()),
            Some("report.pdf")
        );
        // Sending the oldest removes it from the journal, not just memory.
        let mut sent = second;
        sent.pop_front();
        save(&path, &sent).unwrap();
        let third = load(&path);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].text, "with a file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lost_ack_replays_persisted_key_against_reloaded_page_without_duplicate() {
        let dir = temp_dir("lost-ack");
        let path = dir.join("quick-queue.json");
        let queue = VecDeque::from([capture("oldest"), capture("newest")]);
        save(&path, &queue).unwrap();
        let deliver = |page: &mut literate_page::Page, capture: &QueuedCapture| {
            page.add_card_idempotent(&format!("{}:note", capture.idempotency_key), 0.0, 0.0, 520.0, "md", &capture.text).unwrap()
        };
        let mut page = literate_page::Page::empty().unwrap();
        let (first_id, created) = deliver(&mut page, &queue[0]);
        assert!(created);
        let mut page = literate_page::Page::load(&page.snapshot()).unwrap();
        let mut restarted = load(&path);
        assert_eq!(deliver(&mut page, &restarted[0]), (first_id, false));
        assert_eq!(page.cards().len(), 1);
        assert_eq!(page.cards()[0].text, "oldest");
        restarted.pop_front();
        save(&path, &restarted).unwrap();
        let restarted = load(&path);
        assert_eq!(restarted[0].text, "newest");
        assert!(deliver(&mut page, &restarted[0]).1);
        assert_eq!(page.cards().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_lost_ack_retries_the_real_send_with_the_journal_key() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let dir = temp_dir("http-lost-ack");
        let path = dir.join("quick-queue.json");
        save(&path, &VecDeque::from([capture("persisted thought")])).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut page = literate_page::Page::empty().unwrap();
            let mut ids = Vec::new();
            for attempt in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    header.push(byte[0]);
                }
                let header = String::from_utf8(header).unwrap();
                let len: usize = header.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("Content-Length").then(|| value.trim().parse().unwrap())
                }).unwrap();
                let mut body = vec![0; len];
                stream.read_exact(&mut body).unwrap();
                let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let result = if request["op"] == "insert_once" {
                    let a = &request["args"];
                    let (id, _) = page.add_card_idempotent(a["idempotency_key"].as_str().unwrap(), 0.0, 0.0, 520.0, a["kind"].as_str().unwrap(), a["text"].as_str().unwrap()).unwrap();
                    ids.push(id.clone());
                    serde_json::json!({"id": id})
                } else {
                    assert_eq!(request["op"], "readpage");
                    assert_eq!(request["args"]["mode"], "full");
                    serde_json::json!({"cards": page.cards().into_iter().map(|card| serde_json::json!({"id": card.id, "text": card.text})).collect::<Vec<_>>()})
                };
                if attempt == 0 {
                    page = literate_page::Page::load(&page.snapshot()).unwrap();
                    continue;
                }
                let body = serde_json::json!({"ok": true, "result": result}).to_string();
                write!(stream, "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
            }
            assert_eq!(ids.len(), 2);
            assert_eq!(ids[0], ids[1]);
            assert_eq!(page.cards().len(), 1);
        });
        let thin = crate::bridge::Thin::test_client(port);
        let queued = load(&path);
        let c = &queued[0];
        assert!(crate::send_capture(&thin, c.page.as_deref().unwrap(), &c.text, &c.idempotency_key, None, false, &mut crate::timing::Stages::default()).is_err());
        let restarted = load(&path);
        let c = &restarted[0];
        assert!(crate::send_capture(&thin, c.page.as_deref().unwrap(), &c.text, &c.idempotency_key, None, false, &mut crate::timing::Stages::default()).is_ok());
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_and_malformed_keys_migrate_once_without_losing_fifo() {
        let dir = temp_dir("migration");
        let path = dir.join("quick-queue.json");
        let captures: Vec<_> = [None, Some(serde_json::json!(null)), Some(serde_json::json!(42)), Some(serde_json::json!("bad"))]
            .into_iter().enumerate().map(|(i, key)| {
                let mut c = serde_json::json!({"text": i.to_string(), "attachment": null, "remote_file_trust": false});
                if let Some(key) = key { c["idempotency_key"] = key; }
                c
            }).collect();
        std::fs::write(&path, serde_json::json!({"version": 1, "captures": captures}).to_string()).unwrap();
        let migrated = load(&path);
        let restarted = load(&path);
        for (i, (a, b)) in migrated.iter().zip(&restarted).enumerate() {
            assert_eq!(a.text, i.to_string());
            assert_eq!(a.idempotency_key, b.idempotency_key);
            assert!(uuid::Uuid::parse_str(&a.idempotency_key).is_ok());
            assert!(a.page.is_none());
        }
        assert_eq!(migrated.len(), 4);
        let mut keys: Vec<_> = migrated.iter().map(|c| &c.idempotency_key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_empty_journals_start_a_fresh_queue() {
        let dir = temp_dir("missing");
        let path = dir.join("quick-queue.json");
        assert!(load(&path).is_empty());
        std::fs::write(&path, "").unwrap();
        // Empty file is malformed: moved aside, surface still opens.
        assert!(load(&path).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_journal_is_preserved_aside_not_deleted() {
        let dir = temp_dir("corrupt");
        let path = dir.join("quick-queue.json");
        std::fs::write(&path, "this is not json {").unwrap();
        assert!(load(&path).is_empty());
        assert!(!path.exists(), "the corrupt file moved aside");
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(kept.len(), 1, "exactly one preserved file: {kept:?}");
        assert!(
            kept[0].starts_with("quick-queue.corrupt-"),
            "preserved as {kept:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_replaces_atomically_leaving_no_tmp() {
        let dir = temp_dir("atomic");
        let path = dir.join("quick-queue.json");
        let mut queue: VecDeque<QueuedCapture> = VecDeque::new();
        queue.push_back(capture("one"));
        save(&path, &queue).unwrap();
        queue.push_back(capture("two"));
        save(&path, &queue).unwrap();
        assert_eq!(load(&path).len(), 2);
        assert!(!tmp_path(&path).exists(), "no temp file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
