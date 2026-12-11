//! Billing. The paid-account store's pure half, kept off the net and
//! the doc graph so the rules test standalone like names.rs.
//!
//! One tier ($9.67/mo, docs/pricing.md): a paid person gets the 250 GB
//! fair-use blob quota, handles and names are free; money only widens
//! storage headroom and put rate. The keeper consults `accounts` only
//! when billing is on. A self-hosted keeper (billing off) caps each
//! account at `--blob-cap` (`SELF_HOST_BLOB_BYTES`) instead. Either way
//! a put past a cap is refused, never made room for by deleting.
//!
//! Stripe tells us who paid through `POST /__billing/stripe` on the
//! keeper's `--http` listener (Caddy proxies it). The sign-up page is
//! static (web/public/upgrade/): it forwards to a Payment Link carrying
//! `client_reference_id=<person-id>`, and `checkout.session.completed`
//! delivers that id back here. `customer.subscription.deleted` un-pays.

/// Paid fair-use: unique blob bytes charged to one account.
pub const PAID_BLOB_BYTES: u64 = 250 * 1024 * 1024 * 1024;
/// Paid fair-use: new blobs banked per calendar month (put rate).
pub const PAID_PUTS_PER_MONTH: u64 = 500_000;
/// Free accounts still publish `anon-` pages. A 1 GB file quota: room
/// for a person's photos and recordings, small enough that a
/// blob-flooded room can't be used as free object storage.
pub const FREE_BLOB_BYTES: u64 = 1024 * 1024 * 1024;
pub const FREE_PUTS_PER_MONTH: u64 = 2_000;
/// Crossing the monthly put count starts a grace window: puts keep
/// landing until it ends, so the line stops growth instead of failing
/// mid-write. The count itself starts at zero each calendar month (UTC),
/// so a refusal lasts at most until the month ends. Byte caps have no
/// grace: a put past one is refused.
pub const GRACE_MS: i64 = 14 * 24 * 60 * 60 * 1_000;
/// `--blob-cap` default: one account's blob bytes on a keeper with
/// billing off (a self-hosted one). 10 GiB lets one person keep a big
/// media library and still leaves most of the default pool to others;
/// the operator raises it for a keeper that serves only themselves.
pub const SELF_HOST_BLOB_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// `--blob-pool` default: the unpaid accounts' blob bytes together
/// (every account but the keeper's own when billing is off). Sized for
/// the production VPS: a 40 GB disk with about 3 GB of OS, so 25 GiB of
/// blobs leaves room for the sealed logs, the sqlite WAL and the disk
/// floor. Paid accounts sit outside it, under their own cap.
pub const BLOB_POOL_BYTES: u64 = 25 * 1024 * 1024 * 1024;
/// `--disk-floor` default: a blob put that would leave less free space
/// than this on the state dir's filesystem is refused, so blobs never
/// fill the disk the sealed logs and the WAL also write to.
pub const DISK_FLOOR_BYTES: u64 = 3 * 1024 * 1024 * 1024;

/// A byte size flag: a plain count, or a number with a `K`, `M`, `G` or
/// `T` suffix (powers of 1024, an optional trailing `B` or `iB`).
pub fn parse_size(s: &str) -> Option<u64> {
    let t = s.trim();
    let t = t.strip_suffix("iB").or_else(|| t.strip_suffix('B')).unwrap_or(t);
    let (num, mul) = match t.chars().last()? {
        'K' | 'k' => (&t[..t.len() - 1], 1u64 << 10),
        'M' | 'm' => (&t[..t.len() - 1], 1 << 20),
        'G' | 'g' => (&t[..t.len() - 1], 1 << 30),
        'T' | 't' => (&t[..t.len() - 1], 1 << 40),
        _ => (t, 1),
    };
    let n: f64 = num.trim().parse().ok()?;
    (n.is_finite() && n >= 0.0).then(|| (n * mul as f64) as u64)
}
/// Stripe-Signature `t` tolerance. Replays outside it are refused.
pub const SIG_TOLERANCE_S: i64 = 300;

/// Unix milliseconds. The clock the signature tolerance runs on
/// (same wall clock as lib's now_ms, kept here so the module stays
/// free of the room's internals).
pub fn now_ms_pub() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What a verified webhook event changes. `created` is the Stripe
/// event's own `created` (unix seconds). Events arrive out of order
/// and retried, so the keeper applies one only if it is newer than the
/// last it applied for the same subscription (audit K-9).
#[derive(Debug, PartialEq, Eq)]
pub enum BillingEvent {
    /// A paid checkout: `client_reference_id` is the person id that
    /// paid (`checkout.session.completed` with `payment_status:
    /// "paid"`, or `checkout.session.async_payment_succeeded`).
    Paid {
        pk: String,
        cust: String,
        sub: String,
        created: i64,
    },
    /// `customer.subscription.deleted`, the account holding this
    /// subscription lapses. Matched on the subscription alone: one
    /// customer may hold several.
    Unpaid { sub: String, created: i64 },
}

/// Stripe-Signature verification: the header is `t=<unix>,v1=<hex>,…`,
/// the signed payload is `t + "." + body`, HMAC-SHA256 with the
/// endpoint's signing secret. Any `v1` entry may match (rotation).
pub fn verify_stripe_sig(whsec: &str, header: &str, body: &[u8], now_ms: i64) -> bool {
    let mut t: Option<i64> = None;
    let mut sigs: Vec<&str> = Vec::new();
    for part in header.split(',') {
        let mut kv = part.trim().splitn(2, '=');
        match (kv.next(), kv.next()) {
            (Some("t"), Some(v)) => t = v.parse().ok(),
            (Some("v1"), Some(v)) => sigs.push(v),
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    if sigs.is_empty() || (now_ms / 1_000 - t).abs() > SIG_TOLERANCE_S {
        return false;
    }
    let mut payload = t.to_string().into_bytes();
    payload.push(b'.');
    payload.extend_from_slice(body);
    let mac = hmac_sha256::HMAC::mac(&payload, whsec.as_bytes());
    // Constant-time (K-13): decode each candidate and compare bytes
    // with `ct_eq`, so timing can't walk a forgery toward the MAC.
    sigs.iter().any(|s| {
        data_encoding::HEXLOWER_PERMISSIVE
            .decode(s.as_bytes())
            .is_ok_and(|got| crate::http::ct_eq(&got, &mac))
    })
}

/// Map a webhook body to an account change, or None for events we
/// don't act on (payment_failed keeps the account — Stripe's dunning
/// handles the lapse; only deletion ends it here).
pub fn handle_event(body: &[u8]) -> Option<BillingEvent> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let obj = v.get("data")?.get("object")?;
    let s = |k: &str| {
        obj.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let created = v.get("created").and_then(|c| c.as_i64()).unwrap_or(0);
    let paid = |pk: String| {
        // client_reference_id is the person id it was bought for,
        // anything that isn't one can't mark an account.
        (pk.len() == 64 && pk.bytes().all(|b| b.is_ascii_hexdigit())).then(|| BillingEvent::Paid {
            pk,
            cust: s("customer"),
            sub: s("subscription"),
            created,
        })
    };
    match v.get("type")?.as_str()? {
        // A completed checkout is paid only when Stripe says so,
        // delayed methods (bank debits) complete `unpaid` and settle
        // later through `async_payment_succeeded`.
        "checkout.session.completed" if s("payment_status") == "paid" => {
            paid(s("client_reference_id"))
        }
        "checkout.session.async_payment_succeeded" => paid(s("client_reference_id")),
        "customer.subscription.deleted" => {
            let sub = s("id");
            (!sub.is_empty()).then_some(BillingEvent::Unpaid { sub, created })
        }
        // Everything else (invoice.paid, subscription.created, an
        // unpaid completion, …) changes nothing: `Paid` writes the
        // account, and only deletion ends it, stripe's dunning owns
        // the in-between.
        _ => None,
    }
}

/// Should an event created at `created` apply, given the last event
/// applied for its subscription (`last`: its `created` and whether it
/// was a deletion)? Newer wins; at the same second a deletion wins, so
/// a retried completion can never undo a cancel.
pub fn event_applies(created: i64, unpaid: bool, last: Option<(i64, bool)>) -> bool {
    match last {
        None => true,
        Some((at, was_unpaid)) => created > at || (created == at && unpaid && !was_unpaid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHSEC: &str = "whsec_test_fixture";

    /// A body signed the way Stripe signs: `t.body`, HMAC-SHA256 hex.
    fn signed(body: &str, t: i64) -> String {
        let mut payload = t.to_string().into_bytes();
        payload.push(b'.');
        payload.extend_from_slice(body.as_bytes());
        let mac = hmac_sha256::HMAC::mac(&payload, WHSEC.as_bytes());
        format!(
            "t={t},v1={}",
            mac.iter().map(|b| format!("{b:02x}")).collect::<String>()
        )
    }

    fn completed(pk: &str, status: &str, created: i64) -> String {
        format!(
            r#"{{"type":"checkout.session.completed","created":{created},"data":{{"object":{{"client_reference_id":"{pk}","customer":"cus_1","subscription":"sub_1","payment_status":"{status}"}}}}}}"#
        )
    }

    #[test]
    fn size_flags_parse_with_binary_suffixes() {
        assert_eq!(parse_size("25G"), Some(25 << 30));
        assert_eq!(parse_size("3GiB"), Some(3 << 30));
        assert_eq!(parse_size("512M"), Some(512 << 20));
        assert_eq!(parse_size("1.5G"), Some(3 << 29));
        assert_eq!(parse_size("4096"), Some(4096));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size("-1G"), None);
    }

    #[test]
    fn signed_fixtures_verify_in_constant_time_compare() {
        let pk = "ab".repeat(32);
        let body = completed(&pk, "paid", 100);
        let now = 1_000_000_000_000;
        let hdr = signed(&body, now / 1000);
        assert!(verify_stripe_sig(WHSEC, &hdr, body.as_bytes(), now));
        // Upper-case hex is the same MAC.
        assert!(verify_stripe_sig(
            WHSEC,
            &hdr.to_uppercase().replace("T=", "t=").replace("V1=", "v1="),
            body.as_bytes(),
            now
        ));
        let tampered = body.replace("paid", "PAID");
        assert!(!verify_stripe_sig(WHSEC, &hdr, tampered.as_bytes(), now));
        assert!(!verify_stripe_sig(WHSEC, "t=1,v1=zz", body.as_bytes(), now));
    }

    #[test]
    fn unpaid_checkout_marks_nothing() {
        let pk = "ab".repeat(32);
        assert_eq!(handle_event(completed(&pk, "unpaid", 5).as_bytes()), None);
        assert_eq!(
            handle_event(completed(&pk, "paid", 5).as_bytes()),
            Some(BillingEvent::Paid {
                pk: pk.clone(),
                cust: "cus_1".into(),
                sub: "sub_1".into(),
                created: 5
            })
        );
        let async_ok = completed(&pk, "unpaid", 6).replace(
            "checkout.session.completed",
            "checkout.session.async_payment_succeeded",
        );
        assert!(matches!(
            handle_event(async_ok.as_bytes()),
            Some(BillingEvent::Paid { created: 6, .. })
        ));
    }

    #[test]
    fn ordering_rule() {
        assert!(event_applies(10, false, None));
        assert!(
            !event_applies(9, false, Some((10, true))),
            "late completion after a cancel"
        );
        assert!(
            !event_applies(10, false, Some((10, true))),
            "same second: cancel wins"
        );
        assert!(event_applies(10, true, Some((10, false))));
        assert!(
            event_applies(11, false, Some((10, true))),
            "a newer re-subscribe applies"
        );
    }
}
