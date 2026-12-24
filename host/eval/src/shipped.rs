//! The shipped page universe for the corpus tests: one walk, one
//! include resolver, one feature gate. Unit tests, `tests/it` and the
//! examples all load pages here, so a kit that takes an import of its
//! own never breaks a second, hand-written list.
//!
//! A sweep collects its files with [`files`], which fails when it finds
//! fewer than the caller's floor. A sweep that checks nothing must not
//! pass: the rename from `.mimas` to `.lina` left four of them green
//! over an empty list.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Seeded dirs, in stable order.
pub const DIRS: &[&str] = &["games", "lessons", "story", "mel"];

/// The dirs a page name also resolves in, though no page sweep walks
/// them as standalone pages.
const NAME_DIRS: &[&str] = &["evalworld"];

/// `../web`, the shipped sources root, or `DSA_WEB` (a baseline tree).
pub fn root() -> PathBuf {
    std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../web"))
}

/// Every file under `dirs` (below [`root`]) with one of the extensions
/// `exts`, sorted. Panics when a dir is missing or when fewer than
/// `floor` files match, so a renamed extension or a moved folder fails
/// the sweep in place of leaving it green over nothing. Set `floor`
/// near today's count: a corpus that shrinks on purpose lowers it in
/// the same change.
pub fn files(dirs: &[&str], exts: &[&str], floor: usize) -> Vec<PathBuf> {
    fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("shipped corpus: cannot read {}: {e}", dir.display()));
        for entry in entries {
            let path = entry.unwrap().path();
            let hidden = path.file_name().unwrap().to_string_lossy().starts_with('.');
            if hidden || path.is_symlink() || path.ends_with("node_modules") {
                continue;
            }
            if path.is_dir() {
                walk(&path, exts, out);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.contains(&e))
            {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        walk(&root().join(dir), exts, &mut out);
    }
    out.sort();
    assert!(
        out.len() >= floor,
        "shipped corpus: {} files with extension {exts:?} under {dirs:?}, expected at least {floor}. \
         If the extension or the folder changed, correct this sweep. If the corpus shrank on purpose, lower the floor.",
        out.len()
    );
    out
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().to_lowercase()
}

/// stem→path for every name an include can say, plus the flat list of
/// the standalone pages (the top level of [`DIRS`]). A top-level page
/// wins a name over a nested one, and both over a browser kit.
pub fn pages() -> (HashMap<String, PathBuf>, Vec<PathBuf>) {
    let mut pages = HashMap::new();
    let mut all = Vec::new();
    let mut nested = Vec::new();
    for dir in DIRS {
        for path in files(&[*dir], &["lina"], 1) {
            if path.parent() == Some(root().join(dir).as_path()) {
                pages.insert(stem(&path), path.clone());
                all.push(path);
            } else {
                nested.push(path);
            }
        }
    }
    nested.extend(files(NAME_DIRS, &["lina"], 1));
    // Browser kits can supply a quoted import without becoming
    // standalone pages in the corpus sweeps.
    nested.extend(
        files(&["memex"], &["lina"], 1)
            .into_iter()
            .filter(|p| p.parent() == Some(root().join("memex").as_path()))
            .filter(|p| stem(p).ends_with("-kit")),
    );
    for path in nested {
        pages.entry(stem(&path)).or_insert(path);
    }
    (pages, all)
}


/// Whether this build can compile a shipped page: `brawl` needs its
/// generated levels chunk (`tests/brawl.rs` owns it), and a page on
/// a feature-off library fails resolve.
pub fn builds_here(path: &Path, src: &str) -> bool {
    if path.file_stem().is_some_and(|s| s == "brawl") {
        return false;
    }
    if !cfg!(feature = "squish") && src.contains("use squish") {
        return false;
    }
    if !cfg!(feature = "cad") && src.contains("use cad") {
        return false;
    }
    if !cfg!(feature = "tensor") && src.contains("Tensor") {
        return false;
    }
    true
}

/// Library modules a bare `use name;` names. Any other bare name that
/// is a page is the host's splice spelling (sheets-test's own comment
/// documents it): the page's source comes in and the use line drops.
///
/// Every host module belongs here, the `api.module("…")` names in
/// host/eval/src. A module that is missing and shares a page's name gets
/// that page spliced in its place: `use paperbot;` once spliced
/// games/paperbot, and `paperbot::estop` read as undefined.
const LIBS: &[&str] = &[
    "std", "game", "sim", "world", "scene", "phys", "squish", "tensor", "cpp", "cad", "cache",
    "chan", "cov", "fuzz", "host", "ink", "io", "jit", "js", "layout", "metrics", "midi", "music",
    "page", "paperbot", "tr", "ws",
];

/// Bare `use name;` lines that name a shipped page (not a library).
pub fn bare_use_page(
    src: &str,
    pages: &HashMap<String, PathBuf>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_island = false;
    for line in src.lines() {
        if parse::lex::line_in_island(line, &mut in_island) {
            continue;
        }
        let Some(rest) = line
            .trim()
            .strip_prefix("use")
            .filter(|r| r.starts_with([' ', '\t']))
        else {
            continue;
        };
        let rest = rest.trim();
        if rest.starts_with('"') || rest.contains([':', '{']) {
            continue;
        }
        if let Some((name, tail)) = rest.split_once(';') {
            let tail = tail.trim_start();
            if !(tail.is_empty() || tail.starts_with("//")) {
                continue;
            }
            let name = name.trim();
            if !name.is_empty()
                && !LIBS.contains(&name)
                && pages.contains_key(&name.to_lowercase())
            {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The shipped stem a `use "…"` spec names: `./orm-kit`,
/// `orm-kit.lina` and `../memex/venti` read as `orm-kit` and `venti`.
pub fn stem_of(spec: &str) -> String {
    let stem = parse::imports::page_stem(spec);
    stem.rsplit('/').next().unwrap_or(stem).to_lowercase()
}

/// The file a `use "spec"` line in `from` names, by the CLI's rule
/// (`parse::imports::ImportTarget`): a path or a `.memex` name looks
/// next to the includer, and a bare name looks there and then in
/// the shipped stem map, the app's global page list. A path or a
/// `page:` name that names no file is the `Err`. A bare name that
/// names no page is `None`: it is the host's (a library module).
pub fn resolve_use(
    from: &Path,
    spec: &str,
    pages: &HashMap<String, PathBuf>,
) -> Result<Option<PathBuf>, String> {
    let target = parse::imports::ImportTarget::new(spec);
    if !target.named {
        let dir = from.parent().unwrap_or(Path::new("."));
        for file in &target.files {
            let path = dir.join(file);
            if path.is_file() {
                return Ok(Some(path));
            }
        }
    }
    if !target.local {
        if let Some(p) = pages.get(&stem_of(spec)) {
            return Ok(Some(p.clone()));
        }
    }
    if target.local || target.named {
        return Err(format!(
            "{}: `use \"{spec}\"` names no file",
            from.display()
        ));
    }
    Ok(None)
}

/// The text a page gives as a member: a `.lina` file whole, or the
/// code cards of a `.memex` page. The code comes from the CLI's walk
/// (`solve::file_uses`), whose entry page keeps all of its code.
pub fn member_source(path: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if path.extension().and_then(|e| e.to_str()) != Some("memex") {
        return Ok(raw);
    }
    solve::file_uses::include_files(path, raw)
        .map_err(|e| e.to_string())?
        .pop()
        .map(|f| f.source)
        .ok_or_else(|| format!("{}: no code", path.display()))
}

/// A page's include closure in run order for the lint sweep: each
/// page after the pages it uses (depth-first, post-order), the page
/// itself left out. `from` is the page's file and `own` the text to
/// walk. The walk keys each page by its file, so `use "schema-kit"`
/// and `use "./schema-kit"` load one copy. A member takes its file
/// stem as its name. The files in `skip` never load. `use "…"` lines resolve
/// by [`resolve_use`], bare `use page;` lines by [`bare_use_page`].
/// Every name that resolves to no file is in the `Err`.
pub fn closure(
    from: &Path,
    own: &str,
    skip: &[PathBuf],
    pages: &HashMap<String, PathBuf>,
) -> Result<Vec<(String, String)>, Vec<String>> {
    struct Walk<'p> {
        pages: &'p HashMap<String, PathBuf>,
        seen: HashSet<PathBuf>,
        out: Vec<(String, String)>,
        missing: Vec<String>,
    }
    impl Walk<'_> {
        fn uses(&mut self, from: &Path, src: &str) {
            for spec in crate::include_names(src) {
                match resolve_use(from, &spec, self.pages) {
                    Ok(Some(path)) => self.visit(&path),
                    Ok(None) => {}
                    Err(e) => self.missing.push(e),
                }
            }
            for name in bare_use_page(src, self.pages) {
                let path = self.pages[&name.to_lowercase()].clone();
                self.visit(&path);
            }
        }
        fn visit(&mut self, path: &Path) {
            let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if !self.seen.insert(key) {
                return;
            }
            let src = match member_source(path) {
                Ok(src) => src,
                Err(e) => {
                    self.missing.push(e);
                    return;
                }
            };
            self.uses(path, &src);
            let name = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            self.out.push((name, src));
        }
    }
    let mut walk = Walk {
        pages,
        seen: std::iter::once(from)
            .chain(skip.iter().map(PathBuf::as_path))
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
            .collect(),
        out: Vec::new(),
        missing: Vec::new(),
    };
    walk.uses(from, own);
    if walk.missing.is_empty() {
        Ok(walk.out)
    } else {
        Err(walk.missing)
    }
}

/// The include resolver for a program with no file of its own (a test's
/// inline text): its names resolve as from a lesson, so a path is
/// relative to `lessons`.
pub fn resolver() -> impl Fn(&str) -> Option<String> {
    resolver_from(&root().join("lessons/inline.lina"))
}

/// The include resolver for the page at `from`. The splice hands every
/// nested path over relative to the page it started from
/// (`parse::imports::child_name`), so `from` fits the whole closure.
/// Names resolve by [`resolve_use`] and `.memex` pages give their code.
pub fn resolver_from(from: &Path) -> impl Fn(&str) -> Option<String> + use<> {
    let (pages, _all) = pages();
    let from = from.to_path_buf();
    move |spec: &str| match resolve_use(&from, spec, &pages) {
        Ok(Some(path)) => Some(member_source(&path).unwrap_or_else(|e| panic!("{e}"))),
        Ok(None) | Err(_) => None,
    }
}

/// The file a shipped page name (a stem, in any case) belongs to.
pub fn find(name: &str) -> Option<PathBuf> {
    pages().0.remove(&name.to_lowercase())
}

/// A shipped page's program text by name, its includes not spliced.
pub fn source(name: &str) -> Option<String> {
    find(name).map(|p| member_source(&p).unwrap_or_else(|e| panic!("{e}")))
}

/// Every name an include can say, with its text.
pub fn sources() -> HashMap<String, String> {
    pages()
        .0
        .into_iter()
        .map(|(name, path)| (name, std::fs::read_to_string(path).unwrap()))
        .collect()
}

/// The page at `path` with every include spliced in, or the names that
/// resolve to no file.
pub fn splice_file(path: &Path) -> Result<String, Vec<String>> {
    let own = member_source(path).map_err(|e| vec![e])?;
    crate::splice_includes(&own, resolver_from(path))
}

/// A shipped page or kit by name, spliced. Panics on a name that no
/// page has and on an include that resolves to nothing.
pub fn spliced(name: &str) -> String {
    let path = find(name).unwrap_or_else(|| panic!("no shipped page {name:?}"));
    splice_file(&path).unwrap_or_else(|missing| panic!("{name}: unresolved includes {missing:?}"))
}

/// Stems reachable through some page's includes, a page only ever
/// compiled as an include (a kit body referencing its consumer's
/// names, like racerviz-kit's `G_GOLD`) can't stand alone; every
/// consumer compiles it in context. Transitive, and `bare_use_page`
/// lines count as includes.
pub fn consumed_stems(
    all: &[PathBuf],
    pages: &HashMap<String, PathBuf>,
) -> HashSet<String> {
    let mut consumed = HashSet::new();
    for path in all {
        let src = std::fs::read_to_string(path).unwrap();
        let mut queue = crate::include_names(&src);
        queue.extend(bare_use_page(&src, pages));
        let mut seen = HashSet::new();
        while let Some(name) = queue.pop() {
            // `./orm-kit` consumes the page `orm-kit`
            let name = stem_of(&name);
            if !seen.insert(name.clone()) {
                continue;
            }
            consumed.insert(name.clone());
            if let Some(p) = pages.get(&name) {
                let inc = std::fs::read_to_string(p).unwrap();
                queue.extend(crate::include_names(&inc));
                queue.extend(bare_use_page(&inc, pages));
            }
        }
    }
    consumed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_docindex_kit_from_lesson() {
        let (pages, all) = pages();
        let from = root().join("lessons/docindex-editor.memex");
        let kit = root().join("memex/docindex-kit.lina");
        assert!(!all.contains(&kit));
        assert_eq!(resolve_use(&from, "docindex-kit", &pages).unwrap(), Some(kit));
    }

    /// A path include, a path to another folder and a `.memex` include
    /// all resolve through the one resolver, nested ones too.
    #[test]
    fn path_includes_resolve() {
        for page in ["orm-sqlite", "orm-history", "admin-db", "orm-laws.test", "stumble-kit.test"] {
            spliced(page);
        }
    }

    #[test]
    fn a_missing_include_is_named() {
        let from = root().join("lessons/orm-kit.lina");
        let missing = crate::splice_includes("use \"./no-such-kit\";\n", resolver_from(&from));
        assert_eq!(missing.unwrap_err(), ["./no-such-kit"]);
    }

    /// A sweep whose extension or folder is wrong fails.
    #[test]
    #[should_panic(expected = "0 files with extension")]
    fn an_empty_sweep_fails() {
        files(&["lessons"], &["no-such-extension"], 1);
    }
}
