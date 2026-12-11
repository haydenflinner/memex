//! Deletion a person asks for: a page's names when its admin deletes
//! the page, and a whole account (`delaccount`, protocol v9).
//!
//! A page delete is the roster's own `delete{}` op, signed by an admin.
//! The keeper drops the page's sealed log (`drop_log`) and, from v9,
//! every published name that points at the page. The roster stays,
//! ending in that op: it is the signed record every member's client
//! checks, and it stops an old op or name record from bringing the
//! page back. It holds members and sealed key wraps, never content.
//!
//! An account delete removes what only that person made: the pages and
//! groups nobody else is named in, their names, handles, waiting notes,
//! channel objects, blobs and blob accounting. It follows the operator
//! purge's rule (`purge_plan`): the keeper never deletes a record that
//! another person's roster or page log needs to replay. So when other
//! people's pages name the person (a friend, a shared page, an edit in
//! someone else's page), the person roster stays. Those pages check the
//! person's signed edits against its device keys. Their edits inside
//! other people's pages stay for the same reason, and so do ledger
//! rows. The person id goes into `gone_persons`, so no device, keycard
//! or replayed record can act for it again.
//!
//! Deleted rows are gone, not marked: `secure_delete` (set at open)
//! overwrites their bytes, and a WAL checkpoint after each delete puts
//! the overwritten pages into the main file. The keeper never runs a
//! full `VACUUM`: it rewrites the whole file and needs as much free
//! disk again. Freed pages are reused by later writes instead.

use super::*;
use serde_json::{json, Value};

/// The tables this module keeps. Called from `World::open`.
pub(crate) fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "-- The highest seq of each deleted name, by a hash of the name,
         -- so an older record of it can't replay. Never served.
         CREATE TABLE IF NOT EXISTS name_floors (
             person  TEXT NOT NULL,
             nhash   TEXT NOT NULL,
             seq     INTEGER NOT NULL,
             PRIMARY KEY (person, nhash)
         ) WITHOUT ROWID;
         -- Persons who deleted their own account. Their links, records
         -- and roster ops are refused from then on.
         CREATE TABLE IF NOT EXISTS gone_persons (
             person  TEXT PRIMARY KEY,
             at      INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )
}

/// The key a deleted name's floor is kept under.
fn name_hash(name: &str) -> String {
    blake3::hash(name.as_bytes()).to_hex().to_string()
}

impl World {
    pub(crate) fn load_gone(&mut self) -> std::io::Result<()> {
        let mut st = self.db.prepare("SELECT person FROM gone_persons").map_err(to_io)?;
        let gone: Vec<String> = st
            .query_map([], |r| r.get(0))
            .map_err(to_io)?
            .filter_map(|r| r.ok())
            .collect();
        drop(st);
        self.gone = gone.into_iter().collect();
        Ok(())
    }

    /// Did `person` delete their account on this host?
    pub fn is_gone(&self, person: &str) -> bool {
        !self.gone.is_empty() && self.gone.contains(person)
    }

    /// Does this link belong to a person who deleted their account?
    pub(crate) fn gone_link(&self, remote_id: &str) -> bool {
        !self.gone.is_empty()
            && self
                .peers
                .get(remote_id)
                .and_then(|p| p.person.as_deref())
                .is_some_and(|p| self.gone.contains(p))
    }

    /// Delete one name record and keep its seq as a floor.
    pub(crate) fn drop_name(&mut self, person: &str, name: &str) {
        let key = (person.to_string(), name.to_string());
        let Some(rec) = self.names.remove(&key) else {
            return;
        };
        let _ = self.db.execute(
            "INSERT INTO name_floors (person, nhash, seq) VALUES (?1, ?2, ?3)
             ON CONFLICT (person, nhash) DO UPDATE SET seq = MAX(seq, excluded.seq)",
            rusqlite::params![person, name_hash(name), rec.seq as i64],
        );
        let _ = self.db.execute(
            "DELETE FROM names WHERE person = ?1 AND name = ?2",
            rusqlite::params![person, name],
        );
    }

    /// The floor under a deleted name: an unheld record at or under it
    /// is an old one replayed.
    pub(crate) fn name_floor(&self, person: &str, name: &str) -> Option<u64> {
        self.db
            .query_row(
                "SELECT seq FROM name_floors WHERE person = ?1 AND nhash = ?2",
                rusqlite::params![person, name_hash(name)],
                |r| r.get::<_, i64>(0),
            )
            .ok()
            .map(|s| s.max(0) as u64)
    }

    /// A page's roster took `delete{}`: its log is already dropped. Every
    /// published name that points at it goes too, whoever published it,
    /// because a name for a deleted page only shows its title. Logged
    /// with counts, never names. r[impl page.delete.names]
    pub(crate) fn drop_page_names(&mut self, page: &str) {
        let named: Vec<(String, String)> = self
            .names
            .iter()
            .filter(|(_, n)| n.page == page)
            .map(|(k, _)| k.clone())
            .collect();
        for (p, n) in &named {
            self.drop_name(p, n);
        }
        eprintln!(
            "keeper: page {} deleted: log and {} name(s) dropped",
            short(page),
            named.len()
        );
        self.checkpoint();
    }

    /// Put overwritten pages into the main file and truncate the WAL,
    /// so deleted bytes are not left in either. A busy reader (a backup)
    /// can make this a no-op; the next checkpoint finishes it.
    pub(crate) fn checkpoint(&self) {
        let _ = self
            .db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    /// The groups and pages `p` created that nobody else is named in:
    /// their ops name no other person and no other person's device, no
    /// other person wrote to their log, no roster outside `p`'s own names
    /// them, and they are not open to the public (unless already
    /// deleted). Deleting these breaks nobody's replay.
    pub(crate) fn solo_rosters(&self, p: &str) -> Vec<String> {
        let mine: HashSet<String> = self.created_by(p).into_iter().collect();
        let foreign_person = |t: &str| -> bool {
            (t != p && self.rosters.get(t).is_some_and(|r| r.kind == Kind::Person))
                || self.devices.get(t).is_some_and(|q| q != p)
        };
        // Every id the rosters outside `p`'s own name.
        let mut named_outside: HashSet<String> = HashSet::new();
        for ro in self.rosters.values() {
            if ro.id == p || mine.contains(&ro.id) {
                continue;
            }
            for op in ro.ops() {
                if let Ok(j) = serde_json::to_string(op) {
                    named_outside.extend(hex64_runs(&j).map(str::to_string));
                }
            }
        }
        let mut out = Vec::new();
        for id in &mine {
            let Some(ro) = self.rosters.get(id) else { continue };
            if named_outside.contains(id) {
                continue;
            }
            if !ro.deleted && ro.access_now() != roster::Access::None {
                continue;
            }
            let names_other = ro.ops().iter().any(|op| {
                serde_json::to_string(op).is_ok_and(|j| hex64_runs(&j).any(|t| foreign_person(t)))
            });
            if names_other {
                continue;
            }
            let other_writer = self
                .db
                .query_row(
                    "SELECT 1 FROM sealed_log WHERE key = ?1 AND writer != ?2 LIMIT 1",
                    rusqlite::params![id, p],
                    |_| Ok(()),
                )
                .is_ok();
            if other_writer {
                continue;
            }
            out.push(id.clone());
        }
        out.sort();
        out
    }

    /// A `delaccount`: the link's person deletes their account. `person`
    /// must name that person, so a stray frame deletes nothing. Refused
    /// for the host's own person and for a paid account (its Stripe
    /// subscription must end first). r[impl account.delete]
    pub(crate) fn on_delaccount(&mut self, remote_id: &str, person: &str, tag: String) -> Vec<Out> {
        let answer = |ok: bool, why: Option<&str>, detail: Value| {
            vec![to_peer(
                remote_id,
                Frame::DelAccountOk {
                    tag: tag.clone(),
                    ok,
                    why: why.map(str::to_string),
                    detail,
                },
            )]
        };
        let Some(p) = self.peers.get(remote_id).and_then(|x| x.person.clone()) else {
            return answer(false, Some("no person"), json!({}));
        };
        if p != person {
            return answer(false, Some("wrong person"), json!({}));
        }
        if p == self.person {
            return answer(false, Some("the host's own person"), json!({}));
        }
        if self.paid.contains(&p) {
            return answer(false, Some("paid"), json!({}));
        }
        // r[impl account.delete.replay]
        let plan = self.purge_plan(std::slice::from_ref(&p));
        let blocker = plan.get(&p).cloned().flatten();
        let rosters: Vec<String> = if blocker.is_none() {
            self.created_by(&p).into_iter().chain(std::iter::once(p.clone())).collect()
        } else {
            self.solo_rosters(&p)
        };
        // The pages left standing: created by them, still live, and
        // named by someone else (shared with co-admins, or not deleted
        // from a device yet).
        let left: Vec<String> = self
            .created_by(&p)
            .into_iter()
            .filter(|id| !rosters.contains(id))
            .collect();
        let live_left = left
            .iter()
            .filter(|id| self.rosters.get(*id).is_some_and(|r| !r.deleted))
            .count();
        // Deleted pages that stay as signed tombstones keep no log.
        for id in &left {
            if self.rosters.get(id).is_some_and(|r| r.deleted) && self.logs.contains_key(id) {
                self.drop_log(id);
            }
        }
        let links: Vec<String> = self
            .peers
            .iter()
            .filter(|(_, x)| x.person.as_deref() == Some(p.as_str()))
            .map(|(id, _)| id.clone())
            .collect();
        let mut detail = self.erase_core(&p, &rosters);
        let ledger: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM ledger WHERE pfrom = ?1 OR pto = ?1",
                [&p],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if let Some(o) = detail.as_object_mut() {
            // A count, not the handle text: the log keeps no content.
            let handles = o.get("handles").and_then(Value::as_array).map_or(0, Vec::len);
            o.insert("handles".into(), json!(handles));
            o.insert("person_kept".into(), json!(blocker.is_some()));
            o.insert("pages_left".into(), json!(live_left));
            o.insert("tombstones".into(), json!(left.len() - live_left));
            o.insert("ledger_rows".into(), json!(ledger));
        }
        if self.gone.insert(p.clone()) {
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO gone_persons (person, at) VALUES (?1, ?2)",
                rusqlite::params![p, now_ms()],
            );
        }
        // Every link of theirs stops here: no sub, watch, tune or inbox,
        // and each later frame on it is refused (`gone_link`).
        for id in &links {
            if let Some(peer) = self.peers.get_mut(id) {
                peer.person = Some(p.clone());
                peer.subs.clear();
                peer.sub_order.clear();
                peer.watches.clear();
                peer.tunes.clear();
                peer.inbox = false;
            }
        }
        // r[impl account.delete.log]
        self.log_action("self", "delete-account", &p, "", &detail);
        eprintln!("keeper: person {} deleted their account: {detail}", short(&p));
        self.checkpoint();
        let why = blocker.map(|_| "linked");
        answer(true, why, detail)
    }
}

/// The first 8 characters of an id, for a log line.
fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}
