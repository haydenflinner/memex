//! The return path: agent replies come back into Nina.
//!
//! A capture reaches its coordinator as Orca mail sent from the router's
//! own terminal. The coordinator answers with the ordinary
//! `orca orchestration reply --id <msg>`, and Orca delivers that answer to
//! the router's mailbox with `thread_id` set to the capture's message id.
//! This module is the router's second job:
//!
//! 1. Read the router mailbox (`inbox` for crash recovery, a consuming
//!    `check` to mark mail handled, `check --peek --wait` to sleep until
//!    the next arrival).
//! 2. Save each message as `~/.nina/quick-replies/<msg>.json` before any
//!    other effect. The file name is the dedupe key, so a replayed check
//!    or a second inbox read cannot ingest a reply twice.
//! 3. Insert the reply into the Nina page `quick-replies` with
//!    `insert_once` keyed by the Orca message id, link it to the capture
//!    card it answers, and rename the file to `<msg>.done`.
//! 4. When a capture's local receipt has every stage observed, write the
//!    completed table onto the capture card as the `stages` property.
//!    The mail froze its stage snapshot before the send finished; Nina is
//!    where the completed table becomes readable.
//!
//! The panel reads `quick-replies` from Nina and never from these files.
//! The files exist only so that an Orca read and a Nina write are not one
//! step that a crash can split.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, process::Command};

/// The Nina page that holds the replies.
pub const PAGE: &str = "quick-replies";

pub fn directory() -> Result<PathBuf, String> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
        .filter(|home| home.is_absolute()).map(|home| home.join(".nina/quick-replies"))
        .ok_or_else(|| "An absolute HOME is required for the reply inbox".into())
}

/// The loopback port of the quick thin that writes the reply cards.
pub fn thin_port() -> u16 {
    std::env::var("NINA_QUICK_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4464)
}

/// The capture a reply answers, found through the capture's Orca receipt.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct CaptureRef {
    pub key: String,
    pub page: String,
    pub card: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Reply {
    pub id: String,
    pub from: String,
    pub run: Option<String>,
    pub subject: String,
    pub body: String,
    pub thread: Option<String>,
    /// Orca's `created_at`, whole seconds.
    pub sent_ms: Option<u128>,
    /// The router saved this file.
    pub received_ms: u128,
    pub capture: Option<CaptureRef>,
    /// The capture's stage table as the router knew it at intake.
    pub capture_stages: Option<crate::timing::Stages>,
    pub nina_card: Option<String>,
    /// Thin returned the reply card's insert receipt.
    pub nina_acknowledged_ms: Option<u128>,
    /// The retry key of the mirror mail, saved before the first send.
    pub mirror_request: Option<String>,
    /// Orca's id for the mirror mail once it is stored.
    pub mirror_message: Option<String>,
}

/// Seconds-resolution RFC 3339 UTC (`2026-12-05T01:51:43Z`) to Unix ms.
pub fn parse_utc(text: &str) -> Option<u128> {
    let text = text.trim().strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let time = time.split('.').next()?;
    let mut t = time.split(':').map(|p| p.parse::<i64>());
    let (hh, mm, ss) = (t.next()?.ok()?, t.next()?.ok()?, t.next().unwrap_or(Ok(0)).ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) { return None; }
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3600 + mm * 60 + ss;
    u128::try_from(secs).ok().map(|s| s * 1000)
}

/// A short name for a mailbox handle: who the user sees in the panel.
pub fn speaker(handle: &str) -> String {
    if handle.starts_with("run:") { "coordinator".into() }
    else if handle.starts_with("dispatch:") { "worker".into() }
    else if handle.starts_with("term_") { "terminal".into() }
    else { handle.chars().take(24).collect() }
}

/// Safe for a file name: Orca ids are `msg_<hex>`.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The messages in one `inbox`/`check` JSON result addressed to `mailbox`.
pub fn mail_rows(result: &Value, mailbox: &str) -> Vec<Value> {
    let rows = result.pointer("/result/messages").or_else(|| result.pointer("/result/delivery/messages"))
        .and_then(Value::as_array).cloned().unwrap_or_default();
    rows.into_iter().filter(|m| {
        m["id"].as_str().is_some_and(valid_id)
            && m["to_handle"].as_str().is_none_or(|to| to == mailbox)
            && m["from_handle"].as_str() != Some(mailbox)
    }).collect()
}

/// The capture whose Orca receipt names `message`.
fn find_capture(outbox: &Path, message: &str) -> Option<(CaptureRef, crate::timing::Stages)> {
    for entry in fs::read_dir(outbox).ok()? {
        let path = entry.ok()?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sent") { continue; }
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(notice) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if notice["message_id"].as_str() != Some(message) { continue; }
        let stages = serde_json::from_value(notice["stages"].clone()).unwrap_or_default();
        return Some((CaptureRef {
            key: notice["key"].as_str()?.into(), page: notice["page"].as_str()?.into(),
            card: notice["card"].as_str()?.into(), message: message.into(),
        }, stages));
    }
    None
}

fn save(path: &Path, value: &impl Serialize) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut file = fs::OpenOptions::new().create(true).truncate(true).write(true)
        .mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec(value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::File::open(parent).and_then(|dir| dir.sync_all()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Save one mail row as a pending reply. Returns false when this message
/// was already ingested.
pub fn ingest(dir: &Path, outbox: &Path, mail: &Value) -> Result<bool, String> {
    use std::os::unix::fs::DirBuilderExt;
    let id = mail["id"].as_str().filter(|id| valid_id(id)).ok_or("mail without a usable id")?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| e.to_string())?;
    let pending = dir.join(format!("{id}.json"));
    if pending.exists() || pending.with_extension("done").exists() { return Ok(false); }
    let thread = mail["thread_id"].as_str().filter(|t| *t != id).map(str::to_string);
    let found = thread.as_deref().and_then(|t| find_capture(outbox, t));
    let reply = Reply {
        id: id.into(),
        from: mail["from_handle"].as_str().unwrap_or("").into(),
        run: mail["run_id"].as_str().map(str::to_string),
        subject: mail["subject"].as_str().unwrap_or("").into(),
        body: mail["body"].as_str().unwrap_or("").into(),
        thread,
        sent_ms: mail["created_at"].as_str().and_then(parse_utc),
        received_ms: crate::timing::now_ms(),
        capture_stages: found.as_ref().map(|(_, s)| s.clone()),
        capture: found.map(|(c, _)| c),
        nina_card: None,
        nina_acknowledged_ms: None,
        mirror_request: None,
        mirror_message: None,
    };
    save(&pending, &reply)?;
    Ok(true)
}

/// The Markdown card text for a reply. The header mirrors a capture's
/// `## capture · <utc>` so one parser reads both pages.
pub fn card_text(reply: &Reply) -> String {
    let at = reply.sent_ms.unwrap_or(reply.received_ms);
    format!("## reply · {} · {}\n\n{}", crate::utc_stamp((at / 1000) as u64), speaker(&reply.from), reply.body.trim())
}

/// Insert every pending reply into Nina. `op` is a thin call.
pub fn deliver(dir: &Path, mut op: impl FnMut(&str, Value) -> Result<Value, String>) -> Result<Vec<Reply>, String> {
    let mut pending = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else { return Ok(Vec::new()) };
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
        let reply: Reply = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|_| format!("invalid reply file {}; preserve it and inspect it locally", path.display()))?;
        pending.push((path, reply));
    }
    pending.sort_by_key(|(_, r)| (r.sent_ms, r.received_ms, r.id.clone()));
    let mut delivered = Vec::new();
    if pending.is_empty() { return Ok(delivered); }
    op("create", json!({"name": PAGE}))?;
    for (path, mut reply) in pending {
        if reply.nina_card.is_none() {
            let receipt = op("insert_once", json!({"page": PAGE, "kind": "md", "text": card_text(&reply),
                "idempotency_key": format!("orca-reply:{}", reply.id)}))?;
            let card = receipt["id"].as_str().ok_or("Nina returned no reply card id")?.to_string();
            reply.nina_card = Some(card);
            reply.nina_acknowledged_ms.get_or_insert_with(crate::timing::now_ms);
            save(&path, &reply)?;
        }
        let card = reply.nina_card.clone().unwrap_or_default();
        let mut props: Vec<(&str, String)> = vec![
            ("source", "orca-reply".into()),
            ("orca-message", reply.id.clone()),
            ("from", reply.from.clone()),
            ("received-ms", reply.received_ms.to_string()),
        ];
        if let Some(run) = &reply.run { props.push(("run", run.clone())); }
        if let Some(at) = reply.sent_ms { props.push(("sent-ms", at.to_string())); }
        if let Some(capture) = &reply.capture {
            props.push(("reply-to-key", capture.key.clone()));
            props.push(("reply-to-page", capture.page.clone()));
            props.push(("reply-to-card", capture.card.clone()));
            props.push(("reply-to-message", capture.message.clone()));
        }
        // Last on purpose: the panel measures a routed reply only once this
        // property is there, so it never records a half-written card.
        if let Some(at) = reply.nina_acknowledged_ms { props.push(("nina-acknowledged-ms", at.to_string())); }
        for (key, value) in props {
            op("prop", json!({"page": PAGE, "card": card, "key": key, "value": value}))?;
        }
        fs::rename(&path, path.with_extension("done")).map_err(|e| e.to_string())?;
        delivered.push(reply);
    }
    Ok(delivered)
}

/// The mirror: one mind, two channels. A reply the panel shows is also
/// mailed to the Run the capture went to, threaded under the capture, so
/// a person reading the Orca conversation sees the same exchange as the
/// panel, and the agent's own chain holds what it told the person here.
/// Only replies linked to a capture are mirrored: a reply to a mirror has
/// no capture, so the two channels cannot echo each other forever. The
/// retry key is saved before the first send and reused after a lost
/// answer, as the capture notice does. A failed mirror never holds the
/// reply back from Nina: it runs after delivery, on `.done` files.
/// `NINA_QUICK_MIRROR=0` turns it off.
pub fn mirror(dir: &Path, outbox: &Path, sender: &str,
              mut send: impl FnMut(&[String]) -> Result<String, String>) -> Result<usize, String> {
    if std::env::var("NINA_QUICK_MIRROR").is_ok_and(|v| v == "0") { return Ok(0); }
    let mut sent = 0;
    let Ok(entries) = fs::read_dir(dir) else { return Ok(0) };
    let mut done: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("done")).collect();
    done.sort();
    for path in done {
        let Ok(mut reply) = serde_json::from_slice::<Reply>(&fs::read(&path).unwrap_or_default()) else { continue };
        let Some(capture) = reply.capture.clone() else { continue };
        if reply.mirror_message.is_some() { continue; }
        let notice: Value = serde_json::from_slice(&fs::read(outbox.join(format!("{}.sent", capture.key))).unwrap_or_default())
            .unwrap_or(Value::Null);
        let Some(target) = notice["target"].as_str().and_then(crate::orca_route::target) else { continue };
        let asked: String = notice["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
        if reply.mirror_request.is_none() {
            reply.mirror_request = Some(uuid::Uuid::now_v7().to_string());
            save(&path, &reply)?;
        }
        let body = format!(
            "Mirror: this reply is in the user's Nina Quick panel. No answer needed; a reply to this message opens a new panel thread.\n\
             Capture key: {}\nThey wrote: {asked}\n\nReply {} from {}:\n\n{}",
            capture.key, reply.id, speaker(&reply.from), reply.body.trim());
        let payload = json!({"source": "nina-quick", "kind": "reply-mirror", "capture_key": capture.key,
            "capture_message": capture.message, "reply_message": reply.id, "nina_card": reply.nina_card});
        let args: Vec<String> = ["orchestration", "send", "--from", sender, "--to", &target,
            "--type", "status", "--subject", "Nina Quick: your reply, as the user sees it",
            "--thread-id", &capture.message, "--retry-request", reply.mirror_request.as_deref().unwrap_or(""),
            "--body", &body, "--payload", &payload.to_string(), "--json"].iter().map(|s| s.to_string()).collect();
        reply.mirror_message = Some(send(&args)?);
        save(&path, &reply)?;
        sent += 1;
    }
    Ok(sent)
}

fn send_mail(args: &[String]) -> Result<String, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let v = orca(&refs)?;
    v.pointer("/result/messageId").or_else(|| v.pointer("/result/message/id")).and_then(Value::as_str)
        .map(str::to_string).ok_or_else(|| "Orca stored no identifiable mirror message".into())
}

/// True when every stage of the capture table is observed.
pub fn complete(stages: &crate::timing::Stages) -> bool {
    stages.rows().iter().all(|(_, at)| at.is_some())
}

/// Write each completed capture table onto its capture card, once. The
/// marker file lives here, not in the outbox, so this thread never writes a
/// file the router's send loop also writes.
pub fn complete_captures(dir: &Path, outbox: &Path, mut op: impl FnMut(&str, Value) -> Result<Value, String>) -> Result<usize, String> {
    let mut written = 0;
    let Ok(entries) = fs::read_dir(outbox) else { return Ok(0) };
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sent") { continue; }
        let Some(key) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let marker = dir.join(format!("{key}.stages"));
        if marker.exists() { continue; }
        let Ok(notice) = serde_json::from_slice::<Value>(&fs::read(&path).unwrap_or_default()) else { continue };
        let Ok(stages) = serde_json::from_value::<crate::timing::Stages>(notice["stages"].clone()) else { continue };
        if !complete(&stages) { continue; }
        let (Some(page), Some(card)) = (notice["page"].as_str(), notice["card"].as_str()) else { continue };
        let mut table = serde_json::to_value(&stages).map_err(|e| e.to_string())?;
        if let Some(obj) = table.as_object_mut() { obj.remove("spans"); }
        op("prop", json!({"page": page, "card": card, "key": "stages", "value": table.to_string()}))?;
        if let Some(message) = notice["message_id"].as_str() {
            op("prop", json!({"page": page, "card": card, "key": "orca-message", "value": message}))?;
        }
        save(&marker, &json!({"key": key, "written_ms": crate::timing::now_ms()}))?;
        written += 1;
    }
    Ok(written)
}

fn orca(args: &[&str]) -> Result<Value, String> {
    let output = Command::new(crate::orca_route::cli_executable()).args(args)
        .stdin(std::process::Stdio::null()).output().map_err(|e| format!("Orca CLI could not start: {e}"))?;
    let value: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| format!("Orca {} returned no JSON", args.get(1).unwrap_or(&"")))?;
    if !output.status.success() || value["ok"].as_bool() == Some(false) {
        let code = value.pointer("/error/code").and_then(Value::as_str).unwrap_or("failed");
        return Err(format!("Orca {} {code}", args.get(1).unwrap_or(&"")));
    }
    Ok(value)
}

/// Post a macOS notification for a reply. `NINA_QUICK_NOTIFY=0` turns it off.
fn notify(reply: &Reply) {
    if std::env::var("NINA_QUICK_NOTIFY").is_ok_and(|v| v == "0") { return; }
    let body: String = reply.body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
    let subtitle = format!("reply from {}", speaker(&reply.from));
    // argv carries the text, so quotes in a reply stay data.
    let _ = Command::new("osascript").args(["-e", "on run argv", "-e",
        "display notification (item 1 of argv) with title \"Nina Quick\" subtitle (item 2 of argv)", "-e", "end run"])
        .arg(body).arg(subtitle).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()).spawn();
}

/// One pass: read the mailbox, save new mail, deliver pending replies to
/// Nina, and write completed capture tables. Returns the delivered replies.
pub fn pass(mailbox: &str, dir: &Path, outbox: &Path, recover: bool) -> Result<Vec<Reply>, String> {
    if recover {
        let rows = orca(&["orchestration", "inbox", "--terminal", mailbox, "--limit", "50", "--full", "--json"])?;
        for mail in mail_rows(&rows, mailbox) { ingest(dir, outbox, &mail)?; }
    }
    // A consuming check marks the batch handled so the peek-wait below
    // sleeps until new mail. A lost response loses nothing: the next
    // recovery pass reads the same rows from the inbox.
    for _ in 0..8 {
        let rows = orca(&["orchestration", "check", "--terminal", mailbox, "--full", "--json"])?;
        let mail = mail_rows(&rows, mailbox);
        if mail.is_empty() { break; }
        for row in mail { ingest(dir, outbox, &row)?; }
    }
    let Some(thin) = crate::bridge::Thin::attach(thin_port()) else {
        return Err(format!("no Nina thin answers on 127.0.0.1:{}; replies stay queued", thin_port()));
    };
    let delivered = deliver(dir, |op, args| thin.op(op, args))?;
    for reply in &delivered { notify(reply); }
    complete_captures(dir, outbox, |op, args| thin.op(op, args))?;
    // After delivery and on its own: an Orca outage delays the mirror,
    // never the panel.
    if let Err(error) = mirror(dir, outbox, mailbox, send_mail) { eprintln!("reply mirror: {error}"); }
    Ok(delivered)
}

/// Run the reply intake on its own thread beside the send loop.
pub fn spawn_intake(mailbox: String) {
    std::thread::spawn(move || {
        let (Ok(dir), Ok(outbox)) = (directory(), crate::orca_route::directory()) else {
            eprintln!("reply intake: HOME is not usable");
            return;
        };
        let mut last_recover: Option<std::time::Instant> = None;
        loop {
            let recover = last_recover.is_none_or(|at| at.elapsed() > std::time::Duration::from_secs(300));
            match pass(&mailbox, &dir, &outbox, recover) {
                Ok(delivered) => {
                    if recover { last_recover = Some(std::time::Instant::now()); }
                    for reply in delivered {
                        eprintln!("reply {} from {} -> Nina {}#{}", reply.id, speaker(&reply.from), PAGE,
                            reply.nina_card.as_deref().unwrap_or("?"));
                    }
                }
                Err(error) => {
                    eprintln!("reply intake: {error}");
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                }
            }
            // Sleep until new mail arrives. Keepalive lines go to stderr.
            let _ = Command::new(crate::orca_route::cli_executable())
                .args(["orchestration", "check", "--terminal", &mailbox, "--peek", "--wait", "--timeout-ms", "60000", "--json"])
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null()).status();
        }
    });
}

/// The panel's first visible frame of a reply, kept beside the router's
/// file for `timings`. The router never writes this suffix.
pub fn record_visible(message: &str, at: u128) {
    let Ok(dir) = directory() else { return };
    if !valid_id(message) { return; }
    let path = dir.join(format!("{message}.visible"));
    if !path.exists() { let _ = save(&path, &json!({"visible_ms": at})); }
}

/// Print the reply leg for the latest capture, after `timings`.
pub fn print_for(key: &str) {
    let Ok(dir) = directory() else { return };
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let mut replies: Vec<Reply> = entries.filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("done"))
        .filter_map(|p| serde_json::from_slice::<Reply>(&fs::read(p).ok()?).ok())
        .filter(|r| r.capture.as_ref().is_some_and(|c| c.key == key)).collect();
    replies.sort_by_key(|r| r.received_ms);
    for reply in replies {
        println!("reply {} from {}", reply.id, speaker(&reply.from));
        println!("  reply-sent (Orca, whole s): {:?}", reply.sent_ms);
        println!("  reply-received: {}", reply.received_ms);
        println!("  reply-nina-acknowledged: {:?}", reply.nina_acknowledged_ms);
        let visible = fs::read(dir.join(format!("{}.visible", reply.id))).ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["visible_ms"].as_u64());
        println!("  reply-visible-render: {visible:?}");
        if let (Some(at), Some(stages)) = (visible, reply.capture_stages.as_ref()) {
            if let Some(enter) = stages.enter_pressed_ms {
                println!("  enter-to-reply-visible: {:?} ms", u128::from(at).checked_sub(enter));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quick-reply-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn orca_timestamps_parse_to_unix_ms() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2026-12-05T01:51:43Z"), Some(1_796_435_503_000));
        assert_eq!(parse_utc("2026-12-05 01:51:43"), None);
        // utc_stamp is the inverse at minute resolution.
        assert_eq!(crate::utc_stamp(1_796_435_503), "2026-12-05 01:51 UTC");
    }

    #[test]
    fn mailbox_rows_skip_our_own_mail_and_other_mailboxes() {
        let rows = json!({"ok": true, "result": {"messages": [
            {"id": "msg_a", "from_handle": "run:r1", "to_handle": "term_me"},
            {"id": "msg_b", "from_handle": "term_me", "to_handle": "run:r1"},
            {"id": "msg_c", "from_handle": "run:r1", "to_handle": "term_other"},
            {"id": "../evil", "from_handle": "run:r1", "to_handle": "term_me"},
        ]}});
        let ids: Vec<_> = mail_rows(&rows, "term_me").iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["msg_a"]);
    }

    #[test]
    fn a_reply_links_to_its_capture_and_lands_in_nina_once() {
        let (dir, outbox) = (temp("in"), temp("out"));
        let key = uuid::Uuid::now_v7().to_string();
        fs::write(outbox.join(format!("{key}.sent")), json!({"key": key, "page": "quick-notes", "card": "cap1",
            "message_id": "msg_cap", "stages": {"enter_pressed_ms": 10}}).to_string()).unwrap();
        let mail = json!({"id": "msg_r1", "from_handle": "run:run_x", "to_handle": "term_me", "run_id": "run_x",
            "subject": "Re: Nina Quick capture", "body": "on it **now**", "thread_id": "msg_cap",
            "created_at": "2026-12-05T01:51:43Z"});
        assert!(ingest(&dir, &outbox, &mail).unwrap());
        assert!(!ingest(&dir, &outbox, &mail).unwrap(), "a replayed row is not a second reply");
        let mut calls = Vec::new();
        let delivered = deliver(&dir, |op, args| {
            calls.push((op.to_string(), args.clone()));
            Ok(json!({"id": "card_r1"}))
        }).unwrap();
        assert_eq!(delivered.len(), 1);
        let reply = &delivered[0];
        assert_eq!(reply.capture.as_ref().unwrap().card, "cap1");
        assert_eq!(reply.capture_stages.as_ref().unwrap().enter_pressed_ms, Some(10));
        let insert = calls.iter().find(|(op, _)| op == "insert_once").unwrap();
        assert_eq!(insert.1["idempotency_key"], "orca-reply:msg_r1");
        assert!(insert.1["text"].as_str().unwrap().starts_with("## reply · 2026-12-05 01:51 UTC · coordinator\n\non it **now**"));
        assert!(calls.iter().any(|(op, a)| op == "prop" && a["key"] == "reply-to-card" && a["value"] == "cap1"));
        assert_eq!(calls.last().unwrap().1["key"], "nina-acknowledged-ms", "the settle marker is written last");
        assert!(dir.join("msg_r1.done").exists() && !dir.join("msg_r1.json").exists());
        // After delivery, the same mail is still recognised as ingested.
        assert!(!ingest(&dir, &outbox, &mail).unwrap());
        assert!(deliver(&dir, |_, _| panic!("nothing pending")).unwrap().is_empty());
        let _ = (fs::remove_dir_all(dir), fs::remove_dir_all(outbox));
    }

    #[test]
    fn an_insert_receipt_survives_a_failed_property_write() {
        let (dir, outbox) = (temp("in2"), temp("out2"));
        let mail = json!({"id": "msg_r2", "from_handle": "dispatch:d1", "to_handle": "term_me", "body": "hi"});
        ingest(&dir, &outbox, &mail).unwrap();
        let mut inserts = 0;
        let failed = deliver(&dir, |op, _| {
            if op == "insert_once" { inserts += 1; return Ok(json!({"id": "card_r2"})); }
            if op == "prop" { return Err("thin went away".into()); }
            Ok(Value::Null)
        });
        assert!(failed.is_err());
        let saved: Reply = serde_json::from_slice(&fs::read(dir.join("msg_r2.json")).unwrap()).unwrap();
        assert_eq!(saved.nina_card.as_deref(), Some("card_r2"));
        let delivered = deliver(&dir, |op, _| {
            assert_ne!(op, "insert_once", "the saved receipt prevents a second insert");
            Ok(Value::Null)
        }).unwrap();
        assert_eq!((inserts, delivered.len()), (1, 1));
        let _ = (fs::remove_dir_all(dir), fs::remove_dir_all(outbox));
    }

    #[test]
    fn a_capture_reply_is_mirrored_to_its_run_once_and_a_reply_to_a_mirror_is_not() {
        let (dir, outbox) = (temp("in4"), temp("out4"));
        let key = uuid::Uuid::now_v7().to_string();
        fs::write(outbox.join(format!("{key}.sent")), json!({"key": key, "page": "quick-notes", "card": "cap1",
            "message_id": "msg_cap", "target": "run:run_x", "text": "can you hear me?"}).to_string()).unwrap();
        ingest(&dir, &outbox, &json!({"id": "msg_r1", "from_handle": "run:run_x", "to_handle": "term_me",
            "body": "yes, loud and clear", "thread_id": "msg_cap"})).unwrap();
        // a reply to a mirror message: no capture, so never mirrored again
        ingest(&dir, &outbox, &json!({"id": "msg_r2", "from_handle": "run:run_x", "to_handle": "term_me",
            "body": "re: mirror", "thread_id": "msg_mirror"})).unwrap();
        deliver(&dir, |_, _| Ok(json!({"id": "card"}))).unwrap();
        // The first send loses its answer; the retry reuses the saved key.
        let mut keys = Vec::new();
        let lost = mirror(&dir, &outbox, "term_me", |args| {
            keys.push(args[args.iter().position(|a| a == "--retry-request").unwrap() + 1].clone());
            Err("lost".into())
        });
        assert!(lost.is_err());
        let mut sent = Vec::new();
        assert_eq!(mirror(&dir, &outbox, "term_me", |args| { sent.push(args.to_vec()); Ok("msg_m1".into()) }).unwrap(), 1);
        let args = &sent[0];
        let at = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
        assert_eq!(at("--retry-request"), keys[0], "the retry reuses the first key");
        assert_eq!((at("--to").as_str(), at("--thread-id").as_str()), ("run:run_x", "msg_cap"));
        assert!(at("--body").contains("yes, loud and clear") && at("--body").contains("can you hear me?"));
        assert_eq!(mirror(&dir, &outbox, "term_me", |_| panic!("mirrored once")).unwrap(), 0);
        let _ = (fs::remove_dir_all(dir), fs::remove_dir_all(outbox));
    }

    #[test]
    fn only_complete_tables_are_written_to_the_capture_card_once() {
        let (dir, outbox) = (temp("in3"), temp("out3"));
        let full = json!({"typing_started_ms": 1, "enter_pressed_ms": 2, "journal_written_ms": 3,
            "nina_insert_acknowledged_ms": 4, "outbox_written_ms": 5, "router_pickup_ms": 6,
            "orca_send_acknowledged_ms": 7, "preview_requested_ms": 8, "user_visible_render_ms": 9});
        let mut partial = full.clone();
        partial["user_visible_render_ms"] = Value::Null;
        let (a, b) = (uuid::Uuid::now_v7().to_string(), uuid::Uuid::now_v7().to_string());
        fs::write(outbox.join(format!("{a}.sent")), json!({"key": a, "page": "p", "card": "ca", "message_id": "m1", "stages": full}).to_string()).unwrap();
        fs::write(outbox.join(format!("{b}.sent")), json!({"key": b, "page": "p", "card": "cb", "message_id": "m2", "stages": partial}).to_string()).unwrap();
        let mut cards = Vec::new();
        assert_eq!(complete_captures(&dir, &outbox, |_, args| { cards.push(args["card"].as_str().unwrap().to_string()); Ok(Value::Null) }).unwrap(), 1);
        assert!(cards.iter().all(|c| c == "ca"));
        assert_eq!(complete_captures(&dir, &outbox, |_, _| panic!("written once")).unwrap(), 0);
        let _ = (fs::remove_dir_all(dir), fs::remove_dir_all(outbox));
    }
}
