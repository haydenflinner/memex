//! Rosters, who may do what, for persons, groups and pages alike.
//!
//! A roster is an append-only chain of signed [`Op`]s. Each op names its
//! predecessor's hash, so a host can withhold ops but never reorder or
//! edit them; the host serializes appends (an op whose `prev` isn't the
//! head is refused) and every reader replays the chain through the same
//! rules here. `docs/network.md` is the design.
//!
//! - A **person** roster's id is its first keycard's public key. Its
//!   members are devices; its key is an X25519 box keypair per epoch,
//!   wrapped to every device and to the keycard.
//! - A **group** roster lists persons and groups with roles; its key is
//!   a box keypair, wrapped to each member.
//! - A **page** roster lists persons, groups and links with roles; its
//!   key is the symmetric page key, wrapped to each member (and printed
//!   in clear when the page is public).
//!
//! Replay keeps timelines, not just the head state, so "was this device
//! part of this person at seq 12" and "could this person write at page
//! seq 40" have answers. An envelope cites the seqs it was written
//! under, and stays valid after the writer is later removed.

use crate::boxkey::{self, History};
use crate::hybrid;
use crate::identity::{ed_to_x_public, verify_sig, IdentityKey};
use crate::{b64, hex_lower, unb64, unhex, Error, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use x25519_dalek::StaticSecret;

pub const MAX_DEVICES: usize = 32;
pub const MAX_MEMBERS: usize = 4096;
pub const MAX_LINKS: usize = 64;
/// Longest stage delay, seconds.
pub const MAX_STAGE: u32 = 120;
pub const MAX_OPS: usize = 65_536;
pub const MAX_NAME: usize = 64;
/// How far a host lets an op's `at` stray from its own clock.
pub const AT_SKEW_MS: u64 = 10 * 60 * 1000;
/// Group-in-group nesting a membership walk follows.
pub const MAX_DEPTH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    Group,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Read,
    Write,
    Admin,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    None,
    Read,
    Write,
}

/// Anything a group or page roster lists: `p:<person>`, `g:<group>`,
/// `l:<link>`. Each a 64-hex id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Principal {
    Person(String),
    Group(String),
    Link(String),
}

fn is_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Principal {
    pub fn parse(s: &str) -> Result<Self> {
        let (k, id) = s.split_once(':').ok_or(Error::BadFormat("principal"))?;
        if !is_id(id) {
            return Err(Error::BadFormat("principal id"));
        }
        let id = id.to_string();
        match k {
            "p" => Ok(Principal::Person(id)),
            "g" => Ok(Principal::Group(id)),
            "l" => Ok(Principal::Link(id)),
            _ => Err(Error::BadFormat("principal kind")),
        }
    }
    /// The wire form, also the principal's slot in a key epoch's wraps.
    pub fn slot(&self) -> String {
        match self {
            Principal::Person(id) => format!("p:{id}"),
            Principal::Group(id) => format!("g:{id}"),
            Principal::Link(id) => format!("l:{id}"),
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Principal::Person(id) | Principal::Group(id) | Principal::Link(id) => id,
        }
    }
}

impl Serialize for Principal {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.slot())
    }
}

impl<'de> Deserialize<'de> for Principal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Principal::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// A person roster's wrap slots: its devices and its keycard.
pub fn device_slot(device: &str) -> String {
    format!("d:{device}")
}
pub fn keycard_slot(keycard: &str) -> String {
    format!("c:{keycard}")
}

/// One generation of a roster's key, as it rides an op.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyEpoch {
    pub epoch: u32,
    /// Hex X25519 public key, box keys (persons, groups) only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<String>,
    /// Hex X-Wing draft-06 public key derived from the same box secret,
    /// box keys only. Optional while mixed rosters migrate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid: Option<String>,
    /// Slot → wrap ([`boxkey::seal`] form) of this epoch's secret.
    #[serde(default)]
    pub wraps: BTreeMap<String, String>,
    /// Earlier epochs' secrets, sealed under this one ([`boxkey::seal_history`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<String>,
    /// The page key in clear (b64), public pages only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
}

/// A device's post-quantum migration keys, published on its person roster.
/// The Ed25519 device signature on the op binds both public keys to the
/// device; the private seeds are derived on-device from the device secret.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceCrypto {
    /// X-Wing draft-06 public key, hex (1216 bytes encoded).
    pub hybrid: String,
    /// ML-DSA-44 verifying key, hex (1312 bytes encoded).
    pub mldsa: String,
}

/// A device enrolled on a person roster: its display label and an
/// immutable cryptographic stamp of whether this key belongs to a bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub bot: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Body {
    // ---- person rosters
    /// Genesis: the keycard creates the person with one device. `index` is
    /// the id of the person's private index page (their bookshelf),
    /// named here so every device finds it, and so no one else can
    /// create a page under it.
    ///
    /// `bot` stamps the person (and its genesis device) at creation time.
    /// A bot person MUST name its human `controller` (whose devices can
    /// unilaterally kill the bot via `Body::Delete`); a human person has
    /// `bot: false` and `controller: None`.
    // r[impl sec.bot.key-stamp]
    Person {
        keycard: String,
        device: String,
        name: String,
        index: String,
        key: KeyEpoch,
        #[serde(default)]
        bot: bool,
        controller: Option<String>,
    },
    /// `wrap` seals the current box secret to the device. `bot` is
    /// stamped immutably onto the device key at enrollment time.
    AddDevice {
        device: String,
        name: String,
        wrap: String,
        #[serde(default)]
        bot: bool,
    },
    RemoveDevice {
        device: String,
        key: KeyEpoch,
    },
    RotateCard {
        keycard: String,
        key: KeyEpoch,
    },
    /// Publish or replace a device's hybrid-KEM and ML-DSA public keys.
    /// The subject device signs this itself; it is a key binding, not a
    /// permission grant.
    Crypto {
        device: String,
        keys: DeviceCrypto,
    },
    /// Who may note this person (🔒/open-door layer 0): `None` takes
    /// notes from anyone, `Some(roster)` only from persons the keeper
    /// resolves to a member of that group or page roster. The keeper
    /// checks it on every post without reading the post.
    Notes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    // ---- group and page rosters
    Group {
        admin: String,
        key: KeyEpoch,
    },
    Page {
        admin: String,
        key: KeyEpoch,
    },
    /// Add, change, or (`role: None`) remove a member. Adding carries
    /// the member's wrap; removing carries the rotation that locks
    /// them out.
    Set {
        member: Principal,
        role: Option<Role>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrap: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotate: Option<KeyEpoch>,
    },
    Public {
        access: Access,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotate: Option<KeyEpoch>,
    },
    Ban {
        person: String,
    },
    Unban {
        person: String,
    },
    /// Redeem a page or group link: the link adds `person` at its role.
    Redeem {
        link: String,
        person: String,
        wrap: String,
    },
    Wipe {
        before: u64,
    },
    /// Readers hold non-admin writes `delay` seconds before applying
    /// them, so an admin can take one back unseen (0: off), a page
    /// presented live (docs/network.md "Live").
    Stage {
        delay: u32,
    },
    Delete {},
    /// The signer's person leaves: a member signs their own removal. It
    /// carries no rotation, so no member can put a key in a roster. The
    /// keeper stops serving them, and an admin's next rotation locks
    /// them out of new writes.
    Leave {},
    // ---- every kind
    Rotate {
        key: KeyEpoch,
    },
    /// A bearer link. On a person roster `role` is `None` and the link
    /// pairs a device (`AddDevice` signed by the link, forced to carry
    /// the link's `bot` stamp); elsewhere it adds whoever redeems it at
    /// `role` and `bot` must be `false`. `exp` 0 never expires, `uses`
    /// 0 is unlimited.
    AddLink {
        link: String,
        role: Option<Role>,
        exp: u64,
        uses: u32,
        wrap: String,
        #[serde(default)]
        bot: bool,
    },
    RemoveLink {
        link: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotate: Option<KeyEpoch>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Signer {
    /// A device signing for its person. `as_of` is the person roster
    /// seq the device signed under.
    Device {
        device: String,
        person: String,
        as_of: u64,
    },
    Keycard {
        keycard: String,
    },
    Link {
        link: String,
    },
}

impl Signer {
    fn key(&self) -> &str {
        match self {
            Signer::Device { device, .. } => device,
            Signer::Keycard { keycard } => keycard,
            Signer::Link { link } => link,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub roster: String,
    pub seq: u64,
    /// Hash of the op at `seq - 1`; empty on genesis.
    pub prev: String,
    /// Signer's clock, ms. Bounds link expiry.
    pub at: u64,
    pub signer: Signer,
    pub body: Body,
    /// b64 ed25519 signature over [`Op::signed_bytes`].
    pub sig: String,
}

impl Op {
    pub fn signed_bytes(&self) -> Vec<u8> {
        signed_bytes(
            &self.roster,
            self.seq,
            &self.prev,
            self.at,
            &self.signer,
            &self.body,
        )
    }
    /// What the next op's `prev` names.
    pub fn hash(&self) -> String {
        check_sig(self, Mode::Replay).unwrap_or_else(|_| self.hash_bytes(&self.signed_bytes()))
    }
    fn hash_bytes(&self, bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        h.update(self.sig.as_bytes());
        hex_lower(&h.finalize())
    }
}

fn signed_bytes(
    roster: &str,
    seq: u64,
    prev: &str,
    at: u64,
    signer: &Signer,
    body: &Body,
) -> Vec<u8> {
    let mut v = b"lit/roster/1".to_vec();
    for part in [
        roster.as_bytes(),
        seq.to_string().as_bytes(),
        prev.as_bytes(),
        at.to_string().as_bytes(),
        &serde_json::to_vec(signer).expect("signer json"),
        &serde_json::to_vec(body).expect("body json"),
    ] {
        v.push(0);
        v.extend_from_slice(part);
    }
    v
}

/// The AAD a wrap in `slot` of `roster`'s `epoch` is sealed under.
pub fn slot_aad(roster: &str, epoch: u32, slot: &str) -> Vec<u8> {
    format!("lit/slot/1\0{roster}\0{epoch}\0{slot}").into_bytes()
}
pub fn history_aad(roster: &str, epoch: u32) -> Vec<u8> {
    format!("lit/history/1\0{roster}\0{epoch}").into_bytes()
}

/// Looks up the other rosters a verification needs (the signer's
/// person, the groups a member reaches through).
pub trait Resolve {
    fn roster(&self, id: &str) -> Option<&Roster>;
}

impl Resolve for BTreeMap<String, Roster> {
    fn roster(&self, id: &str) -> Option<&Roster> {
        self.get(id)
    }
}

impl Resolve for std::collections::HashMap<String, Roster> {
    fn roster(&self, id: &str) -> Option<&Roster> {
        self.get(id)
    }
}

/// For checks that need no other roster (a person's own chain).
pub struct Alone;
impl Resolve for Alone {
    fn roster(&self, _: &str) -> Option<&Roster> {
        None
    }
}

/// How strictly to check an op. A host appending live checks the
/// signer's clock and that cited state is still current; a reader
/// replaying a chain checks only that each op was valid where it sits.
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Host { now: u64 },
    Replay,
}

/// A value's history over roster seqs: what it was set to, from when.
#[derive(Clone, Debug)]
struct Timeline<T>(Vec<(u64, Option<T>)>);

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Timeline(Vec::new())
    }
}

impl<T> Timeline<T> {
    fn set(&mut self, seq: u64, v: Option<T>) {
        self.0.push((seq, v));
    }
    fn at(&self, seq: u64) -> Option<&T> {
        self.0
            .iter()
            .rev()
            .find(|(s, _)| *s <= seq)
            .and_then(|(_, v)| v.as_ref())
    }
    fn now(&self) -> Option<&T> {
        self.0.last().and_then(|(_, v)| v.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub role: Option<Role>,
    pub exp: u64,
    pub uses: u32,
    pub used: u32,
    pub live: bool,
    /// For person pairing links, forces the enrolled device's `bot` stamp.
    pub bot: bool,
    /// Person links keep their wrap here; page/group links keep theirs
    /// in the key epoch, as members.
    pub wrap: Option<String>,
}

/// A replayed roster: its ops plus the timelines they built.
#[derive(Clone, Debug)]
pub struct Roster {
    pub id: String,
    pub kind: Kind,
    ops: Vec<Op>,
    seq: u64,
    head: String,
    at: u64,
    keycard: Timeline<String>,
    devices: BTreeMap<String, Timeline<DeviceInfo>>,
    crypto: BTreeMap<String, Timeline<DeviceCrypto>>,
    /// Immutable genesis stamp for person rosters: `true` iff this
    /// person is a controlled bot.
    bot: bool,
    /// Human controller person id for a bot person (`Some` iff `bot`).
    controller: Option<String>,
    members: BTreeMap<Principal, Timeline<Role>>,
    access: Timeline<Access>,
    bans: BTreeMap<String, Timeline<()>>,
    links: BTreeMap<String, Link>,
    key: KeyEpoch,
    epochs: Timeline<u32>,
    pub wipe_before: u64,
    /// The stage delay in seconds (0: off). `Body::Stage`.
    pub stage: u32,
    pub deleted: bool,
    deleted_at: Option<u64>,
    /// A person's note policy, `Body::Notes`: `None` is anyone, else the
    /// roster whose members may note them.
    pub notes_from: Option<String>,
}

fn refuse<T>(why: &'static str) -> Result<T> {
    Err(Error::Refused(why))
}

fn check_wrap(w: &str) -> Result<()> {
    boxkey::wrap_epoch(w).map(|_| ())
}

impl Roster {
    /// Replay a chain from genesis.
    pub fn from_ops(ops: &[Op], r: &dyn Resolve) -> Result<Roster> {
        let first = ops.first().ok_or(Error::Refused("empty chain"))?;
        let mut ro = Roster::genesis(first, r, Mode::Replay)?;
        for op in &ops[1..] {
            ro.append(op.clone(), r, Mode::Replay)?;
        }
        Ok(ro)
    }

    /// Check a genesis op and start a roster from it.
    pub fn genesis(op: &Op, r: &dyn Resolve, mode: Mode) -> Result<Roster> {
        if op.seq != 0 || !op.prev.is_empty() {
            return refuse("genesis must be seq 0 with no prev");
        }
        if !is_id(&op.roster) {
            return refuse("roster id must be 64 hex");
        }
        check_clock(op, mode)?;
        let head = check_sig(op, mode)?;
        let kind = match &op.body {
            Body::Person { .. } => Kind::Person,
            Body::Group { .. } => Kind::Group,
            Body::Page { .. } => Kind::Page,
            _ => return refuse("not a genesis op"),
        };
        let mut ro = Roster {
            id: op.roster.clone(),
            kind,
            ops: Vec::new(),
            seq: 0,
            head: String::new(),
            at: op.at,
            keycard: Timeline::default(),
            devices: BTreeMap::new(),
            crypto: BTreeMap::new(),
            bot: false,
            controller: None,
            members: BTreeMap::new(),
            access: Timeline::default(),
            bans: BTreeMap::new(),
            links: BTreeMap::new(),
            key: KeyEpoch::default(),
            epochs: Timeline::default(),
            wipe_before: 0,
            stage: 0,
            deleted: false,
            deleted_at: None,
            notes_from: None,
        };
        match &op.body {
            Body::Person {
                keycard,
                device,
                name,
                index,
                key,
                bot,
                controller,
            } => {
                if !is_id(index) || index == keycard {
                    return refuse("bad index page id");
                }
                if *keycard != op.roster {
                    return refuse("a person's id is its first keycard");
                }
                if op.signer
                    != (Signer::Keycard {
                        keycard: keycard.clone(),
                    })
                {
                    return refuse("the keycard signs a person's genesis");
                }
                if !is_id(device) || name.chars().count() > MAX_NAME {
                    return refuse("bad device");
                }
                if *bot {
                    let Some(ctrl) = controller else {
                        return refuse("bot person requires a controller");
                    };
                    if !is_id(ctrl) || ctrl == keycard {
                        return refuse("bad controller");
                    }
                    if let Mode::Host { .. } = mode {
                        let Some(cp) = r.roster(ctrl) else {
                            return refuse("unknown controller");
                        };
                        if cp.kind != Kind::Person || cp.is_bot_person() || cp.deleted {
                            return refuse("controller must be a human person");
                        }
                    }
                } else if controller.is_some() {
                    return refuse("only a bot person has a controller");
                }
                let slots: BTreeSet<String> = [device_slot(device), keycard_slot(keycard)].into();
                check_epoch(key, 0, true, &slots, false)?;
                ro.bot = *bot;
                ro.controller = controller.clone();
                ro.keycard.set(0, Some(keycard.clone()));
                ro.devices.entry(device.clone()).or_default().set(
                    0,
                    Some(DeviceInfo {
                        name: name.clone(),
                        bot: *bot,
                    }),
                );
                ro.set_key(0, key.clone());
            }
            Body::Group { admin, key } | Body::Page { admin, key } => {
                let Signer::Device {
                    device,
                    person,
                    as_of,
                } = &op.signer
                else {
                    return refuse("a device of the admin signs genesis");
                };
                if person != admin {
                    return refuse("the admin signs genesis");
                }
                device_of(r, person, device, *as_of, mode)?;
                let slots: BTreeSet<String> = [Principal::Person(admin.clone()).slot()].into();
                check_epoch(key, 0, kind == Kind::Group, &slots, false)?;
                ro.members
                    .entry(Principal::Person(admin.clone()))
                    .or_default()
                    .set(0, Some(Role::Admin));
                ro.access.set(0, Some(Access::None));
                ro.set_key(0, key.clone());
            }
            _ => unreachable!(),
        }
        ro.head = head;
        ro.ops.push(op.clone());
        Ok(ro)
    }

    /// Check `op` against the head and apply it. A refused op leaves
    /// the roster exactly as it was.
    pub fn append(&mut self, op: Op, r: &dyn Resolve, mode: Mode) -> Result<()> {
        // Apply to a copy without the op list (the one big field), and
        // commit only once every rule has passed.
        let ops = std::mem::take(&mut self.ops);
        let mut next = self.clone();
        self.ops = ops;
        next.apply(&op, r, mode)?;
        next.ops = std::mem::take(&mut self.ops);
        next.ops.push(op);
        *self = next;
        Ok(())
    }

    fn apply(&mut self, op: &Op, r: &dyn Resolve, mode: Mode) -> Result<()> {
        if self.deleted {
            return refuse("roster deleted");
        }
        if op.roster != self.id {
            return refuse("wrong roster");
        }
        if op.seq != self.seq() + 1 || op.prev != self.head {
            return refuse("not the next op");
        }
        if self.seq as usize + 1 >= MAX_OPS {
            return refuse("roster full");
        }
        check_clock(op, mode)?;
        let head = check_sig(op, mode)?;
        let seq = op.seq;
        match self.kind {
            Kind::Person => self.apply_person(op, seq, r, mode)?,
            Kind::Group | Kind::Page => self.apply_shared(op, seq, r, mode)?,
        }
        self.seq = seq;
        self.at = op.at;
        self.head = head;
        Ok(())
    }

    fn apply_person(&mut self, op: &Op, seq: u64, r: &dyn Resolve, mode: Mode) -> Result<()> {
        // Who's signing: the keycard, a current device, a human controller
        // device (for a bot person's E-Stop), or a pairing link.
        let (by_keycard, by_bot, by_controller, link_bot) = match &op.signer {
            Signer::Keycard { keycard } => {
                if self.keycard.now() != Some(keycard) {
                    return refuse("not the current keycard");
                }
                (true, false, false, None)
            }
            Signer::Device {
                device,
                person,
                as_of,
            } => {
                if *person == self.id {
                    if *as_of != self.seq() || !self.has_device(device) {
                        return refuse("not a current device");
                    }
                    (false, self.is_bot_device(device), false, None)
                } else if self.controller.as_deref() == Some(person.as_str()) {
                    device_of(r, person, device, *as_of, mode)?;
                    let ctrl = r.roster(person).expect("checked by device_of");
                    if ctrl.is_bot_device_at(device, *as_of) {
                        return refuse("bot device cannot act as controller");
                    }
                    (false, false, true, None)
                } else {
                    return refuse("not a current device");
                }
            }
            Signer::Link { link } => {
                let Body::AddDevice { .. } = op.body else {
                    return refuse("a link only pairs a device");
                };
                let (_, lbot) = self.spend_link(link, op.at)?;
                (false, false, false, Some(lbot))
            }
        };
        if by_controller && !matches!(op.body, Body::Delete {}) {
            return refuse("controller may only delete a bot person");
        }
        match &op.body {
            Body::AddDevice {
                device,
                name,
                wrap,
                bot,
            } => {
                if !is_id(device) || self.has_device(device) || Some(device) == self.keycard.now() {
                    return refuse("bad device");
                }
                if self.bot && !*bot {
                    return refuse("bot person devices must be bots");
                }
                if by_bot && !*bot {
                    return refuse("bot device cannot add a non-bot device");
                }
                if let Some(lbot) = link_bot {
                    if *bot != lbot {
                        return refuse("pairing link bot stamp mismatch");
                    }
                }
                if self.devices().count() >= MAX_DEVICES {
                    return refuse("too many devices");
                }
                if name.chars().count() > MAX_NAME {
                    return refuse("name too long");
                }
                check_wrap(wrap)?;
                self.devices.entry(device.clone()).or_default().set(
                    seq,
                    Some(DeviceInfo {
                        name: name.clone(),
                        bot: *bot,
                    }),
                );
                self.key.wraps.insert(device_slot(device), wrap.clone());
            }
            Body::RemoveDevice { device, key } => {
                if !self.has_device(device) {
                    return refuse("not a device");
                }
                let keycard = self.keycard.now().expect("person has a keycard").clone();
                let mut slots: BTreeSet<String> = self
                    .devices()
                    .filter(|d| *d != device)
                    .map(|d| device_slot(d))
                    .collect();
                slots.insert(keycard_slot(&keycard));
                check_epoch(key, self.key.epoch + 1, true, &slots, false)?;
                self.devices
                    .get_mut(device)
                    .expect("checked")
                    .set(seq, None);
                self.rotate_person(seq, key.clone());
            }
            Body::RotateCard { keycard, key } => {
                if !by_keycard {
                    return refuse("only the keycard replaces the keycard");
                }
                if !is_id(keycard)
                    || Some(keycard) == self.keycard.now()
                    || self.has_device(keycard)
                {
                    return refuse("bad keycard");
                }
                let mut slots: BTreeSet<String> = self.devices().map(|d| device_slot(d)).collect();
                slots.insert(keycard_slot(keycard));
                check_epoch(key, self.key.epoch + 1, true, &slots, false)?;
                self.keycard.set(seq, Some(keycard.clone()));
                self.rotate_person(seq, key.clone());
            }
            Body::Rotate { key } => {
                let keycard = self.keycard.now().expect("person has a keycard").clone();
                let mut slots: BTreeSet<String> = self.devices().map(|d| device_slot(d)).collect();
                slots.insert(keycard_slot(&keycard));
                check_epoch(key, self.key.epoch + 1, true, &slots, false)?;
                self.rotate_person(seq, key.clone());
            }
            Body::AddLink {
                link,
                role,
                exp,
                uses,
                wrap,
                bot,
            } => {
                if role.is_some() {
                    return refuse("a person link pairs devices; it has no role");
                }
                if self.bot && !*bot {
                    return refuse("bot person links must pair bots");
                }
                if by_bot && !*bot {
                    return refuse("bot device cannot create a non-bot pairing link");
                }
                self.add_link(link, None, *exp, *uses, wrap, *bot, true)?;
            }
            Body::RemoveLink { link, rotate } => {
                if rotate.is_some() {
                    return refuse("a person link removal doesn't rotate");
                }
                self.kill_link(link)?;
            }
            Body::Crypto { device, keys } => {
                let by_device = matches!(&op.signer, Signer::Device { device: d, person, .. } if d == device && person == &self.id)
                    && self.has_device(device);
                let by_keycard = matches!(&op.signer, Signer::Keycard { keycard } if keycard == device)
                    && self.keycard.now() == Some(device);
                if !is_id(device) || (!by_device && !by_keycard) {
                    return refuse("crypto keys name their signing device or keycard");
                }
                check_crypto_keys(keys)?;
                self.crypto
                    .entry(device.clone())
                    .or_default()
                    .set(seq, Some(keys.clone()));
            }
            // r[impl door.notes.policy]
            Body::Notes { from } => {
                if from.as_deref().is_some_and(|g| !is_id(g) || g == self.id) {
                    return refuse("bad notes roster");
                }
                self.notes_from = from.clone();
            }
            // r[impl sec.bot.estop]
            Body::Delete {} => {
                if !self.bot {
                    return refuse("only a controlled bot person can be deleted");
                }
                if !by_keycard && !by_controller {
                    return refuse("only the keycard or human controller can delete a bot person");
                }
                self.deleted = true;
                self.deleted_at = Some(seq);
            }
            _ => return refuse("not a person op"),
        }
        Ok(())
    }

    fn apply_shared(&mut self, op: &Op, seq: u64, r: &dyn Resolve, mode: Mode) -> Result<()> {
        let page = self.kind == Kind::Page;
        // Every op but a redeem or a leave comes from an admin's device.
        let admin = match &op.signer {
            Signer::Device {
                device,
                person,
                as_of,
            } => {
                device_of(r, person, device, *as_of, mode)?;
                let me = Principal::Person(person.clone());
                if let Body::Leave {} = op.body {
                    if self.role_now(&me).is_none() {
                        return refuse("not a member");
                    }
                    self.members.get_mut(&me).expect("checked").set(seq, None);
                    self.key.wraps.remove(&me.slot());
                    if self.admins_now() == 0 {
                        return refuse("the last admin stays");
                    }
                    return Ok(());
                }
                if self.role_now(&me) != Some(Role::Admin) {
                    return refuse("not an admin");
                }
                Some(person.clone())
            }
            Signer::Link { link } => {
                let Body::Redeem { link: l, .. } = &op.body else {
                    return refuse("a link only redeems");
                };
                if l != link {
                    return refuse("a link redeems itself");
                }
                None
            }
            Signer::Keycard { .. } => return refuse("a keycard signs only its person's roster"),
        };
        match &op.body {
            Body::Set {
                member,
                role,
                wrap,
                rotate,
            } => {
                if matches!(member, Principal::Link(_)) {
                    return refuse("links join through add_link");
                }
                if member.id() == self.id {
                    return refuse("a roster can't contain itself");
                }
                if let Principal::Group(g) = member {
                    if self.kind == Kind::Group && reaches_group(r, g, &self.id, 0) {
                        return refuse("group cycle");
                    }
                }
                let was = self.role_now(member);
                match (was, role) {
                    (None, None) => return refuse("not a member"),
                    (None, Some(_)) => {
                        let Some(w) = wrap else {
                            return refuse("a new member needs a wrap");
                        };
                        check_wrap(w)?;
                        if rotate.is_some() {
                            return refuse("adding doesn't rotate");
                        }
                        if self.members_now().count() >= MAX_MEMBERS {
                            return refuse("too many members");
                        }
                        if let (Mode::Host { .. }, Principal::Person(p)) = (mode, member) {
                            if self.banned(p) {
                                return refuse("banned");
                            }
                        }
                        self.key.wraps.insert(member.slot(), w.clone());
                    }
                    (Some(_), Some(_)) => {
                        if wrap.is_some() || rotate.is_some() {
                            return refuse("a role change carries no keys");
                        }
                    }
                    (Some(_), None) => {
                        let Some(k) = rotate else {
                            return refuse("removing a member rotates the key");
                        };
                        let slots = self.member_slots(Some(member));
                        check_epoch(k, self.key.epoch + 1, !page, &slots, self.open_now())?;
                    }
                }
                self.members
                    .entry(member.clone())
                    .or_default()
                    .set(seq, *role);
                if self.admins_now() == 0 {
                    return refuse("the last admin stays");
                }
                if let (Some(_), None, Some(k)) = (was, role, rotate) {
                    self.set_key(seq, k.clone());
                }
            }
            Body::Public {
                access,
                open,
                rotate,
            } => {
                if !page {
                    return refuse("only pages are public");
                }
                let was = self.access_now();
                let opening = *access >= Access::Read;
                if opening != open.is_some() {
                    return refuse("public read publishes the key; private doesn't");
                }
                if was >= Access::Read && !opening {
                    let Some(k) = rotate else {
                        return refuse("closing a public page rotates the key");
                    };
                    let slots = self.member_slots(None);
                    check_epoch(k, self.key.epoch + 1, false, &slots, false)?;
                    self.set_key(seq, k.clone());
                } else if rotate.is_some() {
                    return refuse("only closing rotates");
                }
                if let Some(o) = open {
                    unb64(o)?;
                    self.key.open = Some(o.clone());
                }
                self.access.set(seq, Some(*access));
            }
            Body::Rotate { key } => {
                let slots = self.member_slots(None);
                check_epoch(key, self.key.epoch + 1, !page, &slots, self.open_now())?;
                self.set_key(seq, key.clone());
            }
            Body::Ban { person } | Body::Unban { person } => {
                // A group's ban keeps a removed member from coming back
                // through its invite links, a community's ban.
                if self.kind == Kind::Person {
                    return refuse("bans are a page's or a group's");
                }
                if !is_id(person) {
                    return refuse("bad person");
                }
                let ban = matches!(op.body, Body::Ban { .. });
                if ban && self.role_now(&Principal::Person(person.clone())) == Some(Role::Admin) {
                    return refuse("an admin can't be banned");
                }
                if ban == self.banned(person) {
                    return refuse("no change");
                }
                self.bans
                    .entry(person.clone())
                    .or_default()
                    .set(seq, ban.then_some(()));
            }
            Body::AddLink {
                link,
                role,
                exp,
                uses,
                wrap,
                bot,
            } => {
                let Some(role) = role else {
                    return refuse("a page or group link has a role");
                };
                if *bot {
                    return refuse("only person links carry a bot stamp");
                }
                if *role == Role::Admin {
                    return refuse("links grant at most write");
                }
                self.add_link(link, Some(*role), *exp, *uses, wrap, false, false)?;
                let p = Principal::Link(link.clone());
                self.key.wraps.insert(p.slot(), wrap.clone());
                self.members.entry(p).or_default().set(seq, Some(*role));
            }
            Body::RemoveLink { link, rotate } => {
                let p = Principal::Link(link.clone());
                if self.role_now(&p).is_none() {
                    return refuse("not a link here");
                }
                let Some(k) = rotate else {
                    return refuse("removing a link rotates the key");
                };
                let slots = self.member_slots(Some(&p));
                check_epoch(k, self.key.epoch + 1, !page, &slots, self.open_now())?;
                self.kill_link(link)?;
                self.members.get_mut(&p).expect("checked").set(seq, None);
                self.set_key(seq, k.clone());
            }
            Body::Redeem { link, person, wrap } => {
                if admin.is_some() {
                    return refuse("only a link redeems");
                }
                if !is_id(person) {
                    return refuse("bad person");
                }
                if self.banned(person) {
                    return refuse("banned");
                }
                if let Mode::Host { .. } = mode {
                    if r.roster(person).map(|p| p.kind) != Some(Kind::Person) {
                        return refuse("unknown person");
                    }
                }
                let role = self
                    .spend_link(link, op.at)?
                    .0
                    .expect("shared links have roles");
                let p = Principal::Person(person.clone());
                match self.role_now(&p) {
                    Some(have) if have >= role => return refuse("already a member"),
                    Some(_) => {}
                    None => {
                        check_wrap(wrap)?;
                        if self.members_now().count() >= MAX_MEMBERS {
                            return refuse("too many members");
                        }
                        self.key.wraps.insert(p.slot(), wrap.clone());
                    }
                }
                self.members.entry(p).or_default().set(seq, Some(role));
            }
            Body::Wipe { before } => {
                if !page || *before < self.wipe_before {
                    return refuse("bad wipe");
                }
                self.wipe_before = *before;
            }
            Body::Stage { delay } => {
                if !page || *delay > MAX_STAGE {
                    return refuse("bad stage");
                }
                self.stage = *delay;
            }
            Body::Delete {} => {
                self.deleted = true;
                self.deleted_at = Some(seq);
            }
            _ => return refuse("not a group or page op"),
        }
        Ok(())
    }

    fn set_key(&mut self, seq: u64, key: KeyEpoch) {
        self.epochs.set(seq, Some(key.epoch));
        self.key = key;
    }

    /// A person's box rotation also voids pairing links: their wraps
    /// sealed the old secret.
    fn rotate_person(&mut self, seq: u64, key: KeyEpoch) {
        for l in self.links.values_mut() {
            l.live = false;
        }
        self.set_key(seq, key);
    }

    fn add_link(
        &mut self,
        link: &str,
        role: Option<Role>,
        exp: u64,
        uses: u32,
        wrap: &str,
        bot: bool,
        keep_wrap: bool,
    ) -> Result<()> {
        if !is_id(link) || self.links.contains_key(link) {
            return refuse("bad link");
        }
        if self.links.values().filter(|l| l.live).count() >= MAX_LINKS {
            return refuse("too many links");
        }
        check_wrap(wrap)?;
        self.links.insert(
            link.to_string(),
            Link {
                role,
                exp,
                uses,
                used: 0,
                live: true,
                bot,
                wrap: keep_wrap.then(|| wrap.to_string()),
            },
        );
        Ok(())
    }

    fn kill_link(&mut self, link: &str) -> Result<()> {
        match self.links.get_mut(link) {
            Some(l) if l.live => {
                l.live = false;
                Ok(())
            }
            _ => refuse("not a live link"),
        }
    }

    fn spend_link(&mut self, link: &str, at: u64) -> Result<(Option<Role>, bool)> {
        let Some(l) = self.links.get_mut(link) else {
            return refuse("unknown link");
        };
        if !l.live {
            return refuse("link revoked");
        }
        if l.exp != 0 && at > l.exp {
            return refuse("link expired");
        }
        if l.uses != 0 && l.used >= l.uses {
            return refuse("link used up");
        }
        l.used += 1;
        Ok((l.role, l.bot))
    }

    /// The slots a new key epoch must wrap to: every current member
    /// (persons, groups, live links), minus one being removed.
    fn member_slots(&self, minus: Option<&Principal>) -> BTreeSet<String> {
        self.members_now()
            .filter(|(p, _)| Some(*p) != minus)
            .map(|(p, _)| p.slot())
            .collect()
    }

    fn admins_now(&self) -> usize {
        self.members_now()
            .filter(|(_, r)| *r == Role::Admin)
            .count()
    }

    fn open_now(&self) -> bool {
        self.access_now() >= Access::Read
    }

    // ---- reading state

    pub fn seq(&self) -> u64 {
        self.seq
    }
    pub fn head(&self) -> &str {
        &self.head
    }
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }
    /// The last op's `at`.
    pub fn at(&self) -> u64 {
        self.at
    }
    pub fn key(&self) -> &KeyEpoch {
        &self.key
    }
    /// The key epoch in force at `seq`.
    pub fn epoch_at(&self, seq: u64) -> Option<u32> {
        self.epochs.at(seq).copied()
    }
    pub fn keycard(&self) -> Option<&str> {
        self.keycard.now().map(String::as_str)
    }
    /// A person's index page id (from genesis).
    pub fn index(&self) -> Option<&str> {
        match self.ops.first().map(|o| &o.body) {
            Some(Body::Person { index, .. }) => Some(index),
            _ => None,
        }
    }
    pub fn is_bot_person(&self) -> bool {
        self.bot
    }
    pub fn controller(&self) -> Option<&str> {
        self.controller.as_deref()
    }
    pub fn devices(&self) -> impl Iterator<Item = &String> {
        self.devices
            .iter()
            .filter(|(_, t)| t.now().is_some())
            .map(|(d, _)| d)
    }
    pub fn device_name(&self, device: &str) -> Option<&str> {
        self.devices
            .get(device)
            .and_then(|t| t.now())
            .map(|d| d.name.as_str())
    }
    pub fn is_bot_device(&self, device: &str) -> bool {
        self.bot
            || self
                .devices
                .get(device)
                .and_then(|t| t.now())
                .is_some_and(|d| d.bot)
    }
    pub fn is_bot_device_at(&self, device: &str, seq: u64) -> bool {
        self.bot
            || self
                .devices
                .get(device)
                .and_then(|t| t.at(seq))
                .is_some_and(|d| d.bot)
    }
    pub fn has_device(&self, device: &str) -> bool {
        self.device_name(device).is_some()
    }
    pub fn device_at(&self, device: &str, seq: u64) -> bool {
        self.devices.get(device).and_then(|t| t.at(seq)).is_some()
    }
    /// The device's newest published migration keys.
    pub fn device_crypto(&self, device: &str) -> Option<&DeviceCrypto> {
        self.crypto.get(device).and_then(|t| t.now())
    }
    /// The device's published migration keys at a person-roster seq.
    pub fn device_crypto_at(&self, device: &str, seq: u64) -> Option<&DeviceCrypto> {
        self.crypto.get(device).and_then(|t| t.at(seq))
    }
    pub fn members_now(&self) -> impl Iterator<Item = (&Principal, Role)> {
        self.members
            .iter()
            .filter_map(|(p, t)| t.now().map(|r| (p, *r)))
    }
    pub fn role_now(&self, p: &Principal) -> Option<Role> {
        self.members.get(p).and_then(|t| t.now()).copied()
    }
    pub fn role_at(&self, p: &Principal, seq: u64) -> Option<Role> {
        self.members.get(p).and_then(|t| t.at(seq)).copied()
    }
    pub fn access_now(&self) -> Access {
        self.access.now().copied().unwrap_or_default()
    }
    pub fn access_at(&self, seq: u64) -> Access {
        self.access.at(seq).copied().unwrap_or_default()
    }
    pub fn banned(&self, person: &str) -> bool {
        self.bans.get(person).and_then(|t| t.now()).is_some()
    }
    pub fn banned_at(&self, person: &str, seq: u64) -> bool {
        self.bans.get(person).and_then(|t| t.at(seq)).is_some()
    }
    /// Does bearer link `link` grant its role at `at` (unix ms): a live
    /// member link, not past its `exp`, not used up. A link's bounds
    /// used to bind only `spend_link` (a redeem); an expired or used-up
    /// link kept granting reads through its wrap (privacy G5).
    // r[impl privacy.link.bounds]
    pub fn link_grants(&self, link: &str, at: u64) -> bool {
        self.role_now(&Principal::Link(link.to_string())).is_some()
            && self.links.get(link).is_some_and(|l| {
                l.live && (l.exp == 0 || at <= l.exp) && (l.uses == 0 || l.used < l.uses)
            })
    }

    /// Member links that no longer grant at `at` (expired or used up):
    /// an admin's client removes each with an ordinary `RemoveLink`,
    /// whose rotation leaves its slot out of every later epoch.
    pub fn dead_links(&self, at: u64) -> Vec<String> {
        self.members_now()
            .filter_map(|(p, _)| match p {
                Principal::Link(l) if !self.link_grants(l, at) => Some(l.clone()),
                _ => None,
            })
            .collect()
    }

    /// The persons who joined through `link` and are members still: the
    /// set "revoke the link and its redeemers" removes (privacy G6).
    pub fn redeemers(&self, link: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for op in &self.ops {
            if let Body::Redeem { link: l, person, .. } = &op.body {
                if l == link
                    && !out.contains(person)
                    && self.role_now(&Principal::Person(person.clone())).is_some()
                {
                    out.push(person.clone());
                }
            }
        }
        out
    }

    pub fn links(&self) -> &BTreeMap<String, Link> {
        &self.links
    }
    pub fn bans(&self) -> impl Iterator<Item = &String> {
        self.bans
            .iter()
            .filter(|(_, t)| t.now().is_some())
            .map(|(p, _)| p)
    }

    /// The best role `person` holds here now (directly, or through a
    /// group (at most [`MAX_DEPTH`] hops)) and public access as a
    /// floor: public read is `Read`, public write is `Write` unless
    /// banned.
    /// Whether this roster is reachable from `society` (🔒/open-door
    /// layer 0): it is the society roster, or it names as a member a
    /// person who belongs to the society, or the society roster itself as
    /// a group. The public floor never counts: a page anyone may read is
    /// the outside a body must not wander into.
    // r[impl door.reach]
    pub fn reached_by(&self, society: &Roster, r: &dyn Resolve) -> bool {
        self.id == society.id
            || self.members_now().any(|(p, _)| match p {
                Principal::Person(id) => society.role_of(id, r).is_some(),
                Principal::Group(g) => *g == society.id,
                Principal::Link(_) => false,
            })
    }

    pub fn role_of(&self, person: &str, r: &dyn Resolve) -> Option<Role> {
        let best = self.member_role_of(person, r);
        let floor = match self.access_now() {
            Access::Write if !self.banned(person) => Some(Role::Write),
            Access::Read | Access::Write => Some(Role::Read),
            Access::None => None,
        };
        best.max(floor)
    }

    /// The best role `person` holds as a member now, directly or through
    /// a group, without the public floor: what a person has *on* the
    /// page, as against what anyone may do with it.
    pub fn member_role_of(&self, person: &str, r: &dyn Resolve) -> Option<Role> {
        let mut best = self.role_now(&Principal::Person(person.to_string()));
        for (p, role) in self.members_now() {
            if let Principal::Group(g) = p {
                if best < Some(role) && in_group(r, g, person, 0) {
                    best = Some(role);
                }
            }
        }
        best
    }

    /// Whether `person` could write at this roster's `seq`: directly,
    /// through `via` (a group and the group seq the writer cited), or
    /// by public write, and not banned at `seq`.
    pub fn could_write_at(
        &self,
        person: &str,
        seq: u64,
        via: Option<(&str, u64)>,
        r: &dyn Resolve,
    ) -> bool {
        if seq > self.seq() || self.banned_at(person, seq) {
            return false;
        }
        if self.role_at(&Principal::Person(person.to_string()), seq) >= Some(Role::Write) {
            return true;
        }
        if self.access_at(seq) == Access::Write {
            return true;
        }
        if let Some((g, gseq)) = via {
            if self.role_at(&Principal::Group(g.to_string()), seq) >= Some(Role::Write) {
                if let Some(gr) = r.roster(g) {
                    return gr.kind == Kind::Group
                        && gseq <= gr.seq()
                        && gr
                            .role_at(&Principal::Person(person.to_string()), gseq)
                            .is_some();
                }
            }
        }
        false
    }

    // ---- building ops (client side)

    /// The next op's skeleton, ready to sign.
    pub fn next(&self, at: u64, body: Body) -> Draft {
        Draft {
            roster: self.id.clone(),
            seq: self.seq() + 1,
            prev: self.head.clone(),
            at,
            body,
        }
    }
}

fn reaches_group(r: &dyn Resolve, from: &str, target: &str, depth: usize) -> bool {
    if from == target {
        return true;
    }
    if depth >= MAX_DEPTH {
        return false;
    }
    let Some(g) = r.roster(from) else {
        return false;
    };
    g.members_now()
        .any(|(p, _)| matches!(p, Principal::Group(id) if reaches_group(r, id, target, depth + 1)))
}

fn in_group(r: &dyn Resolve, group: &str, person: &str, depth: usize) -> bool {
    if depth >= MAX_DEPTH {
        return false;
    }
    let Some(g) = r.roster(group) else {
        return false;
    };
    if g.kind != Kind::Group {
        return false;
    }
    g.members_now().any(|(p, _)| match p {
        Principal::Person(id) => id == person,
        Principal::Group(id) => in_group(r, id, person, depth + 1),
        Principal::Link(_) => false,
    })
}

/// `device` belonged to `person` at `as_of`, and, for a live host,
/// still does.
pub fn device_of(
    r: &dyn Resolve,
    person: &str,
    device: &str,
    as_of: u64,
    mode: Mode,
) -> Result<()> {
    let Some(p) = r.roster(person) else {
        return refuse("unknown person");
    };
    if p.kind != Kind::Person || as_of > p.seq() || !p.device_at(device, as_of) {
        return refuse("not that person's device");
    }
    if p.deleted_at.is_some_and(|s| as_of >= s) {
        return refuse("person revoked");
    }
    if matches!(mode, Mode::Host { .. }) {
        if p.deleted {
            return refuse("person revoked");
        }
        if !p.has_device(device) {
            return refuse("device since removed");
        }
    }
    Ok(())
}

fn check_clock(op: &Op, mode: Mode) -> Result<()> {
    if let Mode::Host { now } = mode {
        if op.at.abs_diff(now) > AT_SKEW_MS {
            return refuse("op clock too far from the host's");
        }
    }
    Ok(())
}

// Hash exactly the bytes that verified. Older chains name this hash in
// the next op's prev even after a round trip through current JSON.
fn check_sig(op: &Op, mode: Mode) -> Result<String> {
    let key = op.signer.key();
    if !is_id(key) {
        return refuse("bad signer key");
    }
    let sig = unb64(&op.sig)?;
    let mut bytes = op.signed_bytes();
    if let Err(err) = verify_sig(key, &bytes, &sig) {
        // Pre-stamp JSON ended before these trailing fields. Never strip
        // a true stamp or controller, or accept old signatures on live writes.
        let suffix = match (mode, &op.body) {
            (Mode::Replay, Body::Person { bot: false, controller: None, .. }) =>
                br#","bot":false,"controller":null}"#.as_slice(),
            (Mode::Replay, Body::AddDevice { bot: false, .. } | Body::AddLink { bot: false, .. }) =>
                br#","bot":false}"#.as_slice(),
            _ => return Err(err),
        };
        if !bytes.ends_with(suffix) {
            return Err(err);
        }
        bytes.truncate(bytes.len() - suffix.len());
        bytes.push(b'}');
        verify_sig(key, &bytes, &sig)?;
    }
    Ok(op.hash_bytes(&bytes))
}

fn check_crypto_keys(k: &DeviceCrypto) -> Result<()> {
    if unhex(&k.hybrid)?.len() != hybrid::PUBLIC_KEY_LEN {
        return refuse("hybrid public key must be 1216 bytes");
    }
    if unhex(&k.mldsa)?.len() != crate::batchsig::ML_DSA_44_PUBLIC_KEY_LEN {
        return refuse("ML-DSA public key must be 1312 bytes");
    }
    Ok(())
}

/// A new epoch is well-formed: the next number, a box public key iff
/// the roster has box keys, a wrap in exactly the expected slots, a
/// history once there is something to remember, and the clear key iff
/// the page is public.
fn check_epoch(
    k: &KeyEpoch,
    epoch: u32,
    is_box: bool,
    slots: &BTreeSet<String>,
    open: bool,
) -> Result<()> {
    if k.epoch != epoch {
        return refuse("wrong epoch number");
    }
    match &k.public {
        Some(p) if is_box => {
            let raw = unhex(p)?;
            if raw.len() != 32 {
                return refuse("box public key must be 32 bytes");
            }
        }
        None if !is_box => {}
        _ => return refuse("box keys have a public half; page keys don't"),
    }
    if let Some(h) = &k.hybrid {
        if !is_box || unhex(h)?.len() != hybrid::PUBLIC_KEY_LEN {
            return refuse("hybrid box public key must be 1216 bytes");
        }
    }
    let have: BTreeSet<String> = k.wraps.keys().cloned().collect();
    if &have != slots {
        return refuse("wraps must cover exactly the members");
    }
    for w in k.wraps.values() {
        check_wrap(w)?;
    }
    if (epoch > 0) != k.history.is_some() {
        return refuse("a rotated epoch carries the history");
    }
    if open != k.open.is_some() {
        return refuse("a public page's epoch publishes its key");
    }
    Ok(())
}

/// An op before signing.
pub struct Draft {
    pub roster: String,
    pub seq: u64,
    pub prev: String,
    pub at: u64,
    pub body: Body,
}

impl Draft {
    /// A genesis draft for a new roster id.
    pub fn genesis(roster: &str, at: u64, body: Body) -> Draft {
        Draft {
            roster: roster.to_string(),
            seq: 0,
            prev: String::new(),
            at,
            body,
        }
    }
    pub fn sign(self, signer: Signer, key: &IdentityKey) -> Op {
        let bytes = signed_bytes(
            &self.roster,
            self.seq,
            &self.prev,
            self.at,
            &signer,
            &self.body,
        );
        let sig = b64(&key.sign(&bytes).to_bytes());
        Op {
            roster: self.roster,
            seq: self.seq,
            prev: self.prev,
            at: self.at,
            signer,
            body: self.body,
            sig,
        }
    }
}

/// May the write `head` stand on `page`? The device belonged to the
/// cited person at the cited person seq, the person could write the page
/// at the cited page seq (directly, through the cited group, or by public
/// write, and unbanned), and the epoch is the one in force there. A live
/// host also requires all of that to hold *now*. A removed or banned
/// writer's old citations still verify for readers, but a host won't
/// take new writes from them.
pub fn authorize(
    page: &Roster,
    head: &crate::envelope::EnvelopeHead,
    r: &dyn Resolve,
    mode: Mode,
) -> Result<()> {
    let c = &head.cite;
    if page.kind != Kind::Page {
        return refuse("not a page");
    }
    device_of(r, &c.person, &head.device_id(), c.as_of, mode)?;
    let via = c.via.as_ref().map(|(g, s)| (g.as_str(), *s));
    if !page.could_write_at(&c.person, c.roster, via, r) {
        return refuse("not a writer at the cited seq");
    }
    if page.epoch_at(c.roster) != Some(head.epoch) {
        return refuse("epoch isn't the cited seq's");
    }
    if let Mode::Host { .. } = mode {
        if head.epoch != page.key().epoch {
            return refuse("stale epoch");
        }
        if page.role_of(&c.person, r) < Some(Role::Write) {
            return refuse("not a writer now");
        }
    }
    Ok(())
}

// ---- keys (client side)

/// Where a wrap goes: the slot name and the recipient's X25519 public
/// key at the recipient epoch.
pub struct Recipient {
    pub slot: String,
    pub public: [u8; 32],
    pub epoch: u32,
    pub hybrid: Option<[u8; hybrid::PUBLIC_KEY_LEN]>,
}

impl Recipient {
    /// A device, keycard or link: its ed25519 key bridged to X25519.
    pub fn ed(slot: String, ed_hex: &str) -> Result<Recipient> {
        let raw: [u8; 32] = unhex(ed_hex)?
            .try_into()
            .map_err(|_| Error::BadFormat("key length"))?;
        Ok(Recipient {
            slot,
            public: ed_to_x_public(&raw)?.to_bytes(),
            epoch: 0,
            hybrid: None,
        })
    }
    /// A person or group: its current box key.
    pub fn boxed(slot: String, roster: &Roster) -> Result<Recipient> {
        let p = roster
            .key
            .public
            .as_ref()
            .ok_or(Error::BadFormat("no box key"))?;
        let public = unhex(p)?
            .try_into()
            .map_err(|_| Error::BadFormat("key length"))?;
        let hybrid = roster
            .key
            .hybrid
            .as_deref()
            .and_then(|h| unhex(h).ok())
            .and_then(|v| <[u8; hybrid::PUBLIC_KEY_LEN]>::try_from(v).ok());
        Ok(Recipient {
            slot,
            public,
            epoch: roster.key.epoch,
            hybrid,
        })
    }
    /// A group or page member: persons and groups by box key, links by
    /// their bridged key.
    pub fn member(p: &Principal, r: &dyn Resolve) -> Result<Recipient> {
        match p {
            Principal::Link(id) => Recipient::ed(p.slot(), id),
            Principal::Person(id) | Principal::Group(id) => {
                let ro = r
                    .roster(id)
                    .ok_or(Error::Refused("member roster unknown"))?;
                Recipient::boxed(p.slot(), ro)
            }
        }
    }
}

/// Seal one slot's wrap of `secret` for `roster`'s `epoch`.
pub fn wrap_for(roster: &str, epoch: u32, to: &Recipient, secret: &[u8; 32]) -> Result<String> {
    let aad = slot_aad(roster, epoch, &to.slot);
    if let Some(hybrid) = &to.hybrid {
        return boxkey::seal_hybrid(hybrid, to.epoch, secret, &aad);
    }
    boxkey::seal(&to.public, to.epoch, secret, &aad)
}

/// Build a key epoch: `secret` wrapped to every recipient, the earlier
/// secrets in `history` sealed under it, the box public half when
/// `public` is set, and the clear key when `open`.
pub fn make_epoch(
    roster: &str,
    epoch: u32,
    secret: &[u8; 32],
    public: Option<[u8; 32]>,
    to: &[Recipient],
    history: &History,
    open: bool,
) -> Result<KeyEpoch> {
    let mut wraps = BTreeMap::new();
    for r in to {
        wraps.insert(r.slot.clone(), wrap_for(roster, epoch, r, secret)?);
    }
    let history = if epoch > 0 {
        Some(boxkey::seal_history(
            secret,
            history,
            &history_aad(roster, epoch),
        )?)
    } else {
        None
    };
    Ok(KeyEpoch {
        epoch,
        public: public.map(|p| hex_lower(&p)),
        hybrid: if public.is_some() {
            Some(hex_lower(hybrid::box_key(secret)?.public()))
        } else {
            None
        },
        wraps,
        history,
        open: open.then(|| b64(secret)),
    })
}

/// Every epoch secret of `roster` that `slot` can reach, given a way to
/// open that slot's wrap (`opener(wrap)` → the 32-byte secret). The
/// current epoch's wrap opens the current secret; its history opens
/// every earlier one.
pub fn secrets_via(
    roster: &Roster,
    slot: &str,
    opener: &dyn Fn(&str, &[u8]) -> Result<[u8; 32]>,
) -> Result<BTreeMap<u32, [u8; 32]>> {
    let k = &roster.key;
    let cur = if let Some(o) = &k.open {
        unb64(o)?
            .try_into()
            .map_err(|_| Error::BadFormat("open key length"))?
    } else {
        let w = k
            .wraps
            .get(slot)
            .ok_or(Error::Refused("no wrap for this slot"))?;
        opener(w, &slot_aad(&roster.id, k.epoch, slot))?
    };
    let mut out = BTreeMap::new();
    if let Some(h) = &k.history {
        for (e, s) in &boxkey::open_history(&cur, h, &history_aad(&roster.id, k.epoch))?.secrets {
            out.insert(*e, *s);
        }
    }
    out.insert(k.epoch, cur);
    Ok(out)
}

/// The history a new epoch should carry: every secret so far.
pub fn history_of(secrets: &BTreeMap<u32, [u8; 32]>) -> History {
    History {
        secrets: secrets.iter().map(|(e, s)| (*e, *s)).collect(),
    }
}

/// An opener for an ed25519-bridged recipient (a device, keycard or link).
pub fn ed_opener(key: &IdentityKey) -> impl Fn(&str, &[u8]) -> Result<[u8; 32]> + '_ {
    move |w, aad| {
        if boxkey::is_hybrid(w) {
            boxkey::open32_hybrid(&hybrid::device_key(&key.seed_bytes())?, w, aad)
        } else {
            boxkey::open32(&key.x_secret(), w, aad)
        }
    }
}

/// An opener for a box recipient (a person or group) whose secrets by
/// epoch are known.
pub fn box_opener(
    secrets: &BTreeMap<u32, [u8; 32]>,
) -> impl Fn(&str, &[u8]) -> Result<[u8; 32]> + '_ {
    move |w, aad| {
        let e = boxkey::wrap_epoch(w)?;
        let s = secrets
            .get(&e)
            .ok_or(Error::Refused("box epoch not held"))?;
        if boxkey::is_hybrid(w) {
            boxkey::open32_hybrid(&hybrid::box_key(s)?, w, aad)
        } else {
            boxkey::open32(&StaticSecret::from(*s), w, aad)
        }
    }
}

/// The X25519 public half of a box secret.
pub fn box_public(secret: &[u8; 32]) -> [u8; 32] {
    x25519_dalek::PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

/// A fresh roster id for a group or page.
pub fn new_id() -> String {
    hex_lower(&crate::rand32())
}

#[cfg(test)]
mod tests;
