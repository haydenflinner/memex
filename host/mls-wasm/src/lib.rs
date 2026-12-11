//! Browser bindings for `literate-mls`.
//!
//! The exported object owns every OpenMLS secret. Its methods return public key
//! packages, transport ciphertexts, or plaintext the group member asked to read.
//! There is deliberately no export-state method: a page reload means a lost
//! device, and the device rejoins as a new member.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use literate_mls::{inspect_handshake, key_package_identity, HandshakeKind, MlsClient, ProcessOutcome};
use wasm_bindgen::prelude::*;

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn b64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// One browser device's MLS client. JS can hold the handle and invoke the
/// protocol, but cannot read the key material inside it.
// r[impl mls.key-storage]
#[wasm_bindgen(js_name = MlsClient)]
pub struct WasmMlsClient {
    inner: MlsClient,
}

#[wasm_bindgen(js_class = MlsClient)]
impl WasmMlsClient {
    /// `identity` is the public MLS credential identity. In the spike it is
    /// `<person hex>:<browser label>`, making one browser/device one member.
    // r[impl mls.device-per-member]
    #[wasm_bindgen(constructor)]
    pub fn new(identity: &str) -> Result<WasmMlsClient, JsError> {
        MlsClient::new(identity.as_bytes())
            .map(|inner| WasmMlsClient { inner })
            .map_err(err)
    }

    /// A fresh one-time key package, TLS-serialized. This is public material:
    /// the private half never leaves the provider inside this object.
    // r[impl mls.group-protocol]
    #[wasm_bindgen(js_name = keyPackage)]
    pub fn key_package(&self) -> Result<Vec<u8>, JsError> {
        self.inner.key_package().map_err(err)
    }

    /// Create a group and return its random group id.
    // r[impl mls.group-protocol]
    #[wasm_bindgen(js_name = createGroup)]
    pub fn create_group(&mut self) -> Result<Vec<u8>, JsError> {
        self.inner.create_group().map_err(err)
    }

    /// Add the owner of one served key package. Returns base64 fields as JSON:
    /// `{commit, welcome}`.
    // r[impl mls.group-protocol]
    #[wasm_bindgen(js_name = addMember)]
    pub fn add_member(&mut self, group_id: &[u8], key_package: &[u8]) -> Result<String, JsError> {
        let out = self.inner.add_member(group_id, key_package).map_err(err)?;
        serde_json::to_string(&serde_json::json!({
            "commit": b64(&out.commit),
            "welcome": b64(&out.welcome),
        }))
        .map_err(err)
    }

    /// Remove one member by its public credential identity bytes. Returns
    /// base64 JSON `{commit}`; there is no welcome for a removal.
    // r[impl mls.group-protocol]
    #[wasm_bindgen(js_name = removeMember)]
    pub fn remove_member(&mut self, group_id: &[u8], identity: &[u8]) -> Result<String, JsError> {
        let out = self.inner.remove_member(group_id, identity).map_err(err)?;
        serde_json::to_string(&serde_json::json!({ "commit": b64(&out.commit) })).map_err(err)
    }

    /// Merge this device's pending commit after the delivery service accepts it.
    #[wasm_bindgen(js_name = mergePendingCommit)]
    pub fn merge_pending_commit(&mut self, group_id: &[u8]) -> Result<(), JsError> {
        self.inner.merge_pending_commit(group_id).map_err(err)
    }

    /// Abandon a pending commit after the delivery service rejects it.
    #[wasm_bindgen(js_name = clearPendingCommit)]
    pub fn clear_pending_commit(&mut self, group_id: &[u8]) -> Result<(), JsError> {
        self.inner.clear_pending_commit(group_id).map_err(err)
    }

    /// Encrypt one application message once for the whole MLS group.
    // r[impl mls.group-protocol] r[impl mls.broadcast]
    #[wasm_bindgen(js_name = encryptApplication)]
    pub fn encrypt_application(&mut self, group_id: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.encrypt_application(group_id, plaintext).map_err(err)
    }

    /// Process one incoming MLS payload. Returns JSON with base64 byte fields:
    /// `{kind, groupId, epoch, sender, bytes}`. Absent fields are empty strings.
    // r[impl mls.group-protocol]
    pub fn process(&mut self, bytes: &[u8]) -> Result<String, JsError> {
        let out = self.inner.process(bytes).map_err(err)?;
        let body = match out {
            ProcessOutcome::Joined { group_id } => serde_json::json!({
                "kind": "joined", "groupId": b64(&group_id), "epoch": 0, "sender": "", "bytes": ""
            }),
            ProcessOutcome::Application {
                group_id,
                epoch,
                sender,
                bytes,
            } => serde_json::json!({
                "kind": "application", "groupId": b64(&group_id), "epoch": epoch,
                "sender": b64(&sender), "bytes": b64(&bytes)
            }),
            ProcessOutcome::Commit { group_id, epoch } => serde_json::json!({
                "kind": "commit", "groupId": b64(&group_id), "epoch": epoch, "sender": "", "bytes": ""
            }),
            ProcessOutcome::OwnCommit { group_id, epoch } => serde_json::json!({
                "kind": "ownCommit", "groupId": b64(&group_id), "epoch": epoch, "sender": "", "bytes": ""
            }),
            ProcessOutcome::Proposal { group_id, epoch } => serde_json::json!({
                "kind": "proposal", "groupId": b64(&group_id), "epoch": epoch, "sender": "", "bytes": ""
            }),
            ProcessOutcome::OwnPrivateMessage { group_id, epoch } => serde_json::json!({
                "kind": "ownPrivateMessage", "groupId": b64(&group_id), "epoch": epoch, "sender": "", "bytes": ""
            }),
        };
        serde_json::to_string(&body).map_err(err)
    }

    #[wasm_bindgen(js_name = epoch)]
    pub fn epoch(&self, group_id: &[u8]) -> Result<u64, JsError> {
        self.inner.epoch(group_id).map_err(err)
    }

    #[wasm_bindgen(js_name = hasGroup)]
    pub fn has_group(&self, group_id: &[u8]) -> bool {
        self.inner.has_group(group_id)
    }

    /// JSON array of base64 credential identities in the group.
    pub fn members(&self, group_id: &[u8]) -> Result<String, JsError> {
        let members = self
            .inner
            .members(group_id)
            .map_err(err)?
            .iter()
            .map(|m| b64(m))
            .collect::<Vec<_>>();
        serde_json::to_string(&members).map_err(err)
    }
}

/// Return the public credential identity of a valid key package as bytes.
#[wasm_bindgen(js_name = keyPackageIdentity)]
pub fn key_package_identity_js(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    key_package_identity(bytes).map_err(err)
}

/// Inspect public framing of a serialized handshake. Returns JSON
/// `{groupId, epoch, kind}` with the group id base64-encoded.
#[wasm_bindgen(js_name = inspectHandshake)]
pub fn inspect_handshake_js(bytes: &[u8]) -> Result<String, JsError> {
    let info = inspect_handshake(bytes).map_err(err)?;
    serde_json::to_string(&serde_json::json!({
        "groupId": b64(&info.group_id),
        "epoch": info.epoch,
        "kind": match info.kind {
            HandshakeKind::Commit => "commit",
            HandshakeKind::Proposal => "proposal",
        },
    }))
    .map_err(err)
}

/// A version stamp for probes and binding mismatch reports.
#[wasm_bindgen(js_name = mlsApiVersion)]
pub fn mls_api_version() -> String {
    "literate-mls/1 openmls/0.9.2".into()
}
