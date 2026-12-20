//! Loopback integration tests for the opt-in Tier 2 UDP/TCP split-DNS
//! responder (`prima_tunnel::split_dns`).

use prima_tunnel::split_dns::{
    encode_a_response, encode_dns_name, extract_first_a, frame_tcp_dns, is_vip, packet_rcode,
    parse_dns_query, server, PeerGrant, SplitDnsEngine, DNS_CLASS_IN, DNS_TYPE_A, DNS_TYPE_AAAA,
    RCODE_NOERROR, RCODE_NXDOMAIN, RCODE_REFUSED,
};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};

const TEST_SUFFIX: &str = "mesh.example";
const PUBLIC_HOST: &str = "app.vannevar.tech";
const PUBLIC_IP: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 42);

fn build_query(id: u16, qname: &str, qtype: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes()); // RD=1
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&encode_dns_name(qname));
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    out
}

async fn spawn_mock_upstream_udp() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok((n, peer)) = sock.recv_from(&mut buf).await {
            if let Ok(q) = parse_dns_query(&buf[..n]) {
                let resp = encode_a_response(&q, PUBLIC_IP, 60);
                let _ = sock.send_to(&resp, peer).await;
            }
        }
    });
    (addr, task)
}

async fn spawn_mock_upstream_tcp() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut len_buf = [0u8; 2];
                if stream.read_exact(&mut len_buf).await.is_err() {
                    return;
                }
                let n = u16::from_be_bytes(len_buf) as usize;
                let mut body = vec![0u8; n];
                if stream.read_exact(&mut body).await.is_err() {
                    return;
                }
                if let Ok(q) = parse_dns_query(&body) {
                    let resp = encode_a_response(&q, PUBLIC_IP, 60);
                    let _ = stream.write_all(&frame_tcp_dns(&resp)).await;
                }
            });
        }
    });
    (addr, task)
}

async fn udp_roundtrip(server: SocketAddr, query: &[u8]) -> Vec<u8> {
    let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    client.send_to(query, server).await.unwrap();
    let mut buf = [0u8; 2048];
    let (n, _) = tokio::time::timeout(Duration::from_secs(2), client.recv_from(&mut buf))
        .await
        .expect("udp reply timed out")
        .unwrap();
    buf[..n].to_vec()
}

async fn tcp_roundtrip(server: SocketAddr, query: &[u8]) -> Vec<u8> {
    let mut stream = tokio::net::TcpStream::connect(server).await.unwrap();
    stream.write_all(&frame_tcp_dns(query)).await.unwrap();
    let mut len_buf = [0u8; 2];
    tokio::time::timeout(Duration::from_secs(2), stream.read_exact(&mut len_buf))
        .await
        .expect("tcp len timed out")
        .unwrap();
    let n = u16::from_be_bytes(len_buf) as usize;
    let mut body = vec![0u8; n];
    tokio::time::timeout(Duration::from_secs(2), stream.read_exact(&mut body))
        .await
        .expect("tcp body timed out")
        .unwrap();
    body
}

// r[verify tunnel.split-dns.resolver]
// r[verify tunnel.split-dns.vip]
#[tokio::test]
async fn udp_split_dns_serves_authorized_vips_rebinds_and_forwards_public_names() {
    let (upstream_addr, upstream_task) = spawn_mock_upstream_udp().await;
    let now = prima_tunnel::mesh::now_ms();

    let mut eng = SplitDnsEngine::new(TEST_SUFFIX, "loopback-udp-salt").unwrap();
    let inv = eng
        .invites
        .issue_invite("laptop", "parts/tunnel", "owner", None, now)
        .unwrap();
    let claim = eng
        .invites
        .claim_qr(&inv.token, "ep-before-sleep", now + 100)
        .unwrap();
    let grant = PeerGrant::keycard("k_udp", true, false, true, None);
    let peer = eng
        .allocator
        .allocate_from_invite(&eng.invites, "laptop", "ep-before-sleep", &grant, now + 200)
        .unwrap();
    assert!(is_vip(peer.vip));

    let shared = Arc::new(RwLock::new(eng));
    let sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let dns_addr = sock.local_addr().unwrap();
    let server_task = tokio::spawn(server::serve_udp(sock, shared.clone(), upstream_addr));

    // Authorized peer resolves to deterministic 10.99.x.y.
    let resp_ok = udp_roundtrip(dns_addr, &build_query(1, "laptop.mesh.example", DNS_TYPE_A)).await;
    assert_eq!(packet_rcode(&resp_ok), Some(RCODE_NOERROR));
    assert_eq!(extract_first_a(&resp_ok).unwrap(), Some(peer.vip));

    // AAAA returns NODATA.
    let resp_aaaa = udp_roundtrip(
        dns_addr,
        &build_query(2, "laptop.mesh.example", DNS_TYPE_AAAA),
    )
    .await;
    assert_eq!(packet_rcode(&resp_aaaa), Some(RCODE_NOERROR));
    assert_eq!(extract_first_a(&resp_aaaa).unwrap(), None);

    // Public hostname forwards transparently to upstream.
    let resp_pub = udp_roundtrip(dns_addr, &build_query(3, PUBLIC_HOST, DNS_TYPE_A)).await;
    assert_eq!(extract_first_a(&resp_pub).unwrap(), Some(PUBLIC_IP));

    // Sleep/wake rebind keeps the exact same VIP while rotating endpoint_id.
    {
        let mut guard = shared.write().unwrap();
        let state = &mut *guard;
        let rebound = state
            .allocator
            .rebind_with_invite(
                &mut state.invites,
                "laptop",
                "ep-after-wake",
                &claim.rebind_secret,
                now + 500_000,
            )
            .unwrap();
        assert_eq!(rebound.vip, peer.vip);
        assert_eq!(rebound.rebind_count, 1);
    }
    let resp_after_wake =
        udp_roundtrip(dns_addr, &build_query(4, "laptop.mesh.example", DNS_TYPE_A)).await;
    assert_eq!(extract_first_a(&resp_after_wake).unwrap(), Some(peer.vip));

    // Unknown peer returns NXDOMAIN.
    let resp_unk = udp_roundtrip(dns_addr, &build_query(5, "ghost.mesh.example", DNS_TYPE_A)).await;
    assert_eq!(packet_rcode(&resp_unk), Some(RCODE_NXDOMAIN));

    // Revoked peer returns REFUSED.
    shared.write().unwrap().allocator.revoke("laptop");
    let resp_rev =
        udp_roundtrip(dns_addr, &build_query(6, "laptop.mesh.example", DNS_TYPE_A)).await;
    assert_eq!(packet_rcode(&resp_rev), Some(RCODE_REFUSED));

    server_task.abort();
    upstream_task.abort();
}

// r[verify tunnel.split-dns.resolver]
#[tokio::test]
async fn tcp_split_dns_serves_local_vip_and_forwards_public_names() {
    let (upstream_addr, upstream_task) = spawn_mock_upstream_tcp().await;
    let now = prima_tunnel::mesh::now_ms();
    let mut eng = SplitDnsEngine::new(TEST_SUFFIX, "loopback-tcp-salt").unwrap();
    let grant = PeerGrant::circle("circle:eng", true, None);
    let peer = eng
        .allocator
        .allocate_authorized("workstation", "ep-ws", &grant, now)
        .unwrap();

    let shared = Arc::new(RwLock::new(eng));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dns_addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(server::serve_tcp(listener, shared, upstream_addr));

    let resp_local = tcp_roundtrip(
        dns_addr,
        &build_query(10, "workstation.mesh.example", DNS_TYPE_A),
    )
    .await;
    assert_eq!(packet_rcode(&resp_local), Some(RCODE_NOERROR));
    assert_eq!(extract_first_a(&resp_local).unwrap(), Some(peer.vip));

    let resp_pub = tcp_roundtrip(dns_addr, &build_query(11, PUBLIC_HOST, DNS_TYPE_A)).await;
    assert_eq!(extract_first_a(&resp_pub).unwrap(), Some(PUBLIC_IP));

    server_task.abort();
    upstream_task.abort();
}
