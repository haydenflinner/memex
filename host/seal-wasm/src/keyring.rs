//! The browser's side of `docs/network.md`, in plain Rust: one device
//! key, the person it belongs to, every roster it has replayed, and the
//! ops it builds. `lib.rs` wraps this for wasm; everything here is
//! tested natively.
//!
//! JSON crosses the boundary (ops, views, records); errors are strings.
//! An error `need <id>` means a roster the operation must verify against
//! isn't held yet. Fetch it and retry.

use literate_ledger::{Kind as TxKind, Tx};
use literate_names::{Handle, Name, Obj};
use literate_seal::authorship::{self, Claim};
use literate_seal::cap;
use literate_seal::boxkey::{self, BoxKey, History};
use literate_seal::envelope::{self, Cite, PageKey};
use literate_seal::identity::IdentityKey;
use literate_seal::objval;
use literate_seal::roster::{
    self, box_opener, device_slot, ed_opener, history_of, keycard_slot, make_epoch, secrets_via,
    wrap_for, Access, Body, Draft, KeyEpoch, Kind, Mode, Op, Principal, Recipient, Role, Roster,
    Signer,
};
use literate_seal::batchsig::BatchSigningKey;
use literate_seal::hybrid;
use literate_seal::roster::DeviceCrypto;
use literate_seal::{b64, hex_lower, unhex};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use x25519_dalek::StaticSecret;

pub type R<T> = Result<T, String>;

fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

fn key_of(hex: &str) -> R<IdentityKey> {
    IdentityKey::from_secret_hex(hex).map_err(e)
}

fn role_of(s: &str) -> R<Role> {
    match s {
        "read" => Ok(Role::Read),
        "write" => Ok(Role::Write),
        "admin" => Ok(Role::Admin),
        _ => Err(format!("bad role {s}")),
    }
}

fn role_str(r: Role) -> &'static str {
    match r {
        Role::Read => "read",
        Role::Write => "write",
        Role::Admin => "admin",
    }
}

fn access_str(a: Access) -> &'static str {
    match a {
        Access::None => "none",
        Access::Read => "read",
        Access::Write => "write",
    }
}

fn post_aad(to: &str) -> Vec<u8> {
    format!("lit/post/1\0{to}").into_bytes()
}

/// An opened write: the delta, who wrote it, the peers its claims
/// cover, and whether the writer was an admin at the cited state.
pub struct Opened {
    pub delta: Vec<u8>,
    pub person: String,
    pub device: String,
    pub peers: Vec<u64>,
    pub admin: bool,
}

fn epoch_key(body: &Body) -> Option<&KeyEpoch> {
    match body {
        Body::Person { key, .. }
        | Body::RemoveDevice { key, .. }
        | Body::RotateCard { key, .. }
        | Body::Group { key, .. }
        | Body::Page { key, .. }
        | Body::Rotate { key } => Some(key),
        Body::Set { rotate: Some(key), .. } | Body::Public { rotate: Some(key), .. } => Some(key),
        _ => None,
    }
}

fn all_hybrid(key: &KeyEpoch) -> bool {
    !key.wraps.is_empty() && key.wraps.values().all(|w| w.starts_with('x'))
}

pub struct Keyring {
    dev: IdentityKey,
    /// The person's keycard, while this device holds it (until saved, or
    /// during a recovery).
    keycard: Option<IdentityKey>,
    person: Option<String>,
    rosters: HashMap<String, Roster>,
    /// Link secrets this device holds, by link id.
    links: HashMap<String, IdentityKey>,
    /// `pq` selects ML-DSA-44 batch-signed v3 envelopes; anything else is
    /// the explicit classical v3 suite.
    signature_mode: String,
}

impl Keyring {
    pub fn new(secret_hex: &str) -> R<Keyring> {
        Ok(Keyring {
            dev: key_of(secret_hex)?,
            keycard: None,
            person: None,
            rosters: HashMap::new(),
            links: HashMap::new(),
            signature_mode: "classical".into(),
        })
    }

    pub fn device_id(&self) -> String {
        self.dev.device_id()
    }

    /// `pq` or `classical`, the user-visible signature-suite choice.
    pub fn set_signature_mode(&mut self, mode: &str) -> R<()> {
        if !matches!(mode, "pq" | "classical") {
            return Err("signature mode must be pq or classical".into());
        }
        self.signature_mode = mode.into();
        Ok(())
    }

    pub fn signature_mode(&self) -> String {
        self.signature_mode.clone()
    }

    fn batch_key(&self) -> BatchSigningKey {
        BatchSigningKey::from_identity_seed(&self.dev.seed_bytes())
    }

    fn batch_key_for(&self, person: &str, device: &str, as_of: u64) -> Option<Vec<u8>> {
        self.rosters
            .get(person)?
            .device_crypto_at(device, as_of)
            .and_then(|k| unhex(&k.mldsa).ok())
    }

    fn device_crypto_keys(&self) -> R<DeviceCrypto> {
        let hybrid = hybrid::device_key(&self.dev.seed_bytes()).map_err(e)?;
        Ok(DeviceCrypto {
            hybrid: hex_lower(hybrid.public()),
            mldsa: hex_lower(&self.batch_key().verifying_key()),
        })
    }

    /// Whether the person roster currently binds exactly this device's
    /// deterministic migration keys. PQ signatures must not be enabled
    /// from a user preference before this is true.
    pub fn crypto_ready(&self) -> bool {
        let Some(me) = &self.person else { return false };
        let Ok(ro) = self.ro(me) else { return false };
        let Ok(keys) = self.device_crypto_keys() else { return false };
        ro.device_crypto(&self.device_id()) == Some(&keys)
    }

    // r[impl sec.keys.publish] r[impl sec.sign.batch.verify]
    /// This device's deterministic migration public keys as JSON.
    pub fn crypto_keys(&self) -> R<String> {
        let keys = self.device_crypto_keys()?;
        Ok(json!({
            "device": self.device_id(),
            "hybrid": keys.hybrid,
            "mldsa": keys.mldsa,
        })
        .to_string())
    }

    /// Publish this device's deterministic X-Wing/ML-DSA public keys on
    /// its person roster. Idempotent: callers may retry or re-send it.
    pub fn crypto_op(&self, at: u64) -> R<String> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        if !ro.has_device(&self.device_id()) {
            return Err("this device is not in its person roster".into());
        }
        let keys = self.device_crypto_keys()?;
        if ro.device_crypto(&self.device_id()) == Some(&keys) {
            return Err("crypto keys already published".into());
        }
        Self::out(self.sign(ro.next(
            at,
            Body::Crypto {
                device: self.device_id(),
                keys,
            },
        ))?)
    }

    /// Publish the held keycard's migration keys, signed by the keycard
    /// itself. The keycard is otherwise offline, so its future wraps must
    /// not remain classical merely because it is not a device.
    pub fn crypto_op_keycard(&self, at: u64) -> R<String> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        let keycard = self.keycard.clone().ok_or("the keycard isn't held here")?;
        let id = keycard.device_id();
        if ro.keycard() != Some(id.as_str()) {
            return Err("that keycard isn't this person's".into());
        }
        let hybrid = hybrid::device_key(&keycard.seed_bytes()).map_err(e)?;
        let mldsa = BatchSigningKey::from_identity_seed(&keycard.seed_bytes()).verifying_key();
        let keys = DeviceCrypto {
            hybrid: hex_lower(hybrid.public()),
            mldsa: hex_lower(&mldsa),
        };
        if ro.device_crypto(&id) == Some(&keys) {
            return Err("crypto keys already published".into());
        }
        Self::out(ro.next(at, Body::Crypto { device: id, keys }).sign(
            Signer::Keycard {
                keycard: keycard.device_id(),
            },
            &keycard,
        ))
    }

    // r[impl sec.kem.hybrid]
    /// The time of the first person-key rotation that replaced a
    /// classical recipient wrap set with an all-hybrid one. The wire
    /// wraps themselves are the migration marker; no local clock or
    /// setting decides this.
    pub fn migration_rotation_at(&self) -> Option<u64> {
        let me = self.person.as_ref()?;
        let ro = self.ro(me).ok()?;
        let mut prev: Option<KeyEpoch> = ro.ops().first().and_then(|op| epoch_key(&op.body)).cloned();
        for op in ro.ops().iter().skip(1) {
            let Some(key) = epoch_key(&op.body) else { continue };
            if let Some(before) = &prev {
                let classical = before.wraps.values().any(|w| !w.starts_with('x'));
                if classical && all_hybrid(key) {
                    return Some(op.at);
                }
            }
            prev = Some(key.clone());
        }
        None
    }

    /// True when every current person recipient has published migration
    /// keys but the current person-key epoch still has a classical wrap.
    /// Rotation before then would only recreate the same harvestable wrap.
    pub fn migration_rotation_needed(&self) -> bool {
        let Some(me) = &self.person else { return false };
        let Ok(ro) = self.ro(me) else { return false };
        let Some(card) = ro.keycard() else { return false };
        if ro.device_crypto(card).is_none() {
            return false;
        }
        if ro.devices().any(|d| ro.device_crypto(d).is_none()) {
            return false;
        }
        ro.key().wraps.values().any(|w| !w.starts_with('x'))
    }

    // r[impl sec.kem.hybrid]
    /// True when `id`'s current box epoch predates this person's
    /// migration rotation. The check is lazy on purpose: recovered or
    /// visited rosters rotate when sync first tracks them.
    pub fn migration_box_rotation_needed(&self, id: &str) -> bool {
        let Some(cut) = self.migration_rotation_at() else { return false };
        let Ok(ro) = self.ro(id) else { return false };
        if ro.kind == Kind::Person {
            return false;
        }
        let mut key_at = None;
        for op in ro.ops() {
            if epoch_key(&op.body).is_some_and(|k| k.epoch == ro.key().epoch) {
                key_at = Some(op.at);
            }
        }
        key_at.is_some_and(|at| at < cut)
    }

    pub fn person(&self) -> Option<String> {
        self.person.clone()
    }

    pub fn set_person(&mut self, id: &str) {
        self.person = (!id.is_empty()).then(|| id.to_string());
    }

    pub fn keycard_hex(&self) -> Option<String> {
        self.keycard.as_ref().map(|c| hex_lower(&c.seed_bytes()))
    }

    pub fn set_keycard(&mut self, hex: &str) -> R<()> {
        self.keycard = Some(key_of(hex)?);
        Ok(())
    }

    pub fn forget_keycard(&mut self) {
        self.keycard = None;
    }

    /// Remember a link secret (from a ticket) so its wraps open.
    pub fn hold_link(&mut self, secret_hex: &str) -> R<String> {
        let k = key_of(secret_hex)?;
        let id = k.device_id();
        self.links.insert(id.clone(), k);
        Ok(id)
    }

    // ── rosters ────────────────────────────────────────────────────

    /// The rosters an op cites that this keyring lacks, the signer's
    /// person, a genesis admin.
    fn needs(&self, op: &Op) -> Option<String> {
        let mut want: Vec<&str> = Vec::new();
        if let Signer::Device { person, .. } = &op.signer {
            if *person != op.roster {
                want.push(person);
            }
        }
        match &op.body {
            Body::Group { admin, .. } | Body::Page { admin, .. } => want.push(admin),
            _ => {}
        }
        want.into_iter()
            .find(|id| !self.rosters.contains_key(*id))
            .map(str::to_string)
    }

    /// Replay `ops` (a JSON array) into roster `id`. Ops already held
    /// are skipped when they match; a different op at a held seq is a
    /// fork and refused. Returns the head seq.
    pub fn apply(&mut self, id: &str, ops_json: &str) -> R<u64> {
        let ops: Vec<Op> = serde_json::from_str(ops_json).map_err(e)?;
        for op in ops {
            if op.roster != id {
                return Err("op names another roster".into());
            }
            if let Some(need) = self.needs(&op) {
                return Err(format!("need {need}"));
            }
            match self.rosters.remove(id) {
                None => {
                    let ro = Roster::genesis(&op, &self.rosters, Mode::Replay).map_err(e)?;
                    self.rosters.insert(id.to_string(), ro);
                }
                Some(mut ro) => {
                    let res = if op.seq <= ro.seq() {
                        if ro.ops()[op.seq as usize].hash() == op.hash() {
                            Ok(())
                        } else {
                            Err("fork: a different op at a held seq".to_string())
                        }
                    } else {
                        ro.append(op, &self.rosters, Mode::Replay).map_err(e)
                    };
                    self.rosters.insert(id.to_string(), ro);
                    res?;
                }
            }
        }
        self.rosters
            .get(id)
            .map(Roster::seq)
            .ok_or_else(|| "no ops".into())
    }

    pub fn has(&self, id: &str) -> bool {
        self.rosters.contains_key(id)
    }

    pub fn seq(&self, id: &str) -> Option<u64> {
        self.rosters.get(id).map(Roster::seq)
    }

    pub fn drop_roster(&mut self, id: &str) {
        self.rosters.remove(id);
    }

    /// Ops from `from` on, JSON, what a client persists.
    pub fn ops_from(&self, id: &str, from: u64) -> R<String> {
        let ro = self.ro(id)?;
        let ops = ro.ops().get(from as usize..).unwrap_or(&[]);
        serde_json::to_string(ops).map_err(e)
    }

    fn ro(&self, id: &str) -> R<&Roster> {
        self.rosters.get(id).ok_or_else(|| format!("need {id}"))
    }

    /// A roster's state for the UI.
    pub fn view(&self, id: &str) -> R<String> {
        let ro = self.ro(id)?;
        let kind = match ro.kind {
            Kind::Person => "person",
            Kind::Group => "group",
            Kind::Page => "page",
        };
        let v = json!({
            "id": ro.id,
            "kind": kind,
            "seq": ro.seq(),
            "head": ro.head(),
            "deleted": ro.deleted,
            "keycard": ro.keycard(),
            "index": ro.index(),
            "name": match ro.ops().first().map(|o| &o.body) { Some(Body::Person { name, .. }) => Some(name.clone()), _ => None },
            "bot": ro.is_bot_person(),
            "controller": ro.controller(),
            "devices": ro.devices().map(|d| json!({"id": d, "name": ro.device_name(d), "bot": ro.is_bot_device(d)})).collect::<Vec<_>>(),
            "members": ro.members_now().map(|(p, r)| json!({"principal": p.slot(), "role": role_str(r)})).collect::<Vec<_>>(),
            "access": access_str(ro.access_now()),
            "bans": ro.bans().collect::<Vec<_>>(),
            "links": ro.links().iter().map(|(id, l)| json!({
                "id": id, "role": l.role.map(role_str), "exp": l.exp, "uses": l.uses, "used": l.used, "live": l.live, "bot": l.bot,
            })).collect::<Vec<_>>(),
            "epoch": ro.key().epoch,
            "wipe": ro.wipe_before,
            "stage": ro.stage,
        });
        Ok(v.to_string())
    }

    /// Whether `page`'s roster is reachable from `society` (🔒/open-door
    /// layer 0): the society roster itself, or a roster that names, as a
    /// member, a person who belongs to the society or the society roster
    /// as a group. The public floor does not count: a page anyone may
    /// read is exactly the outside a body must not wander into.
    pub fn reaches(&self, page: &str, society: &str) -> R<bool> {
        Ok(self.ro(page)?.reached_by(self.ro(society)?, &self.rosters))
    }

    /// Whether `person` (or `device` on `person`) is cryptographically
    /// stamped as a bot in its verified roster.
    pub fn is_bot(&self, person: &str, device: &str) -> bool {
        let Some(ro) = self.rosters.get(person) else {
            return false;
        };
        if ro.is_bot_person() {
            return true;
        }
        !device.is_empty() && ro.is_bot_device(device)
    }

    /// `person`'s best role on `roster` now ('' for none).
    pub fn role(&self, roster: &str, person: &str) -> R<String> {
        Ok(self
            .ro(roster)?
            .role_of(person, &self.rosters)
            .map(role_str)
            .unwrap_or("")
            .to_string())
    }

    // ── keys ───────────────────────────────────────────────────────

    fn me(&self) -> R<&str> {
        self.person.as_deref().ok_or_else(|| "no person yet".into())
    }

    /// This person's box secrets, every epoch — through this device's
    /// wrap, or the keycard's while it's held.
    fn my_boxes(&self) -> R<BTreeMap<u32, [u8; 32]>> {
        let me = self.ro(self.me()?)?;
        let dev = secrets_via(me, &device_slot(&self.device_id()), &ed_opener(&self.dev));
        match (&dev, &self.keycard) {
            (Err(_), Some(keycard)) => {
                secrets_via(me, &keycard_slot(&keycard.device_id()), &ed_opener(keycard)).map_err(e)
            }
            _ => dev.map_err(e),
        }
    }

    /// Every epoch secret of a group or page this keyring can reach: the
    /// published key, a wrap to this person, to a link held here, or to
    /// a group it can reach (≤ `roster::MAX_DEPTH` hops).
    fn reach(&self, id: &str, depth: usize) -> R<BTreeMap<u32, [u8; 32]>> {
        let ro = self.ro(id)?;
        if ro.key().open.is_some() {
            return secrets_via(ro, "", &|_, _| Err(literate_seal::Error::Decrypt)).map_err(e);
        }
        if let Some(me) = &self.person {
            let slot = Principal::Person(me.clone()).slot();
            if ro.key().wraps.contains_key(&slot) {
                let boxes = self.my_boxes()?;
                return secrets_via(ro, &slot, &box_opener(&boxes)).map_err(e);
            }
        }
        for (lid, k) in &self.links {
            let slot = Principal::Link(lid.clone()).slot();
            if ro.key().wraps.contains_key(&slot) {
                return secrets_via(ro, &slot, &ed_opener(k)).map_err(e);
            }
        }
        if depth < roster::MAX_DEPTH {
            for (p, _) in ro.members_now() {
                if let Principal::Group(g) = p {
                    if let Ok(gs) = self.reach(g, depth + 1) {
                        return secrets_via(ro, &p.slot(), &box_opener(&gs)).map_err(e);
                    }
                }
            }
        }
        Err("no key reaches this roster".into())
    }

    /// A page's keys by epoch, as JSON `{epoch: b64}`.
    pub fn page_keys(&self, page: &str) -> R<String> {
        let ks = self.reach(page, 0)?;
        let m: BTreeMap<String, String> =
            ks.iter().map(|(ep, k)| (ep.to_string(), b64(k))).collect();
        serde_json::to_string(&m).map_err(e)
    }

    /// Mint an attenuable capability as this device. `scope_json` is a
    /// JSON object of dimension → value (`{"page":"…"}`), `rights_json`
    /// a JSON array of right atoms. The root usually starts broad for
    /// the object (`["read","write"]`) and is attenuated before handoff.
    pub fn cap_mint(&self, scope_json: &str, rights_json: &str, at: u64) -> R<String> {
        let scope: cap::ScopeMap = serde_json::from_str(scope_json).map_err(e)?;
        let rights: cap::Rights = serde_json::from_str(rights_json).map_err(e)?;
        cap::mint(&self.dev, scope, rights, at)
            .map(|t| t.wire())
            .map_err(e)
    }

    /// Attenuate a capability token offline. `caveats_json` is the
    /// algebra's JSON form: `[{"rights":["read"]},{"scope":{"page":"…"}}]`.
    pub fn cap_attenuate(&self, token: &str, caveats_json: &str) -> R<String> {
        let token = cap::Token::parse(token).map_err(e)?;
        let caveats: Vec<cap::Caveat> = serde_json::from_str(caveats_json).map_err(e)?;
        token.attenuate(caveats).map(|t| t.wire()).map_err(e)
    }

    /// Verify a capability and return its effective constraints as JSON.
    /// This is for client-side inspection/tests; a verifier that enforces
    /// use count still owns the spend count itself.
    pub fn cap_verify(&self, token: &str, at: u64) -> R<String> {
        let v = cap::verify_wire(token, at).map_err(e)?;
        serde_json::to_string(&v).map_err(e)
    }

    /// A held link's proof that it reads `page` for this device, the
    /// `sub` a person-less device (or a non-member) sends with a link
    /// ticket. `{link, sig}` JSON, or `null` when no held link is on the
    /// page.
    pub fn sub_proof(&self, page: &str) -> R<String> {
        let ro = self.ro(page)?;
        for (lid, k) in &self.links {
            if ro.role_now(&Principal::Link(lid.clone())).is_some() {
                let msg = format!("lit/sub/2\0{page}\0{}", self.device_id());
                return Ok(
                    json!({"link": lid, "sig": b64(&k.sign(msg.as_bytes()).to_bytes())})
                        .to_string(),
                );
            }
        }
        Ok("null".into())
    }

    // ── building ops ───────────────────────────────────────────────

    /// Sign as this device for this person, or as the keycard when this
    /// device isn't (yet) one of the person's.
    fn sign(&self, d: Draft) -> R<Op> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        if ro.has_device(&self.device_id()) {
            let s = Signer::Device {
                device: self.device_id(),
                person: me.to_string(),
                as_of: ro.seq(),
            };
            return Ok(d.sign(s, &self.dev));
        }
        match &self.keycard {
            Some(keycard)
                if ro.keycard() == Some(keycard.device_id().as_str()) && d.roster == me =>
            {
                Ok(d.sign(
                    Signer::Keycard {
                        keycard: keycard.device_id(),
                    },
                    keycard,
                ))
            }
            _ => Err("this device isn't one of the person's".into()),
        }
    }

    fn out(op: Op) -> R<String> {
        serde_json::to_string(&op).map_err(e)
    }

    /// A new human person: a fresh keycard (held here until saved), this
    /// device, a box key, and an index page id. Returns `{person, keycard,
    /// index, op}`; the genesis is applied here too.
    pub fn new_person(&mut self, name: &str, at: u64) -> R<String> {
        self.create_person_inner(name, false, None, at)
    }

    /// A new bot person, cryptographically stamped `bot: true` at genesis
    /// and bound to `controller` (the human person who owns the unilateral
    /// cryptographic E-Stop). Returns `{person, keycard, index, op}`.
    pub fn new_bot_person(&mut self, name: &str, controller: &str, at: u64) -> R<String> {
        self.create_person_inner(name, true, Some(controller.to_string()), at)
    }

    fn create_person_inner(
        &mut self,
        name: &str,
        bot: bool,
        controller: Option<String>,
        at: u64,
    ) -> R<String> {
        let keycard = IdentityKey::generate();
        let id = keycard.device_id();
        let index = roster::new_id();
        let bk = BoxKey::mint(0);
        let to = [
            Recipient::ed(device_slot(&self.device_id()), &self.device_id()).map_err(e)?,
            Recipient::ed(keycard_slot(&id), &id).map_err(e)?,
        ];
        let key = make_epoch(
            &id,
            0,
            bk.secret(),
            Some(bk.public()),
            &to,
            &History::default(),
            false,
        )
        .map_err(e)?;
        let body = Body::Person {
            keycard: id.clone(),
            device: self.device_id(),
            name: name.into(),
            index: index.clone(),
            key,
            bot,
            controller,
        };
        let op = Draft::genesis(&id, at, body).sign(
            Signer::Keycard {
                keycard: id.clone(),
            },
            &keycard,
        );
        let ro = Roster::genesis(&op, &self.rosters, Mode::Replay).map_err(e)?;
        self.rosters.insert(id.clone(), ro);
        self.person = Some(id.clone());
        let keycard_hex = hex_lower(&keycard.seed_bytes());
        self.keycard = Some(keycard);
        Ok(json!({"person": id, "keycard": keycard_hex, "index": index, "op": op}).to_string())
    }

    /// A new page (or group, `group: true`) this person administers,
    /// keyed and wrapped to them. `id` '' mints one (the index page
    /// passes its own). Returns `{id, op}`.
    pub fn new_roster(&self, id: &str, group: bool, at: u64) -> R<String> {
        let me = self.me()?.to_string();
        let id = if id.is_empty() {
            roster::new_id()
        } else {
            id.to_string()
        };
        let to = [Recipient::member(&Principal::Person(me.clone()), &self.rosters).map_err(e)?];
        let body = if group {
            let bk = BoxKey::mint(0);
            let k = make_epoch(
                &id,
                0,
                bk.secret(),
                Some(bk.public()),
                &to,
                &History::default(),
                false,
            )
            .map_err(e)?;
            Body::Group { admin: me, key: k }
        } else {
            let pk = PageKey::mint(0);
            let k =
                make_epoch(&id, 0, &pk.key, None, &to, &History::default(), false).map_err(e)?;
            Body::Page { admin: me, key: k }
        };
        let op = self.sign(Draft::genesis(&id, at, body))?;
        Ok(json!({"id": id, "op": op}).to_string())
    }

    /// The current secret of a roster this keyring can reach.
    fn current(&self, id: &str) -> R<[u8; 32]> {
        let ro = self.ro(id)?;
        let ks = self.reach(id, 0)?;
        ks.get(&ro.key().epoch)
            .copied()
            .ok_or_else(|| "current epoch not held".into())
    }

    /// A fresh key epoch for `id`, wrapped to every current member but
    /// `minus`, carrying every earlier secret.
    fn rotation(&self, id: &str, minus: Option<&Principal>, open: Option<bool>) -> R<KeyEpoch> {
        let ro = self.ro(id)?;
        let mut history = self.reach(id, 0)?;
        let epoch = ro.key().epoch + 1;
        // r[impl privacy.link.prune] r[impl privacy.link.history]
        // Every new epoch carries the earlier ones (`history`), so a
        // new member reads the page's past and its blob scope.
        // A member whose roster this keyring lacks answers `need <id>`,
        // as `add_member` does, so the caller fetches it and tries again
        // (a link's redeemer is often a stranger's person roster).
        let to: Vec<Recipient> = ro
            .members_now()
            .filter(|(p, _)| Some(*p) != minus)
            .map(|(p, _)| Recipient::member(p, &self.rosters).map_err(|_| format!("need {}", p.id())))
            .collect::<Result<_, String>>()?;
        let open = open.unwrap_or(ro.access_now() >= Access::Read);
        let k = if ro.kind == Kind::Group {
            let bk = BoxKey::mint(epoch);
            make_epoch(
                id,
                epoch,
                bk.secret(),
                Some(bk.public()),
                &to,
                &history_of(&history),
                false,
            )
        } else {
            let pk = PageKey::mint(epoch);
            make_epoch(id, epoch, &pk.key, None, &to, &history_of(&history), open)
        }
        .map_err(e)?;
        history.clear();
        Ok(k)
    }

    fn principal(p: &str) -> R<Principal> {
        Principal::parse(p).map_err(e)
    }

    /// Add `principal` (`p:`/`g:` id) at `role`, with its wrap.
    pub fn add_member(&self, id: &str, principal: &str, role: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        let p = Self::principal(principal)?;
        let to = Recipient::member(&p, &self.rosters).map_err(|_| format!("need {}", p.id()))?;
        let wrap = wrap_for(id, ro.key().epoch, &to, &self.current(id)?).map_err(e)?;
        let body = Body::Set {
            member: p,
            role: Some(role_of(role)?),
            wrap: Some(wrap),
            rotate: None,
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    pub fn set_role(&self, id: &str, principal: &str, role: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        let body = Body::Set {
            member: Self::principal(principal)?,
            role: Some(role_of(role)?),
            wrap: None,
            rotate: None,
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    /// Live links + members on a roster — the control surface's view
    /// of who could write here and what bearer tickets are out.
    pub fn roster_view(&self, id: &str) -> R<String> {
        let ro = self.ro(id)?;
        let links: Vec<Value> = ro
            .links()
            .iter()
            .map(|(lid, l)| {
                json!({
                    "link": lid,
                    "role": l.role.map(|r| format!("{r:?}")),
                    "exp": l.exp,
                    "uses": l.uses,
                    "used": l.used,
                    "live": l.live,
                })
            })
            .collect();
        let members: Vec<Value> = ro
            .members_now()
            .map(|(p, r)| json!({"member": p.slot(), "role": format!("{r:?}")}))
            .collect();
        Ok(json!({"links": links, "members": members}).to_string())
    }

    /// Remove `principal`, rotating them out of the key.
    pub fn remove_member(&self, id: &str, principal: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        let p = Self::principal(principal)?;
        let rot = self.rotation(id, Some(&p), None)?;
        let body = Body::Set {
            member: p,
            role: None,
            wrap: None,
            rotate: Some(rot),
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    /// Who may note this person (🔒/open-door layer 0): `None` is
    /// anyone, `Some(roster)` only that roster's members. Signed on the
    /// person roster by this device.
    pub fn set_notes(&self, from: Option<&str>, at: u64) -> R<String> {
        let me = self.me()?.to_string();
        let ro = self.ro(&me)?;
        Self::out(self.sign(ro.next(at, Body::Notes { from: from.map(str::to_string) }))?)
    }

    /// `access`: 'none' | 'read' | 'write'.
    pub fn set_public(&self, page: &str, access: &str, at: u64) -> R<String> {
        let ro = self.ro(page)?;
        let access = match access {
            "none" => Access::None,
            "read" => Access::Read,
            "write" => Access::Write,
            _ => return Err(format!("bad access {access}")),
        };
        let was = ro.access_now();
        let body = if access == Access::None && was >= Access::Read {
            Body::Public {
                access,
                open: None,
                rotate: Some(self.rotation(page, None, Some(false))?),
            }
        } else if access >= Access::Read {
            Body::Public {
                access,
                open: Some(b64(&self.current(page)?)),
                rotate: None,
            }
        } else {
            Body::Public {
                access,
                open: None,
                rotate: None,
            }
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    pub fn rotate(&self, id: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        let body = if ro.kind == Kind::Person {
            Body::Rotate {
                key: self.person_rotation(None, None)?,
            }
        } else {
            Body::Rotate {
                key: self.rotation(id, None, None)?,
            }
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    pub fn ban(&self, page: &str, person: &str, ban: bool, at: u64) -> R<String> {
        let ro = self.ro(page)?;
        let body = if ban {
            Body::Ban {
                person: person.into(),
            }
        } else {
            Body::Unban {
                person: person.into(),
            }
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    pub fn wipe(&self, page: &str, before: u64, at: u64) -> R<String> {
        let ro = self.ro(page)?;
        Self::out(self.sign(ro.next(at, Body::Wipe { before }))?)
    }

    /// Set `page`'s stage delay (seconds; 0 off), admins only.
    pub fn set_stage(&self, page: &str, delay: u32, at: u64) -> R<String> {
        let ro = self.ro(page)?;
        Self::out(self.sign(ro.next(at, Body::Stage { delay }))?)
    }

    /// Leave `id`: this person signs their own removal (no rotation).
    pub fn leave(&self, id: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        Self::out(self.sign(ro.next(at, Body::Leave {}))?)
    }

    pub fn delete(&self, id: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        Self::out(self.sign(ro.next(at, Body::Delete {}))?)
    }

    /// A bearer link on a page or group (`role` 'read'|'write', `bot` false)
    /// or on this person (`role` '', a pairing link whose `bot` stamp forces
    /// the paired device's immutable `bot` flag). Returns `{link, secret, op}`;
    /// `exp` 0 never expires, `uses` 0 is unlimited.
    pub fn add_link(
        &mut self,
        id: &str,
        role: &str,
        exp: u64,
        uses: u32,
        bot: bool,
        at: u64,
    ) -> R<String> {
        let ro = self.ro(id)?;
        let link = IdentityKey::generate();
        let lid = link.device_id();
        let to = Recipient::ed(Principal::Link(lid.clone()).slot(), &lid).map_err(e)?;
        let (role, cur) = if ro.kind == Kind::Person {
            (
                None,
                self.my_boxes()?
                    .get(&ro.key().epoch)
                    .copied()
                    .ok_or("box epoch not held")?,
            )
        } else {
            (Some(role_of(role)?), self.current(id)?)
        };
        let wrap = wrap_for(id, ro.key().epoch, &to, &cur).map_err(e)?;
        let op = self.sign(ro.next(
            at,
            Body::AddLink {
                link: lid.clone(),
                role,
                exp,
                uses,
                wrap,
                bot,
            },
        ))?;
        let secret = hex_lower(&link.seed_bytes());
        self.links.insert(lid.clone(), link);
        Ok(json!({"link": lid, "secret": secret, "op": op}).to_string())
    }

    pub fn remove_link(&self, id: &str, link: &str, at: u64) -> R<String> {
        let ro = self.ro(id)?;
        let rotate = if ro.kind == Kind::Person {
            None
        } else {
            Some(self.rotation(id, Some(&Principal::Link(link.into())), None)?)
        };
        Self::out(self.sign(ro.next(
            at,
            Body::RemoveLink {
                link: link.into(),
                rotate,
            },
        ))?)
    }

    /// The member links of `id` that no longer grant at `at` (expired or
    /// used up), as a JSON array of link ids: an admin removes each with
    /// `remove_link` (privacy G5).
    pub fn dead_links(&self, id: &str, at: u64) -> R<String> {
        serde_json::to_string(&self.ro(id)?.dead_links(at)).map_err(e)
    }

    /// The persons who joined `id` through `link` and are members still,
    /// a JSON array: "revoke the link and its redeemers" (privacy G6).
    pub fn link_redeemers(&self, id: &str, link: &str) -> R<String> {
        serde_json::to_string(&self.ro(id)?.redeemers(link)).map_err(e)
    }

    /// Redeem a page or group link for this person: the link signs, and
    /// wraps the key to this person.
    pub fn redeem(&mut self, id: &str, link_secret: &str, at: u64) -> R<String> {
        let lid = self.hold_link(link_secret)?;
        let me = self.me()?.to_string();
        let ro = self.ro(id)?;
        let cur = self.current(id)?;
        let to = Recipient::member(&Principal::Person(me.clone()), &self.rosters).map_err(e)?;
        let wrap = wrap_for(id, ro.key().epoch, &to, &cur).map_err(e)?;
        let link = self.links.get(&lid).expect("just held");
        let op = ro
            .next(
                at,
                Body::Redeem {
                    link: lid.clone(),
                    person: me,
                    wrap,
                },
            )
            .sign(Signer::Link { link: lid }, link);
        Self::out(op)
    }

    /// Add another device to this person (signed by this device, or the
    /// keycard), stamping `bot` immutably onto the device key.
    pub fn add_device(&self, device: &str, name: &str, bot: bool, at: u64) -> R<String> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        let cur = self
            .my_boxes()?
            .get(&ro.key().epoch)
            .copied()
            .ok_or("box epoch not held")?;
        let to = Recipient::ed(device_slot(device), device).map_err(e)?;
        let wrap = wrap_for(me, ro.key().epoch, &to, &cur).map_err(e)?;
        let body = Body::AddDevice {
            device: device.into(),
            name: name.into(),
            wrap,
            bot,
        };
        Self::out(self.sign(ro.next(at, body))?)
    }

    /// Permanently kill a controlled bot person (`Body::Delete {}`),
    /// signed by this human controller's device.
    pub fn kill_bot(&self, bot_person: &str, at: u64) -> R<String> {
        let ro = self.ro(bot_person)?;
        Self::out(self.sign(ro.next(at, Body::Delete {}))?)
    }

    /// A person's next box epoch: wrapped to its devices (minus one
    /// being removed) and its keycard (or a new keycard).
    fn person_rotation(&self, minus: Option<&str>, new_keycard: Option<&str>) -> R<KeyEpoch> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        let keycard = new_keycard
            .map(str::to_string)
            .or_else(|| ro.keycard().map(str::to_string))
            .ok_or("no keycard")?;
        let mut to: Vec<Recipient> = ro
            .devices()
            .filter(|d| Some(d.as_str()) != minus)
            .map(|d| {
                let mut r = Recipient::ed(device_slot(d), d)?;
                if let Some(k) = ro.device_crypto(d) {
                    if let Ok(raw) = unhex(&k.hybrid) {
                        if let Ok(h) = <[u8; literate_seal::hybrid::PUBLIC_KEY_LEN]>::try_from(raw) {
                            r.hybrid = Some(h);
                        }
                    }
                }
                Ok(r)
            })
            .collect::<Result<_, literate_seal::Error>>()
            .map_err(e)?;
        let mut card_recipient = Recipient::ed(keycard_slot(&keycard), &keycard).map_err(e)?;
        if let Some(k) = ro.device_crypto(&keycard) {
            if let Ok(raw) = unhex(&k.hybrid) {
                if let Ok(h) = <[u8; literate_seal::hybrid::PUBLIC_KEY_LEN]>::try_from(raw) {
                    card_recipient.hybrid = Some(h);
                }
            }
        }
        to.push(card_recipient);
        let bk = BoxKey::mint(ro.key().epoch + 1);
        make_epoch(
            me,
            bk.epoch,
            bk.secret(),
            Some(bk.public()),
            &to,
            &history_of(&self.my_boxes()?),
            false,
        )
        .map_err(e)
    }

    pub fn remove_device(&self, device: &str, at: u64) -> R<String> {
        let me = self.me()?;
        let ro = self.ro(me)?;
        let key = self.person_rotation(Some(device), None)?;
        Self::out(self.sign(ro.next(
            at,
            Body::RemoveDevice {
                device: device.into(),
                key,
            },
        ))?)
    }

    /// Join `person` as this device through a pairing link: the link's
    /// wrap opens the box, the link signs `add_device` for this device.
    pub fn pair(&mut self, person: &str, link_secret: &str, name: &str, at: u64) -> R<String> {
        let lid = self.hold_link(link_secret)?;
        let ro = self.ro(person)?;
        let l = ro.links().get(&lid).ok_or("no such link")?;
        let held = l.wrap.as_ref().ok_or("link has no wrap")?;
        let link = self.links.get(&lid).expect("just held");
        let slot = Principal::Link(lid.clone()).slot();
        let cur = boxkey::open32(
            &link.x_secret(),
            held,
            &roster::slot_aad(person, ro.key().epoch, &slot),
        )
        .map_err(e)?;
        let to = Recipient::ed(device_slot(&self.device_id()), &self.device_id()).map_err(e)?;
        let wrap = wrap_for(person, ro.key().epoch, &to, &cur).map_err(e)?;
        let body = Body::AddDevice {
            device: self.device_id(),
            name: name.into(),
            wrap,
            bot: l.bot,
        };
        let op = ro.next(at, body).sign(Signer::Link { link: lid }, link);
        self.person = Some(person.to_string());
        Self::out(op)
    }

    /// Recover `person` with its keycard: the keycard signs `add_device` for
    /// this device (and stays held until forgotten).
    pub fn recover(&mut self, person: &str, keycard_hex: &str, name: &str, at: u64) -> R<String> {
        let keycard = key_of(keycard_hex)?;
        let ro = self.ro(person)?;
        if ro.keycard() != Some(keycard.device_id().as_str()) {
            return Err("that keycard isn't this person's".into());
        }
        let cur = secrets_via(
            ro,
            &keycard_slot(&keycard.device_id()),
            &ed_opener(&keycard),
        )
        .map_err(e)?;
        let cur = cur
            .get(&ro.key().epoch)
            .copied()
            .ok_or("box epoch not held")?;
        let to = Recipient::ed(device_slot(&self.device_id()), &self.device_id()).map_err(e)?;
        let wrap = wrap_for(person, ro.key().epoch, &to, &cur).map_err(e)?;
        let body = Body::AddDevice {
            device: self.device_id(),
            name: name.into(),
            wrap,
            bot: ro.is_bot_person(),
        };
        let op = ro.next(at, body).sign(
            Signer::Keycard {
                keycard: keycard.device_id(),
            },
            &keycard,
        );
        self.person = Some(person.to_string());
        self.keycard = Some(keycard);
        Self::out(op)
    }

    /// Replace the keycard (signed by the held keycard). Returns `{keycard, op}`
    /// with the new keycard's secret.
    pub fn rotate_keycard(&mut self, at: u64) -> R<String> {
        let me = self.me()?.to_string();
        let keycard = self.keycard.clone().ok_or("the keycard isn't held here")?;
        let ro = self.ro(&me)?;
        let next = IdentityKey::generate();
        let key = self.person_rotation(None, Some(&next.device_id()))?;
        let op = ro
            .next(
                at,
                Body::RotateCard {
                    keycard: next.device_id(),
                    key,
                },
            )
            .sign(
                Signer::Keycard {
                    keycard: keycard.device_id(),
                },
                &keycard,
            );
        let hex = hex_lower(&next.seed_bytes());
        self.keycard = Some(next);
        Ok(json!({"keycard": hex, "op": op}).to_string())
    }

    // ── envelopes ──────────────────────────────────────────────────

    /// Seal a CRDT delta for `page` at its current epoch, citing this
    /// device's person seq and the page seq it may write at.
    /// Seal `delta` for `page` with `claims` for the peers it carries
    /// ops under (docs/crdt-trust.md).
    pub fn seal(&self, page: &str, claims: &[Claim], delta: &[u8]) -> R<Vec<u8>> {
        let me = self.me()?;
        let pro = self.ro(me)?;
        let ro = self.ro(page)?;
        let role = ro.role_of(me, &self.rosters);
        // Access through a group: cite the group that grants the most,
        // a moderator in both a community's members group (write) and its
        // moderators group (admin) signs as an admin, so their deletes count.
        let direct = ro.role_now(&Principal::Person(me.to_string()));
        let via = if direct == Some(Role::Admin) {
            None
        } else {
            ro.members_now()
                .filter(|(_, r)| *r >= Role::Write && Some(*r) > direct)
                .filter_map(|(p, r)| match p {
                    Principal::Group(g) => self
                        .rosters
                        .get(g)
                        .filter(|gr| gr.role_now(&Principal::Person(me.to_string())).is_some())
                        .map(|gr| (r, (g.clone(), gr.seq()))),
                    _ => None,
                })
                .max_by_key(|(r, _)| *r)
                .map(|(_, v)| v)
        };
        if role < Some(Role::Write) {
            return Err("not a writer".into());
        }
        let cite = Cite {
            person: me.to_string(),
            as_of: pro.seq(),
            roster: ro.seq(),
            via,
        };
        let key = PageKey {
            epoch: ro.key().epoch,
            key: self.current(page)?,
        };
        let pt = authorship::frame(claims, delta).map_err(e)?;
        if self.signature_mode == "pq" {
            let envs = envelope::seal_v3_batch(&key, page, &self.dev, &cite, &[&pt], &self.batch_key()).map_err(e)?;
            return Ok(envs.into_iter().next().expect("one item"));
        }
        envelope::seal_v3_classical(&key, page, &self.dev, &cite, &pt).map_err(e)
    }

    /// Seal several framed plaintext parts as one batch-signed v3 batch.
    /// Each tuple is `(claims, delta)`; framing happens here, so the item
    /// hash covers exactly the plaintext that will be encrypted.
    pub fn seal_batch(&self, page: &str, items: &[(Vec<Claim>, Vec<u8>)]) -> R<Vec<Vec<u8>>> {
        if items.is_empty() {
            return Err("empty write batch".into());
        }
        let me = self.me()?;
        let pro = self.ro(me)?;
        let ro = self.ro(page)?;
        if ro.role_of(me, &self.rosters) < Some(Role::Write) {
            return Err("not a writer".into());
        }
        let direct = ro.role_now(&Principal::Person(me.to_string()));
        let via = if direct == Some(Role::Admin) {
            None
        } else {
            ro.members_now()
                .filter(|(_, r)| *r >= Role::Write && Some(*r) > direct)
                .filter_map(|(p, r)| match p {
                    Principal::Group(g) => self
                        .rosters
                        .get(g)
                        .filter(|gr| gr.role_now(&Principal::Person(me.to_string())).is_some())
                        .map(|gr| (r, (g.clone(), gr.seq()))),
                    _ => None,
                })
                .max_by_key(|(r, _)| *r)
                .map(|(_, v)| v)
        };
        let cite = Cite {
            person: me.to_string(),
            as_of: pro.seq(),
            roster: ro.seq(),
            via,
        };
        let key = PageKey {
            epoch: ro.key().epoch,
            key: self.current(page)?,
        };
        let mut pts = Vec::with_capacity(items.len());
        for (claims, delta) in items {
            pts.push(authorship::frame(claims, delta).map_err(e)?);
        }
        let refs: Vec<&[u8]> = pts.iter().map(Vec::as_slice).collect();
        if self.signature_mode == "pq" {
            return envelope::seal_v3_batch(&key, page, &self.dev, &cite, &refs, &self.batch_key()).map_err(e);
        }
        refs.iter()
            .map(|pt| envelope::seal_v3_classical(&key, page, &self.dev, &cite, pt).map_err(e))
            .collect()
    }

    /// This device's peer id for nonce `n`, what a page instance
    /// authors under so its writes can claim their ops.
    pub fn peer_of(&self, n: &[u8]) -> u64 {
        authorship::peer_of(&self.device_id(), n)
    }

    /// Verify and open an envelope from `page`'s log: the cited state is
    /// checked against held rosters (`need <id>` when the writer's person
    /// isn't held), then it decrypts with the epoch's key and its claims
    /// are checked against the signing device. The caller imports
    /// `delta` only if every peer it carries is in `peers`, unless the
    /// writer was an admin.
    pub fn open(&self, page: &str, env: &[u8]) -> R<Opened> {
        let ro = self.ro(page)?;
        // Check cited page/person/group roster availability BEFORE verifying
        // the signature: PQ batch-signed envelopes look up their ML-DSA key in
        // the author's person roster at `cite.as_of`, so an unfetched or stale
        // person roster must report `need <id>` (parking until watched) rather
        // than failing permanently with `batch signing key unknown`.
        let raw_head = envelope::peek_head(env).map_err(e)?;
        if raw_head.cite.roster > ro.seq() || raw_head.epoch > ro.key().epoch {
            return Err(format!("need {page}"));
        }
        match self.rosters.get(&raw_head.cite.person) {
            None => return Err(format!("need {}", raw_head.cite.person)),
            Some(pro) if raw_head.cite.as_of > pro.seq() => {
                return Err(format!("need {}", raw_head.cite.person));
            }
            _ => {}
        }
        if let Some((g, g_seq)) = &raw_head.cite.via {
            match self.rosters.get(g) {
                None => return Err(format!("need {g}")),
                Some(gro) if *g_seq > gro.seq() => return Err(format!("need {g}")),
                _ => {}
            }
        }
        let (head, _) = envelope::check_with(page, env, |person, device, as_of| {
            self.batch_key_for(person, device, as_of)
        })
        .map_err(e)?;
        roster::authorize(ro, &head, &self.rosters, Mode::Replay).map_err(e)?;
        let ks = self.reach(page, 0)?;
        let k = ks.get(&head.epoch).ok_or("epoch key not held")?;
        let (pt, head) = envelope::open_with(
            &PageKey {
                epoch: head.epoch,
                key: *k,
            },
            page,
            env,
            |person, device, as_of| self.batch_key_for(person, device, as_of),
        )
        .map_err(e)?;
        let (claims, delta) = authorship::unframe(&pt).map_err(e)?;
        let device = head.device_id();
        let peers = authorship::claimed(&device, &claims).map_err(e)?;
        let c = &head.cite;
        let admin = authorship::admin_at(
            ro,
            &c.person,
            c.roster,
            c.via.as_ref().map(|(g, s)| (g.as_str(), *s)),
            &self.rosters,
        );
        Ok(Opened {
            delta: delta.to_vec(),
            person: c.person.clone(),
            device,
            peers,
            admin,
        })
    }

    // ── handles, names, posts ──────────────────────────────────────

    pub fn sign_handle(&self, handle: &str, seq: u64, released: bool) -> R<String> {
        let me = self.me()?;
        let h = literate_names::canon_handle(handle).ok_or("not a handle")?;
        let as_of = self.ro(me)?.seq();
        serde_json::to_string(&Handle::sign(&h, me, seq, released, &self.dev, as_of)).map_err(e)
    }

    pub fn sign_name(&self, name: &str, page: &str, seq: u64) -> R<String> {
        let me = self.me()?;
        let n = literate_names::canon_name(name).ok_or("not a page name")?;
        let as_of = self.ro(me)?.seq();
        serde_json::to_string(&Name::sign(me, &n, page, seq, &self.dev, as_of)).map_err(e)
    }

    /// A jacks transaction signed by this device for this person. `from`
    /// is the payer, this person, except for a payee's `void` (a refund),
    /// where it is the hold's payer; `""` means this person. `hold` names
    /// the hold a `post` or `void` settles; `timeout` (seconds) is for a
    /// `hold` only. The id is the caller's: keep it to retry the same
    /// transaction. r[impl ledger.transaction]
    #[allow(clippy::too_many_arguments)]
    pub fn sign_tx(
        &self,
        id: &str,
        kind: &str,
        from: &str,
        to: &str,
        amount: u64,
        hold: &str,
        timeout: u64,
        memo: &str,
    ) -> R<String> {
        let me = self.me()?;
        let kind = match kind {
            "pay" => TxKind::Pay,
            "hold" => TxKind::Hold,
            "post" => TxKind::Post,
            "void" => TxKind::Void,
            _ => return Err("not a transaction kind".into()),
        };
        let from = if from.is_empty() { me } else { from };
        let as_of = self.ro(me)?.seq();
        serde_json::to_string(&Tx::sign(
            id, kind, from, to, amount, hold, timeout, memo, me, &self.dev, as_of,
        ))
        .map_err(e)
    }

    /// Is a handle record signed by a device of its person (as far as the
    /// held rosters show)?
    pub fn check_handle(&self, json: &str) -> bool {
        serde_json::from_str::<Handle>(json)
            .ok()
            .is_some_and(|h| literate_names::check_handle(&h, &self.rosters, Mode::Replay).is_ok())
    }

    pub fn check_name(&self, json: &str) -> bool {
        serde_json::from_str::<Name>(json)
            .ok()
            .is_some_and(|n| literate_names::check_name(&n, &self.rosters, Mode::Replay).is_ok())
    }

    /// A `check_handle` per record of a JSON array, as a JSON `[bool]`,
    /// one wasm crossing for a whole `handles` answer.
    pub fn check_handles(&self, json: &str) -> String {
        let recs: Vec<Handle> = serde_json::from_str(json).unwrap_or_default();
        serde_json::to_string(
            &recs
                .iter()
                .map(|h| literate_names::check_handle(h, &self.rosters, Mode::Replay).is_ok())
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into())
    }

    /// A `check_name` per record of a JSON array, as a JSON `[bool]`,
    /// one wasm crossing for a whole `names` answer.
    pub fn check_names(&self, json: &str) -> String {
        let recs: Vec<Name> = serde_json::from_str(json).unwrap_or_default();
        serde_json::to_string(
            &recs
                .iter()
                .map(|n| literate_names::check_name(n, &self.rosters, Mode::Replay).is_ok())
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into())
    }

    /// Seal a note to `to`'s current box key.
    pub fn seal_post(&self, to: &str, pt: &[u8]) -> R<String> {
        let ro = self.ro(to)?;
        let r = Recipient::boxed(String::new(), ro).map_err(e)?;
        if let Some(hybrid) = &r.hybrid {
            return boxkey::seal_hybrid(hybrid, r.epoch, pt, &post_aad(to)).map_err(e);
        }
        boxkey::seal(&r.public, r.epoch, pt, &post_aad(to)).map_err(e)
    }

    /// Open a note to this person.
    pub fn open_post(&self, body: &str) -> R<Vec<u8>> {
        let me = self.me()?;
        let ep = boxkey::wrap_epoch(body).map_err(e)?;
        let boxes = self.my_boxes()?;
        let s = boxes.get(&ep).ok_or("box epoch not held")?;
        if boxkey::is_hybrid(body) {
            return boxkey::open_hybrid(&literate_seal::hybrid::box_key(s).map_err(e)?, body, &post_aad(me)).map_err(e);
        }
        boxkey::open(&StaticSecret::from(*s), body, &post_aad(me)).map_err(e)
    }

    // ── channel objects ────────────────────────────────────────────

    /// Sign a channel object for this person (docs/channels.md).
    /// `value` is plaintext when `to` is empty, else ciphertext from
    /// `seal_value` at `epoch`. Channel names canonicalize (`#` drops,
    /// lowercase); the object id keeps its case.
    /// r[impl chan.object]
    pub fn sign_obj(
        &self,
        id: &str,
        chans: &[String],
        to: &str,
        epoch: u32,
        seq: u64,
        gone: bool,
        value: &str,
    ) -> R<String> {
        let me = self.me()?;
        let id = literate_names::canon_obj_id(id).ok_or("not an object id")?;
        let cs = chans
            .iter()
            .map(|c| literate_names::canon_channel(c).ok_or_else(|| format!("bad channel {c}")))
            .collect::<R<Vec<String>>>()?;
        if !to.is_empty() {
            self.ro(to)?;
        }
        let as_of = self.ro(me)?.seq();
        serde_json::to_string(&Obj::sign(
            me, &id, &cs, to, epoch, seq, gone, value, &self.dev, as_of,
        ))
        .map_err(e)
    }

    /// A `check_obj` per record of a JSON array, as a JSON `[bool]`,
    /// one wasm crossing for a whole `objects` answer.
    pub fn check_objs(&self, json: &str) -> String {
        let recs: Vec<Obj> = serde_json::from_str(json).unwrap_or_default();
        serde_json::to_string(
            &recs
                .iter()
                .map(|o| literate_names::check_obj(o, &self.rosters, Mode::Replay).is_ok())
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into())
    }

    /// Seal a channel object's value to roster `to`'s current epoch,
    /// `{ct, epoch}` JSON. Members of `to` now and at any later epoch
    /// open it; the host stores ciphertext and metadata only.
    /// r[impl chan.sealed]
    pub fn seal_value(&self, to: &str, pt: &[u8]) -> R<String> {
        let ro = self.ro(to)?;
        let epoch = ro.key().epoch;
        let secret = self.current(to)?;
        let ct = objval::seal(&secret, to, pt).map_err(e)?;
        Ok(json!({"ct": ct, "epoch": epoch}).to_string())
    }

    /// Open a `seal_value` ciphertext, tries every epoch secret this
    /// keyring reaches on `to`, so an object sealed before a key
    /// rotation still opens for a member who was there.
    pub fn open_value(&self, to: &str, ct: &str) -> R<Vec<u8>> {
        for s in self.reach(to, 0)?.values() {
            if let Ok(pt) = objval::open(s, to, ct) {
                return Ok(pt);
            }
        }
        Err("cannot open".into())
    }
}

/// `{ns, name, abs}` for a page reference, or null.
pub fn parse_wire(s: &str) -> String {
    literate_names::parse_wire(s)
        .map(|w| serde_json::to_string(&w).unwrap_or_default())
        .unwrap_or_else(|| "null".into())
}

#[cfg(test)]
mod tests;
