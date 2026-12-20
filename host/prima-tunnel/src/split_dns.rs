//! Opt-in Tier 2 `--tun` configuration and local UDP/TCP split-DNS resolver.
//!
//! Tier 1 zero-root routing (in-app, loopback SOCKS5, HTTP CONNECT, and
//! localhost forwards) remains the default. Nothing in this module activates
//! unless the operator opts in with `--tun` or `prima-tunnel dns install`.
//!
//! Design:
//! - Suffix `<suffix>` is strictly user- or deployment-configured. No private
//!   domain is hardcoded in defaults, templates, or tests.
//! - Known `<device>.<suffix>` (and `<service>.<device>.<suffix>`) roster
//!   peers receive deterministic virtual IPv4 addresses inside `10.99.0.0/16`,
//!   gated by Keycard (`+net` + `read`) or Circle/roster membership.
//! - Pairs with `crate::ephemeral::ReverseInviteStore` (`invite --as <name>`)
//!   so sleep/wake rebinds update `endpoint_id` while preserving the peer VIP.
//! - Every hostname outside `.<suffix>` (for example `app.vannevar.tech`) is
//!   forwarded transparently to the configured upstream DNS resolver.
//! - Generates opt-in macOS LaunchDaemon + `/etc/resolver/<suffix>` and Linux
//!   `systemd` unit + `systemd-resolved` drop-in files without touching system
//!   paths when `--dry-run` or `--output-dir` is supplied.

use crate::ephemeral::{is_valid_slug, InviteError, ReverseInviteStore};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

/// Default virtual IPv4 prefix assigned to authorized mesh peers.
pub const VIP_BASE: [u8; 2] = [10, 99];
pub const VIP_CIDR: &str = "10.99.0.0/16";
/// Reserved gateway/resolver address inside `10.99.0.0/16`.
pub const VIP_GATEWAY: Ipv4Addr = Ipv4Addr::new(10, 99, 0, 1);
/// First allocatable peer VIP inside `10.99.0.0/16`.
pub const VIP_FIRST_HOST: u16 = 2;
/// Last allocatable peer VIP inside `10.99.0.0/16` (`10.99.255.254`).
pub const VIP_LAST_HOST: u16 = 0xfffe;

/// Default unprivileged loopback bind address for the split-DNS listener.
pub const DEFAULT_DNS_LISTEN: &str = "127.0.0.1:5354";
/// Default upstream DNS resolver for public names outside `.<suffix>`.
pub const DEFAULT_DNS_UPSTREAM: &str = "1.1.1.1:53";
/// Default TTL (seconds) returned for local peer VIP answers.
pub const DEFAULT_LOCAL_TTL_SEC: u32 = 30;
/// Maximum DNS UDP payload accepted by this responder.
pub const MAX_DNS_UDP_BYTES: usize = 4096;
/// Maximum DNS TCP message length accepted by this responder.
pub const MAX_DNS_TCP_BYTES: usize = 65_535;
/// LaunchDaemon plist label used for opt-in macOS installation.
pub const MACOS_LAUNCHD_LABEL: &str = "tech.vannevar.prima-tunnel.dns";
/// systemd unit name used for opt-in Linux installation.
pub const LINUX_SYSTEMD_UNIT: &str = "prima-tunnel-dns.service";

// RFC 1035 constants
pub const DNS_TYPE_A: u16 = 1;
pub const DNS_TYPE_PTR: u16 = 12;
pub const DNS_TYPE_AAAA: u16 = 28;
pub const DNS_CLASS_IN: u16 = 1;

pub const RCODE_NOERROR: u8 = 0;
pub const RCODE_FORMERR: u8 = 1;
pub const RCODE_SERVFAIL: u8 = 2;
pub const RCODE_NXDOMAIN: u8 = 3;
pub const RCODE_NOTIMP: u8 = 4;
pub const RCODE_REFUSED: u8 = 5;

const FLAG_QR: u16 = 0x8000;
const FLAG_AA: u16 = 0x0400;
const FLAG_RD: u16 = 0x0100;
const FLAG_RA: u16 = 0x0080;

/// Errors returned by split-DNS configuration, authorization, and parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitDnsError {
    BadSuffix(String),
    BadSlug(String),
    BadCidr(String),
    Unauthorized(String),
    NoNetEffect,
    Guarded,
    Expired(String),
    Revoked(String),
    PoolExhausted,
    Invite(InviteError),
    MalformedPacket(&'static str),
    Io(String),
}

impl From<InviteError> for SplitDnsError {
    fn from(err: InviteError) -> Self {
        Self::Invite(err)
    }
}

impl std::fmt::Display for SplitDnsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadSuffix(s) => write!(f, "invalid split-DNS suffix {s:?}"),
            Self::BadSlug(s) => write!(f, "invalid peer device slug {s:?}"),
            Self::BadCidr(s) => write!(f, "invalid VIP CIDR {s:?}: expected {VIP_CIDR}"),
            Self::Unauthorized(why) => write!(f, "peer unauthorized for VIP allocation: {why}"),
            Self::NoNetEffect => f.write_str("keycard lacks +net effect for VIP allocation"),
            Self::Guarded => f.write_str("keycard carries an unexecuted guard"),
            Self::Expired(s) => write!(f, "grant for peer {s:?} has expired"),
            Self::Revoked(s) => write!(f, "peer {s:?} is revoked"),
            Self::PoolExhausted => f.write_str("10.99.0.0/16 VIP pool exhausted"),
            Self::Invite(e) => write!(f, "{e}"),
            Self::MalformedPacket(why) => write!(f, "malformed DNS packet: {why}"),
            Self::Io(why) => write!(f, "split-DNS I/O error: {why}"),
        }
    }
}

impl std::error::Error for SplitDnsError {}

/// Validates and normalizes a user-configured split-DNS suffix (no leading or
/// trailing dot, lowercase ASCII DNS labels, length `1..=253`).
pub fn normalize_suffix(raw: &str) -> Result<String, SplitDnsError> {
    let trimmed = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 253 || trimmed.starts_with('.') {
        return Err(SplitDnsError::BadSuffix(raw.to_string()));
    }
    for label in trimmed.split('.') {
        if !is_valid_slug(label) {
            return Err(SplitDnsError::BadSuffix(raw.to_string()));
        }
    }
    Ok(trimmed)
}

/// Validates that a CIDR string matches the supported `10.99.0.0/16` pool.
pub fn validate_vip_cidr(cidr: &str) -> Result<(), SplitDnsError> {
    if cidr.trim() == VIP_CIDR {
        Ok(())
    } else {
        Err(SplitDnsError::BadCidr(cidr.to_string()))
    }
}

/// Result of matching a DNS query name against the configured `<suffix>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuffixMatch {
    pub device: String,
    pub service: Option<String>,
}

/// Matches `<device>.<suffix>` or `<service>.<device>.<suffix>`.
/// Returns `None` for any hostname outside `.<suffix>` so public sites forward
/// untouched to upstream DNS.
pub fn match_peer_name(qname: &str, suffix: &str) -> Option<SuffixMatch> {
    let norm_suffix = normalize_suffix(suffix).ok()?;
    let norm_q = qname.trim().trim_end_matches('.').to_ascii_lowercase();
    let dot_suffix = format!(".{norm_suffix}");
    let stem = norm_q.strip_suffix(&dot_suffix)?;
    let labels: Vec<&str> = stem.split('.').collect();
    match labels.as_slice() {
        [device] if is_valid_slug(device) => Some(SuffixMatch {
            device: (*device).to_string(),
            service: None,
        }),
        [service, device] if is_valid_slug(service) && is_valid_slug(device) => Some(SuffixMatch {
            device: (*device).to_string(),
            service: Some((*service).to_string()),
        }),
        _ => None,
    }
}

/// Returns `true` if `ip` belongs to the `10.99.0.0/16` virtual peer pool.
pub fn is_vip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == VIP_BASE[0] && o[1] == VIP_BASE[1]
}

fn vip_from_host_id(host_id: u16) -> Ipv4Addr {
    Ipv4Addr::new(
        VIP_BASE[0],
        VIP_BASE[1],
        (host_id >> 8) as u8,
        (host_id & 0xff) as u8,
    )
}

fn fnv1a_32(input: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for b in input.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Parses `<d>.<c>.99.10.in-addr.arpa` reverse lookups inside `10.99.0.0/16`.
pub fn parse_in_addr_arpa(qname: &str) -> Option<Ipv4Addr> {
    let norm = qname.trim().trim_end_matches('.').to_ascii_lowercase();
    let stem = norm.strip_suffix(".in-addr.arpa")?;
    let parts: Vec<&str> = stem.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let d: u8 = parts[0].parse().ok()?;
    let c: u8 = parts[1].parse().ok()?;
    let b: u8 = parts[2].parse().ok()?;
    let a: u8 = parts[3].parse().ok()?;
    let ip = Ipv4Addr::new(a, b, c, d);
    is_vip(ip).then_some(ip)
}

/// Authorization proof required before a peer receives a `10.99.x.y` VIP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantKind {
    Keycard,
    Circle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerGrant {
    pub kind: GrantKind,
    pub basis: String,
    pub has_net_effect: bool,
    pub has_guard: bool,
    pub scope_allowed: bool,
    pub expires_at_ms: Option<u64>,
}

impl PeerGrant {
    pub fn keycard(
        basis: impl Into<String>,
        has_net_effect: bool,
        has_guard: bool,
        scope_allowed: bool,
        expires_at_ms: Option<u64>,
    ) -> Self {
        Self {
            kind: GrantKind::Keycard,
            basis: basis.into(),
            has_net_effect,
            has_guard,
            scope_allowed,
            expires_at_ms,
        }
    }

    pub fn circle(
        basis: impl Into<String>,
        scope_allowed: bool,
        expires_at_ms: Option<u64>,
    ) -> Self {
        Self {
            kind: GrantKind::Circle,
            basis: basis.into(),
            has_net_effect: true,
            has_guard: false,
            scope_allowed,
            expires_at_ms,
        }
    }
}

/// One authorized peer's deterministic VIP lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VipEntry {
    pub slug: String,
    pub vip: Ipv4Addr,
    pub endpoint_id: String,
    pub grant_kind: GrantKind,
    pub basis: String,
    pub rebind_count: u32,
    pub expires_at_ms: Option<u64>,
    pub revoked: bool,
}

/// Lookup verdict for a peer slug in `VipAllocator`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookupVerdict {
    Active(Ipv4Addr),
    RefusedRevoked,
    RefusedExpired,
    NotFound,
}

/// Deterministic, Keycard/Circle-gated VIP allocator for `10.99.0.0/16`.
#[derive(Clone, Debug, Default)]
pub struct VipAllocator {
    by_slug: BTreeMap<String, VipEntry>,
    by_ip: BTreeMap<Ipv4Addr, String>,
    revoked_slugs: BTreeSet<String>,
}

impl VipAllocator {
    pub fn new() -> Self {
        Self::default()
    }

    fn pick_host_id(&self, slug: &str) -> Result<Ipv4Addr, SplitDnsError> {
        if let Some(existing) = self.by_slug.get(slug) {
            return Ok(existing.vip);
        }
        let span = (VIP_LAST_HOST - VIP_FIRST_HOST + 1) as u32;
        let start = fnv1a_32(slug) % span;
        for offset in 0..span {
            let host_id = VIP_FIRST_HOST + ((start + offset) % span) as u16;
            let candidate = vip_from_host_id(host_id);
            match self.by_ip.get(&candidate) {
                None => return Ok(candidate),
                Some(owner) if owner == slug => return Ok(candidate),
                Some(_) => continue,
            }
        }
        Err(SplitDnsError::PoolExhausted)
    }

    /// Allocate (or refresh) a deterministic VIP for an authorized peer.
    /// Unauthorized peers, missing `+net`, guarded Keycards, expired grants,
    /// and revoked peers are refused.
    // r[impl tunnel.split-dns.vip]
    pub fn allocate_authorized(
        &mut self,
        slug: &str,
        endpoint_id: &str,
        grant: &PeerGrant,
        now_ms: u64,
    ) -> Result<VipEntry, SplitDnsError> {
        let slug = slug.trim().to_ascii_lowercase();
        if !is_valid_slug(&slug) {
            return Err(SplitDnsError::BadSlug(slug));
        }
        if self.revoked_slugs.contains(&slug) {
            return Err(SplitDnsError::Revoked(slug));
        }
        if grant.basis.trim().is_empty() || !grant.scope_allowed {
            return Err(SplitDnsError::Unauthorized(
                "missing Keycard or Circle grant for peer scope".to_string(),
            ));
        }
        if grant.has_guard {
            return Err(SplitDnsError::Guarded);
        }
        if !grant.has_net_effect {
            return Err(SplitDnsError::NoNetEffect);
        }
        if grant.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            return Err(SplitDnsError::Expired(slug));
        }
        let vip = self.pick_host_id(&slug)?;
        let rebind_count = self.by_slug.get(&slug).map(|e| e.rebind_count).unwrap_or(0);
        let entry = VipEntry {
            slug: slug.clone(),
            vip,
            endpoint_id: endpoint_id.to_string(),
            grant_kind: grant.kind.clone(),
            basis: grant.basis.clone(),
            rebind_count,
            expires_at_ms: grant.expires_at_ms,
            revoked: false,
        };
        self.by_ip.insert(vip, slug.clone());
        self.by_slug.insert(slug, entry.clone());
        Ok(entry)
    }

    /// Pair VIP allocation with a claimed `item:298` reverse pre-naming invite.
    /// The invite must currently resolve `slug` to `endpoint_id`.
    // r[impl tunnel.split-dns.vip]
    pub fn allocate_from_invite(
        &mut self,
        invites: &ReverseInviteStore,
        slug: &str,
        endpoint_id: &str,
        grant: &PeerGrant,
        now_ms: u64,
    ) -> Result<VipEntry, SplitDnsError> {
        let slug = slug.trim().to_ascii_lowercase();
        if invites.resolve(&slug) != Some(endpoint_id) {
            return Err(SplitDnsError::Unauthorized(format!(
                "invite {slug:?} is not bound to endpoint {endpoint_id:?}"
            )));
        }
        self.allocate_authorized(&slug, endpoint_id, grant, now_ms)
    }

    /// Rebind a pre-named peer across sleep/wake while preserving its exact
    /// deterministic `10.99.x.y` VIP.
    // r[impl tunnel.split-dns.vip]
    pub fn rebind_with_invite(
        &mut self,
        invites: &mut ReverseInviteStore,
        slug: &str,
        new_endpoint_id: &str,
        rebind_secret: &str,
        now_ms: u64,
    ) -> Result<VipEntry, SplitDnsError> {
        let slug = slug.trim().to_ascii_lowercase();
        if self.revoked_slugs.contains(&slug) {
            return Err(SplitDnsError::Revoked(slug));
        }
        let receipt = invites.rebind(&slug, new_endpoint_id, rebind_secret, now_ms)?;
        let Some(entry) = self.by_slug.get_mut(&slug) else {
            return Err(SplitDnsError::Unauthorized(format!(
                "no VIP lease exists for {slug:?}"
            )));
        };
        if entry.revoked {
            return Err(SplitDnsError::Revoked(slug));
        }
        if entry.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            return Err(SplitDnsError::Expired(slug));
        }
        entry.endpoint_id = receipt.endpoint_id;
        entry.rebind_count = receipt.rebind_count;
        Ok(entry.clone())
    }

    /// Resolve a peer slug with revocation and expiry enforcement.
    pub fn lookup(&self, slug: &str, now_ms: u64) -> LookupVerdict {
        let slug = slug.trim().to_ascii_lowercase();
        if self.revoked_slugs.contains(&slug) {
            return LookupVerdict::RefusedRevoked;
        }
        let Some(entry) = self.by_slug.get(&slug) else {
            return LookupVerdict::NotFound;
        };
        if entry.revoked {
            return LookupVerdict::RefusedRevoked;
        }
        if entry.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            return LookupVerdict::RefusedExpired;
        }
        LookupVerdict::Active(entry.vip)
    }

    /// Reverse lookup inside `10.99.0.0/16`.
    pub fn reverse_lookup(&self, ip: Ipv4Addr, now_ms: u64) -> Option<&str> {
        let slug = self.by_ip.get(&ip)?;
        if matches!(self.lookup(slug, now_ms), LookupVerdict::Active(_)) {
            Some(slug.as_str())
        } else {
            None
        }
    }

    /// Revoke a peer immediately. Further lookups return `RefusedRevoked`.
    pub fn revoke(&mut self, slug: &str) -> bool {
        let slug = slug.trim().to_ascii_lowercase();
        let inserted = self.revoked_slugs.insert(slug.clone());
        if let Some(entry) = self.by_slug.get_mut(&slug) {
            entry.revoked = true;
            return true;
        }
        inserted
    }

    /// Remove expired VIP entries.
    pub fn prune_expired(&mut self, now_ms: u64) {
        let expired: Vec<(String, Ipv4Addr)> = self
            .by_slug
            .iter()
            .filter(|(_, e)| e.expires_at_ms.is_some_and(|exp| now_ms >= exp))
            .map(|(s, e)| (s.clone(), e.vip))
            .collect();
        for (slug, ip) in expired {
            self.by_slug.remove(&slug);
            self.by_ip.remove(&ip);
        }
    }

    pub fn entry(&self, slug: &str) -> Option<&VipEntry> {
        self.by_slug.get(&slug.trim().to_ascii_lowercase())
    }

    pub fn active_count(&self, now_ms: u64) -> usize {
        self.by_slug
            .values()
            .filter(|e| !e.revoked && e.expires_at_ms.is_none_or(|exp| now_ms < exp))
            .count()
    }
}

/// Decoded single-question DNS query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DnsQuery {
    pub id: u16,
    pub flags: u16,
    pub qname: String,
    pub qtype: u16,
    pub qclass: u16,
    /// Raw question section bytes (starting at offset 12) for echoing back.
    pub question_wire: Vec<u8>,
}

fn read_u16(buf: &[u8], offset: usize) -> Result<u16, SplitDnsError> {
    if offset + 2 > buf.len() {
        return Err(SplitDnsError::MalformedPacket("truncated u16"));
    }
    Ok(u16::from_be_bytes([buf[offset], buf[offset + 1]]))
}

/// Decode an RFC 1035 domain name with compression-pointer cycle protection.
pub fn decode_dns_name(buf: &[u8], start: usize) -> Result<(String, usize), SplitDnsError> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut end_pos = None;
    let mut jumps = 0usize;
    loop {
        if pos >= buf.len() {
            return Err(SplitDnsError::MalformedPacket("truncated DNS name"));
        }
        let len = buf[pos];
        if len == 0 {
            if end_pos.is_none() {
                end_pos = Some(pos + 1);
            }
            break;
        }
        if (len & 0xc0) == 0xc0 {
            if pos + 1 >= buf.len() {
                return Err(SplitDnsError::MalformedPacket("truncated DNS pointer"));
            }
            jumps += 1;
            if jumps > 16 {
                return Err(SplitDnsError::MalformedPacket("DNS pointer loop"));
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            let ptr = (((len & 0x3f) as usize) << 8) | (buf[pos + 1] as usize);
            if ptr >= buf.len() {
                return Err(SplitDnsError::MalformedPacket("DNS pointer out of range"));
            }
            pos = ptr;
            continue;
        }
        if (len & 0xc0) != 0 {
            return Err(SplitDnsError::MalformedPacket("reserved DNS label flags"));
        }
        let n = len as usize;
        pos += 1;
        if pos + n > buf.len() {
            return Err(SplitDnsError::MalformedPacket("truncated DNS label"));
        }
        let label = std::str::from_utf8(&buf[pos..pos + n])
            .map_err(|_| SplitDnsError::MalformedPacket("non-UTF-8 DNS label"))?;
        labels.push(label.to_ascii_lowercase());
        pos += n;
    }
    Ok((labels.join("."), end_pos.unwrap_or(pos)))
}

/// Encode a domain name as RFC 1035 uncompressed length-prefixed labels.
pub fn encode_dns_name(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 2);
    let trimmed = name.trim().trim_end_matches('.');
    if !trimmed.is_empty() {
        for label in trimmed.split('.') {
            let bytes = label.as_bytes();
            let n = bytes.len().min(63);
            out.push(n as u8);
            out.extend_from_slice(&bytes[..n]);
        }
    }
    out.push(0);
    out
}

/// Parse an incoming DNS query packet.
pub fn parse_dns_query(packet: &[u8]) -> Result<DnsQuery, SplitDnsError> {
    if packet.len() < 12 {
        return Err(SplitDnsError::MalformedPacket(
            "header shorter than 12 bytes",
        ));
    }
    let id = read_u16(packet, 0)?;
    let flags = read_u16(packet, 2)?;
    let qdcount = read_u16(packet, 4)?;
    if qdcount == 0 {
        return Err(SplitDnsError::MalformedPacket("query has zero questions"));
    }
    let (qname, after_name) = decode_dns_name(packet, 12)?;
    let qtype = read_u16(packet, after_name)?;
    let qclass = read_u16(packet, after_name + 2)?;
    let qend = after_name + 4;
    Ok(DnsQuery {
        id,
        flags,
        qname,
        qtype,
        qclass,
        question_wire: packet[12..qend].to_vec(),
    })
}

fn push_response_header(
    out: &mut Vec<u8>,
    id: u16,
    req_flags: u16,
    rcode: u8,
    authoritative: bool,
    ancount: u16,
    qdcount: u16,
) {
    let mut flags = FLAG_QR | FLAG_RA | (req_flags & FLAG_RD) | (rcode as u16 & 0x0f);
    if authoritative {
        flags |= FLAG_AA;
    }
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&qdcount.to_be_bytes());
    out.extend_from_slice(&ancount.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // nscount
    out.extend_from_slice(&0u16.to_be_bytes()); // arcount
}

/// Encode an authoritative `A` response for a peer VIP.
pub fn encode_a_response(query: &DnsQuery, ip: Ipv4Addr, ttl_sec: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    push_response_header(&mut out, query.id, query.flags, RCODE_NOERROR, true, 1, 1);
    out.extend_from_slice(&query.question_wire);
    out.extend_from_slice(&0xc00cu16.to_be_bytes()); // pointer to question qname
    out.extend_from_slice(&DNS_TYPE_A.to_be_bytes());
    out.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    out.extend_from_slice(&ttl_sec.to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&ip.octets());
    out
}

/// Encode an authoritative `PTR` response for reverse lookups in `10.99.0.0/16`.
pub fn encode_ptr_response(query: &DnsQuery, fqdn: &str, ttl_sec: u32) -> Vec<u8> {
    let rdata = encode_dns_name(fqdn);
    let mut out = Vec::with_capacity(64 + rdata.len());
    push_response_header(&mut out, query.id, query.flags, RCODE_NOERROR, true, 1, 1);
    out.extend_from_slice(&query.question_wire);
    out.extend_from_slice(&0xc00cu16.to_be_bytes());
    out.extend_from_slice(&DNS_TYPE_PTR.to_be_bytes());
    out.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    out.extend_from_slice(&ttl_sec.to_be_bytes());
    out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(&rdata);
    out
}

/// Encode an authoritative NODATA response (e.g. `AAAA` on an IPv4-only VIP).
pub fn encode_nodata_response(query: &DnsQuery) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + query.question_wire.len());
    push_response_header(&mut out, query.id, query.flags, RCODE_NOERROR, true, 0, 1);
    out.extend_from_slice(&query.question_wire);
    out
}

/// Encode a DNS error response (`NXDOMAIN`, `REFUSED`, `SERVFAIL`, `FORMERR`).
pub fn encode_error_response(query: &DnsQuery, rcode: u8, authoritative: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + query.question_wire.len());
    push_response_header(&mut out, query.id, query.flags, rcode, authoritative, 0, 1);
    out.extend_from_slice(&query.question_wire);
    out
}

/// Encode a minimal `FORMERR` or `SERVFAIL` response from raw header bytes.
pub fn encode_raw_error(packet: &[u8], rcode: u8) -> Vec<u8> {
    let id = if packet.len() >= 2 {
        u16::from_be_bytes([packet[0], packet[1]])
    } else {
        0
    };
    let req_flags = if packet.len() >= 4 {
        u16::from_be_bytes([packet[2], packet[3]])
    } else {
        0
    };
    let mut out = Vec::with_capacity(12);
    push_response_header(&mut out, id, req_flags, rcode, false, 0, 0);
    out
}

/// Extract the first `A` record IPv4 address from a DNS response (used in tests
/// and diagnostics).
pub fn extract_first_a(packet: &[u8]) -> Result<Option<Ipv4Addr>, SplitDnsError> {
    if packet.len() < 12 {
        return Err(SplitDnsError::MalformedPacket(
            "response shorter than 12 bytes",
        ));
    }
    let qdcount = read_u16(packet, 4)? as usize;
    let ancount = read_u16(packet, 6)? as usize;
    let mut pos = 12usize;
    for _ in 0..qdcount {
        let (_, next) = decode_dns_name(packet, pos)?;
        pos = next + 4;
    }
    for _ in 0..ancount {
        let (_, next) = decode_dns_name(packet, pos)?;
        let rtype = read_u16(packet, next)?;
        let rdlen = read_u16(packet, next + 8)? as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlen;
        if rdata_end > packet.len() {
            return Err(SplitDnsError::MalformedPacket("truncated answer rdata"));
        }
        if rtype == DNS_TYPE_A && rdlen == 4 {
            return Ok(Some(Ipv4Addr::new(
                packet[rdata_start],
                packet[rdata_start + 1],
                packet[rdata_start + 2],
                packet[rdata_start + 3],
            )));
        }
        pos = rdata_end;
    }
    Ok(None)
}

/// Read the RCODE field from a DNS packet header.
pub fn packet_rcode(packet: &[u8]) -> Option<u8> {
    (packet.len() >= 4).then(|| packet[3] & 0x0f)
}

/// Prefix a DNS message with its 2-byte big-endian RFC 1035 TCP length header.
pub fn frame_tcp_dns(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + msg.len());
    out.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    out.extend_from_slice(msg);
    out
}

/// Decision produced for an incoming split-DNS packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DnsDecision {
    /// Reply directly with the encoded DNS packet.
    Local(Vec<u8>),
    /// Forward transparently to the configured upstream resolver.
    Forward,
}

/// Split-DNS routing engine combining `<suffix>` matching, authorized VIP
/// lookups, `10.99.0.0/16` PTR answers, and upstream pass-through.
#[derive(Clone, Debug)]
pub struct SplitDnsEngine {
    pub suffix: String,
    pub ttl_sec: u32,
    pub allocator: VipAllocator,
    pub invites: ReverseInviteStore,
}

impl SplitDnsEngine {
    pub fn new(suffix: &str, invite_salt: impl Into<String>) -> Result<Self, SplitDnsError> {
        let suffix = normalize_suffix(suffix)?;
        Ok(Self {
            suffix,
            ttl_sec: DEFAULT_LOCAL_TTL_SEC,
            allocator: VipAllocator::new(),
            invites: ReverseInviteStore::new(invite_salt),
        })
    }

    /// Decide whether a raw DNS query is answered locally or forwarded upstream.
    // r[impl tunnel.split-dns.resolver]
    pub fn route_packet(&self, packet: &[u8], now_ms: u64) -> DnsDecision {
        let query = match parse_dns_query(packet) {
            Ok(q) => q,
            Err(_) => return DnsDecision::Local(encode_raw_error(packet, RCODE_FORMERR)),
        };

        // Reverse PTR lookups inside 10.99.0.0/16 stay local.
        if query.qtype == DNS_TYPE_PTR && query.qclass == DNS_CLASS_IN {
            if let Some(ip) = parse_in_addr_arpa(&query.qname) {
                return match self.allocator.reverse_lookup(ip, now_ms) {
                    Some(slug) => {
                        let fqdn = format!("{slug}.{}.", self.suffix);
                        DnsDecision::Local(encode_ptr_response(&query, &fqdn, self.ttl_sec))
                    }
                    None => DnsDecision::Local(encode_error_response(&query, RCODE_NXDOMAIN, true)),
                };
            }
        }

        // Everything outside `.<suffix>` forwards transparently upstream.
        let Some(matched) = match_peer_name(&query.qname, &self.suffix) else {
            return DnsDecision::Forward;
        };

        if query.qclass != DNS_CLASS_IN {
            return DnsDecision::Local(encode_error_response(&query, RCODE_NOTIMP, true));
        }

        match self.allocator.lookup(&matched.device, now_ms) {
            LookupVerdict::Active(ip) => match query.qtype {
                DNS_TYPE_A => DnsDecision::Local(encode_a_response(&query, ip, self.ttl_sec)),
                DNS_TYPE_AAAA => DnsDecision::Local(encode_nodata_response(&query)),
                _ => DnsDecision::Local(encode_nodata_response(&query)),
            },
            LookupVerdict::RefusedRevoked | LookupVerdict::RefusedExpired => {
                DnsDecision::Local(encode_error_response(&query, RCODE_REFUSED, true))
            }
            LookupVerdict::NotFound => {
                DnsDecision::Local(encode_error_response(&query, RCODE_NXDOMAIN, true))
            }
        }
    }
}

/// Target platform for generated opt-in Tier 2 DNS installer files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallPlatform {
    Macos,
    Linux,
    All,
}

impl InstallPlatform {
    pub fn parse(raw: &str) -> Result<Self, SplitDnsError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "macos" | "darwin" => Ok(Self::Macos),
            "linux" => Ok(Self::Linux),
            "all" | "both" => Ok(Self::All),
            other => Err(SplitDnsError::Io(format!(
                "unknown platform {other:?}: expected macos, linux, or all"
            ))),
        }
    }

    pub fn host_default() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Linux
        }
    }
}

/// Parameters for generating opt-in Tier 2 `--tun` and split-DNS configs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDnsInstallConfig {
    pub domain: String,
    pub listen: SocketAddr,
    pub upstream: SocketAddr,
    pub tun_cidr: String,
    pub binary_path: String,
    pub platform: InstallPlatform,
}

impl SplitDnsInstallConfig {
    pub fn validate(mut self) -> Result<Self, SplitDnsError> {
        self.domain = normalize_suffix(&self.domain)?;
        validate_vip_cidr(&self.tun_cidr)?;
        if self.binary_path.trim().is_empty() {
            self.binary_path = "prima-tunnel".to_string();
        }
        Ok(self)
    }
}

/// One generated config artifact paired with its relative and system paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedConfigFile {
    pub platform: &'static str,
    pub system_path: String,
    pub relative_path: String,
    pub content: String,
}

/// Status report for installed (or `--output-dir` staged) split-DNS files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallStatusEntry {
    pub platform: &'static str,
    pub path: PathBuf,
    pub present: bool,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render the macOS LaunchDaemon plist and `/etc/resolver/<suffix>` config.
pub fn generate_macos_files(cfg: &SplitDnsInstallConfig) -> Vec<GeneratedConfigFile> {
    let port = cfg.listen.port();
    let ip = cfg.listen.ip();
    let plist_path = format!("/Library/LaunchDaemons/{MACOS_LAUNCHD_LABEL}.plist");
    let resolver_path = format!("/etc/resolver/{}", cfg.domain);
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{bin}</string>
        <string>mesh-dial</string>
        <string>--tun</string>
        <string>--domain</string>
        <string>{domain}</string>
        <string>--dns-listen</string>
        <string>{listen}</string>
        <string>--dns-upstream</string>
        <string>{upstream}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#,
        label = MACOS_LAUNCHD_LABEL,
        bin = xml_escape(&cfg.binary_path),
        domain = xml_escape(&cfg.domain),
        listen = xml_escape(&cfg.listen.to_string()),
        upstream = xml_escape(&cfg.upstream.to_string()),
    );
    let resolver = format!(
        "# Opt-in Tier 2 split-DNS resolver for .{domain}\n# Managed by prima-tunnel dns install (Tier 1 zero-root remains default).\nnameserver {ip}\nport {port}\nsearch_order 1\ntimeout 2\n",
        domain = cfg.domain
    );
    vec![
        GeneratedConfigFile {
            platform: "macos",
            system_path: plist_path.clone(),
            relative_path: plist_path.trim_start_matches('/').to_string(),
            content: plist,
        },
        GeneratedConfigFile {
            platform: "macos",
            system_path: resolver_path.clone(),
            relative_path: resolver_path.trim_start_matches('/').to_string(),
            content: resolver,
        },
    ]
}

/// Render the Linux `systemd` unit and `systemd-resolved` drop-in config.
pub fn generate_linux_files(cfg: &SplitDnsInstallConfig) -> Vec<GeneratedConfigFile> {
    let unit_path = format!("/etc/systemd/system/{LINUX_SYSTEMD_UNIT}");
    let dropin_path = format!(
        "/etc/systemd/resolved.conf.d/prima-tunnel-{}.conf",
        cfg.domain.replace('.', "-")
    );
    let unit = format!(
        "[Unit]\nDescription=Opt-in Tier 2 prima-tunnel split-DNS responder (.{domain})\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\nExecStart={bin} mesh-dial --tun --domain {domain} --dns-listen {listen} --dns-upstream {upstream}\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=multi-user.target\n",
        domain = cfg.domain,
        bin = cfg.binary_path,
        listen = cfg.listen,
        upstream = cfg.upstream,
    );
    let dropin = format!(
        "# Opt-in Tier 2 split-DNS drop-in for .{domain}\n# Managed by prima-tunnel dns install (Tier 1 zero-root remains default).\n[Resolve]\nDNS={listen}\nDomains=~{domain}\nDNSSEC=no\nDNSOverTLS=no\n",
        domain = cfg.domain,
        listen = cfg.listen,
    );
    vec![
        GeneratedConfigFile {
            platform: "linux",
            system_path: unit_path.clone(),
            relative_path: unit_path.trim_start_matches('/').to_string(),
            content: unit,
        },
        GeneratedConfigFile {
            platform: "linux",
            system_path: dropin_path.clone(),
            relative_path: dropin_path.trim_start_matches('/').to_string(),
            content: dropin,
        },
    ]
}

/// Generate all requested opt-in Tier 2 split-DNS config files.
// r[impl tunnel.split-dns.install]
pub fn generate_install_files(
    cfg: &SplitDnsInstallConfig,
) -> Result<Vec<GeneratedConfigFile>, SplitDnsError> {
    let validated = cfg.clone().validate()?;
    let mut out = Vec::new();
    if matches!(
        validated.platform,
        InstallPlatform::Macos | InstallPlatform::All
    ) {
        out.extend(generate_macos_files(&validated));
    }
    if matches!(
        validated.platform,
        InstallPlatform::Linux | InstallPlatform::All
    ) {
        out.extend(generate_linux_files(&validated));
    }
    Ok(out)
}

fn target_path(file: &GeneratedConfigFile, output_dir: Option<&Path>) -> PathBuf {
    match output_dir {
        Some(dir) => dir.join(&file.relative_path),
        None => PathBuf::from(&file.system_path),
    }
}

/// Write generated split-DNS configs (or skip writes when `dry_run` is true).
// r[impl tunnel.split-dns.install]
pub fn install_configs(
    cfg: &SplitDnsInstallConfig,
    output_dir: Option<&Path>,
    dry_run: bool,
) -> Result<Vec<PathBuf>, SplitDnsError> {
    let files = generate_install_files(cfg)?;
    let mut written = Vec::with_capacity(files.len());
    for f in &files {
        let dest = target_path(f, output_dir);
        if !dry_run {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| SplitDnsError::Io(format!("mkdir {}: {e}", parent.display())))?;
            }
            std::fs::write(&dest, &f.content)
                .map_err(|e| SplitDnsError::Io(format!("write {}: {e}", dest.display())))?;
        }
        written.push(dest);
    }
    Ok(written)
}

/// Remove generated split-DNS configs (or skip deletes when `dry_run` is true).
// r[impl tunnel.split-dns.install]
pub fn uninstall_configs(
    cfg: &SplitDnsInstallConfig,
    output_dir: Option<&Path>,
    dry_run: bool,
) -> Result<Vec<PathBuf>, SplitDnsError> {
    let files = generate_install_files(cfg)?;
    let mut removed = Vec::with_capacity(files.len());
    for f in &files {
        let dest = target_path(f, output_dir);
        if dest.exists() {
            if !dry_run {
                std::fs::remove_file(&dest)
                    .map_err(|e| SplitDnsError::Io(format!("remove {}: {e}", dest.display())))?;
            }
            removed.push(dest);
        }
    }
    Ok(removed)
}

/// Inspect whether each opt-in split-DNS config file is present.
pub fn inspect_install_status(
    cfg: &SplitDnsInstallConfig,
    output_dir: Option<&Path>,
) -> Result<Vec<InstallStatusEntry>, SplitDnsError> {
    let files = generate_install_files(cfg)?;
    Ok(files
        .iter()
        .map(|f| {
            let path = target_path(f, output_dir);
            let present = path.exists();
            InstallStatusEntry {
                platform: f.platform,
                path,
                present,
            }
        })
        .collect())
}

// ---------------------------------------------------------------- native server

#[cfg(feature = "native")]
pub mod server {
    use super::*;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream, UdpSocket};

    const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(2);

    /// Thread-safe handle shared by the UDP and TCP split-DNS listeners.
    pub type SharedSplitDns = Arc<RwLock<SplitDnsEngine>>;

    /// Forward one UDP DNS query to `upstream` and return the raw reply.
    pub async fn forward_udp(query: &[u8], upstream: SocketAddr) -> Result<Vec<u8>, String> {
        let bind_addr: SocketAddr = if upstream.is_ipv4() {
            "0.0.0.0:0".parse().unwrap()
        } else {
            "[::]:0".parse().unwrap()
        };
        let sock = UdpSocket::bind(bind_addr)
            .await
            .map_err(|e| format!("upstream udp bind: {e}"))?;
        sock.connect(upstream)
            .await
            .map_err(|e| format!("upstream udp connect {upstream}: {e}"))?;
        sock.send(query)
            .await
            .map_err(|e| format!("upstream udp send: {e}"))?;
        let mut buf = vec![0u8; MAX_DNS_UDP_BYTES];
        let n = tokio::time::timeout(UPSTREAM_TIMEOUT, sock.recv(&mut buf))
            .await
            .map_err(|_| format!("upstream udp timeout ({upstream})"))?
            .map_err(|e| format!("upstream udp recv: {e}"))?;
        buf.truncate(n);
        Ok(buf)
    }

    /// Forward one TCP DNS query (unframed slice) to `upstream`.
    pub async fn forward_tcp(query: &[u8], upstream: SocketAddr) -> Result<Vec<u8>, String> {
        let mut stream = tokio::time::timeout(UPSTREAM_TIMEOUT, TcpStream::connect(upstream))
            .await
            .map_err(|_| format!("upstream tcp connect timeout ({upstream})"))?
            .map_err(|e| format!("upstream tcp connect {upstream}: {e}"))?;
        let framed = frame_tcp_dns(query);
        stream
            .write_all(&framed)
            .await
            .map_err(|e| format!("upstream tcp write: {e}"))?;
        let mut len_buf = [0u8; 2];
        tokio::time::timeout(UPSTREAM_TIMEOUT, stream.read_exact(&mut len_buf))
            .await
            .map_err(|_| format!("upstream tcp read timeout ({upstream})"))?
            .map_err(|e| format!("upstream tcp read len: {e}"))?;
        let msg_len = u16::from_be_bytes(len_buf) as usize;
        if msg_len == 0 || msg_len > MAX_DNS_TCP_BYTES {
            return Err(format!("bad upstream tcp dns length {msg_len}"));
        }
        let mut body = vec![0u8; msg_len];
        tokio::time::timeout(UPSTREAM_TIMEOUT, stream.read_exact(&mut body))
            .await
            .map_err(|_| format!("upstream tcp body timeout ({upstream})"))?
            .map_err(|e| format!("upstream tcp read body: {e}"))?;
        Ok(body)
    }

    /// Serve UDP DNS queries forever on `sock`.
    // r[impl tunnel.split-dns.resolver]
    pub async fn serve_udp(sock: Arc<UdpSocket>, engine: SharedSplitDns, upstream: SocketAddr) {
        let mut buf = vec![0u8; MAX_DNS_UDP_BYTES];
        while let Ok((n, peer)) = sock.recv_from(&mut buf).await {
            let query = buf[..n].to_vec();
            let sock = sock.clone();
            let engine = engine.clone();
            tokio::spawn(async move {
                let now = crate::mesh::now_ms();
                let decision = {
                    let guard = engine.read().unwrap_or_else(|e| e.into_inner());
                    guard.route_packet(&query, now)
                };
                let reply = match decision {
                    DnsDecision::Local(resp) => resp,
                    DnsDecision::Forward => forward_udp(&query, upstream)
                        .await
                        .unwrap_or_else(|_| encode_raw_error(&query, RCODE_SERVFAIL)),
                };
                let _ = sock.send_to(&reply, peer).await;
            });
        }
    }

    /// Serve length-prefixed TCP DNS queries forever on `listener`.
    // r[impl tunnel.split-dns.resolver]
    pub async fn serve_tcp(listener: TcpListener, engine: SharedSplitDns, upstream: SocketAddr) {
        while let Ok((mut stream, _peer)) = listener.accept().await {
            let engine = engine.clone();
            tokio::spawn(async move {
                loop {
                    let mut len_buf = [0u8; 2];
                    if stream.read_exact(&mut len_buf).await.is_err() {
                        break;
                    }
                    let msg_len = u16::from_be_bytes(len_buf) as usize;
                    if msg_len == 0 || msg_len > MAX_DNS_TCP_BYTES {
                        break;
                    }
                    let mut query = vec![0u8; msg_len];
                    if stream.read_exact(&mut query).await.is_err() {
                        break;
                    }
                    let now = crate::mesh::now_ms();
                    let decision = {
                        let guard = engine.read().unwrap_or_else(|e| e.into_inner());
                        guard.route_packet(&query, now)
                    };
                    let reply = match decision {
                        DnsDecision::Local(resp) => resp,
                        DnsDecision::Forward => forward_tcp(&query, upstream)
                            .await
                            .unwrap_or_else(|_| encode_raw_error(&query, RCODE_SERVFAIL)),
                    };
                    if stream.write_all(&frame_tcp_dns(&reply)).await.is_err() {
                        break;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_766_150_400_000;
    const TEST_SUFFIX: &str = "mesh.example";

    fn build_query_packet(id: u16, qname: &str, qtype: u16) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&FLAG_RD.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes()); // qdcount
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&encode_dns_name(qname));
        out.extend_from_slice(&qtype.to_be_bytes());
        out.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
        out
    }

    #[test]
    fn suffix_validation_and_matching_never_capture_public_domains() {
        assert_eq!(normalize_suffix("Mesh.Example.").unwrap(), TEST_SUFFIX);
        for bad in ["", ".", "-bad.example", "bad..example", "has space.example"] {
            assert!(normalize_suffix(bad).is_err(), "{bad:?}");
        }

        let m1 = match_peer_name("laptop.mesh.example.", TEST_SUFFIX).unwrap();
        assert_eq!(m1.device, "laptop");
        assert_eq!(m1.service, None);

        let m2 = match_peer_name("postgres.laptop.mesh.example", TEST_SUFFIX).unwrap();
        assert_eq!(m2.device, "laptop");
        assert_eq!(m2.service.as_deref(), Some("postgres"));

        for public in [
            "app.vannevar.tech",
            "example.com",
            "mesh.example",
            "a.b.c.mesh.example",
            "notmesh.example",
        ] {
            assert!(match_peer_name(public, TEST_SUFFIX).is_none(), "{public}");
        }
    }

    // r[verify tunnel.split-dns.vip]
    #[test]
    fn vip_allocator_is_deterministic_and_enforces_keycard_and_circle_gates() {
        let mut alloc = VipAllocator::new();
        let no_net = PeerGrant::keycard("k_no_net", false, false, true, None);
        assert!(matches!(
            alloc.allocate_authorized("laptop", "ep-1", &no_net, NOW),
            Err(SplitDnsError::NoNetEffect)
        ));

        let guarded = PeerGrant::keycard("k_guard", true, true, true, None);
        assert!(matches!(
            alloc.allocate_authorized("laptop", "ep-1", &guarded, NOW),
            Err(SplitDnsError::Guarded)
        ));

        let out_of_scope = PeerGrant::circle("circle:team", false, None);
        assert!(matches!(
            alloc.allocate_authorized("laptop", "ep-1", &out_of_scope, NOW),
            Err(SplitDnsError::Unauthorized(_))
        ));

        let expired = PeerGrant::keycard("k_exp", true, false, true, Some(NOW));
        assert!(matches!(
            alloc.allocate_authorized("laptop", "ep-1", &expired, NOW),
            Err(SplitDnsError::Expired(_))
        ));

        let good_kc = PeerGrant::keycard("k_ok", true, false, true, Some(NOW + 60_000));
        let e1 = alloc
            .allocate_authorized("laptop", "ep-1", &good_kc, NOW)
            .unwrap();
        assert!(is_vip(e1.vip));
        assert_ne!(e1.vip, VIP_GATEWAY);

        let mut alloc2 = VipAllocator::new();
        let e2 = alloc2
            .allocate_authorized("laptop", "ep-1", &good_kc, NOW)
            .unwrap();
        assert_eq!(e1.vip, e2.vip, "VIP assignment must be deterministic");

        assert_eq!(alloc.reverse_lookup(e1.vip, NOW), Some("laptop"));
        assert_eq!(
            alloc.lookup("laptop", NOW + 60_000),
            LookupVerdict::RefusedExpired
        );
        assert!(alloc.revoke("laptop"));
        assert_eq!(alloc.lookup("laptop", NOW), LookupVerdict::RefusedRevoked);
        assert_eq!(alloc.reverse_lookup(e1.vip, NOW), None);
    }

    // r[verify tunnel.split-dns.vip]
    #[test]
    fn sleep_wake_rebind_preserves_peer_vip_with_reverse_invite() {
        let mut engine = SplitDnsEngine::new(TEST_SUFFIX, "split-dns-test-salt").unwrap();
        let inv = engine
            .invites
            .issue_invite("worker-box", "parts/tunnel", "owner", None, NOW)
            .unwrap();
        let claim = engine
            .invites
            .claim_qr(&inv.token, "ep-boot-1", NOW + 1_000)
            .unwrap();
        let grant = PeerGrant::circle("roster:ops", true, None);

        let wrong = engine.allocator.allocate_from_invite(
            &engine.invites,
            "worker-box",
            "ep-impostor",
            &grant,
            NOW + 2_000,
        );
        assert!(matches!(wrong, Err(SplitDnsError::Unauthorized(_))));

        let first = engine
            .allocator
            .allocate_from_invite(
                &engine.invites,
                "worker-box",
                "ep-boot-1",
                &grant,
                NOW + 2_000,
            )
            .unwrap();

        let rebound = engine
            .allocator
            .rebind_with_invite(
                &mut engine.invites,
                "worker-box",
                "ep-after-wake",
                &claim.rebind_secret,
                NOW + 600_000,
            )
            .unwrap();
        assert_eq!(rebound.vip, first.vip);
        assert_eq!(rebound.endpoint_id, "ep-after-wake");
        assert_eq!(rebound.rebind_count, 1);
    }

    // r[verify tunnel.split-dns.resolver]
    #[test]
    fn split_dns_engine_answers_peers_ptr_nodata_and_forwards_public_names() {
        let mut engine = SplitDnsEngine::new(TEST_SUFFIX, "router-salt").unwrap();
        let grant = PeerGrant::keycard("k_mesh", true, false, true, None);
        let peer = engine
            .allocator
            .allocate_authorized("studio", "ep-studio", &grant, NOW)
            .unwrap();

        // Authorized A query returns deterministic 10.99.x.y.
        let q_a = build_query_packet(0x1234, "studio.mesh.example", DNS_TYPE_A);
        match engine.route_packet(&q_a, NOW) {
            DnsDecision::Local(resp) => {
                assert_eq!(packet_rcode(&resp), Some(RCODE_NOERROR));
                assert_eq!(extract_first_a(&resp).unwrap(), Some(peer.vip));
            }
            DnsDecision::Forward => panic!("peer A query must stay local"),
        }

        // Service subdomain resolves to the same peer VIP.
        let q_svc = build_query_packet(0x1235, "postgres.studio.mesh.example", DNS_TYPE_A);
        match engine.route_packet(&q_svc, NOW) {
            DnsDecision::Local(resp) => {
                assert_eq!(extract_first_a(&resp).unwrap(), Some(peer.vip));
            }
            DnsDecision::Forward => panic!("peer service query must stay local"),
        }

        // AAAA query returns authoritative NODATA.
        let q_aaaa = build_query_packet(0x1236, "studio.mesh.example", DNS_TYPE_AAAA);
        match engine.route_packet(&q_aaaa, NOW) {
            DnsDecision::Local(resp) => {
                assert_eq!(packet_rcode(&resp), Some(RCODE_NOERROR));
                assert_eq!(extract_first_a(&resp).unwrap(), None);
            }
            DnsDecision::Forward => panic!("peer AAAA query must stay local"),
        }

        // Reverse PTR inside 10.99.0.0/16 resolves back to FQDN.
        let o = peer.vip.octets();
        let ptr_name = format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0]);
        let q_ptr = build_query_packet(0x1237, &ptr_name, DNS_TYPE_PTR);
        match engine.route_packet(&q_ptr, NOW) {
            DnsDecision::Local(resp) => {
                assert_eq!(packet_rcode(&resp), Some(RCODE_NOERROR));
            }
            DnsDecision::Forward => panic!("VIP PTR query must stay local"),
        }

        // Unknown peer returns NXDOMAIN.
        let q_unk = build_query_packet(0x1238, "ghost.mesh.example", DNS_TYPE_A);
        match engine.route_packet(&q_unk, NOW) {
            DnsDecision::Local(resp) => assert_eq!(packet_rcode(&resp), Some(RCODE_NXDOMAIN)),
            DnsDecision::Forward => panic!("unknown peer query must stay local"),
        }

        // Revoked peer returns REFUSED.
        engine.allocator.revoke("studio");
        match engine.route_packet(&q_a, NOW) {
            DnsDecision::Local(resp) => assert_eq!(packet_rcode(&resp), Some(RCODE_REFUSED)),
            DnsDecision::Forward => panic!("revoked peer query must return REFUSED"),
        }

        // Public hostnames always forward transparently upstream.
        let q_pub = build_query_packet(0x1239, "app.vannevar.tech", DNS_TYPE_A);
        assert_eq!(engine.route_packet(&q_pub, NOW), DnsDecision::Forward);
    }

    #[test]
    fn dns_name_decoder_handles_compression_pointers_and_rejects_loops() {
        let mut pkt = vec![0u8; 12];
        let base_off = pkt.len();
        pkt.extend_from_slice(&encode_dns_name("mesh.example"));
        let ptr_off = pkt.len();
        pkt.push(6);
        pkt.extend_from_slice(b"studio");
        pkt.push(0xc0);
        pkt.push(base_off as u8);
        let (name, end) = decode_dns_name(&pkt, ptr_off).unwrap();
        assert_eq!(name, "studio.mesh.example");
        assert_eq!(end, ptr_off + 9);

        // Self-referencing pointer must fail closed instead of looping.
        let loop_pkt = [0xc0u8, 0x00];
        assert!(decode_dns_name(&loop_pkt, 0).is_err());
    }

    // r[verify tunnel.split-dns.install]
    #[test]
    fn install_status_and_uninstall_configs_in_temp_dir_for_macos_and_linux() {
        let dir = std::env::temp_dir().join(format!(
            "prima-tunnel-split-dns-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = SplitDnsInstallConfig {
            domain: TEST_SUFFIX.to_string(),
            listen: DEFAULT_DNS_LISTEN.parse().unwrap(),
            upstream: DEFAULT_DNS_UPSTREAM.parse().unwrap(),
            tun_cidr: VIP_CIDR.to_string(),
            binary_path: "/usr/local/bin/prima-tunnel".to_string(),
            platform: InstallPlatform::All,
        };

        let files = generate_install_files(&cfg).unwrap();
        assert_eq!(files.len(), 4);
        assert!(files
            .iter()
            .any(|f| f.system_path == format!("/etc/resolver/{TEST_SUFFIX}")));
        assert!(files
            .iter()
            .any(|f| f.system_path.ends_with(".plist") && f.content.contains(MACOS_LAUNCHD_LABEL)));
        assert!(files
            .iter()
            .any(|f| f.system_path.ends_with(LINUX_SYSTEMD_UNIT) && f.content.contains("--tun")));
        assert!(files
            .iter()
            .any(|f| f.content.contains(&format!("Domains=~{TEST_SUFFIX}"))));

        let written = install_configs(&cfg, Some(&dir), false).unwrap();
        assert_eq!(written.len(), 4);
        let st = inspect_install_status(&cfg, Some(&dir)).unwrap();
        assert!(st.iter().all(|s| s.present));

        let removed = uninstall_configs(&cfg, Some(&dir), false).unwrap();
        assert_eq!(removed.len(), 4);
        let st_after = inspect_install_status(&cfg, Some(&dir)).unwrap();
        assert!(st_after.iter().all(|s| !s.present));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
