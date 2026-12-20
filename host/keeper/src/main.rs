//! literate-keeper. The always-on world doc-holder.
//!
//!   keeper [--dir /var/lib/nina] [--relay URL] [--no-relay] [--name NAME]
//!          [--http ADDR] [--billing] [--webrtc]
//!   keeper admin [--dir /var/lib/nina] COMMAND …   (docs/operator.md)
//!
//! Holds pages, relays sealed frames, speaks `lit/page-sync/1` to
//! browser visitors, and sequences signed name claims FCFS.
//! Centralization is the point: the keeper orders claims, but
//! signatures mean it cannot mint ownership. Visitors verify every
//! `ns` entry themselves.

use futures_util::StreamExt;
use iroh::{
    endpoint::presets, endpoint::QuicTransportConfig, EndpointAddr, RelayConfig, RelayMode, RelayUrl,
    SecretKey, TransportAddr, Watcher,
};
use iroh_webrtc_transport::{
    custom_addr_from_opaque_data, negotiate_dc_as_answerer, AttachOptions, QuicSignaling,
    WebRtcTransport, JSEP_SIGNALING_ALPN,
};
use literate_keeper::{
    admin, billing, encode_bounded, http, read_frame, write_raw, Frame, LinkTx, Out, ReadError, To,
    World, WriteError, ALPN, LINK_QUEUE_CAP, MAX_FRAME_RATE,
};
mod stun;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};

/// Conn-generation tag per endpoint: a re-dial replaces the serving
/// conn's map entries, so each entry remembers which conn owns it. A
/// dying conn's cleanup must not evict its replacement.
static CONN_SEQ: AtomicU64 = AtomicU64::new(0);

/// `KEEPER_TRACE=1` logs every stream frame each conn reads and writes,
/// by conn seq. A sync test that fails sets it to line the keeper's view
/// up with the tab's `__wireTrace`; it is off in every real deployment.
static TRACE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("KEEPER_TRACE").is_ok_and(|v| v == "1"));

/// `KEEPER_TEST_RACE_MS=N` widens the two windows of a re-dial race for
/// the `collab_redial_race` e2e: a registering conn waits N ms between
/// its conn slot and its link slot, and a closing conn waits 3N ms
/// between giving up its slots and its leave. With it set, one reload
/// replays the interleaving that once dropped a live peer (a displaced
/// conn's leave after its replacement's `hi`). Unset everywhere else.
static TEST_RACE: std::sync::LazyLock<Option<std::time::Duration>> = std::sync::LazyLock::new(|| {
    std::env::var("KEEPER_TEST_RACE_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(std::time::Duration::from_millis)
});

/// The `t` of an encoded frame, for the trace: the frame is JSON and
/// serde writes the tag first.
fn frame_tag(body: &[u8]) -> String {
    let head = &body[..body.len().min(64)];
    let s = String::from_utf8_lossy(head);
    s.split("\"t\":\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap_or("?")
        .to_string()
}

/// A single frame write that makes no progress this long means the
/// client stopped reading. The link drops.
const WRITE_STALL: std::time::Duration = std::time::Duration::from_secs(60);

/// The keeper's QUIC keep-alive on every path. A phone in the background
/// sends nothing of its own, so this is its only beat: under the common
/// 5-minute idle timeout of carrier NATs and of the relay's reverse proxy.
const KEEPER_BEAT: std::time::Duration = std::time::Duration::from_secs(240);

/// A connection lives through two missed beats. The client ends set the
/// same (literate-net and literate-bridge `CONN_MAX_IDLE`); QUIC takes the
/// smaller of the two.
const CONN_MAX_IDLE: std::time::Duration = std::time::Duration::from_secs(600);

type Links = Arc<Mutex<HashMap<String, (u64, LinkTx)>>>;
/// Per-link unsent-byte tallies, readable without an await. The
/// world's backlog probe (sealed-log pacing) reads it under its own
/// lock.
type Backlogs = Arc<std::sync::Mutex<HashMap<String, (u64, Arc<AtomicUsize>)>>>;
/// Live connections per link. The presence relay sends datagrams,
/// which the frame queue can't carry.
type Conns = Arc<Mutex<HashMap<String, (u64, iroh::endpoint::Connection)>>>;

fn keeper_relay(url: RelayUrl) -> RelayMode {
    let mut config = RelayConfig::from(url);
    // URL::join drops the query. Native iroh sends this as Bearer.
    config.auth_token = config.url.query_pairs()
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.into_owned());
    if let (Some(quic), Some(port)) = (&mut config.quic, configured_port("KEEPER_QAD_PORT")) {
        quic.port = port;
    }
    RelayMode::Custom([config].into_iter().collect())
}

fn configured_port(name: &str) -> Option<u16> {
    std::env::var_os(name).map(|port| {
        port.to_str()
            .and_then(|port| port.parse::<std::num::NonZeroU16>().ok())
            .unwrap_or_else(|| {
                eprintln!("keeper: {name} must be an integer from 1 to 65535");
                std::process::exit(2);
            })
            .get()
    })
}

fn usage() -> ! {
    eprintln!(
        "usage: keeper [--dir PATH] [--relay URL|--no-relay] [--name NAME] [--handle NAME]... \
         [--http ADDR] [--billing] [--devnet] [--webrtc] [--advertise-relay URL]\n\
         \x20      [--blob-cap SIZE] [--blob-pool SIZE] [--disk-floor SIZE]\n\
         \x20      keeper keycard [--dir PATH] [--app URL]\n\
         \x20      keeper push-test --dir PATH --page PAGE [--subject URI]\n\
         \x20      keeper admin [--dir PATH] COMMAND …  (keeper admin --help)\n\n\
         --dir        keeper state dir (default ./keeper-data)\n\
         --relay      custom iroh relay URL (default: n0 production)\n\
         --no-relay   bind without any relay (LAN/direct only)\n\
         --advertise-relay URL\n\
                      print the ticket with this relay URL in place of\n\
                      --relay: dial the relay over loopback, hand off-box\n\
                      visitors the address they can reach\n\
         --name       display name shown to visitors\n\
         --handle     one more handle for the keeper's own person; repeat\n\
                      for several. The site's pages are addressed under\n\
                      the one library.json names as `owner`\n\
         --http       also serve POST /__feedback, POST /__admin/seize,\n\
                      POST /__admin/mint {{person, amount, memo}}\n\
                      (KEEPER_ADMIN_TOKEN env gates it), and — with\n\
                      --billing — POST /__billing/stripe (bind addr,\n\
                      e.g. 127.0.0.1:8471). Also the standard.site\n\
                      verification routes: GET /p/HANDLE[/NAME] and\n\
                      GET /.well-known/site.standard.publication/p/HANDLE\n\
         --billing    paid-account enforcement: the blob/put quotas\n\
                      check the accounts table (names are free — Stripe\n\
                      webhook: set STRIPE_WHSEC in the environment)\n\
         --welcome N  jacks a new person starts with (default 5; 0: none)\n\
         --blob-cap SIZE\n\
                      one account's blob bytes with billing off (default\n\
                      10G; billing on: 1G free, 250G paid)\n\
         --blob-pool SIZE\n\
                      the unpaid accounts' blob bytes together (default 25G)\n\
         --disk-floor SIZE\n\
                      refuse blob puts that would leave less free space on\n\
                      the --dir filesystem (default 3G). SIZE: 512M, 25G…\n\
         --devnet     a development network: publishing a page makes it\n\
                      public-read by default (a public host keeps it\n\
                      members-only until someone grants more)\n\
         --webrtc     offer browsers a WebRTC data-channel path (off:\n\
                      they stay on the relay — see main())"
    );
    std::process::exit(2)
}

#[tokio::main]
async fn main() {
    // RUST_LOG turns on iroh's own logs (e.g. `iroh=warn`), off when unset.
    if std::env::var_os("RUST_LOG").is_some() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }
    let mut dir = PathBuf::from("keeper-data");
    let mut relay: Option<String> = None;
    let mut no_relay = false;
    let mut name = "keeper".to_string();
    // `--handle NAME`, repeatable: more handles for the keeper's person.
    let mut own_handles: Vec<String> = Vec::new();
    let mut http_addr: Option<String> = None;
    let mut billing_on = false;
    let mut devnet_on = false;
    let mut welcome = literate_keeper::WELCOME_JACKS;
    let mut webrtc_on = true;
    let mut advertise_relay: Option<String> = None;
    let mut blob_cap = billing::SELF_HOST_BLOB_BYTES;
    let mut blob_pool = billing::BLOB_POOL_BYTES;
    let mut disk_floor = billing::DISK_FLOOR_BYTES;
    let size_arg = |v: Option<String>| v.and_then(|s| billing::parse_size(&s)).unwrap_or_else(|| usage());
    let whsec = std::env::var("STRIPE_WHSEC").ok().filter(|s| !s.is_empty());
    let admtok = std::env::var("KEEPER_ADMIN_TOKEN")
        .ok()
        .filter(|s| !s.is_empty());
    let mut tunnel_secret = std::env::var("KEEPER_TUNNEL_SECRET")
        .ok()
        .filter(|s| !s.is_empty());

    let mut args = std::env::args().skip(1).peekable();
    // `keeper admin …`: one operator command against a state dir.
    if args.peek().map(String::as_str) == Some("admin") {
        args.next();
        admin_main(args.collect());
    }
    // `keeper keycard [--dir PATH] [--app URL]`: print the keycard ticket that
    // makes a browser the keeper's person (the front door's author).
    if args.peek().map(String::as_str) == Some("keycard") {
        args.next();
        let mut app = "https://nina.family/".to_string();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--dir" => dir = PathBuf::from(args.next().unwrap_or_else(|| usage())),
                "--app" => app = args.next().unwrap_or_else(|| usage()),
                _ => usage(),
            }
        }
        match literate_keeper::keycard_ticket(&dir) {
            Ok(t) => println!("{app}{t}"),
            Err(e) => {
                eprintln!("keeper: keycard: {}: {e}", dir.display());
                std::process::exit(1);
            }
        }
        return;
    }
    // `keeper push-test`: the operator's local trigger for the Web Push
    // skeleton. It reads the state dir directly, so it works against a
    // running keeper (WAL) and a stopped one alike.
    if args.peek().map(String::as_str) == Some("push-test") {
        args.next();
        let mut page = None;
        let mut subject = std::env::var("KEEPER_PUSH_SUBJECT").unwrap_or_else(|_| "https://nina.family/".into());
        while let Some(a) = args.next() {
            match a.as_str() {
                "--dir" => dir = PathBuf::from(args.next().unwrap_or_else(|| usage())),
                "--page" => page = Some(args.next().unwrap_or_else(|| usage())),
                "--subject" => subject = args.next().unwrap_or_else(|| usage()),
                _ => usage(),
            }
        }
        let Some(page) = page else { usage() };
        let payload = serde_json::json!({
            "title": "Nina test notification",
            "body": format!("push-test for {page}"),
            "url": format!("/#/{page}"),
            "page": page,
        });
        let payload = serde_json::to_vec(&payload).unwrap_or_default();
        match literate_keeper::push::send_page(&dir, &page, &payload, &subject).await {
            Ok(rep) => println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default()),
            Err(e) => {
                eprintln!("keeper: push-test: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dir" => dir = PathBuf::from(args.next().unwrap_or_else(|| usage())),
            "--relay" => relay = Some(args.next().unwrap_or_else(|| usage())),
            "--no-relay" => no_relay = true,
            "--name" => name = args.next().unwrap_or_else(|| usage()),
            "--handle" => own_handles.push(args.next().unwrap_or_else(|| usage())),
            "--http" => http_addr = Some(args.next().unwrap_or_else(|| usage())),
            "--billing" => billing_on = true,
            "--devnet" => devnet_on = true,
            "--welcome" => {
                welcome = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| usage())
            }
            "--webrtc" => {}
            "--no-webrtc" => webrtc_on = false,
            "--advertise-relay" => advertise_relay = Some(args.next().unwrap_or_else(|| usage())),
            "--blob-cap" => blob_cap = size_arg(args.next()),
            "--blob-pool" => blob_pool = size_arg(args.next()),
            "--disk-floor" => disk_floor = size_arg(args.next()),
            "--tunnel-secret" => tunnel_secret = Some(args.next().unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }

    let t0 = std::time::Instant::now();
    let lap = |tag: &str, t: &mut std::time::Instant| {
        let ms = t.elapsed().as_millis();
        if ms > 20 {
            eprintln!("keeper: {tag} in {ms}ms");
        }
        *t = std::time::Instant::now();
    };
    let mut t = std::time::Instant::now();
    // Held for the whole process; the kernel frees it when we exit.
    let _dir_lock = lock_dir(&dir);
    let world = match World::open(&dir, &name) {
        Ok(mut r) => {
            r.set_billing(billing_on);
            r.set_blob_limits(blob_cap, blob_pool, disk_floor);
            let at = dir.clone();
            r.set_disk_probe(Box::new(move || disk_space(&at)));
            r.set_devnet(devnet_on);
            literate_keeper::push::allow_private_http(devnet_on);
            r.set_welcome(welcome);
            if let Some(ref ts) = tunnel_secret {
                r.set_tunnel_keycard_secret(ts.clone());
            }
            r
        }
        Err(e) => {
            eprintln!("keeper: open {}: {e}", dir.display());
            std::process::exit(1);
        }
    };
    let seed = world.secret_seed();
    lap("open", &mut t);
    let world = Arc::new(Mutex::new(world));
    // `keeper admin` reaches this running keeper through a socket in
    // its state dir, so the keeper's own rules apply each change.
    #[cfg(unix)]
    tokio::spawn(serve_admin(dir.join("admin.sock"), world.clone()));
    // POST /__feedback appends notes to dir/feedback.jsonl, and (when
    // billing is on) POST /__billing/stripe takes the webhook. Caddy
    // routes the site's /__feedback and /__billing here. The relay's
    // access check (POST /__relay/access) asks here too, also for the
    // keeper's own endpoint, so the listener starts before the endpoint
    // goes online.
    if let Some(addr) = http_addr {
        tokio::spawn(serve_http(addr, world.clone(), dir.clone(), whsec, admtok));
    }

    let relay_url = match relay {
        Some(url) => match url.parse::<RelayUrl>() {
            Ok(u) => Some(u),
            Err(e) => {
                eprintln!("keeper: bad --relay: {e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let custom_relay = relay_url.clone().map(keeper_relay);
    // WebRTC custom transport, the browser can't open UDP sockets, so a
    // WebRTC data channel is the only direct (non-relay) path a browser
    // peer can ever take to us. Signaling rides a second QUIC connection
    // on JSEP_SIGNALING_ALPN; the channel then carries QUIC datagrams.
    //
    // On by default: relay is the fallback, not the design. The browser
    // and iroh both keep the relay path while ICE proves the datachannel,
    // and ICE repair/re-offer paths survive a channel that stalls. A
    // host that regresses can use --no-webrtc while the transport is fixed.
    let secret = SecretKey::from_bytes(&seed);
    let webrtc =
        webrtc_on.then(|| Arc::new(WebRtcTransport::new(secret.public().as_bytes().to_vec())));
    let alpns = if webrtc_on {
        vec![ALPN.to_vec(), JSEP_SIGNALING_ALPN.to_vec()]
    } else {
        vec![ALPN.to_vec()]
    };
    // Conn-level idle timeout, QUIC takes the min of both ends, and the
    // client ends raise their own (literate-net CONN_MAX_IDLE): a parked
    // tab's heartbeat stalls to ~once a minute under Chrome throttling,
    // and a phone in the background beats once in minutes, so the
    // default 30s used to reap every backgrounded visitor.
    // r[impl keeper.heartbeat.lean]
    let transport = QuicTransportConfig::builder()
        .max_idle_timeout(Some(CONN_MAX_IDLE.try_into().unwrap()))
        .keep_alive_interval(KEEPER_BEAT)
        .build();
    let ep = if no_relay {
        // Minimal, not Empty: bind() requires a crypto provider and Empty
        // leaves it unset, this path failed at bind before.
        let mut b = iroh::Endpoint::builder(presets::Minimal)
            .alpns(alpns)
            .secret_key(secret)
            .transport_config(transport.clone())
            .relay_mode(RelayMode::Disabled);
        if let Some(w) = &webrtc {
            b = b.add_custom_transport(w.clone());
        }
        b.bind().await
    } else {
        let mut b = iroh::Endpoint::builder(presets::N0)
            .alpns(alpns)
            .secret_key(secret)
            .transport_config(transport);
        if let Some(w) = &webrtc {
            b = b.add_custom_transport(w.clone());
        }
        if let Some(mode) = custom_relay {
            b = b.relay_mode(mode);
        }
        b.bind().await
    };
    let ep = match ep {
        Ok(e) => e,
        Err(e) => {
            eprintln!("keeper: bind: {e}");
            std::process::exit(1);
        }
    };
    // The keeper is the one slow beat for every client. A client in the
    // foreground keeps its own paths alive every few seconds; a phone in
    // the background beats with nothing, and this beat (with the phone's
    // ACK) keeps its relay path and the relay link alive.
    ep.set_heartbeat(iroh::endpoint::Heartbeat::Server(KEEPER_BEAT));
    lap("bind", &mut t);

    {
        let mut r = world.lock().await;
        if r.id() != ep.id().to_string() {
            eprintln!(
                "keeper: BUG — endpoint id {} != identity {}",
                ep.id(),
                r.id()
            );
            std::process::exit(1);
        }
        r.boot();
        for h in &own_handles {
            if r.claim_own_handle(h) {
                println!("keeper: handle @{h} is the keeper's own");
            } else {
                eprintln!("keeper: --handle {h}: not a handle, or someone else holds it");
            }
        }
    }
    lap("claim+flush", &mut t);
    // online() waits for a home-relay connection, meaningless (and a
    // permanent block) when relays are disabled.
    if !no_relay {
        ep.online().await;
    }
    lap("online", &mut t);

    // Watchdog, systemd sees a live process even when the endpoint's
    // relay attachment has silently died, which is exactly the outage
    // this guards: `active` but undialable for every visitor. The probe
    // is the visitor's own path, a throwaway endpoint dials our
    // published addr over our home relay (ours when --relay is set, the
    // one our addr advertises otherwise); home_relay_status is the
    // cheap fast-fail.
    //
    // A miss first asks iroh to check its relay connection
    // (`network_change`), which redials a dead attachment without
    // dropping a link. The process exits only after three misses in a
    // row AND no frame or datagram from any link for
    // `WATCHDOG_QUIET`: a dead attachment also starves the live links,
    // so they go quiet too. A keeper whose self-dial fails while its
    // links still talk is overloaded, not dead. A restart then drops
    // every visitor at once, and all of them dial back into the same
    // load (docs/load-test-2026-11-28.md), so it keeps them and logs.
    // r[impl keeper.watchdog.keep-live-links]
    if !no_relay {
        let wurl = relay_url.clone().or_else(|| {
            ep.addr().addrs.iter().find_map(|a| match a {
                TransportAddr::Relay(u) => Some(u.clone()),
                _ => None,
            })
        });
        let epw = ep.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let mut fails = 0u32;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                let up = match &wurl {
                    Some(u)
                        if epw
                            .home_relay_status()
                            .get()
                            .iter()
                            .any(|s| s.is_connected()) =>
                    {
                        self_dial(u.clone(), &epw).await
                    }
                    Some(_) => false,
                    None => true,
                };
                if up {
                    if fails > 0 {
                        eprintln!("keeper: watchdog — reachable via relay again after {fails} misses");
                    }
                    fails = 0;
                    continue;
                }
                fails += 1;
                let quiet = inbound_quiet();
                eprintln!(
                    "keeper: watchdog — unreachable via relay ({fails}/3); last inbound {}s ago",
                    quiet.as_secs()
                );
                epw.network_change().await;
                if watchdog_should_exit(fails, quiet) {
                    eprintln!("keeper: watchdog — restarting (endpoint dead to visitors)");
                    std::process::exit(1);
                } else if fails >= 3 {
                    eprintln!(
                        "keeper: watchdog — not restarting: links still deliver (overload, not a dead attachment)"
                    );
                }
            }
        });
    }
    let ticket = {
        let mut addr: EndpointAddr = ep.addr();
        // 📡/steady-links: the keeper joins its relay over loopback, so
        // ep.addr() names localhost. Visitors off this box need the
        // address they can reach, so the ticket swaps the relay URL in.
        // r[impl keeper.ticket.advertise]
        if let Some(adv) = &advertise_relay {
            match adv.parse::<RelayUrl>() {
                Ok(u) => {
                    addr.addrs.retain(|a| !matches!(a, TransportAddr::Relay(_)));
                    addr.addrs.insert(TransportAddr::Relay(u));
                }
                Err(e) => eprintln!("keeper: bad --advertise-relay {adv}: {e} (ticket keeps --relay)"),
            }
        }
        // ep.addr() publishes relay+IP only, fold in the WebRTC custom
        // address (our pubkey under irohwebr) so visiting browsers know
        // to negotiate a data-channel path. Same fold as host/net.
        if webrtc.is_some() {
            addr.addrs
                .insert(TransportAddr::Custom(custom_addr_from_opaque_data(
                    ep.id().as_bytes(),
                )));
        }
        data_encoding::BASE64URL_NOPAD.encode(&postcard::to_allocvec(&addr).unwrap_or_default())
    };
    println!("keeper: id     {}", ep.id());
    println!("keeper: ticket {ticket}");
    println!(
        "keeper: visit  {}",
        literate_keeper::host_ticket(&ep.id().to_string(), &ticket)
    );
    if t0.elapsed().as_millis() > 1000 {
        eprintln!("keeper: startup {}ms total", t0.elapsed().as_millis());
    }

    let links: Links = Arc::new(Mutex::new(HashMap::new()));
    let conns: Conns = Arc::new(Mutex::new(HashMap::new()));
    let backlogs: Backlogs = Arc::new(std::sync::Mutex::new(HashMap::new()));
    {
        let backlogs = backlogs.clone();
        world
            .lock()
            .await
            .set_backlog_probe(Box::new(move |id: &str| {
                backlogs
                    .lock()
                    .ok()
                    .and_then(|m| m.get(id).map(|(_, q)| q.load(Ordering::Relaxed)))
                    .unwrap_or(0)
            }));
    }


    // STUN for visiting browsers' ICE srflx candidates, a failed bind
    // just logs; direct links still work without it.
    let stun_port = configured_port("KEEPER_STUN_PORT").unwrap_or(stun::STUN_PORT);
    tokio::spawn(stun::serve(stun_port));

    // Accept loop, one task per connection carrying one framed stream.
    {
        let links = links.clone();
        let world = world.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let links = links.clone();
                let conns = conns.clone();
                let backlogs = backlogs.clone();
                let world = world.clone();
                let webrtc = webrtc.clone();
                tokio::spawn(serve_conn(incoming, links, conns, backlogs, world, webrtc));
            }
        });
    }

    // Fan-out tick + periodic flush. A client that wants proof of
    // life sends `k` and gets `k` back (see `serve_conn`), so the client
    // sets the beat and the keeper sends nothing on its own timer.
    {
        let links = links.clone();
        let world = world.clone();
        let dir = dir.clone();
        let subject = std::env::var("KEEPER_PUSH_SUBJECT").unwrap_or_else(|_| "https://nina.family/".into());
        tokio::spawn(async move {
            let mut n = 0u32;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                let (outs, rings) = {
                    let mut w = world.lock().await;
                    (w.tick(), w.take_ring_pushes())
                };
                route(outs, &links).await;
                // A ring the owner's devices cannot hear live wakes them by
                // push. The log names the device and the result, never the
                // endpoint or the token.
                for job in rings {
                    let dir = dir.clone();
                    let subject = subject.clone();
                    tokio::spawn(async move {
                        for s in literate_keeper::ringpush::send_ring(&dir, &job, &subject).await {
                            eprintln!(
                                "keeper: ring push #{} {} {}: {}{}",
                                job.ext,
                                &s.device[..s.device.len().min(8)],
                                s.kind,
                                if s.ok { "sent" } else { "failed" },
                                if s.ok { String::new() } else { format!(" ({})", s.why) },
                            );
                        }
                    });
                }
                n += 1;
                if n % 50 == 0 {
                    world.lock().await.flush();
                }
            }
        });
    }

    // A restart is a blip, not a goodbye: clients re-dial with backoff.
    tokio::signal::ctrl_c().await.ok();
    world.lock().await.flush();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
}

/// A conn's source for the new-person bucket. A direct conn names its
/// IP (IPv6 by its /64, which one host or home usually holds). A conn
/// through a relay names the relay, and a WebRTC conn names nothing
/// more. `World::set_source` swaps either for the address the relay
/// reported for that endpoint (`POST /__relay/access`).
// r[impl keeper.newperson.source]
fn source_of(addr: &iroh::endpoint::IncomingAddr) -> String {
    use iroh::endpoint::IncomingAddr;
    match addr {
        IncomingAddr::Ip(sa) => literate_keeper::ip_source(sa.ip()),
        IncomingAddr::Relay { url, .. } => format!("relay:{}", url.host_str().unwrap_or("?")),
        IncomingAddr::Custom(_) => "webrtc".into(),
        _ => String::new(),
    }
}

/// `keeper admin`: parse, then ask the running keeper over its socket,
/// or with no keeper running, open the dir under its lock and run the
/// command here. Prints one JSON answer; exits 0 when it says ok.
fn admin_main(args: Vec<String>) -> ! {
    use std::io::BufRead;
    let env_by = ["KEEPER_ADMIN_BY", "SUDO_USER", "USER"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "operator".into());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let cli = match admin::parse_cli(&args, now, &env_by) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let mut req = match cli.req {
        Some(r) => r,
        None => {
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            match serde_json::from_str::<admin::Req>(&line) {
                Ok(r) => r,
                Err(e) => {
                    println!("{}", serde_json::json!({ "ok": false, "error": format!("bad request on stdin: {e}") }));
                    std::process::exit(2);
                }
            }
        }
    };
    if let Some(b) = &cli.fixed_by {
        req.by = b.clone();
    }
    let ans = match admin_ask(&cli.dir.join("admin.sock"), &req) {
        Some(v) => v,
        None => admin_offline(&cli.dir, req),
    };
    println!("{}", serde_json::to_string_pretty(&ans).unwrap_or_default());
    std::process::exit(if ans["ok"] == true { 0 } else { 1 });
}

/// Ask a running keeper. `None` when no keeper listens on the socket;
/// an answer (maybe an error) once one does.
#[cfg(unix)]
fn admin_ask(sock: &std::path::Path, req: &admin::Req) -> Option<serde_json::Value> {
    use std::io::{BufRead, Write};
    let mut s = std::os::unix::net::UnixStream::connect(sock).ok()?;
    let fail = |e: std::io::Error| serde_json::json!({ "ok": false, "error": format!("admin socket: {e}") });
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(120)));
    let line = format!("{}\n", serde_json::to_string(req).unwrap_or_default());
    if let Err(e) = s.write_all(line.as_bytes()) {
        return Some(fail(e));
    }
    let mut buf = String::new();
    if let Err(e) = std::io::BufReader::new(s).read_line(&mut buf) {
        return Some(fail(e));
    }
    Some(serde_json::from_str(&buf).unwrap_or_else(
        |e| serde_json::json!({ "ok": false, "error": format!("bad answer from the keeper: {e}") }),
    ))
}

#[cfg(not(unix))]
fn admin_ask(_sock: &std::path::Path, _req: &admin::Req) -> Option<serde_json::Value> {
    None
}

/// No keeper answers: run the command on the dir here, holding the dir
/// lock so no keeper starts while it writes.
fn admin_offline(dir: &std::path::Path, req: admin::Req) -> serde_json::Value {
    let err = |e: String| serde_json::json!({ "ok": false, "error": e });
    if !dir.join("keeper.db").exists() {
        return err(format!("no keeper.db in {}", dir.display()));
    }
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("keeper.lock"));
    let _held = match lock {
        Ok(f) => match f.try_lock() {
            Ok(()) => f,
            Err(std::fs::TryLockError::WouldBlock) => {
                return err(format!(
                    "a keeper runs on {} but no admin socket answers: it predates `keeper admin`, \
                     or runs as another user. Run this as the keeper's user, or restart the \
                     keeper with this build.",
                    dir.display()
                ))
            }
            Err(std::fs::TryLockError::Error(e)) => return err(format!("lock {}: {e}", dir.display())),
        },
        Err(e) => return err(format!("open {}: {e}", dir.join("keeper.lock").display())),
    };
    let mut w = match World::open(dir, "") {
        Ok(w) => w,
        Err(e) => return err(format!("open {}: {e}", dir.display())),
    };
    let mut ans = w.admin(req);
    w.flush();
    ans["offline"] = serde_json::json!(true);
    ans
}

/// Serve `keeper admin` requests on a unix socket in the state dir: one
/// JSON line in, one out. Only the keeper's own user, or root, may ask.
#[cfg(unix)]
async fn serve_admin(path: PathBuf, world: Arc<Mutex<World>>) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let _ = std::fs::remove_file(&path);
    let listener = match tokio::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "keeper: admin socket {}: {e} (keeper admin then works only with the keeper stopped)",
                path.display()
            );
            return;
        }
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let owner = std::fs::metadata(&path).map(|m| m.uid()).ok();
    loop {
        let sock = match listener.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                eprintln!("keeper: admin accept: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
        };
        let uid = sock.peer_cred().ok().map(|c| c.uid());
        if uid.is_none() || !(uid == owner || uid == Some(0)) {
            eprintln!("keeper: admin socket refused uid {uid:?}");
            continue;
        }
        let world = world.clone();
        tokio::spawn(async move {
            let (r, mut w) = sock.into_split();
            let mut line = String::new();
            let mut br = tokio::io::BufReader::new(r.take(1 << 20));
            if br.read_line(&mut line).await.is_err() {
                return;
            }
            let ans = match serde_json::from_str::<admin::Req>(&line) {
                Ok(req) => {
                    let op = serde_json::to_value(&req.cmd)
                        .ok()
                        .and_then(|v| v["op"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    let by = req.by.clone();
                    let ans = world.lock().await.admin(req);
                    eprintln!("keeper: admin {op} by {by}: ok={}", ans["ok"]);
                    ans
                }
                Err(e) => serde_json::json!({ "ok": false, "error": format!("bad request: {e}") }),
            };
            let _ = w.write_all(format!("{ans}\n").as_bytes()).await;
        });
    }
}

/// Watchdog probe. A fresh endpoint dials `ep`'s relay-only addr, the
/// same hop a browser visitor's first connection takes. Success means
/// the registration is live and our accept loop answers; anything else
/// (timeout, handshake refusal) counts as unreachable.
/// One keeper per state dir (📡/steady-links part 2). Two keepers on
/// one dir wrote one sqlite world from two processes, and clients split
/// between them. Take an exclusive lock on `<dir>/keeper.lock` and write
/// our pid into it; a second keeper finds it held, names the holder and
/// exits 3. The kernel drops the lock when the holder dies, even by
/// kill -9, so a stale lock cannot block a restart.
// r[impl keeper.dir.lock]
fn lock_dir(dir: &std::path::Path) -> Option<std::fs::File> {
    use std::io::{Read, Seek, Write};
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("keeper: create {}: {e}", dir.display());
        std::process::exit(1);
    }
    let path = dir.join("keeper.lock");
    let mut f = match std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("keeper: open {}: {e} (running without a dir lock)", path.display());
            return None;
        }
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.set_len(0);
            let _ = f.seek(std::io::SeekFrom::Start(0));
            let _ = writeln!(f, "{}", std::process::id());
            Some(f)
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            let mut held = String::new();
            let _ = f.read_to_string(&mut held);
            eprintln!(
                "keeper: {} is already served by keeper pid {}; one keeper per dir. Stop that one first, or pass another --dir.",
                dir.display(),
                held.trim()
            );
            std::process::exit(3);
        }
        Err(std::fs::TryLockError::Error(e)) => {
            eprintln!("keeper: lock {}: {e} (running without a dir lock)", path.display());
            None
        }
    }
}

/// Unix millis of the last frame or datagram any link delivered. The
/// watchdog reads it to tell a dead relay attachment (every link goes
/// quiet) from an overloaded one (new dials fail, live links talk).
/// How long a new conn may take to accept our `hi` before it is dropped.
const HELLO_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

static LAST_INBOUND_MS: AtomicU64 = AtomicU64::new(0);

/// How long every link may stay silent before a failing self-dial
/// counts as a dead attachment. An idle browser sends a keepalive
/// datagram every 10 s, so three minutes of silence with visitors
/// connected means the relay path is gone.
const WATCHDOG_QUIET: std::time::Duration = std::time::Duration::from_secs(180);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn note_inbound() {
    LAST_INBOUND_MS.store(now_ms(), Ordering::Relaxed);
}

/// Time since the last inbound frame or datagram; "forever" before the
/// first one.
fn inbound_quiet() -> std::time::Duration {
    match LAST_INBOUND_MS.load(Ordering::Relaxed) {
        0 => std::time::Duration::MAX,
        t => std::time::Duration::from_millis(now_ms().saturating_sub(t)),
    }
}

/// Exit only on three misses in a row with every link quiet.
// r[impl keeper.watchdog.keep-live-links]
fn watchdog_should_exit(fails: u32, quiet: std::time::Duration) -> bool {
    fails >= 3 && quiet >= WATCHDOG_QUIET
}

async fn self_dial(relay: RelayUrl, ep: &iroh::Endpoint) -> bool {
    let probe = match iroh::Endpoint::builder(presets::Minimal)
        .relay_mode(keeper_relay(relay.clone()))
        .bind()
        .await
    {
        Ok(p) => p,
        Err(_) => return false,
    };
    let addr = EndpointAddr::new(ep.id()).with_relay_url(relay);
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        probe.connect(addr, ALPN),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false)
}

/// In-flight JSEP answers. Each holds a UDP socket and a str0m `Rtc`
/// for up to the 60s negotiation drive; without a bound one peer could
/// mint that per fresh QUIC conn. The conn's remote id is already the
/// TLS-authenticated endpoint, so this is resource gating, not auth.
static JSEP_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

fn path_kind(addr: &TransportAddr) -> &'static str {
    match addr {
        TransportAddr::Relay(_) => "relay",
        TransportAddr::Ip(_) => "ip",
        TransportAddr::Custom(_) => "webrtc",
        _ => "other",
    }
}

/// Observe iroh's path lifecycle for one accepted conn and fold it into
/// operator-visible counters. Transport metadata only: no envelopes or pages.
fn watch_paths(conn: iroh::endpoint::Connection, world: Arc<Mutex<World>>) {
    tokio::spawn(async move {
        let mut selected: Option<&'static str> = None;
        let mut ever_direct = false;
        // When the current direct path was selected, to tell a flap (a
        // channel that dies young) from an honest late downgrade.
        let mut direct_since: Option<std::time::Instant> = None;
        let mut first_at: Option<std::time::Instant> = None;
        let initial_kind = conn
            .paths()
            .iter()
            .find(|p| p.is_selected())
            .map(|p| path_kind(p.remote_addr()));
        if let Some(kind) = initial_kind {
            selected = Some(kind);
            ever_direct = kind == "webrtc" || kind == "ip";
            first_at = Some(std::time::Instant::now());
            if ever_direct {
                direct_since = first_at;
            }
            world.lock().await.transport.transport_initial(kind);
        }
        let mut events = conn.path_events();
        while let Some(event) = events.next().await {
            match event {
                iroh::endpoint::PathEvent::Selected { remote_addr, .. } => {
                    let new = path_kind(&remote_addr);
                    if selected == Some(new) { continue }
                    let now = std::time::Instant::now();
                    let ms = first_at.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                    let mut w = world.lock().await;
                    if let Some(old) = selected {
                        w.transport.transport_selected(old, new, ms);
                        eprintln!("keeper: path {old} -> {new} after {ms}ms");
                        let new_direct = new == "webrtc" || new == "ip";
                        let old_direct = old == "webrtc" || old == "ip";
                        if old_direct && !new_direct {
                            if let Some(at) = direct_since.take() {
                                w.transport.transport_direct_lost(at.elapsed().as_millis() as u64);
                            }
                        } else if new_direct && !old_direct {
                            direct_since = Some(now);
                        }
                    } else {
                        first_at = Some(now);
                        if new == "webrtc" || new == "ip" {
                            direct_since = Some(now);
                        }
                        w.transport.transport_initial(new);
                    }
                    drop(w);
                    ever_direct |= new == "webrtc" || new == "ip";
                    selected = Some(new);
                }
                iroh::endpoint::PathEvent::Lagged { .. } => world.lock().await.transport.transport_lagged(),
                _ => {}
            }
        }
        if let Some(kind) = selected {
            world.lock().await.transport.transport_closed(kind, ever_direct);
        }
    });
}

/// One connection: accept its stream, run a writer task on the send
/// half (per-link queue = the sendQ of world.ts), and read frames on the
/// recv half until the link dies or floods.
///
/// The accept is 0-RTT-capable: a repeat dialer's stream and `hi` are
/// readable while the handshake is still running, and our own `hi`
/// goes out as 0.5-RTT. Early bytes are untrusted — replayable, and
/// the client's certificate hasn't arrived — so `hi` is the only frame
/// allowed before the handshake completes (the client only writes `hi`
/// before `settled`, anything else first is a violation), and no state
/// changes until `handshake_completed` proves the client's key: a
/// replayed early-data flight can never get that far.
async fn serve_conn(
    incoming: iroh::endpoint::Incoming,
    links: Links,
    conns: Conns,
    backlogs: Backlogs,
    world: Arc<Mutex<World>>,
    webrtc: Option<Arc<WebRtcTransport>>,
) {
    // Where the conn comes from, as far as this endpoint can see: the
    // key of its new-person bucket (K-4).
    let source = source_of(&incoming.remote_addr());
    let Ok(mut accepting) = incoming.accept() else {
        return;
    };
    let is_jsep = matches!(
        accepting.alpn().await,
        Ok(a) if a.as_slice() == JSEP_SIGNALING_ALPN
    );
    if is_jsep {
        let conn = match accepting.await {
            Ok(c) => c,
            Err(e) => {
                eprintln!("keeper: handshake failed: {e}");
                return;
            }
        };
        if let Some(w) = webrtc {
            // The remote id is the conn's TLS-authenticated endpoint, so
            // the negotiation binds this peer and no other — what the cap
            // adds is a bound on the *work*: each answer holds a UDP
            // socket plus a str0m Rtc until the channel opens (or the 60s
            // drive times out), and an aggressive peer could otherwise
            // mint one per fresh QUIC conn. A legit offer that loses the
            // race just retries on the next ICE-repair timer.
            let Ok(_permit) = JSEP_SLOTS.try_acquire() else {
                eprintln!("keeper: jsep answer slots full — dropping signal conn");
                return;
            };
            let remote_id = conn.remote_id();
            answer_jsep(conn, remote_id, w).await;
        }
        return;
    }
    // into_0rtt always succeeds for incoming conns; without early data
    // from the client it is simply a normal conn with 0.5-RTT sends.
    let zconn = accepting.into_0rtt();
    let (mut send, mut recv) = match zconn.accept_bi().await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("keeper: accept_bi: {e}");
            return;
        }
    };
    let early = recv.is_0rtt();
    // The hello is ours, not a reply: both ends open the stream with
    // `hi`. Written straight onto the send half it goes out as early
    // as the conn allows — 0.5-RTT when the client 0-RTT'd.
    //
    // The world lock covers the encode only. `write_all` waits on the
    // conn's flow control, and a conn whose handshake stalls (a burst
    // of dials, a dropped Initial) can make it wait until the idle
    // timeout. Held across that write, the lock stopped every link's
    // frames, every new hello and the tick: the "relay-path stall" of
    // docs/load-test-2026-11-28.md. The timeout ends only this conn.
    // r[impl keeper.lock.no-io]
    let hi = match encode_bounded(&world.lock().await.hello()) {
        Ok(hi) => hi,
        Err(e) => {
            eprintln!("keeper: hello encode: {e}");
            return;
        }
    };
    match tokio::time::timeout(HELLO_WRITE_TIMEOUT, write_raw(&mut send, &hi)).await {
        Ok(_) => {}
        Err(_) => {
            eprintln!("keeper: hello write timed out — dropping conn");
            return;
        }
    }
    // The client's first frame — already here on a 0-RTT conn. `hi`
    // announces the device and is the only frame a client sends before
    // `settled`, so it is the only legal first frame; hold it until
    // the handshake authenticates the remote id it registers under.
    let who = match read_frame(&mut recv).await {
        Ok(Some(Frame::Hi { who, .. })) => who,
        Ok(Some(_)) => {
            eprintln!("keeper: first frame wasn't hi (0-RTT={early}) — dropping");
            return;
        }
        Ok(None) | Err(_) => return,
    };
    let conn = match zconn.handshake_completed().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("keeper: handshake failed: {e}");
            return;
        }
    };
    let remote_id = conn.remote_id().to_string();
    eprintln!("keeper: conn from {remote_id}{}", if early { " (0-RTT)" } else { "" });
    watch_paths(conn.clone(), world.clone());

    let (tx, mut rx) = LinkTx::new();
    let queued = tx.queued.clone();
    let kill = tx.kill.clone();
    let seq = CONN_SEQ.fetch_add(1, Ordering::Relaxed);
    if *TRACE {
        eprintln!("keeper: trace {seq} up {remote_id}");
    }
    // A re-dial from the same endpoint takes our slots, and dropping
    // the old tx ends that conn's writer, which exits its serve loop.
    // Close the displaced conn so the peer's client drops its zombie
    // link now instead of black-holing writes until keepalive notices.
    //
    // Every slot is tagged with the conn number `seq`, and only a newer
    // conn may take one. Two conns of one device can register in either
    // order (each awaits a lock between steps), so the order of the
    // steps decides nothing: the newest conn owns every slot, and the
    // world's entry, at the end.
    // r[impl keeper.link.generation]
    {
        let mut cs = conns.lock().await;
        if cs.get(&remote_id).is_some_and(|(s, _)| *s > seq) {
            drop(cs);
            eprintln!("keeper: {remote_id} conn {seq} displaced before it registered");
            conn.close(2u32.into(), b"replaced");
            return;
        }
        if let Some((_, old)) = cs.insert(remote_id.clone(), (seq, conn.clone())) {
            eprintln!("keeper: {remote_id} re-dialed — closing displaced conn");
            old.close(2u32.into(), b"replaced");
        }
    }
    if let Some(d) = *TEST_RACE {
        tokio::time::sleep(d).await;
    }
    if let Ok(mut b) = backlogs.lock() {
        if !b.get(&remote_id).is_some_and(|(s, _)| *s > seq) {
            b.insert(remote_id.clone(), (seq, queued.clone()));
        }
    }
    {
        let mut ls = links.lock().await;
        if !ls.get(&remote_id).is_some_and(|(s, _)| *s > seq) {
            ls.insert(remote_id.clone(), (seq, tx));
        }
    }
    {
        let mut r = world.lock().await;
        eprintln!("keeper: hi from {remote_id} ({})", who.name);
        let Some(outs) = r.on_link_hi(&remote_id, who, seq) else {
            drop(r);
            eprintln!("keeper: {remote_id} conn {seq} displaced before it registered");
            unregister(&remote_id, seq, &links, &conns, &backlogs).await;
            conn.close(2u32.into(), b"replaced");
            return;
        };
        r.set_source(&remote_id, &source);
        drop(r);
        route(outs, &links).await;
    }

    let (dead, mut dead_rx) = mpsc::unbounded_channel::<()>();
    let writer_id = remote_id.clone();
    let writer_seq = seq;
    tokio::spawn(async move {
        loop {
            let body = tokio::select! {
                b = rx.recv() => match b {
                    Some(b) => b,
                    None => break,
                },
                _ = kill.notified() => break,
            };
            let n = body.len() + 4;
            // A client that stops reading stalls `write_all` on flow
            // control, the stall timeout and the overflow kill both
            // end the link instead of letting the queue grow.
            if *TRACE {
                eprintln!("keeper: trace {writer_seq} tx> {}", frame_tag(&body));
            }
            let r = tokio::select! {
                r = tokio::time::timeout(WRITE_STALL, write_raw(&mut send, &body)) => r,
                _ = kill.notified() => break,
            };
            if *TRACE {
                eprintln!("keeper: trace {writer_seq} tx< {}", frame_tag(&body));
            }
            queued.fetch_sub(n, Ordering::Relaxed);
            match r {
                Ok(Ok(())) => {}
                // Can't happen (route encodes with `encode_bounded`),
                // nothing was written, so the stream is intact.
                Ok(Err(e @ WriteError::TooBig(_))) => {
                    eprintln!("keeper: frame to {writer_id} not sent: {e}");
                }
                Ok(Err(e)) => {
                    eprintln!("keeper: write to {writer_id} failed: {e}");
                    break;
                }
                Err(_) => {
                    eprintln!(
                        "keeper: {writer_id} stopped reading ({}s write stall) — dropping link",
                        WRITE_STALL.as_secs()
                    );
                    break;
                }
            }
        }
        let _ = dead.send(());
    });

    // Frame reads run on their own task feeding a channel: selecting
    // `read_frame` against `read_datagram` directly is unsound, a
    // datagram that wins the select drops the read mid-frame and the
    // next read lands inside the abandoned body (the stream desyncs
    // for good — a payload's bytes read as a giant declared length).
    enum In {
        Frame(Frame),
        Eof,
        Bad(ReadError),
    }
    let (frame_tx, mut frame_rx) = mpsc::channel::<In>(8);
    tokio::spawn(async move {
        loop {
            let item = match read_frame(&mut recv).await {
                Ok(Some(f)) => In::Frame(f),
                Ok(None) => In::Eof,
                Err(e) => In::Bad(e),
            };
            let last = matches!(item, In::Eof | In::Bad(_));
            if frame_tx.send(item).await.is_err() || last {
                return;
            }
        }
    });
    // A link that can't do datagrams keeps its stream, the arm is
    // disabled on the first transport-level failure.
    let mut dgram_dead = false;
    // Flood window per CONN, not per peer: a re-dial overlapping its
    // still-dying predecessor shares the remote_id, and two healthy
    // ~80f/s clients must not kick each other under one budget.
    // Token bucket: sustained cap is MAX_FRAME_RATE/s but a relink's
    // sync burst (hundreds of watch/serve requests) is legitimate
    // traffic — a fixed 1s window livelocked a thin holding ~650
    // rosters (burst → drop → resync → burst again).
    let burst = MAX_FRAME_RATE as f32 * 5.0;
    let mut rate_tokens = burst;
    let mut rate_at = std::time::Instant::now();
    let why = loop {
        tokio::select! {
            got = frame_rx.recv() => {
                let frame = match got {
                    Some(In::Frame(f)) => {
                        note_inbound();
                        if *TRACE {
                            let tag = serde_json::to_vec(&f).map(|b| frame_tag(&b)).unwrap_or_default();
                            eprintln!("keeper: trace {seq} rx {tag}");
                        }
                        f
                    }
                    Some(In::Eof) | None => break "stream eof",
                    Some(In::Bad(e)) => {
                        eprintln!("keeper: bad frame from {remote_id}: {e}");
                        break "bad frame";
                    }
                };
                // The peer already said `hi` (it's read before
                // registration now); a peer over the rate cap ends
                // the link.
                let mut r = world.lock().await;
                let now = std::time::Instant::now();
                rate_tokens = (rate_tokens
                    + now.duration_since(rate_at).as_secs_f32() * MAX_FRAME_RATE as f32)
                    .min(burst);
                rate_at = now;
                rate_tokens -= 1.0;
                if rate_tokens < 0.0 {
                    eprintln!("keeper: {remote_id} over {MAX_FRAME_RATE}f/s sustained — dropping link");
                    break "rate cap";
                }
                let outs = r.on_frame(&remote_id, frame);
                drop(r);
                route(outs, &links).await;
            }
            // Presence cursor Msgs, the world scopes each to the page's
            // subscribers; only links that said `hi` get relayed.
            dg = conn.read_datagram(), if !dgram_dead => {
                match dg {
                    Ok(bytes) => {
                        note_inbound();
                        // r[impl keeper.heartbeat.echo]
                        if bytes.as_ref() == b"k" {
                            let _ = conn.send_datagram(bytes::Bytes::from_static(b"k"));
                            continue;
                        }
                        let targets = world.lock().await.on_datagram(&remote_id, &bytes);
                        if !targets.is_empty() {
                            let cs = conns.lock().await;
                            for (id, b) in targets {
                                if let Some((_, c)) = cs.get(&id) {
                                    let _ = c.send_datagram(bytes::Bytes::from(b));
                                }
                            }
                        }
                    }
                    // Datagrams unsupported or the conn is gone, the
                    // stream half decides when the link is dead.
                    Err(_) => dgram_dead = true,
                }
            }
            _ = dead_rx.recv() => break "writer dead",
        }
    };
    let ours = unregister(&remote_id, seq, &links, &conns, &backlogs).await;
    // Our writer gave up (stall, overflow, write error), close the
    // conn so the client sees the drop now and re-dials.
    if why == "writer dead" {
        conn.close(3u32.into(), b"slow");
    }
    // Name the killer: the exit arm, plus the QUIC close reason when
    // the transport itself ended (TimedOut / closed-by-peer).
    eprintln!(
        "keeper: conn {remote_id} down ({why}): {:?}",
        conn.close_reason()
    );
    if *TRACE {
        eprintln!("keeper: trace {seq} down ({why}) ours={ours}");
    }
    // The world decides whether this leave counts: it ends the entry
    // only when this conn's `hi` made it. Testing `links` here instead
    // (the old `ours`) raced the replacement's registration: a teardown
    // that read `links` before the new conn wrote its slot, then left
    // after the new conn's `hi`, removed the live peer, and every frame
    // the device sent after that was denied "not connected".
    if let Some(d) = *TEST_RACE {
        tokio::time::sleep(d * 3).await;
    }
    // r[impl keeper.link.generation]
    let outs = world.lock().await.on_link_leave(&remote_id, seq);
    route(outs, &links).await;
}

/// Removes the slots conn `seq` installed for `remote_id`, and no other:
/// a replacement conn's slots carry a newer seq. Returns whether the
/// link slot was this conn's.
async fn unregister(remote_id: &str, seq: u64, links: &Links, conns: &Conns, backlogs: &Backlogs) -> bool {
    let ours = {
        let mut ls = links.lock().await;
        if ls.get(remote_id).is_some_and(|(s, _)| *s == seq) {
            ls.remove(remote_id);
            true
        } else {
            false
        }
    };
    {
        let mut cs = conns.lock().await;
        if cs.get(remote_id).is_some_and(|(s, _)| *s == seq) {
            cs.remove(remote_id);
        }
    }
    if let Ok(mut b) = backlogs.lock() {
        if b.get(remote_id).is_some_and(|(s, _)| *s == seq) {
            b.remove(remote_id);
        }
    }
    ours
}

/// Answer a JSEP signaling connection: receive the offer, send the answer,
/// drive str0m until the SCTP channel opens, then attach it to the
/// WebRTC transport under the peer's custom addr (their endpoint id).
async fn answer_jsep(
    conn: iroh::endpoint::Connection,
    remote_id: iroh::EndpointId,
    webrtc: Arc<WebRtcTransport>,
) {
    let (send, recv) = match conn.accept_bi().await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("keeper: JSEP accept_bi from {remote_id}: {e}");
            return;
        }
    };
    let mut sig = QuicSignaling::new(send, recv);
    match negotiate_dc_as_answerer(&mut sig).await {
        Ok(peer) => {
            if let Err(e) = webrtc.attach_data_channel(
                peer,
                custom_addr_from_opaque_data(remote_id.as_bytes()),
                AttachOptions::default(),
            ) {
                eprintln!("keeper: webrtc attach for {remote_id}: {e:#}");
            } else {
                eprintln!("keeper: webrtc channel up for {remote_id}");
            }
        }
        Err(e) => eprintln!("keeper: JSEP answer for {remote_id}: {e:#}"),
    }
}

/// Route `Out`s: `To::Peer` to that one link, `To::All` to every live
/// link (matching the web host's broadcast, the sender hears it too).
/// Frames are encoded here (`encode_bounded`: a frame over the
/// transport ceiling is logged and dropped, never sent). A link whose
/// queue would pass `LINK_QUEUE_CAP` is not reading. Its writer is
/// killed (the serve loop then tears the link down and runs
/// `on_leave`), and the queue never grows past the cap.
async fn route(outs: Vec<Out>, links: &Links) {
    if outs.is_empty() {
        return;
    }
    let mut links = links.lock().await;
    let mut slow: Vec<String> = Vec::new();
    for out in outs {
        let body = match encode_bounded(&out.frame) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("keeper: frame not sent: {e}");
                continue;
            }
        };
        match out.to {
            To::Peer(id) => {
                if let Some((_, tx)) = links.get(&id) {
                    if !tx.push(body) {
                        slow.push(id);
                    }
                }
            }
            To::Close(id) => {
                // Queue the frame (an `end`), then drop the sender,
                // the writer drains and exits, closing the connection
                // and running on_leave.
                if let Some((_, tx)) = links.get(&id) {
                    let _ = tx.push(body);
                }
                links.remove(&id);
            }
            To::All => {
                for (id, (_, tx)) in links.iter() {
                    if !tx.push(body.clone()) {
                        slow.push(id.clone());
                    }
                }
            }
        }
    }
    // `push` already armed each one's kill switch, the writer exits,
    // the serve loop tears the link down and runs `on_leave`.
    for id in slow {
        if let Some((_, tx)) = links.get(&id) {
            eprintln!(
                "keeper: {id} not reading — {} bytes queued, cap {LINK_QUEUE_CAP}; dropping link",
                tx.queued.load(Ordering::Relaxed)
            );
        }
    }
}

/// `--http` listener: `POST /__feedback` appends the app's feedback
/// note to `dir/feedback.jsonl`, `POST /__admin/seize` drops a held
/// name (header `x-admin-token` must equal KEEPER_ADMIN_TOKEN, unset
/// means the endpoint 404s entirely), and `POST /__billing/stripe`
/// takes Stripe's webhook (signature-verified against STRIPE_WHSEC).
/// Caddy routes only the site's /__feedback, /__keytrans and /__billing
/// here, the admin path stays localhost. Everything else 404s; keep-alive is
/// declined.
///
/// The listener also answers the standard.site verification routes
/// (`atproto.rs`): `GET /.well-known/site.standard.publication/p/HANDLE`
/// and `GET /p/HANDLE[/NAME]`. Caddy routes those two prefixes here.
async fn serve_http(
    addr: String,
    world: Arc<Mutex<World>>,
    dir: PathBuf,
    whsec: Option<String>,
    admtok: Option<String>,
) {
    use tokio::io::AsyncWriteExt;
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("keeper: http bind {addr}: {e}");
            return;
        }
    };
    println!(
        "keeper: http   http://{addr}/ — POST /__feedback, GET /__keytrans/head, GET /__keytrans/log, GET /__push/vapid, POST /__push/subscribe, /__mls/keypackage, /v1/fed/*, GET /.well-known/site.standard.publication/p/HANDLE, GET /p/HANDLE[/NAME]{}{}",
        if admtok.is_some() {
            ", /__admin/seize, /__admin/mint, /__admin/activity"
        } else {
            ""
        },
        if whsec.is_some() {
            ", /__billing/stripe"
        } else {
            ""
        }
    );
    let feedback = Arc::new(std::sync::Mutex::new(http::Feedback::new(&dir)));
    loop {
        let (mut sock, peer) = match listener.accept().await {
            Ok(s) => s,
            Err(_) => continue,
        };
        let world = world.clone();
        let dir = dir.clone();
        let feedback = feedback.clone();
        let whsec = whsec.clone();
        let admtok = admtok.clone();
        tokio::spawn(async move {
            // The whole request must arrive within READ_TIMEOUT (K-13):
            // a slow or silent client can't pin a task and its buffer.
            let Ok(Some(req)) =
                tokio::time::timeout(http::READ_TIMEOUT, read_request(&mut sock)).await
            else {
                let _ = sock
                    .write_all(b"HTTP/1.1 408 Request Timeout\r\ncontent-length: 0\r\n\r\n")
                    .await;
                drain_then_close(sock).await;
                return;
            };
            let req = match req {
                Ok(r) => r,
                Err(status) => {
                    let _ = sock.write_all(status.as_bytes()).await;
                    drain_then_close(sock).await;
                    return;
                }
            };
            let split = body_start(&req);
            let head = String::from_utf8_lossy(&req[..split]).into_owned();
            let body_bytes = &req[split..];
            let mut parts = head.split_whitespace();
            let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            const BAD: &[u8] = b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n";
            const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n";
            const WELL_KNOWN_PUB: &str = "/.well-known/site.standard.publication/p/";
            const CACHE_5M: &str = "cache-control: public, max-age=300\r\n";
            let route = path.split('?').next().unwrap_or("/");
            let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
            // Ephemeral per-session page tunnel control + inbound routing (`/v1/tunnel/*`, `/t/<slug>`).
            if route.starts_with("/v1/tunnel/") || route.starts_with("/t/") {
                if let Some(resp) = world
                    .lock()
                    .await
                    .tunnel_http(method, route, query, &head, body_bytes)
                {
                    let _ = sock.write_all(&resp.to_wire_bytes()).await;
                    return;
                }
            }
            // One more response header line, for the routes a shared
            // cache may keep. Empty for every other route.
            let mut extra = "";
            let (ctype, body) = match (method, route) {
                // standard.site verification (`atproto.rs`): the keeper
                // answers from handles, names and the person's `atproto`
                // channel object. A handle nobody shown holds, an
                // unpublished name and a person with no linked account
                // are all a plain 404.
                // r[impl atproto.verify.publication]
                ("GET", r) if r.starts_with(WELL_KNOWN_PUB) => {
                    let found = world.lock().await.atproto_publication(&r[WELL_KNOWN_PUB.len()..]);
                    let Some(uri) = found else {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    };
                    extra = CACHE_5M;
                    ("text/plain; charset=utf-8", uri.into_bytes())
                }
                // r[impl atproto.verify.document]
                ("GET", r) if r.starts_with("/p/") => {
                    let rest = &r["/p/".len()..];
                    let (handle, page) = rest.split_once('/').unwrap_or((rest, ""));
                    let found = {
                        let w = world.lock().await;
                        if page.is_empty() {
                            w.atproto_index(handle)
                        } else {
                            w.atproto_document(handle, page)
                        }
                    };
                    let Some(html) = found else {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    };
                    extra = CACHE_5M;
                    ("text/html; charset=utf-8", html.into_bytes())
                }
                ("GET", "/__keytrans/head") => {
                    let head = world.lock().await.keytrans_head();
                    (
                        "application/json",
                        serde_json::to_vec(&serde_json::json!({ "ok": true, "head": head })).unwrap_or_default(),
                    )
                }
                ("GET", "/__keytrans/log") => {
                    let since = query
                        .split('&')
                        .find_map(|p| p.strip_prefix("since=").and_then(|v| v.parse::<u64>().ok()))
                        .unwrap_or(0);
                    let (entries, head, more) = world.lock().await.keytrans_tail(since);
                    (
                        "application/json",
                        serde_json::to_vec(&serde_json::json!({ "ok": true, "since": since, "entries": entries, "head": head, "more": more }))
                            .unwrap_or_default(),
                    )
                }
                ("GET", "/__push/vapid") => match literate_keeper::push::vapid_load_or_create(&dir) {
                    Ok(v) => (
                        "application/json",
                        serde_json::to_vec(&serde_json::json!({ "ok": true, "publicKey": v.public })).unwrap_or_default(),
                    ),
                    Err(e) => (
                        "application/json",
                        serde_json::to_vec(&serde_json::json!({ "ok": false, "error": format!("vapid: {e}") })).unwrap_or_default(),
                    ),
                },
                ("POST", "/__push/subscribe") => {
                    let parsed = serde_json::from_slice::<literate_keeper::push::Subscribe>(body_bytes);
                    let agent = http::header(&head, "user-agent").unwrap_or("");
                    let out = match parsed {
                        Ok(req) => world
                            .lock()
                            .await
                            .push_subscribe(&req.page, &req.subscription, agent, &req.capability)
                            .map(|_| serde_json::json!({ "ok": true }))
                            .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e })),
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad subscription JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__push/unsubscribe") => {
                    let v = serde_json::from_slice::<serde_json::Value>(body_bytes).unwrap_or_default();
                    let endpoint = v["endpoint"].as_str().unwrap_or("");
                    let out = world
                        .lock()
                        .await
                        .push_unsubscribe(endpoint)
                        .map(|removed| serde_json::json!({ "ok": true, "removed": removed }))
                        .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e }));
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__mls/keypackage") => {
                    let parsed = serde_json::from_slice::<literate_keeper::mls::KeyPackageUpload>(body_bytes);
                    let out = match parsed {
                        Ok(req) => match literate_keeper::unb64(&req.package) {
                            Ok(package) => world
                                .lock()
                                .await
                                .mls_keypackage_put(&req.person, &package, &req.binding)
                                .map(|_| serde_json::json!({ "ok": true }))
                                .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e })),
                            Err(e) => serde_json::json!({ "ok": false, "error": format!("bad key package base64: {e}") }),
                        },
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad key package JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__mls/keypackage/fetch") => {
                    let parsed = serde_json::from_slice::<literate_keeper::mls::KeyPackageFetch>(body_bytes);
                    let out = match parsed {
                        Ok(req) => world
                            .lock()
                            .await
                            .mls_keypackage_take(&req.person)
                            .map(|served| {
                                let (row, inclusion) = served.unzip();
                                serde_json::json!({
                                    "ok": true,
                                    "package": row.as_ref().map(|r| literate_keeper::b64(&r.package)),
                                    "hash": row.as_ref().map(|r| r.hash.clone()),
                                    "binding": row.as_ref().and_then(|r| serde_json::from_str::<serde_json::Value>(&r.binding).ok()),
                                    "inclusion": inclusion,
                                })
                            })
                            .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e })),
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad key package fetch JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__mls/handshake") => {
                    let parsed = serde_json::from_slice::<literate_keeper::mls::HandshakeUpload>(body_bytes);
                    let out = match parsed {
                        Ok(req) => match (literate_keeper::unb64(&req.group), literate_keeper::unb64(&req.body)) {
                            (Ok(group), Ok(body)) => world
                                .lock()
                                .await
                                .mls_handshake_append(&req.person, &group, req.epoch, &body)
                                .map(|(row, duplicate)| serde_json::json!({
                                    "ok": true,
                                    "seq": row.seq,
                                    "kind": row.kind,
                                    "epoch": row.epoch,
                                    "hash": row.hash,
                                    "duplicate": duplicate,
                                }))
                                .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e })),
                            (Err(e), _) | (_, Err(e)) => serde_json::json!({ "ok": false, "error": format!("bad handshake base64: {e}") }),
                        },
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad handshake JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__mls/handshakes") => {
                    let parsed = serde_json::from_slice::<literate_keeper::mls::HandshakeFetch>(body_bytes);
                    let out = match parsed {
                        Ok(req) => match literate_keeper::unb64(&req.group) {
                            Ok(group) => world
                                .lock()
                                .await
                                .mls_handshakes_after(&group, req.since, req.limit)
                                .map(|(rows, state)| serde_json::json!({
                                    "ok": true,
                                    "rows": rows.iter().map(|row| serde_json::json!({
                                        "seq": row.seq,
                                        "kind": row.kind,
                                        "epoch": row.epoch,
                                        "sender": row.sender,
                                        "body": literate_keeper::b64(&row.body),
                                        "hash": row.hash,
                                        "at": row.at,
                                    })).collect::<Vec<_>>(),
                                    "state": { "epoch": state.epoch, "seq": state.seq },
                                }))
                                .unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e })),
                            Err(e) => serde_json::json!({ "ok": false, "error": format!("bad handshake group base64: {e}") }),
                        },
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad handshake fetch JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/__feedback") => {
                    // K-10: per-client rate, size-capped rotating file.
                    let ip = http::client_ip(peer.ip(), &head);
                    let r = feedback
                        .lock()
                        .map(|mut f| f.post(ip, body_bytes, billing::now_ms_pub()))
                        .unwrap_or(Err(http::FeedbackRefusal::Io));
                    match r {
                        Ok(()) => ("application/json", b"{\"ok\":true}".to_vec()),
                        Err(http::FeedbackRefusal::Malformed) => {
                            let _ = sock.write_all(BAD).await;
                            return;
                        }
                        Err(http::FeedbackRefusal::Rate) => {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 429 Too Many Requests\r\ncontent-length: 0\r\n\r\n",
                                )
                                .await;
                            return;
                        }
                        Err(http::FeedbackRefusal::Io) => {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\n\r\n",
                                )
                                .await;
                            return;
                        }
                    }
                }
                ("POST", "/__relay/access") => {
                    // The relay asks for each endpoint that connects to
                    // it, with the client address it saw. Only the
                    // relay on this box can reach the listener; Caddy
                    // proxies none of /__relay. r[impl keeper.relay.access]
                    let ep = http::header(&head, "x-iroh-nodeid").unwrap_or("").to_string();
                    let ip = http::header(&head, "x-iroh-client-addr").map(str::to_string);
                    let ok = world.lock().await.relay_access(&ep, ip.as_deref());
                    ("text/plain", if ok { b"true".to_vec() } else { b"false".to_vec() })
                }
                ("GET", "/__admin/activity") => {
                    // The operator dashboard's static shell. It carries no
                    // activity data; the JSON endpoint below stays tokened.
                    if admtok.is_none() {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    }
                    ("text/html; charset=utf-8", include_str!("activity.html").as_bytes().to_vec())
                }
                ("GET", "/__admin/activity.json") => {
                    // Global host activity is operator metadata: wrong or
                    // missing token is the same 404 as an unknown path.
                    let tok = http::header(&head, "x-admin-token").unwrap_or("");
                    if !admtok
                        .as_deref()
                        .is_some_and(|t| http::ct_eq(t.as_bytes(), tok.as_bytes()))
                    {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    }
                    let mut w = world.lock().await;
                    let stats = w.admin(admin::Req { by: String::new(), why: String::new(), cmd: admin::Cmd::Stats });
                    ("application/json", serde_json::to_vec(&stats).unwrap_or_default())
                }
                ("POST", "/__admin/seize") => {
                    // Disabled unless KEEPER_ADMIN_TOKEN armed the
                    // listener; wrong/missing token is a 404 like any
                    // unknown path, a blind probe learns nothing. The
                    // compare runs in constant time (K-13).
                    let tok = http::header(&head, "x-admin-token").unwrap_or("");
                    if !admtok
                        .as_deref()
                        .is_some_and(|t| http::ct_eq(t.as_bytes(), tok.as_bytes()))
                    {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    }
                    let name = serde_json::from_slice::<serde_json::Value>(body_bytes)
                        .ok()
                        .and_then(|v| v["name"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    // Bind before matching, a scrutinee guard lives
                    // through the arm body, so locking again inside it
                    // would deadlock holding the world mutex.
                    let seized = world.lock().await.seize(&name);
                    match seized {
                        Some(handle) => {
                            eprintln!("keeper: seized {handle}");
                            (
                                "application/json",
                                format!("{{\"ok\":true,\"handle\":\"{handle}\"}}").into_bytes(),
                            )
                        }
                        None => ("application/json", b"{\"ok\":false}".to_vec()),
                    }
                }
                ("POST", "/__admin/mint") => {
                    // Gated like seize: the admin token, compared in
                    // constant time, or a 404. Mints jacks from the
                    // keeper's own person to `person`, the only way
                    // jacks enter the ledger.
                    let tok = http::header(&head, "x-admin-token").unwrap_or("");
                    if !admtok
                        .as_deref()
                        .is_some_and(|t| http::ct_eq(t.as_bytes(), tok.as_bytes()))
                    {
                        let _ = sock.write_all(NOT_FOUND).await;
                        return;
                    }
                    let v =
                        serde_json::from_slice::<serde_json::Value>(body_bytes).unwrap_or_default();
                    let person = v["person"].as_str().unwrap_or("").to_string();
                    let amount = v["amount"].as_u64().unwrap_or(0);
                    let memo = v["memo"].as_str().unwrap_or("").to_string();
                    let minted = world.lock().await.mint(&person, amount, &memo);
                    match minted {
                        Ok(e) => {
                            eprintln!("keeper: minted {} jacks to {person}", e.tx.amount);
                            (
                                "application/json",
                                serde_json::to_vec(&serde_json::json!({ "ok": true, "id": e.tx.id, "seq": e.seq, "at": e.at }))
                                    .unwrap_or_default(),
                            )
                        }
                        Err(why) => (
                            "application/json",
                            serde_json::to_vec(&serde_json::json!({ "ok": false, "why": why }))
                                .unwrap_or_default(),
                        ),
                    }
                }
                ("POST", "/__billing/stripe") => {
                    let sig = http::header(&head, "stripe-signature").unwrap_or("");
                    // Verify first, an unsigned or badly-signed post
                    // is a 400 Stripe will retry, never a state write.
                    let ok = whsec.as_deref().is_some_and(|w| {
                        billing::verify_stripe_sig(w, sig, body_bytes, billing::now_ms_pub())
                    });
                    if !ok {
                        let _ = sock.write_all(BAD).await;
                        return;
                    }
                    match billing::handle_event(body_bytes) {
                        Some(ev) => {
                            let mut w = world.lock().await;
                            w.apply_billing(ev);
                            w.flush();
                            ("application/json", b"{\"ok\":true}".to_vec())
                        }
                        // Unknown event types still answer 200.
                        // Stripe retries anything else forever.
                        None => (
                            "application/json",
                            b"{\"ok\":true,\"ignored\":true}".to_vec(),
                        ),
                    }
                }
                ("OPTIONS", r) if r.starts_with("/v1/fed/") => {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 204 No Content\r\naccess-control-allow-origin: *\r\n\
                              access-control-allow-methods: GET, POST, OPTIONS\r\n\
                              access-control-allow-headers: content-type\r\n\
                              content-length: 0\r\nconnection: close\r\n\r\n",
                        )
                        .await;
                    return;
                }
                ("GET", "/v1/fed/status") => {
                    let out = world.lock().await.fed_status();
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("GET", "/v1/fed/account") => {
                    let acct = query
                        .split('&')
                        .find_map(|p| p.strip_prefix("account_id="));
                    let out = world.lock().await.fed_list_accounts(acct);
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/v1/fed/account") => {
                    let parsed = serde_json::from_slice::<literate_keeper::federation::AccountRecord>(body_bytes);
                    let out = match parsed {
                        Ok(rec) => serde_json::to_value(world.lock().await.fed_apply_account_record(&rec))
                            .unwrap_or_else(|_| serde_json::json!({ "ok": false, "error": "encode_error" })),
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad account record JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("GET", "/v1/fed/permit") => {
                    let out = world.lock().await.fed_list_permits();
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/v1/fed/permit") => {
                    let raw_val = serde_json::from_slice::<serde_json::Value>(body_bytes).unwrap_or_default();
                    let out = if raw_val["action"].as_str() == Some("revoke") {
                        let pid = raw_val["permit_id"].as_str().unwrap_or("");
                        match world.lock().await.fed_revoke_permit(pid) {
                            Ok(revoked) => serde_json::json!({ "ok": revoked, "permit_id": pid }),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }),
                        }
                    } else {
                        match serde_json::from_slice::<literate_keeper::federation::HostPermit>(body_bytes) {
                            Ok(permit) => match world.lock().await.fed_store_permit(&permit) {
                                Ok(()) => serde_json::json!({ "ok": true, "permit_id": permit.permit_id }),
                                Err(e) => serde_json::json!({ "ok": false, "error": e }),
                            },
                            Err(e) => serde_json::json!({ "ok": false, "error": format!("bad permit JSON: {e}") }),
                        }
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("GET", "/v1/fed/peering") => {
                    let out = world.lock().await.fed_get_peering();
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/v1/fed/peering") => {
                    let parsed = serde_json::from_slice::<literate_keeper::federation::PeeringUpdate>(body_bytes);
                    let out = match parsed {
                        Ok(upd) => world.lock().await.fed_update_peering(&upd),
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad peering JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                ("POST", "/v1/fed/deliver") => {
                    let parsed = serde_json::from_slice::<literate_keeper::federation::DeliveryRequest>(body_bytes);
                    let out = match parsed {
                        Ok(req) => match world.lock().await.fed_deliver(&req) {
                            Ok(receipt) => serde_json::json!({ "ok": true, "receipt": receipt }),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }),
                        },
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("bad delivery JSON: {e}") }),
                    };
                    ("application/json", serde_json::to_vec(&out).unwrap_or_default())
                }
                (m, _) if m != "GET" => {
                    let _ = sock
                        .write_all(b"HTTP/1.1 405 Method Not Allowed\r\ncontent-length: 0\r\n\r\n")
                        .await;
                    return;
                }
                _ => {
                    let _ = sock.write_all(NOT_FOUND).await;
                    return;
                }
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\n\
                 access-control-allow-origin: *\r\n{extra}connection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&body).await;
        });
    }
}

/// Read one request: the header block, then exactly `Content-Length`
/// body bytes. A declared length past `http::MAX_REQUEST` is refused
/// from the headers alone (413). Nothing is buffered for it. `None`
/// when the client hung up; `Err(status line)` for a refusal.
async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<Result<Vec<u8>, &'static str>> {
    use tokio::io::AsyncReadExt;
    const TOO_LARGE: &str = "HTTP/1.1 413 Payload Too Large\r\ncontent-length: 0\r\n\r\n";
    let mut req = Vec::new();
    let mut tmp = [0u8; 8192];
    let mut end: Option<usize> = None;
    while end.is_none_or(|e| req.len() < e) {
        let n = match sock.read(&mut tmp).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => n,
        };
        req.extend_from_slice(&tmp[..n]);
        if end.is_none() {
            if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&req[..i]);
                let len = http::content_length(&head).unwrap_or(0);
                if i + 4 + len > http::MAX_REQUEST {
                    return Some(Err(TOO_LARGE));
                }
                end = Some(i + 4 + len);
            }
        }
        if req.len() > http::MAX_REQUEST {
            return Some(Err(TOO_LARGE));
        }
    }
    req.truncate(end.unwrap_or(req.len()));
    Some(Ok(req))
}

/// A refused request's body may still be in flight — closing the
/// socket while the client is sending RSTs it and drops our status
/// mid-wire, so the reverse proxy reports a 502 instead of the
/// refusal. Half-close the write side, drain what's left (bounded,
/// a client that keeps streaming loses to the timeout), then hang up.
async fn drain_then_close(mut sock: tokio::net::TcpStream) {
    use tokio::io::AsyncWriteExt;
    let _ = sock.shutdown().await;
    let _ = tokio::time::timeout(
        http::READ_TIMEOUT,
        tokio::io::copy(&mut sock, &mut tokio::io::sink()),
    )
    .await;
}

/// Byte offset of the request body. Just past the `\r\n\r\n` that
/// ends the headers. 0 when the terminator never arrived.
fn body_start(req: &[u8]) -> usize {
    req.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(0, |i| i + 4)
}

#[cfg(test)]
mod tests {
    // r[verify keeper.watchdog.keep-live-links]
    #[test]
    fn watchdog_restarts_only_when_every_link_is_quiet() {
        let quiet = WATCHDOG_QUIET;
        let talking = std::time::Duration::from_secs(5);
        // Fewer than three misses never restarts.
        assert!(!watchdog_should_exit(2, quiet));
        // Three misses while links still deliver: overload, keep them.
        assert!(!watchdog_should_exit(3, talking));
        assert!(!watchdog_should_exit(9, talking));
        // Three misses and every link quiet: a dead attachment.
        assert!(watchdog_should_exit(3, quiet));
        // No link has ever spoken (a keeper nobody reached).
        assert!(watchdog_should_exit(3, std::time::Duration::MAX));
    }

    use super::*;
    use literate_keeper::Who;

    fn tmpdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("keeper-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// `keeper admin` reaches a running keeper through its socket, and
    /// a dir with no keeper runs the command itself under the lock.
    // r[verify keeper.admin]
    #[tokio::test]
    async fn admin_reaches_a_running_keeper_and_a_stopped_one() {
        // A unix socket path must fit in about 100 bytes; macOS's temp
        // dir is too deep for that.
        let dir = PathBuf::from("/tmp").join(format!("ka-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&dir).unwrap();
        let world = Arc::new(Mutex::new(World::open(&dir, "keeper").unwrap()));
        let sock = dir.join("admin.sock");
        tokio::spawn(serve_admin(sock.clone(), world.clone()));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let req = admin::Req {
            by: "t".into(),
            why: "t".into(),
            cmd: admin::Cmd::Ban { who: "ab".repeat(32) },
        };
        let (s2, r2) = (sock.clone(), req.clone());
        let ans = tokio::task::spawn_blocking(move || admin_ask(&s2, &r2)).await.unwrap().unwrap();
        assert_eq!(ans["ok"], true, "{ans}");
        assert!(world.lock().await.is_banned(&"ab".repeat(32)));
        // Stopped: no socket answers, the CLI opens the dir itself.
        drop(world);
        let _ = std::fs::remove_file(&sock);
        assert!(admin_ask(&sock, &req).is_none());
        let unban = admin::Req { cmd: admin::Cmd::Unban { who: "ab".repeat(32) }, ..req };
        let d2 = dir.clone();
        let ans = tokio::task::spawn_blocking(move || admin_offline(&d2, unban)).await.unwrap();
        assert_eq!(ans["ok"], true, "{ans}");
        assert_eq!(ans["offline"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use iroh::test_utils::test_transport::{TestNetwork, to_custom_addr};

    /// Same-process endpoints can't reach each other's UDP in this
    /// sandbox (loopback included): iroh's in-memory TestNetwork
    /// carries the QUIC datagrams over channels instead, leaving the
    /// TLS handshake — and its 0-RTT resumption — fully real.
    async fn mem_endpoint(network: &TestNetwork) -> iroh::Endpoint {
        let key = SecretKey::generate();
        let mem = network.create_transport(key.public()).unwrap();
        iroh::Endpoint::builder(presets::N0)
            .secret_key(key)
            .alpns(vec![ALPN.to_vec()])
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .add_custom_transport(mem)
            .bind()
            .await
            .unwrap()
    }

    fn mem_addr(id: iroh::EndpointId) -> EndpointAddr {
        EndpointAddr::from_parts(id, [TransportAddr::Custom(to_custom_addr(id))])
    }

    /// A datagram landing while the frame read is parked mid-body must
    /// not desync the stream. Before the read pump, `select!` dropped
    /// the mid-frame read and the next read took body bytes as a frame
    /// length: 'frame declares N bytes; ceiling is 16777216' with N
    /// decoded as payload ASCII, then the link died.
    #[tokio::test]
    async fn datagram_during_frame_read_does_not_desync() {
        let network = TestNetwork::new();
        let server = mem_endpoint(&network).await;
        let client = mem_endpoint(&network).await;

        let links: Links = Arc::new(Mutex::new(HashMap::new()));
        let conns: Conns = Arc::new(Mutex::new(HashMap::new()));
        let backlogs: Backlogs = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let dir = tmpdir();
        let world = Arc::new(Mutex::new(World::open(&dir, "keeper").unwrap()));

        // noq only buffers Initials until `accept` is polled and the
        // Incoming creates its connection — so the accept must be
        // driven concurrently with the dial, not sequenced after it.
        let server_id = server.id();
        tokio::spawn(async move {
            serve_conn(
                server.accept().await.unwrap(),
                links,
                conns,
                backlogs,
                world,
                None,
            )
            .await
        });
        let conn = client.connect(mem_addr(server_id), ALPN).await.unwrap();

        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        let hi = Frame::Hi {
            v: 5,
            who: Who {
                tab: "t".into(),
                name: "t".into(),
                hue: 0.0,
            },
            host: None,
            devnet: false,
            push: None,
            crypto: None,
        };
        write_raw(&mut send, &encode_bounded(&hi).unwrap())
            .await
            .unwrap();
        assert!(matches!(
            read_frame(&mut recv).await,
            Ok(Some(Frame::Hi { .. }))
        ));

        // Park the keeper's frame read mid-body, then deliver datagrams
        // into the gap — the exact interleave the old select loop lost.
        let ask = Frame::GetNames {
            person: "x".repeat(64),
            tag: None,
        };
        let body = encode_bounded(&ask).unwrap();
        let (head, tail) = body.split_at(body.len() / 2);
        send.write_all(&(body.len() as u32).to_be_bytes())
            .await
            .unwrap();
        send.write_all(head).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        for _ in 0..8 {
            let _ = conn.send_datagram(bytes::Bytes::from_static(b"k"));
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        send.write_all(tail).await.unwrap();

        // A desynced keeper has already dropped the conn; a still-well-
        // framed link must answer the next ask.
        write_raw(&mut send, &encode_bounded(&ask).unwrap())
            .await
            .unwrap();
        let f = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            read_frame(&mut recv),
        )
        .await;
        assert!(
            matches!(f, Ok(Ok(Some(Frame::Names { .. })))),
            "link desynced or closed: {f:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One slow beat: the keeper's keep-alive is 240 s, a link lives
    /// through 600 s of silence, and each relay we deploy waits longer
    /// than one beat before it pings a client.
    // r[verify keeper.heartbeat.lean]
    #[test]
    fn the_keeper_beat_is_slow_and_the_relays_wait_for_it() {
        assert_eq!(KEEPER_BEAT, std::time::Duration::from_secs(240));
        assert_eq!(CONN_MAX_IDLE, std::time::Duration::from_secs(600));
        assert!(CONN_MAX_IDLE >= KEEPER_BEAT * 2, "a link lives through two missed beats");
        for toml in [include_str!("../../deploy/relay.toml"), include_str!("../../deploy/vannevar/relay.toml")] {
            let secs: u64 = toml
                .lines()
                .find_map(|l| l.trim().strip_prefix("client_ping_secs"))
                .and_then(|r| r.trim_start_matches([' ', '=']).trim().parse().ok())
                .expect("client_ping_secs in the relay config");
            assert!(secs >= KEEPER_BEAT.as_secs(), "the relay pings after {secs} s");
        }
    }

    /// The client sets the pace of its heartbeat: a `k` datagram comes
    /// straight back, and the keeper sends none on its own.
    // r[verify keeper.heartbeat.echo]
    #[tokio::test]
    async fn heartbeat_k_is_answered_not_broadcast() {
        let network = TestNetwork::new();
        let server = mem_endpoint(&network).await;
        let client = mem_endpoint(&network).await;
        let links: Links = Arc::new(Mutex::new(HashMap::new()));
        let conns: Conns = Arc::new(Mutex::new(HashMap::new()));
        let backlogs: Backlogs = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let dir = tmpdir();
        let world = Arc::new(Mutex::new(World::open(&dir, "keeper").unwrap()));
        let server_id = server.id();
        tokio::spawn(async move {
            serve_conn(server.accept().await.unwrap(), links, conns, backlogs, world, None).await
        });
        let conn = client.connect(mem_addr(server_id), ALPN).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        let hi = Frame::Hi {
            v: 5,
            who: Who { tab: "t".into(), name: "t".into(), hue: 0.0 },
            host: None,
            devnet: false,
            push: None,
            crypto: None,
        };
        write_raw(&mut send, &encode_bounded(&hi).unwrap()).await.unwrap();
        assert!(matches!(read_frame(&mut recv).await, Ok(Some(Frame::Hi { .. }))));
        let quiet = tokio::time::timeout(std::time::Duration::from_secs(2), conn.read_datagram()).await;
        assert!(quiet.is_err(), "the keeper sent a datagram nobody asked for");
        conn.send_datagram(bytes::Bytes::from_static(b"k")).unwrap();
        let back = tokio::time::timeout(std::time::Duration::from_secs(5), conn.read_datagram())
            .await
            .expect("no answer to k")
            .unwrap();
        assert_eq!(back.as_ref(), b"k");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repeat dial ships `hi` inside the handshake (QUIC 0-RTT): the
    /// second conn from one endpoint converts via `into_0rtt`, its
    /// early stream carries `hi`, the keeper's own `hi` answers before
    /// the handshake resolves, and the peer registers only after the
    /// handshake authenticates its id.
    #[tokio::test]
    async fn hi_rides_0rtt_on_a_repeat_dial() {
        let network = TestNetwork::new();
        let server = mem_endpoint(&network).await;
        let client = mem_endpoint(&network).await;

        let links: Links = Arc::new(Mutex::new(HashMap::new()));
        let conns: Conns = Arc::new(Mutex::new(HashMap::new()));
        let backlogs: Backlogs = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let dir = tmpdir();
        let world = Arc::new(Mutex::new(World::open(&dir, "keeper").unwrap()));

        let hi = || Frame::Hi {
            v: 5,
            who: Who {
                tab: "t".into(),
                name: "t".into(),
                hue: 0.0,
            },
            host: None,
            devnet: false,
            push: None,
            crypto: None,
        };

        // noq only buffers Initials until `accept` is polled — run a
        // concurrent accept loop so both dials' handshakes can start.
        let server_id = server.id();
        {
            let links = links.clone();
            let conns = conns.clone();
            let backlogs = backlogs.clone();
            let world = world.clone();
            tokio::spawn(async move {
                while let Some(incoming) = server.accept().await {
                    tokio::spawn(serve_conn(
                        incoming,
                        links.clone(),
                        conns.clone(),
                        backlogs.clone(),
                        world.clone(),
                        None,
                    ));
                }
            });
        }

        // First dial: a full handshake seeds the client's resumption
        // ticket cache (iroh keeps it in the endpoint's TLS config).
        {
            let conn = client.connect(mem_addr(server_id), ALPN).await.unwrap();
            let (mut send, mut recv) = conn.open_bi().await.unwrap();
            write_raw(&mut send, &encode_bounded(&hi()).unwrap())
                .await
                .unwrap();
            assert!(matches!(
                read_frame(&mut recv).await,
                Ok(Some(Frame::Hi { .. }))
            ));
            // The resumption ticket arrives in a NewSessionTicket
            // just after the handshake — give the endpoint a beat to
            // file it before the second dial looks for it.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            conn.close(0u32.into(), b"bye");
        }

        // Second dial: `into_0rtt` must succeed — the ticket is cached —
        // and the `hi` write goes out as early data.
        let zconn = client
            .connect_with_opts(
                mem_addr(server_id),
                ALPN,
                iroh::endpoint::ConnectOptions::new(),
            )
            .await
            .unwrap()
            .into_0rtt()
            .expect("a repeat dial must be 0-RTT-capable");
        let (mut send, mut recv) = zconn.open_bi().await.unwrap();
        write_raw(&mut send, &encode_bounded(&hi()).unwrap())
            .await
            .unwrap();
        // The keeper's `hi` answers before our handshake resolves —
        // the stream was live early in both directions.
        assert!(matches!(
            tokio::time::timeout(std::time::Duration::from_secs(10), read_frame(&mut recv)).await,
            Ok(Ok(Some(Frame::Hi { .. })))
        ));
        match zconn.handshake_completed().await.unwrap() {
            iroh::endpoint::ZeroRttStatus::Accepted(_) => {}
            iroh::endpoint::ZeroRttStatus::Rejected(_) => {
                panic!("keeper rejected the early data")
            }
        }
        // Settled, the link is fully live: an ask gets its answer.
        let ask = Frame::GetNames {
            person: "x".repeat(64),
            tag: None,
        };
        write_raw(&mut send, &encode_bounded(&ask).unwrap())
            .await
            .unwrap();
        assert!(matches!(
            tokio::time::timeout(std::time::Duration::from_secs(10), read_frame(&mut recv)).await,
            Ok(Ok(Some(Frame::Names { .. })))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The filesystem holding `dir` as (size, free) bytes: what an
/// unprivileged process may still write (`f_bavail`), not the root
/// reserve.
#[cfg(unix)]
fn disk_space(dir: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `st` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let unit = st.f_frsize as u64;
    Some((st.f_blocks as u64 * unit, st.f_bavail as u64 * unit))
}
#[cfg(not(unix))]
fn disk_space(_dir: &std::path::Path) -> Option<(u64, u64)> {
    None
}
