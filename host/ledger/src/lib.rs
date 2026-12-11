//! The jacks ledger. The one book a network host keeps in plaintext
//! and is trusted for (`docs/network.md`, *Ledger*; spec `model.ledger`).
//!
//! A **jack** is the unit: a whole number, no fraction. Every person
//! has one balance. A **transaction** is a record signed by a device of
//! the person it debits (`from`), citing the person-roster seq it
//! signed under. Checked against the roster exactly like a handle
//! record. The host orders transactions, stamps each with a `seq` and
//! `at`, and keeps balances; it can mint nothing on anyone's behalf
//! but its own person's, the **issuer**, whose balance alone may run
//! negative.
//!
//! Four kinds, after TigerBeetle's transfers:
//!
//! - `pay`. Jacks move from `from` to `to` at once.
//! - `hold`. Jacks leave `from`'s available balance and wait in
//!   escrow for `to`: the payer's side of "do the work, then I pay".
//! - `post`. The payer settles a hold: up to its amount goes to `to`,
//!   the rest returns. A hold posts once.
//! - `void`. The hold returns whole: the payer may void, the payee
//!   may refund, and the host voids a hold whose timeout passed.
//!
//! Signed bytes:
//!   lit/tx/1\0<id>\0<kind>\0<from>\0<to>\0<amount>\0<hold>\0<timeout>\0<memo>\0<person>
//!
//! Ids are client-chosen (32 lowercase hex), so a retried transaction
//! is the same transaction: the host answers a repeat of an admitted
//! record with its first stamp and changes nothing; a different record
//! under a taken id is refused.
// r[impl ledger.jack]
// r[impl ledger.transaction]

pub mod venture;

use literate_names::is_id;
use literate_seal::identity::{verify_sig, IdentityKey};
use literate_seal::roster::{device_of, Mode, Resolve};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The unit's name, singular, what the app prints after an amount.
pub const UNIT: &str = "jack";
/// Memo cap, UTF-16 code units (JS `slice` semantics, like names).
pub const MAX_MEMO: usize = 140;
/// Largest amount one transaction moves, and the largest balance,
/// since nothing can mint past it. Under 2^53 so a browser's `number`
/// reads every value exactly.
pub const MAX_AMOUNT: u64 = 1 << 53;
/// A hold with `timeout: 0` waits this long (seconds) before the host
/// voids it: one day.
pub const DEFAULT_HOLD_S: u64 = 86_400;
/// The longest a hold may ask to wait: seven days.
pub const MAX_HOLD_S: u64 = 7 * 86_400;

/// Signed bytes for a transaction.
pub fn tx_bytes(
    id: &str,
    kind: Kind,
    from: &str,
    to: &str,
    amount: u64,
    hold: &str,
    timeout: u64,
    memo: &str,
    person: &str,
) -> Vec<u8> {
    let mut v = b"lit/tx/1".to_vec();
    for p in [
        id,
        kind.as_str(),
        from,
        to,
        &amount.to_string(),
        hold,
        &timeout.to_string(),
        memo,
        person,
    ] {
        v.push(0);
        v.extend_from_slice(p.as_bytes());
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Pay,
    Hold,
    Post,
    Void,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Pay => "pay",
            Kind::Hold => "hold",
            Kind::Post => "post",
            Kind::Void => "void",
        }
    }
}

/// A transaction as a device signs it. `person` is the signer's
/// person: the payer (`from`) for `pay`, `hold` and `post`; the payer
/// or the payee for `void`. A host-made void (a hold that timed out)
/// carries an empty `person`, `device` and `sig`, and an id no client
/// can spell (`x` + the hold's id), `check_tx` refuses that shape
/// from the wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tx {
    pub id: String,
    pub kind: Kind,
    pub from: String,
    pub to: String,
    pub amount: u64,
    /// The hold a `post` or `void` settles; `""` otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hold: String,
    /// `hold` only: seconds before the host voids it; 0 = `DEFAULT_HOLD_S`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub timeout: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
    pub person: String,
    pub device: String,
    pub as_of: u64,
    pub sig: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A transaction the host admitted: its place in the ledger and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(flatten)]
    pub tx: Tx,
    pub seq: u64,
    pub at: i64,
}

/// A client-chosen transaction id: 32 lowercase hex digits.
pub fn is_tx_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Tx {
    /// Build and sign. `person` is the signer's person (see the struct).
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        id: &str,
        kind: Kind,
        from: &str,
        to: &str,
        amount: u64,
        hold: &str,
        timeout: u64,
        memo: &str,
        person: &str,
        device: &IdentityKey,
        as_of: u64,
    ) -> Tx {
        let bytes = tx_bytes(id, kind, from, to, amount, hold, timeout, memo, person);
        let sig = data_encoding::BASE64.encode(&device.sign(&bytes).to_bytes());
        Tx {
            id: id.to_string(),
            kind,
            from: from.to_string(),
            to: to.to_string(),
            amount,
            hold: hold.to_string(),
            timeout,
            memo: memo.to_string(),
            person: person.to_string(),
            device: device.device_id(),
            as_of,
            sig,
        }
    }

    /// The fields a signature covers, equal here means "the same
    /// transaction", whatever the stamp.
    pub fn same(&self, other: &Tx) -> bool {
        self.id == other.id
            && self.kind == other.kind
            && self.from == other.from
            && self.to == other.to
            && self.amount == other.amount
            && self.hold == other.hold
            && self.timeout == other.timeout
            && self.memo == other.memo
            && self.person == other.person
    }

    fn bytes(&self) -> Vec<u8> {
        tx_bytes(
            &self.id,
            self.kind,
            &self.from,
            &self.to,
            self.amount,
            &self.hold,
            self.timeout,
            &self.memo,
            &self.person,
        )
    }
}

/// The shape every transaction has, signed or host-made: ids, the
/// amount, the memo, the fields each kind may carry, and who may sign
/// it. The book re-checks this at replay.
pub fn check_shape(t: &Tx) -> Result<(), &'static str> {
    if !is_id(&t.from) || !is_id(&t.to) {
        return Err("bad ids");
    }
    if t.from == t.to {
        return Err("self");
    }
    if t.amount > MAX_AMOUNT {
        return Err("too much");
    }
    if t.memo.encode_utf16().count() > MAX_MEMO || t.memo.chars().any(char::is_control) {
        return Err("bad memo");
    }
    match t.kind {
        Kind::Pay | Kind::Hold => {
            if t.amount == 0 {
                return Err("zero");
            }
            if !t.hold.is_empty() {
                return Err("not a settlement");
            }
            if t.kind == Kind::Pay && t.timeout != 0 {
                return Err("no timeout");
            }
            if t.timeout > MAX_HOLD_S {
                return Err("too long");
            }
            if t.person != t.from {
                return Err("not the payer");
            }
        }
        Kind::Post => {
            if t.hold.is_empty() || t.timeout != 0 {
                return Err("no hold");
            }
            if t.person != t.from {
                return Err("not the payer");
            }
        }
        Kind::Void => {
            if t.hold.is_empty() || t.timeout != 0 {
                return Err("no hold");
            }
            if t.amount != 0 {
                return Err("void moves nothing");
            }
            if !t.person.is_empty() && t.person != t.from && t.person != t.to {
                return Err("not a party");
            }
        }
    }
    Ok(())
}

/// Is `t` a well-formed transaction signed by a device of its person?
/// The person's roster comes from `r`; a live host also wants the
/// device current, `mode`. A host-made void never passes here.
pub fn check_tx(t: &Tx, r: &dyn Resolve, mode: Mode) -> Result<(), &'static str> {
    if !is_tx_id(&t.id) {
        return Err("bad id");
    }
    check_shape(t)?;
    if !is_id(&t.person) || !is_id(&t.device) {
        return Err("bad ids");
    }
    let ok = data_encoding::BASE64
        .decode(t.sig.as_bytes())
        .ok()
        .is_some_and(|s| verify_sig(&t.device, &t.bytes(), &s).is_ok());
    if !ok {
        return Err("bad signature");
    }
    device_of(r, &t.person, &t.device, t.as_of, mode).map_err(|_| "not that person's device")
}

/// One person's standing: `posted` is what settled (credits less
/// debits; only the issuer's may be negative), `held` what their open
/// holds reserve. What they may spend is `available`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Balance {
    pub posted: i64,
    pub held: u64,
}

impl Balance {
    pub fn available(&self) -> i64 {
        self.posted - self.held as i64
    }
}

#[derive(Clone, Debug)]
struct Escrow {
    from: String,
    to: String,
    amount: u64,
    /// ms; the host voids the hold once this passes.
    expires: i64,
    open: bool,
}

/// What `admit` found: a new transaction, or a repeat of one already
/// in the ledger (same id, same signed fields). Answered with the
/// first stamp, nothing changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    New,
    Same { seq: u64, at: i64 },
}

/// The book: balances, open holds and every id seen, built by applying
/// entries in seq order. Pure. The host keeps the rows.
// r[impl ledger.covered]
// r[impl ledger.hold]
// r[impl ledger.idempotent]
#[derive(Clone, Debug, Default)]
pub struct Book {
    /// The host's own person, the one balance that may go negative.
    pub issuer: String,
    balances: BTreeMap<String, Balance>,
    holds: BTreeMap<String, Escrow>,
    /// id → (the transaction as first admitted, its stamp).
    seen: BTreeMap<String, (Tx, u64, i64)>,
    seq: u64,
}

impl Book {
    pub fn new(issuer: &str) -> Book {
        Book {
            issuer: issuer.to_string(),
            ..Default::default()
        }
    }

    /// The last entry's seq (0 when empty), the next entry takes `seq() + 1`.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn balance(&self, person: &str) -> Balance {
        self.balances.get(person).copied().unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// May `t` enter the ledger now? Shape, funds and the hold's state,
    /// not the signature, which `check_tx` owns.
    pub fn admit(&self, t: &Tx, now: i64) -> Result<Admit, &'static str> {
        check_shape(t)?;
        if let Some((first, seq, at)) = self.seen.get(&t.id) {
            return if first.same(t) {
                Ok(Admit::Same { seq: *seq, at: *at })
            } else {
                Err("exists")
            };
        }
        match t.kind {
            Kind::Pay | Kind::Hold => {
                if t.from != self.issuer && self.balance(&t.from).available() < t.amount as i64 {
                    return Err("insufficient jacks");
                }
                let to = self.balance(&t.to);
                if to.posted.saturating_add(t.amount as i64) > MAX_AMOUNT as i64 {
                    return Err("too much");
                }
            }
            Kind::Post | Kind::Void => {
                let Some(h) = self.holds.get(&t.hold) else {
                    return Err("no such hold");
                };
                if !h.open {
                    return Err("settled");
                }
                if h.from != t.from || h.to != t.to {
                    return Err("not that hold");
                }
                if t.kind == Kind::Post && t.amount > h.amount {
                    return Err("more than held");
                }
                if t.kind == Kind::Void && t.person.is_empty() && h.expires > now {
                    return Err("not expired");
                }
            }
        }
        Ok(Admit::New)
    }

    /// Apply an admitted entry. Entries arrive in seq order; a gap or a
    /// repeat is the caller's bug and is refused.
    pub fn apply(&mut self, e: &Entry) -> Result<(), &'static str> {
        if e.seq != self.seq + 1 {
            return Err("out of order");
        }
        let t = &e.tx;
        match t.kind {
            Kind::Pay => {
                self.balances.entry(t.from.clone()).or_default().posted -= t.amount as i64;
                self.balances.entry(t.to.clone()).or_default().posted += t.amount as i64;
            }
            Kind::Hold => {
                self.balances.entry(t.from.clone()).or_default().held += t.amount;
                let secs = if t.timeout == 0 {
                    DEFAULT_HOLD_S
                } else {
                    t.timeout
                };
                self.holds.insert(
                    t.id.clone(),
                    Escrow {
                        from: t.from.clone(),
                        to: t.to.clone(),
                        amount: t.amount,
                        expires: e.at + (secs * 1000) as i64,
                        open: true,
                    },
                );
            }
            Kind::Post | Kind::Void => {
                let Some(h) = self.holds.get_mut(&t.hold) else {
                    return Err("no such hold");
                };
                h.open = false;
                let amount = h.amount;
                let moved = if t.kind == Kind::Post { t.amount } else { 0 };
                let from = self.balances.entry(t.from.clone()).or_default();
                from.held = from.held.saturating_sub(amount);
                from.posted -= moved as i64;
                self.balances.entry(t.to.clone()).or_default().posted += moved as i64;
            }
        }
        self.seen.insert(t.id.clone(), (t.clone(), e.seq, e.at));
        self.seq = e.seq;
        Ok(())
    }

    /// Admit, stamp and apply in one step, what the host does for a
    /// transaction off the wire (after `check_tx`) and for its own
    /// voids. `Ok(None)` is a repeat: nothing was added.
    pub fn enter(&mut self, t: Tx, now: i64) -> Result<Option<Entry>, &'static str> {
        match self.admit(&t, now)? {
            Admit::Same { .. } => Ok(None),
            Admit::New => {
                let e = Entry {
                    tx: t,
                    seq: self.seq + 1,
                    at: now,
                };
                self.apply(&e)?;
                Ok(Some(e))
            }
        }
    }

    /// Open holds whose timeout has passed by `now`.
    pub fn expired(&self, now: i64) -> Vec<String> {
        self.holds
            .iter()
            .filter(|(_, h)| h.open && h.expires <= now)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The host's own void of a hold, unsigned, under an id no client
    /// can spell. `None` when there is no such open hold.
    pub fn expiry(&self, hold: &str) -> Option<Tx> {
        let h = self.holds.get(hold).filter(|h| h.open)?;
        Some(Tx {
            id: format!("x{hold}"),
            kind: Kind::Void,
            from: h.from.clone(),
            to: h.to.clone(),
            amount: 0,
            hold: hold.to_string(),
            timeout: 0,
            memo: "expired".into(),
            person: String::new(),
            device: String::new(),
            as_of: 0,
            sig: String::new(),
        })
    }

    /// When an open hold expires (ms), if it is one.
    pub fn hold_expires(&self, hold: &str) -> Option<i64> {
        self.holds.get(hold).filter(|h| h.open).map(|h| h.expires)
    }

    /// When the earliest open hold expires (ms), the host's next sweep.
    pub fn next_expiry(&self) -> Option<i64> {
        self.holds
            .values()
            .filter(|h| h.open)
            .map(|h| h.expires)
            .min()
    }

    /// Rebuild a book from stored entries in seq order, through the same
    /// rules a live entry meets. The replay stops at the first row that
    /// no longer admits and says which, `(seq, why)`, with the book as
    /// far as it got, so the host can serve what accounted and freeze
    /// the rest rather than invent balances.
    // r[impl ledger.replay]
    pub fn replay(
        issuer: &str,
        entries: impl IntoIterator<Item = Entry>,
    ) -> (Book, Option<(u64, &'static str)>) {
        let mut book = Book::new(issuer);
        for e in entries {
            let why = match book.admit(&e.tx, e.at) {
                Ok(Admit::New) => match book.apply(&e) {
                    Ok(()) => continue,
                    Err(why) => why,
                },
                Ok(Admit::Same { .. }) => "repeat",
                Err(why) => why,
            };
            return (book, Some((e.seq, why)));
        }
        (book, None)
    }
}

#[cfg(test)]
mod tests;
