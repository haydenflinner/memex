//! Endpoints built by `literate_netpaths::builder` publish to and resolve
//! from the discovery server they are given, and never ask number 0's.
//!
//! Every hostname an endpoint dials (a relay, a pkarr server, a DNS
//! address lookup origin) goes through its DNS resolver first. Here the
//! resolver is a stub on loopback that records every name it is asked
//! and answers REFUSED. The relay and the discovery server are on
//! loopback IPs, so a clean run asks the stub nothing. Any lookup of
//! `dns.iroh.link`, `*.relay.n0.iroh.link` or the staging names would
//! show up in the record and fail the test.

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use iroh::{
    dns::DnsResolver,
    endpoint::Builder,
    test_utils::run_relay_server,
    tls::CaTlsConfig,
    EndpointAddr, SecretKey, TransportAddr,
};
use literate_netpaths::{builder, parse_discovery};
use tokio::net::UdpSocket;

const ALPN: &[u8] = b"lit/netpaths-test/1";

/// A DNS server that answers every query REFUSED and keeps the names.
async fn dns_recorder() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = sock.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        let mut buf = [0u8; 1500];
        while let Ok((n, from)) = sock.recv_from(&mut buf).await {
            if n < 12 {
                continue;
            }
            log.lock().unwrap().push(qname(&buf[12..n]));
            // Same id and question, QR=1, RCODE=5 (REFUSED).
            let mut resp = buf[..n].to_vec();
            resp[2] = 0x80 | (resp[2] & 0x01);
            resp[3] = 0x05;
            let _ = sock.send_to(&resp, from).await;
        }
    });
    (addr, seen)
}

/// The first question's name, dotted.
fn qname(mut q: &[u8]) -> String {
    let mut labels = Vec::new();
    while let Some((&len, rest)) = q.split_first() {
        let len = len as usize;
        if len == 0 || len > rest.len() {
            break;
        }
        labels.push(String::from_utf8_lossy(&rest[..len]).into_owned());
        q = &rest[len..];
    }
    labels.join(".")
}

/// nina.family's discovery server: the real `iroh-dns-server` binary
/// (built from the vendored `deps/iroh` with its own lock, the same
/// recipe deploy/README.md 2b ships) on the deployed
/// `host/deploy/discovery.toml`, with its listeners moved to free
/// loopback ports, its store in a scratch dir and metrics off. Running
/// the deployed file also proves the server accepts it.
struct Discovery {
    url: String,
    dir: std::path::PathBuf,
    _proc: tokio::process::Child,
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

async fn discovery_server() -> Discovery {
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let bin = host.join("../deps/iroh/target/debug/iroh-dns-server");
    assert!(
        bin.exists(),
        "no {}: cd deps/iroh && ../../tools/build-lock cargo build --bin iroh-dns-server",
        bin.display()
    );
    let mut toml = std::fs::read_to_string(host.join("deploy/discovery.toml")).unwrap();
    let dir = std::env::temp_dir().join(format!("netpaths-disc-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let (http, dns) = (free_port(), free_port());
    for (from, to) in [
        ("port = 8480", format!("port = {http}")),
        ("port = 5300", format!("port = {dns}")),
        ("data_dir = \"/var/lib/nina-discovery\"", format!("data_dir = {:?}", dir.join("data"))),
        ("bind_addr = \"127.0.0.1:9117\"", "disabled = true".to_string()),
    ] {
        assert!(toml.contains(&from), "deploy/discovery.toml lost {from:?}");
        toml = toml.replace(from, &to);
    }
    let conf = dir.join("discovery.toml");
    std::fs::write(&conf, toml).unwrap();
    let proc = tokio::process::Command::new(&bin)
        .arg("--config")
        .arg(&conf)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, http)).await.is_ok() {
            return Discovery { url: format!("http://127.0.0.1:{http}/pkarr"), dir, _proc: proc };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("iroh-dns-server never listened on {http} with the deployed config");
}

fn rand_suffix() -> String {
    SecretKey::generate().public().to_string()[..8].to_string()
}

/// Poll our server until it holds `id`'s record.
async fn published(url: &str, id: iroh::EndpointId) -> bool {
    let z32 = id.to_z32();
    let host = url.trim_start_matches("http://").split('/').next().unwrap().to_string();
    for _ in 0..100 {
        if let Ok(mut s) = tokio::net::TcpStream::connect(&host).await {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let req = format!("GET /pkarr/{z32} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
            if s.write_all(req.as_bytes()).await.is_ok() {
                let mut buf = Vec::new();
                let _ = s.read_to_end(&mut buf).await;
                if buf.starts_with(b"HTTP/1.1 200") {
                    return true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

fn with_test_bits(b: Builder, dns: SocketAddr) -> Builder {
    b.dns_resolver(DnsResolver::with_nameserver(dns))
        // The test relay's cert is self-signed.
        .ca_tls_config(CaTlsConfig::insecure_skip_verify())
        .alpns(vec![ALPN.to_vec()])
}

// r[verify net.paths.discovery]
// r[verify net.paths.relay]
#[tokio::test(flavor = "multi_thread")]
async fn publish_and_resolve_go_to_our_discovery_server_only() {
    let (dns, asked) = dns_recorder().await;
    let (_map, relay_url, _relay) = run_relay_server().await.unwrap();
    let disc = discovery_server().await;
    let pkarr_url = disc.url.clone();
    let discovery = parse_discovery(&pkarr_url).unwrap();

    let a_key = SecretKey::generate();
    let a = with_test_bits(builder(Some(relay_url.clone()), discovery.clone()), dns)
        .secret_key(a_key)
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), a.online())
        .await
        .expect("A reaches its relay");
    // Published: our discovery server now holds A's record.
    assert!(published(&pkarr_url, a.id()).await, "A's record reaches our discovery server");

    let b = with_test_bits(builder(Some(relay_url.clone()), discovery), dns)
        .bind()
        .await
        .unwrap();
    // Resolved: B knows only A's id. The address comes from our server.
    let accept = tokio::spawn({
        let a = a.clone();
        async move {
            let inc = a.accept().await.expect("an incoming conn");
            inc.await.expect("A accepts")
        }
    });
    let conn = tokio::time::timeout(Duration::from_secs(30), b.connect(EndpointAddr::new(a.id()), ALPN))
        .await
        .expect("dial by bare id finishes")
        .expect("B dials A by bare id through our discovery server");
    assert_eq!(conn.remote_id(), a.id());
    let got = tokio::time::timeout(Duration::from_secs(10), accept).await.unwrap().unwrap();
    assert_eq!(got.remote_id(), b.id());

    // Every home relay is ours.
    for ep in [&a, &b] {
        for t in ep.addr().addrs.iter() {
            if let TransportAddr::Relay(u) = t {
                assert_eq!(u, &relay_url, "a relay that is not ours: {u}");
            }
        }
    }
    let asked = asked.lock().unwrap().clone();
    assert!(asked.is_empty(), "the endpoints asked DNS for {asked:?}");
}

// r[verify net.paths.discovery]
// r[verify net.paths.relay]
#[tokio::test(flavor = "multi_thread")]
async fn no_config_means_no_relay_and_no_lookup() {
    let (dns, asked) = dns_recorder().await;
    let ep = with_test_bits(builder(None, None), dns).bind().await.unwrap();
    assert!(
        !ep.addr().addrs.iter().any(|t| matches!(t, TransportAddr::Relay(_))),
        "no relay configured, but the endpoint has one: {:?}",
        ep.addr()
    );
    // A bare id with no address lookup fails at once, it asks nobody.
    let peer = SecretKey::generate().public();
    let r = tokio::time::timeout(Duration::from_secs(10), ep.connect(EndpointAddr::new(peer), ALPN)).await;
    assert!(matches!(r, Ok(Err(_))), "a bare-id dial without discovery must fail fast");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let asked = asked.lock().unwrap().clone();
    assert!(asked.is_empty(), "the endpoint asked DNS for {asked:?}");
}

/// No host crate builds an endpoint from iroh's n0 defaults, and no web
/// source names an n0 host. The runtime tests above cover the builder;
/// this keeps a new call site from going around it.
// r[verify net.paths.relay]
// r[verify net.paths.discovery]
#[test]
fn no_source_reaches_for_n0() {
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let banned_rs = [
        "presets::N0",
        "N0DisableRelay",
        "n0_dns(",
        "RelayMode::Default",
        "RelayMode::Staging",
        "default_relay_mode",
    ];
    let banned_web = ["iroh.link", "n0.computer"];
    let mut hits = Vec::new();
    let mut walk = vec![host.to_path_buf()];
    while let Some(dir) = walk.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if name.starts_with("target") || name == "node_modules" || name.starts_with('.') || name == "pkg" || name.starts_with("pkg-") || name.starts_with("dist") || name == "vendor" {
                    continue;
                }
                walk.push(p);
                continue;
            }
            // This file names the banned strings on purpose.
            if p.ends_with("netpaths/tests/paths.rs") {
                continue;
            }
            let banned: &[&str] = match p.extension().and_then(|x| x.to_str()) {
                Some("rs") => &banned_rs,
                Some("ts" | "svelte") if p.components().any(|c| c.as_os_str() == "src") => &banned_web,
                _ => continue,
            };
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            for (i, line) in text.lines().enumerate() {
                // Code only: a comment may say what it replaced.
                let t = line.trim_start();
                if t.starts_with("//") || t.starts_with("///") || t.starts_with('*') {
                    continue;
                }
                for b in banned {
                    if line.contains(b) {
                        hits.push(format!("{}:{}: {b}", p.display(), i + 1));
                    }
                }
            }
        }
    }
    assert!(hits.is_empty(), "n0 defaults still referenced:\n{}", hits.join("\n"));
}
