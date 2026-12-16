//! One keyed bridge per tenant. Only Keycards cross the authorization boundary.
use crate::{auth, http::Req};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as URL},
    Engine,
};
use literate_seal::{
    keycard::{self, Grant},
    roster::Principal,
};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs,
    path::Path,
};

mod oidc;
mod saml;
mod scim;

type Result<T> = std::result::Result<T, &'static str>;
fn require(ok: bool, e: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(e)
    }
}
fn principal_id(s: &str) -> String {
    literate_seal::hex_lower(digest::digest(&digest::SHA256, s.as_bytes()).as_ref())
}
fn random() -> Result<String> {
    let mut b = [0; 32];
    SystemRandom::new().fill(&mut b).map_err(|_| "entropy")?;
    Ok(URL.encode(b))
}
fn hash(data: impl AsRef<[u8]>) -> String {
    URL.encode(digest::digest(&digest::SHA256, data.as_ref()))
}
fn now() -> u64 {
    chrono::Utc::now().timestamp() as u64
}
fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
fn string<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("missing_field")
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    tenant_id: String,
    verified_domains: Set<String>,
    sso_required: bool,
    scim_sha256: String,
    scim_issuer: Option<String>,
    max_ttl: u64,
    rules: Map<String, Rule>,
    oidc: Option<oidc::Config>,
    saml: Option<saml::Config>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    circle: String,
    shelf: String,
    powers: String,
    effects: String,
    budget: u64,
    ttl: u64,
}
impl Policy {
    fn load(dir: &Path) -> Result<Self> {
        let raw = fs::read(dir.join("sso.json")).map_err(|_| "policy")?;
        let p: Self = serde_json::from_slice(&raw).map_err(|_| "policy")?;
        require(
            slug(&p.tenant_id)
                && (1..=7200).contains(&p.max_ttl)
                && !p.verified_domains.is_empty()
                && p.verified_domains
                    .iter()
                    .all(|s| s.split('.').all(slug) && s.to_ascii_lowercase() == *s)
                && URL.decode(&p.scim_sha256).is_ok_and(|b| b.len() == 32)
                && (p.oidc.is_some() || p.saml.is_some()),
            "policy",
        )?;
        if let Some(o) = &p.oidc {
            o.validate()?
        }
        if let Some(s) = &p.saml {
            s.validate()?;
            require(
                !p.oidc.as_ref().is_some_and(|o| o.issuer == s.issuer),
                "issuer",
            )?
        }
        // Equal subjects from different providers are distinct people. Only
        // the designated directory issuer may inherit SCIM memberships.
        if p.oidc.is_some() && p.saml.is_some() {
            require(p.scim_issuer.is_some(), "scim_issuer")?;
        }
        if let Some(issuer) = &p.scim_issuer {
            require(
                p.oidc.as_ref().is_some_and(|o| &o.issuer == issuer)
                    || p.saml.as_ref().is_some_and(|s| &s.issuer == issuer),
                "scim_issuer",
            )?;
        }
        for (name, r) in &p.rules {
            require(
                !name.is_empty()
                    && Principal::parse(&format!("g:{}", r.circle)).is_ok()
                    && r.shelf.split('/').all(slug)
                    && (1..=p.max_ttl).contains(&r.ttl),
                "rule",
            )?;
            keycard::check_grant(&p.grant(r, String::new(), String::new())).map_err(|_| "grant")?;
        }
        Ok(p)
    }
    fn grant(&self, r: &Rule, id: String, label: String) -> Grant {
        let iat = now() * 1000;
        Grant {
            id,
            label,
            parent: String::new(),
            scope: format!("shelf:{}/{}", self.tenant_id, r.shelf),
            powers: r.powers.clone(),
            delegate: false,
            ttl: "2h".into(),
            exp: iat + r.ttl * 1000,
            fx: r.effects.clone(),
            budget: r.budget,
            guard: String::new(),
            iat,
        }
    }
    fn fingerprint(&self) -> String {
        hash(serde_json::to_vec(self).unwrap())
    }
}

struct Identity {
    issuer: String,
    subject: String,
    email: String,
    groups: Set<String>,
}
#[derive(Serialize, Deserialize)]
struct Session {
    issuer: String,
    external_id: String,
    person: String,
    group: String,
    circle: String,
    exp: u64,
    policy: String,
}
#[derive(Serialize, Deserialize, Default, Clone)]
struct Directory {
    users: Map<String, Value>,
    groups: Map<String, Value>,
    suspended: Set<String>,
    managed: Set<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    tenant: String,
    bindings: Map<String, String>,
    sessions: Map<String, Session>,
    directory: Directory,
    requests: Map<String, (u64, String, String)>,
    replay: Map<String, u64>,
    audit: Vec<Value>,
}
impl Ledger {
    fn log(&mut self, event: &str, detail: Value) {
        self.audit
            .push(json!({"time":now(),"tenant":self.tenant,"event":event,"detail":detail}))
    }
    fn revoke(&mut self, id: &str) -> Result<()> {
        let s = self.sessions.remove(id).ok_or("not_found")?;
        self.log("revoke", json!({"jti":id,"externalId":s.external_id}));
        Ok(())
    }
    // r[impl app.agent-mcp.sso]
    fn login(&mut self, p: &Policy, i: Identity, root: &str) -> Result<Value> {
        let (local, domain) = i.email.split_once('@').ok_or("domain")?;
        require(
            !local.is_empty()
                && !i.email.chars().any(char::is_whitespace)
                && p.verified_domains.contains(&domain.to_ascii_lowercase()),
            "domain",
        )?;
        require(!self.directory.suspended.contains(&i.subject), "suspended")?;
        let binding = json!([p.tenant_id, i.issuer, i.subject]).to_string();
        let groups = self.directory.grants(p, &i.issuer, &i.subject, i.groups);
        require(groups.iter().any(|g| p.rules.contains_key(g)), "unmapped")?;
        if !self.bindings.contains_key(&binding) {
            let person = Principal::Person(principal_id(&random()?)).slot();
            self.log("jit", json!({"binding":binding,"person":person}));
            self.bindings.insert(binding.clone(), person);
        }
        let person = self.bindings[&binding].clone();
        let mut cards = vec![];
        for group in groups {
            let Some(rule) = p.rules.get(&group) else {
                continue;
            };
            let circle = Principal::Group(rule.circle.clone()).slot();
            let g = p.grant(rule, random()?, format!("{person} {circle}"));
            let token = keycard::mint(root, &g).map_err(|_| "grant")?;
            cards.push(
                json!({"group":group,"circle":circle,"keycard":token,"jti":g.id,"expires":g.exp}),
            );
            self.log("mint", json!({"person":person,"jti":g.id,"group":group}));
            self.sessions.insert(
                g.id,
                Session {
                    issuer: i.issuer.clone(),
                    external_id: i.subject.clone(),
                    person: person.clone(),
                    group,
                    circle,
                    exp: g.exp,
                    policy: p.fingerprint(),
                },
            );
        }
        self.log("sign_in", json!({"person":person,"issuer":i.issuer}));
        Ok(json!({"person":person,"cards":cards}))
    }
}

// Lock a stable inode across processes. Publish state before returning any token.
fn transaction<T>(dir: &Path, p: &Policy, f: impl FnOnce(&mut Ledger) -> Result<T>) -> Result<T> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("sso.lock"))
        .map_err(|_| "lock")?;
    lock.lock().map_err(|_| "lock")?;
    let file = dir.join("sso-ledger.json");
    let mut l: Ledger = match fs::read(&file) {
        Ok(data) => serde_json::from_slice(&data).map_err(|_| "ledger")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ledger {
            tenant: p.tenant_id.clone(),
            ..Default::default()
        },
        _ => return Err("ledger"),
    };
    require(l.tenant == p.tenant_id, "tenant")?;
    l.requests.retain(|_, v| v.0 > now());
    l.replay.retain(|_, exp| *exp > now());
    let fingerprint = p.fingerprint();
    l.sessions
        .retain(|_, s| s.exp > now() * 1000 && s.policy == fingerprint);
    let result = f(&mut l);
    if let Err(e) = &result {
        l.log("reject", json!(e))
    }
    let tmp = dir.join(format!(".sso-{}", random()?));
    fs::write(&tmp, serde_json::to_vec(&l).map_err(|_| "ledger")?)
        .and_then(|_| fs::rename(tmp, file))
        .map_err(|_| "ledger")?;
    result
}
fn secret(dir: &Path, p: &Policy) -> Result<String> {
    let root = fs::read_to_string(dir.join("root.key")).map_err(|_| "root")?;
    require(!root.trim().is_empty(), "root")?;
    Ok(hash(format!("memex/sso/{}/{}", p.tenant_id, root.trim())))
}
pub(crate) fn verify(dir: &Path, token: Option<&str>, ms: u64) -> Result<Option<keycard::Keycard>> {
    if !dir.join("sso.json").try_exists().map_err(|_| "policy")? {
        require(
            !dir.join("sso-ledger.json")
                .try_exists()
                .map_err(|_| "policy")?,
            "policy",
        )?;
        return Ok(None);
    }
    let p = Policy::load(dir)?;
    let k = keycard::verify(
        token.unwrap_or_default(),
        &secret(dir, &p)?,
        &auth::revoked_ids(dir),
        ms,
    );
    match k {
        Ok(k) => {
            // A rename publishes a complete snapshot. Reads need no writer lock.
            let data = fs::read(dir.join("sso-ledger.json")).map_err(|_| "ledger")?;
            let l: Ledger = serde_json::from_slice(&data).map_err(|_| "ledger")?;
            require(
                l.tenant == p.tenant_id
                    && k.chain.len() == 1
                    && l.sessions
                        .get(&k.effective().id)
                        .is_some_and(|s| s.policy == p.fingerprint()),
                "revoked",
            )?;
            Ok(Some(k))
        }
        Err(_) if p.sso_required => Err("sso_required"),
        _ => Ok(None),
    }
}

async fn route(dir: &Path, r: &Req) -> Result<(u16, Value)> {
    let p = Policy::load(dir)?;
    if r.path.starts_with("/scim/v2/") {
        return scim::serve(dir, &p, r);
    }
    require(r.method == "POST", "method")?;
    let body = r.json().map_err(|_| "json")?;
    let protocol = match r.path.as_str() {
        "/sso/oidc/start" => "oidc",
        "/sso/saml/start" => "saml",
        _ => "",
    };
    if !protocol.is_empty() {
        return transaction(dir, &p, |l| {
            let id = format!("_{}", random()?);
            let nonce = random()?;
            let challenge = if protocol == "oidc" {
                let c = string(&body, "code_challenge")?;
                require(
                    p.oidc.is_some() && URL.decode(c).is_ok_and(|v| v.len() == 32),
                    "pkce",
                )?;
                c
            } else {
                require(p.saml.is_some(), "saml")?;
                ""
            };
            l.requests
                .insert(id.clone(), (now() + 300, nonce.clone(), challenge.into()));
            if protocol == "saml" {
                let request = p.saml.as_ref().ok_or("saml")?.request(&id);
                Ok((200, json!({"request_id":id,"SAMLRequest":request})))
            } else {
                Ok((
                    200,
                    json!({"state":id,"nonce":nonce,"code_challenge_method":"S256"}),
                ))
            }
        });
    }
    let root = secret(dir, &p)?;
    match r.path.as_str() {
        "/sso/oidc" => {
            let o = p.oidc.as_ref().ok_or("oidc")?;
            let nonce = transaction(dir, &p, |l| o.consume(l, &body))?;
            let identity = o.exchange(&body, &nonce).await;
            transaction(dir, &p, |l| Ok((200, l.login(&p, identity?, &root)?)))
        }
        "/sso/saml" => transaction(dir, &p, |l| {
            let i = p
                .saml
                .as_ref()
                .ok_or("saml")?
                .verify(l, string(&body, "SAMLResponse")?)?;
            Ok((200, l.login(&p, i, &root)?))
        }),
        _ => Err("not_found"),
    }
}
pub(crate) async fn handle(dir: &Path, r: &Req) -> (u16, Value) {
    route(dir,r).await.unwrap_or_else(|e|{
 let code=match e{"unauthorized"=>401,"not_found"=>404,"conflict"=>409,_=>400};
 (code,json!({"schemas":["urn:ietf:params:scim:api:messages:2.0:Error"],"status":code.to_string(),"detail":e,"code":e}))
 })
}

/// Local administration only. Never accept an admin operation over HTTP.
pub fn admin(args: &[String]) -> std::result::Result<Value, &'static str> {
    let dir = auth::store_dir();
    let p = Policy::load(&dir)?;
    require(args.get(1) == Some(&p.tenant_id), "tenant")?;
    match args.first().map(String::as_str) {
        Some("validate") => Ok(json!({"valid":true,"tenant":p.tenant_id})),
        Some("inspect") => {
            let mut v = json!(p);
            v.as_object_mut().unwrap().remove("scim_sha256");
            Ok(v)
        }
        Some("preview") => {
            let mut grants = vec![];
            for group in args.iter().skip(2).collect::<Set<_>>() {
                if let Some(r) = p.rules.get(group) {
                    let g = p.grant(r, String::new(), String::new());
                    grants.push(json!({"group":group,"circle":r.circle,"scope":g.scope,"powers":g.powers,"ttl":r.ttl,"effects":g.fx,"budget":g.budget}))
                }
            }
            Ok(json!(grants))
        }
        Some("list") => transaction(&dir, &p, |l| Ok(json!(l.sessions))),
        Some("scim") => transaction(&dir, &p, |l| Ok(json!(l.directory))),
        Some("revoke") => transaction(&dir, &p, |l| {
            l.revoke(args.get(2).ok_or("jti")?)?;
            Ok(json!({"revoked":true}))
        }),
        _ => Err("command"),
    }
}

#[cfg(test)]
mod tests;
