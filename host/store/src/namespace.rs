//! Loro namespace: names are aliases for content hashes.
//!
//! Each name maps to a set of hashes. One hash is the current binding.
//! Two hashes after a merge *is* the update-callers prompt.
//!
//! `names` is a map of maps, `names[name][hash] = <author>`, so concurrent
//! binds of different hashes merge into the conflict set instead of
//! last-writer-wins.
//!
//! ## Claiming (FCFS)
//!
//! The first binder owns the name: `owners[name] = <pk>` records the
//! claimant's public key, and `bind`/`resolve`/`unbind` refuse names
//! held by a different key. Hash values are `"<pk>.<sig>"` where `sig`
//! signs `claim_bytes(name, hash)`. A claim *proves* its author, so a
//! merged-in squat stays quarantined: it never resolves as the binding
//!, `hashes_of` returns owner-attributed claims only, and surfaces as
//! `contested` until the owner sweeps them with `resolve` (or releases
//! the name with `unbind`). Authorless claims (value `true`, the
//! pre-signing format) attribute to the owner, so old namespaces
//! migrate by being claimed on next write.
//!
//! An `owners` record only counts while that key holds claims on the
//! name. A hollow record (a bare squat, or a merged-in overwrite that
//! never landed content) locks nobody out. A claim whose signature
//! doesn't verify is never owner-attributed.
//!
//! Signatures prove authorship, not order: two honestly-signed claims
//! racing for one name still merge to `contested`. Whoever orders
//! claims (the room host's registry, an import guard) is the boundary
//! that decides "first".

use loro::{Container, ExportMode, LoroDoc, LoroMap, LoroValue, ValueOrContainer};
use std::path::Path;

use crate::identity::{claim_author, Identity};

pub const KIND: &str = "literate.namespace";
const VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum NamespaceError {
    #[error("loro: {0}")]
    Loro(#[from] loro::LoroError),
    #[error("loro encode: {0}")]
    LoroEncode(#[from] loro::LoroEncodeError),
    /// The name is claimed by a different key, first binder wins.
    #[error("{name} is claimed by {}", crate::short_hash(owner))]
    ForeignOwned { name: String, owner: String },
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, NamespaceError>;

/// One `(hash → claimed-by)` entry on a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub hash: String,
    /// The claim's signing key, present only when the `"pk.sig"` value
    /// verifies. `None` is a legacy authorless claim (`true` value).
    pub author: Option<String>,
    /// `false` when the value carried a signature that didn't verify,
    /// the claim exists but proves nothing, so it never counts as owned.
    pub valid: bool,
}

/// A name bound to one or more content hashes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub name: String,
    /// Every hash key on the name, sorted, including quarantined claims.
    pub hashes: Vec<String>,
    /// The key that owns the name, an `owners` entry only counts while
    /// that key holds claims (signed, or authorless legacy). `None` =
    /// claimable: nobody holds it, whatever bare `owners` record exists.
    pub owner: Option<String>,
    /// Every claim on the name, sorted by hash.
    pub claims: Vec<Claim>,
}

impl Binding {
    /// Hashes attributed to the owner, the authoritative binding.
    pub fn owned(&self) -> Vec<&str> {
        self.claims
            .iter()
            .filter(|c| c.valid && (c.author.is_none() || c.author == self.owner))
            .map(|c| c.hash.as_str())
            .collect()
    }

    /// Claims that aren't the owner's, squat attempts and bad sigs.
    pub fn foreign(&self) -> Vec<&str> {
        self.claims
            .iter()
            .filter(|c| !c.valid || (c.author.is_some() && c.author != self.owner))
            .map(|c| c.hash.as_str())
            .collect()
    }

    /// A foreign-authored (or unverifiable) claim sits on the name.
    pub fn contested(&self) -> bool {
        !self.foreign().is_empty()
    }

    pub fn hash_count(&self) -> usize {
        self.hashes.len()
    }

    pub fn is_bound(&self) -> bool {
        !self.owned().is_empty()
    }

    /// The owner holds more than one hash, the update-callers prompt.
    pub fn conflict(&self) -> bool {
        self.owned().len() > 1
    }

    pub fn current(&self) -> Option<&str> {
        let owned = self.owned();
        if owned.len() == 1 {
            Some(owned[0])
        } else {
            None
        }
    }

    /// First (or last, if `last`) of the owner's hashes.
    pub fn pick(&self, last: bool) -> Option<&str> {
        let owned = self.owned();
        if last {
            owned.last().copied()
        } else {
            owned.first().copied()
        }
    }

    pub fn overlay_line(&self) -> String {
        let mark = if self.conflict() {
            "CONFLICT "
        } else if self.contested() {
            "CONTESTED"
        } else {
            "         "
        };
        let owned = self.short_owned();
        let foreign = self
            .foreign()
            .iter()
            .map(|h| crate::short_hash(h))
            .collect::<Vec<_>>()
            .join(" ");
        let squats = if foreign.is_empty() {
            String::new()
        } else {
            format!("  +squat {foreign}")
        };
        format!("{mark}  {}  {}{squats}", self.name, owned)
    }

    pub fn short_hashes(&self) -> String {
        self.hashes
            .iter()
            .map(|h| crate::short_hash(h))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn short_owned(&self) -> String {
        self.owned()
            .iter()
            .map(|h| crate::short_hash(h))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "name      {}\nhashes    {}\nowner     {}\nconflict  {}\ncontested {}\nbound     {}",
            self.name,
            self.hash_count(),
            self.owner
                .as_deref()
                .map(|o| crate::short_hash(o))
                .unwrap_or_else(|| "none".into()),
            self.conflict(),
            self.contested(),
            self.is_bound()
        )
    }
}

pub struct Namespace {
    doc: LoroDoc,
    /// Who signs this replica's claims — the user's key, not the doc's.
    /// A copied namespace doc binds under the *holder's* identity.
    id: Identity,
}

impl Namespace {
    pub fn new() -> Result<Self> {
        Self::with_identity(Identity::generate())
    }

    /// A fresh doc whose claims `id` signs. `id` is the user identity
    /// (`identity.key` beside the sidecars), not per-doc state.
    pub fn with_identity(id: Identity) -> Result<Self> {
        let doc = LoroDoc::new();
        let meta = doc.get_map("meta");
        meta.insert("kind", KIND)?;
        meta.insert("version", VERSION)?;
        meta.insert("home", id.id())?;
        doc.get_map("names");
        doc.get_map("owners");
        Ok(Self { doc, id })
    }

    /// Swap the signing identity, e.g. after loading a doc under a
    /// different user's keyring.
    pub fn set_identity(&mut self, id: Identity) {
        self.id = id;
    }

    /// The identity signing this replica's claims.
    pub fn identity(&self) -> &Identity {
        &self.id
    }

    pub fn load(bytes: &[u8]) -> Result<Self> {
        Self::load_with(bytes, Identity::generate())
    }

    pub fn load_with(bytes: &[u8], id: Identity) -> Result<Self> {
        let doc = LoroDoc::new();
        doc.import(bytes)?;
        let kind = match doc.get_map("meta").get("kind") {
            Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
            _ => String::new(),
        };
        if kind != KIND {
            return Err(NamespaceError::Message(format!(
                "not a literate namespace (kind={kind})"
            )));
        }
        Ok(Self { doc, id })
    }

    pub fn load_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|e| NamespaceError::Message(format!("{}: {e}", path.display())))?;
        Self::load(&bytes)
    }

    pub fn save(&mut self) -> Vec<u8> {
        self.doc
            .export(ExportMode::Snapshot)
            .expect("snapshot export")
    }

    pub fn save_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let bytes = self.save();
        crate::write_atomic(path, &bytes)
            .map_err(|e| NamespaceError::Message(format!("{}: {e}", path.display())))
    }

    pub fn merge(&mut self, other: &mut Namespace) -> Result<()> {
        let home = self.home().to_string();
        self.doc.commit();
        let updates = other.doc.export(ExportMode::all_updates())?;
        self.doc.import(&updates)?;
        // A merged-in `meta.home` is theirs, re-pin ours so provenance
        // stays put. (Claims are safe either way: they carry signatures.)
        self.doc.get_map("meta").insert("home", home)?;
        Ok(())
    }

    fn names_map(&self) -> LoroMap {
        self.doc.get_map("names")
    }

    fn owners_map(&self) -> LoroMap {
        self.doc.get_map("owners")
    }

    /// The hash-set behind `name`, if it's bound at all.
    fn hashes_map(&self, name: &str) -> Option<LoroMap> {
        match self.names_map().get(name) {
            Some(ValueOrContainer::Container(Container::Map(m))) => Some(m),
            _ => None,
        }
    }

    /// This replica's signing identity, the public key hex that stamps
    /// claims and that `owners` entries are checked against.
    pub fn home(&self) -> &str {
        self.id.id()
    }

    /// The key recorded as claiming `name`. `None`, anyone may bind it.
    /// (The raw `owners` entry; see `Binding::owner` for the effective one.)
    pub fn owner_of(&self, name: &str) -> Option<String> {
        match self.owners_map().get(name) {
            Some(ValueOrContainer::Value(LoroValue::String(o))) => Some(o.to_string()),
            _ => None,
        }
    }

    /// The effective claimant, `binding(name).owner`. See `Binding`.
    fn claimed_home(&self, name: &str) -> Result<Option<String>> {
        Ok(self.binding(name)?.owner)
    }

    /// FCFS: refuse writes to names another key actually holds.
    fn check_owner(&self, name: &str) -> Result<()> {
        if let Some(owner) = self.claimed_home(name)? {
            if owner != self.home() {
                return Err(NamespaceError::ForeignOwned {
                    name: name.to_string(),
                    owner,
                });
            }
        }
        Ok(())
    }

    /// `check_owner`, plus taking `name` if nobody holds it. First write
    /// wins; overwriting a hollow record re-homes the name here.
    fn claim_if_free(&mut self, name: &str) -> Result<()> {
        self.check_owner(name)?;
        if self.claimed_home(name)?.as_deref() != Some(self.home()) {
            self.owners_map().insert(name, self.home())?;
        }
        Ok(())
    }

    /// Record that `name` now also refers to `hash`. The first bind claims
    /// the name for this identity; claims carry a signature, so a merged-in
    /// squat stays quarantined instead of silently joining the binding.
    pub fn bind(&mut self, name: &str, hash: &str) -> Result<()> {
        self.claim_if_free(name)?;
        let claim = self.id.claim(name, hash);
        self.names_map()
            .ensure_mergeable_map(name)?
            .insert(hash, claim)?;
        Ok(())
    }

    /// Record someone else's signed claim, the ingest path for claims
    /// that arrive outside a doc merge (e.g. a room registry relaying
    /// them). The signature must verify under its own key. On a held
    /// name it lands quarantined; on a free name the signer owns it.
    /// FCFS, and on a hollow record the signer wins it.
    pub fn record_claim(&mut self, name: &str, hash: &str, value: &str) -> Result<()> {
        let Some(pk) = claim_author(name, hash, value) else {
            return Err(NamespaceError::Message(format!(
                "claim on {name} doesn't verify"
            )));
        };
        self.names_map()
            .ensure_mergeable_map(name)?
            .insert(hash, value)?;
        if self.claimed_home(name)?.is_none() {
            self.owners_map().insert(name, pk)?;
        }
        Ok(())
    }

    /// Keep only `hash` for `name`, the user picked a winner. Owner-only:
    /// the sweep also clears merged-in foreign claims.
    pub fn resolve(&mut self, name: &str, hash: &str) -> Result<()> {
        self.claim_if_free(name)?;
        let Some(map) = self.hashes_map(name) else {
            return self.bind(name, hash);
        };
        for k in map.keys() {
            if k.as_str() != hash {
                map.delete(k.as_str())?;
            }
        }
        map.insert(hash, self.id.claim(name, hash))?;
        Ok(())
    }

    /// Keep the first (or last, if `pick_last`) hash of every conflicted
    /// name this key holds. Foreign-owned conflicts aren't ours to settle.
    pub fn resolve_all(&mut self, pick_last: bool) -> Result<usize> {
        let home = self.home().to_string();
        let conflicts: Vec<Binding> = self
            .conflicts()?
            .into_iter()
            .filter(|b| b.owner.is_none() || b.owner.as_deref() == Some(home.as_str()))
            .collect();
        let n = conflicts.len();
        for c in &conflicts {
            if let Some(h) = c.pick(pick_last) {
                self.resolve(&c.name, h)?;
            }
        }
        Ok(n)
    }

    /// Drop a name from the namespace, releasing the claim. Blobs stay
    /// on disk. Owner-only, and it also clears a claim left orphaned by
    /// a merged-in delete.
    pub fn unbind(&mut self, name: &str) -> Result<bool> {
        self.check_owner(name)?;
        let had = self.names_map().get(name).is_some() || self.owner_of(name).is_some();
        if had {
            self.names_map().delete(name)?;
            self.owners_map().delete(name)?;
        }
        Ok(had)
    }

    pub fn binding(&self, name: &str) -> Result<Binding> {
        let recorded = self.owner_of(name);
        let mut claims: Vec<Claim> = match self.hashes_map(name) {
            Some(map) => map
                .keys()
                .map(|k| {
                    let hash = k.to_string();
                    match map.get(&k) {
                        // "pk.sig", verified against (name, hash).
                        Some(ValueOrContainer::Value(LoroValue::String(v))) => {
                            match claim_author(name, &hash, &v) {
                                Some(pk) => Claim {
                                    hash,
                                    author: Some(pk),
                                    valid: true,
                                },
                                None => Claim {
                                    hash,
                                    author: None,
                                    valid: false,
                                },
                            }
                        }
                        // `true`, pre-signing authorless claim.
                        _ => Claim {
                            hash,
                            author: None,
                            valid: true,
                        },
                    }
                })
                .collect(),
            None => Vec::new(),
        };
        claims.sort_by(|a, b| a.hash.cmp(&b.hash));
        // The recorded claimant only owns the name while it holds claims.
        let owner = recorded.filter(|o| {
            claims
                .iter()
                .any(|c| c.valid && (c.author.is_none() || c.author.as_ref() == Some(o)))
        });
        Ok(Binding {
            name: name.to_string(),
            hashes: claims.iter().map(|c| c.hash.clone()).collect(),
            owner,
            claims,
        })
    }

    pub fn is_bound(&self, name: &str) -> bool {
        self.binding(name).map(|b| b.is_bound()).unwrap_or(false)
    }

    /// The authoritative hashes for `name`, the owner's claims only.
    /// Foreign-authored claims sit quarantined in [`Binding::claims`].
    pub fn hashes_of(&self, name: &str) -> Result<Vec<String>> {
        let b = self.binding(name)?;
        Ok(b.owned().iter().map(|h| h.to_string()).collect())
    }

    /// Names known to the doc, bound names plus surviving claims. A
    /// merged-in foreign `unbind` drops the hash set but not `owners[name]`,
    /// so a stolen delete can't free the name for squatting.
    pub fn names(&self) -> Vec<String> {
        let mut set: std::collections::BTreeSet<String> =
            self.names_map().keys().map(|k| k.to_string()).collect();
        set.extend(self.owners_map().keys().map(|k| k.to_string()));
        set.into_iter().collect()
    }

    pub fn name_count(&self) -> usize {
        self.names().len()
    }

    pub fn is_empty(&self) -> bool {
        self.name_count() == 0
    }

    pub fn bindings(&self) -> Result<Vec<Binding>> {
        self.names()
            .into_iter()
            .map(|name| self.binding(&name))
            .collect()
    }

    pub fn conflicts(&self) -> Result<Vec<Binding>> {
        Ok(self
            .bindings()?
            .into_iter()
            .filter(|b| b.conflict())
            .collect())
    }

    pub fn conflict_count(&self) -> usize {
        self.conflicts().map(|c| c.len()).unwrap_or(0)
    }

    pub fn conflict_names(&self) -> Vec<String> {
        self.conflicts()
            .unwrap_or_default()
            .into_iter()
            .map(|b| b.name)
            .collect()
    }

    /// Names carrying foreign-authored claims, squat attempts that the
    /// owner's next `resolve` clears.
    pub fn contested(&self) -> Result<Vec<Binding>> {
        Ok(self
            .bindings()?
            .into_iter()
            .filter(|b| b.contested())
            .collect())
    }

    pub fn contested_count(&self) -> usize {
        self.contested().map(|c| c.len()).unwrap_or(0)
    }

    pub fn overlay(&self) -> String {
        let bindings = self.bindings().unwrap_or_default();
        if bindings.is_empty() {
            return "namespace: (empty)".into();
        }
        let conflicts = bindings.iter().filter(|b| b.conflict()).count();
        let contested = bindings.iter().filter(|b| b.contested()).count();
        let mut lines = vec![format!(
            "namespace ({})  {conflicts} conflict(s)  {contested} contested",
            self.name_count()
        )];
        for b in bindings {
            lines.push(b.overlay_line());
        }
        lines.join("\n")
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "names      {}\nconflicts  {}\ncontested  {}\nempty      {}",
            self.name_count(),
            self.conflict_count(),
            self.contested_count(),
            self.is_empty()
        )
    }

    pub fn binding_overlay(&self, name: &str) -> String {
        match self.binding(name) {
            Ok(b) if b.hashes.is_empty() && b.owner.is_none() => {
                format!("namespace: no {name}")
            }
            Ok(b) => format!("{}\n{}", b.overlay_line(), b.counts_overlay()),
            Err(e) => format!("namespace: {e}"),
        }
    }
}

impl Default for Namespace {
    fn default() -> Self {
        Self::new().expect("empty namespace")
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_then_read() {
        let mut ns = Namespace::new().unwrap();
        assert!(ns.is_empty());
        ns.bind("square", "aaa").unwrap();
        let b = ns.binding("square").unwrap();
        assert_eq!(b.hashes, vec!["aaa"]);
        assert_eq!(b.hash_count(), 1);
        assert!(b.is_bound());
        assert!(!b.conflict());
        assert_eq!(b.current(), Some("aaa"));
        assert_eq!(b.short_hashes(), "aaa");
        assert!(ns.overlay().contains("square"));
        assert!(ns.is_bound("square"));
        assert!(!ns.is_bound("nope"));
        assert_eq!(ns.name_count(), 1);
        assert!(!ns.is_empty());
        assert!(
            ns.counts_overlay().contains("names      1"),
            "{}",
            ns.counts_overlay()
        );
        assert!(ns.overlay().contains("0 conflict"), "{}", ns.overlay());
        assert!(ns.binding_overlay("square").contains("square"));
        assert!(ns.binding_overlay("square").contains("hashes    1"));
        assert!(ns.binding_overlay("nope").contains("no nope"));
        assert!(ns.unbind("square").unwrap());
        assert!(ns.hashes_of("square").unwrap().is_empty());
        assert!(!ns.unbind("square").unwrap());
        let dir = std::env::temp_dir().join(format!("lit-ns-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("namespace.loro");
        ns.bind("square", "aaa").unwrap();
        ns.save_file(&path).unwrap();
        let loaded = Namespace::load_file(&path).unwrap();
        assert!(loaded.is_bound("square"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_binds_are_a_conflict() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        // Two replicas of one identity, same key, separate forks.
        let mut b = Namespace::load_with(&a.save(), a.identity().clone()).unwrap();
        a.bind("square", "hash-b").unwrap();
        b.bind("square", "hash-c").unwrap();
        a.merge(&mut b).unwrap();
        let binding = a.binding("square").unwrap();
        assert!(binding.conflict(), "{binding:?}");
        assert_eq!(binding.hashes.len(), 3);
        assert_eq!(binding.hash_count(), 3);
        assert_eq!(binding.pick(false), Some("hash-a"));
        assert_eq!(binding.pick(true), Some("hash-c"));
        assert!(a.overlay().contains("CONFLICT"), "{}", a.overlay());
        assert_eq!(a.conflict_count(), 1);
        assert_eq!(a.conflict_names(), vec!["square".to_string()]);
    }

    #[test]
    fn resolve_picks_one_hash() {
        let mut ns = Namespace::new().unwrap();
        ns.bind("square", "old").unwrap();
        ns.bind("square", "new").unwrap();
        assert!(ns.binding("square").unwrap().conflict());
        ns.resolve("square", "new").unwrap();
        let b = ns.binding("square").unwrap();
        assert_eq!(b.hashes, vec!["new".to_string()]);
        assert!(!b.conflict());
    }

    #[test]
    fn resolve_all_picks_first_or_last() {
        let mut ns = Namespace::new().unwrap();
        ns.bind("square", "aaa").unwrap();
        ns.bind("square", "zzz").unwrap();
        assert_eq!(ns.resolve_all(false).unwrap(), 1);
        assert_eq!(ns.binding("square").unwrap().current(), Some("aaa"));
        ns.bind("square", "zzz").unwrap();
        assert_eq!(ns.resolve_all(true).unwrap(), 1);
        assert_eq!(ns.binding("square").unwrap().current(), Some("zzz"));
    }

    #[test]
    fn identity_survives_save_load() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "aaa").unwrap();
        // Loading the file under the same key keeps the ownership.
        let mut b = Namespace::load_with(&a.save(), a.identity().clone()).unwrap();
        assert_eq!(a.home(), b.home());
        assert_eq!(b.owner_of("square"), Some(a.home().to_string()));
        b.bind("square", "bbb").unwrap();
        assert!(b.binding("square").unwrap().conflict());
        // Under a different key the same file reads its claims, but
        // writes to owned names are refused.
        let c = Namespace::load(&a.save()).unwrap();
        assert_ne!(a.home(), c.home());
        assert_eq!(c.owner_of("square"), Some(a.home().to_string()));
    }

    #[test]
    fn foreign_writes_are_refused() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        let mut b = Namespace::new().unwrap();
        assert_ne!(a.home(), b.home());
        b.merge(&mut a).unwrap();
        assert_eq!(b.owner_of("square"), Some(a.home().to_string()));
        assert!(b.is_bound("square"));
        for r in [b.bind("square", "evil"), b.resolve("square", "evil")] {
            assert!(
                matches!(r, Err(NamespaceError::ForeignOwned { .. })),
                "{r:?}"
            );
        }
        assert!(matches!(
            b.unbind("square"),
            Err(NamespaceError::ForeignOwned { .. })
        ));
        assert_eq!(b.hashes_of("square").unwrap(), vec!["hash-a"]);
        // A fresh name is still claimable.
        b.bind("cube", "hash-c").unwrap();
        assert_eq!(b.owner_of("cube"), Some(b.home().to_string()));
    }

    #[test]
    fn merged_squat_stays_quarantined() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        // A foreign doc bypasses the write check (crafted ops) and merges.
        // The squat is honestly signed, under *b's* key, never a's.
        let mut b = Namespace::new().unwrap();
        b.doc
            .get_map("names")
            .ensure_mergeable_map("square")
            .unwrap()
            .insert("hash-evil", b.id.claim("square", "hash-evil"))
            .unwrap();
        a.merge(&mut b).unwrap();
        let binding = a.binding("square").unwrap();
        assert!(binding.contested(), "{binding:?}");
        assert!(!binding.conflict());
        assert_eq!(binding.owned(), vec!["hash-a"]);
        assert_eq!(binding.foreign(), vec!["hash-evil"]);
        // The squat never resolves as the binding.
        assert_eq!(a.hashes_of("square").unwrap(), vec!["hash-a"]);
        assert_eq!(binding.current(), Some("hash-a"));
        assert!(a.overlay().contains("CONTESTED"), "{}", a.overlay());
        assert_eq!(a.contested_count(), 1);
        assert!(
            a.counts_overlay().contains("contested  1"),
            "{}",
            a.counts_overlay()
        );
        // The owner's resolve sweeps it.
        a.resolve("square", "hash-a").unwrap();
        let binding = a.binding("square").unwrap();
        assert!(!binding.contested());
        assert_eq!(binding.hashes, vec!["hash-a"]);
    }

    #[test]
    fn crafted_unbind_leaves_a_hollow_claim() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        let mut b = Namespace::new().unwrap();
        b.merge(&mut a).unwrap();
        // A crafted op deletes the hash set, bypassing the owner check.
        b.doc.get_map("names").delete("square").unwrap();
        a.merge(&mut b).unwrap();
        // The raw `owners` record survives, but hollow now: it holds no
        // claims, so it locks nobody out. The owner rebinds freely, and
        // anyone else can claim it too (FCFS, see module docs).
        assert_eq!(a.owner_of("square"), Some(a.home().to_string()));
        assert!(a.names().contains(&"square".to_string()));
        assert!(!a.is_bound("square"));
        a.bind("square", "hash-a").unwrap();
        assert_eq!(a.hashes_of("square").unwrap(), vec!["hash-a"]);
        // Owner releases → claimable again.
        a.unbind("square").unwrap();
        assert_eq!(a.owner_of("square"), None);
        let mut d = Namespace::new().unwrap();
        d.merge(&mut a).unwrap();
        d.bind("square", "theirs").unwrap();
        assert_eq!(d.owner_of("square"), Some(d.home().to_string()));
    }

    #[test]
    fn forged_claim_values_stay_quarantined() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        // Crafted: a claim *claiming* a's key but signed by b — or
        // gibberish. Neither can produce a sig that verifies under a's
        // key, so both land invalid → contested, never owned.
        let b = Namespace::new().unwrap();
        let fake = format!("{}.{}", a.home(), b.id.sign(b"forged"));
        for bad in [fake, "not-a-claim".to_string()] {
            b.doc
                .get_map("names")
                .ensure_mergeable_map("square")
                .unwrap()
                .insert(&format!("hash-{bad}"), bad.clone())
                .unwrap();
        }
        let mut b = b;
        a.merge(&mut b).unwrap();
        let binding = a.binding("square").unwrap();
        assert!(binding.contested(), "{binding:?}");
        assert_eq!(binding.owned(), vec!["hash-a"]);
        assert_eq!(binding.foreign().len(), 2);
        // Forged claims can't even win an *empty* name via merge craft:
        // claimable is decided by held claims, and theirs prove nothing.
        a.unbind("square").unwrap();
        a.bind("square", "hash-b").unwrap();
        assert_eq!(a.owner_of("square"), Some(a.home().to_string()));
    }

    #[test]
    fn hollow_owner_overwrite_cant_lock_the_holder() {
        let mut a = Namespace::new().unwrap();
        a.bind("square", "hash-a").unwrap();
        // Crafted: b syncs a's doc, then flips the owners record to its own
        // key without landing any claims, a later write, so it wins the
        // owners LWW.
        let mut b = Namespace::new().unwrap();
        b.merge(&mut a).unwrap();
        b.doc.get_map("owners").insert("square", b.home()).unwrap();
        a.merge(&mut b).unwrap();
        let binding = a.binding("square").unwrap();
        // b's record is hollow — the name's still effectively a's, and
        // a's claims show as authored-foreign until a writes again.
        assert!(binding.contested(), "{binding:?}");
        a.bind("square", "hash-b").unwrap();
        assert_eq!(a.owner_of("square"), Some(a.home().to_string()));
        assert!(!a.binding("square").unwrap().contested());
        assert_eq!(
            a.binding("square").unwrap().owned().len(),
            2,
            "{:?}",
            a.binding("square")
        );
    }

    #[test]
    fn record_claim_ingests_signed_foreign_claims() {
        // The registry path: b signs a claim, a records it, no merge.
        let mut a = Namespace::new().unwrap();
        let b = Namespace::new().unwrap();
        let claim = b.id.claim("square", "hash-b");
        a.record_claim("square", "hash-b", &claim).unwrap();
        // Free name → the signer owns it here, not the recorder.
        assert_eq!(a.owner_of("square"), Some(b.home().to_string()));
        assert_eq!(a.hashes_of("square").unwrap(), vec!["hash-b"]);
        assert!(matches!(
            a.bind("square", "mine"),
            Err(NamespaceError::ForeignOwned { .. })
        ));
        // A bad signature never records.
        assert!(a.record_claim("cube", "hash-c", "garbage").is_err());
        assert!(!a.names().contains(&"cube".to_string()));
        // On a held name the foreign claim quarantines as contested.
        a.bind("circle", "hash-a").unwrap();
        let foreign = b.id.claim("circle", "hash-b");
        a.record_claim("circle", "hash-b", &foreign).unwrap();
        let binding = a.binding("circle").unwrap();
        assert!(binding.contested());
        assert_eq!(binding.owned(), vec!["hash-a"]);
    }
}
