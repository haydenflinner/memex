use super::*;
use std::{collections::BTreeSet, env, fs, path::PathBuf};

// Reserve before signing. A signed transfer may be redeemed even if the
// retry times out. Never refund on the strength of a transport error.
// r[impl x402.cap]
fn reserve(db: &mut Connection, card: &keycard::Keycard, price: &Price) -> Result<()> {
    let amount = number(&price.amount)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS spend (id TEXT PRIMARY KEY, used INTEGER NOT NULL)",
    )?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for g in &card.chain {
        let cap = keycard::Pay::read(&g.fx).ok_or("missing +Pay")?;
        if !g.guard.is_empty()
            || amount > cap.limit
            || !cap.networks.contains(&price.network.as_str())
            || !cap
                .assets
                .contains(&price.asset.to_ascii_lowercase().as_str())
        {
            return Err("outside +Pay grant".into());
        }
        let amount_i64 = i64::try_from(amount).map_err(|_| "+Pay amount out of range")?;
        let room_i64 = i64::try_from(cap.total - amount).map_err(|_| "+Pay budget out of range")?;
        let changed = tx.execute(
            "INSERT INTO spend VALUES (?1,?2)
            ON CONFLICT(id) DO UPDATE SET used=used+?2 WHERE used<=?3",
            params![g.id, amount_i64, room_i64],
        )?;
        if changed != 1 {
            return Err("+Pay budget exhausted".into());
        }
    }
    tx.commit()?;
    Ok(())
}

fn wallet(price: &Price, resource: &Value, target: &str, write: bool) -> Result<Value> {
    let dir = match env::var_os("MEMEX_KEYCARDS_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(env::var_os("HOME").ok_or("HOME")?).join(".memex/keycards"),
    };
    let secret = fs::read_to_string(dir.join("root.key"))?;
    if secret.trim().is_empty() {
        return Err("empty account secret".into());
    }
    let mut revoked = BTreeSet::new();
    for line in fs::read_to_string(dir.join("keys.tsv"))?.lines() {
        let (block, flag) = line.split_once('\t').ok_or("invalid key store")?;
        match flag {
            "1" => {
                revoked.insert(keycard::parse_payload(block)?.id);
            }
            "0" => (),
            _ => return Err("invalid revocation".into()),
        }
    }
    let card = keycard::verify(
        &env::var("MEMEX_KEY")?,
        secret.trim(),
        &revoked,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64,
    )?;
    if !keycard::allows(&card, if write { "edit" } else { "read" }, target) {
        return Err("outside Keycard scope".into());
    }
    let key = SigningKey::from_slice(&bytes::<32>(&env::var("MEMEX_X402_KEY")?)?)
        .map_err(|_| "invalid wallet key")?;
    let mut db = Connection::open(dir.join("x402.sqlite"))?;
    reserve(&mut db, &card, price)?;
    price.sign(&key, resource)
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> Result<&'a str> {
    Ok(h.get(name).ok_or("missing x402 header")?.to_str()?)
}

/// Read one challenge and retry once. Never send local account secrets to a resource.
pub async fn command(args: Vec<String>) -> Result<()> {
    let (url, recipient, body) = match args.as_slice() {
        [op, url] if op == "quote" => (url, None, None),
        [op, url, to] if op == "get" => (url, Some(to), None),
        [op, url, to, data] if op == "post" => (url, Some(to), Some(data)),
        _ => return Err("expected quote URL | get URL PAY_TO | post URL PAY_TO JSON".into()),
    };
    let url = endpoint(url)?;
    let client = http()?;
    let vox_token = if url.path().starts_with("/_vox/") {
        if env::var("MEMEX_VOX_ORIGIN")? != url.origin().ascii_serialization() {
            return Err("unexpected vox origin".into());
        }
        Some(env::var("MEMEX_VOX_KEY")?)
    } else {
        None
    };
    let request = || {
        let mut req = match body {
            Some(data) => client
                .post(url.clone())
                .header("content-type", "application/json")
                .body(data.clone()),
            None => client.get(url.clone()),
        };
        if let Some(token) = &vox_token {
            req = req.bearer_auth(token);
        }
        req
    };
    let initial = request().send().await?;
    if initial.status() != StatusCode::PAYMENT_REQUIRED {
        return Err("expected HTTP 402".into());
    }
    let challenge = decode(header(initial.headers(), "payment-required")?)?;
    if challenge["x402Version"] != 2 || challenge["resource"]["url"] != url.as_str() {
        return Err("wrong resource or version".into());
    }
    let Some(to) = recipient else {
        println!("{challenge}");
        return Ok(());
    };
    let price: Price = serde_json::from_value(challenge["accepts"][0].clone())?;
    price.chain()?;
    if addr(to)? != addr(&price.pay_to)? {
        return Err("unexpected recipient".into());
    }
    let path = url.path().trim_start_matches('/');
    let target = path
        .strip_prefix("_vox/")
        .map(|m| format!("vox/{m}"))
        .unwrap_or_else(|| path.into());
    let proof = wallet(&price, &challenge["resource"], &target, body.is_some())?;
    let payer = proof["payload"]["authorization"]["from"]
        .as_str()
        .ok_or("payer")?;
    let reply = request()
        .header("payment-signature", encode(&proof))
        .send()
        .await?;
    let receipt = decode(header(reply.headers(), "payment-response")?)?;
    if !settled(&receipt, &price.network, payer) {
        return Err("invalid receipt".into());
    }
    let token = reply
        .headers()
        .get("memex-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let status = reply.status().as_u16();
    let text = reply.text().await?;
    println!(
        "{}",
        json!({"status":status,"body":text,"receipt":receipt,"keycard":token})
    );
    Ok(())
}
