use crate::ops::{self, Ops};
use reqwest::header::{HeaderValue, CONTENT_TYPE};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const NOTE_TYPE: &str =
    "struct IncomingNote { sender_key: str, sender_label: str, text: str, at: int }";
const TICK: Duration = Duration::from_secs(5);
const SEND_INTERVAL: Duration = Duration::from_secs(1);

pub(crate) type SendGate = Arc<tokio::sync::Mutex<Instant>>;

pub(crate) fn send_gate() -> SendGate {
    Arc::new(tokio::sync::Mutex::new(Instant::now()))
}

pub(crate) fn credential(name: &str) -> Option<String> {
    let dir = std::env::var_os("CREDENTIALS_DIRECTORY")?;
    std::fs::read_to_string(Path::new(&dir).join(name))
        .ok()
        .map(|value| value.trim_end_matches(['\n', '\r']).to_owned())
}

pub(crate) fn configured_person(person: Option<&str>) -> Result<String, &'static str> {
    let expected = std::env::var("NINA_WEBHOOK_PERSON")
        .or_else(|_| std::env::var("NINA_NOTE_WEBHOOK_PERSON"))
        .map_err(|_| "set NINA_WEBHOOK_PERSON")?;
    if expected.is_empty() || Some(expected.as_str()) != person {
        return Err("configured person does not match the body");
    }
    Ok(expected)
}

pub(crate) struct Hook {
    source: String,
    person: String,
    after: i64,
    target: PostTarget,
}

pub(crate) struct PostTarget {
    endpoint: reqwest::Url,
    secret: HeaderValue,
    client: reqwest::Client,
    gate: SendGate,
}

impl PostTarget {
    pub(crate) fn new(
        url: &str,
        token: &str,
        client: reqwest::Client,
        gate: SendGate,
    ) -> Result<Self, &'static str> {
        let endpoint =
            endpoint(url).ok_or("webhook target must be HTTPS without credentials or fragments")?;
        let mut secret = HeaderValue::from_str(token)
            .ok()
            .filter(|value| !value.as_bytes().is_empty())
            .ok_or("invalid webhook secret")?;
        secret.set_sensitive(true);
        Ok(Self {
            endpoint,
            secret,
            client,
            gate,
        })
    }

    pub(crate) fn client() -> Result<reqwest::Client, &'static str> {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "cannot initialize HTTPS client")
    }

    pub(crate) async fn send(&self, key: &str, payload: String) -> Result<(), &'static str> {
        let request = self
            .client
            .post(self.endpoint.clone())
            .header(CONTENT_TYPE, "application/json")
            .header("X-Webhook-Secret", self.secret.clone())
            .header("Idempotency-Key", key)
            .body(payload);
        let mut next_send = self.gate.lock().await;
        wait_for_send_slot(&mut next_send).await;
        let status = request
            .send()
            .await
            .map_err(|_| "HTTP request failed")?
            .status();
        if !status.is_success() {
            return Err("receiver did not return 2xx");
        }
        Ok(())
    }
}

impl Hook {
    // r[impl society.webhook.grant]
    pub(crate) fn load(
        path: &str,
        person: Option<&str>,
        gate: SendGate,
    ) -> Result<Self, &'static str> {
        let expected = configured_person(person)?;
        let endpoint =
            std::env::var("NINA_NOTE_WEBHOOK_URL").map_err(|_| "set NINA_NOTE_WEBHOOK_URL")?;
        let token = credential("webhook-secret")
            .or_else(|| std::env::var("NINA_NOTE_WEBHOOK_SECRET").ok())
            .ok_or("set NINA_NOTE_WEBHOOK_SECRET or supply the webhook-secret credential")?;
        let after = std::env::var("NINA_NOTE_WEBHOOK_AFTER")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|at| *at >= 0)
            .ok_or("set NINA_NOTE_WEBHOOK_AFTER to a Unix millisecond cutoff")?;
        let source = std::fs::read_to_string(path).map_err(|_| "cannot read handler source")?;
        Ok(Self {
            source,
            person: expected,
            after,
            target: PostTarget::new(&endpoint, &token, PostTarget::client()?, gate)?,
        })
    }

    pub(crate) async fn run(self, ops: Ops) {
        let mut delivered = HashSet::new();
        let mut acknowledged = HashSet::new();
        loop {
            if ops.core.lock().await.person.as_deref() != Some(self.person.as_str()) {
                tracing::warn!("note webhook stopped: body identity changed");
                return;
            }
            if let Ok(inbox) = ops::issue(&ops, "inbox", &json!({"since": self.after})).await {
                if let Some(posts) = inbox["posts"].as_array() {
                    let ids: HashSet<_> = posts.iter().filter_map(note_key).collect();
                    delivered.retain(|key| ids.contains(key));
                    acknowledged.retain(|key| ids.contains(key));
                    for note in posts {
                        if ops.core.lock().await.person.as_deref() != Some(self.person.as_str()) {
                            return;
                        }
                        let Some(key) = note_key(note) else { continue };
                        if acknowledged.contains(&key) {
                            continue;
                        }
                        let mut posted = delivered.contains(&key);
                        let result = deliver_then_ack(
                            &mut posted,
                            || self.send(note, key),
                            || async {
                                if ops.core.lock().await.person.as_deref()
                                    != Some(self.person.as_str())
                                {
                                    return Err("body identity changed");
                                }
                                crate::Core::ack(&ops.core, vec![key.0])
                                    .await
                                    .ok()
                                    .filter(|reply| reply["ids"].is_array())
                                    .map(|_| ())
                                    .ok_or("keeper did not confirm acknowledgment")
                            },
                        )
                        .await;
                        if posted {
                            delivered.insert(key);
                        }
                        match result {
                            Ok(()) => {
                                acknowledged.insert(key);
                            }
                            Err(reason) => {
                                tracing::warn!(reason, "note webhook will retry");
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(TICK).await;
        }
    }

    async fn send(&self, note: &Value, (id, at): (i64, i64)) -> Result<(), &'static str> {
        let input = json!({
            "sender_key": note["from"],
            "sender_label": note["by"].as_str().unwrap_or(note["from"].as_str().ok_or("missing sender")?),
            "text": note["text"],
            "at": at,
        });
        let source = self.source.clone();
        let payload = tokio::task::spawn_blocking(move || evaluate(&source, &input))
            .await
            .map_err(|_| "handler task stopped")??;
        self.target
            .send(&format!("nina-note:{}:{id}:{at}", self.person), payload)
            .await
    }
}

// r[impl society.webhook.egress]
async fn wait_for_send_slot(next_send: &mut Instant) {
    tokio::time::sleep_until(*next_send).await;
    *next_send = Instant::now() + SEND_INTERVAL;
}

// r[impl society.webhook.ack]
async fn deliver_then_ack<P, A>(
    posted: &mut bool,
    post: impl FnOnce() -> P,
    ack: impl FnOnce() -> A,
) -> Result<(), &'static str>
where
    P: std::future::Future<Output = Result<(), &'static str>>,
    A: std::future::Future<Output = Result<(), &'static str>>,
{
    if !*posted {
        post().await?;
        *posted = true;
    }
    ack().await
}

fn endpoint(url: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(url).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

// r[impl society.webhook.note]
fn note_key(note: &Value) -> Option<(i64, i64)> {
    (note["what"].as_str()? == "note" && note["pri"] != "batch")
        .then(|| Some((note["id"].as_i64()?, note["at"].as_i64()?)))?
}

fn evaluate(source: &str, note: &Value) -> Result<String, &'static str> {
    let args = ["sender_key", "sender_label", "text", "at"]
        .map(|field| ops::mimas_lit(&note[field]))
        .join(", ");
    let program =
        format!("{NOTE_TYPE}\n{source}\nlet __note_webhook_body = on_note(IncomingNote({args}))\n");
    let (value, prints) = literate_eval::eval_binding(&program, "__note_webhook_body")
        .map_err(|_| "handler evaluation failed")?;
    for warning in prints.iter().filter(|line| line.warn) {
        tracing::warn!(
            line = warning.line,
            column = warning.col,
            "note handler warning"
        );
    }
    let body = value
        .as_ref()
        .map(literate_eval::inspect_json)
        .filter(Value::is_object)
        .ok_or("on_note must return a JSON object")?;
    let body = body.to_string();
    if body.len() > 64 * 1024 {
        return Err("handler output exceeds 64 KiB");
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SWFACTORY: &str = include_str!("../../../bots/society/swfactory/on-note.lina");

    #[tokio::test]
    // r[verify society.webhook.egress]
    async fn ready_requests_wait_for_the_previous_send_slot() {
        let mut next_send = Instant::now() - SEND_INTERVAL;
        wait_for_send_slot(&mut next_send).await;
        let first_deadline = next_send;
        wait_for_send_slot(&mut next_send).await;
        assert!(Instant::now() >= first_deadline);
        assert!(next_send >= first_deadline + SEND_INTERVAL);
    }

    #[test]
    // r[verify society.webhook.note]
    fn handler_receives_note_as_data() {
        let note = json!({"id": 8, "at": 1796522875012_i64, "what": "note", "sender_key": "key",
            "sender_label": "@ada", "text": "note\n\" \\ é"});
        assert_eq!(note_key(&note), Some((8, 1796522875012)));
        let mut payload = note.clone();
        payload.as_object_mut().unwrap().remove("id");
        assert_eq!(
            serde_json::from_str::<Value>(&evaluate(SWFACTORY, &payload).unwrap()).unwrap(),
            payload
        );
        assert_eq!(
            note_key(&json!({"id": 8, "at": 9, "what": "note", "pri": "batch"})),
            None
        );
        assert_eq!(note_key(&json!({"id": 8, "at": 9, "what": "soc"})), None);
    }

    #[test]
    fn handler_warning_does_not_discard_the_payload() {
        let source = SWFACTORY.replace(
            "    let sender_key",
            "    warn(\"diagnostic\");\n    let sender_key",
        );
        let note = json!({"sender_key": "key", "sender_label": "@ada", "text": "hello", "at": 9});
        let payload: Value = serde_json::from_str(&evaluate(&source, &note).unwrap()).unwrap();
        assert_eq!(payload["text"], "hello");
    }

    #[test]
    fn handler_does_not_deliver_after_failed_top_level_validation() {
        let source = format!("panic(\"invalid configuration\");\n{SWFACTORY}");
        let note = json!({"sender_key": "key", "sender_label": "@ada", "text": "hello", "at": 9});
        assert_eq!(evaluate(&source, &note), Err("handler evaluation failed"));
    }

    #[test]
    // r[verify society.webhook.grant]
    fn endpoint_requires_https_without_embedded_credentials() {
        assert!(endpoint("https://example.test/webhook").is_some());
        assert!(endpoint("http://example.test").is_none());
        assert!(endpoint("https://user:secret@example.test").is_none());
        assert!(endpoint("https://example.test/#secret").is_none());
    }

    #[tokio::test]
    // r[verify society.webhook.ack]
    async fn acknowledge_only_after_delivery_without_reposting_on_ack_retry() {
        let mut posted = false;
        assert_eq!(
            deliver_then_ack(
                &mut posted,
                || async { Err("503") },
                || async { panic!("acked a failed delivery") }
            )
            .await,
            Err("503")
        );
        assert!(!posted);
        assert_eq!(
            deliver_then_ack(
                &mut posted,
                || async { Ok(()) },
                || async { Err("ack timeout") }
            )
            .await,
            Err("ack timeout")
        );
        assert!(posted);
        assert_eq!(
            deliver_then_ack(
                &mut posted,
                || async { panic!("duplicate POST") },
                || async { Ok(()) }
            )
            .await,
            Ok(())
        );
    }
}
