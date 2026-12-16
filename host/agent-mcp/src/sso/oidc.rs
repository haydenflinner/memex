use super::*;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub issuer: String,
    client_id: String,
    token_endpoint: String,
    redirect_uri: String,
    pkce: String,
    jwks: Keys,
}
#[derive(Deserialize, Serialize)]
struct Keys {
    keys: Vec<Key>,
}
#[derive(Deserialize, Serialize)]
struct Key {
    kid: String,
    kty: String,
    alg: String,
    n: String,
    e: String,
    #[serde(rename = "use")]
    usage: Option<String>,
}
#[derive(Deserialize)]
struct Header {
    kid: String,
    alg: String,
    crit: Option<Value>,
}
#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: String,
    azp: Option<String>,
    iat: u64,
    exp: u64,
    nbf: Option<u64>,
    nonce: String,
    email: String,
    email_verified: bool,
    groups: Option<Set<String>>,
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        let url = reqwest::Url::parse(&self.token_endpoint).map_err(|_| "endpoint")?;
        require(
            url.scheme() == "https" || (cfg!(test) && url.host_str() == Some("127.0.0.1")),
            "endpoint",
        )?;
        require(
            self.issuer.starts_with("https://")
                && !self.client_id.is_empty()
                && !self.redirect_uri.is_empty()
                && self.pkce == "S256"
                && !self.jwks.keys.is_empty(),
            "oidc",
        )?;
        let mut kids = Set::new();
        for k in &self.jwks.keys {
            require(
                !k.kid.is_empty()
                    && kids.insert(&k.kid)
                    && k.alg == "RS256"
                    && k.kty == "RSA"
                    && k.usage.as_deref().unwrap_or("sig") == "sig"
                    && URL.decode(&k.n).is_ok_and(|b| b.len() >= 256)
                    && k.e == "AQAB",
                "algorithm",
            )?
        }
        Ok(())
    }
    pub fn consume(&self, l: &mut Ledger, b: &Value) -> Result<String> {
        let (_, nonce, challenge) = l.requests.remove(string(b, "state")?).ok_or("state")?;
        let verifier = string(b, "code_verifier")?;
        require(
            (43..=128).contains(&verifier.len())
                && verifier
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c))
                && hash(verifier) == challenge,
            "pkce",
        )?;
        Ok(nonce)
    }
    // r[impl app.agent-mcp.oidc]
    pub async fn exchange(&self, b: &Value, nonce: &str) -> Result<Identity> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|_| "client")?;
        let response = client
            .post(&self.token_endpoint)
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &self.client_id),
                ("redirect_uri", &self.redirect_uri),
                ("code", string(b, "code")?),
                ("code_verifier", string(b, "code_verifier")?),
            ])
            .send()
            .await
            .map_err(|_| "exchange")?;
        require(response.status().is_success(), "exchange")?;
        let result: Value = response.json().await.map_err(|_| "exchange")?;
        self.verify(string(&result, "id_token")?, nonce)
    }
    fn verify(&self, jwt: &str, nonce: &str) -> Result<Identity> {
        let decode = |s: &str| URL.decode(s).map_err(|_| "jwt");
        let (msg, sig) = jwt.rsplit_once('.').ok_or("jwt")?;
        let (h, p) = msg.split_once('.').ok_or("jwt")?;
        let h: Header = serde_json::from_slice(&decode(h)?).map_err(|_| "algorithm")?;
        require(h.alg == "RS256" && h.crit.is_none(), "algorithm")?;
        let k = self
            .jwks
            .keys
            .iter()
            .find(|k| k.kid == h.kid)
            .ok_or("kid")?;
        signature::RsaPublicKeyComponents {
            n: decode(&k.n)?,
            e: decode(&k.e)?,
        }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            msg.as_bytes(),
            &decode(sig)?,
        )
        .map_err(|_| "signature")?;
        let c: Claims = serde_json::from_slice(&decode(p)?).map_err(|_| "claims")?;
        require(
            c.iss == self.issuer
                && c.aud == self.client_id
                && c.azp.as_ref().is_none_or(|a| a == &self.client_id)
                && !c.sub.trim().is_empty(),
            "identity",
        )?;
        require(
            c.exp > now()
                && c.iat <= now() + 30
                && c.iat >= now() - 330
                && c.nbf.unwrap_or_default() <= now() + 30,
            "time",
        )?;
        require(c.nonce == nonce, "nonce")?;
        require(c.email_verified, "email_verified")?;
        Ok(Identity {
            issuer: c.iss,
            subject: c.sub,
            email: c.email,
            groups: c.groups.unwrap_or_default(),
        })
    }
}
