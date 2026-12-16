//! Strict assertion-signature profile. One reference, enveloped RSA-SHA256,
//! exclusive C14N without comments, unqualified attributes only.
use super::*;
use roxmltree::{Document, Node};
use x509_parser::{parse_x509_certificate, public_key::PublicKey};

const A: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
const P: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
const D: &str = "http://www.w3.org/2000/09/xmldsig#";
const C: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const RSA: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
const SHA: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const ENV: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub issuer: String,
    entity_id: String,
    acs_url: String,
    certificate: String,
    #[serde(default)]
    allow_idp_initiated: bool,
}

fn one<'a>(n: Node<'a, 'a>, ns: &str, name: &str) -> Result<Node<'a, 'a>> {
    let mut xs = n.children().filter(|v| v.has_tag_name((ns, name)));
    let v = xs.next().ok_or("structure")?;
    require(xs.next().is_none(), "duplicate")?;
    Ok(v)
}
fn attr<'a>(n: Node<'a, 'a>, k: &str) -> Result<&'a str> {
    n.attribute(k)
        .filter(|s| !s.trim().is_empty())
        .ok_or("attribute")
}
fn leaf<'a>(n: Node<'a, 'a>) -> Result<&'a str> {
    require(
        n.children().count() == 1 && n.first_child().is_some_and(|v| v.is_text()),
        "mixed",
    )?;
    n.text().filter(|s| !s.trim().is_empty()).ok_or("empty")
}
fn b64(s: &str) -> Result<Vec<u8>> {
    STANDARD
        .decode(s.split_whitespace().collect::<String>())
        .map_err(|_| "base64")
}
fn date(n: Node, k: &str) -> Result<u64> {
    chrono::DateTime::parse_from_rfc3339(attr(n, k)?)
        .map_err(|_| "time")?
        .timestamp()
        .try_into()
        .map_err(|_| "time")
}
fn algorithm(n: Node, uri: &str) -> Result<()> {
    require(
        n.attribute("Algorithm") == Some(uri) && !n.children().any(|x| x.is_element()),
        "algorithm",
    )
}

// Read the lexical QName. Reconstructing it by URI is ambiguous under aliases.
fn canon(n: Node, skip: Option<Node>, mut rendered: Map<String, String>) -> Result<String> {
    let raw = &n.document().input_text()[n.range().start + 1..];
    let name = raw
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '>'))
        .next()
        .ok_or("qname")?;
    let prefix = name.split_once(':').map_or("", |x| x.0);
    let ns = n.tag_name().namespace().ok_or("namespace")?;
    require([A, P, D].contains(&ns), "namespace")?;
    let mut out = format!("<{name}");
    if rendered.get(prefix).is_none_or(|s| s != ns) {
        let colon = if prefix.is_empty() {
            String::new()
        } else {
            format!(":{prefix}")
        };
        out.push_str(&format!(" xmlns{colon}=\"{ns}\""));
        rendered.insert(prefix.into(), ns.into());
    }
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('\r', "&#xD;")
    };
    let mut attrs: Vec<_> = n.attributes().collect();
    attrs.sort_by_key(|a| a.name());
    for a in attrs {
        require(a.namespace().is_none(), "namespace")?;
        let s = escape(a.value())
            .replace('"', "&quot;")
            .replace('\t', "&#x9;")
            .replace('\n', "&#xA;");
        out.push_str(&format!(" {}=\"{s}\"", a.name()));
    }
    out.push('>');
    for ch in n.children() {
        if Some(ch) == skip {
            continue;
        }
        if ch.is_text() {
            out.push_str(&escape(ch.text().unwrap()).replace('>', "&gt;"))
        } else {
            require(ch.is_element(), "xml")?;
            out.push_str(&canon(ch, skip, rendered.clone())?)
        }
    }
    out.push_str(&format!("</{name}>"));
    Ok(out)
}
impl Config {
    pub fn request(&self, id: &str) -> String {
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        STANDARD.encode(format!(r#"<AuthnRequest xmlns="{P}" ID="{id}" Version="2.0" IssueInstant="{time}" AssertionConsumerServiceURL="{}" ProtocolBinding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST"><Issuer xmlns="{A}">{}</Issuer></AuthnRequest>"#,escape(&self.acs_url),escape(&self.entity_id)))
    }
    fn public(&self) -> Result<Vec<u8>> {
        let bytes = b64(&self.certificate)?;
        let (rest, cert) = parse_x509_certificate(&bytes).map_err(|_| "certificate")?;
        require(
            rest.is_empty()
                && cert.validity().is_valid()
                && matches!(cert.public_key().parsed(), Ok(PublicKey::RSA(_))),
            "certificate",
        )?;
        Ok(cert.public_key().subject_public_key.data.to_vec())
    }
    pub fn validate(&self) -> Result<()> {
        require(
            !self.issuer.is_empty()
                && !self.entity_id.is_empty()
                && self.acs_url.starts_with("https://"),
            "saml",
        )?;
        self.public().map(|_| ())
    }
    // r[impl app.agent-mcp.saml]
    fn signed<'a>(&self, doc: &'a Document<'a>) -> Result<Node<'a, 'a>> {
        let root = doc.root_element();
        require(root.has_tag_name((P, "Response")), "response")?;
        let mut ids = Set::new();
        for n in doc.descendants() {
            require(
                !n.is_comment() && !n.is_pi() && n.ancestors().take(34).count() < 34,
                "xml",
            )?;
            for a in n
                .attributes()
                .filter(|a| a.name().eq_ignore_ascii_case("id"))
            {
                require(ids.insert(a.value()), "duplicate_id")?
            }
        }
        for name in [
            "Assertion",
            "Signature",
            "SignedInfo",
            "Reference",
            "KeyInfo",
        ] {
            require(
                doc.descendants()
                    .filter(|n| n.tag_name().name() == name)
                    .count()
                    <= 1,
                "wrapping",
            )?
        }
        let a = one(root, A, "Assertion")?;
        let sig = one(a, D, "Signature")?;
        let info = one(sig, D, "SignedInfo")?;
        let reference = one(info, D, "Reference")?;
        let id = attr(a, "ID")?;
        require(
            slug(id) && attr(reference, "URI")? == format!("#{id}"),
            "reference",
        )?;
        algorithm(one(info, D, "CanonicalizationMethod")?, C)?;
        algorithm(one(info, D, "SignatureMethod")?, RSA)?;
        algorithm(one(reference, D, "DigestMethod")?, SHA)?;
        let ts: Vec<_> = one(reference, D, "Transforms")?
            .children()
            .filter(Node::is_element)
            .collect();
        require(
            ts.len() == 2 && ts.iter().all(|n| n.has_tag_name((D, "Transform"))),
            "transforms",
        )?;
        algorithm(ts[0], ENV)?;
        algorithm(ts[1], C)?;
        if let Some(k) = sig.children().find(|n| n.has_tag_name((D, "KeyInfo"))) {
            let cert = one(one(k, D, "X509Data")?, D, "X509Certificate")?;
            require(b64(leaf(cert)?)? == b64(&self.certificate)?, "pin")?
        }
        let signature = b64(leaf(one(sig, D, "SignatureValue")?)?)?;
        signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA256, self.public()?)
            .verify(canon(info, None, Map::new())?.as_bytes(), &signature)
            .map_err(|_| "signature")?;
        let bytes = canon(a, Some(sig), Map::new())?;
        require(
            digest::digest(&digest::SHA256, bytes.as_bytes()).as_ref()
                == b64(leaf(one(reference, D, "DigestValue")?)?)?,
            "digest",
        )?;
        Ok(a)
    }
    pub fn verify(&self, l: &mut Ledger, encoded: &str) -> Result<Identity> {
        require(encoded.len() < 1024 * 1024, "size")?;
        let raw = String::from_utf8(b64(encoded)?).map_err(|_| "xml")?;
        require(!raw.contains("<!"), "dtd")?;
        let doc = Document::parse(&raw).map_err(|_| "xml")?;
        let a = self.signed(&doc)?;
        require(
            attr(a, "Version")? == "2.0" && leaf(one(a, A, "Issuer")?)? == self.issuer,
            "issuer",
        )?;
        let subject = one(a, A, "Subject")?;
        let confirm = one(subject, A, "SubjectConfirmation")?;
        require(
            attr(confirm, "Method")? == "urn:oasis:names:tc:SAML:2.0:cm:bearer",
            "bearer",
        )?;
        let data = one(confirm, A, "SubjectConfirmationData")?;
        require(attr(data, "Recipient")? == self.acs_url, "recipient")?;
        let c = one(a, A, "Conditions")?;
        require(
            c.children().filter(Node::is_element).count() == 1
                && leaf(one(one(c, A, "AudienceRestriction")?, A, "Audience")?)? == self.entity_id,
            "audience",
        )?;
        let end = date(c, "NotOnOrAfter")?;
        let start = date(c, "NotBefore")?;
        require(
            start < end
                && start <= now() + 30
                && end > now()
                && date(data, "NotOnOrAfter")? > now(),
            "time",
        )?;
        let id = attr(a, "ID")?;
        require(!l.replay.contains_key(id), "replay")?;
        match data.attribute("InResponseTo") {
            Some(req) => require(
                l.requests.remove(req).is_some_and(|v| v.2.is_empty()),
                "request",
            )?,
            None => require(self.allow_idp_initiated, "request")?,
        }
        let mut attrs = Map::new();
        for x in one(a, A, "AttributeStatement")?
            .children()
            .filter(Node::is_element)
        {
            require(x.has_tag_name((A, "Attribute")), "attribute")?;
            let mut values = vec![];
            for v in x.children().filter(Node::is_element) {
                require(v.has_tag_name((A, "AttributeValue")), "attribute")?;
                values.push(leaf(v)?.to_owned())
            }
            require(
                attrs.insert(attr(x, "Name")?, values).is_none(),
                "duplicate",
            )?
        }
        let email = attrs
            .remove("email")
            .filter(|v| v.len() == 1)
            .ok_or("email")?
            .remove(0);
        l.replay.insert(id.into(), end);
        Ok(Identity {
            issuer: self.issuer.clone(),
            subject: leaf(one(subject, A, "NameID")?)?.into(),
            email,
            groups: attrs
                .remove("groups")
                .unwrap_or_default()
                .into_iter()
                .collect(),
        })
    }
}
