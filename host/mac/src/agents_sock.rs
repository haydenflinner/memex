//! Detached `agents.sock` supervision and `memex.agents.v1` IPC client for macOS.
//!
//! Keeps `host/mac/Cargo.toml` at zero new dependencies (stdlib Unix domain
//! sockets + `std::process::Command` + `serde_json` + `libc`).
//!
//! Guarantees:
//! - Attaches to an already-running `~/.memex/agents.sock` when healthy.
//! - Spawns `memex-agentsd` detached (`setsid`, null stdio) when absent.
//! - Dropping `AgentsSupervisor` or quitting `Memex.app` NEVER kills
//!   `memex-agentsd` or its running agent processes.
//! - Persists a monotonic `after_seq` cursor (`0600`) so reopening `Memex.app`
//!   seamlessly replays missed RFC 8949 CBOR `AgentEvent` envelopes.

use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::UnixStream;

pub const AGENTS_PROTOCOL: &str = "memex.agents.v1";
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const STARTUP_WAIT: Duration = Duration::from_millis(1500);
const STARTUP_POLL: Duration = Duration::from_millis(50);

/// Configuration for discovering or spawning `memex-agentsd`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsConfig {
    pub socket_path: PathBuf,
    pub state_dir: PathBuf,
    pub cursor_path: PathBuf,
    pub daemon_bin: Option<PathBuf>,
}

impl Default for AgentsConfig {
    fn default() -> Self {
        let base = memex_home_dir();
        let socket_path = std::env::var_os("MEMEX_AGENTS_SOCKET")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| base.join("agents.sock"));
        let state_dir = std::env::var_os("MEMEX_AGENTS_STATE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| base.join("agent-accounts"));
        let cursor_path = std::env::var_os("MEMEX_AGENTS_CURSOR_PATH")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| base.join("agents-replay.seq"));
        let daemon_bin = resolve_daemon_bin();
        Self {
            socket_path,
            state_dir,
            cursor_path,
            daemon_bin,
        }
    }
}

fn memex_home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".memex")
}

/// Locate `memex-agentsd` via env override, sibling bundle binary, or `PATH`.
pub fn resolve_daemon_bin() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("MEMEX_AGENTSD_BIN").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(explicit));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("memex-agentsd");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join("memex-agentsd");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Status snapshot returned by `agents.status` / `attach`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachStatus {
    pub attached: bool,
    pub spawned_pid: Option<u32>,
    pub socket_path: PathBuf,
    pub after_seq: u64,
    pub daemon_available: bool,
}

impl AttachStatus {
    pub fn to_json(&self) -> Value {
        json!({
            "attached": self.attached,
            "spawned_pid": self.spawned_pid,
            "socket_path": self.socket_path,
            "after_seq": self.after_seq,
            "daemon_available": self.daemon_available,
            "detached": true,
        })
    }
}

/// Monotonic `after_seq` replay cursor persisted in an owner-only `0600` file.
#[derive(Clone, Debug)]
pub struct ReplayCursor {
    path: PathBuf,
    last_seq: u64,
}

impl ReplayCursor {
    pub fn load(path: PathBuf) -> Self {
        let last_seq = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        Self { path, last_seq }
    }

    pub fn current(&self) -> u64 {
        self.last_seq
    }

    /// Advance cursor monotonically and persist if it moved forward.
    pub fn advance(&mut self, seen_seq: u64) -> io::Result<u64> {
        if seen_seq > self.last_seq {
            self.last_seq = seen_seq;
            self.persist()?;
        }
        Ok(self.last_seq)
    }

    /// Extract the highest `seq` from a `subscribe` RPC response and advance.
    pub fn advance_from_events(&mut self, response: &Value) -> io::Result<u64> {
        let max_seq = response
            .get("result")
            .and_then(|r| r.get("events"))
            .and_then(Value::as_array)
            .map(|events| {
                events
                    .iter()
                    .filter_map(|ev| ev.get("seq").and_then(Value::as_u64))
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        self.advance(max_seq)
    }

    fn persist(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            ensure_private_dir(parent)?;
        }
        write_private_file(&self.path, format!("{}\n", self.last_seq).as_bytes())
    }
}

/// Thin supervisor that attaches to or detached-spawns `memex-agentsd`.
///
/// Intentionally implements NO kill-on-drop logic: closing `Memex.app` leaves
/// `memex-agentsd` and all supervised agent sessions alive.
pub struct AgentsSupervisor {
    config: AgentsConfig,
    cursor: Mutex<ReplayCursor>,
}

impl Default for AgentsSupervisor {
    fn default() -> Self {
        Self::new(AgentsConfig::default())
    }
}

impl AgentsSupervisor {
    pub fn new(config: AgentsConfig) -> Self {
        let cursor = ReplayCursor::load(config.cursor_path.clone());
        Self {
            config,
            cursor: Mutex::new(cursor),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.config.socket_path
    }

    pub fn last_seq(&self) -> u64 {
        self.cursor
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current()
    }

    /// Check whether `agents.sock` is currently answering `health`.
    pub fn is_live(&self) -> bool {
        #[cfg(unix)]
        {
            if !self.config.socket_path.exists() {
                return false;
            }
            let req = json!({
                "id": "probe-health",
                "protocol": AGENTS_PROTOCOL,
                "method": "health",
                "keycard": "",
                "params": {},
            });
            rpc_call(&self.config.socket_path, &req)
                .ok()
                .and_then(|v| v.get("ok").and_then(Value::as_bool))
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    /// Attach to an already-running `agents.sock`, or spawn `memex-agentsd`
    /// detached so it survives `Memex.app` exit.
    pub fn ensure_attached(&self) -> AttachStatus {
        let after_seq = self.last_seq();
        if self.is_live() {
            return AttachStatus {
                attached: true,
                spawned_pid: None,
                socket_path: self.config.socket_path.clone(),
                after_seq,
                daemon_available: true,
            };
        }

        let Some(bin) = &self.config.daemon_bin else {
            return AttachStatus {
                attached: false,
                spawned_pid: None,
                socket_path: self.config.socket_path.clone(),
                after_seq,
                daemon_available: false,
            };
        };

        let spawned_pid =
            spawn_detached(bin, &self.config.socket_path, &self.config.state_dir).ok();
        let mut attached = false;
        if spawned_pid.is_some() {
            let deadline = Instant::now() + STARTUP_WAIT;
            while Instant::now() < deadline {
                if self.is_live() {
                    attached = true;
                    break;
                }
                std::thread::sleep(STARTUP_POLL);
            }
        }
        AttachStatus {
            attached,
            spawned_pid,
            socket_path: self.config.socket_path.clone(),
            after_seq,
            daemon_available: attached,
        }
    }

    /// Forward a single `memex.agents.v1` JSON RPC call over `agents.sock`.
    pub fn invoke(
        &self,
        req_id: &str,
        method: &str,
        params: Value,
        keycard: &str,
    ) -> io::Result<Value> {
        let _ = self.ensure_attached();
        let req = json!({
            "id": req_id,
            "protocol": AGENTS_PROTOCOL,
            "method": method,
            "keycard": keycard,
            "params": params,
        });
        let resp = rpc_call(&self.config.socket_path, &req)?;
        if method == "subscribe" {
            let mut cursor = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
            let _ = cursor.advance_from_events(&resp);
        }
        Ok(resp)
    }

    /// Fetch the live agent roster from `memex-agentsd`.
    pub fn roster(&self, req_id: &str, keycard: &str) -> io::Result<Value> {
        self.invoke(req_id, "roster", json!({}), keycard)
    }

    /// Subscribe to CBOR `AgentEvent` envelopes strictly after `after_seq`.
    /// When `after_seq` is `None`, resumes from the persisted cursor so a
    /// reopened `Memex.app` seamlessly replays missed events.
    pub fn subscribe(
        &self,
        req_id: &str,
        agent_id: Option<&str>,
        after_seq: Option<u64>,
        keycard: &str,
    ) -> io::Result<Value> {
        let seq = after_seq.unwrap_or_else(|| self.last_seq());
        let params = json!({
            "agent_id": agent_id,
            "after_seq": seq,
        });
        self.invoke(req_id, "subscribe", params, keycard)
    }
}

/// Build the detached `std::process::Command` for `memex-agentsd`.
///
/// Redirects all standard streams to `/dev/null` and places the daemon in a
/// new POSIX session (`setsid`) so app exit never terminates live agents.
pub fn build_detached_command(
    bin: &Path,
    socket_path: &Path,
    state_dir: &Path,
) -> std::process::Command {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(bin);
    cmd.arg("--socket")
        .arg(socket_path)
        .arg("--state-dir")
        .arg(state_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    cmd
}

/// Spawn `memex-agentsd` detached and return its PID without retaining a kill handle.
pub fn spawn_detached(bin: &Path, socket_path: &Path, state_dir: &Path) -> io::Result<u32> {
    if let Some(parent) = socket_path.parent() {
        ensure_private_dir(parent)?;
    }
    ensure_private_dir(state_dir)?;
    let child = build_detached_command(bin, socket_path, state_dir).spawn()?;
    let pid = child.id();
    // Drop `Child` intentionally without wait() or kill(): daemon outlives Memex.app.
    drop(child);
    Ok(pid)
}

/// Execute one line-delimited JSON RPC round-trip against `agents.sock`.
#[cfg(unix)]
pub fn rpc_call(socket_path: &Path, request: &Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket_path)?;
    stream.set_read_timeout(Some(RPC_TIMEOUT))?;
    stream.set_write_timeout(Some(RPC_TIMEOUT))?;
    let mut line = serde_json::to_string(request)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let n = reader.read_line(&mut reply)?;
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "memex-agentsd closed connection before replying",
        ));
    }
    serde_json::from_str(&reply).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(not(unix))]
pub fn rpc_call(_socket_path: &Path, _request: &Value) -> io::Result<Value> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Unix domain sockets require a Unix host",
    ))
}

fn ensure_private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_cursor_persists_monotonically_across_reopen() {
        let dir = std::env::temp_dir().join(format!("memex-mac-cursor-{}", uuid::Uuid::new_v4()));
        let cursor_path = dir.join("agents-replay.seq");

        let mut first = ReplayCursor::load(cursor_path.clone());
        assert_eq!(first.current(), 0);
        let events = json!({
            "ok": true,
            "result": {
                "events": [
                    { "seq": 3, "agent_id": "ag-1", "kind": "text_delta" },
                    { "seq": 7, "agent_id": "ag-1", "kind": "turn_end" }
                ]
            }
        });
        assert_eq!(first.advance_from_events(&events).unwrap(), 7);
        // Out-of-order replay never moves the cursor backwards.
        assert_eq!(first.advance(4).unwrap(), 7);
        drop(first);

        let reopened = ReplayCursor::load(cursor_path.clone());
        assert_eq!(reopened.current(), 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&cursor_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detached_command_passes_socket_and_state_dir() {
        let cmd = build_detached_command(
            Path::new("memex-agentsd"),
            Path::new("/tmp/memex-test/agents.sock"),
            Path::new("/tmp/memex-test/accounts"),
        );
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "--socket",
                "/tmp/memex-test/agents.sock",
                "--state-dir",
                "/tmp/memex-test/accounts",
            ]
        );
    }

    #[test]
    fn supervisor_without_socket_reports_detached_unavailable() {
        let dir = std::env::temp_dir().join(format!("memex-mac-sup-{}", uuid::Uuid::new_v4()));
        let sup = AgentsSupervisor::new(AgentsConfig {
            socket_path: dir.join("missing.sock"),
            state_dir: dir.join("accounts"),
            cursor_path: dir.join("replay.seq"),
            daemon_bin: None,
        });
        let status = sup.ensure_attached();
        assert!(!status.attached);
        assert!(!status.daemon_available);
        assert_eq!(status.to_json()["detached"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
