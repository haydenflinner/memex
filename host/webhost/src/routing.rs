//! Declarative page manifest, route matching (`:param` / `{param}` / `*rest`),
//! middleware tags, and SSE/WS/cron route declarations for Nina pages.
//!
//! Zero `laravel::*` imports: all framework coupling stays inside `seam.rs`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Full declarative platform manifest exported by a Nina page via `web_manifest() -> str`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageManifest {
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub migrations: Vec<PageMigration>,
    #[serde(default)]
    pub routes: Vec<PageRoute>,
    #[serde(default)]
    pub schedules: Vec<PageSchedule>,
    #[serde(default)]
    pub sse: Vec<PageSseRoute>,
    #[serde(default)]
    pub ws: Vec<PageWsRoute>,
}

impl PageManifest {
    /// Every middleware tag the host does not know, as (where, tag): the
    /// route, SSE stream or WebSocket path that names it. Each needs the
    /// page's `handle_middleware`, else the request fails closed.
    pub fn custom_middleware(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut scan = |at: String, tags: &[String]| {
            for t in tags {
                if let MiddlewareTag::Custom(tag) = MiddlewareTag::parse(t) {
                    out.push((at.clone(), tag));
                }
            }
        };
        for r in &self.routes {
            scan(format!("route {} {}", r.method, r.pattern), &r.middleware);
        }
        for r in &self.sse {
            scan(format!("SSE stream {}", r.path), &r.middleware);
        }
        for r in &self.ws {
            scan(format!("WebSocket {}", r.path), &r.middleware);
        }
        out
    }
}

/// One versioned, idempotent SQL DDL migration declared by a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageMigration {
    pub version: String,
    pub sql: String,
}

/// One declarative HTTP route registered by a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRoute {
    /// HTTP method (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, or `ANY`/`*`).
    pub method: String,
    /// Path pattern supporting `:param`, `{param}`, and trailing `*wildcard` / `{*wildcard}`.
    pub pattern: String,
    /// Optional logical route name passed into the page handler context.
    #[serde(default)]
    pub name: String,
    /// Middleware tags enforced by the host (`auth`, `guest`, `csrf`, `throttle:<max>,<secs>`).
    #[serde(default)]
    pub middleware: Vec<String>,
}

/// One scheduled cron/interval task declared by a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSchedule {
    pub name: String,
    /// Standard 5-field UTC cron (`* * * * *`) or `@minutely`, `@hourly`, `@daily`, `@every 5s`, `@every 200ms`.
    pub cron: String,
    /// Handler tag delivered to `handle_cron` (defaults to `name` when empty).
    #[serde(default)]
    pub handler: String,
}

/// One Server-Sent Events stream route declared by a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSseRoute {
    /// Path pattern (e.g. `"/events"` or `"/events/:channel"`).
    pub path: String,
    /// Named broadcast channel or template (e.g. `"feed"` or `"room:{channel}"`).
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub middleware: Vec<String>,
}

/// One WebSocket room route declared by a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageWsRoute {
    /// Path pattern (e.g. `"/ws"` or `"/ws/:room"`).
    pub path: String,
    /// Room name or template (e.g. `"lobby"` or `"{room}"`).
    #[serde(default)]
    pub room: String,
    #[serde(default)]
    pub middleware: Vec<String>,
}

/// Parsed host-enforced middleware directive attached to a route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MiddlewareTag {
    Auth,
    Guest,
    Csrf,
    Throttle { max: u32, window_secs: u64 },
    Custom(String),
}

impl MiddlewareTag {
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "auth" => Self::Auth,
            "guest" => Self::Guest,
            "csrf" => Self::Csrf,
            _ if lower.starts_with("throttle:") => {
                let spec = &lower["throttle:".len()..];
                let mut parts = spec.split(',');
                let max = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(60);
                let window_secs = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(60);
                Self::Throttle { max, window_secs }
            }
            _ => Self::Custom(trimmed.to_owned()),
        }
    }
}

/// Result of matching an incoming HTTP request against [`PageManifest::routes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedRoute<'a> {
    pub route: &'a PageRoute,
    pub params: BTreeMap<String, String>,
}

/// Match an HTTP method + path against declared page routes.
pub fn match_route<'a>(
    routes: &'a [PageRoute],
    method: &str,
    path: &str,
) -> Option<MatchedRoute<'a>> {
    for route in routes {
        if !method_matches(&route.method, method) {
            continue;
        }
        if let Some(params) = match_pattern(&route.pattern, path) {
            return Some(MatchedRoute { route, params });
        }
    }
    None
}

/// Check if a path matches ANY route (ignoring method), returning allowed methods for 405.
pub fn allowed_methods_for_path(routes: &[PageRoute], path: &str) -> Vec<String> {
    let mut allowed = Vec::new();
    for route in routes {
        if match_pattern(&route.pattern, path).is_some() {
            let m = route.method.trim().to_ascii_uppercase();
            if m == "ANY" || m == "*" {
                return vec![
                    "GET".into(),
                    "HEAD".into(),
                    "POST".into(),
                    "PUT".into(),
                    "PATCH".into(),
                    "DELETE".into(),
                ];
            }
            if !allowed.contains(&m) {
                allowed.push(m);
            }
        }
    }
    allowed
}

/// Maximum length of a resolved SSE channel name (guards against route-param key bloat).
pub const MAX_SSE_CHANNEL_NAME_LEN: usize = 128;

/// Match an SSE route declaration against a path, resolving the channel name template.
pub fn match_sse_route<'a>(
    routes: &'a [PageSseRoute],
    path: &str,
) -> Option<(&'a PageSseRoute, String, BTreeMap<String, String>)> {
    for r in routes {
        if let Some(params) = match_pattern(&r.path, path) {
            let mut channel = if r.channel.is_empty() {
                "default".to_owned()
            } else {
                interpolate_template(&r.channel, &params)
            };
            if channel.len() > MAX_SSE_CHANNEL_NAME_LEN {
                let mut end = MAX_SSE_CHANNEL_NAME_LEN;
                while !channel.is_char_boundary(end) {
                    end -= 1;
                }
                channel.truncate(end);
            }
            return Some((r, channel, params));
        }
    }
    None
}

/// Match a WebSocket route declaration against a path, resolving the room name template.
///
/// Template holes are filled in one pass (a value is never read as a
/// template again) and a value cannot add a namespace separator, so a
/// route's rooms are only reachable through that route.
pub fn match_ws_route<'a>(
    routes: &'a [PageWsRoute],
    path: &str,
) -> Option<(&'a PageWsRoute, String, BTreeMap<String, String>)> {
    for r in routes {
        if let Some(params) = match_pattern(&r.path, path) {
            let room = if r.room.is_empty() {
                "default".to_owned()
            } else {
                interpolate_template(&r.room, &params)
            };
            return Some((r, room, params));
        }
    }
    None
}

pub fn method_matches(declared: &str, actual: &str) -> bool {
    let d = declared.trim().to_ascii_uppercase();
    let a = actual.trim().to_ascii_uppercase();
    d == "ANY" || d == "*" || d == a || (d == "GET" && a == "HEAD")
}

/// Match a URL path against a pattern with `:param`, `{param}`, or trailing `*rest` / `{*rest}`.
pub fn match_pattern(pattern: &str, path: &str) -> Option<BTreeMap<String, String>> {
    let pat_segs: Vec<&str> = split_segments(pattern);
    let path_segs: Vec<&str> = split_segments(path);

    let mut params = BTreeMap::new();
    let mut pi = 0usize;
    let mut si = 0usize;

    while pi < pat_segs.len() {
        let p = pat_segs[pi];
        if let Some(wild) = wildcard_name(p) {
            // Wildcard matches zero or more remaining segments.
            let rest = path_segs[si..]
                .iter()
                .map(|s| pct_decode_segment(s))
                .collect::<Vec<_>>()
                .join("/");
            params.insert(wild.to_owned(), rest);
            return Some(params);
        }
        if si >= path_segs.len() {
            return None;
        }
        let s = path_segs[si];
        if let Some(name) = param_name(p) {
            if s.is_empty() {
                return None;
            }
            params.insert(name.to_owned(), pct_decode_segment(s));
        } else if p != s {
            return None;
        }
        pi += 1;
        si += 1;
    }

    if si == path_segs.len() {
        Some(params)
    } else {
        None
    }
}

/// Replace `{key}` and `:key` placeholders in a channel/room template using route params.
// r[impl webhost.ws.room-namespace]
pub fn interpolate_template(template: &str, params: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(ch) = rest.chars().next() {
        let hole = match ch {
            '{' => rest[1..].find('}').map(|end| (&rest[1..1 + end], 2 + end)),
            ':' => {
                let after = &rest[1..];
                let len = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                Some((&after[..len], 1 + len))
            }
            _ => None,
        };
        if let Some((name, used)) = hole {
            if let Some(v) = params.get(name).filter(|_| !name.is_empty()) {
                out.push_str(&name_part(v));
                rest = &rest[used..];
                continue;
            }
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// A parameter value as one part of a room or channel name. A `:` in a
/// template separates namespaces (`auth:{room}`), so a value may not
/// carry one: `/ws/auth:secret` must not join the room that
/// `/ws-auth/secret` guards. `%` is escaped too, so two different values
/// never give the same name.
fn name_part(v: &str) -> std::borrow::Cow<'_, str> {
    if v.contains([':', '%']) {
        v.replace('%', "%25").replace(':', "%3A").into()
    } else {
        v.into()
    }
}

/// Split a SQL migration script into individual executable statements, respecting
/// single-quoted strings, double-quoted identifiers, and `--` line comments.
pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let mut stmts = Vec::new();
    let mut cur = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;

    while let Some(c) = chars.next() {
        if !in_single && !in_double && c == '-' && chars.peek() == Some(&'-') {
            chars.next();
            for nc in chars.by_ref() {
                if nc == '\n' {
                    cur.push('\n');
                    break;
                }
            }
            continue;
        }
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(c);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(c);
            }
            ';' if !in_single && !in_double => {
                let trimmed = cur.trim();
                if !trimmed.is_empty() {
                    stmts.push(trimmed.to_owned());
                }
                cur.clear();
            }
            other => cur.push(other),
        }
    }
    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        stmts.push(trimmed.to_owned());
    }
    stmts
}

fn split_segments(s: &str) -> Vec<&str> {
    let trimmed = s.trim_matches('/');
    if trimmed.is_empty() {
        Vec::new()
    } else {
        trimmed.split('/').collect()
    }
}

fn param_name(seg: &str) -> Option<&str> {
    if let Some(rest) = seg.strip_prefix(':') {
        return (!rest.is_empty()).then_some(rest);
    }
    if let Some(inner) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        if !inner.is_empty() && !inner.starts_with('*') {
            return Some(inner);
        }
    }
    None
}

fn wildcard_name(seg: &str) -> Option<&str> {
    if let Some(rest) = seg.strip_prefix('*') {
        return (!rest.is_empty()).then_some(rest);
    }
    if let Some(inner) = seg
        .strip_prefix("{*")
        .and_then(|s| s.strip_suffix('}'))
    {
        return (!inner.is_empty()).then_some(inner);
    }
    None
}

fn pct_decode_segment(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_colon_brace_and_wildcard_routes() {
        let p = match_pattern("/users/:user_id/posts/{slug}", "/users/42/posts/hello%20world")
            .expect("should match");
        assert_eq!(p.get("user_id").map(String::as_str), Some("42"));
        assert_eq!(p.get("slug").map(String::as_str), Some("hello world"));

        assert!(match_pattern("/users/:id", "/users/1/extra").is_none());
        assert!(match_pattern("/", "/").is_some());

        let w = match_pattern("/files/*path", "/files/a/b/c.txt").expect("wildcard");
        assert_eq!(w.get("path").map(String::as_str), Some("a/b/c.txt"));
    }

    #[test]
    fn parses_middleware_tags() {
        assert_eq!(MiddlewareTag::parse("auth"), MiddlewareTag::Auth);
        assert_eq!(MiddlewareTag::parse("CSRF"), MiddlewareTag::Csrf);
        assert_eq!(
            MiddlewareTag::parse("throttle:10,30"),
            MiddlewareTag::Throttle {
                max: 10,
                window_secs: 30
            }
        );
        assert_eq!(
            MiddlewareTag::parse("throttle:5"),
            MiddlewareTag::Throttle {
                max: 5,
                window_secs: 60
            }
        );
    }

    #[test]
    fn splits_multi_statement_migrations() {
        let sql = "
            -- create table
            CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT DEFAULT 'a;b');
            CREATE INDEX idx_notes ON notes(id);
        ";
        let stmts = split_sql_statements(sql);
        assert_eq!(stmts.len(), 2);
        assert!(stmts[0].contains("'a;b'"));
        assert!(stmts[1].starts_with("CREATE INDEX"));
    }
}
