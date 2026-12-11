//! Operator moderation: host-wide bans, takedowns of names, pages and
//! blobs, and the action log behind them (`docs/operator.md`).
//!
//! The keeper is blind, so a takedown can't rewrite what a person
//! signed. It withholds instead: the keeper keeps the record or the
//! bytes, stops serving them, and refuses the author's next attempt to
//! put them back. That state lives in `bans` and `takedowns`, which the
//! keeper checks on every serve and every write, so a takedown holds
//! across syncs and restarts. Hand edits of the data rows did not: the
//! author's next sync pushed them back.
//!
//! Every action appends one row to `mod_log` (who, what, when, why).
//! A ban and a takedown are reversible. A purge deletes bytes and is
//! not: the author may put them again only after the takedown is
//! lifted.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Per-account refusal counters the operator reads (`hits`). Bounded:
/// past this many accounts, new ones are not counted until a restart.
const MAX_HIT_ACCOUNTS: usize = 65_536;

/// What a takedown removes from serving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TdKind {
    /// A published name, keyed `<person>/<name>`.
    Name,
    /// A page's sealed log, keyed by the page id.
    Page,
    /// A blob, keyed by its id.
    Blob,
}

impl TdKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TdKind::Name => "name",
            TdKind::Page => "page",
            TdKind::Blob => "blob",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "name" => Some(TdKind::Name),
            "page" => Some(TdKind::Page),
            "blob" => Some(TdKind::Blob),
            _ => None,
        }
    }
}

/// The moderation tables. Called from `World::open`.
pub(crate) fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "-- Every operator action, append-only. `detail` is JSON.
         CREATE TABLE IF NOT EXISTS mod_log (
             id      INTEGER PRIMARY KEY AUTOINCREMENT,
             at      INTEGER NOT NULL,
             by      TEXT NOT NULL,
             action  TEXT NOT NULL,
             target  TEXT NOT NULL,
             why     TEXT NOT NULL,
             detail  TEXT NOT NULL DEFAULT '{}'
         );
         -- Persons banned host-wide, while the row stands.
         CREATE TABLE IF NOT EXISTS bans (
             person  TEXT PRIMARY KEY,
             at      INTEGER NOT NULL,
             by      TEXT NOT NULL,
             why     TEXT NOT NULL
         ) WITHOUT ROWID;
         -- Names, pages and blobs withheld from serving.
         CREATE TABLE IF NOT EXISTS takedowns (
             kind    TEXT NOT NULL,
             key     TEXT NOT NULL,
             at      INTEGER NOT NULL,
             by      TEXT NOT NULL,
             why     TEXT NOT NULL,
             PRIMARY KEY (kind, key)
         ) WITHOUT ROWID;",
    )
}

impl World {
    /// Bans and takedowns back into memory at open.
    pub(crate) fn load_moderation(&mut self) -> std::io::Result<()> {
        let mut st = self.db.prepare("SELECT person FROM bans").map_err(to_io)?;
        let bans: Vec<String> = st
            .query_map([], |r| r.get(0))
            .map_err(to_io)?
            .filter_map(|r| r.ok())
            .collect();
        drop(st);
        self.bans = bans.into_iter().collect();
        let mut st = self.db.prepare("SELECT kind, key FROM takedowns").map_err(to_io)?;
        let tds: Vec<(String, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(to_io)?
            .filter_map(|r| r.ok())
            .collect();
        drop(st);
        self.takedowns = tds
            .into_iter()
            .filter_map(|(k, key)| TdKind::parse(&k).map(|k| (k, key)))
            .collect();
        Ok(())
    }

    /// Is `person` banned host-wide?
    pub fn is_banned(&self, person: &str) -> bool {
        self.bans.contains(person)
    }

    /// Does this link belong to a banned person? Its frames are refused.
    pub(crate) fn banned_link(&self, remote_id: &str) -> bool {
        !self.bans.is_empty()
            && self
                .peers
                .get(remote_id)
                .and_then(|p| p.person.as_deref())
                .is_some_and(|p| self.bans.contains(p))
    }

    pub(crate) fn taken_down(&self, kind: TdKind, key: &str) -> bool {
        !self.takedowns.is_empty() && self.takedowns.contains(&(kind, key.to_string()))
    }

    /// Is `page`'s log withheld? Taken down, or created by a banned
    /// person. A withheld page reads as one nobody may read.
    /// r[impl keeper.takedown.page]
    pub(crate) fn withheld_page(&self, page: &str) -> bool {
        self.taken_down(TdKind::Page, page)
            || (!self.bans.is_empty()
                && self
                    .logs
                    .get(page)
                    .is_some_and(|l| self.bans.contains(&l.owner)))
    }

    /// Is this handle record withheld from `lookup`? A banned person's
    /// held handle answers as neither a record nor free. A released
    /// record is never hidden: a new claim must climb past its seq.
    /// r[impl keeper.ban]
    pub(crate) fn handle_hidden(&self, h: &Handle) -> bool {
        !h.released && self.bans.contains(&h.person)
    }

    /// Is this name record withheld from `getnames`? Its person is
    /// banned, the name is taken down, or it binds a withheld page.
    /// r[impl keeper.takedown.name]
    pub(crate) fn name_hidden(&self, n: &Name) -> bool {
        self.bans.contains(&n.person)
            || self.taken_down(TdKind::Name, &format!("{}/{}", n.person, n.name))
            || (!n.page.is_empty() && self.withheld_page(&n.page))
    }

    /// Is this blob withheld? Taken down, or put by a banned person (the
    /// putter is a person, or a bare device before it was one).
    /// r[impl keeper.takedown.blob]
    pub(crate) fn blob_withheld(&self, hash: &str, putter: &str) -> bool {
        self.taken_down(TdKind::Blob, hash)
            || (!self.bans.is_empty()
                && (self.bans.contains(putter)
                    || self
                        .devices
                        .get(putter)
                        .is_some_and(|p| self.bans.contains(p))))
    }

    /// Count one refusal against the link's account, for `admin person`
    /// and `admin stats`. Counts live in memory and start at zero on
    /// each start.
    pub(crate) fn hit(&mut self, remote_id: &str, kind: &str) {
        let acct = self.account_of(remote_id);
        self.hit_key(&acct, kind);
    }

    pub(crate) fn hit_key(&mut self, key: &str, kind: &str) {
        if !self.hits.contains_key(key) && self.hits.len() >= MAX_HIT_ACCOUNTS {
            return;
        }
        *self
            .hits
            .entry(key.to_string())
            .or_default()
            .entry(kind.to_string())
            .or_default() += 1;
    }

    /// Append one row to the action log. Returns its id.
    /// r[impl keeper.modlog]
    pub(crate) fn log_action(&self, by: &str, action: &str, target: &str, why: &str, detail: &Value) -> i64 {
        match self.db.execute(
            "INSERT INTO mod_log (at, by, action, target, why, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![now_ms(), by, action, target, why, detail.to_string()],
        ) {
            Ok(_) => self.db.last_insert_rowid(),
            Err(e) => {
                eprintln!("keeper: mod_log {action} {target}: {e}");
                0
            }
        }
    }

    /// Ban `person` host-wide: their links' frames are refused, their
    /// names, handles and the pages they created are withheld, their
    /// blobs are not served, and a genesis or device add for that
    /// person id is refused. Reversible with `unban`.
    /// r[impl keeper.ban] r[impl keeper.ban.withhold]
    pub fn ban(&mut self, person: &str, by: &str, why: &str) -> Result<Value, String> {
        if !is_hex64(person) {
            return Err("not a person id".into());
        }
        if person == self.person {
            return Err("the host's own person can't be banned".into());
        }
        let known = self
            .rosters
            .get(person)
            .is_some_and(|r| r.kind == Kind::Person);
        let fresh = self.bans.insert(person.to_string());
        if fresh {
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO bans (person, at, by, why) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![person, now_ms(), by, why],
            );
        }
        let pages: Vec<String> = self
            .logs
            .iter()
            .filter(|(_, l)| l.owner == person)
            .map(|(p, _)| p.clone())
            .collect();
        let handles: Vec<String> = self
            .handles
            .values()
            .filter(|h| !h.released && h.person == person)
            .map(|h| h.handle.clone())
            .collect();
        let names = self
            .names
            .iter()
            .filter(|((p, _), n)| p == person && !n.page.is_empty())
            .count();
        let detail = json!({
            "known": known,
            "already": !fresh,
            "pages_withheld": pages.len(),
            "names_withheld": names,
            "handles_withheld": handles,
        });
        if fresh {
            self.log_action(by, "ban", person, why, &detail);
        }
        self.enforce();
        Ok(detail)
    }

    /// Lift a ban. What it withheld serves again; nothing was deleted.
    pub fn unban(&mut self, person: &str, by: &str, why: &str) -> Result<Value, String> {
        if !self.bans.remove(person) {
            return Err("not banned".into());
        }
        let _ = self
            .db
            .execute("DELETE FROM bans WHERE person = ?1", [person]);
        let detail = json!({});
        self.log_action(by, "unban", person, why, &detail);
        Ok(detail)
    }

    /// Take down a name, a page's log or a blob. The keeper keeps the
    /// data and stops serving it; the author's put of it is refused
    /// until `restore`. With `purge`, a page's frames or a blob's bytes
    /// are deleted too (not reversible).
    pub fn takedown(&mut self, kind: TdKind, key: &str, by: &str, why: &str, purge: bool) -> Result<Value, String> {
        let mut detail = match kind {
            TdKind::Name => {
                let (person, name) = key.split_once('/').ok_or("a name is <person>/<name>")?;
                if !is_hex64(person) || names::canon_name(name).as_deref() != Some(name) {
                    return Err("a name is <person id>/<canonical name>".into());
                }
                if purge {
                    return Err("a name has no bytes to purge; take down its page".into());
                }
                let rec = self.names.get(&(person.to_string(), name.to_string()));
                json!({ "published": rec.is_some_and(|n| !n.page.is_empty()),
                        "page": rec.map(|n| n.page.clone()) })
            }
            TdKind::Page => {
                if !is_hex64(key) {
                    return Err("not a page id".into());
                }
                let log = self.logs.get(key);
                json!({ "known": log.is_some(),
                        "frames": log.map_or(0, |l| l.count),
                        "bytes": log.map_or(0, |l| l.bytes),
                        "owner": log.map(|l| l.owner.clone()) })
            }
            TdKind::Blob => {
                if !is_blob_id(key) {
                    return Err("not a blob id".into());
                }
                let row: Option<(i64, String)> = self
                    .db
                    .query_row(
                        "SELECT LENGTH(bytes), putter FROM vfs_blobs WHERE hash = ?1",
                        [key],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .ok();
                json!({ "known": row.is_some(),
                        "bytes": row.as_ref().map_or(0, |r| r.0),
                        "putter": row.map(|r| r.1) })
            }
        };
        let fresh = self.takedowns.insert((kind, key.to_string()));
        if fresh {
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO takedowns (kind, key, at, by, why) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![kind.as_str(), key, now_ms(), by, why],
            );
            self.log_action(by, &format!("takedown-{}", kind.as_str()), key, why, &detail);
        }
        detail["already"] = json!(!fresh);
        if purge {
            let freed = match kind {
                TdKind::Page => self.purge_page_log(key),
                TdKind::Blob => self.purge_blob(key),
                TdKind::Name => 0,
            };
            detail["purged_bytes"] = json!(freed);
            self.log_action(by, &format!("purge-{}", kind.as_str()), key, why, &json!({ "bytes": freed }));
        }
        self.enforce();
        Ok(detail)
    }

    /// Lift a takedown. A purge stays done: the author may put the bytes
    /// again now.
    pub fn restore(&mut self, kind: TdKind, key: &str, by: &str, why: &str) -> Result<Value, String> {
        if !self.takedowns.remove(&(kind, key.to_string())) {
            return Err("not taken down".into());
        }
        let _ = self.db.execute(
            "DELETE FROM takedowns WHERE kind = ?1 AND key = ?2",
            rusqlite::params![kind.as_str(), key],
        );
        let detail = json!({});
        self.log_action(by, &format!("restore-{}", kind.as_str()), key, why, &detail);
        Ok(detail)
    }

    /// Delete a page's frames and give it a fresh, empty log. The page's
    /// roster stays. Returns the bytes freed.
    pub(crate) fn purge_page_log(&mut self, page: &str) -> u64 {
        let Some(log) = self.logs.get(page) else {
            return 0;
        };
        let (owner, bytes) = (log.owner.clone(), log.bytes);
        self.drop_log(page);
        self.open_log(page, &owner);
        for p in self.peers.values_mut() {
            if let Some(s) = p.subs.get_mut(page) {
                s.at = 0;
                s.answer = true;
            }
        }
        bytes
    }

    /// Delete one blob's row and credit its putter. Returns the bytes
    /// freed.
    pub(crate) fn purge_blob(&mut self, hash: &str) -> u64 {
        let row: Option<(i64, String)> = self
            .db
            .query_row(
                "SELECT LENGTH(bytes), putter FROM vfs_blobs WHERE hash = ?1",
                [hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let Some((len, putter)) = row else {
            return 0;
        };
        if self
            .db
            .execute("DELETE FROM vfs_blobs WHERE hash = ?1", [hash])
            .unwrap_or(0)
            != 1
        {
            return 0;
        }
        let len = len.max(0) as u64;
        self.vfs_unbank(&putter, len);
        self.release_blob(&putter, len);
        len
    }

    /// Free a held handle, logged. `seize` is the HTTP listener's form.
    pub fn seize_by(&mut self, handle: &str, by: &str, why: &str) -> Option<String> {
        let h = names::canon_handle(handle)?;
        let cur = self.handles.get(&h).filter(|c| !c.released)?.clone();
        let person = cur.person.clone();
        self.put_handle(Handle {
            released: true,
            device: String::new(),
            sig: String::new(),
            ..cur
        });
        self.log_action(by, "seize", &h, why, &json!({ "holder": person }));
        Some(h)
    }

    /// Bring live links in line with the bans and takedowns: a banned
    /// person's links lose every sub, watch, tune and the inbox, and a
    /// sub to a withheld page ends. Their next `sub` hears `read`.
    pub(crate) fn enforce(&mut self) {
        for p in self.peers.values_mut() {
            if p.person.as_ref().is_some_and(|x| self.bans.contains(x)) {
                p.subs.clear();
                p.sub_order.clear();
                p.watches.clear();
                p.tunes.clear();
                p.inbox = false;
            }
        }
        let lost: Vec<(String, String)> = self
            .peers
            .iter()
            .flat_map(|(id, p)| p.subs.keys().map(move |k| (id.clone(), k.clone())))
            .filter(|(_, page)| self.withheld_page(page))
            .collect();
        for (id, page) in lost {
            if let Some(p) = self.peers.get_mut(&id) {
                p.subs.remove(&page);
                p.sub_order.retain(|x| *x != page);
            }
        }
    }
}

/// Each 64-hex run in `s` (an op's JSON): the ids it names.
pub(crate) fn hex64_runs(s: &str) -> impl Iterator<Item = &str> {
    let b = s.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || (b'a'..=b'f').contains(&b[i])) {
                i += 1;
            }
            if i - start == 64 {
                return Some(&s[start..i]);
            }
            if i == start {
                i += 1;
            }
        }
        None
    })
}

impl World {
    /// Which of `cands` can be purged without breaking anyone else's
    /// data, and why not for the rest (`None` = purgeable).
    ///
    /// A person is purgeable when nothing outside their own rosters
    /// (their person roster and the groups and pages they created)
    /// names them, one of their devices or one of their rosters, when
    /// they wrote no frame to someone else's page, sent no jacks, and
    /// hold no paid account. Rosters of other purgeable candidates
    /// don't count, so a script's persons that only name each other
    /// purge together. Anything else would leave another person's
    /// roster unable to replay at the next open, which drops it.
    /// r[impl keeper.purge]
    pub(crate) fn purge_plan(&self, cands: &[String]) -> BTreeMap<String, Option<String>> {
        let cset: HashSet<&str> = cands.iter().map(String::as_str).collect();
        let mut why: BTreeMap<String, Option<String>> = cands.iter().map(|c| (c.clone(), None)).collect();
        // id → the candidate it belongs to.
        let mut own: HashMap<&str, &str> = HashMap::new();
        for c in cands {
            own.insert(c, c);
            if let Some(ro) = self.rosters.get(c) {
                for d in ro.devices() {
                    own.insert(d, c);
                }
            }
        }
        let owner_of = |ro: &Roster| -> String {
            if ro.kind == Kind::Person {
                ro.id.clone()
            } else {
                creator(ro)
            }
        };
        for ro in self.rosters.values().filter(|r| r.kind != Kind::Person) {
            let c = creator(ro);
            if let Some(c) = cset.get(c.as_str()) {
                own.insert(&ro.id, c);
            }
        }
        for c in cands {
            let reason = if *c == self.person {
                Some("the host's own person".to_string())
            } else if !self.rosters.get(c).is_some_and(|r| r.kind == Kind::Person) {
                Some("not a person on this host".to_string())
            } else if self.paid.contains(c) {
                Some("a paid account".to_string())
            } else if self
                .db
                .query_row("SELECT COUNT(*) FROM ledger WHERE pfrom = ?1", [c], |r| r.get::<_, i64>(0))
                .unwrap_or(0)
                > 0
            {
                Some("sent jacks: the ledger replays their signature".to_string())
            } else {
                None
            };
            if reason.is_some() {
                why.insert(c.clone(), reason);
            }
        }
        // candidate → owners of the rosters and logs that name it.
        let mut named_by: HashMap<String, HashSet<String>> = HashMap::new();
        for ro in self.rosters.values() {
            let o = owner_of(ro);
            for op in ro.ops() {
                let Ok(j) = serde_json::to_string(op) else { continue };
                for t in hex64_runs(&j) {
                    if let Some(c) = own.get(t) {
                        if *c != o {
                            named_by.entry(c.to_string()).or_default().insert(o.clone());
                        }
                    }
                }
            }
        }
        if let Ok(mut st) = self.db.prepare("SELECT DISTINCT key, writer FROM sealed_log") {
            let rows: Vec<(String, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map(|it| it.filter_map(|r| r.ok()).collect())
                .unwrap_or_default();
            for (page, writer) in rows {
                if !cset.contains(writer.as_str()) {
                    continue;
                }
                let o = self.logs.get(&page).map(|l| l.owner.clone()).unwrap_or_default();
                if o != writer {
                    named_by.entry(writer).or_default().insert(o);
                }
            }
        }
        // A candidate named by someone who stays (not a candidate, or a
        // candidate that can't be purged) can't be purged either.
        loop {
            let mut changed = false;
            for c in cands {
                if why[c].is_some() {
                    continue;
                }
                let blocker = named_by.get(c).into_iter().flatten().find(|o| {
                    !cset.contains(o.as_str()) || why.get(o.as_str()).is_some_and(Option::is_some)
                });
                if let Some(o) = blocker {
                    let o = if o.is_empty() { "an unknown owner" } else { o.as_str() };
                    why.insert(c.clone(), Some(format!("linked: a roster or page log of {o} names them")));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        why
    }

    /// Delete a person and everything only they made: their person
    /// roster, the groups and pages they created with those pages'
    /// logs, their names, handles, objects, blobs, waiting notes and
    /// blob accounting. The ledger keeps its rows (welcome jacks stay
    /// issued). Bans the person id so the roster can't come back. Run
    /// only on a person `purge_plan` passed.
    pub(crate) fn erase_person(&mut self, p: &str, by: &str, why: &str) -> Value {
        if !self.rosters.contains_key(p) {
            return json!({});
        }
        let owned = self.created_by(p);
        let rosters: Vec<String> = owned.iter().cloned().chain(std::iter::once(p.to_string())).collect();
        let detail = self.erase_core(p, &rosters);
        if self.bans.insert(p.to_string()) {
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO bans (person, at, by, why) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![p, now_ms(), by, format!("purged: {why}")],
            );
        }
        self.log_action(by, "purge-person", p, why, &detail);
        detail
    }

    /// The groups and pages `p` created.
    pub(crate) fn created_by(&self, p: &str) -> Vec<String> {
        self.rosters
            .values()
            .filter(|r| r.kind != Kind::Person && creator(r) == p)
            .map(|r| r.id.clone())
            .collect()
    }

    /// Delete `rosters` (with their logs) and every record only `p`
    /// made: names, handles, waiting notes to them and from their
    /// devices, channel objects, blobs and blob accounting. Returns the
    /// counts, never content. The caller leaves a tombstone (a ban, or
    /// `gone` for a person who deleted their own account) and logs it.
    pub(crate) fn erase_core(&mut self, p: &str, rosters: &[String]) -> Value {
        let devs: Vec<String> = self
            .rosters
            .get(p)
            .map(|ro| ro.devices().cloned().collect())
            .unwrap_or_default();
        let mut sealed = 0u64;
        for id in rosters {
            sealed += self.logs.get(id).map_or(0, |l| l.bytes);
            if self.logs.contains_key(id) {
                self.drop_log(id);
            }
        }
        for id in rosters {
            let _ = self.db.execute("DELETE FROM rosters WHERE id = ?1", [id]);
            self.rosters.remove(id.as_str());
        }
        if !self.rosters.contains_key(p) {
            self.devices.retain(|_, v| v != p);
            self.indexes.retain(|_, v| v != p);
        }
        self.created.remove(p);
        let named: Vec<(String, String)> = self
            .names
            .keys()
            .filter(|(q, _)| q == p)
            .cloned()
            .collect();
        let names = named.len();
        for (q, n) in named {
            self.drop_name(&q, &n);
        }
        let held: Vec<String> = self
            .handles
            .values()
            .filter(|h| h.person == p)
            .map(|h| h.handle.clone())
            .collect();
        for h in &held {
            let _ = self.db.execute("DELETE FROM handles WHERE handle = ?1", [h]);
            if let Some(mut rec) = self.handles.remove(h) {
                rec.released = true;
                self.index_handle(&rec);
            }
        }
        let mut posts = self
            .db
            .execute("DELETE FROM posts WHERE to_person = ?1", [p])
            .unwrap_or(0);
        for d in &devs {
            posts += self
                .db
                .execute("DELETE FROM posts WHERE from_dev = ?1", [d])
                .unwrap_or(0);
        }
        self.posts = PostCount::default();
        let _ = self.load_post_counts();
        let objs = self
            .db
            .execute("DELETE FROM objects WHERE person = ?1", [p])
            .unwrap_or(0);
        let _ = self.db.execute("DELETE FROM obj_chans WHERE person = ?1", [p]);
        self.obj_seqs.retain(|(q, _), _| q != p);
        self.obj_counts.remove(p);
        self.dial_owners.retain(|_, q| q != p);
        let mut blob_bytes = 0u64;
        for acct in std::iter::once(p.to_string()).chain(devs.iter().cloned()) {
            let n: i64 = self
                .db
                .query_row(
                    "SELECT COALESCE(SUM(LENGTH(bytes)), 0) FROM vfs_blobs WHERE putter = ?1",
                    [&acct],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if n > 0 && self.db.execute("DELETE FROM vfs_blobs WHERE putter = ?1", [&acct]).is_ok() {
                self.vfs_unbank(&acct, n as u64);
                self.release_blob(&acct, n as u64);
                blob_bytes += n as u64;
            }
        }
        let _ = self.db.execute("DELETE FROM account_use WHERE pk = ?1", [p]);
        self.usage.remove(p);
        let gone: HashSet<&String> = rosters.iter().collect();
        for peer in self.peers.values_mut() {
            if peer.person.as_deref() == Some(p) {
                peer.person = None;
                peer.subs.clear();
                peer.sub_order.clear();
            }
            peer.subs.retain(|k, _| !gone.contains(k));
            peer.sub_order.retain(|k| !gone.contains(k));
        }
        json!({
            "rosters": rosters.len(),
            "sealed_bytes": sealed,
            "blob_bytes": blob_bytes,
            "names": names,
            "handles": held,
            "posts": posts,
            "objects": objs,
        })
    }
}
