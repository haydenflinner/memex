//! Loopback bridge to the `literate-thin` sync client.
//!
//! The bridge is deliberately small: the thin owns keeper cryptography,
//! sealed logs, retries, and page state. This module owns process startup,
//! the local token, and one-shot HTTP calls.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Hub {
    pub id: String,
    pub relay: String,
    pub ticket: Option<String>,
    pub keeper_http: Option<String>,
}

impl Hub {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read hub.json {}: {e}", path.display()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("parse hub.json: {e}"))?;
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let relay = v
            .get("relay")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if id.is_empty() || relay.is_empty() {
            return Err(format!("{} lacks id or relay", path.display()));
        }
        Ok(Self {
            id,
            relay,
            ticket: v.get("ticket").and_then(Value::as_str).map(str::to_string),
            keeper_http: v
                .get("keeperHttp")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    pub fn default_path() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("LIT_HUB_DIR").map(PathBuf::from) {
            return Some(dir.join("hub.json"));
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join(".devnet-hub").join("hub.json"))
    }

    /// Load the user's local home, starting it when the default home is
    /// absent or dead. A custom `--hub` is never replaced silently: it is a
    /// chosen remote, not this machine's home.
    pub fn ensure(path: &Path, thin_bin: &Path) -> Result<Self, String> {
        let default =
            Self::default_path().ok_or_else(|| "HOME and LIT_HUB_DIR are not set".to_string())?;
        if path != default {
            return Self::load(path).map_err(|e| {
                format!(
                    "hub {} is absent or unreadable; not replacing a custom hub with the local home: {e}",
                    path.display()
                )
            });
        }
        if let Some(hub) = live_home(path) {
            return Ok(hub);
        }
        Self::start_home(path, thin_bin)
    }

    fn start_home(path: &Path, thin_bin: &Path) -> Result<Self, String> {
        let dir = path
            .parent()
            .ok_or_else(|| format!("hub path {} has no parent", path.display()))?;
        std::fs::create_dir_all(dir.join("keeper"))
            .map_err(|e| format!("create {}: {e}", dir.display()))?;
        let _lock = start_lock(dir)?;

        // Another quick may have finished the bootstrap while this one waited
        // for the kernel lock. Attachment always wins over a second relay.
        if let Some(hub) = live_home(path) {
            return Ok(hub);
        }

        let relay_bin = find_home_binary(
            thin_bin,
            "NINA_RELAY",
            "iroh-relay",
            "deps/iroh/target/debug/iroh-relay",
        )?;
        let keeper_bin = find_home_binary(
            thin_bin,
            "NINA_KEEPER",
            "literate-keeper",
            "host/target/debug/literate-keeper",
        )?;
        let port = env_u16_any(&["LIT_HUB_PORT", "NINA_HOME_PORT"], 3340);
        let http_port = env_u16_any(&["LIT_HUB_HTTP_PORT", "NINA_HOME_HTTP_PORT"], port + 1);
        let prior_relay_pid = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.get("relayPid").and_then(Value::as_u64));
        let had_record = Self::load(path).is_ok();
        let relay_already = port_open(port);
        if relay_already && !had_record {
            return Err(format!(
                "127.0.0.1:{port} already answers but {} is missing or unusable; refusing to adopt an unknown relay",
                path.display()
            ));
        }

        let log_path = dir.join("home.log");
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("open home log {}: {e}", log_path.display()))?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;
        let log_offset = std::fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);
        std::fs::write(
            dir.join("relay.toml"),
            format!("http_bind_addr = \"127.0.0.1:{port}\"\nenable_metrics = false\n"),
        )
        .map_err(|e| format!("write relay.toml in {}: {e}", dir.display()))?;

        let mut relay_child = None;
        if !relay_already {
            let child = Command::new(&relay_bin)
                .arg("--dev")
                .arg("--config-path")
                .arg(dir.join("relay.toml"))
                .stdout(Stdio::from(log))
                .stderr(Stdio::from(log_err))
                .spawn()
                .map_err(|e| format!("spawn {}: {e}", relay_bin.display()))?;
            relay_child = Some(child);
            let relay_deadline = Instant::now() + Duration::from_secs(10);
            while !port_open(port) {
                if let Some(child) = relay_child.as_mut() {
                    if let Ok(Some(status)) = child.try_wait() {
                        let _ = child.kill();
                        return Err(format!(
                            "iroh-relay exited before listening on 127.0.0.1:{port} ({status}); log {}",
                            log_path.display()
                        ));
                    }
                }
                if Instant::now() > relay_deadline {
                    kill_child(&mut relay_child);
                    return Err(format!(
                        "iroh-relay did not listen on 127.0.0.1:{port}; log {}",
                        log_path.display()
                    ));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }

        let keeper_log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("open home log {}: {e}", log_path.display()))?;
        let keeper_err = keeper_log.try_clone().map_err(|e| e.to_string())?;
        let keeper_spawn = Command::new(&keeper_bin)
            .arg("--dir")
            .arg(dir.join("keeper"))
            .arg("--relay")
            .arg(format!("http://localhost:{port}"))
            .arg("--name")
            .arg("local home")
            .arg("--devnet")
            .arg("--http")
            .arg(format!("127.0.0.1:{http_port}"))
            .stdout(Stdio::from(keeper_log))
            .stderr(Stdio::from(keeper_err))
            .spawn();
        let mut keeper_child = match keeper_spawn {
            Ok(child) => child,
            Err(e) => {
                kill_child(&mut relay_child);
                return Err(format!("spawn {}: {e}", keeper_bin.display()));
            }
        };

        let deadline = Instant::now() + Duration::from_secs(20);
        let mut found = None;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = keeper_child.try_wait() {
                kill_child(&mut relay_child);
                return Err(format!(
                    "literate-keeper exited before naming itself ({status}); log {}",
                    log_path.display()
                ));
            }
            if let Ok(mut f) = std::fs::File::open(&log_path) {
                use std::io::{Seek, SeekFrom};
                if f.seek(SeekFrom::Start(log_offset)).is_ok() {
                    let mut text = String::new();
                    if f.read_to_string(&mut text).is_ok() {
                        if let Some(pair) = parse_started_hub(&text) {
                            found = Some(pair);
                            break;
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        let Some((id, ticket)) = found else {
            let _ = keeper_child.kill();
            kill_child(&mut relay_child);
            return Err(format!(
                "literate-keeper did not print its id and ticket; log {}",
                log_path.display()
            ));
        };

        let relay = format!("http://localhost:{port}");
        let record = json!({
            "id": id,
            "ticket": ticket,
            "relay": relay,
            "port": port,
            "keeperHttp": format!("127.0.0.1:{http_port}"),
            "dir": dir,
            "keeperDir": dir.join("keeper"),
            "keeperPid": keeper_child.id(),
            "relayPid": relay_child
                .as_ref()
                .map(|child| child.id() as u64)
                .or(prior_relay_pid),
            "started": unix_ms_now(),
        });
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_string(&record).unwrap_or_default() + "\n",
        )
        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("install {}: {e}", path.display()))?;
        // Child implements no kill-on-drop in Rust. The home deliberately
        // outlives this quick process, the same as quick's warm thin.
        drop(keeper_child);
        drop(relay_child);
        Ok(Self {
            id: record["id"].as_str().unwrap_or_default().to_string(),
            relay: record["relay"].as_str().unwrap_or_default().to_string(),
            ticket: record["ticket"].as_str().map(str::to_string),
            keeper_http: record["keeperHttp"].as_str().map(str::to_string),
        })
    }
}

fn live_home(path: &Path) -> Option<Hub> {
    let hub = Hub::load(path).ok()?;
    if !relay_open(&hub.relay) {
        return None;
    }
    let keeper = hub
        .keeper_http
        .clone()
        .or_else(|| relay_port(&hub.relay).map(|port| format!("127.0.0.1:{}", port + 1)))?;
    endpoint_open(&keeper).then_some(hub)
}

fn relay_port(relay: &str) -> Option<u16> {
    let no_scheme = relay
        .strip_prefix("http://")
        .or_else(|| relay.strip_prefix("https://"))
        .unwrap_or(relay);
    let hostport = no_scheme.split('/').next()?;
    hostport.rsplit_once(':')?.1.parse().ok()
}

fn env_u16_any(names: &[&str], default: u16) -> u16 {
    names
        .iter()
        .find_map(|name| std::env::var(name).ok()?.parse::<u16>().ok())
        .unwrap_or(default)
}

fn unix_ms_now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn parse_started_hub(text: &str) -> Option<(String, String)> {
    let mut id = None;
    let mut ticket = None;
    for line in text.lines() {
        if line.starts_with("keeper: id") {
            id = line.split_whitespace().last().map(str::to_string);
        } else if line.starts_with("keeper: ticket") {
            ticket = line.split_whitespace().last().map(str::to_string);
        }
    }
    match (id, ticket) {
        (Some(id), Some(ticket)) if !id.is_empty() && !ticket.is_empty() => Some((id, ticket)),
        _ => None,
    }
}

fn kill_child(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        let _ = child.kill();
    }
}

fn port_open(port: u16) -> bool {
    TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).is_ok()
}

fn relay_open(relay: &str) -> bool {
    endpoint_open(relay)
}

fn endpoint_open(endpoint: &str) -> bool {
    let with_scheme = if endpoint.contains("://") {
        endpoint.to_string()
    } else {
        format!("http://{endpoint}")
    };
    let no_scheme = with_scheme
        .strip_prefix("http://")
        .or_else(|| with_scheme.strip_prefix("https://"))
        .unwrap_or(&with_scheme);
    let hostport = no_scheme.split('/').next().unwrap_or("");
    let Some((host, port_text)) = hostport.rsplit_once(':') else {
        return false;
    };
    let Ok(port) = port_text.parse::<u16>() else {
        return false;
    };
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    addrs.any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok())
}

#[cfg(unix)]
fn start_lock(dir: &Path) -> Result<std::fs::File, String> {
    use std::os::unix::io::AsRawFd;
    let path = dir.join("start.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc == 0 {
        Ok(file)
    } else {
        Err(format!(
            "flock {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(not(unix))]
fn start_lock(dir: &Path) -> Result<std::fs::File, String> {
    let path = dir.join("start.lock");
    std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))
}

fn find_home_binary(
    thin_bin: &Path,
    env: &str,
    name: &str,
    repo_rel: &str,
) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(env).map(PathBuf::from) {
        if path.exists() {
            return Ok(path);
        }
        return Err(format!("{} names missing binary {}", env, path.display()));
    }
    let thin_abs = thin_bin
        .canonicalize()
        .unwrap_or_else(|_| thin_bin.to_path_buf());
    let mut candidates = Vec::new();
    if let Some(parent) = thin_abs.parent() {
        candidates.push(parent.join(name));
    }
    for ancestor in thin_abs.ancestors() {
        candidates.push(ancestor.join(repo_rel));
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join(".nina").join("bin").join(name));
    }
    for path in &candidates {
        if path.exists() {
            return Ok(path.clone());
        }
    }
    Err(format!(
        "no {name} found for the local home; install it beside {} or set {} (looked: {})",
        thin_bin.display(),
        env,
        candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

pub struct Thin {
    pub port: u16,
    pub token: String,
    _child: Option<Child>,
}

impl Thin {
    /// Start a thin against the hub, or attach to one already answering on
    /// the requested port. The state is persistent: quick captures keep one
    /// person and one bookshelf across launcher restarts.
    pub fn start(
        hub: &Hub,
        thin_bin: &Path,
        state: &Path,
        port: u16,
        presence_name: &str,
    ) -> Result<Self, String> {
        if let Some(token) = read_token(port) {
            if health(port, &token).is_ok() {
                return Ok(Self {
                    port,
                    token,
                    _child: None,
                });
            }
        }
        if let Some(parent) = state.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let log = state.with_extension("log");
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(|e| format!("open thin log {}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(thin_bin);
        cmd.arg("--host")
            .arg(&hub.id)
            .arg("--relay")
            .arg(&hub.relay)
            .arg("--state")
            .arg(state)
            .arg("--port")
            .arg(port.to_string())
            .arg("--name")
            .arg(presence_name)
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        if let Some(ticket) = &hub.ticket {
            cmd.arg("--ticket").arg(ticket);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", thin_bin.display()))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut last = String::new();
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!(
                    "thin exited before answering on 127.0.0.1:{port} ({status}); log {}",
                    log.display()
                ));
            }
            if let Some(token) = read_token(port) {
                match health(port, &token) {
                    Ok(()) => {
                        return Ok(Self {
                            port,
                            token,
                            _child: Some(child),
                        })
                    }
                    Err(e) => last = e,
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(format!(
            "thin did not answer on 127.0.0.1:{port} ({last}); log {}",
            log.display()
        ))
    }

    /// Attach to a thin already answering on `port`, never spawning one.
    pub fn attach(port: u16) -> Option<Self> {
        let token = read_token(port)?;
        health(port, &token).ok()?;
        Some(Self { port, token, _child: None })
    }

    #[cfg(test)]
    pub fn test_client(port: u16) -> Self {
        Self { port, token: "test".into(), _child: None }
    }

    pub fn op(&self, op: &str, args: Value) -> Result<Value, String> {
        self.op_timed(op, args).0
    }

    /// `op` with the thin's sub-stage spans: the second value is the
    /// thin's `timing` object, or null from a thin that predates it.
    pub fn op_timed(&self, op: &str, args: Value) -> (Result<Value, String>, Value) {
        let body = json!({"op": op, "args": args, "timing": true}).to_string();
        let response = match post_json(self.port, &self.token, "/agent/issue", &body) {
            Ok(response) => response,
            Err(e) => return (Err(e), Value::Null),
        };
        let timing = response.get("timing").cloned().unwrap_or(Value::Null);
        (Self::answer(&response), timing)
    }

    fn answer(response: &Value) -> Result<Value, String> {
        match response.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(response.get("result").cloned().unwrap_or(Value::Null)),
            Some(false) => Err(response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("bridge refused")
                .to_string()),
            None => Err("bridge reply lacked ok".into()),
        }
    }
}

impl Drop for Thin {
    fn drop(&mut self) {
        // The thin is a session daemon, not a per-window subprocess. Leave an
        // attached or spawned thin alive so the next Option-Space is warm.
    }
}

fn token_path(port: u16) -> Option<PathBuf> {
    let dir = std::env::var_os("NINA_BRIDGE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".nina").join("bridge"))
        })?;
    Some(dir.join(format!("{port}.token")))
}

fn read_token(port: u16) -> Option<String> {
    std::fs::read_to_string(token_path(port)?)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() == 64)
}

fn health(port: u16, token: &str) -> Result<(), String> {
    let (status, body) = request(port, "GET", "/agent/health", token, "")?;
    if (200..300).contains(&status) && body.contains("ok") {
        Ok(())
    } else {
        Err(format!("health HTTP {status}"))
    }
}

fn post_json(port: u16, token: &str, path: &str, body: &str) -> Result<Value, String> {
    let (status, text) = request(port, "POST", path, token, body)?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "bridge HTTP {status}: {}",
            text.lines().next().unwrap_or("")
        ));
    }
    serde_json::from_str(&text).map_err(|e| format!("bridge JSON: {e}"))
}

/// One HTTP/1.0 request. The thin hand-writes one response and closes the
/// connection, which keeps this parser honest and small.
fn request(
    port: u16,
    method: &str,
    path: &str,
    token: &str,
    body: &str,
) -> Result<(u16, String), String> {
    let mut s = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("connect 127.0.0.1:{port}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(30))).ok();
    s.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|_| s.write_all(body.as_bytes()))
        .map_err(|e| format!("write bridge: {e}"))?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw)
        .map_err(|e| format!("read bridge: {e}"))?;
    split_response(&raw)
}

pub fn split_response(raw: &[u8]) -> Result<(u16, String), String> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or("bad bridge response head")?;
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .ok_or("bad bridge status")?;
    Ok((status, body.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn response_splits() {
        let (status, body) =
            super::split_response(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}").unwrap();
        assert_eq!((status, body.as_str()), (200, "{}"));
    }

    #[test]
    fn started_home_parses_keeper_lines() {
        let parsed = super::parse_started_hub(
            "noise\nkeeper: id     abc123\nkeeper: ticket ticket456\nkeeper: ready\n",
        );
        assert_eq!(parsed, Some(("abc123".into(), "ticket456".into())));
        assert_eq!(super::parse_started_hub("keeper: id abc123"), None);
    }

    #[test]
    fn loopback_relay_probe_reads_urls() {
        assert!(!super::relay_open("not a url"));
        assert!(!super::relay_open("http://localhost:notaport"));
    }
}
