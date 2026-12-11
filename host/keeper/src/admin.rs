//! `keeper admin`: the operator's commands (`docs/operator.md`).
//!
//! One request in, one JSON answer out. The CLI sends the request to a
//! running keeper over `admin.sock` in its state dir, or, with no
//! keeper running, opens the dir itself under the dir lock and runs the
//! same `World::admin`. Either way the keeper's own rules make the
//! change, so memory and disk stay in step.
//!
//! A command that changes state needs `by` (who acts) and `why` (the
//! reason). Each one appends a row to `mod_log`. Reads change nothing.
//! These commands are the whole power an operator's agent gets.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Open reports one sender may have waiting. A report past it is
/// refused, so one person can't bury the queue.
pub const MAX_REPORTS_PER_SENDER: i64 = 20;
/// Open reports in all.
pub const MAX_OPEN_REPORTS: i64 = 10_000;
/// The reason text a report keeps.
const MAX_REPORT_WHY: usize = 500;
/// Rows a listing returns unless `--limit` says otherwise.
const DEFAULT_LIMIT: usize = 50;
/// The most rows a listing returns.
const MAX_LIMIT: usize = 10_000;

fn d_limit() -> usize {
    DEFAULT_LIMIT
}
fn d_until() -> i64 {
    i64::MAX
}
fn d_max() -> usize {
    DEFAULT_BULK
}

/// Persons one bulk command acts on unless `--max` says otherwise.
const DEFAULT_BULK: usize = 1_000;
/// The most persons one bulk command acts on. Run it again for more.
const MAX_BULK: usize = 10_000;
/// Rows a dry run lists.
const PREVIEW: usize = 50;

/// One operator request.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Req {
    /// Who acts, written to `mod_log`. Required to change state.
    #[serde(default)]
    pub by: String,
    /// Why, written to `mod_log`. Required to change state.
    #[serde(default)]
    pub why: String,
    pub cmd: Cmd,
}

/// Which persons a listing or a bulk action covers: those that arrived
/// in `[since, until)` (ms), optionally from one source, with at most
/// `max_pages` rosters, or `idle` (no handle and no published name).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Select {
    #[serde(default)]
    pub since: i64,
    #[serde(default = "d_until")]
    pub until: i64,
    /// A prefix of the arrival source (`relay:`, `ip:203.0.113.`).
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub max_pages: Option<usize>,
    #[serde(default)]
    pub idle: bool,
}

impl Default for Select {
    fn default() -> Self {
        Select {
            since: 0,
            until: i64::MAX,
            source: String::new(),
            max_pages: None,
            idle: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Cmd {
    Stats,
    Signups {
        #[serde(default)]
        sel: Select,
        #[serde(default = "d_limit")]
        limit: usize,
    },
    Person {
        who: String,
    },
    Reports {
        #[serde(default)]
        all: bool,
        #[serde(default = "d_limit")]
        limit: usize,
    },
    ReportClose {
        id: i64,
    },
    Log {
        #[serde(default = "d_limit")]
        limit: usize,
    },
    Ban {
        who: String,
    },
    Unban {
        who: String,
    },
    Takedown {
        kind: TdKind,
        key: String,
        #[serde(default)]
        purge: bool,
    },
    Restore {
        kind: TdKind,
        key: String,
    },
    Seize {
        handle: String,
    },
    /// Delete one person and what only they made. A dry run unless
    /// `yes`.
    Purge {
        who: String,
        #[serde(default)]
        yes: bool,
    },
    /// Ban every person `sel` covers. A dry run unless `yes`.
    BanBulk {
        #[serde(default)]
        sel: Select,
        #[serde(default)]
        yes: bool,
        #[serde(default = "d_max")]
        max: usize,
    },
    /// Purge every purgeable person `sel` covers. A dry run unless
    /// `yes`.
    PurgeBulk {
        #[serde(default)]
        sel: Select,
        #[serde(default)]
        yes: bool,
        #[serde(default = "d_max")]
        max: usize,
    },
}

impl Cmd {
    /// Does this command change state? Those need `by` and `why`.
    pub fn writes(&self) -> bool {
        match self {
            Cmd::Stats | Cmd::Signups { .. } | Cmd::Person { .. } | Cmd::Reports { .. } | Cmd::Log { .. } => false,
            Cmd::Purge { yes, .. } | Cmd::BanBulk { yes, .. } | Cmd::PurgeBulk { yes, .. } => *yes,
            _ => true,
        }
    }
}

/// Who holds what, gathered once per command so a listing of many
/// persons scans each table once.
struct Census {
    handles: HashMap<String, Vec<String>>,
    names: HashMap<String, usize>,
    created: HashMap<String, Vec<String>>,
}

// r[impl keeper.admin]
impl World {
    /// Run one operator request. The answer always has `ok`; a failure
    /// has `error` and changed nothing.
    pub fn admin(&mut self, req: Req) -> Value {
        if req.cmd.writes() && (req.by.trim().is_empty() || req.why.trim().is_empty()) {
            return json!({ "ok": false, "error": "this command changes state: give --by and --why" });
        }
        match self.admin_run(&req) {
            Ok(mut v) => {
                if let Some(o) = v.as_object_mut() {
                    o.insert("ok".into(), json!(true));
                    v
                } else {
                    json!({ "ok": true, "result": v })
                }
            }
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    fn admin_run(&mut self, req: &Req) -> Result<Value, String> {
        let (by, why) = (req.by.trim(), req.why.trim());
        match &req.cmd {
            Cmd::Stats => Ok(self.admin_stats()),
            Cmd::Signups { sel, limit } => Ok(self.admin_signups(sel, *limit)),
            Cmd::Person { who } => {
                let p = self.resolve_person(who)?;
                Ok(self.admin_person(&p))
            }
            Cmd::Reports { all, limit } => self.admin_reports(*all, *limit),
            Cmd::ReportClose { id } => {
                let n = self
                    .db
                    .execute(
                        "UPDATE reports SET closed_at = ?2, closed_by = ?3, closed_why = ?4 \
                         WHERE id = ?1 AND closed_at = 0",
                        rusqlite::params![id, now_ms(), by, why],
                    )
                    .map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("no open report with that id".into());
                }
                self.log_action(by, "report-close", &id.to_string(), why, &json!({}));
                Ok(json!({ "closed": id }))
            }
            Cmd::Log { limit } => self.admin_log(*limit),
            Cmd::Ban { who } => {
                let p = self.resolve_person(who)?;
                let mut v = self.ban(&p, by, why)?;
                v["person"] = json!(p);
                Ok(v)
            }
            Cmd::Unban { who } => {
                let p = self.resolve_person(who)?;
                let mut v = self.unban(&p, by, why)?;
                v["person"] = json!(p);
                Ok(v)
            }
            Cmd::Takedown { kind, key, purge } => {
                let key = self.resolve_key(*kind, key)?;
                let mut v = self.takedown(*kind, &key, by, why, *purge)?;
                v["key"] = json!(key);
                Ok(v)
            }
            Cmd::Restore { kind, key } => {
                let key = self.resolve_key(*kind, key)?;
                let mut v = self.restore(*kind, &key, by, why)?;
                v["key"] = json!(key);
                Ok(v)
            }
            Cmd::Seize { handle } => {
                let holder = names::canon_handle(handle)
                    .and_then(|h| self.handles.get(&h))
                    .map(|h| h.person.clone());
                let h = self
                    .seize_by(handle, by, why)
                    .ok_or("no such held handle")?;
                Ok(json!({ "handle": h, "holder": holder }))
            }
            Cmd::Purge { who, yes } => {
                let p = self.resolve_person(who)?;
                self.admin_purge(vec![p], *yes, 1, by, why)
            }
            Cmd::BanBulk { sel, yes, max } => {
                let ids = self.select_persons(sel);
                self.admin_ban_bulk(ids, *yes, *max, by, why)
            }
            Cmd::PurgeBulk { sel, yes, max } => {
                let ids = self.select_persons(sel);
                self.admin_purge(ids, *yes, *max, by, why)
            }
        }
    }

    /// Ban each person in `ids` (a dry run unless `yes`): the count
    /// first, then at most `max` bans, one log row each.
    /// r[impl keeper.flood.bulk]
    fn admin_ban_bulk(&mut self, ids: Vec<String>, yes: bool, max: usize, by: &str, why: &str) -> Result<Value, String> {
        let todo: Vec<String> = ids.iter().filter(|p| !self.bans.contains(*p)).cloned().collect();
        let c = self.census();
        let preview: Vec<Value> = todo
            .iter()
            .take(PREVIEW)
            .filter_map(|id| self.rosters.get(id))
            .map(|ro| self.person_row(&c, ro))
            .collect();
        if !yes {
            return Ok(json!({ "dry_run": true, "count": ids.len(), "would_ban": todo.len(), "preview": preview }));
        }
        let max = max.clamp(1, MAX_BULK);
        let mut banned = 0;
        for p in todo.iter().take(max) {
            if self.ban(p, by, why).is_ok() {
                banned += 1;
            }
        }
        Ok(json!({ "count": ids.len(), "banned": banned, "left": todo.len() - banned }))
    }

    /// Purge each purgeable person in `ids` (a dry run unless `yes`).
    /// A person something else still names is skipped with the reason.
    /// r[impl keeper.flood.bulk] r[impl keeper.purge]
    fn admin_purge(&mut self, ids: Vec<String>, yes: bool, max: usize, by: &str, why: &str) -> Result<Value, String> {
        let plan = self.purge_plan(&ids);
        let ok: Vec<String> = ids.iter().filter(|p| plan[*p].is_none()).cloned().collect();
        let skipped: Vec<Value> = ids
            .iter()
            .filter_map(|p| plan[p].as_ref().map(|w| json!({ "id": p, "why": w })))
            .collect();
        let n_skipped = skipped.len();
        let skipped: Vec<Value> = skipped.into_iter().take(PREVIEW).collect();
        if !yes {
            let c = self.census();
            let preview: Vec<Value> = ok
                .iter()
                .take(PREVIEW)
                .filter_map(|id| self.rosters.get(id))
                .map(|ro| self.person_row(&c, ro))
                .collect();
            return Ok(json!({
                "dry_run": true, "count": ids.len(), "would_purge": ok.len(),
                "skipped": n_skipped, "skipped_preview": skipped, "preview": preview,
            }));
        }
        let max = max.clamp(1, MAX_BULK);
        let mut freed = (0u64, 0u64);
        let mut purged = 0;
        for p in ok.iter().take(max) {
            let d = self.erase_person(p, by, why);
            freed.0 += d["sealed_bytes"].as_u64().unwrap_or(0);
            freed.1 += d["blob_bytes"].as_u64().unwrap_or(0);
            purged += 1;
        }
        self.enforce();
        Ok(json!({
            "count": ids.len(), "purged": purged, "left": ok.len() - purged,
            "skipped": n_skipped, "skipped_preview": skipped,
            "sealed_bytes": freed.0, "blob_bytes": freed.1,
        }))
    }

    /// A person id from `@handle`, a handle, a person id or one of the
    /// person's device ids. An unknown 64-hex id passes as itself, so
    /// an operator can ban a person before it arrives.
    pub(crate) fn resolve_person(&self, who: &str) -> Result<String, String> {
        let w = who.trim();
        let low = w.to_lowercase();
        if names::is_id(&low) {
            if let Some(p) = self.devices.get(&low) {
                return Ok(p.clone());
            }
            return Ok(low);
        }
        let h = names::canon_handle(w).ok_or("not a person id, device id or handle")?;
        match self.handles.get(&h) {
            Some(rec) if !rec.released => Ok(rec.person.clone()),
            _ => Err(format!("nobody holds @{h}")),
        }
    }

    /// A takedown key in canonical form: a name as `<person>/<name>`
    /// (from `@handle/name` too), a page or blob id in lowercase.
    fn resolve_key(&self, kind: TdKind, key: &str) -> Result<String, String> {
        let key = key.trim();
        match kind {
            TdKind::Name => {
                let (ns, name) = key
                    .trim_start_matches('@')
                    .split_once('/')
                    .ok_or("a name is @handle/name or <person>/<name>")?;
                let person = self.resolve_person(ns)?;
                let name = names::canon_name(name).ok_or("not a page name")?;
                Ok(format!("{person}/{name}"))
            }
            TdKind::Page | TdKind::Blob => Ok(key.to_lowercase()),
        }
    }

    fn census(&self) -> Census {
        let mut handles: HashMap<String, Vec<String>> = HashMap::new();
        for h in self.handles.values().filter(|h| !h.released) {
            handles.entry(h.person.clone()).or_default().push(h.handle.clone());
        }
        let mut names: HashMap<String, usize> = HashMap::new();
        for ((p, _), n) in &self.names {
            if !n.page.is_empty() {
                *names.entry(p.clone()).or_default() += 1;
            }
        }
        let mut created: HashMap<String, Vec<String>> = HashMap::new();
        for ro in self.rosters.values().filter(|r| r.kind != Kind::Person) {
            created.entry(creator(ro)).or_default().push(ro.id.clone());
        }
        Census {
            handles,
            names,
            created,
        }
    }

    /// When a person arrived: the keeper's clock when it saw the genesis
    /// (`arrivals`), else the genesis op's own clock, which the signer
    /// set. The second item says which.
    pub(crate) fn born(&self, ro: &Roster) -> (i64, &'static str) {
        match self.arrivals.get(&ro.id) {
            Some((at, _)) => (*at, "keeper"),
            None => (ro.ops().first().map_or(0, |o| o.at as i64), "signer"),
        }
    }

    /// Blob bytes put by a person: their own account and any bare
    /// device account from before they were one.
    fn blob_bytes_of(&self, ro: &Roster) -> u64 {
        self.vfs_bytes.get(&ro.id).copied().unwrap_or(0)
            + ro
                .devices()
                .filter_map(|d| self.vfs_bytes.get(d))
                .sum::<u64>()
    }

    fn hits_of(&self, ro: &Roster) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        for k in std::iter::once(&ro.id).chain(ro.devices()) {
            for (kind, n) in self.hits.get(k).into_iter().flatten() {
                *out.entry(kind.clone()).or_default() += n;
            }
        }
        out
    }

    fn person_row(&self, c: &Census, ro: &Roster) -> Value {
        let (born, clock) = self.born(ro);
        let devices: Vec<&String> = ro.devices().collect();
        json!({
            "id": ro.id,
            "born": born,
            "clock": clock,
            "source": self.arrivals.get(&ro.id).map(|a| a.1.clone()).unwrap_or_default(),
            "device_names": devices.iter().filter_map(|d| ro.device_name(d)).collect::<Vec<_>>(),
            "devices": devices.len(),
            "handles": c.handles.get(&ro.id).cloned().unwrap_or_default(),
            "names": c.names.get(&ro.id).copied().unwrap_or(0),
            "rosters": c.created.get(&ro.id).map_or(0, Vec::len),
            "sealed_bytes": self.owner_bytes.get(&ro.id).copied().unwrap_or(0),
            "blob_bytes": self.blob_bytes_of(ro),
            "banned": self.bans.contains(&ro.id),
            "hits": self.hits_of(ro),
        })
    }

    /// The person ids `sel` covers, newest first.
    pub(crate) fn select_persons(&self, sel: &Select) -> Vec<String> {
        let c = self.census();
        self.select_with(&c, sel)
    }

    fn select_with(&self, c: &Census, sel: &Select) -> Vec<String> {
        let mut rows: Vec<(i64, String)> = self
            .rosters
            .values()
            .filter(|r| r.kind == Kind::Person && r.id != self.person)
            .filter_map(|r| {
                let (born, _) = self.born(r);
                if born < sel.since || born >= sel.until {
                    return None;
                }
                if !sel.source.is_empty()
                    && !self
                        .arrivals
                        .get(&r.id)
                        .is_some_and(|a| a.1.starts_with(&sel.source))
                {
                    return None;
                }
                if sel
                    .max_pages
                    .is_some_and(|m| c.created.get(&r.id).map_or(0, Vec::len) > m)
                {
                    return None;
                }
                if sel.idle && (c.handles.contains_key(&r.id) || c.names.contains_key(&r.id)) {
                    return None;
                }
                Some((born, r.id.clone()))
            })
            .collect();
        rows.sort_unstable_by(|a, b| b.cmp(a));
        rows.into_iter().map(|(_, id)| id).collect()
    }

    fn admin_signups(&self, sel: &Select, limit: usize) -> Value {
        let c = self.census();
        let ids = self.select_with(&c, sel);
        let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
        for id in &ids {
            let src = self.arrivals.get(id).map(|a| a.1.clone()).unwrap_or_default();
            *by_source
                .entry(if src.is_empty() { "unknown".into() } else { src })
                .or_default() += 1;
        }
        let persons: Vec<Value> = ids
            .iter()
            .take(limit.min(MAX_LIMIT))
            .filter_map(|id| self.rosters.get(id))
            .map(|ro| self.person_row(&c, ro))
            .collect();
        json!({ "count": ids.len(), "by_source": by_source, "persons": persons })
    }

    fn admin_person(&self, person: &str) -> Value {
        let c = self.census();
        let Some(ro) = self.rosters.get(person).filter(|r| r.kind == Kind::Person) else {
            return json!({ "id": person, "known": false, "banned": self.bans.contains(person) });
        };
        let mut v = self.person_row(&c, ro);
        let pages: Vec<Value> = c
            .created
            .get(person)
            .into_iter()
            .flatten()
            .filter_map(|id| self.rosters.get(id))
            .map(|r| {
                let log = self.logs.get(&r.id);
                json!({
                    "id": r.id,
                    "kind": if r.kind == Kind::Group { "group" } else { "page" },
                    "deleted": r.deleted,
                    "public": r.access_now() >= roster::Access::Read,
                    "members": r.members_now().count(),
                    "frames": log.map_or(0, |l| l.count),
                    "bytes": log.map_or(0, |l| l.bytes),
                    "withheld": r.kind == Kind::Page && self.withheld_page(&r.id),
                })
            })
            .collect();
        let names: Vec<Value> = self
            .names
            .range((person.to_string(), String::new())..)
            .take_while(|((p, _), _)| p == person)
            .map(|((_, name), n)| {
                json!({ "name": name, "page": n.page, "seq": n.seq, "hidden": self.name_hidden(n) })
            })
            .collect();
        let count = |sql: &str, arg: &str| -> i64 {
            self.db
                .query_row(sql, [arg], |r| r.get(0))
                .unwrap_or(0)
        };
        let sent: i64 = ro
            .devices()
            .map(|d| count("SELECT COUNT(*) FROM posts WHERE from_dev = ?1", d))
            .sum();
        let ban = self
            .db
            .query_row(
                "SELECT at, by, why FROM bans WHERE person = ?1",
                [person],
                |r| Ok(json!({ "at": r.get::<_, i64>(0)?, "by": r.get::<_, String>(1)?, "why": r.get::<_, String>(2)? })),
            )
            .ok();
        let bal = self.balance(person);
        v["pages"] = json!(pages);
        v["name_list"] = json!(names);
        v["posts_waiting_for_them"] = json!(count("SELECT COUNT(*) FROM posts WHERE to_person = ?1", person));
        v["posts_sent_waiting"] = json!(sent);
        v["reports_about"] = json!(count("SELECT COUNT(*) FROM reports WHERE who = ?1", person));
        v["reports_by"] = json!(count("SELECT COUNT(*) FROM reports WHERE from_person = ?1", person));
        v["jacks"] = json!({ "posted": bal.posted, "held": bal.held });
        v["ban"] = ban.unwrap_or(Value::Null);
        v["known"] = json!(true);
        v
    }

    fn admin_stats(&self) -> Value {
        let mut kinds = [0usize; 3];
        for r in self.rosters.values() {
            kinds[match r.kind {
                Kind::Person => 0,
                Kind::Group => 1,
                Kind::Page => 2,
            }] += 1;
        }
        let one = |sql: &str| -> i64 { self.db.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
        let day_ago = now_ms() - 86_400_000;
        let new_24h = self
            .rosters
            .values()
            .filter(|r| r.kind == Kind::Person && self.born(r).0 >= day_ago)
            .count();
        let mut tds: BTreeMap<&str, usize> = BTreeMap::new();
        for (k, _) in &self.takedowns {
            *tds.entry(k.as_str()).or_default() += 1;
        }
        let mut hit_totals: BTreeMap<String, u64> = BTreeMap::new();
        for m in self.hits.values() {
            for (k, n) in m {
                *hit_totals.entry(k.clone()).or_default() += n;
            }
        }
        let mut top: Vec<(u64, &String)> = self
            .hits
            .iter()
            .map(|(k, m)| (m.values().sum::<u64>(), k))
            .collect();
        top.sort_unstable_by(|a, b| b.cmp(a));
        let top: Vec<Value> = top
            .into_iter()
            .take(10)
            .map(|(n, k)| json!({ "account": k, "hits": n }))
            .collect();
        // The emptiest source buckets first: a flood's source sits on top.
        let mut src: Vec<(&String, &(f64, i64))> = self.new_key_src.iter().collect();
        src.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
        let sources: Vec<Value> = src
            .into_iter()
            .take(10)
            .map(|(k, (t, at))| json!({ "source": k, "tokens": t, "at": at }))
            .collect();
        json!({
            "persons": kinds[0],
            "groups": kinds[1],
            "pages": kinds[2],
            "rosters": self.rosters.len(),
            "rosters_cap": MAX_ROSTERS,
            "persons_24h": new_24h,
            "sealed_bytes": self.sealed_total,
            "sealed_cap": SEALED_GLOBAL_BYTES,
            "sealed_chunk_out_bytes": self.sealed_chunk_out_bytes,
            "blobs": one("SELECT COUNT(*) FROM vfs_blobs"),
            "blob_bytes": self.vfs_total,
            "blob_pool": self.blob_pool,
            "names_published": self.names.values().filter(|n| !n.page.is_empty()).count(),
            "handles_held": self.handles.values().filter(|h| !h.released).count(),
            "posts": one("SELECT COUNT(*) FROM posts"),
            "reports_open": one("SELECT COUNT(*) FROM reports WHERE closed_at = 0"),
            "bans": self.bans.len(),
            "takedowns": tds,
            "links": self.peers.len(),
            "transport": self.transport.json(),
            "new_person_tokens": self.new_keys.0,
            "new_person_sources": sources,
            "hits_since_start": hit_totals,
            "top_hit_accounts": top,
        })
    }

    fn admin_reports(&self, all: bool, limit: usize) -> Result<Value, String> {
        let mut st = self
            .db
            .prepare(
                "SELECT id, at, from_dev, from_person, who, why, sent_at, closed_at, closed_by, closed_why \
                 FROM reports WHERE (?1 OR closed_at = 0) ORDER BY id DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows: Vec<Value> = st
            .query_map(rusqlite::params![all, limit.min(MAX_LIMIT) as i64], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "at": r.get::<_, i64>(1)?,
                    "from_device": r.get::<_, String>(2)?,
                    "from_person": r.get::<_, String>(3)?,
                    "who": r.get::<_, String>(4)?,
                    "why": r.get::<_, String>(5)?,
                    "sent_at": r.get::<_, i64>(6)?,
                    "closed_at": r.get::<_, i64>(7)?,
                    "closed_by": r.get::<_, String>(8)?,
                    "closed_why": r.get::<_, String>(9)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .map(|mut v| {
                let who = v["who"].as_str().unwrap_or_default().to_string();
                v["who_banned"] = json!(self.bans.contains(&who));
                v["who_handles"] = json!(self
                    .handles
                    .values()
                    .filter(|h| !h.released && h.person == who)
                    .map(|h| h.handle.clone())
                    .collect::<Vec<_>>());
                v
            })
            .collect();
        Ok(json!({ "reports": rows }))
    }

    fn admin_log(&self, limit: usize) -> Result<Value, String> {
        let mut st = self
            .db
            .prepare("SELECT id, at, by, action, target, why, detail FROM mod_log ORDER BY id DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows: Vec<Value> = st
            .query_map([limit.min(MAX_LIMIT) as i64], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "at": r.get::<_, i64>(1)?,
                    "by": r.get::<_, String>(2)?,
                    "action": r.get::<_, String>(3)?,
                    "target": r.get::<_, String>(4)?,
                    "why": r.get::<_, String>(5)?,
                    "detail": serde_json::from_str::<Value>(&r.get::<_, String>(6)?).unwrap_or(Value::Null),
                }))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        Ok(json!({ "log": rows }))
    }

    // ── reports ────────────────────────────────────────────────────

    /// Open a note addressed to the host's own person, when it is a
    /// report (`{t: "report", who, why, at}`, `web/src/social.ts`). The
    /// keeper's device is a device of that person, so it holds the box
    /// key. It opens no other person's notes.
    /// r[impl keeper.reports]
    pub(crate) fn open_report(&self, body: &str) -> Option<Value> {
        let ro = self.rosters.get(&self.person)?;
        let dev_slot = roster::device_slot(&self.device.device_id());
        let boxes = roster::secrets_via(ro, &dev_slot, &roster::ed_opener(&self.device))
            .or_else(|_| {
                let kc = keeper_keycard(&self.ident.seed());
                let opener = roster::ed_opener(&kc);
                let got = roster::secrets_via(ro, &roster::keycard_slot(&kc.device_id()), &opener);
                got
            })
            .ok()?;
        let ep = literate_seal::boxkey::wrap_epoch(body).ok()?;
        let s = boxes.get(&ep)?;
        let aad = format!("lit/post/1\0{}", self.person);
        let pt = literate_seal::boxkey::open(&BoxKey::from_secret(ep, *s).x_secret(), body, aad.as_bytes()).ok()?;
        let v: Value = serde_json::from_slice(&pt).ok()?;
        (v["t"] == "report").then_some(v)
    }

    /// Keep a report in the durable queue the operator reads with
    /// `keeper admin reports`. A replay of a tagged post adds nothing.
    pub(crate) fn file_report(&mut self, remote_id: &str, r: &Value, tag: Option<&str>) -> Result<(), &'static str> {
        let tag = tag.unwrap_or("");
        if !tag.is_empty()
            && self
                .db
                .query_row(
                    "SELECT 1 FROM reports WHERE from_dev = ?1 AND tag = ?2",
                    rusqlite::params![remote_id, tag],
                    |_| Ok(()),
                )
                .is_ok()
        {
            return Ok(());
        }
        let from_person = self.devices.get(remote_id).cloned().unwrap_or_default();
        let sender = if from_person.is_empty() { remote_id.to_string() } else { from_person.clone() };
        let open = |sql: &str, arg: &str| -> i64 {
            self.db.query_row(sql, [arg], |r| r.get(0)).unwrap_or(0)
        };
        let mine = open(
            "SELECT COUNT(*) FROM reports WHERE closed_at = 0 AND (from_person = ?1 OR from_dev = ?1)",
            &sender,
        );
        let all: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM reports WHERE closed_at = 0", [], |r| r.get(0))
            .unwrap_or(0);
        if mine >= MAX_REPORTS_PER_SENDER || all >= MAX_OPEN_REPORTS {
            self.hit(remote_id, "reports-full");
            return Err("the report queue is full; try again later");
        }
        let who: String = r["who"].as_str().unwrap_or_default().chars().take(64).collect();
        let why: String = r["why"].as_str().unwrap_or_default().chars().take(MAX_REPORT_WHY).collect();
        let sent = r["at"].as_i64().unwrap_or(0);
        self.db
            .execute(
                "INSERT INTO reports (at, from_dev, from_person, who, why, sent_at, tag) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![now_ms(), remote_id, from_person, who, why, sent, tag],
            )
            .map_err(|_| "full")?;
        Ok(())
    }
}

/// The reports and arrivals tables. Called from `World::open`.
pub(crate) fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "-- Reports to the host's own person, kept until an operator
         -- closes them (the inbox copy expires in 7 days).
         CREATE TABLE IF NOT EXISTS reports (
             id          INTEGER PRIMARY KEY AUTOINCREMENT,
             at          INTEGER NOT NULL,
             from_dev    TEXT NOT NULL,
             from_person TEXT NOT NULL DEFAULT '',
             who         TEXT NOT NULL,
             why         TEXT NOT NULL,
             sent_at     INTEGER NOT NULL DEFAULT 0,
             tag         TEXT NOT NULL DEFAULT '',
             closed_at   INTEGER NOT NULL DEFAULT 0,
             closed_by   TEXT NOT NULL DEFAULT '',
             closed_why  TEXT NOT NULL DEFAULT ''
         );
         CREATE INDEX IF NOT EXISTS reports_open ON reports (closed_at, id);
         CREATE INDEX IF NOT EXISTS reports_from ON reports (from_dev, tag);
         -- When the keeper first saw each person's genesis, and from
         -- which device and source (persons from before this table
         -- fall back to the genesis op's own clock).
         CREATE TABLE IF NOT EXISTS arrivals (
             person  TEXT PRIMARY KEY,
             at      INTEGER NOT NULL,
             device  TEXT NOT NULL,
             source  TEXT NOT NULL DEFAULT ''
         ) WITHOUT ROWID;",
    )
}

// ── the command line ───────────────────────────────────────────────

/// What `keeper admin` was asked: the state dir, and the request or
/// `--stdin` (read the request as one JSON line).
#[derive(Debug, PartialEq)]
pub struct Cli {
    pub dir: std::path::PathBuf,
    pub req: Option<Req>,
    /// `--as NAME`: overrides `by` in every request, also one read from
    /// stdin. A forced ssh command sets it, so an agent can't log as
    /// someone else.
    pub fixed_by: Option<String>,
}

pub const USAGE: &str = "\
usage: keeper admin [--dir PATH] [--by NAME] [--why TEXT] [--as NAME] COMMAND [ARGS]
       keeper admin [--dir PATH] [--as NAME] --stdin      (one JSON request on stdin)

reads (change nothing):
  stats                                 counts against the caps, refusals since start
  signups [SELECT] [--limit N]          persons that arrived in a window, with activity
  person WHO                            one person: handles, names, pages, blobs, hits, ban
  reports [--all] [--limit N]           the report queue (open ones unless --all)
  log [--limit N]                       the action log, newest first

changes (need --by and --why, each is logged):
  ban WHO / unban WHO                   host ban: refuse their frames, withhold what they made
  takedown name|page|blob KEY [--purge] stop serving it and refuse its put-back
  restore name|page|blob KEY            lift a takedown (a purge stays done)
  seize HANDLE                          free a held handle
  report-close ID                       close a report

flood cleanup (a dry run with the count first; --yes acts, --max N caps it, default 1000):
  ban-bulk SELECT                       ban every person SELECT covers
  purge WHO                             delete one person and what only they made
  purge-bulk SELECT                     purge every person SELECT covers that nothing
                                        else names; the rest are listed as skipped

WHO     @handle, handle, person id or device id
KEY     name: @handle/name or <person>/<name>; page: page id; blob: blob id
SELECT  --since T --until T --source PREFIX --max-pages N --idle
T       30m, 2h, 3d (that long ago), epoch ms, or 2026-11-28[T10:00[:00]Z]
";

/// Parse `keeper admin` arguments (after `admin`). `now` resolves
/// relative times; `env_by` is the default `--by`.
pub fn parse_cli(args: &[String], now: i64, env_by: &str) -> Result<Cli, String> {
    let mut dir = std::path::PathBuf::from("keeper-data");
    let mut by = env_by.to_string();
    let mut why = String::new();
    let mut fixed_by = None;
    let mut stdin = false;
    let mut sel = Select::default();
    let mut limit = DEFAULT_LIMIT;
    let mut all = false;
    let mut purge = false;
    let mut yes = false;
    let mut max = DEFAULT_BULK;
    let mut pos: Vec<String> = Vec::new();
    let mut it = args.iter();
    let val = |it: &mut std::slice::Iter<String>, f: &str| -> Result<String, String> {
        it.next().cloned().ok_or(format!("{f} needs a value"))
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dir" => dir = val(&mut it, a)?.into(),
            "--by" => by = val(&mut it, a)?,
            "--why" => why = val(&mut it, a)?,
            "--as" => fixed_by = Some(val(&mut it, a)?),
            "--stdin" => stdin = true,
            "--since" => sel.since = parse_time(&val(&mut it, a)?, now)?,
            "--until" => sel.until = parse_time(&val(&mut it, a)?, now)?,
            "--source" => sel.source = val(&mut it, a)?,
            "--max-pages" => {
                sel.max_pages = Some(val(&mut it, a)?.parse().map_err(|_| "--max-pages takes a number")?)
            }
            "--idle" => sel.idle = true,
            "--limit" => limit = val(&mut it, a)?.parse().map_err(|_| "--limit takes a number")?,
            "--all" => all = true,
            "--purge" => purge = true,
            "--yes" => yes = true,
            "--max" => max = val(&mut it, a)?.parse().map_err(|_| "--max takes a number")?,
            "-h" | "--help" => return Err(USAGE.into()),
            s if s.starts_with("--") => return Err(format!("unknown flag {s}\n\n{USAGE}")),
            _ => pos.push(a.clone()),
        }
    }
    if stdin {
        return Ok(Cli { dir, req: None, fixed_by });
    }
    let arg = |i: usize, what: &str| -> Result<String, String> {
        pos.get(i).cloned().ok_or(format!("missing {what}\n\n{USAGE}"))
    };
    let kind = |s: String| TdKind::parse(&s).ok_or(format!("kind is name, page or blob, not {s}"));
    let cmd = match arg(0, "a command")?.as_str() {
        "stats" => Cmd::Stats,
        "signups" => Cmd::Signups { sel, limit },
        "person" => Cmd::Person { who: arg(1, "WHO")? },
        "reports" => Cmd::Reports { all, limit },
        "report-close" => Cmd::ReportClose {
            id: arg(1, "the report id")?.parse().map_err(|_| "a report id is a number")?,
        },
        "log" => Cmd::Log { limit },
        "ban" => Cmd::Ban { who: arg(1, "WHO")? },
        "unban" => Cmd::Unban { who: arg(1, "WHO")? },
        "takedown" => Cmd::Takedown {
            kind: kind(arg(1, "the kind")?)?,
            key: arg(2, "KEY")?,
            purge,
        },
        "restore" => Cmd::Restore {
            kind: kind(arg(1, "the kind")?)?,
            key: arg(2, "KEY")?,
        },
        "seize" => Cmd::Seize { handle: arg(1, "HANDLE")? },
        "purge" => Cmd::Purge { who: arg(1, "WHO")?, yes },
        "ban-bulk" => Cmd::BanBulk { sel, yes, max },
        "purge-bulk" => Cmd::PurgeBulk { sel, yes, max },
        other => return Err(format!("unknown command {other}\n\n{USAGE}")),
    };
    let by = fixed_by.clone().unwrap_or(by);
    Ok(Cli {
        dir,
        req: Some(Req { by, why, cmd }),
        fixed_by,
    })
}

/// A time for `--since`/`--until`: `30m`, `2h`, `3d` or `90s` ago, an
/// epoch in ms, or a UTC date `YYYY-MM-DD[THH:MM[:SS]][Z]`.
pub fn parse_time(s: &str, now: i64) -> Result<i64, String> {
    let s = s.trim();
    let bad = || format!("not a time: {s} (30m, 2h, 3d, epoch ms, or 2026-11-28T10:00Z)");
    if let Some(unit) = s.chars().last().filter(|c| "smhd".contains(*c)) {
        if let Ok(n) = s[..s.len() - 1].parse::<i64>() {
            let ms = match unit {
                's' => 1_000,
                'm' => 60_000,
                'h' => 3_600_000,
                _ => 86_400_000,
            };
            return Ok(now - n * ms);
        }
    }
    if s.bytes().all(|b| b.is_ascii_digit()) && s.len() >= 10 {
        return s.parse().map_err(|_| bad());
    }
    let s = s.trim_end_matches('Z');
    let (date, time) = s.split_once('T').unwrap_or((s, "00:00:00"));
    let d: Vec<i64> = date.split('-').map(|p| p.parse().map_err(|_| bad())).collect::<Result<_, _>>()?;
    let t: Vec<i64> = time.split(':').map(|p| p.parse().map_err(|_| bad())).collect::<Result<_, _>>()?;
    if d.len() != 3 || !(2..=3).contains(&t.len()) {
        return Err(bad());
    }
    let (y, m, day) = (d[0], d[1], d[2]);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return Err(bad());
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + t[0] * 3_600 + t[1] * 60 + t.get(2).copied().unwrap_or(0);
    Ok(secs * 1_000)
}
