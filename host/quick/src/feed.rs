//! The conversation the panel shows: captures and agent replies, read from
//! Nina and grouped into threads.
//!
//! Captures live on the capture page (`quick-notes` by default) with a
//! `## capture · <utc>` header. Replies live on `quick-replies` with a
//! `## reply · <utc> · <speaker>` header and a `reply-to-card` property
//! that names the capture they answer. A thread is one capture and the
//! replies to it; replies with no capture form their own thread. Threads
//! are ordered by their newest message, newest first, so a new reply
//! brings its question to the top with it.

use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Capture, Reply, Note }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub page: String,
    pub kind: Kind,
    pub at_ms: Option<u128>,
    pub who: String,
    pub body: String,
    pub reply_to: Option<String>,
    pub attachment: Option<String>,
    /// Reply cards: when the panel first showed it (`visible-ms`). None is unread.
    pub seen_ms: Option<u128>,
    /// Written by the router (`## reply ·` header); its properties land
    /// one by one after the card.
    pub routed: bool,
    /// The card's position in its page: the order the page committed
    /// inserts in. It breaks ties between equal times.
    pub index: u64,
    pub props: HashMap<String, String>,
}

impl Item {
    /// The sort key: time first, then committed page order.
    pub fn order(&self) -> (u128, u64) { (self.at_ms.unwrap_or(0), self.index) }

    /// A routed reply is complete once the router's last property is set.
    pub fn settled(&self) -> bool {
        !self.routed || self.props.contains_key("nina-acknowledged-ms")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Thread {
    pub capture: Option<Item>,
    pub replies: Vec<Item>,
}

impl Thread {
    pub fn last(&self) -> (u128, u64) {
        self.replies.iter().chain(self.capture.iter()).map(Item::order).max().unwrap_or((0, 0))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Feed {
    pub threads: Vec<Thread>,
    /// Every reply, newest first.
    pub replies: Vec<Item>,
}

impl Feed {
    pub fn unread(&self) -> usize { self.replies.iter().filter(|r| r.seen_ms.is_none()).count() }

    pub fn contains_card(&self, id: &str) -> bool {
        self.threads.iter().any(|t| t.capture.as_ref().is_some_and(|c| c.id == id))
    }

    pub fn capture(&self, id: &str) -> Option<&Item> {
        self.threads.iter().filter_map(|t| t.capture.as_ref()).find(|c| c.id == id)
    }
}

/// `2026-12-02 19:55 UTC` to Unix ms.
pub fn parse_stamp(stamp: &str) -> Option<u128> {
    let stamp = stamp.trim().strip_suffix(" UTC")?;
    let (date, time) = stamp.split_once(' ')?;
    crate::reply::parse_utc(&format!("{date}T{time}:00Z"))
}

/// The header fields of a capture or reply card: kind, time, speaker.
fn header(text: &str) -> Option<(Kind, Option<u128>, String)> {
    let first = text.lines().next()?.trim();
    if let Some(rest) = first.strip_prefix("## capture · ") {
        return Some((Kind::Capture, parse_stamp(rest), "you".into()));
    }
    let rest = first.strip_prefix("## reply · ")?;
    let (stamp, who) = match rest.rsplit_once(" · ") {
        Some((stamp, who)) if parse_stamp(stamp).is_some() => (stamp, who.trim().to_string()),
        _ => (rest, "agent".to_string()),
    };
    Some((Kind::Reply, parse_stamp(stamp), who))
}

/// The card body without its header line.
fn body(text: &str) -> String {
    match header(text) {
        Some(_) => text.lines().skip(1).collect::<Vec<_>>().join("\n").trim().to_string(),
        None => text.trim().to_string(),
    }
}

fn props(card: &Value) -> HashMap<String, String> {
    card["props"].as_object().map(|o| o.iter()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect()).unwrap_or_default()
}

/// The items of one page, oldest first. File cards attach to their note.
pub fn items(page: &Value, page_name: &str) -> Vec<Item> {
    let cards = page["cards"].as_array().cloned().unwrap_or_default();
    let mut files: HashMap<String, String> = HashMap::new();
    for card in &cards {
        if card["kind"].as_str() != Some("file") { continue; }
        let props = props(card);
        if let Some(of) = props.get("attachment-of") {
            let name = card["text"].as_str().and_then(|t| t.lines().next()).unwrap_or("file");
            let size = props.get("bytes").and_then(|b| b.parse::<u64>().ok())
                .map(|b| format!(" · {}", crate::attach::display_size(b))).unwrap_or_default();
            files.insert(of.clone(), format!("{}{size}", short_name(name)));
        }
    }
    let mut out: Vec<Item> = cards.iter()
        .filter(|c| matches!(c["kind"].as_str(), Some("md" | "text")) && c["hidden"].as_bool() != Some(true))
        .filter_map(|card| {
            let text = card["text"].as_str()?;
            let id = card["id"].as_str()?.to_string();
            let props = props(card);
            let (kind, at_ms, who) = header(text).unwrap_or((Kind::Note, None, "note".into()));
            Some(Item {
                attachment: files.get(&id).cloned(),
                page: page_name.into(),
                kind,
                // A header has minute resolution. The router's own clock
                // reading is exact, so it wins when the card has one.
                at_ms: props.get("received-ms").and_then(|v| v.parse().ok()).or(at_ms)
                    .or_else(|| props.get("sent-ms").and_then(|v| v.parse().ok())),
                index: card["index"].as_u64().unwrap_or(0),
                who,
                body: body(text),
                reply_to: props.get("reply-to-card").cloned(),
                seen_ms: props.get("visible-ms").and_then(|v| v.parse().ok()),
                routed: text.starts_with("## reply · "),
                props,
                id,
            })
        }).collect();
    // A card whose time cannot be read (a hand-written header, another
    // zone) sits where the page committed it: it takes the time of the card
    // before it, and its index puts it after that card.
    out.sort_by_key(|i| i.index);
    let mut last = 0;
    for item in out.iter_mut() {
        match item.at_ms { Some(at) => last = last.max(at), None => item.at_ms = Some(last) }
    }
    out.sort_by_key(Item::order);
    out
}

/// Exact capture times from the router's receipts: Enter, in ms. A capture
/// with no receipt keeps its header minute and its page order.
pub fn exact_times(items: &mut [Item], outbox: &HashMap<String, (String, crate::timing::Stages)>) {
    for item in items.iter_mut() {
        if let Some(at) = outbox.get(&item.id).and_then(|(_, s)| s.enter_pressed_ms) { item.at_ms = Some(at); }
    }
    items.sort_by_key(Item::order);
}

/// The items of the replies page. A card without a `## reply` header was
/// written by hand (`**the foreman** · 20:56`); it is still a reply, and
/// its bold lead names the speaker.
pub fn reply_items(page: &Value) -> Vec<Item> {
    items(page, crate::reply::PAGE).into_iter().map(|mut item| {
        if item.kind == Kind::Note {
            item.kind = Kind::Reply;
            let first = item.body.lines().next().unwrap_or("").trim().to_string();
            if let Some(name) = first.strip_prefix("**").and_then(|r| r.split_once("**")).map(|(n, _)| n.trim().to_string()) {
                item.who = name;
                item.body = item.body.lines().skip(1).collect::<Vec<_>>().join("\n").trim().to_string();
            } else {
                item.who = "agent".into();
            }
        }
        item
    }).collect()
}

/// Group captures and replies into threads, newest activity first.
pub fn build(captures: Vec<Item>, replies: Vec<Item>) -> Feed {
    let mut threads: Vec<Thread> = captures.into_iter().map(|c| Thread { capture: Some(c), replies: vec![] }).collect();
    let mut index: HashMap<String, usize> = threads.iter().enumerate()
        .filter_map(|(i, t)| t.capture.as_ref().map(|c| (c.id.clone(), i))).collect();
    let mut all = replies;
    all.sort_by_key(Item::order);
    for reply in &all {
        match reply.reply_to.as_ref().and_then(|id| index.get(id)) {
            Some(&i) => threads[i].replies.push(reply.clone()),
            None => {
                index.insert(reply.id.clone(), threads.len());
                threads.push(Thread { capture: None, replies: vec![reply.clone()] });
            }
        }
    }
    threads.sort_by_key(|t| std::cmp::Reverse(t.last()));
    all.reverse();
    Feed { threads, replies: all }
}

pub fn short_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= 36 { return name.into(); }
    let tail: String = chars[chars.len() - 12..].iter().collect();
    format!("{}…{tail}", chars[..20].iter().collect::<String>())
}

/// Markdown emphasis markers are noise in a dense list.
pub fn plain(text: &str) -> String {
    text.replace("**", "").replace("__", "")
}

/// Local wall time: `19:55` today, `Tue 19:55` this week, `Dec 2` before.
pub fn when(at_ms: Option<u128>, now_ms: u128) -> String {
    let Some(at) = at_ms else { return String::new() };
    let tm = |ms: u128| -> Option<libc::tm> {
        let secs = (ms / 1000) as libc::time_t;
        let mut out: libc::tm = unsafe { std::mem::zeroed() };
        (!unsafe { libc::localtime_r(&secs, &mut out) }.is_null()).then_some(out)
    };
    let (Some(t), Some(n)) = (tm(at), tm(now_ms)) else { return String::new() };
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let hm = format!("{:02}:{:02}", t.tm_hour, t.tm_min);
    if t.tm_year == n.tm_year && t.tm_yday == n.tm_yday { return hm; }
    if now_ms.saturating_sub(at) < 6 * 86_400_000 { return format!("{} {hm}", DAYS[t.tm_wday as usize % 7]); }
    format!("{} {}", MONTHS[t.tm_mon as usize % 12], t.tm_mday)
}

/// Capture card id to its capture key and stage table, from the router's
/// local receipts. A capture without an Orca route has no entry.
pub fn outbox_index(dir: &std::path::Path) -> HashMap<String, (String, crate::timing::Stages)> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("sent") { continue; }
        let Ok(notice) = serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap_or_default()) else { continue };
        let (Some(card), Some(key)) = (notice["card"].as_str(), notice["key"].as_str()) else { continue };
        let mut stages: crate::timing::Stages = serde_json::from_value(notice["stages"].clone()).unwrap_or_default();
        if let Ok(v) = std::fs::read(path.with_extension("visible")) {
            if let Ok(seen) = serde_json::from_slice::<crate::timing::Stages>(&v) {
                stages.preview_requested_ms = stages.preview_requested_ms.or(seen.preview_requested_ms);
                stages.user_visible_render_ms = stages.user_visible_render_ms.or(seen.user_visible_render_ms);
            }
        }
        out.insert(card.to_string(), (key.to_string(), stages));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> (Value, Value) {
        let notes = json!({"cards": [
            {"id": "c1", "kind": "md", "text": "## capture · 2026-12-02 19:55 UTC\n\nhello there"},
            {"id": "c2", "kind": "md", "text": "## capture · 2026-12-04 03:49 UTC\n\nhere it is", "props": {"attachments": "f1"}},
            {"id": "f1", "kind": "file", "text": "clip.mp4\nfile video/mp4 blob:x\n", "props": {"attachment-of": "c2", "bytes": "2048"}},
            {"id": "c3", "kind": "md", "text": "## capture · 2026-12-05 01:00 UTC\n\nnewest question"},
        ]});
        let replies = json!({"cards": [
            {"id": "r1", "kind": "md", "text": "## reply · 2026-12-02 20:00 UTC · coordinator\n\nanswer to **hello**",
             "props": {"reply-to-card": "c1", "visible-ms": "5"}},
            {"id": "r2", "kind": "md", "text": "## reply · 2026-12-05 02:00 UTC · worker\n\nlate answer to hello",
             "props": {"reply-to-card": "c1"}},
            {"id": "r3", "kind": "md", "text": "**the foreman** · 20:56\n\nan old hand-written reply"},
        ]});
        (notes, replies)
    }

    #[test]
    fn a_new_reply_brings_its_capture_to_the_top() {
        let (notes, replies) = page();
        let feed = build(items(&notes, "quick-notes"), reply_items(&replies));
        let r3 = feed.replies.iter().find(|r| r.id == "r3").unwrap();
        assert_eq!((r3.who.as_str(), r3.body.as_str()), ("the foreman", "an old hand-written reply"));
        let first = &feed.threads[0];
        assert_eq!(first.capture.as_ref().unwrap().id, "c1");
        assert_eq!(first.replies.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1", "r2"]);
        // The hand-written r3 has no readable time; it sits after r2, where the
        // page committed it, so its thread ranks with c1's, above c3.
        let at = |id: &str| feed.threads.iter().position(|t| t.capture.as_ref().is_some_and(|c| c.id == id)
            || t.replies.iter().any(|r| r.id == id)).unwrap();
        assert!(at("c1") < at("c3") && at("r3") < at("c3"));
        assert_eq!(feed.unread(), 2, "r2 and the header-less r3 have no visible-ms");
        assert_eq!(feed.replies[0].id, "r3", "committed after r2, so newest");
    }

    #[test]
    fn captures_in_the_same_minute_keep_their_committed_order() {
        let notes = json!({"cards": [
            {"id": "a", "kind": "md", "index": 0, "text": "## capture · 2026-12-05 03:48 UTC\n\nfirst"},
            {"id": "b", "kind": "md", "index": 1, "text": "## capture · 2026-12-05 03:48 UTC\n\nsecond"},
            {"id": "c", "kind": "md", "index": 2, "text": "## capture · 2026-12-05 03:48 UTC\n\nthird"},
        ]});
        let feed = build(items(&notes, "quick-notes"), vec![]);
        let order: Vec<_> = feed.threads.iter().map(|t| t.capture.as_ref().unwrap().id.as_str()).collect();
        assert_eq!(order, ["c", "b", "a"], "newest committed first");
        // An exact Enter time from the router outranks the minute header.
        let mut caps = items(&notes, "quick-notes");
        let mut outbox = HashMap::new();
        outbox.insert("a".to_string(), ("k".to_string(), crate::timing::Stages {
            enter_pressed_ms: crate::reply::parse_utc("2026-12-05T03:48:59Z"), ..Default::default() }));
        exact_times(&mut caps, &outbox);
        let feed = build(caps, vec![]);
        assert_eq!(feed.threads[0].capture.as_ref().unwrap().id, "a");
    }

    #[test]
    fn a_card_without_a_readable_time_stays_in_committed_order() {
        let notes = json!({"cards": [
            {"id": "old", "kind": "md", "index": 0, "text": "## capture · 2026-12-05 03:29 UTC\n\nolder"},
            {"id": "rescued", "kind": "text", "index": 1, "text": "## capture · 2026-12-04 22:48 EST (rescued)\n\nit's sick"},
            {"id": "new", "kind": "md", "index": 2, "text": "## capture · 2026-12-05 04:09 UTC\n\nnewer"},
        ]});
        let feed = build(items(&notes, "quick-notes"), vec![]);
        let order: Vec<_> = feed.threads.iter().map(|t| t.capture.as_ref().unwrap().id.as_str()).collect();
        assert_eq!(order, ["new", "rescued", "old"]);
    }

    #[test]
    fn headers_parse_and_files_attach_to_their_note() {
        let (notes, replies) = page();
        let notes = items(&notes, "quick-notes");
        assert_eq!(notes.len(), 3, "the file card is an attachment, not an item");
        assert_eq!(notes[1].attachment.as_deref(), Some("clip.mp4 · 2.0 KB"));
        assert_eq!(notes[0].body, "hello there");
        assert_eq!(notes[0].at_ms, crate::reply::parse_utc("2026-12-02T19:55:00Z"));
        let replies = items(&replies, "quick-replies");
        let r1 = replies.iter().find(|r| r.id == "r1").unwrap();
        assert_eq!((r1.kind, r1.who.as_str(), r1.seen_ms), (Kind::Reply, "coordinator", Some(5)));
        assert_eq!(plain(&r1.body), "answer to hello");
        assert!(r1.routed && !r1.settled(), "a routed reply waits for the router's last property");
        let hand = replies.iter().find(|r| r.id == "r3").unwrap();
        assert!(!hand.routed && hand.settled());
    }

    #[test]
    fn wall_time_reads_short() {
        let now = crate::reply::parse_utc("2026-12-05T12:00:00Z").unwrap();
        assert!(when(Some(now - 60_000), now).contains(':'));
        assert_eq!(when(None, now), "");
        assert!(!when(Some(now - 30 * 86_400_000), now).contains(':'));
    }
}
