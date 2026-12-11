//! Browser facade over `literate-seal` and `literate-names`: one
//! [`Keyring`] per app session, built from the device's endpoint secret
//! (the same ed25519 seed, the signing id and the wrap recipient are
//! the device's endpoint id). The logic lives in [`keyring`], tested
//! natively; this file only crosses the wasm boundary.
//!
//! Strings carry JSON (ops, views, records); byte arrays carry deltas
//! and envelopes. Errors arrive as thrown `Error`s whose message is the
//! keyring's reason, `need <id>` means fetch that roster and retry.

pub mod keyring;

use literate_seal::escrow;
use wasm_bindgen::prelude::*;

fn js(e: String) -> JsError {
    JsError::new(&e)
}

#[wasm_bindgen]
pub struct Keyring(keyring::Keyring);

#[wasm_bindgen]
impl Keyring {
    #[wasm_bindgen(constructor)]
    pub fn new(secret_hex: &str) -> Result<Keyring, JsError> {
        keyring::Keyring::new(secret_hex).map(Keyring).map_err(js)
    }

    pub fn device_id(&self) -> String {
        self.0.device_id()
    }
    /// `pq` or `classical`, the user-selectable signature suite.
    pub fn set_signature_mode(&mut self, mode: &str) -> Result<(), JsError> {
        self.0.set_signature_mode(mode).map_err(js)
    }
    pub fn signature_mode(&self) -> String {
        self.0.signature_mode()
    }
    pub fn person(&self) -> Option<String> {
        self.0.person()
    }
    pub fn set_person(&mut self, id: &str) {
        self.0.set_person(id)
    }
    pub fn keycard_hex(&self) -> Option<String> {
        self.0.keycard_hex()
    }
    pub fn set_keycard(&mut self, hex: &str) -> Result<(), JsError> {
        self.0.set_keycard(hex).map_err(js)
    }
    pub fn forget_keycard(&mut self) {
        self.0.forget_keycard()
    }
    pub fn hold_link(&mut self, secret_hex: &str) -> Result<String, JsError> {
        self.0.hold_link(secret_hex).map_err(js)
    }

    // rosters
    pub fn apply(&mut self, id: &str, ops_json: &str) -> Result<f64, JsError> {
        self.0.apply(id, ops_json).map(|s| s as f64).map_err(js)
    }
    pub fn has(&self, id: &str) -> bool {
        self.0.has(id)
    }
    pub fn seq(&self, id: &str) -> Option<f64> {
        self.0.seq(id).map(|s| s as f64)
    }
    pub fn drop_roster(&mut self, id: &str) {
        self.0.drop_roster(id)
    }
    pub fn ops_from(&self, id: &str, from: f64) -> Result<String, JsError> {
        self.0.ops_from(id, from as u64).map_err(js)
    }
    pub fn view(&self, id: &str) -> Result<String, JsError> {
        self.0.view(id).map_err(js)
    }
    pub fn role(&self, roster: &str, person: &str) -> Result<String, JsError> {
        self.0.role(roster, person).map_err(js)
    }
    pub fn is_bot(&self, person: &str, device: &str) -> bool {
        self.0.is_bot(person, device)
    }
    pub fn sub_proof(&self, page: &str) -> Result<String, JsError> {
        self.0.sub_proof(page).map_err(js)
    }
    pub fn cap_mint(
        &self,
        scope_json: &str,
        rights_json: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .cap_mint(scope_json, rights_json, at as u64)
            .map_err(js)
    }
    pub fn cap_attenuate(&self, token: &str, caveats_json: &str) -> Result<String, JsError> {
        self.0.cap_attenuate(token, caveats_json).map_err(js)
    }
    pub fn cap_verify(&self, token: &str, at: f64) -> Result<String, JsError> {
        self.0.cap_verify(token, at as u64).map_err(js)
    }
    pub fn page_keys(&self, page: &str) -> Result<String, JsError> {
        self.0.page_keys(page).map_err(js)
    }

    // ops
    pub fn new_person(&mut self, name: &str, at: f64) -> Result<String, JsError> {
        self.0.new_person(name, at as u64).map_err(js)
    }
    pub fn new_bot_person(
        &mut self,
        name: &str,
        controller: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .new_bot_person(name, controller, at as u64)
            .map_err(js)
    }
    pub fn new_roster(&self, id: &str, group: bool, at: f64) -> Result<String, JsError> {
        self.0.new_roster(id, group, at as u64).map_err(js)
    }
    pub fn add_member(
        &self,
        id: &str,
        principal: &str,
        role: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .add_member(id, principal, role, at as u64)
            .map_err(js)
    }
    pub fn set_role(
        &self,
        id: &str,
        principal: &str,
        role: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0.set_role(id, principal, role, at as u64).map_err(js)
    }
    pub fn remove_member(&self, id: &str, principal: &str, at: f64) -> Result<String, JsError> {
        self.0.remove_member(id, principal, at as u64).map_err(js)
    }
    pub fn set_public(&self, page: &str, access: &str, at: f64) -> Result<String, JsError> {
        self.0.set_public(page, access, at as u64).map_err(js)
    }
    pub fn rotate(&self, id: &str, at: f64) -> Result<String, JsError> {
        self.0.rotate(id, at as u64).map_err(js)
    }
    pub fn ban(&self, page: &str, person: &str, ban: bool, at: f64) -> Result<String, JsError> {
        self.0.ban(page, person, ban, at as u64).map_err(js)
    }
    pub fn wipe(&self, page: &str, before: f64, at: f64) -> Result<String, JsError> {
        self.0.wipe(page, before as u64, at as u64).map_err(js)
    }
    pub fn set_stage(&self, page: &str, delay: u32, at: f64) -> Result<String, JsError> {
        self.0.set_stage(page, delay, at as u64).map_err(js)
    }
    pub fn leave(&self, id: &str, at: f64) -> Result<String, JsError> {
        self.0.leave(id, at as u64).map_err(js)
    }

    pub fn delete(&self, id: &str, at: f64) -> Result<String, JsError> {
        self.0.delete(id, at as u64).map_err(js)
    }
    pub fn add_link(
        &mut self,
        id: &str,
        role: &str,
        exp: f64,
        uses: u32,
        bot: bool,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .add_link(id, role, exp as u64, uses, bot, at as u64)
            .map_err(js)
    }
    pub fn dead_links(&self, id: &str, at: f64) -> Result<String, JsError> {
        self.0.dead_links(id, at as u64).map_err(js)
    }
    pub fn link_redeemers(&self, id: &str, link: &str) -> Result<String, JsError> {
        self.0.link_redeemers(id, link).map_err(js)
    }
    pub fn remove_link(&self, id: &str, link: &str, at: f64) -> Result<String, JsError> {
        self.0.remove_link(id, link, at as u64).map_err(js)
    }
    pub fn redeem(&mut self, id: &str, link_secret: &str, at: f64) -> Result<String, JsError> {
        self.0.redeem(id, link_secret, at as u64).map_err(js)
    }
    pub fn add_device(
        &self,
        device: &str,
        name: &str,
        bot: bool,
        at: f64,
    ) -> Result<String, JsError> {
        self.0.add_device(device, name, bot, at as u64).map_err(js)
    }
    pub fn kill_bot(&self, bot_person: &str, at: f64) -> Result<String, JsError> {
        self.0.kill_bot(bot_person, at as u64).map_err(js)
    }
    pub fn remove_device(&self, device: &str, at: f64) -> Result<String, JsError> {
        self.0.remove_device(device, at as u64).map_err(js)
    }
    pub fn pair(
        &mut self,
        person: &str,
        link_secret: &str,
        name: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .pair(person, link_secret, name, at as u64)
            .map_err(js)
    }
    pub fn recover(
        &mut self,
        person: &str,
        keycard_hex: &str,
        name: &str,
        at: f64,
    ) -> Result<String, JsError> {
        self.0
            .recover(person, keycard_hex, name, at as u64)
            .map_err(js)
    }
    pub fn rotate_keycard(&mut self, at: f64) -> Result<String, JsError> {
        self.0.rotate_keycard(at as u64).map_err(js)
    }
    /// Whether this device's exact migration keys are roster-bound.
    pub fn crypto_ready(&self) -> bool {
        self.0.crypto_ready()
    }
    /// Whether the person key can now rotate away every classical wrap.
    pub fn migration_rotation_needed(&self) -> bool {
        self.0.migration_rotation_needed()
    }
    /// Whether this roster's current box predates the person migration.
    pub fn migration_box_rotation_needed(&self, id: &str) -> bool {
        self.0.migration_box_rotation_needed(id)
    }
    /// This device's deterministic migration public keys, JSON.
    pub fn crypto_keys(&self) -> Result<String, JsError> {
        self.0.crypto_keys().map_err(js)
    }
    /// Publish the held keycard's migration keys, signed by the keycard.
    pub fn crypto_op_keycard(&self, at: f64) -> Result<String, JsError> {
        self.0.crypto_op_keycard(at as u64).map_err(js)
    }
    /// Publish this device's X-Wing draft-06 and ML-DSA-44 public keys.
    pub fn crypto_op(&self, at: f64) -> Result<String, JsError> {
        self.0.crypto_op(at as u64).map_err(js)
    }

    // envelopes
    /// `claims` is JSON `[[peer, n_hex], …]`, peer a decimal string.
    pub fn seal(&self, page: &str, claims: &str, delta: &[u8]) -> Result<Vec<u8>, JsError> {
        let rows: Vec<(String, String)> =
            serde_json::from_str(claims).map_err(|e| JsError::new(&e.to_string()))?;
        let claims = rows
            .into_iter()
            .map(|(p, n)| {
                Ok(literate_seal::authorship::Claim {
                    peer: p
                        .parse()
                        .map_err(|_| JsError::new("peer must be a u64 decimal"))?,
                    n: literate_seal::unhex(&n).map_err(|e| JsError::new(&e.to_string()))?,
                })
            })
            .collect::<Result<Vec<_>, JsError>>()?;
        self.0.seal(page, &claims, delta).map_err(js)
    }
    /// Seal several writes as one batch. `items_json` is
    /// `[{"claims":[[peer,n_hex],…], "delta":b64}, …]`; the result is a
    /// JSON array of base64 envelopes in the same order.
    pub fn seal_batch(&self, page: &str, items_json: &str) -> Result<String, JsError> {
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(items_json).map_err(|e| JsError::new(&e.to_string()))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let claims_rows: Vec<(String, String)> = serde_json::from_value(
                row.get("claims").cloned().unwrap_or_else(|| serde_json::json!([])),
            )
            .map_err(|e| JsError::new(&e.to_string()))?;
            let mut claims = Vec::with_capacity(claims_rows.len());
            for (p, n) in claims_rows {
                claims.push(literate_seal::authorship::Claim {
                    peer: p
                        .parse()
                        .map_err(|_| JsError::new("peer must be a u64 decimal"))?,
                    n: literate_seal::unhex(&n).map_err(|e| JsError::new(&e.to_string()))?,
                });
            }
            let delta64 = row
                .get("delta")
                .and_then(|v| v.as_str())
                .ok_or_else(|| JsError::new("batch item needs a base64 delta"))?;
            items.push((
                claims,
                literate_seal::unb64(delta64).map_err(|e| JsError::new(&e.to_string()))?,
            ));
        }
        let envs = self.0.seal_batch(page, &items).map_err(js)?;
        Ok(serde_json::to_string(&envs.iter().map(|e| literate_seal::b64(e)).collect::<Vec<_>>())
            .map_err(|e| JsError::new(&e.to_string()))?)
    }
    /// `{delta, person, device, peers, admin}`, `delta` b64, `peers`
    /// decimal strings.
    pub fn open(&self, page: &str, env: &[u8]) -> Result<String, JsError> {
        let o = self.0.open(page, env).map_err(js)?;
        let peers: Vec<String> = o.peers.iter().map(|p| p.to_string()).collect();
        Ok(serde_json::json!({"delta": literate_seal::b64(&o.delta), "person": o.person, "device": o.device, "peers": peers, "admin": o.admin}).to_string())
    }
    /// This device's peer id for nonce `n_hex`, as a decimal string.
    pub fn peer_of(&self, n_hex: &str) -> Result<String, JsError> {
        let n = literate_seal::unhex(n_hex).map_err(|e| JsError::new(&e.to_string()))?;
        Ok(self.0.peer_of(&n).to_string())
    }

    // handles, names, posts
    pub fn sign_handle(&self, handle: &str, seq: f64, released: bool) -> Result<String, JsError> {
        self.0.sign_handle(handle, seq as u64, released).map_err(js)
    }
    pub fn sign_name(&self, name: &str, page: &str, seq: f64) -> Result<String, JsError> {
        self.0.sign_name(name, page, seq as u64).map_err(js)
    }
    pub fn check_handle(&self, json: &str) -> bool {
        self.0.check_handle(json)
    }
    /// A signed jacks transaction, JSON, see `Keyring::sign_tx`.
    #[allow(clippy::too_many_arguments)]
    pub fn sign_tx(
        &self,
        id: &str,
        kind: &str,
        from: &str,
        to: &str,
        amount: f64,
        hold: &str,
        timeout: f64,
        memo: &str,
    ) -> Result<String, JsError> {
        self.0
            .sign_tx(
                id,
                kind,
                from,
                to,
                amount as u64,
                hold,
                timeout as u64,
                memo,
            )
            .map_err(js)
    }
    pub fn check_name(&self, json: &str) -> bool {
        self.0.check_name(json)
    }
    /// One call, a whole `handles`/`names` answer, a JSON `[bool]`.
    pub fn check_handles(&self, json: &str) -> String {
        self.0.check_handles(json)
    }
    pub fn check_names(&self, json: &str) -> String {
        self.0.check_names(json)
    }
    pub fn seal_post(&self, to: &str, pt: &[u8]) -> Result<String, JsError> {
        self.0.seal_post(to, pt).map_err(js)
    }
    pub fn open_post(&self, body: &str) -> Result<Vec<u8>, JsError> {
        self.0.open_post(body).map_err(js)
    }
    // channel objects
    /// `sign_obj(id, chans_json, to, epoch, seq, gone, value)`, the
    /// `Obj` JSON; `chans_json` is a JSON `[string]` (leading `#`s drop).
    #[allow(clippy::too_many_arguments)]
    pub fn sign_obj(
        &self,
        id: &str,
        chans_json: &str,
        to: &str,
        epoch: f64,
        seq: f64,
        gone: bool,
        value: &str,
    ) -> Result<String, JsError> {
        let chans: Vec<String> =
            serde_json::from_str(chans_json).map_err(|e| JsError::new(&e.to_string()))?;
        self.0
            .sign_obj(id, &chans, to, epoch as u32, seq as u64, gone, value)
            .map_err(js)
    }
    pub fn check_objs(&self, json: &str) -> String {
        self.0.check_objs(json)
    }
    /// Seal a channel value to roster `to` — `{ct, epoch}` JSON.
    pub fn seal_value(&self, to: &str, pt: &[u8]) -> Result<String, JsError> {
        self.0.seal_value(to, pt).map_err(js)
    }
    pub fn open_value(&self, to: &str, ct: &str) -> Result<Vec<u8>, JsError> {
        self.0.open_value(to, ct).map_err(js)
    }
}

/// `{ns, name, abs}` for `@alice/garden`, `@<person>/garden` or `garden`,
/// or `null`.
#[wasm_bindgen]
pub fn parse_wire(s: &str) -> String {
    keyring::parse_wire(s)
}

#[wasm_bindgen]
pub fn canon_handle(s: &str) -> Option<String> {
    literate_names::canon_handle(s)
}

#[wasm_bindgen]
pub fn canon_name(s: &str) -> Option<String> {
    literate_names::canon_name(s)
}

/// The canonical channel name for `#announce` / `ink:<page>` (without
/// the `#`) or `None`.
#[wasm_bindgen]
pub fn canon_channel(s: &str) -> Option<String> {
    literate_names::canon_channel(s)
}

/// A fresh 32-byte secret, hex. A device key.
#[wasm_bindgen]
pub fn new_secret() -> String {
    literate_seal::hex_lower(&literate_seal::identity::IdentityKey::generate().seed_bytes())
}

/// The device id (public key hex) a secret binds.
#[wasm_bindgen]
pub fn id_of(secret_hex: &str) -> Result<String, JsError> {
    literate_seal::identity::IdentityKey::from_secret_hex(secret_hex)
        .map(|k| k.device_id())
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Passcode-wrap bytes at rest. The same format `secrets.ts`'s
/// `wrapSecret` emits.
#[wasm_bindgen]
pub fn escrow_wrap(password: &str, bytes: &[u8]) -> Result<String, JsError> {
    escrow::wrap_secret(password, bytes, escrow::WRAP_ITERATIONS)
        .map_err(|e| JsError::new(&e.to_string()))
}

#[wasm_bindgen]
pub fn escrow_unwrap(password: &str, blob: &str) -> Result<Vec<u8>, JsError> {
    escrow::unwrap_secret(password, blob).map_err(|e| JsError::new(&e.to_string()))
}

// -- sealed keeper blobs (literate_seal::blob) --------------------------------
//
// The browser's `src/blobseal.ts` calls these, so the browser, the thin and
// the Android core seal blobs with one implementation. Formats are in
// `host/seal/src/blob.rs`; `host/web/test/fixtures/blobseal-vectors.json`
// pins them for both sides.

use literate_seal::blob;

fn key32(b: &[u8], what: &str) -> Result<[u8; 32], JsError> {
    b.try_into().map_err(|_| JsError::new(&format!("{what} must be 32 bytes")))
}

/// What one blob is sealed under. The browser runs AES-256-GCM with
/// `key`, `nonce` and the AAD `id` in WebCrypto (hardware AES); the
/// derivation, ids and padding stay here.
#[wasm_bindgen]
pub struct BlobKeys(blob::BlobKeys);

#[wasm_bindgen]
impl BlobKeys {
    #[wasm_bindgen(getter)]
    pub fn id(&self) -> String {
        self.0.id.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn key(&self) -> Vec<u8> {
        self.0.key.to_vec()
    }
    #[wasm_bindgen(getter)]
    pub fn nonce(&self) -> Vec<u8> {
        self.0.nonce.to_vec()
    }
}

/// A page's blob scope (v2) from its roster id and genesis epoch key.
#[wasm_bindgen]
pub fn blob_scope(roster: &str, genesis_key: &[u8]) -> Result<Vec<u8>, JsError> {
    Ok(blob::blob_scope(roster, &key32(genesis_key, "genesis key")?).to_vec())
}

/// v1 keys for the blob whose plaintext blake3 is `hash`; undefined for
/// a malformed hash.
#[wasm_bindgen]
pub fn blob_keys(hash: &str) -> Option<BlobKeys> {
    blob::blob_keys(hash).map(BlobKeys)
}

/// v2 keys under a page's `scope`.
#[wasm_bindgen]
pub fn blob_keys_v2(hash: &str, scope: &[u8]) -> Result<Option<BlobKeys>, JsError> {
    Ok(blob::blob_keys_v2(hash, &key32(scope, "scope")?).map(BlobKeys))
}

/// Padmé: the padded length of an `n`-byte message.
#[wasm_bindgen]
pub fn blob_padme(n: usize) -> usize {
    blob::padme(n)
}

/// `bytes ‖ 0x80 ‖ 0…` up to `padme(len + 1)`.
#[wasm_bindgen]
pub fn blob_pad(bytes: &[u8]) -> Vec<u8> {
    blob::pad(bytes)
}

/// The message inside `blob_pad`'s output, or undefined when the padding is bad.
#[wasm_bindgen]
pub fn blob_unpad(p: &[u8]) -> Option<Vec<u8>> {
    blob::unpad(p).map(<[u8]>::to_vec)
}

/// blake3 of `bytes`, lowercase hex: the hash a page names a blob by.
#[wasm_bindgen]
pub fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}


// -- post-quantum migration primitives --------------------------------------
//
// Thin wasm proof surface for the Rust implementations. Inputs and outputs
// are hex or JSON so a browser test can pin exact sizes and negative cases
// without depending on wasm-bindgen's struct representation.

use literate_seal::{batchsig, hybrid};

fn unhex_js(s: &str) -> Result<Vec<u8>, JsError> {
    let s = s.trim();
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(JsError::new("bad hex"));
    }
    Ok((0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
        .collect())
}

fn hex_js(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Generate one X-Wing draft-06 hybrid key: `{seed,public}` hex. The
/// private encoding is the 32-byte seed; the public key is 1216 bytes.
#[wasm_bindgen]
pub fn pq_hybrid_keygen() -> Result<String, JsError> {
    let key = hybrid::HybridKey::mint().map_err(|e| JsError::new(&e.to_string()))?;
    serde_json::to_string(&serde_json::json!({
        "seed": key.seed_hex(),
        "public": key.public_hex(),
    }))
    .map_err(|e| JsError::new(&e.to_string()))
}

/// X-Wing encapsulate to a hex public key: `{ciphertext,secret}` hex.
#[wasm_bindgen]
pub fn pq_hybrid_encapsulate(public_hex: &str) -> Result<String, JsError> {
    let public = unhex_js(public_hex)?;
    let (ct, secret) = hybrid::encapsulate(&public).map_err(|e| JsError::new(&e.to_string()))?;
    serde_json::to_string(&serde_json::json!({
        "ciphertext": hex_js(&ct),
        "secret": hex_js(&secret),
    }))
    .map_err(|e| JsError::new(&e.to_string()))
}

/// X-Wing decapsulate a hex ciphertext under a hex seed. Returns the
/// 32-byte shared secret as hex; malformed or wrong-key input is an error.
#[wasm_bindgen]
pub fn pq_hybrid_decapsulate(seed_hex: &str, ciphertext_hex: &str) -> Result<String, JsError> {
    let key = hybrid::HybridKey::from_seed_hex(seed_hex).map_err(|e| JsError::new(&e.to_string()))?;
    let ct = unhex_js(ciphertext_hex)?;
    let ss = key.decapsulate(&ct).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(hex_js(&ss))
}

/// Sign one batch of SHA-256 item hashes. `items_json` is a JSON array
/// of lowercase hex item hashes; `seed_hex` is the ML-DSA-44 seed. The
/// result carries one signature plus one inclusion proof per item.
#[wasm_bindgen]
pub fn pq_batch_sign(seed_hex: &str, items_json: &str) -> Result<String, JsError> {
    let seed_raw = unhex_js(seed_hex)?;
    let seed: [u8; 32] = seed_raw.try_into().map_err(|_| JsError::new("ML-DSA seed must be 32 bytes"))?;
    let keys: Vec<String> = serde_json::from_str(items_json).map_err(|e| JsError::new(&e.to_string()))?;
    let mut items = Vec::with_capacity(keys.len());
    for h in keys {
        let raw = unhex_js(&h)?;
        items.push(<[u8; 32]>::try_from(raw).map_err(|_| JsError::new("batch item hash must be 32 bytes"))?);
    }
    let key = batchsig::BatchSigningKey::from_seed(&seed);
    let batch = batchsig::sign_batch(&key, &items).map_err(|e| JsError::new(&e.to_string()))?;
    serde_json::to_string(&serde_json::json!({
        "root": hex_js(&batch.root),
        "signature": hex_js(&batch.signature),
        "verifyingKey": hex_js(&batch.verifying_key),
        "proofs": batch.proofs,
    }))
    .map_err(|e| JsError::new(&e.to_string()))
}

/// Verify one batch item. `proof_json` is the proof object emitted by
/// `pq_batch_sign`; `item_hex` is that item's SHA-256 hash. Throws on
/// every verification failure rather than returning a vague false.
#[wasm_bindgen]
pub fn pq_batch_verify(verifying_key_hex: &str, signature_hex: &str, proof_json: &str, item_hex: &str) -> Result<bool, JsError> {
    let vk = unhex_js(verifying_key_hex)?;
    let sig = unhex_js(signature_hex)?;
    let proof: batchsig::BatchProof = serde_json::from_str(proof_json).map_err(|e| JsError::new(&e.to_string()))?;
    let raw = unhex_js(item_hex)?;
    let item: [u8; 32] = raw.try_into().map_err(|_| JsError::new("batch item hash must be 32 bytes"))?;
    batchsig::verify_batch_item(&vk, &sig, &proof, &item).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(true)
}
