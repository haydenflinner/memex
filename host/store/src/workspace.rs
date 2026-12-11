//! Workspace Loro document: a map of pages and live instance *handles*.
//!
//! Heaps, stacks, and debug cursors stay on the host. The CRDT only records
//! that an instance exists, which page it came from, and whether it is live.
//!
//! `meta` holds the kind/name scalars (Loro roots only hold containers);
//! `pages`/`instances` are maps of scalar maps.

use loro::{Container, ExportMode, LoroDoc, LoroMap, LoroValue, ValueOrContainer};
use std::path::Path;

pub const KIND: &str = "literate.workspace";
const VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("loro: {0}")]
    Loro(#[from] loro::LoroError),
    #[error("loro encode: {0}")]
    LoroEncode(#[from] loro::LoroEncodeError),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, WorkspaceError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEntry {
    pub id: String,
    pub name: String,
    /// Path relative to the workspace file, or an `am://` / `blob://` URL later.
    pub file: String,
}

impl PageEntry {
    pub fn overlay_line(&self, current: bool) -> String {
        let mark = if current { ">" } else { " " };
        format!("{mark} {}  {}", self.name, self.file)
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "id        {}\nname      {}\nfile      {}",
            self.id, self.name, self.file
        )
    }
}

/// A handle to a running image. The heap itself is never in this document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceEntry {
    pub id: String,
    pub page: String,
    /// `run` (examples) or `step` (debug session).
    pub kind: String,
    /// `ok` / `fail` / `live` / `done` / `error`.
    pub status: String,
    pub created: i64,
}

impl InstanceEntry {
    pub fn new(
        page: impl Into<String>,
        kind: impl Into<String>,
        status: impl Into<String>,
        created: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            page: page.into(),
            kind: kind.into(),
            status: status.into(),
            created,
        }
    }

    pub fn is_live(&self) -> bool {
        self.status == "live"
    }

    pub fn is_finished(&self) -> bool {
        !self.is_live()
    }

    pub fn overlay_line(&self, current: bool) -> String {
        let mark = if current { ">" } else { " " };
        format!(
            "{mark} {}  {}  {}  {}",
            self.kind,
            self.status,
            self.page,
            self.short_id()
        )
    }

    pub fn short_id(&self) -> &str {
        short_id(&self.id)
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "id        {}\npage      {}\nkind      {}\nstatus    {}\nlive      {}",
            self.short_id(),
            self.page,
            self.kind,
            self.status,
            self.is_live()
        )
    }

    pub fn live_count(list: &[Self]) -> usize {
        list.iter().filter(|i| i.is_live()).count()
    }

    pub fn finished_count(list: &[Self]) -> usize {
        list.iter().filter(|i| i.is_finished()).count()
    }
}

pub struct Workspace {
    doc: LoroDoc,
}

impl Workspace {
    pub fn new() -> Result<Self> {
        let doc = LoroDoc::new();
        let meta = doc.get_map("meta");
        meta.insert("kind", KIND)?;
        meta.insert("version", VERSION)?;
        meta.insert("name", "untitled")?;
        doc.get_map("pages");
        doc.get_map("instances");
        Ok(Self { doc })
    }

    pub fn load(bytes: &[u8]) -> Result<Self> {
        let doc = LoroDoc::new();
        doc.import(bytes)?;
        let kind = match doc.get_map("meta").get("kind") {
            Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
            _ => String::new(),
        };
        if kind != KIND {
            return Err(WorkspaceError::Message(format!(
                "not a literate workspace (kind={kind})"
            )));
        }
        Ok(Self { doc })
    }

    pub fn save(&mut self) -> Vec<u8> {
        self.doc
            .export(ExportMode::Snapshot)
            .expect("snapshot export")
    }

    pub fn load_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|e| WorkspaceError::Message(format!("{}: {e}", path.display())))?;
        Self::load(&bytes)
    }

    pub fn save_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let bytes = self.save();
        crate::write_atomic(path, &bytes)
            .map_err(|e| WorkspaceError::Message(format!("{}: {e}", path.display())))
    }

    pub fn merge(&mut self, other: &mut Workspace) -> Result<()> {
        self.doc.commit();
        let updates = other.doc.export(ExportMode::all_updates())?;
        self.doc.import(&updates)?;
        Ok(())
    }

    fn meta(&self) -> LoroMap {
        self.doc.get_map("meta")
    }

    fn pages_map(&self) -> LoroMap {
        self.doc.get_map("pages")
    }

    fn instances_map(&self) -> LoroMap {
        self.doc.get_map("instances")
    }

    /// Map entry under `key`, or absent.
    fn member(&self, map: &LoroMap, key: &str) -> Option<LoroMap> {
        match map.get(key) {
            Some(ValueOrContainer::Container(Container::Map(m))) => Some(m),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        str_or(&self.meta(), "name", "untitled")
    }

    pub fn set_name(&mut self, name: &str) -> Result<()> {
        self.meta().insert("name", name)?;
        Ok(())
    }

    pub fn upsert_page(&mut self, entry: &PageEntry) -> Result<()> {
        let page = self.pages_map().ensure_mergeable_map(&entry.id)?;
        page.insert("id", entry.id.as_str())?;
        page.insert("name", entry.name.as_str())?;
        page.insert("file", entry.file.as_str())?;
        Ok(())
    }

    pub fn remove_page(&mut self, id: &str) -> Result<()> {
        if self.pages_map().get(id).is_some() {
            self.pages_map().delete(id)?;
        }
        Ok(())
    }

    pub fn pages(&self) -> Result<Vec<PageEntry>> {
        let mut ids: Vec<String> = self.pages_map().keys().map(|k| k.to_string()).collect();
        ids.sort();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(obj) = self.member(&self.pages_map(), &id) else {
                continue;
            };
            out.push(PageEntry {
                id: str_or(&obj, "id", &id),
                name: str_or(&obj, "name", ""),
                file: str_or(&obj, "file", ""),
            });
        }
        Ok(out)
    }

    pub fn page_count(&self) -> usize {
        self.pages_map().len()
    }

    pub fn page_by_file(&self, file: &str) -> Result<Option<PageEntry>> {
        self.page_where(|p| p.file == file)
    }

    pub fn page_by_id(&self, id: &str) -> Result<Option<PageEntry>> {
        self.page_where(|p| p.id == id)
    }

    pub fn page_by_name(&self, name: &str) -> Result<Option<PageEntry>> {
        self.page_where(|p| p.name == name)
    }

    fn page_where(&self, pred: impl Fn(&PageEntry) -> bool) -> Result<Option<PageEntry>> {
        Ok(self.pages()?.into_iter().find(pred))
    }

    pub fn page_names(&self) -> Result<Vec<String>> {
        Ok(self.pages()?.into_iter().map(|p| p.name).collect())
    }

    pub fn page_files(&self) -> Result<Vec<String>> {
        Ok(self.pages()?.into_iter().map(|p| p.file).collect())
    }

    /// Next page file when walking the map by `delta`. `None` if there aren't two pages.
    pub fn cycle_file(
        &self,
        current: &str,
        delta: isize,
    ) -> Result<Option<(String, usize, usize)>> {
        let files = self.page_files()?;
        if files.len() < 2 {
            return Ok(None);
        }
        let idx = files.iter().position(|f| f == current).unwrap_or(0);
        let n = files.len() as isize;
        let next = ((idx as isize + delta).rem_euclid(n)) as usize;
        Ok(Some((files[next].clone(), next, files.len())))
    }

    pub fn instance_count(&self) -> usize {
        self.instances_map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.page_count() == 0 && self.instance_count() == 0
    }

    pub fn has_instance(&self, id: &str) -> bool {
        self.instances_map().get(id).is_some()
    }

    pub fn upsert_instance(&mut self, entry: &InstanceEntry) -> Result<()> {
        let inst = self.instances_map().ensure_mergeable_map(&entry.id)?;
        inst.insert("id", entry.id.as_str())?;
        inst.insert("page", entry.page.as_str())?;
        inst.insert("kind", entry.kind.as_str())?;
        inst.insert("status", entry.status.as_str())?;
        inst.insert("created", entry.created)?;
        Ok(())
    }

    pub fn remove_instance(&mut self, id: &str) -> Result<()> {
        if self.instances_map().get(id).is_some() {
            self.instances_map().delete(id)?;
        }
        Ok(())
    }

    /// Drop every instance whose status is not `live`. Heaps are already gone;
    /// this only forgets the handle.
    pub fn prune_finished(&mut self) -> Result<usize> {
        let ids: Vec<String> = self
            .instances()?
            .into_iter()
            .filter(|i| i.is_finished())
            .map(|i| i.id)
            .collect();
        let n = ids.len();
        for id in ids {
            self.remove_instance(&id)?;
        }
        Ok(n)
    }

    pub fn instances(&self) -> Result<Vec<InstanceEntry>> {
        let mut ids: Vec<String> = self.instances_map().keys().map(|k| k.to_string()).collect();
        ids.sort();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(obj) = self.member(&self.instances_map(), &id) else {
                continue;
            };
            out.push(InstanceEntry {
                id: str_or(&obj, "id", &id),
                page: str_or(&obj, "page", ""),
                kind: str_or(&obj, "kind", ""),
                status: str_or(&obj, "status", ""),
                created: int_or(&obj, "created", 0),
            });
        }
        Ok(out)
    }

    pub fn instance_ids(&self) -> Result<Vec<String>> {
        Ok(self.instances()?.into_iter().map(|i| i.id).collect())
    }

    pub fn instance(&self, id: &str) -> Result<Option<InstanceEntry>> {
        Ok(self.instances()?.into_iter().find(|i| i.id == id))
    }

    /// Pages then instances, for the on-canvas map overlay.
    pub fn overlay(&self, current_file: &str) -> String {
        self.overlay_ex(current_file, None)
    }

    pub fn overlay_ex(&self, current_file: &str, current_instance: Option<&str>) -> String {
        let pages = self.pages().unwrap_or_default();
        let instances = self.instances().unwrap_or_default();
        let mut lines = vec![format!("workspace  {}", self.name())];
        if pages.is_empty() {
            lines.push("pages: (empty)".into());
        } else {
            lines.push(format!("pages ({})", pages.len()));
            for p in &pages {
                lines.push(p.overlay_line(p.file == current_file));
            }
        }
        if !instances.is_empty() {
            lines.push(format!("instances ({})", instances.len()));
            for i in &instances {
                lines.push(i.overlay_line(current_instance == Some(i.id.as_str())));
            }
            let finished = InstanceEntry::finished_count(&instances);
            if finished > 0 {
                lines.push(format!("{finished} finished"));
            }
        }
        lines.join("\n")
    }

    pub fn counts_overlay(&self) -> String {
        let instances = self.instances().unwrap_or_default();
        format!(
            "name       {}\npages      {}\ninstances  {}\nlive       {}\nfinished   {}\nempty      {}",
            self.name(),
            self.page_count(),
            instances.len(),
            InstanceEntry::live_count(&instances),
            InstanceEntry::finished_count(&instances),
            self.is_empty()
        )
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new().expect("empty workspace")
    }
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn str_or(map: &LoroMap, key: &str, default: &str) -> String {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
        _ => default.to_string(),
    }
}

fn int_or(map: &LoroMap, key: &str, default: i64) -> i64 {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::I64(i))) => i,
        Some(ValueOrContainer::Value(LoroValue::Double(f))) => f as i64,
        _ => default,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_and_list() {
        let mut ws = Workspace::new().unwrap();
        assert!(ws.is_empty());
        ws.set_name("studio").unwrap();
        ws.upsert_page(&PageEntry {
            id: "p1".into(),
            name: "square".into(),
            file: "square.loro".into(),
        })
        .unwrap();
        let pages = ws.pages().unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(ws.page_count(), 1);
        assert!(!ws.is_empty());
        assert!(
            ws.counts_overlay().contains("pages      1"),
            "{}",
            ws.counts_overlay()
        );
        assert_eq!(ws.instance_count(), 0);
        assert_eq!(pages[0].name, "square");
        assert!(
            pages[0].counts_overlay().contains("file      square.loro"),
            "{}",
            pages[0].counts_overlay()
        );
        assert_eq!(ws.page_names().unwrap(), vec!["square".to_string()]);
        assert_eq!(ws.page_files().unwrap(), vec!["square.loro".to_string()]);
        assert_eq!(ws.name(), "studio");
        assert!(
            ws.overlay("square.loro").contains("workspace  studio"),
            "{}",
            ws.overlay("square.loro")
        );
        assert_eq!(
            ws.page_by_file("square.loro").unwrap().unwrap().name,
            "square"
        );
        assert_eq!(ws.page_by_id("p1").unwrap().unwrap().name, "square");
        assert_eq!(ws.page_by_name("square").unwrap().unwrap().id, "p1");
        assert!(ws.page_by_file("nope").unwrap().is_none());
        assert!(ws.cycle_file("square.loro", 1).unwrap().is_none());
        let dir = std::env::temp_dir().join(format!("lit-ws-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("workspace.loro");
        ws.save_file(&path).unwrap();
        let loaded = Workspace::load_file(&path).unwrap();
        assert_eq!(loaded.page_count(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_page_adds_merge() {
        let mut a = Workspace::new().unwrap();
        let mut b = Workspace::load(&a.save()).unwrap();
        a.upsert_page(&PageEntry {
            id: "a".into(),
            name: "A".into(),
            file: "a.loro".into(),
        })
        .unwrap();
        b.upsert_page(&PageEntry {
            id: "b".into(),
            name: "B".into(),
            file: "b.loro".into(),
        })
        .unwrap();
        a.merge(&mut b).unwrap();
        let mut names: Vec<_> = a.pages().unwrap().into_iter().map(|p| p.name).collect();
        names.sort();
        assert_eq!(names, vec!["A", "B"]);
        let cycled = a.cycle_file("a.loro", 1).unwrap().unwrap();
        assert_eq!(cycled.2, 2);
        assert_eq!(cycled.0, "b.loro");
        let back = a.cycle_file("a.loro", -1).unwrap().unwrap();
        assert_eq!(back.0, "b.loro");
    }

    fn handle(id: &str, page: &str, kind: &str, status: &str) -> InstanceEntry {
        InstanceEntry {
            id: id.into(),
            page: page.into(),
            kind: kind.into(),
            status: status.into(),
            created: 1,
        }
    }

    #[test]
    fn instance_handles_are_not_heaps() {
        let mut ws = Workspace::new().unwrap();
        ws.upsert_instance(&handle("i1", "square", "step", "live"))
            .unwrap();
        let listed = ws.instances().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].kind, "step");
        assert_eq!(listed[0].status, "live");
        assert!(listed[0].is_live());
        assert!(!listed[0].is_finished());
        assert_eq!(InstanceEntry::live_count(&listed), 1);
        assert_eq!(InstanceEntry::finished_count(&listed), 0);
        assert!(
            ws.counts_overlay().contains("live       1"),
            "{}",
            ws.counts_overlay()
        );
        assert!(ws.has_instance("i1"));
        assert_eq!(listed[0].short_id(), "i1");
        assert_eq!(ws.instance_ids().unwrap(), vec!["i1".to_string()]);
        assert_eq!(ws.instance("i1").unwrap().unwrap().kind, "step");
        assert!(
            listed[0].counts_overlay().contains("live      true"),
            "{}",
            listed[0].counts_overlay()
        );
        assert!(!ws.has_instance("nope"));
        // The document only stores the handle fields we put in.
        let overlay = ws.overlay("");
        assert!(overlay.contains("instances (1)"), "{overlay}");
        assert!(overlay.contains("step"), "{overlay}");
        assert!(!overlay.contains("finished"), "{overlay}");
        assert!(!overlay.contains("gc-arena"));
        assert!(!overlay.contains("frame"));
        let marked = ws.overlay_ex("", Some("i1"));
        assert!(marked.contains("> step"), "{marked}");
    }

    #[test]
    fn prune_finished_keeps_live_handles() {
        let mut ws = Workspace::new().unwrap();
        ws.upsert_instance(&handle("live", "p", "step", "live"))
            .unwrap();
        ws.upsert_instance(&handle("done", "p", "run", "ok"))
            .unwrap();
        let overlay = ws.overlay("");
        assert!(overlay.contains("1 finished"), "{overlay}");
        assert!(
            ws.counts_overlay().contains("finished   1"),
            "{}",
            ws.counts_overlay()
        );
        assert_eq!(ws.prune_finished().unwrap(), 1);
        assert_eq!(InstanceEntry::finished_count(&ws.instances().unwrap()), 0);
        assert!(ws.has_instance("live"));
        assert!(!ws.has_instance("done"));
        let left = ws.instances().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "live");
    }

    #[test]
    fn concurrent_instance_adds_merge() {
        let mut a = Workspace::new().unwrap();
        let mut b = Workspace::load(&a.save()).unwrap();
        a.upsert_instance(&handle("ia", "p", "run", "ok")).unwrap();
        b.upsert_instance(&handle("ib", "p", "step", "live"))
            .unwrap();
        a.merge(&mut b).unwrap();
        let mut ids: Vec<_> = a.instances().unwrap().into_iter().map(|i| i.id).collect();
        ids.sort();
        assert_eq!(ids, vec!["ia", "ib"]);
    }
}
