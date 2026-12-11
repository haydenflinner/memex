//! The session layer (`host/web/src/session.ts` cut to a headless
//! core): person and index rosters, the carry doc as the bookshelf
//! manifest, page birth (`new_roster` + bind + serve + push), and the
//! sync pass that keeps bound docs live.
//!
//! A "local" is the doc id — `carry` for the index manifest, a
//! `thin-<rand>` id for pages this client births, `library-<roster>`
//! for pages opened by roster (`libraryLocalId`'s shape).

use crate::carry;
use crate::{Core, Doc};
use literate_page::Page;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Mutex;

/// The local id of the carry doc.
pub const CARRY: &str = "carry";

/// `libraryLocalId`-shaped id for a doc opened by roster.
pub fn library_local(roster: &str) -> String {
    format!("library-{roster}")
}

/// `syncable` — a `library-*` id mirrors a hosted page, never a
/// roster of its own.
fn syncable(local: &str) -> bool {
    !local.starts_with("library-")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fresh_page() -> Page {
    Page::new().unwrap_or_else(|_| Page::bare())
}

/// A page a body creates by name: the page itself carries that name,
/// and the human starter (`// square`, a demo square and a notes box)
/// is dropped. Before 2026-11-20 only the body's wrapper knew the name:
/// the page said "square", so visitors saw that title, the browser
/// rewrote the link to `#/square`, and every thin page drew the starter
/// demo until someone deleted its code.
// r[impl thin.create.named]
fn named_page(name: &str) -> Page {
    let mut p = fresh_page();
    let starter: Vec<String> = p.cards().iter().filter(|c| c.kind == "code").map(|c| c.id.clone()).collect();
    for id in starter {
        let _ = p.delete_card(&id);
    }
    let _ = p.set_name(name.trim_start_matches('@').rsplit('/').next().unwrap_or(name));
    p
}

/// The materialized shelf of the carry doc (empty when none yet).
pub async fn shelf(core: &Arc<Mutex<Core>>) -> carry::Shelf {
    let c = core.lock().await;
    match c.docs.get(CARRY) {
        Some(d) => carry::materialize(&d.page),
        None => carry::Shelf::default(),
    }
}

/// Persist the shelf back into the carry doc (`writeCarry` diff).
/// Returns true when the manifest changed.
pub async fn write_shelf(core: &Arc<Mutex<Core>>, shelf: &carry::Shelf) -> bool {
    let mut c = core.lock().await;
    match c.docs.get_mut(CARRY) {
        Some(d) => carry::write(&mut d.page, shelf),
        None => false,
    }
}

/// `createPerson`: mint a person (keycard + index roster inside
/// `new_person`), append its genesis op, then `ensureIndex`. A thin
/// bot is its own `agent-self`: it acts as itself, no consent steps.
pub async fn ensure_person(core: &Arc<Mutex<Core>>, name: &str) -> Result<String, String> {
    {
        let c = core.lock().await;
        if let Some(p) = &c.person {
            return Ok(p.clone());
        }
    }
    let made: Value = {
        let mut c = core.lock().await;
        let raw = c.kr.new_person(name, now_ms())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())?
    };
    let person = made
        .get("person")
        .and_then(Value::as_str)
        .ok_or("new_person gave no id")?
        .to_string();
    let keycard = made.get("keycard").and_then(Value::as_str).map(str::to_string);
    let op = made.get("op").cloned().ok_or("new_person gave no op")?;
    {
        let mut c = core.lock().await;
        c.person = Some(person.clone());
        c.st.person = Some(person.clone());
        c.st.keycard = keycard;
        c.watch(&person);
        c.flush_watches();
    }
    Core::append(core, vec![op]).await?;
    {
        let mut c = core.lock().await;
        // Become on a live link: the keeper gates live post delivery on
        // `p.inbox`, which only a `Frame::Inbox` sets. `on_hello` sends
        // one when a person exists at link time. Minting after hello must
        // ask only after the genesis lands: before it, the keeper cannot
        // bind the device to its person and the inbox request is denied.
        if c.link_up {
            let _ = c.send(&literate_keeper::proto::Frame::Inbox { since: 0 });
        }
        // `new_person` applied the genesis locally already — mark it
        // and pick the index id up out of our own roster view.
        c.applied.insert(person.clone());
        c.on_own_roster();
        c.persist();
    }
    ensure_index(core).await?;
    Ok(person)
}

/// `ensureIndex`: the index roster our person view names — birthed
/// on first run.
pub async fn ensure_index(core: &Arc<Mutex<Core>>) -> Result<String, String> {
    let ix = {
        let c = core.lock().await;
        c.st.index.clone().ok_or("person has no index")?
    };
    {
        let mut c = core.lock().await;
        c.watch(&ix);
        c.flush_watches();
    }
    if !Core::roster_known(core, &ix).await {
        // Nothing at the host under this id: `new_roster(ix)` signs
        // the genesis, `append` is its creation.
        let ix2 = ix.clone();
        Core::append_with(core, move |c| {
            let born = c.kr.new_roster(&ix2, false, now_ms())?;
            let v: Value = serde_json::from_str(&born).map_err(|e| e.to_string())?;
            v.get("op").cloned().ok_or("new_roster gave no op".into())
        })
        .await?;
    }
    Ok(ix)
}

/// The carry doc's page, creating it bound to `ix` (`track('carry')`).
pub async fn ensure_carry(core: &Arc<Mutex<Core>>, ix: &str) {
    let mut c = core.lock().await;
    if !c.docs.contains_key(CARRY) {
        c.docs.insert(
            CARRY.to_string(),
            Doc { page: fresh_page(), local: CARRY.into(), roster: ix.to_string(), name: "carry".into() },
        );
    }
    c.track(CARRY, ix);
    c.pin_author(CARRY);
}

/// `syncPass`: index first (it carries the bindings), then every
/// bound page; unbound shelf pages get a roster of their own.
pub async fn sync_pass(core: &Arc<Mutex<Core>>) -> Result<(), String> {
    let ix = ensure_index(core).await?;
    ensure_carry(core, &ix).await;
    Core::serve(core, &ix).await;
    adopt_shelf(core).await;
    let bound: Vec<(String, String)> = {
        let c = core.lock().await;
        c.docs
            .values()
            .filter(|d| d.local != CARRY && syncable(&d.local))
            .map(|d| (d.local.clone(), d.roster.clone()))
            .collect()
    };
    for (local, roster) in bound {
        Core::serve(core, &roster).await;
        let _ = Core::push(core, &local).await;
    }
    let unbound: Vec<(String, String)> = {
        let sh = shelf(core).await;
        sh.order
            .iter()
            .filter_map(|id| {
                let bound = sh.rosters.get(id).is_some();
                let name = sh.names.get(id).and_then(Value::as_str).unwrap_or("").to_string();
                (!bound && syncable(id)).then(|| (id.clone(), name))
            })
            .collect()
    };
    for (local, name) in unbound {
        let _ = birth_named(core, &local, &name).await;
    }
    Ok(())
}

/// After a carry import (`shelfMerged`): re-read the manifest, bind
/// its rosters, open docs it gained.
pub async fn adopt_shelf(core: &Arc<Mutex<Core>>) {
    let sh = shelf(core).await;
    let mut c = core.lock().await;
    for (local, roster) in &sh.rosters {
        let Some(rk) = roster.as_str() else { continue };
        if c.by_roster.get(rk).map(String::as_str) != Some(local.as_str()) {
            c.track(local, rk);
        }
        if let Some(d) = c.docs.get_mut(local) {
            let want = sh.names.get(local).and_then(Value::as_str).unwrap_or("");
            if d.name.is_empty() && !want.is_empty() {
                d.name = want.to_string();
            }
        }
    }
    // A manifest that names two locals for one roster just made a
    // second binding — fold it back to one (🚪/one-page-one-link).
    c.fold_strays();
    c.persist();
}

/// `birth`: mint a page roster, append its genesis, bind it into the
/// manifest (`names`/`rosters`/`order`), push the carry, serve, push.
pub async fn birth_named(core: &Arc<Mutex<Core>>, local: &str, name: &str) -> Result<String, String> {
    {
        let c = core.lock().await;
        if let Some(d) = c.docs.get(local) {
            if !d.roster.is_empty() {
                return Ok(d.roster.clone());
            }
        }
    }
    let (roster, op) = {
        let mut c = core.lock().await;
        let born = c.kr.new_roster("", false, now_ms())?;
        let v: Value = serde_json::from_str(&born).map_err(|e| e.to_string())?;
        let id = v.get("id").and_then(Value::as_str).ok_or("new_roster gave no id")?.to_string();
        let op = v.get("op").cloned().ok_or("new_roster gave no op")?;
        c.watch(&id);
        c.flush_watches();
        (id, op)
    };
    // 🚪/one-page-one-link item 1: born while the link is down, the
    // birth queues — apply the genesis locally so the keyring knows the
    // roster, mark it pending for the next relink, and stamp the doc
    // "not synced yet" in every receipt. A failure with the link up is
    // a real refusal (deny, host silent) and still fails the birth.
    // r[impl sync.one-local]
    let online = match Core::append(core, vec![op.clone()]).await {
        Ok(_) => true,
        Err(e) => {
            let mut c = core.lock().await;
            if c.link_up {
                return Err(e);
            }
            c.apply_ops(&roster, std::slice::from_ref(&op))?;
            c.wake_roster(&roster, true);
            c.st.pending_births.insert(roster.clone());
            c.st.unsynced.insert(local.to_string(), "not synced yet".into());
            c.emit(json!({"type":"doc","kind":"birth-queued","local":local,"roster":roster}));
            false
        }
    };
    {
        let mut c = core.lock().await;
        if !c.docs.contains_key(local) {
            c.docs.insert(
                local.to_string(),
                Doc { page: named_page(name), local: local.to_string(), roster: roster.clone(), name: name.to_string() },
            );
        }
        c.track(local, &roster);
        if let Some(d) = c.docs.get_mut(local) {
            if d.name.is_empty() {
                d.name = name.to_string();
            }
        }
        c.pin_author(local);
    }
    {
        let mut sh = shelf(core).await;
        sh.names.insert(local.to_string(), json!(name));
        sh.rosters.insert(local.to_string(), json!(roster));
        if !sh.order.iter().any(|o| o == local) {
            sh.order.push(local.to_string());
        }
        if write_shelf(core, &sh).await {
            let _ = Core::push(core, CARRY).await;
        }
    }
    if online {
        Core::serve(core, &roster).await;
        let _ = Core::push(core, local).await;
    } else {
        let mut c = core.lock().await;
        c.persist();
    }
    Ok(roster)
}
