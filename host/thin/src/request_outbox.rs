use crate::{ops, rand_hex, webhook};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_BATCHES: usize = 128;
const MAX_EFFECTS: usize = 8;
const MAX_BATCH_BYTES: usize = 64 * 1024;

#[derive(Deserialize, Serialize)]
pub(crate) struct Note {
    to: String,
    text: String,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Post {
    url_name: String,
    json: Value,
}

#[derive(Deserialize, Serialize)]
enum Effect {
    Note(Note),
    Post(Post),
}

type Batch = BTreeMap<usize, Effect>;

pub(crate) struct Outbox {
    dir: PathBuf,
    disk: Mutex<()>,
    targets: BTreeMap<String, webhook::PostTarget>,
    changed: tokio::sync::Notify,
}

impl Outbox {
    // r[impl society.webhook.request-targets]
    pub(crate) fn load(state: &Path, gate: webhook::SendGate) -> Result<Self, &'static str> {
        let urls: BTreeMap<String, String> = match std::env::var("NINA_REQUEST_WEBHOOK_POST_URLS") {
            Ok(raw) => {
                serde_json::from_str(&raw).map_err(|_| "invalid request webhook post URLs")?
            }
            Err(std::env::VarError::NotPresent) => BTreeMap::new(),
            Err(_) => return Err("invalid request webhook post URLs"),
        };
        let mut targets = BTreeMap::new();
        if !urls.is_empty() {
            let client = webhook::PostTarget::client()?;
            for (name, url) in urls {
                if name.is_empty()
                    || name.len() > 40
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err("invalid request webhook post target name");
                }
                let token = webhook::credential(&format!("post-{name}"))
                    .ok_or("missing request webhook post target credential")?;
                targets.insert(
                    name,
                    webhook::PostTarget::new(&url, &token, client.clone(), gate.clone())?,
                );
            }
        }
        Self::open(state, targets).map_err(|_| "cannot open request webhook outbox")
    }

    fn open(state: &Path, targets: BTreeMap<String, webhook::PostTarget>) -> io::Result<Self> {
        let dir = state.join("request-outbox");
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        File::open(state)?.sync_all()?;
        match fs::remove_file(dir.join(".pending")) {
            Ok(()) => File::open(&dir)?.sync_all()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        Ok(Self {
            dir,
            disk: Mutex::new(()),
            targets,
            changed: tokio::sync::Notify::new(),
        })
    }

    // r[impl society.webhook.request-outbox]
    pub(crate) fn enqueue(
        &self,
        notes: Vec<Note>,
        posts: Vec<Post>,
    ) -> Result<(), hyper::StatusCode> {
        use hyper::StatusCode;
        if notes.is_empty() && posts.is_empty() {
            return Ok(());
        }
        if notes.len() + posts.len() > MAX_EFFECTS
            || notes.iter().any(|note| {
                note.to.trim().is_empty() || note.to.len() > 128 || note.text.len() > 8 * 1024
            })
            || posts
                .iter()
                .any(|post| !self.targets.contains_key(&post.url_name))
        {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let batch: Batch = notes
            .into_iter()
            .map(Effect::Note)
            .chain(posts.into_iter().map(Effect::Post))
            .enumerate()
            .collect();
        let bytes = serde_json::to_vec(&batch).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if bytes.len() > MAX_BATCH_BYTES {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let _disk = self.disk.lock().unwrap();
        let unavailable = |_| StatusCode::SERVICE_UNAVAILABLE;
        if self.pending().map_err(unavailable)?.len() >= MAX_BATCHES {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let id = format!("{}.json", rand_hex(16));
        self.write(&id, &bytes, true).map_err(unavailable)?;
        self.changed.notify_one();
        Ok(())
    }

    fn pending(&self) -> io::Result<Vec<String>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            if let Ok(name) = entry?.file_name().into_string() {
                if name
                    .strip_suffix(".json")
                    .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    ids.push(name);
                }
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn write(&self, id: &str, bytes: &[u8], new: bool) -> io::Result<()> {
        let temp = self.dir.join(".pending");
        let path = self.dir.join(id);
        let dir = File::open(&self.dir)?;
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temp, &path)?;
            if let Err(error) = dir.sync_all() {
                if new {
                    let _ = fs::remove_file(&path);
                    let _ = dir.sync_all();
                }
                return Err(error);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    fn finish_pass(&self, id: &str, batch: &Batch) -> io::Result<()> {
        let _disk = self.disk.lock().unwrap();
        if batch.is_empty() {
            fs::remove_file(self.dir.join(id))?;
            File::open(&self.dir)?.sync_all()
        } else {
            self.write(id, &serde_json::to_vec(batch)?, false)
        }
    }

    // r[impl society.webhook.request-retry]
    pub(crate) async fn run(self: Arc<Self>, ops: ops::Ops, person: String) {
        loop {
            let pending = {
                let _disk = self.disk.lock().unwrap();
                self.pending()
            };
            match pending {
                Ok(ids) => {
                    for id in ids {
                        let batch = fs::read(self.dir.join(&id)).and_then(|bytes| {
                            serde_json::from_slice::<Batch>(&bytes).map_err(io::Error::from)
                        });
                        let Ok(mut batch) = batch else {
                            tracing::warn!("cannot read request webhook outbox batch");
                            continue;
                        };
                        let before = batch.len();
                        let mut delivered = Vec::new();
                        for (&index, effect) in &batch {
                            if ops.core.lock().await.person.as_deref() != Some(person.as_str()) {
                                tracing::warn!(
                                    "request webhook outbox stopped: body identity changed"
                                );
                                return;
                            }
                            let key =
                                format!("nina-request:{}:{index}", id.trim_end_matches(".json"));
                            match self.deliver(&ops, effect, &key).await {
                                Ok(()) => delivered.push(index),
                                Err(reason) => {
                                    tracing::warn!(reason, "request webhook effect will retry")
                                }
                            }
                        }
                        for index in delivered {
                            batch.remove(&index);
                        }
                        if batch.len() != before && self.finish_pass(&id, &batch).is_err() {
                            tracing::warn!("cannot checkpoint request webhook outbox");
                        }
                    }
                }
                Err(_) => tracing::warn!("cannot list request webhook outbox"),
            }
            tokio::select! {
                _ = self.changed.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(5)) => {},
            }
        }
    }

    async fn deliver(
        &self,
        ops: &ops::Ops,
        effect: &Effect,
        key: &str,
    ) -> Result<(), &'static str> {
        match effect {
            Effect::Note(note) => ops::issue(
                ops,
                "note",
                &json!({
                    "to": note.to, "text": note.text, "tag": key,
                }),
            )
            .await
            .map(|_| ())
            .map_err(|_| "keeper did not accept note"),
            Effect::Post(post) => {
                self.targets
                    .get(&post.url_name)
                    .ok_or("request webhook post target is not configured")?
                    .send(key, post.json.to_string())
                    .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    // r[verify society.webhook.request-targets]
    // r[verify society.webhook.request-retry]
    async fn restart_preserves_batch_and_retry_identity() {
        let state = std::env::temp_dir().join(format!("nina-outbox-{}", rand_hex(16)));
        fs::create_dir(&state).unwrap();
        let targets = || {
            BTreeMap::from([(
                "test".to_owned(),
                webhook::PostTarget::new(
                    "https://example.test/",
                    "test",
                    webhook::PostTarget::client().unwrap(),
                    webhook::send_gate(),
                )
                .unwrap(),
            )])
        };
        let outbox = Outbox::open(&state, targets()).unwrap();
        assert_eq!(
            outbox.enqueue(
                vec![],
                vec![Post {
                    url_name: "https://arbitrary.test/".into(),
                    json: json!({}),
                }]
            ),
            Err(hyper::StatusCode::INTERNAL_SERVER_ERROR)
        );
        assert!(outbox.pending().unwrap().is_empty());
        outbox
            .enqueue(
                vec![Note {
                    to: "@test".into(),
                    text: "hello".into(),
                }],
                vec![Post {
                    url_name: "test".into(),
                    json: json!({"hello": true}),
                }],
            )
            .unwrap();
        let ids = outbox.pending().unwrap();
        assert_eq!(ids.len(), 1);
        let path = outbox.dir.join(&ids[0]);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(outbox);
        let outbox = Outbox::open(&state, targets()).unwrap();
        assert_eq!(outbox.pending().unwrap(), ids);
        let mut batch: Batch = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(matches!(&batch[&0], Effect::Note(note) if note.text == "hello"));
        assert!(matches!(&batch[&1], Effect::Post(post) if post.json == json!({"hello": true})));
        batch.remove(&0);
        outbox.finish_pass(&ids[0], &batch).unwrap();
        let mut pending: Batch = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(pending.keys().copied().collect::<Vec<_>>(), [1]);
        pending.remove(&1);
        outbox.finish_pass(&ids[0], &pending).unwrap();
        assert!(outbox.pending().unwrap().is_empty());
        fs::remove_dir_all(state).unwrap();
    }
}
