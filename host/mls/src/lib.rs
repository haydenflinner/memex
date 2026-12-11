//! OpenMLS group-messaging core.
//!
//! One [`MlsClient`] is one device. Its OpenMLS provider is memory-backed:
//! signature keys, key-package private keys and group secrets stay inside the
//! client object and never serialize across a host-language boundary. Losing
//! the object means this device must join again as a new MLS member.
//!
//! The wire API is deliberately byte-oriented. Key packages leave the client
//! because they are public; commits, welcomes and application messages leave it
//! because MLS designed them for transport. No method exports group state or
//! private keys.

use std::collections::HashMap;

use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use thiserror::Error;

/// The MTI suite: X25519 HPKE, AES-128-GCM, SHA-256 and Ed25519.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// The receiver ratchet bounds carried by every group this milestone makes.
/// These are OpenMLS's two knobs for the skipped-message bound: how far out of
/// order a message may be, and how far forward a chain may be derived.
pub const OUT_OF_ORDER_TOLERANCE: u32 = 10;
pub const MAXIMUM_FORWARD_DISTANCE: u32 = 2000;

#[derive(Debug, Error)]
pub enum MlsError {
    #[error("{0}")]
    Message(String),
}

fn err(e: impl std::fmt::Display) -> MlsError {
    MlsError::Message(e.to_string())
}

fn msg(text: impl Into<String>) -> MlsError {
    MlsError::Message(text.into())
}

pub type Result<T> = std::result::Result<T, MlsError>;

/// The commit and welcome produced when a member is added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddMemberOutput {
    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
}

/// The commit produced when a member is removed. Removal has no welcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveMemberOutput {
    pub commit: Vec<u8>,
}

/// The handshake kind a public MLS transport message carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeKind {
    Commit,
    Proposal,
}

/// Public framing metadata of an MLS handshake. The keeper may order and
/// sequence handshakes from this plaintext header without gaining any key
/// material; it still cannot validate the handshake against group state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeInfo {
    pub group_id: Vec<u8>,
    pub epoch: u64,
    pub kind: HandshakeKind,
}

/// Inspect one serialized handshake's public framing. Application messages
/// and welcomes are rejected: they do not belong in the commit/proposal log.
pub fn inspect_handshake(bytes: &[u8]) -> Result<HandshakeInfo> {
    let message = MlsMessageIn::tls_deserialize_exact(bytes).map_err(err)?;
    let body = message.extract();
    let protocol: ProtocolMessage = match body {
        MlsMessageBodyIn::PublicMessage(message) => message.into(),
        MlsMessageBodyIn::PrivateMessage(message) => message.into(),
        _ => return Err(msg("not an MLS protocol message")),
    };
    let kind = match protocol.content_type() {
        ContentType::Commit => HandshakeKind::Commit,
        ContentType::Proposal => HandshakeKind::Proposal,
        ContentType::Application => return Err(msg("application messages are not delivery-service handshakes")),
    };
    Ok(HandshakeInfo {
        group_id: protocol.group_id().to_vec(),
        epoch: protocol.epoch().as_u64(),
        kind,
    })
}

/// Validate one serialized key package for this ciphersuite and return its
/// public credential identity. This lets roster code bind a person to the MLS
/// leaf it just added without trusting transport metadata.
pub fn key_package_identity(bytes: &[u8]) -> Result<Vec<u8>> {
    let key_package_in = KeyPackageIn::tls_deserialize_exact(bytes).map_err(err)?;
    let key_package = key_package_in
        .validate(openmls_rust_crypto::OpenMlsRustCrypto::default().crypto(), ProtocolVersion::Mls10)
        .map_err(err)?;
    if key_package.ciphersuite() != CIPHERSUITE {
        return Err(msg("key package uses a different ciphersuite"));
    }
    Ok(key_package.leaf_node().credential().serialized_content().to_vec())
}

/// What one incoming MLS payload did to this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessOutcome {
    /// A welcome was consumed and this device is now in the group.
    Joined { group_id: Vec<u8> },
    /// An application ciphertext decrypted to these plaintext bytes.
    Application {
        group_id: Vec<u8>,
        epoch: u64,
        sender: Vec<u8>,
        bytes: Vec<u8>,
    },
    /// Another member's commit was staged and merged.
    Commit { group_id: Vec<u8>, epoch: u64 },
    /// One of this device's own commits came back from the delivery service
    /// and the pending commit was merged.
    OwnCommit { group_id: Vec<u8>, epoch: u64 },
    /// A proposal was validated and stored for a later commit.
    Proposal { group_id: Vec<u8>, epoch: u64 },
    /// Our own private message came back. MLS sender ratchets are one-way, so
    /// it cannot and need not be decrypted.
    OwnPrivateMessage { group_id: Vec<u8>, epoch: u64 },
}

impl ProcessOutcome {
    pub fn group_id(&self) -> &[u8] {
        match self {
            Self::Joined { group_id }
            | Self::Application { group_id, .. }
            | Self::Commit { group_id, .. }
            | Self::OwnCommit { group_id, .. }
            | Self::Proposal { group_id, .. }
            | Self::OwnPrivateMessage { group_id, .. } => group_id,
        }
    }
}

/// One device's MLS identity, key-package store state and group states.
// r[impl mls.key-storage]
pub struct MlsClient {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    credential: CredentialWithKey,
    groups: HashMap<Vec<u8>, MlsGroup>,
}

impl MlsClient {
    /// Mint a device identity. `identity` is application-visible credential
    /// material (for this spike, the person/device id); it is public inside
    /// MLS credentials. The signing key is random and memory-held.
    // r[impl mls.device-per-member]
    pub fn new(identity: &[u8]) -> Result<Self> {
        if identity.is_empty() || identity.len() > 1024 {
            return Err(msg("identity must be 1..=1024 bytes"));
        }
        let provider = OpenMlsRustCrypto::default();
        let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm()).map_err(err)?;
        signer.store(provider.storage()).map_err(err)?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(identity.to_vec()).into(),
            signature_key: signer.to_public_vec().into(),
        };
        Ok(Self {
            provider,
            signer,
            credential,
            groups: HashMap::new(),
        })
    }

    fn create_config() -> MlsGroupCreateConfig {
        MlsGroupCreateConfig::builder()
            .padding_size(100)
            .sender_ratchet_configuration(SenderRatchetConfiguration::new(
                OUT_OF_ORDER_TOLERANCE,
                MAXIMUM_FORWARD_DISTANCE,
            ))
            .ciphersuite(CIPHERSUITE)
            .use_ratchet_tree_extension(true)
            .build()
    }

    fn join_config() -> MlsGroupJoinConfig {
        MlsGroupJoinConfig::builder()
            .padding_size(100)
            .sender_ratchet_configuration(SenderRatchetConfiguration::new(
                OUT_OF_ORDER_TOLERANCE,
                MAXIMUM_FORWARD_DISTANCE,
            ))
            .use_ratchet_tree_extension(true)
            .build()
    }

    /// Mint a one-time key package and return only its public, TLS-serialized
    /// half. The private init/encryption keys remain in this client's provider
    /// for the welcome that later consumes the package.
    // r[impl mls.group-protocol]
    pub fn key_package(&self) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential.clone())
            .map_err(err)?;
        bundle.key_package().tls_serialize_detached().map_err(err)
    }

    /// Create a group with this device as its only member. Returns the random
    /// group id used to address later messages.
    // r[impl mls.group-protocol]
    pub fn create_group(&mut self) -> Result<Vec<u8>> {
        let group = MlsGroup::new(
            &self.provider,
            &self.signer,
            &Self::create_config(),
            self.credential.clone(),
        )
        .map_err(err)?;
        let group_id = group.group_id().to_vec();
        self.groups.insert(group_id.clone(), group);
        Ok(group_id)
    }

    /// Validate a served key package and add its owner to a group. The caller
    /// must offer the returned commit to the delivery service before using the
    /// new epoch. The pending commit is deliberately left unmerged here: the
    /// delivery service accepts exactly one commit for an epoch, and this
    /// device merges only after the delivery service accepts that commit.
    // r[impl mls.group-protocol]
    pub fn add_member(&mut self, group_id: &[u8], key_package_bytes: &[u8]) -> Result<AddMemberOutput> {
        let key_package_in = KeyPackageIn::tls_deserialize_exact(key_package_bytes).map_err(err)?;
        let key_package = key_package_in
            .validate(self.provider.crypto(), ProtocolVersion::Mls10)
            .map_err(err)?;
        if key_package.ciphersuite() != CIPHERSUITE {
            return Err(msg("key package uses a different ciphersuite"));
        }
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?;
        let (commit, welcome, _group_info) = group
            .add_members(&self.provider, &self.signer, core::slice::from_ref(&key_package))
            .map_err(err)?;
        let out = AddMemberOutput {
            commit: commit.to_bytes().map_err(err)?,
            welcome: welcome.to_bytes().map_err(err)?,
        };
        Ok(out)
    }

    /// Remove the member whose public credential identity is `identity`.
    /// The caller must order the returned commit through the delivery service
    /// before merging it locally, exactly as for an add.
    // r[impl mls.group-protocol]
    pub fn remove_member(&mut self, group_id: &[u8], identity: &[u8]) -> Result<RemoveMemberOutput> {
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?;
        let target = group
            .members()
            .find(|m| m.credential.serialized_content() == identity)
            .map(|m| m.index)
            .ok_or_else(|| msg("that identity is not a member of this group"))?;
        let (commit, _welcome, _group_info) = group
            .remove_members(&self.provider, &self.signer, &[target])
            .map_err(err)?;
        Ok(RemoveMemberOutput {
            commit: commit.to_bytes().map_err(err)?,
        })
    }

    /// Merge this device's pending commit after the delivery service accepts
    /// and sequences it. The ordering decision is external by design: OpenMLS
    /// cannot know which same-epoch commit won, so this method must only be
    /// called for the commit the delivery service accepted.
    // r[impl mls.delivery-order]
    pub fn merge_pending_commit(&mut self, group_id: &[u8]) -> Result<()> {
        self.groups
            .get_mut(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?
            .merge_pending_commit(&self.provider)
            .map_err(err)
    }

    /// Abandon this device's pending commit after the delivery service rejects
    /// it (normally because another commit won the epoch). The group returns
    /// to its last accepted epoch and may build a fresh commit on top of the
    /// winner after that winner is processed.
    pub fn clear_pending_commit(&mut self, group_id: &[u8]) -> Result<()> {
        self.groups
            .get_mut(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?
            .clear_pending_commit(self.provider.storage())
            .map_err(err)
    }

    /// Encrypt one application message for the whole group. The output is one
    /// MLS private message; delivery may fan it out, encryption does not.
    // r[impl mls.group-protocol] r[impl mls.broadcast]
    pub fn encrypt_application(&mut self, group_id: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?;
        group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(err)?
            .to_bytes()
            .map_err(err)
    }

    /// Process one incoming MLS payload: a welcome, a commit, a proposal or an
    /// application ciphertext. Commits this device is allowed to accept are
    /// merged immediately; proposals are validated and stored.
    // r[impl mls.group-protocol]
    pub fn process(&mut self, bytes: &[u8]) -> Result<ProcessOutcome> {
        let message = MlsMessageIn::tls_deserialize_exact(bytes).map_err(err)?;
        match message.extract() {
            MlsMessageBodyIn::Welcome(welcome) => {
                let staged = StagedWelcome::new_from_welcome(&self.provider, &Self::join_config(), welcome, None)
                    .map_err(err)?;
                let group = staged.into_group(&self.provider).map_err(err)?;
                let group_id = group.group_id().to_vec();
                self.groups.insert(group_id.clone(), group);
                Ok(ProcessOutcome::Joined { group_id })
            }
            MlsMessageBodyIn::PublicMessage(message) => self.process_protocol(message.into()),
            MlsMessageBodyIn::PrivateMessage(message) => self.process_protocol(message.into()),
            _ => Err(msg("not an MLS welcome or protocol message")),
        }
    }

    fn process_protocol(&mut self, message: ProtocolMessage) -> Result<ProcessOutcome> {
        let group_id = message.group_id().to_vec();
        let message_epoch = message.epoch().as_u64();
        let group = self
            .groups
            .get_mut(&group_id)
            .ok_or_else(|| msg("unknown group on this device"))?;
        let processed = group.process_message(&self.provider, message).map_err(err)?;
        let sender = processed.credential().serialized_content().to_vec();
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(application) => Ok(ProcessOutcome::Application {
                group_id,
                epoch: message_epoch,
                sender,
                bytes: application.into_bytes(),
            }),
            ProcessedMessageContent::StagedCommitMessage(staged) => {
                group.merge_staged_commit(&self.provider, *staged).map_err(err)?;
                Ok(ProcessOutcome::Commit {
                    group_id,
                    epoch: message_epoch,
                })
            }
            ProcessedMessageContent::OwnPendingCommit => {
                group.merge_pending_commit(&self.provider).map_err(err)?;
                Ok(ProcessOutcome::OwnCommit {
                    group_id,
                    epoch: message_epoch,
                })
            }
            ProcessedMessageContent::ProposalMessage(proposal) | ProcessedMessageContent::ExternalJoinProposalMessage(proposal) => {
                group.store_pending_proposal(self.provider.storage(), *proposal).map_err(err)?;
                Ok(ProcessOutcome::Proposal {
                    group_id,
                    epoch: message_epoch,
                })
            }
            ProcessedMessageContent::OwnPrivateMessage => Ok(ProcessOutcome::OwnPrivateMessage {
                group_id,
                epoch: message_epoch,
            }),
        }
    }

    /// The current epoch this device holds for a group.
    pub fn epoch(&self, group_id: &[u8]) -> Result<u64> {
        Ok(self
            .groups
            .get(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?
            .epoch()
            .as_u64())
    }

    /// Credential identities of the members in the group's current epoch.
    pub fn members(&self, group_id: &[u8]) -> Result<Vec<Vec<u8>>> {
        Ok(self
            .groups
            .get(group_id)
            .ok_or_else(|| msg("unknown group on this device"))?
            .members()
            .map(|m| m.credential.serialized_content().to_vec())
            .collect())
    }

    /// Whether this device holds a group.
    pub fn has_group(&self, group_id: &[u8]) -> bool {
        self.groups.contains_key(group_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(name: &str) -> MlsClient {
        MlsClient::new(name.as_bytes()).unwrap()
    }

    fn add(alice: &mut MlsClient, bob: &mut MlsClient, group: &[u8], bob_package: &[u8]) {
        let out = alice.add_member(group, bob_package).unwrap();
        alice.merge_pending_commit(group).unwrap();
        let joined = bob.process(&out.welcome).unwrap();
        assert_eq!(joined.group_id(), group);
    }

    fn say(sender: &mut MlsClient, receiver: &mut MlsClient, group: &[u8], text: &str) {
        let ciphertext = sender.encrypt_application(group, text.as_bytes()).unwrap();
        assert!(!ciphertext.windows(text.len()).any(|w| w == text.as_bytes()));
        let outcome = receiver.process(&ciphertext).unwrap();
        match outcome {
            ProcessOutcome::Application { bytes, sender: who, .. } => {
                assert_eq!(bytes, text.as_bytes());
                assert!(!who.is_empty());
            }
            other => panic!("expected application, got {other:?}"),
        }
    }

    // r[verify mls.group-protocol]
    #[test]
    fn three_members_round_trip_group_messages() {
        let mut alice = client("alice-device");
        let mut bob = client("bob-device");
        let mut carol = client("carol-device");

        let alice_package = alice.key_package().unwrap();
        let bob_package = bob.key_package().unwrap();
        let carol_package = carol.key_package().unwrap();
        assert_ne!(alice_package, bob_package);
        assert_ne!(bob_package, carol_package);

        let group = alice.create_group().unwrap();
        add(&mut alice, &mut bob, &group, &bob_package);
        assert_eq!(alice.epoch(&group).unwrap(), 1);
        assert_eq!(bob.epoch(&group).unwrap(), 1);
        assert_eq!(alice.members(&group).unwrap().len(), 2);
        assert_eq!(bob.members(&group).unwrap().len(), 2);

        say(&mut alice, &mut bob, &group, "alice to the group");
        say(&mut bob, &mut alice, &group, "bob to the group");

        let out = alice.add_member(&group, &carol_package).unwrap();
        alice.merge_pending_commit(&group).unwrap();
        match bob.process(&out.commit).unwrap() {
            ProcessOutcome::Commit { epoch, .. } => assert_eq!(epoch, 1),
            other => panic!("expected bob to merge the commit, got {other:?}"),
        }
        match carol.process(&out.welcome).unwrap() {
            ProcessOutcome::Joined { group_id } => assert_eq!(group_id, group),
            other => panic!("expected carol to join, got {other:?}"),
        }
        assert_eq!(alice.epoch(&group).unwrap(), 2);
        assert_eq!(bob.epoch(&group).unwrap(), 2);
        assert_eq!(carol.epoch(&group).unwrap(), 2);
        assert_eq!(carol.members(&group).unwrap().len(), 3);

        say(&mut carol, &mut alice, &group, "carol to the group");
        let ciphertext = carol.encrypt_application(&group, b"carol also to bob").unwrap();
        match bob.process(&ciphertext).unwrap() {
            ProcessOutcome::Application { bytes, .. } => assert_eq!(bytes, b"carol also to bob"),
            other => panic!("expected application, got {other:?}"),
        }
    }

    #[test]
    fn same_sender_application_messages_cross_an_epoch_boundary() {
        // The browser broadcast path: one member encrypts before and after a
        // commit, and a pre-existing member must open both. Mirrors the
        // roster-lifecycle e2e's epoch-one then epoch-two chat sequence.
        let mut alice = client("alice-device");
        let mut bob = client("bob-device");
        let carol = client("carol-device");
        let bob_package = bob.key_package().unwrap();
        let carol_package = carol.key_package().unwrap();
        let group = alice.create_group().unwrap();
        add(&mut alice, &mut bob, &group, &bob_package);
        say(&mut alice, &mut bob, &group, "epoch one message");

        let out = alice.add_member(&group, &carol_package).unwrap();
        alice.merge_pending_commit(&group).unwrap();
        bob.process(&out.commit).unwrap();
        assert_eq!(bob.epoch(&group).unwrap(), 2);
        say(&mut alice, &mut bob, &group, "epoch two message");
    }

    #[test]
    fn commit_public_header_is_visible_and_rejected_commit_can_clear() {
        let mut alice = client("alice-device");
        let bob = client("bob-device");
        let group = alice.create_group().unwrap();
        let out = alice.add_member(&group, &bob.key_package().unwrap()).unwrap();
        let info = inspect_handshake(&out.commit).unwrap();
        assert_eq!(info.group_id, group);
        assert_eq!(info.epoch, 0);
        assert_eq!(info.kind, HandshakeKind::Commit);
        assert!(inspect_handshake(&out.welcome).is_err());
        assert_eq!(alice.epoch(&group).unwrap(), 0);
        alice.clear_pending_commit(&group).unwrap();
        let retry = alice.add_member(&group, &bob.key_package().unwrap()).unwrap();
        assert_eq!(inspect_handshake(&retry.commit).unwrap().epoch, 0);
    }

    #[test]
    fn removed_member_cannot_read_later_application_messages() {
        let mut alice = client("alice-device");
        let mut bob = client("bob-device");
        let group = alice.create_group().unwrap();
        let bob_package = bob.key_package().unwrap();
        let bob_identity = key_package_identity(&bob_package).unwrap();
        add(&mut alice, &mut bob, &group, &bob_package);
        say(&mut alice, &mut bob, &group, "before removal");

        let removed = alice.remove_member(&group, &bob_identity).unwrap();
        alice.merge_pending_commit(&group).unwrap();
        // The removed member may process the removal commit itself; after
        // that, or even if it never does, a later epoch ciphertext must not open.
        let _ = bob.process(&removed.commit);
        let later = alice.encrypt_application(&group, b"after removal").unwrap();
        assert!(bob.process(&later).is_err());
        assert_eq!(alice.members(&group).unwrap(), vec![b"alice-device".to_vec()]);
    }

    #[test]
    fn foreign_key_package_is_rejected() {
        let mut alice = client("alice-device");
        let group = alice.create_group().unwrap();
        assert!(alice.add_member(&group, b"not tls").is_err());
    }
}
