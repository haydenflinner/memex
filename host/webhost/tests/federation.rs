//! End-to-end Hybrid Post-Quantum Castle Federation (`nina-fed/2-pq`) proofs:
//! 1. First federated pair: Nina (`nina.family`) <-> Vannevar (`vannevar.tech`) over real HTTP,
//!    with dual `Ed25519 + FIPS 204 ML-DSA-65` signatures AND end-to-end `X-Wing (X25519 + ML-KEM-768)`
//!    + `AES-256-GCM` sealed envelopes (blind relay/SQLite storage).
//! 2. Cryptographic & capability security gates: tampering with EITHER the Ed25519 OR the ML-DSA-65
//!    signature is rejected (401), plus expired invites, uninvited peers, bare `@handles`, and revocation.
//! 3. Third-party non-Nina client + NAT/tunnel-less pull catch-up (zero WebHost/Mimas/iroh required).
//! 4. Nina Mimas page emitting `eff_fed_publish` directly into a live federated Castle.

use std::collections::BTreeMap;
use webhost::{
    CastleJoinRequest, CastleRole, FedEnvelope, FedIdentity, FedManifest, LocalRequest, PullAuth,
    WebHost, WebHostConfig, FED_PROTOCOL, FED_SUITE,
};

async fn boot_federated_host(
    host: &str,
    display_name: &str,
    seed: u8,
) -> (WebHost, webhost::BoundServer, String) {
    let identity = FedIdentity::from_seed(host, display_name, "", [seed; 32]);
    let wh = WebHost::build(WebHostConfig {
        federation: Some(identity),
        ..WebHostConfig::default()
    })
    .await
    .expect("build federated WebHost");

    let server = wh
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind federated WebHost");
    let base_url = format!("http://{}", server.addr);
    wh.set_federation_base_url(&base_url);
    (wh, server, base_url)
}

#[tokio::test]
async fn nina_and_vannevar_federate_over_pq_castle() {
    let (nina, nina_srv, nina_url) = boot_federated_host("nina.family", "Nina", 11).await;
    let (vannevar, van_srv, van_url) = boot_federated_host("vannevar.tech", "Vannevar", 22).await;
    let (eve, eve_srv, _eve_url) = boot_federated_host("eve.test", "Eve", 33).await;

    let http = reqwest::Client::new();

    // 1. Both hosts advertise hybrid-PQ discovery manifests at /.well-known/nina-federation.json.
    let nina_manifest: FedManifest = http
        .get(format!("{nina_url}/.well-known/nina-federation.json"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(nina_manifest.protocol, FED_PROTOCOL);
    assert_eq!(nina_manifest.suite, FED_SUITE);
    assert_eq!(nina_manifest.host, "nina.family");
    assert_eq!(nina_manifest.inbox_url, format!("{nina_url}/_fed/v1/inbox"));
    assert_eq!(nina_manifest.castles_url, format!("{nina_url}/_fed/v1/castles"));
    nina_manifest.validate().expect("valid PQ manifest");

    let van_manifest: FedManifest = http
        .get(format!("{van_url}/.well-known/nina-federation.json"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(van_manifest.host, "vannevar.tech");
    van_manifest.validate().expect("valid Vannevar PQ manifest");

    // 2. Nina creates Castle `nina.family/keep` and mints a hybrid-PQ invite for Vannevar.
    let castle_id = nina
        .create_castle("keep", "Nina + Vannevar Keep")
        .await
        .unwrap();
    assert_eq!(castle_id, "nina.family/keep");

    let invite = nina
        .mint_castle_invite("keep", "vannevar.tech", CastleRole::Write, 60_000)
        .unwrap();
    vannevar.join_castle_from_invite(invite).await.unwrap();

    // 3. Nina publishes a host-qualified page announcement AND a real X-Wing + AES-256-GCM sealed envelope.
    let announce = nina
        .publish_to_castle(
            &castle_id,
            "person_hayden_01",
            "page_announce",
            r#"{"page":"nina.family/person_hayden_01/garden","rev":"blake3:abc123","title":"Garden"}"#,
        )
        .await
        .unwrap();
    assert_eq!(announce.seq, 1);

    let secret_msg = b"quantum-safe secret draft for vannevar.tech";
    let sealed = nina
        .publish_sealed_to_castle(&castle_id, "person_hayden_01", secret_msg)
        .await
        .unwrap();
    assert_eq!(sealed.seq, 2);
    assert_eq!(sealed.prev_hash, announce.content_hash());
    // Plaintext MUST NOT appear in the persisted or transmitted payload_json.
    assert!(!sealed.payload_json.contains("quantum-safe secret draft"));

    // Vannevar received both envelopes, verified BOTH Ed25519 and ML-DSA-65, and opens the X-Wing sealed box.
    let van_log = vannevar.castle_log(&castle_id, 0).await.unwrap();
    assert_eq!(van_log.len(), 2);
    assert_eq!(van_log[0].envelope_id, announce.envelope_id);
    assert_eq!(van_log[1].envelope_id, sealed.envelope_id);
    assert_eq!(van_log[1].prev_hash, announce.content_hash());

    let opened = vannevar.open_sealed_envelope(&van_log[1]).expect("Vannevar decrypts X-Wing box");
    assert_eq!(opened, secret_msg);
    // An outsider Castle cannot open the sealed box.
    assert!(eve.open_sealed_envelope(&van_log[1]).is_err());

    // Delivery receipt recorded as `sent` in Nina's SQLite operational table.
    assert_eq!(
        nina.sql_scalar_i64("SELECT count(*) FROM fed_deliveries WHERE state = 'sent'")
            .await
            .unwrap(),
        Some(2)
    );

    // 4. Vannevar publishes a note back into `nina.family/keep` -> Nina receives it.
    let reply = vannevar
        .publish_to_castle(
            &castle_id,
            "person_vannevar_02",
            "note",
            r#"{"text":"Hello from Vannevar Castle"}"#,
        )
        .await
        .unwrap();
    let nina_log = nina.castle_log(&castle_id, 0).await.unwrap();
    assert!(
        nina_log.iter().any(|e| e.envelope_id == reply.envelope_id),
        "Nina should receive Vannevar's reply envelope"
    );

    // 5. Re-delivering the exact same envelope is idempotent (no duplicate row).
    let before_count = vannevar.castle_log(&castle_id, 0).await.unwrap().len();
    let dup_resp = http
        .post(format!("{van_url}/_fed/v1/inbox"))
        .json(&announce)
        .send()
        .await
        .unwrap();
    assert_eq!(dup_resp.status().as_u16(), 200);
    let dup_json: serde_json::Value = dup_resp.json().await.unwrap();
    assert_eq!(dup_json["duplicate"], true);
    assert_eq!(vannevar.castle_log(&castle_id, 0).await.unwrap().len(), before_count);

    nina_srv.stop().await;
    van_srv.stop().await;
    eve_srv.stop().await;
}

#[tokio::test]
async fn federation_enforces_hybrid_pq_signatures_invites_handles_and_revocation() {
    let (nina, nina_srv, nina_url) = boot_federated_host("nina.family", "Nina", 41).await;
    let (vannevar, van_srv, _van_url) = boot_federated_host("vannevar.tech", "Vannevar", 42).await;
    let http = reqwest::Client::new();

    let castle_id = nina.create_castle("keep", "Keep").await.unwrap();

    // 1. Expired invite is rejected (403).
    let expired_invite = nina
        .mint_castle_invite("keep", "vannevar.tech", CastleRole::Write, -1_000)
        .unwrap();
    let van_id = FedIdentity::from_seed("vannevar.tech", "Vannevar", "", [42; 32]);
    let expired_req = CastleJoinRequest::sign(&van_id, expired_invite, 1_700_000_000_000);
    let r = http
        .post(format!("{nina_url}/_fed/v1/castles/join"))
        .json(&expired_req)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 403);

    // 2. Uninvited peer cannot post to Nina's inbox (403).
    let stranger = FedIdentity::from_seed("rogue.example", "Rogue", "", [99; 32]);
    let rogue_env = FedEnvelope::sign(
        &stranger,
        &castle_id,
        "person_rogue",
        "note",
        r#"{"text":"spam"}"#,
        1,
        "",
        1_700_000_000_000,
    )
    .unwrap();
    let r = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&rogue_env)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 403);

    // 3. Admit Vannevar properly.
    let invite = nina
        .mint_castle_invite("keep", "vannevar.tech", CastleRole::Write, 60_000)
        .unwrap();
    vannevar.join_castle_from_invite(invite).await.unwrap();

    // 4. Bare `@handle` sender_person_id is refused locally.
    assert!(
        FedEnvelope::sign(&van_id, &castle_id, "@hayden", "note", "{}", 1, "", 1000).is_err(),
        "bare @handle must be rejected"
    );

    // 5a. Tampered Ed25519 leg of HybridSignature -> 401 Unauthorized (even with valid ML-DSA-65).
    let valid_env = FedEnvelope::sign(
        &van_id,
        &castle_id,
        "person_van_1",
        "note",
        r#"{"text":"authentic"}"#,
        1,
        "",
        1_700_000_000_001,
    )
    .unwrap();

    let mut bad_ed = valid_env.clone();
    let mut ed_bytes = literate_seal::unb64(&bad_ed.signature.ed25519_b64).unwrap();
    ed_bytes[0] ^= 0x01;
    bad_ed.signature.ed25519_b64 = literate_seal::b64(&ed_bytes);
    let r = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&bad_ed)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401, "tampered Ed25519 leg must return 401");

    // 5b. Tampered ML-DSA-65 leg of HybridSignature -> 401 Unauthorized (even with valid Ed25519).
    let mut bad_ml = valid_env.clone();
    let mut ml_bytes = literate_seal::unb64(&bad_ml.signature.ml_dsa_65_b64).unwrap();
    ml_bytes[42] ^= 0x80;
    bad_ml.signature.ml_dsa_65_b64 = literate_seal::b64(&ml_bytes);
    let r = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&bad_ml)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401, "tampered ML-DSA-65 leg must return 401");

    // 5c. Tampered payload -> 401 Unauthorized.
    let mut tampered = valid_env.clone();
    tampered.payload_json = r#"{"text":"forged"}"#.to_owned();
    let r = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&tampered)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);

    // 6. Revoke Vannevar -> subsequent posts from Vannevar are rejected (403).
    nina.revoke_castle_member("keep", "vannevar.tech")
        .await
        .unwrap();
    let after_revoke = FedEnvelope::sign(
        &van_id,
        &castle_id,
        "person_van_1",
        "note",
        r#"{"text":"after revoke"}"#,
        2,
        "",
        1_700_000_000_002,
    )
    .unwrap();
    let r = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&after_revoke)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 403);

    nina_srv.stop().await;
    van_srv.stop().await;
}

#[tokio::test]
async fn third_party_nat_client_federates_without_webhost_or_tunnel() {
    let (nina, nina_srv, nina_url) = boot_federated_host("nina.family", "Nina", 61).await;
    let castle_id = nina.create_castle("open-lab", "Open Lab").await.unwrap();

    // Independent third-party client behind NAT: NO WebHost, NO Mimas, NO inbound URL/tunnel.
    let indie = FedIdentity::from_seed("indie.example", "Indie Stack", "", [62; 32]);
    let invite = nina
        .mint_castle_invite("open-lab", "indie.example", CastleRole::Write, 60_000)
        .unwrap();

    let http = reqwest::Client::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    // 1. Third party joins over plain HTTPS POST using hybrid PQ signature.
    let join_req = CastleJoinRequest::sign(&indie, invite, now);
    let r = http
        .post(format!("{nina_url}/_fed/v1/castles/join"))
        .json(&join_req)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);

    // 2. Nina publishes a sealed PQ message to the Castle (including indie.example's X-Wing key!).
    let nina_env = nina
        .publish_sealed_to_castle(&castle_id, "person_hayden", b"welcome indie castle")
        .await
        .unwrap();
    // Because indie has no inbound inbox URL, Nina marks delivery `pull_only` instead of failing.
    assert_eq!(
        nina.sql_scalar_str("SELECT state FROM fed_deliveries WHERE target_host = 'indie.example'")
            .await
            .unwrap()
            .as_deref(),
        Some("pull_only")
    );

    // 3. Third party pulls the Castle log over outbound HTTPS with hybrid-PQ `X-Nina-Fed-Auth`.
    let auth = PullAuth::sign(&indie, &castle_id, 0, now);
    let pull_resp = http
        .get(format!("{nina_url}/_fed/v1/castles/open-lab/log?after=0"))
        .header("x-nina-fed-auth", auth.to_header_value())
        .send()
        .await
        .unwrap();
    assert_eq!(pull_resp.status().as_u16(), 200);
    let pull_json: serde_json::Value = pull_resp.json().await.unwrap();
    let envs: Vec<FedEnvelope> = serde_json::from_value(pull_json["envelopes"].clone()).unwrap();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].envelope_id, nina_env.envelope_id);

    // Third party decrypts Nina's X-Wing sealed payload directly!
    let boxed: webhost::PqSealedBox = serde_json::from_str(&envs[0].payload_json).unwrap();
    let plain = indie
        .open_payload(&castle_id, "nina.family", "person_hayden", &boxed)
        .expect("indie opens X-Wing sealed box");
    assert_eq!(plain, b"welcome indie castle");

    // 4. Third party posts a hybrid-PQ-signed envelope back to Nina's inbox over outbound HTTPS.
    let indie_env = FedEnvelope::sign(
        &indie,
        &castle_id,
        "indie_person_7",
        "note",
        r#"{"text":"hello from non-Nina PQ stack"}"#,
        2,
        nina_env.content_hash(),
        now + 10,
    )
    .unwrap();
    let post_resp = http
        .post(format!("{nina_url}/_fed/v1/inbox"))
        .json(&indie_env)
        .send()
        .await
        .unwrap();
    assert_eq!(post_resp.status().as_u16(), 200);

    let log = nina.castle_log(&castle_id, 0).await.unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[1].sender_host, "indie.example");

    nina_srv.stop().await;
}

#[tokio::test]
async fn mimas_page_publishes_directly_into_federated_castle() {
    let (nina, nina_srv, _nina_url) = boot_federated_host("nina.family", "Nina", 71).await;
    let (vannevar, van_srv, _van_url) = boot_federated_host("vannevar.tech", "Vannevar", 72).await;

    let castle_id = nina.create_castle("releases", "Releases").await.unwrap();
    let invite = nina
        .mint_castle_invite("releases", "vannevar.tech", CastleRole::Read, 60_000)
        .unwrap();
    vannevar.join_castle_from_invite(invite).await.unwrap();

    // Hot-reload a Nina Mimas page that emits `eff_fed_publish` on POST /api/announce.
    let page = r#"
use "web-kit";

fn handle(method: str, path: str, _q: str, _ct: str, _form: str, _body: str) -> WebTurn {
    if method == "POST" && path == "/api/announce" {
        return with_effects(
            ok_json("""{"published":true}"""),
            [eff_fed_publish(
                "nina.family/releases",
                "person_hayden_01",
                "page_announce",
                """{"page":"nina.family/person_hayden_01/changelog","title":"v1"}"""
            )],
        );
    }
    pass()
}
"#;
    nina.reload_page(page, BTreeMap::new()).await.unwrap();

    let resp = nina.send(LocalRequest::post_form("/api/announce", &[])).await;
    assert_eq!(resp.status, 200);
    assert!(resp.text().contains("\"published\":true"));

    // Vannevar immediately received the hybrid-PQ signed announcement pushed from the Mimas page effect.
    let van_log = vannevar.castle_log(&castle_id, 0).await.unwrap();
    assert_eq!(van_log.len(), 1);
    assert_eq!(van_log[0].kind, "page_announce");
    assert!(van_log[0].payload_json.contains("nina.family/person_hayden_01/changelog"));

    nina_srv.stop().await;
    van_srv.stop().await;
}
