//! A directory capability lives for one project. WebKit can name indexed
//! pages and modules, but only the last opened page can be replaced.
use cap_std::fs::{Dir, OpenOptions};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use uuid::Uuid;

fn scan(
    dir: &Dir,
    prefix: &Path,
    rules: &mut Vec<Gitignore>,
    files: &mut BTreeSet<String>,
) -> io::Result<()> {
    let depth = rules.len();
    if dir
        .symlink_metadata(".gitignore")
        .is_ok_and(|m| m.is_file())
    {
        if let Ok(text) = dir.read_to_string(".gitignore") {
            let mut builder = GitignoreBuilder::new(prefix);
            for line in text.lines() {
                let _ = builder.add_line(None, line);
            }
            if let Ok(rule) = builder.build() {
                rules.push(rule);
            }
        }
    }
    for entry in dir.entries()? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if matches!(
            name.as_str(),
            ".git" | "target" | "node_modules" | "dist" | ".svelte-kit" | ".direnv"
        ) {
            continue;
        }
        if !kind.is_dir()
            && !(kind.is_file() && (name.ends_with(".memex") || name.ends_with(".lina")))
        {
            continue;
        }
        let path = prefix.join(&name);
        if rules
            .iter()
            .rev()
            .map(|r| r.matched(&path, kind.is_dir()))
            .find(|m| !m.is_none())
            .is_some_and(|m| m.is_ignore())
        {
            continue;
        }
        if kind.is_dir() {
            if let Ok(sub) = dir.open_dir(&name) {
                let n = rules.len();
                let _ = scan(&sub, &path, rules, files);
                rules.truncate(n);
            }
        } else {
            files.insert(path.to_string_lossy().into_owned());
        }
    }
    rules.truncate(depth);
    Ok(())
}

struct Page {
    path: String,
    revision: String,
    original: String,
}

pub struct Project {
    dir: Dir,
    label: String,
    session: String,
    files: BTreeSet<String>,
    pending: Option<Receiver<io::Result<BTreeSet<String>>>>,
    next: Instant,
    generation: usize,
    page: Option<Page>,
    // A file explicitly opened in Finder can itself be gitignored.
    selected: Option<String>,
}

impl Project {
    pub fn open(path: &Path) -> io::Result<(Self, PathBuf)> {
        let path = path.canonicalize()?;
        let (root, selected) = if path.is_dir() {
            (path, None)
        } else {
            if !path.is_file() || path.extension().is_none_or(|ext| ext != "memex") {
                return Err(io::Error::other("Choose a Memex file or project folder"));
            }
            let parent = path
                .parent()
                .ok_or_else(|| io::Error::other("Missing folder"))?;
            // A linked worktree has a .git file in place of a directory.
            let root = parent
                .ancestors()
                .find(|dir| dir.join(".git").exists())
                .unwrap_or(parent);
            let file = path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .ok_or_else(|| io::Error::other("Invalid Memex file path"))?;
            (root.to_owned(), Some(file.to_owned()))
        };
        let dir = Dir::open_ambient_dir(&root, cap_std::ambient_authority())?;
        let project = Self {
            dir,
            label: root
                .file_name()
                .unwrap_or(root.as_os_str())
                .to_string_lossy()
                .into_owned(),
            session: Uuid::new_v4().to_string(),
            files: BTreeSet::new(),
            pending: None,
            next: Instant::now(),
            generation: 0,
            page: None,
            selected,
        };
        Ok((project, root))
    }

    fn checked(&self, name: &str) -> io::Result<PathBuf> {
        let path = Path::new(name);
        if !self.files.contains(name)
            || self.dir.canonicalize(path)? != path
            || !self.dir.symlink_metadata(path)?.is_file()
        {
            return Err(io::Error::other("File is outside the project index"));
        }
        Ok(path.to_owned())
    }

    fn poll(&mut self, request: &Value) -> io::Result<Value> {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    self.next = Instant::now() + Duration::from_secs(4);
                    let mut files = result?;
                    if let Some(file) = &self.selected {
                        if self.dir.symlink_metadata(file).is_ok_and(|m| m.is_file()) {
                            files.insert(file.clone());
                        }
                    }
                    if files != self.files || self.generation == 0 {
                        self.files = files;
                        self.generation += 1;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    return Err(io::Error::other("Project scan interrupted"));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none() && Instant::now() >= self.next {
            let dir = self.dir.try_clone()?;
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let mut files = BTreeSet::new();
                let result = scan(&dir, Path::new(""), &mut vec![], &mut files);
                let _ = tx.send(result.map(|_| files));
            });
        }
        let changed = self.page.as_ref().is_some_and(|page| {
            !self
                .checked(&page.path)
                .and_then(|p| self.dir.read_to_string(p))
                .is_ok_and(|s| s == page.original)
        });
        let mut reply = json!({"session":self.session, "label":self.label, "changed":changed, "generation":self.generation});
        if request["session"] != self.session || request["generation"] != self.generation {
            // Wait for the entire import index before evaluating the first page.
            if self.generation != 0 && self.page.is_none() {
                reply["open"] = json!(self.selected);
            }
            reply["paths"] = json!(
                self.files
                    .iter()
                    .filter(|s| s.ends_with(".memex"))
                    .collect::<Vec<_>>()
            );
        }
        Ok(reply)
    }

    fn save(&mut self, request: &Value) -> io::Result<Value> {
        let page = self
            .page
            .as_ref()
            .filter(|p| request["revision"] == p.revision && request["path"] == p.path)
            .ok_or_else(|| io::Error::other("This page is no longer open"))?;
        let text = request["text"]
            .as_str()
            .ok_or_else(|| io::Error::other("Missing text"))?;
        let path = self.checked(&page.path)?;
        let parent = path.parent().unwrap();
        let dir = if parent.as_os_str().is_empty() {
            self.dir.try_clone()?
        } else {
            self.dir.open_dir(parent)?
        };
        let leaf = path.file_name().unwrap();
        let temp = format!(".memex-{}.tmp", Uuid::new_v4());
        let mut out = dir.open_with(&temp, OpenOptions::new().write(true).create_new(true))?;
        let result = (|| {
            out.set_permissions(dir.metadata(leaf)?.permissions())?;
            out.write_all(text.as_bytes())?;
            out.sync_all()?;
            if !dir.symlink_metadata(leaf)?.is_file() || dir.read_to_string(leaf)? != page.original
            {
                return Err(io::Error::other(
                    "File changed on disk. Copy your edits before reloading.",
                ));
            }
            dir.rename(&temp, &dir, leaf)
        })();
        if result.is_err() {
            let _ = dir.remove_file(&temp);
        }
        result?;
        let page = self.page.as_mut().unwrap();
        page.original = text.to_owned();
        page.revision = Uuid::new_v4().to_string();
        Ok(json!({"revision":page.revision}))
    }

    pub fn request(&mut self, req: &Value) -> io::Result<Value> {
        if req["op"] == "poll" {
            return self.poll(req);
        }
        if req["session"] != self.session {
            return Err(io::Error::other("Project changed"));
        }
        if req["op"] == "save" {
            return self.save(req);
        }
        let path = req["path"].as_str().unwrap_or_default();
        if req["op"] == "module" && !self.files.contains(path) {
            return Ok(Value::Null);
        }
        let text = self.dir.read_to_string(self.checked(path)?)?;
        if req["op"] == "module" {
            return Ok(json!(text));
        }
        if req["op"] != "read" || !path.ends_with(".memex") {
            return Err(io::Error::other("Select a Memex page"));
        }
        let revision = Uuid::new_v4().to_string();
        let result = json!({"text":text,"revision":revision});
        self.page = Some(Page {
            path: path.to_owned(),
            original: text,
            revision,
        });
        Ok(result)
    }
}
