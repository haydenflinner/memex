//! The mesh end to end on one machine: two iroh endpoints on a local
//! test relay, a host that publishes echo services, and a dialer that
//! reaches them directly, through SOCKS5, through HTTP CONNECT and
//! through a localhost forward.

use iroh::{test_utils::run_relay_server, tls::CaTlsConfig, Endpoint, RelayUrl};
use literate_seal::keycard::{self, Grant};
use literate_seal::roster::Role;
use prima_tunnel::flows::Limits;
use prima_tunnel::front;
use prima_tunnel::gate::{Directory, KeycardsOnly};
use prima_tunnel::mesh::{self, AccountGate, DialError, Dialer, Host};
use prima_tunnel::registry::parse_services;
use prima_tunnel::route::Route;
use prima_tunnel::wire::{Status, ALPN};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

const SECRET: &str = "mesh-loopback-test-root-secret";

async fn echo_tcp() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    addr
}

async fn echo_udp() -> SocketAddr {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = s.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = s.recv_from(&mut buf).await {
            let _ = s.send_to(&buf[..n], from).await;
        }
    });
    addr
}

/// A port with nothing listening on it.
async fn closed_port() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    l.local_addr().unwrap()
}

fn grant(id: &str, scope: &str, fx: &str) -> Grant {
    let now = mesh::now_ms();
    Grant {
        id: id.into(),
        parent: String::new(),
        label: "loopback".into(),
        scope: scope.into(),
        powers: "read".into(),
        delegate: true,
        ttl: "24h".into(),
        exp: now + 3_600_000,
        fx: fx.into(),
        budget: 0,
        guard: String::new(),
        iat: now,
    }
}

fn key(id: &str, scope: &str, fx: &str) -> String {
    keycard::mint(SECRET, &grant(id, scope, fx)).unwrap()
}

async fn endpoint(relay: &RelayUrl) -> Endpoint {
    let ep = literate_netpaths::builder(Some(relay.clone()), None)
        // The test relay's certificate is self-signed.
        .ca_tls_config(CaTlsConfig::insecure_skip_verify())
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), ep.online())
        .await
        .expect("the endpoint reaches the test relay");
    ep
}

/// Maps one endpoint to `maya`, who can view `ops/echo`.
struct OneMember {
    endpoint: String,
}

impl Directory for OneMember {
    fn person_of(&self, endpoint: &str) -> Option<String> {
        (endpoint == self.endpoint).then(|| "maya".to_string())
    }
    fn role_on(&self, path: &str, person: &str) -> Option<Role> {
        (path == "ops/echo" && person == "maya").then_some(Role::Read)
    }
}

struct Net {
    gate: Arc<AccountGate>,
    host: Arc<Host>,
    host_ep: Endpoint,
    dial_ep: Endpoint,
    tcp: SocketAddr,
}

impl Net {
    fn dialer(&self, keycard: &str) -> Arc<Dialer> {
        let peers: BTreeMap<String, iroh::EndpointAddr> =
            [("host".to_string(), self.host_ep.addr())].into();
        Arc::new(Dialer::new(
            self.dial_ep.clone(),
            peers,
            Some("host".into()),
            keycard.into(),
            &Limits::default(),
        ))
    }
}

/// The relay lives as long as the second value.
async fn net(limits: Limits, circle: bool) -> (Net, impl Sized) {
    let (_map, relay_url, relay) = run_relay_server().await.unwrap();
    let tcp = echo_tcp().await;
    let udp = echo_udp().await;
    let closed = closed_port().await;
    let page = format!(
        "```data\nmesh_services\nname,proto,target,page\necho,tcp,{tcp},ops/echo\nuecho,udp,{udp},ops/echo\nclosed,tcp,{closed},ops/echo\nsecret,tcp,{tcp},ops/vault\n```\n"
    );
    let registry = parse_services(&page, "ops/services").unwrap();
    let host_ep = endpoint(&relay_url).await;
    let dial_ep = endpoint(&relay_url).await;
    let directory: Box<dyn Directory + Send + Sync> = if circle {
        Box::new(OneMember {
            endpoint: dial_ep.id().to_string(),
        })
    } else {
        Box::new(KeycardsOnly)
    };
    let gate = Arc::new(AccountGate::new(SECRET.into(), BTreeSet::new(), directory));
    let host = Arc::new(Host::new(registry, Box::new(gate.clone()), limits));
    tokio::spawn(mesh::serve(host_ep.clone(), host.clone()));
    (
        Net {
            gate,
            host,
            host_ep,
            dial_ep,
            tcp,
        },
        relay,
    )
}

fn route(service: &str) -> Route {
    Route {
        peer: "host".into(),
        service: service.into(),
    }
}

async fn echo_round<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    s: &mut S,
    msg: &[u8],
) {
    s.write_all(msg).await.unwrap();
    let mut got = vec![0u8; msg.len()];
    tokio::time::timeout(Duration::from_secs(10), s.read_exact(&mut got))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, msg);
}

fn refused(r: Result<impl Sized, DialError>) -> Status {
    match r {
        Ok(_) => panic!("the dial was admitted"),
        Err(e) => e.status().unwrap_or_else(|| panic!("no reply status: {e}")),
    }
}

// r[verify mesh.admit.keycard]
// r[verify mesh.dial.inapp]
#[tokio::test(flavor = "multi_thread")]
async fn a_keycard_opens_its_service_by_name() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "page:ops/echo", "net"));
    let mut s = d.connect_name("echo.host.mesh").await.unwrap();
    echo_round(&mut s, b"hello over the mesh").await;
    let mut s = d.connect_name("echo.mesh").await.unwrap();
    echo_round(&mut s, b"default peer").await;
    assert_eq!(
        refused(d.dial_tcp(&route("secret")).await),
        Status::Forbidden,
        "ops/vault is out of scope"
    );
    assert_eq!(
        refused(d.dial_tcp(&route("nope")).await),
        Status::UnknownService
    );
    assert_eq!(
        refused(d.dial_tcp(&route("closed")).await),
        Status::Unreachable
    );
    assert!(matches!(
        d.connect_name("example.com").await,
        Err(DialError::Route(_))
    ));
}

// r[verify mesh.admit.keycard]
#[tokio::test(flavor = "multi_thread")]
async fn no_net_no_key_and_revoked_keys_are_refused() {
    let (n, _relay) = net(Limits::default(), false).await;
    let pure = n.dialer(&key("k1", "all", ""));
    assert_eq!(
        refused(pure.dial_tcp(&route("echo")).await),
        Status::Forbidden
    );
    let none = n.dialer("");
    assert_eq!(
        refused(none.dial_tcp(&route("echo")).await),
        Status::Forbidden
    );
    let good = n.dialer(&key("k2", "all", "net"));
    let mut s = good.dial_tcp(&route("echo")).await.unwrap();
    echo_round(&mut s, b"before revocation").await;
    n.gate.revoked.write().unwrap().insert("k2".into());
    assert_eq!(
        refused(good.dial_tcp(&route("echo")).await),
        Status::Forbidden,
        "the next open sees the revocation"
    );
}

// r[verify mesh.admit.circle]
#[tokio::test(flavor = "multi_thread")]
async fn a_circle_member_needs_no_keycard() {
    let (n, _relay) = net(Limits::default(), true).await;
    let d = n.dialer("");
    let mut s = d.dial_tcp(&route("echo")).await.unwrap();
    echo_round(&mut s, b"member").await;
    assert_eq!(
        refused(d.dial_tcp(&route("secret")).await),
        Status::Forbidden,
        "maya has no role on ops/vault"
    );
}

// r[verify mesh.mux.streams]
#[tokio::test(flavor = "multi_thread")]
async fn many_flows_share_one_connection() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let mut tasks = Vec::new();
    for i in 0..16u8 {
        let d = d.clone();
        tasks.push(tokio::spawn(async move {
            let mut s = d.dial_tcp(&route("echo")).await.unwrap();
            let msg: Vec<u8> = (0..64 * 1024).map(|j| (j as u8) ^ i).collect();
            echo_round(&mut s, &msg).await;
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
}

// r[verify mesh.mux.backpressure]
#[tokio::test(flavor = "multi_thread")]
async fn a_full_peer_gets_busy() {
    let limits = Limits {
        streams_per_peer: 1,
        ..Limits::default()
    };
    let (n, _relay) = net(limits, false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let mut first = d.dial_tcp(&route("echo")).await.unwrap();
    echo_round(&mut first, b"holding the only slot").await;
    assert_eq!(refused(d.dial_tcp(&route("echo")).await), Status::Busy);
    first.shutdown().await.unwrap();
    drop(first);
    // The slot comes back once the host sees the flow end.
    let mut ok = false;
    for _ in 0..50 {
        if let Ok(mut s) = d.dial_tcp(&route("echo")).await {
            echo_round(&mut s, b"slot back").await;
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ok, "the slot never came back");
}

// r[verify mesh.mux.datagram]
#[tokio::test(flavor = "multi_thread")]
async fn udp_flows_ride_datagrams() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let mut f = d.dial_udp(&route("uecho")).await.unwrap();
    let mut got = None;
    for _ in 0..20 {
        assert!(f.tx.send(b"ping"));
        if let Ok(Some(p)) = tokio::time::timeout(Duration::from_millis(250), f.rx.recv()).await {
            got = Some(p);
            break;
        }
    }
    assert_eq!(got.as_deref(), Some(&b"ping"[..]));
    assert_eq!(
        refused(d.dial_udp(&route("echo")).await),
        Status::BadFrame,
        "echo carries tcp"
    );
}

// r[verify mesh.proxy.socks5]
#[tokio::test(flavor = "multi_thread")]
async fn socks5_reaches_mesh_names_only() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let l = front::bind_loopback("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let proxy = l.local_addr().unwrap();
    tokio::spawn(front::socks5(l, d));
    let socks = |name: &'static str| async move {
        let mut c = TcpStream::connect(proxy).await.unwrap();
        c.write_all(&[5, 1, 0]).await.unwrap();
        let mut m = [0u8; 2];
        c.read_exact(&mut m).await.unwrap();
        assert_eq!(m, [5, 0]);
        let mut req = vec![5, 1, 0, 3, name.len() as u8];
        req.extend_from_slice(name.as_bytes());
        req.extend_from_slice(&80u16.to_be_bytes());
        c.write_all(&req).await.unwrap();
        let mut rep = [0u8; 10];
        c.read_exact(&mut rep).await.unwrap();
        (c, rep[1])
    };
    let (mut c, code) = socks("echo.host.mesh").await;
    assert_eq!(code, 0);
    echo_round(&mut c, b"through socks").await;
    let (_, code) = socks("example.com").await;
    assert_eq!(code, 2, "not allowed by ruleset");
}

// r[verify mesh.proxy.connect]
#[tokio::test(flavor = "multi_thread")]
async fn http_connect_reaches_mesh_names_only() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let l = front::bind_loopback("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let proxy = l.local_addr().unwrap();
    tokio::spawn(front::http_connect(l, d));
    let head = |host: &'static str| async move {
        let mut c = TcpStream::connect(proxy).await.unwrap();
        c.write_all(format!("CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut got = Vec::new();
        while !got.ends_with(b"\r\n\r\n") {
            let mut b = [0u8; 1];
            if c.read(&mut b).await.unwrap() == 0 {
                break;
            }
            got.push(b[0]);
        }
        (c, String::from_utf8(got).unwrap())
    };
    let (mut c, status) = head("echo.host.mesh:443").await;
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    echo_round(&mut c, b"through connect").await;
    let (_, status) = head("example.com:443").await;
    assert!(status.starts_with("HTTP/1.1 403"), "{status}");
    let (_, status) = head("nope.host.mesh:443").await;
    assert!(status.starts_with("HTTP/1.1 404"), "{status}");
}

// r[verify mesh.proxy.loopback]
// r[verify mesh.dial.inapp]
#[tokio::test(flavor = "multi_thread")]
async fn a_forward_gives_std_net_code_a_local_port() {
    let (n, _relay) = net(Limits::default(), false).await;
    let d = n.dialer(&key("k1", "all", "net"));
    let (addr, _task) = front::local_port(route("echo"), d).await.unwrap();
    assert!(addr.ip().is_loopback());
    // Code that knows only std::net connects to a plain local port.
    let got = tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(b"std::net").unwrap();
        let mut got = [0u8; 8];
        s.read_exact(&mut got).unwrap();
        got
    })
    .await
    .unwrap();
    assert_eq!(&got, b"std::net");
    assert!(front::bind_loopback("0.0.0.0:0".parse().unwrap())
        .await
        .is_err());
    let _ = (&n.host, n.tcp);
}
