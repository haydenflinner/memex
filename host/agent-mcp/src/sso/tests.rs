use super::*;
use crate::{
    http, serve,
    state::Bridge,
    tests::{call, echo_app},
    Auth,
};
use std::sync::Arc;
use tokio::net::TcpListener;
use x509_parser::public_key::PublicKey;

fn sign(key: &signature::RsaKeyPair, s: &str) -> Vec<u8> {
    let mut sig = vec![0; key.public().modulus_len()];
    key.sign(
        &signature::RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        s.as_bytes(),
        &mut sig,
    )
    .unwrap();
    sig
}
struct Mock {
    port: u16,
    bearer: String,
    key: Arc<signature::RsaKeyPair>,
    store: std::path::PathBuf,
}
impl Drop for Mock {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.store);
    }
}
impl Mock {
    async fn new(tag: &str) -> Self {
        let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_RSA_SHA256).unwrap();
        let cert = rcgen::CertificateParams::default()
            .self_signed(&pair)
            .unwrap();
        let (_, x) = x509_parser::parse_x509_certificate(cert.der()).unwrap();
        let PublicKey::RSA(pk) = x.public_key().parsed().unwrap() else {
            panic!()
        };
        let key = Arc::new(signature::RsaKeyPair::from_pkcs8(&pair.serialize_der()).unwrap());
        let idp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", idp.local_addr().unwrap());
        let store = auth::testkit::store(tag);
        let bearer = random().unwrap();
        let p = json!({
        "tenant_id":"north","verified_domains":["north.example"],"sso_required":true,"scim_sha256":hash(&bearer),"scim_issuer":"https://issuer.example","max_ttl":900,
        "rules":{"survey":{"circle":"a".repeat(64),"shelf":"notes","powers":"read","effects":"","budget":0,"ttl":900}},
        "oidc":{"issuer":"https://issuer.example","client_id":"north","pkce":"S256","token_endpoint":endpoint,"redirect_uri":"https://north.example/callback","jwks":{"keys":[{"kid":"a","kty":"RSA","alg":"RS256","n":URL.encode(pk.modulus.strip_prefix(&[0]).unwrap_or(pk.modulus)),"e":"AQAB"}]}},
        "saml":{"issuer":"saml-idp","entity_id":"north","acs_url":"https://north.example/acs","certificate":STANDARD.encode(cert.der())}
        });
        fs::write(store.join("sso.json"), p.to_string()).unwrap();
        Policy::load(&store).unwrap();
        let signing = key.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = idp.accept().await {
                let req = http::read_req(&mut socket).await.unwrap().unwrap();
                let fields: Map<_, _> = String::from_utf8(req.body)
                    .unwrap()
                    .split('&')
                    .map(|s| {
                        let (k, v) = s.split_once('=').unwrap();
                        (k.to_owned(), v.to_owned())
                    })
                    .collect();
                let (attack, nonce) = fields["code"].split_once('.').unwrap();
                assert_eq!(fields["grant_type"], "authorization_code");
                assert_eq!(fields["code_verifier"], "z".repeat(48));
                let alg = if attack == "none" { "none" } else { "RS256" };
                let claims = json!({"iss":"https://issuer.example","sub":"sam","aud":"north","iat":now(),"exp":now()+300,"nonce":if attack=="nonce"{"other"}else{nonce},"email_verified":attack!="unverified","email":if attack=="domain"{"sam@east.example"}else{"sam@north.example"},"groups":if attack=="empty"{json!([])}else{json!(["survey"])}});
                let msg = format!(
                    "{}.{}",
                    URL.encode(json!({"kid":"a","alg":alg}).to_string()),
                    URL.encode(claims.to_string())
                );
                let mut sig = sign(&signing, &msg);
                if attack == "forged" {
                    sig[0] ^= 1
                }
                let jwt = format!("{msg}.{}", URL.encode(sig));
                http::write_json(&mut socket, 200, &json!({"id_token":jwt}))
                    .await
                    .unwrap();
            }
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let b = Bridge::new(port);
        echo_app(b.clone());
        tokio::spawn(serve(
            listener,
            b,
            Auth::Keyed {
                store: store.clone(),
            },
        ));
        Self {
            port,
            bearer,
            key,
            store,
        }
    }
    async fn post(&self, path: &str, v: Value) -> Value {
        call(self.port, "POST", path, "", Some(&v)).await.1
    }
    async fn oidc(&self, attack: &str) -> Value {
        let verifier = "z".repeat(48);
        let start = self
            .post("/sso/oidc/start", json!({"code_challenge":hash(&verifier)}))
            .await;
        let code = format!("{attack}.{}", start["nonce"].as_str().unwrap());
        self.post("/sso/oidc",json!({"code":code,"state":start["state"],"code_verifier":if attack=="pkce"{"x".repeat(48)}else{verifier}})).await
    }
    async fn issue(&self, key: &str, page: &str) -> u16 {
        call(
            self.port,
            "POST",
            "/agent/issue",
            &format!("authorization: Bearer {key}\r\n"),
            Some(&json!({"op":"read","args":{"page":page}})),
        )
        .await
        .0
    }
    async fn scim(&self, m: &str, path: &str, v: Value, expected: u16) -> Value {
        let (code, out) = call(
            self.port,
            m,
            &format!("/scim/v2/{path}"),
            &format!("authorization: Bearer {}\r\n", self.bearer),
            Some(&v),
        )
        .await;
        assert_eq!(code, expected, "{out}");
        out
    }
}
fn card(v: &Value) -> &str {
    v["cards"][0]["keycard"]
        .as_str()
        .unwrap_or_else(|| panic!("{v}"))
}

// r[verify app.agent-mcp.oidc]
// r[verify app.agent-mcp.sso]
#[tokio::test]
async fn sso_login() {
    let m = Mock::new("login").await;
    for (attack, expected) in [
        ("nonce", "nonce"),
        ("pkce", "pkce"),
        ("none", "algorithm"),
        ("forged", "signature"),
        ("unverified", "email_verified"),
        ("domain", "domain"),
        ("empty", "unmapped"),
    ] {
        let v = m.oidc(attack).await;
        assert_eq!(v["code"], expected, "{v}");
    }
    let v = m.oidc("ok").await;
    assert_eq!(m.issue(card(&v), "north/notes").await, 200);
    assert_eq!(m.issue(card(&v), "east/notes").await, 403);
    assert_eq!(m.issue(card(&v), "north/notes/../../east").await, 403);
    assert_eq!(
        call(
            m.port,
            "GET",
            "/agent/cmd",
            &format!("authorization: Bearer {}\r\n", card(&v)),
            None
        )
        .await
        .0,
        403
    );
    assert_eq!(
        m.issue(&auth::testkit::mint("other", "all", "read"), "north/notes")
            .await,
        401
    );
    assert_eq!(m.issue(&m.bearer, "north/notes").await, 401);
    assert_eq!(m.oidc("ok").await["person"], v["person"]);
    assert!(verify(&m.store, Some(card(&v)), (now() + 901) * 1000).is_err());
}

// r[verify app.agent-mcp.scim]
#[tokio::test]
async fn sso_directory() {
    let m = Mock::new("directory").await;
    assert_eq!(call(m.port, "GET", "/scim/v2/Users", "", None).await.0, 401);
    let u = m
        .scim(
            "POST",
            "Users",
            json!({"externalId":"sam","userName":"sam@north.example"}),
            201,
        )
        .await;
    let id = u["id"].as_str().unwrap();
    let path = format!("Users/{id}");
    for filter in [
        "externalId%20eq%20%22sam%22",
        "userName%20eq%20%22sam@north.example%22",
    ] {
        assert_eq!(
            m.scim("GET", &format!("Users?filter={filter}"), Value::Null, 200)
                .await["totalResults"],
            1
        );
    }
    let g = m
        .scim(
            "POST",
            "Groups",
            json!({"displayName":"survey","members":[{"value":id}]}),
            201,
        )
        .await;
    let gp = format!("Groups/{}", g["id"].as_str().unwrap());
    let v = m.oidc("empty").await;
    assert_eq!(m.issue(card(&v), "north/notes").await, 200);
    m.scim(
        "PATCH",
        &gp,
        json!({"Operations":[{"op":"remove","path":format!("members[value eq \"{id}\"]")}]}),
        200,
    )
    .await;
    assert_eq!(m.issue(card(&v), "north/notes").await, 401);
    assert_eq!(m.oidc("ok").await["code"], "unmapped");
    m.scim("PUT", &gp, g, 200).await;
    let a = m.oidc("ok").await;
    let b = m.oidc("ok").await;
    m.scim(
        "PATCH",
        &path,
        json!({"Operations":[{"op":"replace","path":"active","value":false}]}),
        200,
    )
    .await;
    for k in [card(&a), card(&b)] {
        assert_eq!(m.issue(k, "north/notes").await, 401)
    }
    assert_eq!(m.oidc("ok").await["code"], "suspended");
    m.scim("PUT", &path, u, 200).await;
    let c = m.oidc("ok").await;
    m.scim("DELETE", &path, Value::Null, 204).await;
    assert_eq!(m.issue(card(&c), "north/notes").await, 401);
    assert_eq!(m.oidc("ok").await["code"], "suspended");
    m.scim("DELETE", &gp, Value::Null, 204).await;
}

// The mock signs literal canonical bytes independently of the verifier.
impl Mock {
    fn response(&self, request: &str, attack: &str) -> String {
        let end = (chrono::Utc::now()
            + chrono::Duration::seconds(if attack == "time" { -1 } else { 300 }))
        .to_rfc3339();
        let recipient = if attack == "recipient" {
            "east"
        } else {
            "north"
        };
        let audience = if attack == "audience" {
            "east"
        } else {
            "north"
        };
        let id = random().unwrap();
        let unsigned = format!(
            r#"<a:Assertion xmlns:a="urn:oasis:names:tc:SAML:2.0:assertion" ID="_{id}" Version="2.0"><a:Issuer>saml-idp</a:Issuer><a:Subject><a:NameID>sam</a:NameID><a:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer"><a:SubjectConfirmationData InResponseTo="{request}" NotOnOrAfter="{end}" Recipient="https://{recipient}.example/acs"></a:SubjectConfirmationData></a:SubjectConfirmation></a:Subject><a:Conditions NotBefore="2025-01-01T00:00:00Z" NotOnOrAfter="{end}"><a:AudienceRestriction><a:Audience>{audience}</a:Audience></a:AudienceRestriction></a:Conditions><a:AttributeStatement><a:Attribute Name="email"><a:AttributeValue>sam@north.example</a:AttributeValue></a:Attribute><a:Attribute Name="groups"><a:AttributeValue>survey</a:AttributeValue></a:Attribute></a:AttributeStatement></a:Assertion>"#
        );
        let digest = STANDARD.encode(digest::digest(&digest::SHA256, unsigned.as_bytes()));
        let info = format!(
            r##"<SignedInfo xmlns="http://www.w3.org/2000/09/xmldsig#"><CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></CanonicalizationMethod><SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"></SignatureMethod><Reference URI="#_{id}"><Transforms><Transform Algorithm="http://www.w3.org/2000/09/xmldsig#enveloped-signature"></Transform><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>{digest}</DigestValue></Reference></SignedInfo>"##
        );
        let signature = STANDARD.encode(sign(&self.key, &info));
        let sig = format!(
            r#"</a:Issuer><Signature xmlns="http://www.w3.org/2000/09/xmldsig#">{info}<SignatureValue>{signature}</SignatureValue></Signature>"#
        );
        let signed = unsigned.replace("</a:Issuer>", &sig);
        let mut xml = format!(
            r#"<Response xmlns="urn:oasis:names:tc:SAML:2.0:protocol">{signed}</Response>"#
        );
        match attack{
 "clone"=>xml=xml.replace(&signed,&format!("{}{signed}",unsigned.replace(&id,"copy"))),
 "wrap"=>xml=xml.replace("</Response>","<Box><Assertion>other</Assertion></Box></Response>"),
 "duplicate_id"=>xml=xml.replace("<Response ",&format!("<Response ID=\"_{id}\" ")),
 "pin"=>xml=xml.replace("</Signature>","<KeyInfo><X509Data><X509Certificate>YQ==</X509Certificate></X509Data></KeyInfo></Signature>"),
 "dtd"=>xml=format!("<!DOCTYPE Response [<!ENTITY x 'test'>]>{xml}"),
 "digest"=>xml=xml.replace(">sam<",">other<"),
 _=>{}
 }
        xml
    }
    async fn saml(&self, xml: &str) -> Value {
        self.post("/sso/saml", json!({"SAMLResponse":STANDARD.encode(xml)}))
            .await
    }
}
// r[verify app.agent-mcp.saml]
#[tokio::test]
async fn sso_assertion() {
    let m = Mock::new("assertion").await;
    let start = m.post("/sso/saml/start", json!({})).await;
    let id = start["request_id"].as_str().unwrap();
    for (attack, why) in [
        ("clone", "wrapping"),
        ("wrap", "wrapping"),
        ("duplicate_id", "duplicate_id"),
        ("digest", "digest"),
        ("pin", "pin"),
        ("time", "time"),
        ("recipient", "recipient"),
        ("audience", "audience"),
        ("dtd", "dtd"),
    ] {
        let v = m.saml(&m.response(id, attack)).await;
        assert_eq!(v["code"], why, "{attack}: {v}");
    }
    let signed = m.response(id, "ok");
    let v = m.saml(&signed).await;
    assert_eq!(m.issue(card(&v), "north/notes").await, 200);
    assert_eq!(m.saml(&signed).await["code"], "replay");
    assert_eq!(m.saml(&m.response(id, "ok")).await["code"], "request");
}
