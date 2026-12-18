//! Exact EVM x402 v2. Amounts are integer token base units.
use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use k256::ecdsa::{RecoveryId, Signature, SigningKey, VerifyingKey};
use literate_seal::keycard;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tiny_keccak::{Hasher, Keccak};

mod client;
pub use client::command;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn encode(v: &Value) -> String {
    STANDARD.encode(v.to_string())
}
fn decode(s: &str) -> Result<Value> {
    Ok(serde_json::from_slice(&STANDARD.decode(s)?)?)
}
fn hex0(data: impl AsRef<[u8]>) -> String {
    format!("0x{}", hex::encode(data))
}
fn bytes<const N: usize>(s: &str) -> Result<[u8; N]> {
    let mut b = [0; N];
    hex::decode_to_slice(s.strip_prefix("0x").ok_or("expected 0x")?, &mut b)?;
    Ok(b)
}
fn hash(data: impl AsRef<[u8]>) -> [u8; 32] {
    let mut k = Keccak::v256();
    k.update(data.as_ref());
    let mut out = [0; 32];
    k.finalize(&mut out);
    out
}
fn address(key: &VerifyingKey) -> String {
    hex0(&hash(&key.to_encoded_point(false).as_bytes()[1..])[12..])
}
fn number(s: &str) -> Result<u64> {
    let n: u64 = s.parse()?;
    if n.to_string() != s {
        return Err("noncanonical decimal".into());
    }
    Ok(n)
}
fn uint(n: u64) -> [u8; 32] {
    let mut word = [0; 32];
    word[24..].copy_from_slice(&n.to_be_bytes());
    word
}
fn addr(s: &str) -> Result<[u8; 32]> {
    let mut word = [0; 32];
    word[12..].copy_from_slice(&bytes::<20>(s)?);
    Ok(word)
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Price {
    scheme: String,
    network: String,
    asset: String,
    amount: String,
    pay_to: String,
    max_timeout_seconds: u64,
    extra: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Authorization {
    from: String,
    to: String,
    value: String,
    valid_after: String,
    valid_before: String,
    nonce: String,
}
impl Price {
    fn chain(&self) -> Result<u64> {
        let id = number(
            self.network
                .strip_prefix("eip155:")
                .ok_or("expected eip155")?,
        )?;
        if id == 0
            || self.scheme != "exact"
            || number(&self.amount)? == 0
            || !(1..=3600).contains(&self.max_timeout_seconds)
            || addr(&self.asset)? == [0; 32]
            || addr(&self.pay_to)? == [0; 32]
            || ["name", "version"]
                .iter()
                .any(|k| self.extra[*k].as_str().unwrap_or("").is_empty())
        {
            return Err("invalid price".into());
        }
        Ok(id)
    }

    // r[impl x402.exact]
    fn digest(&self, a: &Authorization) -> Result<[u8; 32]> {
        let domain = hash([
            hash("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"),
            hash(self.extra["name"].as_str().ok_or("name")?),
            hash(self.extra["version"].as_str().ok_or("version")?),
            uint(self.chain()?), addr(&self.asset)?,
        ].concat());
        let message = hash([
            hash("TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)"),
            addr(&a.from)?, addr(&a.to)?, uint(number(&a.value)?), uint(number(&a.valid_after)?),
            uint(number(&a.valid_before)?), bytes::<32>(&a.nonce)?,
        ].concat());
        Ok(hash([&[0x19, 0x01][..], &domain, &message].concat()))
    }

    fn sign(&self, key: &SigningKey, resource: &Value) -> Result<Value> {
        let mut nonce = [0; 32];
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| "entropy unavailable")?;
        let t = now();
        self.chain()?;
        let a = Authorization {
            from: address(key.verifying_key()),
            to: self.pay_to.clone(),
            value: self.amount.clone(),
            valid_after: t.saturating_sub(60).to_string(),
            valid_before: (t + self.max_timeout_seconds).to_string(),
            nonce: hex0(nonce),
        };
        let (sig, id) = key.sign_prehash_recoverable(&self.digest(&a)?)?;
        let mut raw = sig.to_bytes().to_vec();
        raw.push(27 + id.to_byte());
        Ok(json!({"x402Version":2,"resource":resource,"accepted":self,
            "payload":{"signature":hex0(raw),"authorization":a}}))
    }

    fn verify(&self, v: &Value) -> Result<Authorization> {
        if v["x402Version"] != 2 || v["accepted"] != serde_json::to_value(self)? {
            return Err("price mismatch".into());
        }
        let a: Authorization = serde_json::from_value(v["payload"]["authorization"].clone())?;
        let t = now();
        let end = number(&a.valid_before)?;
        if a.value != self.amount
            || addr(&a.to)? != addr(&self.pay_to)?
            || number(&a.valid_after)? >= t
            || end <= t
            || end - t > self.max_timeout_seconds
        {
            return Err("authorization outside terms".into());
        }
        let raw = bytes::<65>(v["payload"]["signature"].as_str().ok_or("signature")?)?;
        let sig = Signature::from_slice(&raw[..64])?;
        if sig.normalize_s().is_some() || !matches!(raw[64], 27 | 28) {
            return Err("noncanonical signature".into());
        }
        let id = RecoveryId::try_from(raw[64] - 27)?;
        let key = VerifyingKey::recover_from_prehash(&self.digest(&a)?, &sig, id)?;
        if !address(&key).eq_ignore_ascii_case(&a.from) {
            return Err("wrong signer".into());
        }
        Ok(a)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Route {
    price: Price,
    mint_page: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    origin: String,
    facilitator: String,
    ledger: String,
    routes: BTreeMap<String, Route>,
}
pub(crate) struct Gate {
    cfg: Config,
    http: reqwest::Client,
    db: Mutex<Connection>,
    secret: Option<String>,
}
fn endpoint(s: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(s)?;
    if !(url.scheme() == "https"
        || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("expected HTTPS or loopback".into());
    }
    Ok(url)
}
fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?)
}

pub(crate) type Headers = Vec<(String, String)>;
impl Gate {
    pub(crate) fn load(secret: Option<String>) -> Result<Option<Arc<Self>>> {
        let Some(path) = std::env::var_os("WEBHOST_X402") else {
            return Ok(None);
        };
        let cfg = serde_json::from_slice(&std::fs::read(path)?)?;
        Ok(Some(Arc::new(Self::new(cfg, secret)?)))
    }
    fn new(cfg: Config, secret: Option<String>) -> Result<Self> {
        if endpoint(&cfg.origin)?.origin().ascii_serialization() != cfg.origin
            || endpoint(&cfg.facilitator)?.query().is_some()
            || cfg.routes.is_empty()
            || cfg.ledger.is_empty()
            || cfg.ledger == ":memory:"
        {
            return Err("invalid x402 config".into());
        }
        for (path, route) in &cfg.routes {
            if !path.starts_with('/')
                || path.contains("//")
                || (path != "/" && path.ends_with('/'))
                || path.contains(['?', '#', '%', '\\'])
                || endpoint(&format!("{}{path}", cfg.origin))?.path() != path
            {
                return Err("price a literal path".into());
            }
            route.price.chain()?;
            if let Some(page) = &route.mint_page {
                if page.is_empty()
                    || page.len() > 200
                    || page.contains(['*', ',', ';', '=', ':'])
                    || page.chars().any(char::is_whitespace)
                    || secret.as_deref().unwrap_or("").is_empty()
                {
                    return Err("mint needs one page and an account secret".into());
                }
            }
        }
        let db = Connection::open(&cfg.ledger)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS x402_nonce (
            payer TEXT, nonce TEXT, PRIMARY KEY(payer,nonce))",
        )?;
        Ok(Self {
            cfg,
            http: http()?,
            db: Mutex::new(db),
            secret,
        })
    }

    async fn post(&self, op: &str, body: &Value) -> Result<Value> {
        let url = format!("{}/{op}", self.cfg.facilitator.trim_end_matches('/'));
        let r = self.http.post(url).json(body).send().await?;
        if !r.status().is_success() {
            return Err("facilitator unavailable".into());
        }
        Ok(r.json().await?)
    }

    // r[impl x402.gate]
    pub(crate) async fn admit(
        &self,
        uri: &str,
        proof: &str,
    ) -> std::result::Result<Headers, (u16, Headers)> {
        let path = uri.split('?').next().unwrap_or_default();
        if path.contains(['%', '\\']) || path.split('/').any(|s| matches!(s, "." | "..")) {
            return Err((400, vec![]));
        }
        // Page routing strips outer slashes. A spelling alias must never skip the gate.
        let canonical = format!(
            "/{}",
            path.split('/')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("/")
        );
        let Some(route) = self.cfg.routes.get(&canonical) else {
            return Ok(vec![]);
        };
        if canonical != path {
            return Err((400, vec![]));
        }
        let resource = json!({"url":format!("{}{uri}", self.cfg.origin)});
        let challenge = || {
            (
                402,
                vec![
                    (
                        "payment-required".into(),
                        encode(&json!({
                            "x402Version":2,"resource":resource,"accepts":[route.price]
                        })),
                    ),
                    ("cache-control".into(), "private, no-store".into()),
                ],
            )
        };
        let payload = decode(proof).map_err(|_| challenge())?;
        if payload.get("resource").is_some() && payload["resource"]["url"] != resource["url"] {
            return Err(challenge());
        }
        let a = route.price.verify(&payload).map_err(|_| challenge())?;
        let unavailable = || (502, Headers::new());
        let seen: bool = self
            .db
            .lock()
            .map_err(|_| unavailable())?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM x402_nonce WHERE payer=?1 AND nonce=?2)",
                params![a.from.to_ascii_lowercase(), a.nonce.to_ascii_lowercase()],
                |row| row.get(0),
            )
            .map_err(|_| unavailable())?;
        if seen {
            return Err((409, vec![]));
        }
        let body =
            json!({"x402Version":2,"paymentPayload":payload,"paymentRequirements":route.price});
        let verified = self
            .post("verify", &body)
            .await
            .map_err(|_| unavailable())?;
        if verified["isValid"] != true || !payer_matches(&verified, &a.from) {
            return Err(challenge());
        }
        if number(&a.valid_before).map_err(|_| challenge())? <= now() {
            return Err(challenge());
        }
        let fresh = self
            .db
            .lock()
            .map_err(|_| unavailable())?
            .execute(
                "INSERT OR IGNORE INTO x402_nonce VALUES (?1,?2)",
                params![a.from.to_ascii_lowercase(), a.nonce.to_ascii_lowercase()],
            )
            .map_err(|_| unavailable())?;
        if fresh != 1 {
            return Err((409, vec![]));
        }
        let receipt = self
            .post("settle", &body)
            .await
            .map_err(|_| unavailable())?;
        if !settled(&receipt, &route.price.network, &a.from) {
            return Err(unavailable());
        }
        let mut headers = vec![
            ("payment-response".into(), encode(&receipt)),
            ("cache-control".into(), "private, no-store".into()),
        ];
        if let Some(page) = &route.mint_page {
            let t = now() * 1000;
            let token = keycard::mint(
                self.secret.as_deref().ok_or_else(unavailable)?,
                &keycard::Grant {
                    id: hex::encode(hash(format!("{}{}", a.from, a.nonce)))[..24].into(),
                    parent: String::new(),
                    label: "x402".into(),
                    scope: format!("page:{page}"),
                    powers: "read".into(),
                    delegate: false,
                    ttl: "2h".into(),
                    exp: t + 300_000,
                    fx: String::new(),
                    budget: 0,
                    guard: String::new(),
                    iat: t,
                },
            )
            .map_err(|_| unavailable())?;
            headers.push(("memex-key".into(), token));
        }
        Ok(headers)
    }

    pub(crate) fn layer(self: Arc<Self>, router: Router) -> Router {
        router.layer(middleware::from_fn_with_state(self, paid))
    }
}
fn payer_matches(v: &Value, payer: &str) -> bool {
    v.get("payer").is_none()
        || v["payer"]
            .as_str()
            .is_some_and(|p| p.eq_ignore_ascii_case(payer))
}
fn settled(v: &Value, network: &str, payer: &str) -> bool {
    v["success"] == true
        && v["network"] == network
        && payer_matches(v, payer)
        && !v["transaction"].as_str().unwrap_or("").is_empty()
}
async fn paid(State(gate): State<Arc<Gate>>, req: Request, next: Next) -> Response {
    gate.run(req, move |req| next.run(req)).await
}

impl Gate {
    pub(crate) async fn run<F, Fut>(&self, mut req: Request, next: F) -> Response
    where
        F: FnOnce(Request) -> Fut,
        Fut: std::future::Future<Output = Response>,
    {
        let proof = req.headers_mut().remove("payment-signature");
        let proof = proof.as_ref().and_then(|v| v.to_str().ok()).unwrap_or("");
        let uri = req
            .uri()
            .path_and_query()
            .map(|v| v.as_str())
            .unwrap_or("/");
        let (mut res, headers) = match self.admit(uri, proof).await {
            Ok(headers) => (next(req).await, headers),
            Err((status, h)) => (
                StatusCode::from_u16(status)
                    .unwrap_or(StatusCode::BAD_GATEWAY)
                    .into_response(),
                h,
            ),
        };
        for (name, value) in headers {
            if let (Ok(k), Ok(v)) = (name.parse::<axum::http::HeaderName>(), value.parse()) {
                res.headers_mut().insert(k, v);
            }
        }
        res
    }
}
