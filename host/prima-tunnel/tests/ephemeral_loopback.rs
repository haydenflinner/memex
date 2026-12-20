//! Loopback end-to-end test for ephemeral reverse pre-named invites,
//! one-time 5-minute QR tokens, sleep/wake endpoint rebinding, and Keycard
//! enforcement over real `iroh` endpoints in `prima-tunnel`.

use iroh::{test_utils::run_relay_server, tls::CaTlsConfig, Endpoint, RelayUrl};
use literate_seal::keycard::{self, Grant};
use prima_tunnel::ephemeral::{InviteError, ReverseInviteStore, ONE_TIME_QR_TTL_MS};
use prima_tunnel::flows::Limits;
use prima_tunnel::gate::KeycardsOnly;
use prima_tunnel::mesh::{self, AccountGate, Dialer, Host};
use prima_tunnel::registry::parse_services;
use prima_tunnel::wire::{Status, ALPN};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const SECRET: &str = "ephemeral-loopback-root-secret";

async fn tagged_responder(tag: &'static [u8]) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let mut reply = tag.to_vec();
                reply.extend_from_slice(&buf[..n]);
                let _ = sock.write_all(&reply).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    addr
}

async fn relay_endpoint(relay: &RelayUrl) -> Endpoint {
    let ep = literate_netpaths::builder(Some(relay.clone()), None)
        .ca_tls_config(CaTlsConfig::insecure_skip_verify())
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), ep.online())
        .await
        .expect("endpoint reaches loopback relay");
    ep
}

fn mint_key(id: &str, scope: &str, fx: &str) -> String {
    let now = mesh::now_ms();
    let grant = Grant {
        id: id.into(),
        parent: String::new(),
        label: "ephemeral-tunnel".into(),
        scope: scope.into(),
        powers: "read".into(),
        delegate: false,
        ttl: "24h".into(),
        exp: now + 3_600_000,
        fx: fx.into(),
        budget: 0,
        guard: String::new(),
        iat: now,
    };
    keycard::mint(SECRET, &grant).unwrap()
}

async fn spawn_mesh_host(
    relay_url: &RelayUrl,
    target: SocketAddr,
    revoked: BTreeSet<String>,
) -> (Endpoint, Arc<AccountGate>) {
    let page = format!(
        "```data\nmesh_services\nname,proto,target,page\nhook,tcp,{target},parts/tunnel\n```\n"
    );
    let registry = parse_services(&page, "parts/tunnel").unwrap();
    let ep = relay_endpoint(relay_url).await;
    let gate = Arc::new(AccountGate::new(
        SECRET.into(),
        revoked,
        Box::new(KeycardsOnly),
    ));
    let host = Arc::new(Host::new(registry, Box::new(gate.clone()), Limits::default()));
    tokio::spawn(mesh::serve(ep.clone(), host));
    (ep, gate)
}

async fn round_trip(dialer: &Dialer, service_host: &str, payload: &[u8]) -> Vec<u8> {
    let mut stream = dialer.connect_name(service_host).await.unwrap();
    stream.write_all(payload).await.unwrap();
    let _ = stream.shutdown().await;
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut out))
        .await
        .unwrap()
        .unwrap();
    out
}

// r[verify tunnel.ephemeral.keycard]
// r[verify tunnel.ephemeral.invite]
// r[verify tunnel.ephemeral.routing]
// r[verify tunnel.ephemeral.teardown]
#[tokio::test(flavor = "multi_thread")]
async fn reverse_pre_named_invite_rebinds_across_sleep_wake_over_iroh() {
    let (_map, relay_url, _relay) = run_relay_server().await.unwrap();
    let now = mesh::now_ms();

    // 1. Issue a reverse pre-named invite BEFORE any worker boots.
    let mut invites = ReverseInviteStore::new("loopback-rebind-salt");
    let inv = invites
        .issue_invite("webhook-box", "parts/tunnel", "owner", None, now)
        .expect("pre-name invite");
    assert_eq!(inv.expires_at_ms, now + ONE_TIME_QR_TTL_MS);
    assert_eq!(invites.resolve("webhook-box"), None);

    // 2. Worker 1 boots and claims the 5-minute one-time QR token.
    let target_1 = tagged_responder(b"worker1:").await;
    let (host_ep_1, gate_1) = spawn_mesh_host(&relay_url, target_1, BTreeSet::new()).await;
    let claim = invites
        .claim_qr(&inv.token, &host_ep_1.id().to_string(), now + 10_000)
        .expect("claim one-time token");
    assert_eq!(
        invites.resolve("webhook-box"),
        Some(host_ep_1.id().to_string().as_str())
    );

    // Replay of the one-time QR token fails closed.
    assert!(matches!(
        invites.claim_qr(&inv.token, "ep-replay", now + 11_000),
        Err(InviteError::AlreadyUsed(_))
    ));

    // 3. Caller dials `hook.webhook-box.mesh` using a Keycard with +net.
    let caller_ep = relay_endpoint(&relay_url).await;
    let good_kc = mint_key("k-good", "page:parts/tunnel", "net");
    let bad_kc = mint_key("k-nonet", "page:parts/tunnel", "");

    let peers_1: BTreeMap<String, iroh::EndpointAddr> =
        [(claim.slug.clone(), host_ep_1.addr())].into();
    let dialer_1 = Dialer::new(
        caller_ep.clone(),
        peers_1.clone(),
        None,
        good_kc.clone(),
        &Limits::default(),
    );
    let reply_1 = round_trip(&dialer_1, "hook.webhook-box.mesh", b"ping-1").await;
    assert_eq!(reply_1, b"worker1:ping-1");

    // Keycard without +net is refused.
    let dialer_bad = Dialer::new(
        caller_ep.clone(),
        peers_1,
        None,
        bad_kc,
        &Limits::default(),
    );
    let err = dialer_bad
        .connect_name("hook.webhook-box.mesh")
        .await
        .err()
        .expect("no +net must fail");
    assert_eq!(err.status(), Some(Status::Forbidden));

    // 4. Simulate laptop sleep/wake: worker 2 boots with a fresh endpoint ID
    //    and rebinds the pre-named slug `webhook-box` using its rebind secret.
    let target_2 = tagged_responder(b"worker2:").await;
    let (host_ep_2, _gate_2) = spawn_mesh_host(&relay_url, target_2, BTreeSet::new()).await;
    let reb = invites
        .rebind(
            "webhook-box",
            &host_ep_2.id().to_string(),
            &claim.rebind_secret,
            now + 600_000,
        )
        .expect("sleep/wake rebind succeeds");
    assert_eq!(reb.rebind_count, 1);
    assert_eq!(
        invites.resolve("webhook-box"),
        Some(host_ep_2.id().to_string().as_str())
    );

    let peers_2: BTreeMap<String, iroh::EndpointAddr> =
        [(reb.slug.clone(), host_ep_2.addr())].into();
    let dialer_2 = Dialer::new(
        caller_ep.clone(),
        peers_2,
        None,
        good_kc,
        &Limits::default(),
    );
    let reply_2 = round_trip(&dialer_2, "hook.webhook-box.mesh", b"ping-2").await;
    assert_eq!(reply_2, b"worker2:ping-2");

    // 5. Revoking the Keycard and tearing down the invite closes future access.
    gate_1.revoked.write().unwrap().insert("k-good".into());
    assert!(invites.revoke("webhook-box"));
    assert_eq!(invites.resolve("webhook-box"), None);
    let err_revoked = dialer_1
        .connect_name("hook.webhook-box.mesh")
        .await
        .err()
        .expect("revoked keycard must fail");
    assert_eq!(err_revoked.status(), Some(Status::Forbidden));
}
