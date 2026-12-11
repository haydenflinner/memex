//! nina-pdf — a command-line round trip: a Nina page out to a PDF, a
//! PDF back to a page (r[impl pdf.export]).
//!
//! ```text
//! nina-pdf export <page.mimas> [-o out.pdf] [--embed text|cards|media|deps]
//! nina-pdf export --from thin:<port> --page <name> [-o out.pdf] [--embed …]
//! nina-pdf import <file.pdf> [-o out.mimas]
//! nina-pdf import <file.pdf> --to thin:<port> [--page <name>] [--force]
//! nina-pdf payload <file.pdf>
//! ```
//!
//! `thin:<port>` is a running `literate-thin`'s agent bridge
//! (`http://127.0.0.1:<port>/agent/issue`); a full `http://` URL works too.

use literate_pdf::{
    Bundle, Card, Dep, Tier, dep_tree, media_from_loro, read_bundle, read_payload, write_pdf,
};
use serde_json::{Value, json};
use std::io::Read;
use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};

const USAGE: &str = "nina-pdf — a Nina page as one PDF, and back\n\
     \n\
     export:\n\
     \x20 nina-pdf export <page.mimas> [-o out.pdf] [--embed text|cards|media|deps] [--name <n>]\n\
     \x20 nina-pdf export --from thin:<port> --page <name> [-o out.pdf] [--embed …]\n\
     \n\
     import:\n\
     \x20 nina-pdf import <file.pdf> [-o out.mimas]           (default: source to stdout)\n\
     \x20 nina-pdf import <file.pdf> --to thin:<port> [--page <name>] [--force]\n\
     \n\
     other:\n\
     \x20 nina-pdf payload <file.pdf>                        dump the embedded nina-page JSON\n";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("export") => export(&args[1..]),
        Some("import") => import(&args[1..]),
        Some("payload") => dump_payload(&args[1..]),
        _ => {
            eprint!("{USAGE}");
            if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
                0
            } else {
                2
            }
        }
    };
    std::process::exit(code);
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if a.starts_with('-') {
            // every flag here takes exactly one value
            if matches!(a.as_str(), "-o" | "--out" | "--embed" | "--name" | "--from" | "--to" | "--page") {
                skip = true;
            }
            continue;
        }
        out.push(a.clone());
    }
    out
}

fn tier_of(args: &[String]) -> Result<Tier, String> {
    match arg(args, "--embed") {
        None => Ok(Tier::Text),
        Some(t) => Tier::from_name(&t)
            .ok_or_else(|| format!("--embed {t}: expected text|cards|media|deps")),
    }
}

// ── thin bridge ─────────────────────────────────────────────────

/// `thin:4414` or a full `http://…` → the base URL.
fn thin_base(s: &str) -> Result<String, String> {
    if let Some(rest) = s.strip_prefix("thin:") {
        Ok(format!("http://{}", rest))
    } else if s.starts_with("http://") {
        Ok(s.trim_end_matches('/').to_string())
    } else {
        Err(format!("--from/--to {s}: expected thin:<port> or http://…"))
    }
}

/// Minimal blocking `POST {op,args}` to a thin `/agent/issue` — the sync
/// twin of `thin/src/httpd.rs`'s `post_json` (localhost, `connection:
/// close`, never TLS).
fn issue(base: &str, op: &str, args: Value) -> Result<Value, String> {
    let url = format!("{base}/agent/issue");
    let body = json!({"op": op, "args": args}).to_string();
    let u = url.strip_prefix("http://").ok_or("thin: http:// urls only")?;
    let (hostport, path) = u
        .split_once('/')
        .map(|(h, p)| (h, format!("/{p}")))
        .unwrap_or((u, "/".into()));
    let mut sock = TcpStream::connect(hostport).map_err(|e| format!("connect {hostport}: {e}"))?;
    // 🔒/bridge-auth: a thin wants its token, from the file it writes.
    let port = hostport.rsplit_once(':').map(|(_, p)| p).unwrap_or("80");
    let dir = std::env::var_os("NINA_BRIDGE_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".nina/bridge")));
    let tok = dir
        .and_then(|d| std::fs::read_to_string(d.join(format!("{port}.token"))).ok())
        .or_else(|| std::env::var("NINA_BRIDGE_TOKEN").ok())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|t| format!("x-nina-bridge-token: {t}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\nhost: {hostport}\r\ncontent-type: application/json\r\n{tok}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let head_end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("thin: bad http reply")?
        + 4;
    let status = String::from_utf8_lossy(&buf[..head_end])
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_string))
        .unwrap_or_default();
    if status != "200" {
        return Err(format!("thin http {status}"));
    }
    let reply: Value = serde_json::from_slice(&buf[head_end..]).map_err(|e| e.to_string())?;
    match reply.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(reply.get("result").cloned().unwrap_or(Value::Null)),
        Some(false) => Err(reply
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("thin refused")
            .to_string()),
        None => Err("thin: bad reply".into()),
    }
}

// ── export ──────────────────────────────────────────────────────

fn export(args: &[String]) -> i32 {
    if has(args, "-h") || has(args, "--help") {
        eprint!("{USAGE}");
        return 0;
    }
    match export_inner(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("nina-pdf export: {e}");
            1
        }
    }
}

fn export_inner(args: &[String]) -> Result<(), String> {
    let tier = tier_of(args)?;
    let pos = positionals(args);
    let from = arg(args, "--from");
    let bundle = match (from.as_deref(), pos.first()) {
        (Some(from), _) => bundle_from_thin(from, arg(args, "--page"), tier)?,
        (None, Some(file)) => bundle_from_file(Path::new(file), arg(args, "--name"), tier)?,
        (None, None) => return Err("export needs a page file or --from thin:<port> --page <name>".into()),
    };
    let pdf = write_pdf(&bundle, tier).map_err(|e| e.to_string())?;
    match arg(args, "-o").or_else(|| arg(args, "--out")) {
        Some(out) => {
            std::fs::write(&out, &pdf).map_err(|e| format!("{out}: {e}"))?;
            eprintln!("wrote {out} ({} bytes, embed {})", pdf.len(), tier.name());
        }
        None => {
            std::io::stdout().write_all(&pdf).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// `use` name → sibling page source: `<name>.mimas`, `.mim`, `.memex`
/// beside `dir`, the same places a page file's includes land.
fn file_resolver(dir: PathBuf) -> impl FnMut(&str) -> Option<String> {
    move |name: &str| {
        if name.contains('/') || name.contains('\\') {
            return None;
        }
        for ext in ["lina", "memex", "mimas", "mim", "lit"] {
            if let Ok(s) = std::fs::read_to_string(dir.join(format!("{name}.{ext}"))) {
                return Some(s);
            }
        }
        None
    }
}

fn bundle_from_file(path: &Path, name: Option<String>, tier: Tier) -> Result<Bundle, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let name = name.unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "page".into())
    });
    let mut b = Bundle {
        name,
        source: source.clone(),
        // A file has no card structure — its text is the program, so it
        // prints as one block and `cards` stays empty even at --embed cards.
        cards: Vec::new(),
        ..Bundle::default()
    };
    if tier >= Tier::Deps {
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let self_name = b.name.clone();
        let mut resolve = file_resolver(dir);
        b.deps = dep_tree(&source, &self_name, &mut resolve, &mut b.missing);
    }
    Ok(b)
}

fn bundle_from_thin(base_flag: &str, page: Option<String>, tier: Tier) -> Result<Bundle, String> {
    let base = thin_base(base_flag)?;
    let name = page.ok_or("export --from thin needs --page <name>")?;
    // `goto` binds + makes the doc current so `export` (which reads the
    // current doc) can answer for the media tier.
    issue(&base, "goto", json!({"page": name}))?;
    let doc = issue(&base, "readpage", json!({"page": name}))?;
    let own = doc.get("own").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut b = Bundle {
        name: doc
            .get("page")
            .and_then(Value::as_str)
            .unwrap_or(&name)
            .to_string(),
        source: own.clone(),
        ..Bundle::default()
    };
    let cards: Vec<Card> = doc
        .get("cards")
        .and_then(Value::as_array)
        .map(|cs| {
            cs.iter()
                .map(|c| Card {
                    id: c.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                    kind: c.get("kind").and_then(Value::as_str).unwrap_or("code").to_string(),
                    text: c.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    if tier >= Tier::Cards {
        b.cards = cards;
    }
    if tier >= Tier::Media {
        // Blobs live inside the Loro doc — `export` hands back the whole
        // snapshot and the page crate reads the bytes it names.
        let snap = issue(&base, "export", json!({}))?;
        let loro = snap.get("loro").and_then(Value::as_str).unwrap_or_default();
        let bytes = data_encoding::BASE64
            .decode(loro.as_bytes())
            .map_err(|e| format!("export loro: {e}"))?;
        let texts: Vec<String> = b
            .cards
            .iter()
            .map(|c| c.text.clone())
            .chain([own.clone()])
            .collect();
        b.media = media_from_loro(&bytes, &texts).map_err(|e| e.to_string())?;
    }
    if tier >= Tier::Deps {
        let self_name = b.name.clone();
        let mut resolve = |n: &str| {
            issue(&base, "peek", json!({"page": n}))
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
        };
        b.deps = dep_tree(&own, &self_name, &mut resolve, &mut b.missing);
    }
    Ok(b)
}

// ── import ──────────────────────────────────────────────────────

fn import(args: &[String]) -> i32 {
    if has(args, "-h") || has(args, "--help") {
        eprint!("{USAGE}");
        return 0;
    }
    match import_inner(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("nina-pdf import: {e}");
            1
        }
    }
}

fn import_inner(args: &[String]) -> Result<(), String> {
    let pos = positionals(args);
    let file = pos.first().ok_or("import needs a pdf file")?;
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let bundle = read_bundle(&bytes).map_err(|e| e.to_string())?;
    match arg(args, "--to") {
        Some(to) => import_to_thin(&bundle, &to, arg(args, "--page"), has(args, "--force")),
        None => {
            match arg(args, "-o").or_else(|| arg(args, "--out")) {
                Some(out) => std::fs::write(&out, &bundle.source)
                    .map_err(|e| format!("{out}: {e}"))?,
                None => {
                    let mut so = std::io::stdout();
                    so.write_all(bundle.source.as_bytes()).map_err(|e| e.to_string())?;
                    if !bundle.source.ends_with('\n') {
                        so.write_all(b"\n").map_err(|e| e.to_string())?;
                    }
                }
            }
            Ok(())
        }
    }
}

/// Post the bundle into a running thin: dep pages first so `use`s
/// resolve, then the page itself (r[impl pdf.export]). Refuses to
/// overwrite a page that already has cards unless `--force`.
fn import_to_thin(
    b: &Bundle,
    to: &str,
    page: Option<String>,
    force: bool,
) -> Result<(), String> {
    let base = thin_base(to)?;
    let name = page.unwrap_or_else(|| b.name.clone());
    if name.is_empty() {
        return Err("import --to needs --page <name> (the payload names none)".into());
    }
    let mut flat = Vec::new();
    flatten_dep_list(&b.deps, &mut flat);
    for d in flat {
        post_page(&base, &d.name, &d.source, &[], force)?;
    }
    // The payload's cards when it carries them, else one code card
    // holding the whole source — `own` reads byte-identical either way.
    let cards: Vec<(String, String)> = if b.cards.is_empty() {
        vec![("code".into(), b.source.clone())]
    } else {
        b.cards.iter().map(|c| (c.kind.clone(), c.text.clone())).collect()
    };
    post_page(&base, &name, &b.source, &cards, force)?;
    eprintln!("posted '{name}' to {base}");
    Ok(())
}

fn flatten_dep_list<'a>(deps: &'a [Dep], out: &mut Vec<&'a Dep>) {
    for d in deps {
        flatten_dep_list(&d.deps, out);
        out.push(d);
    }
}

/// `goto`+`create`, clear its code cards when `--force`d, then insert
/// `cards` (kind, text) in order — or one code card holding `source`
/// when `cards` is empty.
fn post_page(
    base: &str,
    name: &str,
    source: &str,
    cards: &[(String, String)],
    force: bool,
) -> Result<(), String> {
    issue(base, "goto", json!({"page": name, "create": true}))?;
    let doc = issue(base, "readpage", json!({"page": name}))?;
    let existing: Vec<Value> = doc
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !existing.is_empty() && !force {
        return Err(format!(
            "page '{name}' already holds {} card(s) — pass --force to replace its cards",
            existing.len()
        ));
    }
    if force {
        for c in &existing {
            if let Some(id) = c.get("id").and_then(Value::as_str) {
                issue(base, "delete", json!({"card": id}))?;
            }
        }
    }
    let mut after: Option<String> = None;
    let insert_one = |kind: &str, text: &str, after: Option<&str>| -> Result<String, String> {
        let mut args = json!({"kind": kind, "text": text});
        if let Some(a) = after {
            args["after"] = json!(a);
        }
        let r = issue(base, "insert", args)?;
        r.get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "insert gave no id".to_string())
    };
    if cards.is_empty() {
        insert_one("code", source, None)?;
    } else {
        for (kind, text) in cards {
            let kind = if kind.is_empty() { "code" } else { kind.as_str() };
            after = Some(insert_one(kind, text, after.as_deref())?);
        }
    }
    Ok(())
}

// ── payload ─────────────────────────────────────────────────────

fn dump_payload(args: &[String]) -> i32 {
    let pos = positionals(args);
    let Some(file) = pos.first() else {
        eprint!("{USAGE}");
        return 2;
    };
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{file}: {e}");
            return 1;
        }
    };
    match read_payload(&bytes) {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("{file}: {e}");
            1
        }
    }
}
