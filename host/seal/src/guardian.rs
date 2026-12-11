//! Device-local profile transitions. The installation pins the guardian
//! issuer and supplies a fresh, action-specific challenge for each attempt.

use crate::cap;

pub fn authorizes(wire: &str, guardian: &str, request: &str, now_ms: u64) -> bool {
    if guardian.is_empty() || wire.len() > 4096 {
        return false;
    }
    let Ok(grant) = cap::verify_wire(wire, now_ms) else {
        return false;
    };
    grant.issuer == guardian
        && grant.grants("device-profile")
        && grant.scope_exact("guardian-request") == Some(request)
        && grant.exp.is_some()
        && grant.use_open(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cap::Caveat, identity::IdentityKey};

    #[test]
    fn guardian_capability_is_bound_to_issuer_action_challenge_and_expiry() {
        let key = IdentityKey::from_seed(&[42; 32]);
        let issuer = key.device_id();
        let request = "full:challenge";
        let cap = cap::mint(
            &key,
            cap::scope([("guardian-request", request)]),
            cap::rights(["device-profile"]),
            100,
        )
        .unwrap();
        let wire = cap
            .attenuate(vec![Caveat::exp(200), Caveat::uses(1)])
            .unwrap()
            .wire();
        assert!(authorizes(&wire, &issuer, request, 150));
        assert!(!authorizes(&wire, &issuer, "drawing-only:challenge", 150));
        assert!(!authorizes(&wire, &issuer, "full:next-challenge", 150));
        assert!(!authorizes(
            &wire,
            &IdentityKey::from_seed(&[43; 32]).device_id(),
            request,
            150
        ));
        assert!(!authorizes(&wire, &issuer, request, 201));
        assert!(!authorizes(&cap.wire(), &issuer, request, 150));
        assert!(!authorizes(&format!("{wire}x"), &issuer, request, 150));
        let wrong = cap
            .attenuate(vec![Caveat::rights_only(["write"]), Caveat::exp(200)])
            .unwrap()
            .wire();
        assert!(!authorizes(&wrong, &issuer, request, 150));
    }
}
