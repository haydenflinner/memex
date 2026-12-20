//! Content-addressed Mimas items sitting beside Loro names.
//!
//! Hashed function bodies live in a blob directory. The namespace document
//! maps names to those hashes. Two hashes on one name after a merge is the
//! update-callers UI, not a silent last-write-win.

pub mod blobs;
#[cfg(not(target_arch = "wasm32"))]
pub mod deletion_guard;
pub mod identity;
pub mod namespace;
#[cfg(not(target_arch = "wasm32"))]
pub mod shared_folder;
pub mod workspace;

/// Extraction/canonicalization/hashing machinery lives in `mimas-hash`
/// (lib name `hash`); re-exported so `literate_store::extract::…` paths
/// keep working.
pub use hash as extract;

pub use blobs::{is_blob_hash, BlobDir};
#[cfg(not(target_arch = "wasm32"))]
pub use deletion_guard::{DeletionGuardError, DeletionGuardKeyStore};
pub use extract::{
    apply_item, apply_item_span, at_byte, at_line, caller_count, callers, callers_counts_overlay,
    callers_overlay, callers_page_overlay, extract, fn_count, fn_counts_overlay, hash_item,
    hashes_overlay, named, names, rename_fn, unique_copy_name, unique_name, Item,
};
pub use identity::{claim_bytes, verify_claim, Identity};
pub use namespace::{Binding, Namespace, KIND as NAMESPACE_KIND};
#[cfg(not(target_arch = "wasm32"))]
pub use shared_folder::{
    apply_mirror_plan, decode_manifest, encode_manifest, format_conflict_copy_path, list_snapshots,
    load_snapshot, manifest_snapshot_hash, plan_reconcile, resolve_under_root, scan_root,
    snapshot_dir, validate_rel_path, validate_scope_id, write_snapshot, FolderManifest,
    ManifestEntry, MirrorReport, ReconcileOp, ReconcilePlan, SharedFolderError, SyncBinding,
};
pub use workspace::{InstanceEntry, PageEntry, Workspace, KIND as WORKSPACE_KIND};

/// Hash every top-level function, store the bytes, bind the names.
/// `use "…"` includes don't resolve. Page hosts want [`publish_in`].
pub fn publish(
    source: &str,
    ns: &mut Namespace,
    blobs: &BlobDir,
) -> Result<PublishReport, PublishError> {
    publish_in(source, |_| None, ns, blobs)
}

/// [`publish`] with `use "…"` resolution: `resolve` maps a used page name
/// to its source, so scoped dep edges cross the page boundary the way the
/// interpreter resolves them.
pub fn publish_in(
    source: &str,
    resolve: impl FnMut(&str) -> Option<String>,
    ns: &mut Namespace,
    blobs: &BlobDir,
) -> Result<PublishReport, PublishError> {
    let globals = extract::Globals::for_page(source, resolve);
    publish_items(&extract(source), None, &globals, ns, blobs)
}

/// Hash one named function. Callers are still computed against the whole page.
pub fn publish_named(
    source: &str,
    name: &str,
    ns: &mut Namespace,
    blobs: &BlobDir,
) -> Result<PublishReport, PublishError> {
    publish_named_in(source, name, |_| None, ns, blobs)
}

/// [`publish_named`] with `use "…"` resolution. See [`publish_in`].
pub fn publish_named_in(
    source: &str,
    name: &str,
    resolve: impl FnMut(&str) -> Option<String>,
    ns: &mut Namespace,
    blobs: &BlobDir,
) -> Result<PublishReport, PublishError> {
    let globals = extract::Globals::for_page(source, resolve);
    publish_items(&extract(source), Some(name), &globals, ns, blobs)
}

fn publish_items(
    items: &[Item],
    only: Option<&str>,
    globals: &extract::Globals,
    ns: &mut Namespace,
    blobs: &BlobDir,
) -> Result<PublishReport, PublishError> {
    if let Some(name) = only {
        if named(items, name).is_none() {
            return Err(PublishError::Unknown(name.to_string()));
        }
    }
    let scoped_blobs = blobs.scoped();
    let mut published = Vec::new();
    let mut refused = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if only.is_some_and(|n| n != item.name) {
            continue;
        }
        // FCFS: a name held by another key isn't ours to rebind.
        // `binding().owner` is the effective claimant, hollow `owners`
        // records don't count.
        if let Some(owner) = ns.binding(&item.name)?.owner {
            if owner != ns.home() {
                refused.push(Refused {
                    name: item.name.clone(),
                    owner,
                });
                continue;
            }
        }
        let previous = ns.hashes_of(&item.name)?;
        let hash = blobs.put(item.canonical_source().as_bytes())?;
        // The scoped blob is the decl's address-able text, its
        // post-substitution canonical form, or the whole joined cycle
        // blob when the decl sits in an SCC, stored under the key part
        // of its address (`G:i` members share the `G` blob). When the
        // source won't scope-parse the stored form is the token-level
        // canonical text, matching the address fallback.
        let scoped_hash = globals.address(index).to_string();
        let stored = scoped_blobs.put(globals.blob_text(index).as_bytes())?;
        debug_assert_eq!(stored, extract::Globals::blob_key(&scoped_hash));
        let changed = !previous.is_empty() && !previous.iter().any(|h| h == &hash);
        ns.resolve(&item.name, &hash)?;
        published.push(Published {
            name: item.name.clone(),
            hash,
            scoped_hash,
            changed,
            callers: callers(items, &item.name)
                .into_iter()
                .map(str::to_string)
                .collect(),
        });
    }
    Ok(PublishReport {
        items: published,
        refused,
        conflicts: ns.conflicts()?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub name: String,
    /// Token-level content hash, the `blobs/` address.
    pub hash: String,
    /// Scoped address, the `blobs-scoped/` fetch key, or `key:i` when
    /// the fn is member `i` of a dependency cycle's joined group blob.
    /// Equals `hash` when the item's source can't scope-parse.
    pub scoped_hash: String,
    pub changed: bool,
    pub callers: Vec<String>,
}

impl Published {
    pub fn needs_update(&self) -> bool {
        self.changed && !self.callers.is_empty()
    }
}

/// A fn whose name is claimed by another key, not bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub name: String,
    /// The claimant's public key hex.
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishReport {
    pub items: Vec<Published>,
    /// Fns skipped because their names are foreign-owned.
    pub refused: Vec<Refused>,
    pub conflicts: Vec<Binding>,
}

impl PublishReport {
    pub fn overlay(&self) -> String {
        if self.is_empty() {
            return "no fn items".into();
        }
        let mut lines: Vec<String> = self
            .items
            .iter()
            .map(|p| {
                let short = short_hash(&p.hash);
                if p.needs_update() {
                    format!("{}  {short}  UPDATE {}", p.name, p.callers.join(", "))
                } else if p.callers.is_empty() {
                    format!("{}  {short}", p.name)
                } else {
                    format!("{}  {short}  <- {}", p.name, p.callers.join(", "))
                }
            })
            .collect();
        for r in &self.refused {
            lines.push(format!(
                "REFUSED {}  claimed by {}",
                r.name,
                crate::short_hash(&r.owner)
            ));
        }
        for c in &self.conflicts {
            lines.push(format!(
                "CONFLICT {} has {} hashes — pick one (callers must update)",
                c.name,
                c.hash_count()
            ));
        }
        lines.join("\n")
    }

    pub fn update_count(&self) -> usize {
        self.items.iter().filter(|p| p.needs_update()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.conflicts.is_empty() && self.refused.is_empty()
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    pub fn refused_count(&self) -> usize {
        self.refused.len()
    }

    pub fn conflict_count(&self) -> usize {
        self.conflicts.len()
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "published {}\nupdates   {}\nrefused   {}\nconflicts {}\nempty     {}",
            self.item_count(),
            self.update_count(),
            self.refused_count(),
            self.conflict_count(),
            self.is_empty()
        )
    }
}

pub fn short_hash(hash: &str) -> &str {
    hash.get(..10).unwrap_or(hash)
}

/// Link a scoped address (`S`, or `G:i` for a cycle member) against
/// this store's `blobs-scoped/` dir. The whole reachable module, deps
/// emitted before dependents. The read half of [`publish`]: a scoped
/// blob's `@dep:` markers are themselves fetch keys, so no manifest or
/// name table is consulted.
pub fn link(addr: &str, blobs: &BlobDir) -> Result<extract::Linked, extract::LinkError> {
    let scoped = blobs.scoped();
    extract::link::link(addr, |key| scoped.get_text(key).ok())
}

/// What a `use "…"` name asks for. `use "page"` tracks the live page;
/// `use "page@H"` pins the include to the module blob at `H`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseTarget<'a> {
    /// No pin, resolve through the host's live page lookup. Carries
    /// the *whole* name: an `@` that isn't followed by a 64-hex tail is
    /// ordinary name text, not a pin.
    Live(&'a str),
    /// `page@H`, `page` is a human hint (which page the pin was taken
    /// from); resolution keys on `hash` alone.
    Pinned { page: &'a str, hash: &'a str },
}

/// Split a `use` name into its target. Only a trailing `@<64-hex>`
/// pins, `use "page"` and `use "we@rd"` (a legal `@` in the middle of
/// a name) are both live lookups.
pub fn use_target(name: &str) -> UseTarget<'_> {
    match name.rsplit_once('@') {
        Some((page, hash)) if is_blob_hash(hash) => UseTarget::Pinned { page, hash },
        _ => UseTarget::Live(name),
    }
}

/// The `resolve` half of `use "…"`. Feed the returned closure to
/// `splice_includes`, `Globals::for_page`, or any host include walk.
/// Pinned names fetch the module blob from `modules` (a miss resolves
/// to `None`, a missing include, never a silent fallthrough to live);
/// live names defer to `page`, the host's ordinary page lookup.
pub fn resolve_use<'a>(
    modules: &'a BlobDir,
    page: impl FnMut(&str) -> Option<String> + 'a,
) -> impl FnMut(&str) -> Option<String> + 'a {
    resolve_use_in(modules, |_| None, page)
}

/// [`resolve_use`] plus a doc-blob source: page docs carry pinned
/// modules in their `blobs` map (the web host writes them at pin time
/// so they sync with the page), so `blob` answers "does any loaded
/// page hold this hash". The content is addressed. Any holder serves
/// it; `modules` remains the on-disk fallback.
pub fn resolve_use_in<'a>(
    modules: &'a BlobDir,
    mut blob: impl FnMut(&str) -> Option<String> + 'a,
    mut page: impl FnMut(&str) -> Option<String> + 'a,
) -> impl FnMut(&str) -> Option<String> + 'a {
    move |name| match use_target(name) {
        UseTarget::Pinned { hash, .. } => blob(hash).or_else(|| modules.get_text(hash).ok()),
        UseTarget::Live(name) => page(name),
    }
}

/// Write the page's scoped blobs (the blob half of what [`publish_in`]
/// performs) without touching the namespace. Returns the own-page
/// `(name, scoped_addr)` manifest in declaration order; pinning needs
/// exactly that, and none of the binding.
fn store_scoped_blobs(
    source: &str,
    resolve: impl FnMut(&str) -> Option<String>,
    blobs: &BlobDir,
) -> std::io::Result<Vec<(String, String)>> {
    let globals = extract::Globals::for_page(source, resolve);
    let scoped = blobs.scoped();
    // Own items *and* the assembled `use` decls: a member's `@dep:` edge
    // is a fetch key the pin's link resolves against this dir, so every
    // decl in the page's closure needs its blob on disk.
    for i in 0..globals.items().len() {
        scoped.put(globals.blob_text(i).as_bytes())?;
    }
    let entries = extract(source)
        .iter()
        .enumerate()
        .map(|(i, item)| (item.name.clone(), globals.address(i).to_string()))
        .collect();
    Ok(entries)
}

/// The thing a pin carries: `hash` is the module blob's address. The
/// `H` a `use "page@H"` line pins to, and `linked` the module itself,
/// kept for callers that want to inspect what was frozen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub hash: String,
    pub linked: extract::Linked,
}

/// Pin the dep page's *current* content: write its scoped blobs, link
/// every own fn name-preserving into one self-contained module
/// (transitively pinning its own `use` graph at today's addresses), and
/// store the module under `blobs-modules/`. The returned hash is what
/// `use "page@H"` resolves. The pin never needs a prior `publish`.
///
/// `resolve` is the dep page's own `use "…"` lookup. Feed it
/// [`resolve_use`] to let *its* `page@H` includes pin recursively.
pub fn pin_page(
    source: &str,
    resolve: impl FnMut(&str) -> Option<String>,
    blobs: &BlobDir,
) -> Result<Pinned, PinError> {
    let entries = store_scoped_blobs(source, resolve, blobs)?;
    let pairs: Vec<(&str, &str)> = entries
        .iter()
        .map(|(name, addr)| (name.as_str(), addr.as_str()))
        .collect();
    let scoped = blobs.scoped();
    let linked = extract::link::link_named(&pairs, |k| scoped.get_text(k).ok())?;
    let hash = blobs.modules().put(linked.source.as_bytes())?;
    Ok(Pinned { hash, linked })
}

#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Link(#[from] extract::LinkError),
}

/// Whether a page pointer still matches the extracted body and blob bytes.
pub fn hashed_drift(
    name: &str,
    hash: &str,
    extracted: &[Item],
    blobs: &BlobDir,
) -> Option<&'static str> {
    match named(extracted, name) {
        None => Some("not on page"),
        Some(item) => blobs.drift(hash, &item.canonical_source()),
    }
}

pub(crate) fn create_parent(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

/// Replace `path` with `bytes` all at once: write a sibling temp file,
/// fsync it, then rename it over `path`. A crash leaves either the old
/// file or the new one. Never a truncated mix. Truncate-in-place
/// (`fs::write`) could leave a half-written namespace or workspace.
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    create_parent(path)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp-{}", uuid::Uuid::new_v4().simple()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Names whose bound hashes are not in the blob directory (a merge without bytes).
pub fn missing_blobs(
    ns: &Namespace,
    blobs: &BlobDir,
) -> Result<Vec<(String, String)>, PublishError> {
    let mut out = Vec::new();
    for b in ns.bindings()? {
        for h in &b.hashes {
            if !blobs.contains(h) {
                out.push((b.name.clone(), h.clone()));
            }
        }
    }
    Ok(out)
}

/// Hashes on disk that no name currently points at.
pub fn orphan_blobs(ns: &Namespace, blobs: &BlobDir) -> Result<Vec<String>, PublishError> {
    let mut bound = std::collections::BTreeSet::new();
    for b in ns.bindings()? {
        bound.extend(b.hashes);
    }
    Ok(blobs
        .list()?
        .into_iter()
        .filter(|h| !bound.contains(h))
        .collect())
}

/// `(holder, addr)` pairs. A stored scoped blob's `@dep:` edge names a
/// blob key `blobs-scoped/` doesn't hold, so [`link`] of the holder
/// fails on that fetch. The scoped dir's "missing" notion: the
/// namespace only binds token hashes, so this sweep is dir-internal,
/// edges pointing at nothing.
pub fn dangling_scoped(blobs: &BlobDir) -> Result<Vec<(String, String)>, PublishError> {
    let scoped = blobs.scoped();
    let mut out = Vec::new();
    for key in scoped.list()? {
        let Ok(text) = scoped.get_text(&key) else {
            continue;
        };
        for addr in extract::link::dep_addrs(&text) {
            if !scoped.contains(extract::Globals::blob_key(&addr)) {
                out.push((key.clone(), addr));
            }
        }
    }
    Ok(out)
}

/// Scoped blob keys no *other* scoped blob's `@dep:` edge reaches.
/// Unlike `blobs/` orphans this is not a garbage list. The real roots
/// (a `use "page@H"` pin, a `#/…~name:addr` fn link, a `link(addr)`
/// caller) all live outside the dir, so an unreferenced blob may be a
/// live entry point. Useful as a root-candidate listing; the dir is
/// derivable, so wipe-and-republish stays the cleanup story.
pub fn unreferenced_scoped(blobs: &BlobDir) -> Result<Vec<String>, PublishError> {
    let scoped = blobs.scoped();
    let keys = scoped.list()?;
    let mut reached = std::collections::HashSet::new();
    for key in &keys {
        let Ok(text) = scoped.get_text(key) else {
            continue;
        };
        for addr in extract::link::dep_addrs(&text) {
            reached.insert(extract::Globals::blob_key(&addr).to_string());
        }
    }
    Ok(keys.into_iter().filter(|k| !reached.contains(k)).collect())
}

/// Scoped-dir health for the inspect overlay: blob count, dangling
/// edges, and how many blobs are unreferenced inside the dir.
pub fn scoped_sweep_overlay(blobs: &BlobDir) -> Result<String, PublishError> {
    let scoped = blobs.scoped();
    let total = scoped.len()?;
    let dangling = dangling_scoped(blobs)?;
    let roots = unreferenced_scoped(blobs)?;
    let mut lines = vec![format!("scoped     {total}")];
    if !roots.is_empty() {
        lines.push(format!("roots?     {}", roots.len()));
    }
    for (holder, addr) in &dangling {
        lines.push(format!(
            "  dangling {} wants {}",
            short_hash(holder),
            short_hash(addr)
        ));
    }
    Ok(lines.join("\n"))
}

pub fn missing_count(ns: &Namespace, blobs: &BlobDir) -> Result<usize, PublishError> {
    Ok(missing_blobs(ns, blobs)?.len())
}

pub fn orphan_count(ns: &Namespace, blobs: &BlobDir) -> Result<usize, PublishError> {
    Ok(orphan_blobs(ns, blobs)?.len())
}

/// Namespace bindings plus missing/orphan blob lines for the inspect overlay.
pub fn namespace_disk_overlay(ns: &Namespace, blobs: &BlobDir) -> Result<String, PublishError> {
    let mut text = ns.overlay();
    append_block(&mut text, &missing_overlay(ns, blobs)?);
    append_block(&mut text, &orphan_overlay(ns, blobs)?);
    Ok(text)
}

/// Binding, blob, missing, and orphan counts for the inspect overlay.
pub fn namespace_counts_overlay(ns: &Namespace, blobs: &BlobDir) -> String {
    format!(
        "{}\n{}\nmissing    {}\norphans    {}",
        ns.counts_overlay(),
        blobs.counts_overlay(),
        missing_count(ns, blobs).unwrap_or(0),
        orphan_count(ns, blobs).unwrap_or(0),
    )
}

pub fn missing_overlay(ns: &Namespace, blobs: &BlobDir) -> Result<String, PublishError> {
    let missing = missing_blobs(ns, blobs)?;
    if missing.is_empty() {
        return Ok(String::new());
    }
    let mut lines = vec!["missing blobs".into()];
    for (name, hash) in &missing {
        lines.push(format!("  {name}  {}", short_hash(hash)));
    }
    Ok(lines.join("\n"))
}

pub fn orphan_overlay(ns: &Namespace, blobs: &BlobDir) -> Result<String, PublishError> {
    let orphans = orphan_blobs(ns, blobs)?;
    if orphans.is_empty() {
        return Ok(String::new());
    }
    let mut lines = vec![format!("orphans ({})", orphans.len())];
    for hash in &orphans {
        lines.push(format!("  {}", short_hash(hash)));
    }
    Ok(lines.join("\n"))
}

fn append_block(text: &mut String, block: &str) {
    if block.is_empty() {
        return;
    }
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(block);
}

#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("no fn {0}")]
    Unknown(String),
    #[error(transparent)]
    Namespace(#[from] namespace::NamespaceError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_binds_and_finds_callers() {
        let dir = std::env::temp_dir().join(format!("lit-pub-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let src = "fn square(n: int) -> int { n * n }\nfn twice(n: int) -> int { square(n) }\n";
        let report = publish(src, &mut ns, &blobs).unwrap();
        assert_eq!(report.items.len(), 2);
        assert_eq!(report.item_count(), 2);
        assert!(!report.is_empty());
        assert!(
            report.counts_overlay().contains("published 2"),
            "{}",
            report.counts_overlay()
        );
        let square = report.items.iter().find(|p| p.name == "square").unwrap();
        assert_eq!(square.callers, vec!["twice".to_string()]);
        assert!(!square.changed);
        let items = extract(src);
        assert_eq!(hashed_drift("square", &square.hash, &items, &blobs), None);
        assert_eq!(
            hashed_drift("ghost", "deadbeef", &items, &blobs),
            Some("not on page")
        );
        assert!(report.conflicts.is_empty());
        let again = publish(src, &mut ns, &blobs).unwrap();
        assert!(again.conflicts.is_empty(), "{}", again.overlay());
        assert!(!again.items.iter().any(|p| p.changed));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn publish_named_hashes_only_that_function() {
        let dir = std::env::temp_dir().join(format!("lit-one-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let src = "fn square(n: int) -> int { n * n }\nfn twice(n: int) -> int { square(n) }\n";
        let report = publish_named(src, "square", &mut ns, &blobs).unwrap();
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].name, "square");
        assert_eq!(report.items[0].callers, vec!["twice".to_string()]);
        assert!(ns.hashes_of("twice").unwrap().is_empty());
        let err = publish_named(src, "nope", &mut ns, &blobs).unwrap_err();
        assert!(matches!(err, PublishError::Unknown(_)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn changing_a_callee_marks_callers_to_update() {
        let dir = std::env::temp_dir().join(format!("lit-upd-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        publish(
            "fn square() { 1 }\nfn twice() { square() }\n",
            &mut ns,
            &blobs,
        )
        .unwrap();
        let report = publish(
            "fn square() { 2 }\nfn twice() { square() }\n",
            &mut ns,
            &blobs,
        )
        .unwrap();
        let square = report.items.iter().find(|p| p.name == "square").unwrap();
        assert!(square.changed);
        assert_eq!(square.callers, vec!["twice".to_string()]);
        assert!(square.needs_update());
        assert_eq!(report.update_count(), 1);
        assert!(
            report.overlay().contains("UPDATE twice"),
            "{}",
            report.overlay()
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_edits_of_the_same_name_conflict() {
        let dir_a = std::env::temp_dir().join(format!("lit-a-{}", uuid::Uuid::new_v4()));
        let dir_b = std::env::temp_dir().join(format!("lit-b-{}", uuid::Uuid::new_v4()));
        let mut ns = Namespace::new().unwrap();
        let blobs_a = BlobDir::new(&dir_a);
        publish("fn square() { 1 }\n", &mut ns, &blobs_a).unwrap();
        let mut other = Namespace::load_with(&ns.save(), ns.identity().clone()).unwrap();
        let blobs_b = BlobDir::new(&dir_b);
        publish("fn square() { 2 }\n", &mut ns, &blobs_a).unwrap();
        publish("fn square() { 3 }\n", &mut other, &blobs_b).unwrap();
        ns.merge(&mut other).unwrap();
        let conflicts = ns.conflicts().unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].name, "square");
        assert_eq!(conflicts[0].hashes.len(), 2);
        std::fs::remove_dir_all(dir_a).ok();
        std::fs::remove_dir_all(dir_b).ok();
    }

    #[test]
    fn publish_refuses_foreign_names() {
        let dir_a = std::env::temp_dir().join(format!("lit-fa-{}", uuid::Uuid::new_v4()));
        let dir_b = std::env::temp_dir().join(format!("lit-fb-{}", uuid::Uuid::new_v4()));
        let blobs_a = BlobDir::new(&dir_a);
        let blobs_b = BlobDir::new(&dir_b);
        let mut a = Namespace::new().unwrap();
        publish("fn square() { 1 }\n", &mut a, &blobs_a).unwrap();
        // b merges a's namespace: `square` is theirs.
        let mut b = Namespace::new().unwrap();
        b.merge(&mut a).unwrap();
        let report = publish("fn square() { 999 }\nfn mine() { 1 }\n", &mut b, &blobs_b).unwrap();
        assert_eq!(report.refused.len(), 1);
        assert_eq!(report.refused[0].name, "square");
        assert_eq!(report.refused[0].owner, a.home());
        assert_eq!(report.item_count(), 1);
        assert!(!report.is_empty());
        assert!(
            report.overlay().contains("REFUSED square"),
            "{}",
            report.overlay()
        );
        assert!(
            report.counts_overlay().contains("refused   1"),
            "{}",
            report.counts_overlay()
        );
        // The refused fn never rebinds; the free name bound normally.
        assert_eq!(b.hashes_of("square").unwrap().len(), 1);
        assert_eq!(b.owner_of("square"), Some(a.home().to_string()));
        assert_eq!(b.owner_of("mine"), Some(b.home().to_string()));
        std::fs::remove_dir_all(dir_a).ok();
        std::fs::remove_dir_all(dir_b).ok();
    }

    #[test]
    fn missing_blobs_lists_hashes_not_on_disk() {
        let dir = std::env::temp_dir().join(format!("lit-miss-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let hash = blake3::hash(b"fn square() {}").to_hex().to_string();
        ns.bind("square", &hash).unwrap();
        let missing = missing_blobs(&ns, &blobs).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].0, "square");
        assert_eq!(missing_count(&ns, &blobs).unwrap(), 1);
        assert!(missing_overlay(&ns, &blobs).unwrap().contains("square"));
        assert!(
            namespace_counts_overlay(&ns, &blobs).contains("missing    1"),
            "{}",
            namespace_counts_overlay(&ns, &blobs)
        );
        blobs.put_at(&hash, b"fn square() {}").unwrap();
        assert!(missing_blobs(&ns, &blobs).unwrap().is_empty());
        assert_eq!(missing_count(&ns, &blobs).unwrap(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    /// `use "…"` crosses the page boundary: the used page's fns join the
    /// dep table, scoped blobs land in `blobs-scoped/` (not `blobs/`), and
    /// an include's body edit moves the caller's scoped hash while its
    /// token hash stands.
    #[test]
    fn publish_in_links_across_pages() {
        let dir = std::env::temp_dir().join(format!("lit-xp-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let kit = "fn row() -> int { 42 }\n";
        let page = "use \"kit\";\nfn go() -> int { row() }\n";
        let report = publish_in(
            page,
            |n| (n == "kit").then(|| kit.to_string()),
            &mut ns,
            &blobs,
        )
        .unwrap();
        assert_eq!(report.items.len(), 1);
        let go = &report.items[0];
        let scoped_dir = blobs.scoped();
        assert!(scoped_dir.contains(&go.scoped_hash));
        // The scoped blob is the post-substitution form, the `row` call
        // is a `@dep:` marker naming the callee's scoped address (which
        // for a leaf fn equals its token hash).
        let text = scoped_dir.get_text(&go.scoped_hash).unwrap();
        assert!(text.contains("@dep:"), "{text}");
        let kit_row_hash = hash_item(kit);
        assert!(text.contains(&kit_row_hash), "{text}");
        assert!(!blobs.contains(&kit_row_hash)); // kit itself wasn't published
                                                 // Token-level blob for `go` is its own canonical form.
        assert_eq!(go.hash, hash_item("fn go() -> int { row() }"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scoped_dir_is_a_sibling_of_blobs() {
        let dir = std::env::temp_dir().join(format!("lit-sib-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(dir.join("blobs"));
        assert_eq!(blobs.scoped().root(), dir.join("blobs-scoped").as_path());
        // Publishing writes both dirs; the namespaces differ the moment a
        // body has something to substitute (here the param `x` → `@v0`).
        let mut ns = Namespace::new().unwrap();
        publish("fn leaf(x: int) -> int { x }\n", &mut ns, &blobs).unwrap();
        assert_eq!(blobs.len().unwrap(), 1);
        assert_eq!(blobs.scoped().len().unwrap(), 1);
        assert_ne!(blobs.list().unwrap(), blobs.scoped().list().unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scoped_sweep_finds_dangling_edges() {
        let dir = std::env::temp_dir().join(format!("lit-scoped-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        publish(
            "fn square() { 1 }\nfn twice() { square() }\n",
            &mut ns,
            &blobs,
        )
        .unwrap();
        // A healthy dir: twice's blob references square's, nothing dangles,
        // square is referenced, twice is a root candidate.
        assert!(dangling_scoped(&blobs).unwrap().is_empty());
        let roots = unreferenced_scoped(&blobs).unwrap();
        assert_eq!(roots.len(), 1, "{roots:?}");
        // Delete the dep, twice's `@dep:` edge now points at nothing.
        let scoped = blobs.scoped();
        let held = scoped
            .list()
            .unwrap()
            .into_iter()
            .find(|k| !roots.contains(k))
            .unwrap();
        std::fs::remove_file(scoped.path(&held).unwrap()).unwrap();
        let dangling = dangling_scoped(&blobs).unwrap();
        assert_eq!(dangling.len(), 1, "{dangling:?}");
        assert_eq!(dangling[0].0, roots[0]);
        assert_eq!(dangling[0].1, held);
        let overlay = scoped_sweep_overlay(&blobs).unwrap();
        assert!(overlay.contains("dangling"), "{overlay}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dep_addrs_skips_strings_and_reads_markers() {
        // One dep marker is a fetch key; the same text inside a string is not.
        let blob = format!(
            "fn _() {{ let s = \"@dep:{}\"; @dep:{} () }}",
            "a".repeat(64),
            "b".repeat(64)
        );
        assert_eq!(extract::link::dep_addrs(&blob), vec!["b".repeat(64)],);
        // f-string interpolation counts; `G:i` group addrs keep the member.
        let blob = format!(
            "fn _() {{ f\"{{ @dep:{} () }}\"; @dep:{}:1 () }}",
            "c".repeat(64),
            "d".repeat(64)
        );
        let deps = extract::link::dep_addrs(&blob);
        assert!(deps.contains(&"c".repeat(64)), "{deps:?}");
        assert!(deps.contains(&format!("{}:1", "d".repeat(64))), "{deps:?}");
    }

    #[test]
    fn orphan_blobs_are_unbound_hashes() {
        let dir = std::env::temp_dir().join(format!("lit-orph-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let src = "fn square(n: int) -> int { n * n }\n";
        publish(src, &mut ns, &blobs).unwrap();
        assert!(orphan_blobs(&ns, &blobs).unwrap().is_empty());
        ns.unbind("square").unwrap();
        let orphans = orphan_blobs(&ns, &blobs).unwrap();
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphan_count(&ns, &blobs).unwrap(), 1);
        assert!(orphan_overlay(&ns, &blobs).unwrap().contains("orphans (1)"));
        assert!(namespace_disk_overlay(&ns, &blobs)
            .unwrap()
            .contains("orphans"));
        assert!(
            namespace_counts_overlay(&ns, &blobs).contains("orphans    1"),
            "{}",
            namespace_counts_overlay(&ns, &blobs)
        );
        std::fs::remove_dir_all(dir).ok();
    }

    /// Publish then load: a page with a mutual-recursion cycle stores one
    /// group blob for the pair plus lone blobs, and `link` rebuilds the
    /// whole reachable module from the root's `G:i` address alone.
    #[test]
    fn publish_then_link_round_trips() {
        let dir = std::env::temp_dir().join(format!("lit-link-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut ns = Namespace::new().unwrap();
        let src = "fn even(n: int) -> bool { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n: int) -> bool { if n == 0 { false } else { even(n - 1) } }\nfn main() -> bool { even(10) }\n";
        let report = publish(src, &mut ns, &blobs).unwrap();
        // even/odd are one cycle: two member addresses sharing a blob.
        let even = report.items.iter().find(|p| p.name == "even").unwrap();
        let odd = report.items.iter().find(|p| p.name == "odd").unwrap();
        assert!(even.scoped_hash.ends_with(":0"), "{}", even.scoped_hash);
        assert!(odd.scoped_hash.ends_with(":1"), "{}", odd.scoped_hash);
        assert_eq!(
            extract::Globals::blob_key(&even.scoped_hash),
            extract::Globals::blob_key(&odd.scoped_hash)
        );
        let main = report.items.iter().find(|p| p.name == "main").unwrap();
        let linked = link(&main.scoped_hash, &blobs).unwrap();
        assert_eq!(linked.items.len(), 3);
        assert!(!linked.source.contains('@'), "{}", linked.source);
        assert_eq!(extract(&linked.source).len(), 3);
        // Every address the manifest names lands in the module.
        for item in &linked.items {
            assert!(linked.source.contains(&format!("fn {}", item.name)));
        }
        // A missing scoped blob is a clean error, not a panic.
        let ghost = "0".repeat(64);
        assert!(matches!(
            link(&ghost, &blobs),
            Err(extract::LinkError::MissingBlob(_))
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `use "helpers"` tracks live source; `use "helpers@H"` splices the
    /// module blob frozen at pin time, the same caller compiles against
    /// whichever it names, and runs accordingly.
    #[test]
    fn pinned_use_freezes_the_dep() {
        let dir = std::env::temp_dir().join(format!("lit-pin-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let v1 = "fn helper() -> int { 1 }\nfn extra() -> int { 9 }\n";
        let pinned = pin_page(v1, |_| None, &blobs).unwrap();
        // The module keeps member names and carries both fns.
        assert!(pinned.linked.source.contains("fn helper"));
        assert!(pinned.linked.source.contains("fn extra"));
        assert!(
            !pinned.linked.source.contains('@'),
            "{}",
            pinned.linked.source
        );
        assert!(blobs.modules().contains(&pinned.hash));
        // helpers moved on, latest is v2.
        let live = "fn helper() -> int { 2 }\n";
        let pin_line = format!("use \"helpers@{}\";", pinned.hash);
        let caller = "fn go() -> int { helper() }\n";
        let modules = blobs.modules();
        let splice_with = |use_line: &str| {
            literate_eval::splice_includes(
                &format!("{use_line}\n{caller}"),
                resolve_use(&modules, |n| (n == "helpers").then(|| live.to_string())),
            )
            .unwrap()
        };
        let pinned_src = splice_with(&pin_line);
        let live_src = splice_with("use \"helpers\";");
        // The pinned splice holds v1's body, the live splice v2's,
        // and each compiles+runs what it spliced.
        assert!(
            pinned_src.contains("helper ( ) -> int { 1 }"),
            "{pinned_src}"
        );
        assert!(live_src.contains("helper() -> int { 2 }"), "{live_src}");
        let run = |src: &str| {
            let rep =
                literate_eval::run_source(&format!("{src}\ncheck go() == 1\ncheck go() == 2"));
            assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
            rep.results.iter().filter(|r| r.ok).count()
        };
        assert_eq!(run(&pinned_src), 1, "pinned: go() == 1 only");
        assert_eq!(run(&live_src), 1, "live: go() == 2 only");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Doc-carried pins: a module whose bytes live only in a page's
    /// `blobs` map (not `blobs-modules/`) still resolves, the pin rides
    /// with the doc, so peers that received it over sync can splice it.
    /// `resolve_use_in` checks the doc-blob source before the dir.
    #[test]
    fn pinned_use_resolves_from_a_doc_blob() {
        let dir = std::env::temp_dir().join(format!("lit-pindoc-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let dep = "fn helper() -> int { 7 }\n";
        let pinned = pin_page(dep, |_| None, &blobs).unwrap();
        // Fresh empty dir, the module exists only as doc-held bytes.
        let dir2 = std::env::temp_dir().join(format!("lit-pindoc2-{}", uuid::Uuid::new_v4()));
        let blobs2 = BlobDir::new(&dir2);
        let modules2 = blobs2.modules();
        let held = pinned.linked.source.clone();
        let resolve = resolve_use_in(
            &modules2,
            |hash| (hash == pinned.hash).then(|| held.clone()),
            |_| None,
        );
        let src = literate_eval::splice_includes(
            &format!(
                "use \"dep@{}\";\nfn go() -> int {{ helper() }}",
                pinned.hash
            ),
            resolve,
        )
        .unwrap();
        let rep = literate_eval::run_source(&format!("{src}\ncheck go() == 7"));
        assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
        assert!(rep.results.iter().all(|r| r.ok));
        // No holder → the pin is a miss, not a silent live fallback.
        let missing = literate_eval::splice_includes(
            &format!(
                "use \"dep@{}\";\nfn go() -> int {{ helper() }}",
                pinned.hash
            ),
            resolve_use_in(&modules2, |_| None, |_| None),
        );
        assert!(missing.is_err() || !missing.unwrap().contains("helper"));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&dir2).ok();
    }

    /// `page@H` parsing: only a trailing 64-hex pins; a `@` inside the
    /// name is ordinary text, and a missing module blob is a miss, not
    /// a fallthrough to the live page.
    #[test]
    fn use_target_splits_only_on_a_hash_tail() {
        assert_eq!(use_target("helpers"), UseTarget::Live("helpers"));
        assert_eq!(use_target("we@rd"), UseTarget::Live("we@rd"));
        let h = "ab".repeat(32);
        assert_eq!(
            use_target(&format!("helpers@{h}")),
            UseTarget::Pinned {
                page: "helpers",
                hash: &h
            }
        );
        let dir = std::env::temp_dir().join(format!("lit-pin2-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let modules = blobs.modules();
        let mut r = resolve_use(&modules, |_| Some("LIVE".into()));
        assert_eq!(r(&format!("helpers@{h}")), None); // pin miss → missing, not LIVE
        assert_eq!(r("helpers"), Some("LIVE".into()));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A pinned page's own `use "dep"` froze at pin time: editing `dep`
    /// later doesn't move the module's copy.
    #[test]
    fn a_pin_freezes_the_deps_own_includes() {
        let dir = std::env::temp_dir().join(format!("lit-pin3-{}", uuid::Uuid::new_v4()));
        let blobs = BlobDir::new(&dir);
        let mut dep_v = "fn base() -> int { 10 }\n".to_string();
        let helper = |_: &str| "fn helper() -> int { base() }\nuse \"dep\";".to_string();
        let resolve = |n: &str| match n {
            "dep" => Some(dep_v.clone()),
            _ => None,
        };
        let pinned = pin_page(&helper(""), resolve, &blobs).unwrap();
        // The module's helper calls a base whose body is pinned at 10,
        // under a generated name, not the live `base` decl.
        assert!(
            !pinned.linked.source.contains("fn base"),
            "{}",
            pinned.linked.source
        );
        dep_v = "fn base() -> int { 99 }\n".to_string();
        let caller = format!(
            "use \"helpers@{}\";\nfn go() -> int {{ helper() }}\nuse \"dep\";",
            pinned.hash
        );
        let modules = blobs.modules();
        let src = literate_eval::splice_includes(
            &caller,
            resolve_use(&modules, |n| (n == "dep").then(|| dep_v.clone())),
        )
        .unwrap();
        let rep =
            literate_eval::run_source(&format!("{src}\ncheck go() == 10\ncheck base() == 99"));
        assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
        assert!(rep.results.iter().all(|r| r.ok), "{:?}", rep.results);
        std::fs::remove_dir_all(&dir).ok();
    }
}
