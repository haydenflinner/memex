use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs, path::{Path, PathBuf}, process::Command};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Notice {
    pub key: String,
    pub target: String,
    pub page: String,
    pub card: String,
    pub text: String,
    pub created_ms: u128,
    pub sender: Option<String>,
    pub message_id: Option<String>,
    #[serde(default)]
    pub stages: crate::timing::Stages,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wire_stages: Option<serde_json::Value>,
    /// Set for notices enqueued after the return path shipped. A retry of
    /// an older notice keeps the body it was first sent with.
    #[serde(default)]
    reply_hint: bool,
    /// The one-page report workspace provisioned for this capture, when
    /// the router could reach the local thin. `report_invite` is the
    /// versioned machine invitation JSON; it is a bearer secret and is
    /// never copied into the Orca payload, only into the agent-facing
    /// instructions where the agent can spend it once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_roster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_invite: Option<String>,
    /// A plain page ticket (`#t=page.…`): no bearer capability, only the
    /// roster pointer people already on the page can open. This is what
    /// makes the short chat answer a real Nina link instead of prose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_url: Option<String>,
}

/// Tells the receiving agent how its answer reaches the user's panel.
const REPLY_HINT: &str = "Reply with `orca orchestration reply --id <this message id>`: the answer appears in the user's Nina Quick panel.\n";

pub fn directory() -> Result<PathBuf, String> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
        .filter(|home| home.is_absolute()).map(|home| home.join(".nina/quick-orca-outbox"))
        .ok_or_else(|| "An absolute HOME is required for the private Orca outbox".into())
}

pub fn target(value: &str) -> Option<String> {
    let value = value.trim();
    value.strip_prefix("run:").filter(|id| !id.is_empty() && id.len() <= 200
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .map(|_| value.to_string())
}

fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to).map_err(|e| e.to_string())?;
    if let Some(parent) = to.parent() {
        fs::File::open(parent).and_then(|file| file.sync_all()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn save(path: &Path, notice: &impl Serialize) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut file = fs::OpenOptions::new().create(true).truncate(true).write(true)
        .mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec(notice).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    replace_file(&tmp, path)
}

pub fn enqueue(dir: &Path, key: &str, destination: &str, page: &str, card: &str, text: &str, stages: &crate::timing::Stages) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    uuid::Uuid::parse_str(key).map_err(|_| "invalid capture key")?;
    let destination = target(destination).ok_or("Orca target must be run:<id>")?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{key}.json"));
    if path.exists() || path.with_extension("sent").exists() { return Ok(()); }
    let staged = path.with_extension("staged");
    if staged.exists() {
        let notice: Notice = serde_json::from_slice(&fs::read(&staged).map_err(|e| e.to_string())?)
            .map_err(|_| "invalid staged outbox entry; preserve it and inspect it locally")?;
        if notice.key != key || notice.sender.is_some() || notice.message_id.is_some() {
            return Err("staged outbox entry has an unexpected identity or sender".into());
        }
    } else {
        let mut notice = Notice {
            key: key.into(), target: destination, page: page.into(), card: card.into(), text: text.into(),
            created_ms: crate::timing::now_ms(), sender: None, message_id: None,
            stages: stages.clone(), wire_stages: None, reply_hint: true,
            report_page: None, report_roster: None, report_invite: None, report_url: None,
        };
        let staging_us = crate::timing::now_us();
        save(&staged, &notice)?;
        notice.stages.outbox_written_ms = Some(crate::timing::now_ms());
        notice.stages.span_since("outbox/staging-write", staging_us);
        save(&staged, &notice)?;
    }
    replace_file(&staged, &path)
}

pub fn record_visible(dir: &Path, key: &str, requested: Option<u128>, at: u128) -> Result<(), String> {
    uuid::Uuid::parse_str(key).map_err(|_| "invalid capture key")?;
    let path = dir.join(format!("{key}.visible"));
    if !path.exists() {
        save(&path, &crate::timing::Stages { preview_requested_ms: requested,
            user_visible_render_ms: Some(at), ..Default::default() })?;
    }
    Ok(())
}

fn archive_visible(dir: &Path) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let visible = entry.map_err(|e| e.to_string())?.path();
        if visible.extension().and_then(|e| e.to_str()) != Some("visible") { continue; }
        let path = visible.with_extension("sent");
        if !path.exists() { continue; }
        let mut notice: serde_json::Value = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if notice["message_id"].as_str().is_none() { return Err("sent notice has no message receipt".into()); }
        if notice["stages"]["user_visible_render_ms"].is_null() {
            let stages: crate::timing::Stages = serde_json::from_slice(&fs::read(&visible).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let at = stages.user_visible_render_ms.ok_or("visible receipt has no render observation")?;
            notice["stages"]["user_visible_render_ms"] = serde_json::json!(at);
            notice["stages"]["preview_requested_ms"] = serde_json::json!(stages.preview_requested_ms);
            save(&path, &notice)?;
        }
        fs::remove_file(visible).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn report_instructions(notice: &Notice) -> String {
    let (Some(page), Some(roster), Some(invite), Some(url)) = (
        &notice.report_page,
        &notice.report_roster,
        &notice.report_invite,
        &notice.report_url,
    ) else {
        return String::new();
    };
    format!(
        "Nina report workspace: {page}\n\
         Use the one-page write invite below to put the substance of the answer in Nina before replying here.\n\
         1. Save the fenced JSON as `nina-report-invite.json`.\n\
         2. Run `~/.nina/bin/literate-thin --invite nina-report-invite.json --state nina-report-thin.json --port 4414 --name <your-agent-name>`. If that report thin is already running, instead POST bridge op `redeem` with the invite's `link.ticket`.\n\
         3. Write the report through bridge op `report`: POST to `http://127.0.0.1:4414/agent/issue` with bearer token `~/.nina/bridge/4414.token`, args `page` (use roster `{roster}`), `key` (use `{key}:report`), `outcome`, `proof[]`, `artifacts[]`, `blockers[]`, `next[]`, and machine-readable `props` (include capture-key `{key}`, capture-page `{capture_page}`, capture-card `{capture_card}`, target `{target}`). `help report` on the bridge shows the schema.\n\
         4. Reply here with one short linked pointer, for example `[report {page}]({url}) — <one-line outcome>`.\n\
         The invite is a bearer secret: write on this one page only, one redemption, expiring in 24 hours.\n\
         ```nina-agent-invite\n{invite}\n```\n",
        key = notice.key,
        url = url,
        capture_page = notice.page,
        capture_card = notice.card,
        target = notice.target,
    )
}

fn arguments(notice: &Notice, sender: &str) -> Vec<String> {
    let mut payload = serde_json::json!({"source": "nina-quick", "capture_key": notice.key,
        "page": notice.page, "card": notice.card});
    if let Some(page) = &notice.report_page { payload["report_page"] = json!(page); }
    if let Some(roster) = &notice.report_roster { payload["report_roster"] = json!(roster); }
    if let Some(url) = &notice.report_url { payload["report_url"] = json!(url); }
    if let Some(stages) = &notice.wire_stages { payload["stages"] = serde_json::json!(stages); }
    vec!["orchestration".into(), "send".into(), "--from".into(), sender.into(),
        "--to".into(), notice.target.clone(), "--subject".into(), "Nina Quick capture".into(),
        "--type".into(), "status".into(), "--retry-request".into(), notice.key.clone(),
        "--body".into(), format!("User capture from Nina Quick\nCapture key: {}\nNina page: {}\nCard: {}\n{}{}\n{}",
            notice.key, notice.page, notice.card,
            if notice.reply_hint { REPLY_HINT } else { "" }, report_instructions(notice), notice.text),
        "--payload".into(), payload.to_string(), "--json".into()]
}

/// The Orca CLI this router calls: `ORCA_CLI_COMMAND`, else `orca-dev` in a
/// dev Orca environment, else `orca` on PATH.
pub fn cli_executable() -> std::ffi::OsString {
    std::env::var_os("ORCA_CLI_COMMAND").unwrap_or_else(|| {
        if std::env::var_os("ORCA_DEV_REPO_ROOT").is_some() { "orca-dev".into() } else { "orca".into() }
    })
}

fn send(notice: &Notice, sender: &str) -> Result<String, String> {
    let output = Command::new(cli_executable()).args(arguments(notice, sender))
        .stdin(std::process::Stdio::null()).output().map_err(|e| format!("Orca CLI could not start: {e}"))?;
    receipt(output.status.success(), &output.stdout, &output.stderr)
}

fn receipt(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<String, String> {
    let receipt: serde_json::Value = serde_json::from_slice(stdout)
        .or_else(|_| serde_json::from_slice(stderr))
        .map_err(|_| "Orca returned no JSON receipt; keep the same key for retry")?;
    if !success || receipt.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
        let code = receipt.pointer("/error/code").and_then(serde_json::Value::as_str)
            .filter(|code| code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .unwrap_or("send_failed");
        return Err(format!("Orca {code}; the Nina record and notification stay queued"));
    }
    receipt.pointer("/result/messageId").or_else(|| receipt.pointer("/result/message/id"))
        .or_else(|| receipt.pointer("/result/relay/messageId"))
        .and_then(serde_json::Value::as_str).filter(|id| !id.trim().is_empty()).map(str::to_string)
        .ok_or_else(|| "Orca accepted no identifiable message; keep the same key for retry".into())
}

/// How the router came to scan: a directory event or the poll timeout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake { Watch, Poll }

#[cfg(test)]
fn drain_with(dir: &Path, sender: &str, send: impl FnMut(&Notice, &str) -> Result<String, String>) -> Result<(), String> {
    drain_woken(dir, sender, Wake::Poll, send)
}

fn drain_woken(dir: &Path, sender: &str, wake: Wake, mut send: impl FnMut(&Notice, &str) -> Result<String, String>) -> Result<(), String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
        let mut notice: Notice = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|_| format!("invalid outbox entry {}; preserve it and inspect it locally", path.display()))?;
        if notice.message_id.is_some() {
            replace_file(&path, &path.with_extension("sent"))?;
        } else {
            if notice.stages.router_pickup_ms.is_none() {
                notice.stages.router_pickup_ms = Some(crate::timing::now_ms());
                if let Some(at) = notice.stages.outbox_written_ms {
                    let name = match wake { Wake::Watch => "router-pickup/watch-wake", Wake::Poll => "router-pickup/poll-wait" };
                    notice.stages.span_since(name, (at * 1000) as u64);
                }
                save(&path, &notice)?;
            }
            entries.push((path, notice));
        }
    }
    if entries.iter().all(|(_, n)| uuid::Uuid::parse_str(&n.key).is_ok_and(|id| id.get_version_num() == 7)) {
        entries.sort_by(|(_, a), (_, b)| a.key.cmp(&b.key));
    } else {
        entries.sort_by_key(|(_, notice)| (notice.created_ms, notice.key.clone()));
    }
    for (path, mut notice) in entries {
        if target(&notice.target).is_none() || uuid::Uuid::parse_str(&notice.key).is_err() {
            return Err("invalid outbox destination or capture key".into());
        }
        if notice.sender.as_deref().is_some_and(|old| old != sender) {
            return Err("Orca router identity changed; inspect the original message before moving this outbox to a new terminal".into());
        }
        if notice.sender.is_none() && notice.stages.enter_pressed_ms.is_some() {
            // The wire copy keeps the stage clocks; the span breakdown
            // stays local, in the notice and the latency page.
            let mut wire = notice.stages.clone();
            wire.spans.clear();
            notice.wire_stages = Some(serde_json::json!(wire));
        }
        notice.sender = Some(sender.into());
        let save_us = crate::timing::now_us();
        save(&path, &notice)?;
        let first = notice.stages.orca_send_acknowledged_ms.is_none();
        if first { notice.stages.span_since("orca-send/claim-write", save_us); }
        let cli_us = crate::timing::now_us();
        notice.message_id = Some(send(&notice, sender)?);
        if first { notice.stages.span_since("orca-send/cli", cli_us); }
        notice.stages.orca_send_acknowledged_ms.get_or_insert_with(crate::timing::now_ms);
        save(&path, &notice)?;
        replace_file(&path, &path.with_extension("sent"))?;
    }
    archive_visible(dir)
}


/// Mint the report workspace and one-page agent invite for every queued
/// notice that lacks one. This runs in the router, after the capture is
/// already safe in Nina, so the capture path never waits for roster work.
/// Failure is best-effort: the notice still goes to Orca with the old
/// text-only reply path rather than making capture delivery depend on a
/// collaboration invitation.
pub fn prepare_reports(dir: &Path, thin: &crate::bridge::Thin, hub: &crate::bridge::Hub) -> Result<usize, String> {
    let mut prepared = 0;
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
        let mut notice: Notice = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|_| format!("invalid outbox entry {}; preserve it and inspect it locally", path.display()))?;
        if notice.message_id.is_some() || notice.report_invite.is_some() { continue; }
        let (page, roster, invite, url) = provision_report(thin, hub, &notice)?;
        notice.report_page = Some(page);
        notice.report_roster = Some(roster);
        notice.report_invite = Some(invite);
        notice.report_url = Some(url);
        save(&path, &notice)?;
        prepared += 1;
    }
    Ok(prepared)
}

fn report_page_name(key: &str) -> String {
    let short: String = key.chars().filter(|c| c.is_ascii_hexdigit()).take(10).collect();
    format!("agent-report-{short}")
}

/// Provision one write-only workspace for the answering agent. The page
/// itself carries the durable provenance; the invite is only the narrow
/// capability to write there. `yield` is the roster's existing bearer-link
/// primitive, so the agent never receives the user's keycard, device
/// secret, bridge token, or write access to any other page.
fn provision_report(thin: &crate::bridge::Thin, hub: &crate::bridge::Hub, notice: &Notice) -> Result<(String, String, String, String), String> {
    let page = report_page_name(&notice.key);
    let created = thin.op("create", json!({"name": page.clone()}))?;
    let roster = created.get("roster").and_then(serde_json::Value::as_str)
        .ok_or("report page create receipt lacked roster")?;
    let contract_text = format!(
        "## report contract · capture {}\n\
         This page is the answer surface for the Orca agent. Write the substance here before sending the short chat reply.\n\
         Required cards or sections: outcome; proof; artifacts; blockers; next actions.\n\
         Put commands, measurements, file paths, page/card ids, uncertainty, and machine-readable provenance on cards or properties. The Orca reply should be only `report [[{}]] — <one-line outcome>`.\n\
         Source capture: page `{}`, card `{}`.",
        notice.key, page, notice.page, notice.card
    );
    let contract = thin.op("insert_once", json!({
        "page": roster, "kind": "md", "text": contract_text,
        "idempotency_key": format!("{}:report-contract", notice.key),
    }))?;
    let contract_card = contract.get("id").and_then(serde_json::Value::as_str)
        .ok_or("report contract insert receipt lacked card id")?;
    for (key, value) in [
        ("source", "nina-quick-report-workspace".to_string()),
        ("capture-key", notice.key.clone()),
        ("capture-page", notice.page.clone()),
        ("capture-card", notice.card.clone()),
        ("capture-target", notice.target.clone()),
        ("created-ms", notice.created_ms.to_string()),
    ] {
        thin.op("prop", json!({"page": roster, "card": contract_card, "key": key, "value": value}))?;
    }
    let expires = crate::timing::now_ms() as u64 + 24 * 60 * 60_000;
    let grant = thin.op("yield", json!({
        "page": roster, "role": "write", "uses": 1, "exp": expires,
    }))?;
    let ticket = grant.get("ticket").and_then(serde_json::Value::as_str)
        .ok_or("report invite grant lacked ticket")?;
    let link = grant.get("link").and_then(serde_json::Value::as_str)
        .ok_or("report invite grant lacked link id")?;
    let invite = report_invite_json(&page, roster, hub, link, ticket, expires);
    let url = report_page_url(&page, roster, hub);
    Ok((page, roster.to_string(), invite.to_string(), url))
}

fn local_relay(relay: &str) -> bool {
    relay.contains("localhost") || relay.contains("127.0.0.1") || relay.contains("[::1]")
}

fn report_web_base(hub: &crate::bridge::Hub) -> String {
    if let Some(web) = std::env::var("NINA_QUICK_WEB").ok().filter(|w| !w.trim().is_empty()) {
        return web.trim_end_matches('/').to_string();
    }
    if local_relay(&hub.relay) { "http://localhost:5173".into() } else { "https://nina.family".into() }
}

/// The web app's plain page pointer (`Ticket::{k:"page"}`): roster and
/// name, no link secret. Access still comes from the viewer's roster
/// membership, so putting this URL in Orca does not widen read access.
fn report_page_url(page: &str, roster: &str, hub: &crate::bridge::Hub) -> String {
    let ticket = json!({"k":"page","h":hub.id,"p":roster,"n":page}).to_string();
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(ticket);
    format!("{}/#t=page.{encoded}", report_web_base(hub))
}

fn report_invite_json(page: &str, roster: &str, hub: &crate::bridge::Hub, link: &str, ticket: &str, expires: u64) -> serde_json::Value {
    json!({
        "v": 1,
        "kind": "nina-agent-invite",
        "page": {"name": page, "roster": roster, "role": "write"},
        "host": {"id": hub.id.clone(), "relay": hub.relay.clone(), "ticket": hub.ticket.clone().unwrap_or_default()},
        "link": {"id": link, "ticket": ticket, "uses": 1, "expires": expires},
    })
}

fn sender_identity(handle: Option<String>, agent_session: bool) -> Result<String, String> {
    if agent_session {
        return Err("Start the router in a dedicated Orca shell terminal, not inside an agent session".into());
    }
    handle.filter(|handle| !handle.trim().is_empty())
        .ok_or_else(|| "Start --orca-router in its own Orca shell terminal, not launchd or an agent chat".into())
}

pub fn run() -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let sender = sender_identity(std::env::var("ORCA_TERMINAL_HANDLE").ok(),
        std::env::var("ORCA_AGENT_SESSION_ID").ok().is_some_and(|id| !id.trim().is_empty()))?;
    let dir = directory()?;
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("router.lock"))
        .map_err(|e| e.to_string())?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("another Orca router already owns this outbox".into());
    }
    // Replies to this router's mail come back on its own mailbox.
    crate::reply::spawn_intake(sender.clone());
    // A directory watch wakes the router when a notice is published (the
    // rename into `<key>.json` writes the directory). The three-second
    // timeout stays as the fallback scan for retries and missed events.
    let watch = DirWatch::open(&dir);
    if watch.is_none() { eprintln!("outbox watch unavailable; polling every 3 s"); }
    let mut wake = Wake::Poll;
    let mut thin: Option<crate::bridge::Thin> = None;
    let mut hub = crate::bridge::Hub::default_path().and_then(|path| crate::bridge::Hub::load(&path).ok());
    let mut last_publish_error = String::new();
    let mut last_report_error = String::new();
    loop {
        // Provisioning is best effort and before delivery: a missing thin
        // or hub must not hold a capture back, but when available the Orca
        // message carries a narrow one-page report invite.
        if thin.is_none() { thin = crate::bridge::Thin::attach(crate::latency_page::thin_port()); }
        if hub.is_none() {
            hub = crate::bridge::Hub::default_path().and_then(|path| crate::bridge::Hub::load(&path).ok());
        }
        if let (Some(t), Some(h)) = (&thin, &hub) {
            match prepare_reports(&dir, t, h) {
                Ok(_) => last_report_error.clear(),
                Err(error) => {
                    if error != last_report_error { eprintln!("report workspace: {error}"); }
                    last_report_error = error;
                }
            }
        }
        if let Err(error) = drain_woken(&dir, &sender, wake, send) { eprintln!("{error}"); }
        // Publishing is best effort and after delivery: a missing thin or
        // page delays the latency rows, never a notice.
        if let Some(t) = &thin {
            match crate::latency_page::publish(&dir, t) {
                Ok(_) => last_publish_error.clear(),
                Err(error) => {
                    if error != last_publish_error { eprintln!("latency page: {error}"); }
                    last_publish_error = error;
                    thin = None;
                }
            }
        }
        wake = match &watch {
            Some(w) => w.wait(std::time::Duration::from_secs(3)),
            None => { std::thread::sleep(std::time::Duration::from_secs(3)); Wake::Poll }
        };
    }
}

/// A kqueue `NOTE_WRITE` watch on one directory (macOS and the BSDs).
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
struct DirWatch { kq: i32, _dir: fs::File }

#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
impl DirWatch {
    fn open(dir: &Path) -> Option<Self> {
        use std::os::fd::AsRawFd;
        let file = fs::File::open(dir).ok()?;
        let kq = unsafe { libc::kqueue() };
        if kq < 0 { return None; }
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = file.as_raw_fd() as libc::uintptr_t;
        ev.filter = libc::EVFILT_VNODE;
        ev.flags = libc::EV_ADD | libc::EV_CLEAR;
        ev.fflags = libc::NOTE_WRITE;
        let added = unsafe { libc::kevent(kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if added < 0 { unsafe { libc::close(kq) }; return None; }
        Some(Self { kq, _dir: file })
    }

    /// Block until the directory changes or `timeout` passes.
    fn wait(&self, timeout: std::time::Duration) -> Wake {
        let mut out: libc::kevent = unsafe { std::mem::zeroed() };
        let ts = libc::timespec { tv_sec: timeout.as_secs() as libc::time_t, tv_nsec: timeout.subsec_nanos() as libc::c_long };
        let n = unsafe { libc::kevent(self.kq, std::ptr::null(), 0, &mut out, 1, &ts) };
        if n > 0 { Wake::Watch } else { Wake::Poll }
    }
}

#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
impl Drop for DirWatch {
    fn drop(&mut self) { unsafe { libc::close(self.kq) }; }
}

#[cfg(not(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")))]
struct DirWatch;

#[cfg(not(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")))]
impl DirWatch {
    fn open(_: &Path) -> Option<Self> { None }
    fn wait(&self, timeout: std::time::Duration) -> Wake { std::thread::sleep(timeout); Wake::Poll }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use super::*;

    #[test]
    fn a_published_notice_wakes_the_watch_before_the_poll_timeout() {
        let dir = std::env::temp_dir().join(format!("quick-watch-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let Some(watch) = DirWatch::open(&dir) else { return };
        assert_eq!(watch.wait(std::time::Duration::from_millis(50)), Wake::Poll);
        let key = uuid::Uuid::now_v7().to_string();
        let started = std::time::Instant::now();
        enqueue(&dir, &key, "run:test", "inbox", "saved", "text", &Default::default()).unwrap();
        assert_eq!(watch.wait(std::time::Duration::from_secs(3)), Wake::Watch);
        let woke = started.elapsed();
        eprintln!("outbox watch woke {} µs after enqueue began", woke.as_micros());
        assert!(woke < std::time::Duration::from_secs(1));
        let mut sent = Vec::new();
        drain_woken(&dir, "term_router", Wake::Watch, |n, _| { sent.push(n.stages.clone()); Ok("mail-1".into()) }).unwrap();
        assert_eq!(sent.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn report_invite_is_executable_instructions_not_payload_capability() {
        let invite = serde_json::json!({
            "v": 1, "kind": "nina-agent-invite",
            "page": {"name":"agent-report-0123456789","roster":"ab".repeat(32),"role":"write"},
            "host": {"id":"cd".repeat(32),"relay":"http://localhost:3340","ticket":"host-ticket"},
            "link": {"id":"ef".repeat(32),"ticket":"link.secret","uses":1,"expires":123}
        }).to_string();
        let roster_hex = "ab".repeat(32);
        let notice = Notice {
            key: uuid::Uuid::now_v7().to_string(), target: "run:test".into(), page: "inbox".into(), card: "capture-card".into(),
            text: "measure the lane".into(), created_ms: 1, sender: None, message_id: None,
            stages: Default::default(), wire_stages: None, reply_hint: true,
            report_page: Some("agent-report-0123456789".into()), report_roster: Some(roster_hex.clone()), report_invite: Some(invite.clone()),
            report_url: Some("http://localhost:5173/#t=page.test".into()),
        };
        let args = arguments(&notice, "term_router");
        let body_pos = args.iter().position(|a| a == "--body").unwrap();
        let body = &args[body_pos + 1];
        assert!(body.contains("Nina report workspace: agent-report-0123456789"));
        assert!(body.contains("~/.nina/bin/literate-thin --invite nina-report-invite.json"));
        assert!(body.contains("bridge op `report`"));
        assert!(body.contains(&format!("{}:report", notice.key)));
        assert!(body.contains("use roster `abababab"));
        assert!(body.contains("```nina-agent-invite"));
        assert!(body.contains("link.secret"));
        assert!(body.contains("[report agent-report-0123456789](http://localhost:5173/#t=page.test)"));
        let payload_pos = args.iter().position(|a| a == "--payload").unwrap();
        let payload: serde_json::Value = serde_json::from_str(&args[payload_pos + 1]).unwrap();
        assert_eq!(payload["report_page"], "agent-report-0123456789");
        assert_eq!(payload["report_roster"].as_str(), Some(roster_hex.as_str()));
        assert_eq!(payload["report_url"], "http://localhost:5173/#t=page.test");
        assert!(!payload.to_string().contains("link.secret"));
    }

    #[test]
    fn report_page_names_are_stable_page_names() {
        assert_eq!(report_page_name("01234567-89ab-cdef-0123-456789abcdef"), "agent-report-0123456789");
    }

    #[test]
    fn provision_report_uses_create_insert_props_and_a_one_use_write_link() {
        use std::io::{Read as _, Write as _};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_thread = seen.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..9 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut byte = [0u8; 1];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    buf.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                let header_len = head.find("\r\n\r\n").unwrap() + 4;
                while buf.len() < header_len + len {
                    stream.read_exact(&mut byte).unwrap();
                    buf.push(byte[0]);
                }
                let body: serde_json::Value = serde_json::from_slice(&buf[header_len..header_len + len]).unwrap();
                let op = body["op"].as_str().unwrap().to_string();
                seen_thread.lock().unwrap().push(op.clone());
                let result = match op.as_str() {
                    "create" => serde_json::json!({"roster": "ab".repeat(32)}),
                    "insert_once" => serde_json::json!({"id": "contract-card"}),
                    "prop" => serde_json::json!({"id": "contract-card"}),
                    "yield" => serde_json::json!({"ticket": "link.secret", "link": "ef".repeat(32)}),
                    other => panic!("unexpected op {other}"),
                };
                let out = serde_json::json!({"ok": true, "result": result}).to_string();
                write!(stream, "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{}", out.len(), out).unwrap();
            }
        });
        let thin = crate::bridge::Thin::test_client(port);
        let hub = crate::bridge::Hub { id: "cd".repeat(32), relay: "http://localhost:3340".into(),
            ticket: Some("host-ticket".into()), keeper_http: None };
        let notice = Notice {
            key: uuid::Uuid::now_v7().to_string(), target: "run:test".into(), page: "inbox".into(), card: "capture-card".into(),
            text: "measure".into(), created_ms: 1, sender: None, message_id: None,
            stages: Default::default(), wire_stages: None, reply_hint: true,
            report_page: None, report_roster: None, report_invite: None, report_url: None,
        };
        let (page, roster, invite, url) = provision_report(&thin, &hub, &notice).unwrap();
        server.join().unwrap();
        assert_eq!(page, report_page_name(&notice.key));
        assert_eq!(roster, "ab".repeat(32));
        let ops = seen.lock().unwrap().clone();
        assert_eq!(ops.first().map(String::as_str), Some("create"));
        assert_eq!(ops.get(1).map(String::as_str), Some("insert_once"));
        assert_eq!(ops.iter().filter(|op| op.as_str() == "prop").count(), 6);
        assert_eq!(ops.last().map(String::as_str), Some("yield"));
        let invite: serde_json::Value = serde_json::from_str(&invite).unwrap();
        assert_eq!(invite["page"]["roster"].as_str(), Some(roster.as_str()));
        assert_eq!(invite["link"]["ticket"], "link.secret");
        assert_eq!(invite["link"]["uses"], 1);
        assert!(url.starts_with("http://localhost:5173/#t=page."));
        let encoded = url.rsplit("page.").next().unwrap();
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded).unwrap();
        let pointer: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(pointer["k"], "page");
        let host_hex = "cd".repeat(32);
        assert_eq!(pointer["h"].as_str(), Some(host_hex.as_str()));
        assert_eq!(pointer["p"].as_str(), Some(roster.as_str()));
        assert_eq!(pointer["n"].as_str(), Some(page.as_str()));
    }

    #[test]
    fn report_invite_json_is_a_one_page_write_capability() {
        let hub = crate::bridge::Hub { id: "cd".repeat(32), relay: "http://localhost:3340".into(),
            ticket: Some("host-ticket".into()), keeper_http: None };
        let roster_hex = "ab".repeat(32);
        let link_hex = "ef".repeat(32);
        let invite = report_invite_json("agent-report-0123456789", &roster_hex, &hub, &link_hex, "link.secret", 123);
        assert_eq!(invite["kind"], "nina-agent-invite");
        assert_eq!(invite["page"]["role"], "write");
        assert_eq!(invite["page"]["roster"].as_str(), Some(roster_hex.as_str()));
        assert_eq!(invite["link"]["uses"], 1);
        assert_eq!(invite["link"]["expires"], 123);
        assert_eq!(invite["link"]["ticket"], "link.secret");
        assert!(invite.get("keycard").is_none());
        assert!(invite.get("device_secret").is_none());
    }

    #[test]
    fn launchd_and_agent_sessions_cannot_borrow_a_sender() {
        assert!(sender_identity(None, false).is_err());
        assert!(sender_identity(Some("".into()), false).is_err());
        assert!(sender_identity(Some("term_router".into()), true).is_err());
        assert_eq!(sender_identity(Some("term_router".into()), false).unwrap(), "term_router");
    }

    #[test]
    fn target_requires_an_explicit_run() {
        for bad in ["", "off", "run:", "@all", "run:a b", "run:a\n--from=x"] { assert!(target(bad).is_none()); }
        assert_eq!(target("run:run_123").as_deref(), Some("run:run_123"));
    }

    #[test]
    fn only_an_identified_message_receipt_acknowledges_delivery() {
        for result in [serde_json::json!({"messageId": "mail-1"}),
            serde_json::json!({"message": {"id": "mail-1"}}),
            serde_json::json!({"relay": {"messageId": "mail-1"}})] {
            let reply = serde_json::to_vec(&serde_json::json!({"ok": true, "result": result})).unwrap();
            assert_eq!(receipt(true, &reply, b"").unwrap(), "mail-1");
        }
        assert!(receipt(true, br#"{"ok":true,"result":{}}"#, b"").is_err());
        assert!(receipt(true, b"", b"").is_err());
        let error = receipt(false, b"", br#"{"ok":false,"error":{"code":"runtime_unavailable","message":"private text"}}"#).unwrap_err();
        assert!(error.contains("runtime_unavailable"));
        assert!(!error.contains("private text"));
    }

    #[test]
    fn unpublished_notice_survives_restart_without_a_router_write_race() {
        let dir = std::env::temp_dir().join(format!("quick-staged-{}", uuid::Uuid::new_v4()));
        let key = uuid::Uuid::now_v7().to_string();
        enqueue(&dir, &key, "run:test", "inbox", "saved", "original", &Default::default()).unwrap();
        let path = dir.join(format!("{key}.json"));
        let staged = path.with_extension("staged");
        let before: Notice = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        fs::rename(&path, &staged).unwrap();
        drain_with(&dir, "term_router", |_, _| panic!("unpublished notice must be invisible")).unwrap();
        enqueue(&dir, &key, "run:changed", "other", "different", "replacement", &Default::default()).unwrap();
        assert!(!staged.exists());
        drain_with(&dir, "term_router", |notice, _| {
            assert_eq!(notice.text, "original");
            assert_eq!(notice.target, "run:test");
            assert_eq!(notice.stages.outbox_written_ms, before.stages.outbox_written_ms);
            Ok("message".into())
        }).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn measured_retry_freezes_payload_and_archives_visible_render_without_resending() {
        let dir = std::env::temp_dir().join(format!("quick-measured-{}", uuid::Uuid::new_v4()));
        let key = uuid::Uuid::now_v7().to_string();
        let stages = crate::timing::Stages { enter_pressed_ms: Some(10), journal_written_ms: Some(11),
            nina_insert_acknowledged_ms: Some(12), ..Default::default() };
        enqueue(&dir, &key, "run:test", "inbox", "saved", "body", &stages).unwrap();
        let mut first = Vec::new();
        assert!(drain_with(&dir, "term_router", |notice, sender| {
            assert!(notice.stages.router_pickup_ms.is_some());
            assert!(notice.stages.outbox_written_ms.is_some());
            assert!(notice.wire_stages.is_some());
            first = arguments(notice, sender);
            Err("lost receipt".into())
        }).is_err());
        record_visible(&dir, &key, Some(99), 100).unwrap();
        record_visible(&dir, &key, Some(99), 200).unwrap();
        assert!(dir.join(format!("{key}.visible")).exists());
        let mut pending_trace = crate::timing::Trace { key: key.clone(), page: "inbox".into(),
            card: "saved".into(), orca_target: Some("run:test".into()), stages: stages.clone() };
        assert!(crate::timing::refresh_router(&mut pending_trace, &dir));
        assert_eq!(pending_trace.stages.user_visible_render_ms, Some(100));
        assert!(pending_trace.stages.orca_send_acknowledged_ms.is_none());
        drain_with(&dir, "term_router", |notice, sender| {
            assert_eq!(arguments(notice, sender), first);
            Ok("message-1".into())
        }).unwrap();
        assert!(!dir.join(format!("{key}.visible")).exists());
        record_visible(&dir, &key, Some(99), 300).unwrap();
        drain_with(&dir, "term_router", |_, _| panic!("render handoff must not resend")).unwrap();
        let notice: Notice = serde_json::from_slice(&fs::read(dir.join(format!("{key}.sent"))).unwrap()).unwrap();
        assert_eq!(notice.stages.user_visible_render_ms, Some(100));
        assert!(notice.stages.orca_send_acknowledged_ms.is_some());
        assert_eq!(arguments(&notice, "term_router"), first);
        let mut old_schema = serde_json::to_value(&notice).unwrap();
        old_schema["wire_stages"] = serde_json::json!({"old-clock": 1});
        let restored: Notice = serde_json::from_value(old_schema).unwrap();
        let args = arguments(&restored, "term_router");
        let payload = &args[args.iter().position(|arg| arg == "--payload").unwrap() + 1];
        let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
        assert_eq!(payload["stages"], serde_json::json!({"old-clock": 1}));
        drain_with(&dir, "term_router", |_, _| panic!("sent notice must not resend")).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn v7_outbox_uses_key_order_and_mixed_legacy_outbox_keeps_created_order() {
        let early = "018f0000-0001-7000-8000-000000000001";
        let later = "018f0000-0002-7000-8000-000000000001";
        let legacy = "ffffffff-ffff-4fff-8fff-ffffffffffff";
        for (keys, expected) in [([early, later], [early, later]), ([legacy, later], [later, legacy])] {
            let dir = std::env::temp_dir().join(format!("quick-ordered-{}", uuid::Uuid::new_v4()));
            for (i, key) in keys.iter().enumerate() {
                enqueue(&dir, key, "run:test", "inbox", "saved", "body", &Default::default()).unwrap();
                let path = dir.join(format!("{key}.json"));
                let mut notice: Notice = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                notice.created_ms = 100 - i as u128;
                save(&path, &notice).unwrap();
            }
            let mut order = Vec::new();
            drain_with(&dir, "term_router", |notice, _| { order.push(notice.key.clone()); Ok("message".into()) }).unwrap();
            assert_eq!(order, expected);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn lost_ack_retries_the_same_request_and_keeps_the_nina_record() {
        let dir = std::env::temp_dir().join(format!("quick-orca-{}", uuid::Uuid::new_v4()));
        let key = uuid::Uuid::new_v4().to_string();
        let text = "hello ' $(touch /tmp/not-a-command)\n--from=not-a-flag";
        enqueue(&dir, &key, "run:test", "inbox", "card-1", text, &crate::timing::Stages::default()).unwrap();
        let mut first_args = Vec::new();
        assert!(drain_with(&dir, "term_router", |notice, sender| {
            first_args = arguments(notice, sender);
            Err("response lost after accepted send".into())
        }).is_err());
        assert!(drain_with(&dir, "term_other", |_, _| panic!("must not change callers")).is_err());
        enqueue(&dir, &key, "run:changed", "other", "other", "must not replace", &crate::timing::Stages::default()).unwrap();
        drain_with(&dir, "term_router", |notice, sender| {
            assert_eq!(arguments(notice, sender), first_args);
            assert_eq!(notice.text, text);
            assert_eq!(notice.card, "card-1");
            let body = first_args.iter().position(|arg| arg == "--body").unwrap();
            assert!(first_args[body + 1].ends_with(text));
            assert_eq!(first_args.iter().filter(|arg| arg.as_str() == "--from").count(), 1);
            assert!(first_args.windows(2).any(|pair| pair[0] == "--retry-request" && pair[1] == key));
            Ok("message-1".into())
        }).unwrap();
        drain_with(&dir, "term_router", |_, _| panic!("acknowledged messages stay acknowledged")).unwrap();
        assert!(dir.join(format!("{key}.sent")).exists());
        enqueue(&dir, &key, "run:test", "inbox", "card-1", text, &crate::timing::Stages::default()).unwrap();
        assert!(!dir.join(format!("{key}.json")).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
