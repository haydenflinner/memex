//! Single-threaded Nina/Mimas page runner over `literate_eval::hostcall::HostPage`.
//!
//! `lina::Vm` is `!Send`, so one dedicated worker thread owns the compiled page
//! and answers HTTP dispatch, background job, cron, WebSocket, and live-reload
//! messages over a channel (the same pattern proven in `host/switchboard`).

use crate::routing::PageManifest;
use literate_eval::hostcall::{Arg, HostPage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread;

/// Bundled pure Mimas HTTP/effect kit (`use "web-kit";`).
pub const WEB_KIT_MIMAS: &str = include_str!("../pages/web-kit.lina");

/// Bundled dogfood page for the ejected `vannevar.tech` site + waitlist.
pub const VANNEVAR_SITE_MIMAS: &str = include_str!("../pages/vannevar-site.lina");

/// Bundled val.town-style instadeploy demo page exercising all wired Laravel pillars.
pub const FULL_PLATFORM_DEMO_MIMAS: &str = include_str!("../pages/full-platform-demo.lina");

/// The schema IR kit (`use "schema-kit";`), the same file the browser runs.
pub const SCHEMA_KIT_LINA: &str = include_str!("../../web/lessons/schema-kit.lina");

/// The form rule kit (`use "form-kit";`), the same file the browser admin runs.
pub const FORM_KIT_LINA: &str = include_str!("../../web/lessons/form-kit.lina");

/// The feed reader's kit (`use "feed-kit";`), the same file the reader's
/// pages run: the linkblog's posts and its RSS and Atom text.
pub const FEED_KIT_LINA: &str = include_str!("../../web/games/feed-kit.lina");

/// Bundled public linkblog page: RSS, Atom, the HTML list and reader
/// comments onto the guestbook's bridge path.
// r[impl feed.linkblog.route]
pub const LINKBLOG_MIMAS: &str = include_str!("../pages/linkblog.lina");

/// Default VM op budget per HTTP/job/cron/WS turn so a bad edit cannot wedge the server.
pub const DEFAULT_CALL_BUDGET: u64 = 4_000_000;

/// Sentinel `WebResp.status` value indicating the page suspended to await host
/// read/write operations (SQLite queries, KV gets, Cache, Storage, RO mounts)
/// before resuming the next round with results populated.
pub const STATUS_NEED_HOST: i64 = -1;

/// Maximum suspend/resume trampoline rounds per single request/job/cron/WS event.
pub const MAX_HOST_ROUNDS: usize = 16;

/// Entrypoint capabilities discovered on the currently compiled Nina page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageCapabilities {
    pub has_manifest: bool,
    pub has_handle_req: bool,
    pub has_handle_job: bool,
    pub has_handle_cron: bool,
    pub has_handle_ws: bool,
    /// `handle_middleware(mw_json: str) -> WebTurn`: the page's handler for
    /// route middleware tags the host does not know (`role:admin`).
    pub has_handle_middleware: bool,
    /// `handle_admin(req_json: str) -> WebTurn`: the generated admin and
    /// its form checks (`web-kit` defines it).
    pub has_handle_admin: bool,
}

/// Plain-value legacy HTTP request snapshot handed into a mounted Nina page's `handle(...)`.
#[derive(Debug, Clone, Default)]
pub struct PageRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub content_type: String,
    /// Encoded `key\tvalue\n` form fields (URL-encoded or multipart).
    pub form_lines: String,
    /// Raw UTF-8 request body (empty for multipart or non-UTF-8).
    pub body: String,
}

/// HTTP response returned by the Nina page (`status == 0` means fall through;
/// `status == -1` means suspend to execute host read/write ops and resume).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebResp {
    pub status: i64,
    pub content_type: String,
    pub location: String,
    pub allow: String,
    pub body: String,
}

/// One typed sans-IO host effect emitted by the Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebEffect {
    pub kind: String,
    pub a: String,
    pub b: String,
    pub c: String,
    pub d: String,
    pub n: i64,
}

/// Result of running one turn through a Nina page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageTurn {
    pub resp: WebResp,
    pub effects: Vec<WebEffect>,
}

/// Encode form key/value pairs into the flat `key\tvalue\n` table `web-kit` reads.
pub fn encode_form_lines<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut lines = Vec::new();
    for (k, v) in pairs {
        let ek = escape_field(k);
        let ev = escape_field(v);
        lines.push(format!("{ek}\t{ev}"));
    }
    lines.join("\n")
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Metadata returned when compiling or hot-reloading a page.
#[derive(Debug, Clone)]
pub struct CompiledPageInfo {
    pub hash: String,
    pub manifest: PageManifest,
    pub capabilities: PageCapabilities,
}

enum Cmd {
    Vox {
        name: String,
        frame: Option<(String, String, i64)>,
        reply: tokio::sync::oneshot::Sender<Result<String, String>>,
    },
    HandleLegacy {
        req: PageRequest,
        reply: tokio::sync::oneshot::Sender<Result<PageTurn, String>>,
    },
    HandleJson {
        entrypoint: &'static str,
        payload_json: String,
        reply: tokio::sync::oneshot::Sender<Result<PageTurn, String>>,
    },
    Reload {
        source: String,
        includes: BTreeMap<String, String>,
        reply: tokio::sync::oneshot::Sender<Result<CompiledPageInfo, String>>,
    },
    Info {
        reply: tokio::sync::oneshot::Sender<CompiledPageInfo>,
    },
}

/// Handle to the dedicated Nina/Mimas VM worker thread.
#[derive(Clone)]
pub struct PageEngine {
    tx: mpsc::Sender<Cmd>,
    pub(crate) model_scope: Option<String>,
}

impl std::fmt::Debug for PageEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageEngine").finish_non_exhaustive()
    }
}

impl PageEngine {
    /// Compile `source` (with `web-kit` plus any extra `includes` available to
    /// `use "..."`) and start its dedicated VM worker thread.
    pub fn start(
        source: impl Into<String>,
        extra_includes: BTreeMap<String, String>,
        call_budget: u64,
    ) -> Result<Self, String> {
        let source = source.into();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();

        thread::Builder::new()
            .name("webhost-nina-vm".into())
            .spawn(move || {
                let mut includes = default_includes();
                includes.extend(extra_includes);
                let compiled = compile_and_probe(&source, &includes, call_budget);
                let (mut page, mut info) = match compiled {
                    Ok(pair) => {
                        let _ = init_tx.send(Ok(()));
                        pair
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        Cmd::Vox { name, frame, reply } => {
                            let result = match frame {
                                None => page.call::<String>("vox_mode", &[Arg::Str(&name)]),
                                Some((body, prior, index)) => page.call::<String>("vox_call", &[
                                    Arg::Str(&name), Arg::Str(&body), Arg::Str(&prior), Arg::Int(index),
                                ]),
                            };
                            let _ = reply.send(result);
                        }
                        Cmd::HandleLegacy { req, reply } => {
                            let res = run_handle_legacy(&mut page, &req);
                            let _ = reply.send(res);
                        }
                        Cmd::HandleJson {
                            entrypoint,
                            payload_json,
                            reply,
                        } => {
                            let res = run_handle_json(&mut page, entrypoint, &payload_json);
                            let _ = reply.send(res);
                        }
                        Cmd::Reload {
                            source: new_src,
                            includes: new_extra,
                            reply,
                        } => {
                            let mut next_includes = default_includes();
                            next_includes.extend(new_extra);
                            match compile_and_probe(&new_src, &next_includes, call_budget) {
                                Ok((new_page, new_info)) => {
                                    page = new_page;
                                    info = new_info.clone();
                                    let _ = reply.send(Ok(new_info));
                                }
                                Err(err) => {
                                    // Keep the previous working page alive on compile error.
                                    let _ = reply.send(Err(err));
                                }
                            }
                        }
                        Cmd::Info { reply } => {
                            let _ = reply.send(info.clone());
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn webhost VM thread: {e}"))?;

        init_rx
            .recv()
            .map_err(|_| "webhost VM thread exited during init".to_owned())??;

        // r[impl orm.model-scope]
        // Only deployment configuration can select the page protected by a keycard.
        let model_scope = std::env::var("MEMEX_MODEL_SCOPE").ok().filter(|scope| {
            scope.contains('/') && scope.split('/').all(|part| {
                !part.is_empty() && part != "." && part != ".."
                    && part.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
            })
        });
        Ok(Self { tx: cmd_tx, model_scope })
    }

    /// Start an engine running the bundled `vannevar-site.mimas` dogfood page.
    pub fn vannevar_default() -> Result<Self, String> {
        Self::start(VANNEVAR_SITE_MIMAS, BTreeMap::new(), DEFAULT_CALL_BUDGET)
    }

    /// Run legacy 6-argument `handle(...)` on the currently mounted Nina page.
    pub async fn handle(&self, req: PageRequest) -> Result<PageTurn, String> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Cmd::HandleLegacy { req, reply })
            .map_err(|_| "webhost VM thread stopped".to_owned())?;
        rx.await
            .map_err(|_| "webhost VM thread dropped reply".to_owned())?
    }

    /// Run rich v2 `handle_req(req_json: str) -> WebTurn`.
    pub async fn handle_req_json(&self, req_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_req", req_json).await
    }

    /// Run background queue worker entrypoint `handle_job(job_json: str) -> WebTurn`.
    pub async fn handle_job_json(&self, job_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_job", job_json).await
    }

    /// Run scheduled cron entrypoint `handle_cron(cron_json: str) -> WebTurn`.
    pub async fn handle_cron_json(&self, cron_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_cron", cron_json).await
    }

    /// Run WebSocket lifecycle entrypoint `handle_ws(ws_json: str) -> WebTurn`.
    pub async fn handle_ws_json(&self, ws_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_ws", ws_json).await
    }

    /// Run `handle_middleware(mw_json: str) -> WebTurn` for a custom route
    /// tag. `pass()` (status 0) lets the request through.
    pub async fn handle_middleware_json(&self, mw_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_middleware", mw_json).await
    }

    /// Run the generated admin, `handle_admin(req_json: str) -> WebTurn`.
    pub async fn handle_admin_json(&self, req_json: String) -> Result<PageTurn, String> {
        self.call_json_entrypoint("handle_admin", req_json).await
    }

    pub(crate) async fn vox(
        &self,
        name: String,
        frame: Option<(String, String, i64)>,
    ) -> Result<String, String> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.tx.send(Cmd::Vox { name, frame, reply })
            .map_err(|_| "VM stopped".to_owned())?;
        rx.await.map_err(|_| "VM dropped reply".to_owned())?
    }

    async fn call_json_entrypoint(
        &self,
        entrypoint: &'static str,
        payload_json: String,
    ) -> Result<PageTurn, String> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Cmd::HandleJson {
                entrypoint,
                payload_json,
                reply,
            })
            .map_err(|_| "webhost VM thread stopped".to_owned())?;
        rx.await
            .map_err(|_| "webhost VM thread dropped reply".to_owned())?
    }

    /// Recompile and atomically hot-swap the mounted Nina page.
    /// On compile failure, the previous working page keeps serving requests.
    pub async fn reload(
        &self,
        new_source: impl Into<String>,
        extra_includes: BTreeMap<String, String>,
    ) -> Result<CompiledPageInfo, String> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Cmd::Reload {
                source: new_source.into(),
                includes: extra_includes,
                reply,
            })
            .map_err(|_| "webhost VM thread stopped".to_owned())?;
        rx.await
            .map_err(|_| "webhost VM thread dropped reply".to_owned())?
    }

    /// Return current page hash, manifest, and discovered capabilities.
    pub async fn info(&self) -> Result<CompiledPageInfo, String> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Cmd::Info { reply })
            .map_err(|_| "webhost VM thread stopped".to_owned())?;
        rx.await
            .map_err(|_| "webhost VM thread dropped reply".to_owned())
    }

    /// Short blake3 digest of the currently active Nina page source.
    pub async fn current_hash(&self) -> Result<String, String> {
        Ok(self.info().await?.hash)
    }
}

/// The source of a kit the host builds into every page: `web-kit`,
/// `schema-kit` or `form-kit`. Pass it to `splice_includes` to check a page
/// the way the host compiles it.
pub fn kit_source(name: &str) -> Option<String> {
    default_includes().remove(name)
}

fn default_includes() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("web-kit".to_owned(), WEB_KIT_MIMAS.to_owned());
    // r[impl forms.one-source]
    // The same files the browser admin runs: one rule source.
    map.insert("schema-kit".to_owned(), SCHEMA_KIT_LINA.to_owned());
    map.insert("form-kit".to_owned(), FORM_KIT_LINA.to_owned());
    map.insert("feed-kit".to_owned(), FEED_KIT_LINA.to_owned());
    let orm = include_str!("../../web/lessons/orm-kit.lina").trim_start_matches("use \"./schema-kit\";");
    let core = include_str!("../../web/lessons/orm-core.lina").trim_start_matches("use \"./orm-kit\";");
    let admin = include_str!("../../web/lessons/admin-db.lina").trim_start_matches("use \"./orm-core\";");
    map.insert("admin-db".to_owned(), format!("use \"schema-kit\";\n{orm}\n{core}\n{admin}"));
    map
}

fn source_hash(src: &str) -> String {
    let digest = blake3::hash(src.as_bytes());
    digest.to_hex()[..16].to_owned()
}

fn compile_and_probe(
    source: &str,
    includes: &BTreeMap<String, String>,
    call_budget: u64,
) -> Result<(HostPage, CompiledPageInfo), String> {
    let program = model_page(source)?;
    let mut page = HostPage::compile(&program, |name| includes.get(name).cloned())?;
    page.set_call_budget(call_budget);

    let (has_manifest, manifest) = match page.call::<String>("web_manifest", &[]) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                (true, PageManifest::default())
            } else {
                let parsed: PageManifest = serde_json::from_str(trimmed)
                    .map_err(|e| format!("invalid web_manifest() JSON: {e}"))?;
                (true, parsed)
            }
        }
        Err(err) if err.contains("is reachable from the host") => (false, PageManifest::default()),
        Err(err) => return Err(format!("web_manifest() failed: {err}")),
    };

    let has_handle_req = probe_fn_exists(&mut page, "handle_req");
    let has_handle_job = probe_fn_exists(&mut page, "handle_job");
    let has_handle_cron = probe_fn_exists(&mut page, "handle_cron");
    let has_handle_ws = probe_fn_exists(&mut page, "handle_ws");
    let has_handle_middleware = probe_fn_exists(&mut page, "handle_middleware");
    let has_handle_admin = probe_fn_exists(&mut page, "handle_admin");

    // r[impl webhost.middleware.fail-closed]
    // A tag the host does not know needs the page's own handler. Without
    // one the page does not mount, so a typo cannot open a route.
    if !has_handle_middleware {
        if let Some((at, tag)) = manifest.custom_middleware().into_iter().next() {
            return Err(format!(
                "{at} uses middleware `{tag}`, which the host does not know, and the page has no handle_middleware(mw_json: str) -> WebTurn"
            ));
        }
    }

    let info = CompiledPageInfo {
        hash: source_hash(source),
        manifest,
        capabilities: PageCapabilities {
            has_manifest,
            has_handle_req,
            has_handle_job,
            has_handle_cron,
            has_handle_ws,
            has_handle_middleware,
            has_handle_admin,
        },
    };
    Ok((page, info))
}

// A model page keeps its checked structs in the first Lina card. Feed the
// declarations to the compiler once. The app reads fields! metadata.
// r[impl orm.polls]
fn model_page(source: &str) -> Result<String, String> {
    let Some((intro, rest)) = source.split_once("\n```webhost\n") else {
        return Ok(source.to_owned());
    };
    let card = |s: &str| s.split_once("\n```").map(|(body, _)| body.to_owned())
        .ok_or_else(|| "Unclosed card".to_owned());
    let models = card(intro.split_once("\n```lina\n").ok_or("Missing Lina models")?.1)?;
    let app = card(rest)?;
    Ok(format!("use \"admin-db\";\n{models}\n{app}"))
}

/// Probe whether a function taking a single `str` argument is defined on `page`
/// WITHOUT executing its body: pass an `Int` argument so `HostPage::checked`
/// rejects on argument type if the function exists, or reports missing if not.
fn probe_fn_exists(page: &mut HostPage, name: &str) -> bool {
    match page.call_held(name, &[Arg::Int(0)]) {
        Ok(_) => true,
        Err(err) => !err.contains("is reachable from the host"),
    }
}

fn extract_turn(page: &mut HostPage, turn: &literate_eval::hostcall::Held) -> Result<PageTurn, String> {
    let status = page.call::<i64>("resp_status", &[Arg::Held(turn)])?;
    let content_type =
        page.call::<String>("resp_str", &[Arg::Held(turn), Arg::Str("content_type")])?;
    let location = page.call::<String>("resp_str", &[Arg::Held(turn), Arg::Str("location")])?;
    let allow = page.call::<String>("resp_str", &[Arg::Held(turn), Arg::Str("allow")])?;
    let body = page.call::<String>("resp_str", &[Arg::Held(turn), Arg::Str("body")])?;

    let count = page.call::<i64>("eff_count", &[Arg::Held(turn)])?;
    let mut effects = Vec::with_capacity(count.max(0) as usize);
    for i in 0..count {
        let kind = page.call::<String>("eff_str", &[Arg::Held(turn), Arg::Int(i), Arg::Str("kind")])?;
        let a = page.call::<String>("eff_str", &[Arg::Held(turn), Arg::Int(i), Arg::Str("a")])?;
        let b = page.call::<String>("eff_str", &[Arg::Held(turn), Arg::Int(i), Arg::Str("b")])?;
        let c = page.call::<String>("eff_str", &[Arg::Held(turn), Arg::Int(i), Arg::Str("c")])?;
        let d = page.call::<String>("eff_str", &[Arg::Held(turn), Arg::Int(i), Arg::Str("d")])?;
        let n = page.call::<i64>("eff_int", &[Arg::Held(turn), Arg::Int(i)])?;
        effects.push(WebEffect { kind, a, b, c, d, n });
    }

    Ok(PageTurn {
        resp: WebResp {
            status,
            content_type,
            location,
            allow,
            body,
        },
        effects,
    })
}

fn run_handle_legacy(page: &mut HostPage, req: &PageRequest) -> Result<PageTurn, String> {
    let turn = page.call_held(
        "handle",
        &[
            Arg::Str(&req.method),
            Arg::Str(&req.path),
            Arg::Str(&req.query),
            Arg::Str(&req.content_type),
            Arg::Str(&req.form_lines),
            Arg::Str(&req.body),
        ],
    )?;
    extract_turn(page, &turn)
}

fn run_handle_json(
    page: &mut HostPage,
    entrypoint: &str,
    payload_json: &str,
) -> Result<PageTurn, String> {
    let turn = page.call_held(entrypoint, &[Arg::Str(payload_json)])?;
    extract_turn(page, &turn)
}
