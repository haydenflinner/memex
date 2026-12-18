//! The capability gate: who may open a flow to a service.
//!
//! The gate runs on the host before it touches the service's target.
//! It admits a flow on one of two grounds, and on nothing else:
//!
//! 1. **A keycard.** The `Open` frame carries a `vcap_1` keycard. The
//!    host verifies it with the account's root secret
//!    ([`literate_seal::keycard::verify`]): the chain is authentic, no
//!    block widens the block before it, no block is revoked or expired.
//!    Then every block must grant `read` on the service's page, and
//!    every block must carry the `net` effect. A keycard without `+net`
//!    opens pages but never a socket. A keycard with a guard is refused,
//!    because this host cannot run Lina.
//! 2. **A roster.** With no keycard, the dialer's iroh endpoint must be
//!    a device of a person who holds at least `read` on the service
//!    page's roster, directly or through a circle (a group roster). The
//!    walk is [`literate_seal::roster::Roster::role_of`].
//!
//! There is no address list. The endpoint id a QUIC handshake proves is
//! the only network fact the gate reads.

use crate::registry::{Registry, Service};
use crate::wire::{Open, Proto, Status};
use literate_seal::keycard;
use literate_seal::roster::{Kind, Op, Role, Roster};
use std::collections::{BTreeMap, BTreeSet};

/// The keycard action a dial needs.
pub const DIAL_POWER: &str = "read";
/// The keycard effect a dial needs, in every block.
pub const DIAL_EFFECT: &str = "net";

/// Why the gate let a flow in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Basis {
    /// The keycard chain, by block id, root first.
    Keycard { ids: Vec<String> },
    /// The person, and the role the page's roster gives them.
    Roster { person: String, role: Role },
}

/// An admitted flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admit {
    pub service: Service,
    pub basis: Basis,
    /// Unix ms at which the grant ends, if it ends. The host cuts the
    /// flow then, so an open stream does not outlive its keycard.
    pub until_ms: Option<u64>,
}

/// Why the gate refused a flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied {
    UnknownService(String),
    WrongProto { service: String, has: Proto },
    BadKeycard(String),
    NoNetEffect,
    OutOfScope { page: String },
    Guarded,
    NotMember { page: String },
}

impl Denied {
    /// The reply status a refusal sends.
    pub fn status(&self) -> Status {
        match self {
            Denied::UnknownService(_) => Status::UnknownService,
            Denied::WrongProto { .. } => Status::BadFrame,
            _ => Status::Forbidden,
        }
    }
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Denied::UnknownService(s) => write!(f, "no service named {s}"),
            Denied::WrongProto { service, has } => {
                write!(f, "service {service} carries {}", has.name())
            }
            Denied::BadKeycard(why) => write!(f, "keycard refused: {why}"),
            Denied::NoNetEffect => f.write_str("the keycard does not carry +net in every block"),
            Denied::OutOfScope { page } => {
                write!(f, "the keycard does not grant read on {page}")
            }
            Denied::Guarded => f.write_str("the keycard has a guard, and this host cannot run one"),
            Denied::NotMember { page } => {
                write!(f, "this device's person is not on the roster of {page}")
            }
        }
    }
}

/// What the gate needs to know about people, pages and circles. A host
/// backs it with the rosters its keeper holds ([`RosterDirectory`]);
/// tests back it with a table.
pub trait Directory {
    /// The person the endpoint (a device key) acts for now.
    fn person_of(&self, endpoint: &str) -> Option<String>;
    /// The best role `person` holds on the page at `path` now, through
    /// any circle.
    fn role_on(&self, path: &str, person: &str) -> Option<Role>;
}

/// A directory that knows no people: only keycards open services. A
/// host with no keeper beside it uses this.
pub struct KeycardsOnly;

impl Directory for KeycardsOnly {
    fn person_of(&self, _endpoint: &str) -> Option<String> {
        None
    }
    fn role_on(&self, _path: &str, _person: &str) -> Option<Role> {
        None
    }
}

/// The account's keycard authority.
pub struct Keys<'a> {
    /// The root secret the account mints keycards with.
    pub secret: &'a str,
    /// Revoked keycard ids.
    pub revoked: &'a BTreeSet<String>,
}

/// Decide one `Open` from `peer` (its endpoint id) at `now_ms`.
pub fn authorize(
    reg: &Registry,
    open: &Open,
    peer: &str,
    keys: &Keys<'_>,
    dir: &dyn Directory,
    now_ms: u64,
) -> Result<Admit, Denied> {
    // r[impl mesh.admit.service]
    let service = reg
        .get(&open.service)
        .ok_or_else(|| Denied::UnknownService(open.service.clone()))?;
    if service.proto != open.proto {
        return Err(Denied::WrongProto {
            service: service.name.clone(),
            has: service.proto,
        });
    }
    if open.keycard.is_empty() {
        return by_roster(service, peer, dir);
    }
    by_keycard(service, &open.keycard, keys, now_ms)
}

// r[impl mesh.admit.keycard]
fn by_keycard(service: &Service, tok: &str, keys: &Keys<'_>, now_ms: u64) -> Result<Admit, Denied> {
    let k = keycard::verify(tok, keys.secret, keys.revoked, now_ms)
        .map_err(|e| Denied::BadKeycard(e.0))?;
    if !k.guards().is_empty() {
        return Err(Denied::Guarded);
    }
    let net_everywhere = k
        .chain
        .iter()
        .all(|g| g.fx.split(',').any(|f| f.trim() == DIAL_EFFECT));
    if !net_everywhere {
        return Err(Denied::NoNetEffect);
    }
    if !keycard::allows(&k, DIAL_POWER, &service.page) {
        return Err(Denied::OutOfScope {
            page: service.page.clone(),
        });
    }
    // r[impl mesh.admit.deadline]
    let until_ms = k.chain.iter().map(|g| g.exp).filter(|e| *e != 0).min();
    Ok(Admit {
        service: service.clone(),
        basis: Basis::Keycard {
            ids: k.ids().map(str::to_string).collect(),
        },
        until_ms,
    })
}

// r[impl mesh.admit.circle]
fn by_roster(service: &Service, peer: &str, dir: &dyn Directory) -> Result<Admit, Denied> {
    let not_member = || Denied::NotMember {
        page: service.page.clone(),
    };
    let person = dir.person_of(peer).ok_or_else(not_member)?;
    match dir.role_on(&service.page, &person) {
        Some(role) if role >= Role::Read => Ok(Admit {
            service: service.clone(),
            basis: Basis::Roster { person, role },
            until_ms: None,
        }),
        _ => Err(not_member()),
    }
}

/// A [`Directory`] that owns the rosters a host holds: person rosters
/// (whose devices are endpoint keys), group rosters (circles) and page
/// rosters. `mesh-host --rosters DIR` loads one from a keeper's chains.
///
/// The role is a member role only. A page that anyone may read does not
/// open its services to every device by that alone.
#[derive(Clone, Debug, Default)]
pub struct RosterDirectory {
    rosters: BTreeMap<String, Roster>,
    /// Page paths to the id of the page's roster.
    pages: BTreeMap<String, String>,
}

/// A chain that did not replay, with the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unloaded {
    /// The roster id the chain names, or empty for an empty chain.
    pub roster: String,
    pub why: String,
}

impl RosterDirectory {
    /// A directory over `rosters`, with `pages` mapping page paths to
    /// roster ids.
    pub fn new(rosters: BTreeMap<String, Roster>, pages: BTreeMap<String, String>) -> Self {
        RosterDirectory { rosters, pages }
    }

    /// Replay every chain. A chain can cite another roster (the signer's
    /// person, a circle it lists), so the replay runs in rounds until a
    /// round adds nothing. The chains that never replay come back with
    /// their last error, and the directory leaves them out.
    // r[impl mesh.admit.rosters]
    pub fn replay(chains: Vec<Vec<Op>>, pages: BTreeMap<String, String>) -> (Self, Vec<Unloaded>) {
        let mut rosters: BTreeMap<String, Roster> = BTreeMap::new();
        let mut waiting = chains;
        let mut errors: Vec<Unloaded> = Vec::new();
        loop {
            let before = waiting.len();
            errors.clear();
            let mut next = Vec::new();
            for ops in waiting {
                match Roster::from_ops(&ops, &rosters) {
                    Ok(r) => {
                        rosters.insert(r.id.clone(), r);
                    }
                    Err(e) => {
                        errors.push(Unloaded {
                            roster: ops.first().map(|o| o.roster.clone()).unwrap_or_default(),
                            why: e.to_string(),
                        });
                        next.push(ops);
                    }
                }
            }
            waiting = next;
            if waiting.is_empty() || waiting.len() == before {
                break;
            }
        }
        (RosterDirectory { rosters, pages }, errors)
    }

    /// The rosters, by id.
    pub fn rosters(&self) -> &BTreeMap<String, Roster> {
        &self.rosters
    }

    /// The roster id of the page at `path`.
    pub fn page_roster(&self, path: &str) -> Option<&str> {
        self.pages.get(path).map(String::as_str)
    }
}

/// One roster chain as a keeper exports it: a JSON array of ops.
pub fn parse_chain(json: &str) -> Result<Vec<Op>, String> {
    serde_json::from_str(json).map_err(|e| format!("not a roster chain: {e}"))
}

impl Directory for RosterDirectory {
    fn person_of(&self, endpoint: &str) -> Option<String> {
        self.rosters
            .values()
            .find(|r| r.kind == Kind::Person && !r.deleted && r.has_device(endpoint))
            .map(|r| r.id.clone())
    }

    fn role_on(&self, path: &str, person: &str) -> Option<Role> {
        let page = self.rosters.get(self.pages.get(path)?)?;
        if page.deleted || page.banned(person) {
            return None;
        }
        page.member_role_of(person, &self.rosters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::parse_services;
    use literate_seal::keycard::Grant;

    const SECRET: &str = "account-root-secret-for-tests";
    const NOW: u64 = 1_800_000_000_000;

    fn reg() -> Registry {
        parse_services(
            "```data\nmesh_services\nname,proto,target,page\npostgres,tcp,127.0.0.1:5432,ops/db\ndns,udp,127.0.0.1:53,ops/dns\n```\n",
            "ops/services",
        )
        .unwrap()
    }

    fn grant(id: &str, parent: &str, scope: &str, fx: &str, exp: u64) -> Grant {
        Grant {
            id: id.into(),
            parent: parent.into(),
            label: "test".into(),
            scope: scope.into(),
            powers: "read".into(),
            delegate: true,
            ttl: "7d".into(),
            exp,
            fx: fx.into(),
            budget: 0,
            guard: String::new(),
            iat: NOW - 1000,
        }
    }

    fn open(service: &str, proto: Proto, keycard: &str) -> Open {
        Open {
            proto,
            flow: 0,
            service: service.into(),
            keycard: keycard.into(),
        }
    }

    /// Endpoints to persons, and (page, person) to roles.
    struct Table {
        devices: BTreeMap<String, String>,
        roles: BTreeMap<(String, String), Role>,
    }

    impl Directory for Table {
        fn person_of(&self, endpoint: &str) -> Option<String> {
            self.devices.get(endpoint).cloned()
        }
        fn role_on(&self, path: &str, person: &str) -> Option<Role> {
            self.roles
                .get(&(path.to_string(), person.to_string()))
                .copied()
        }
    }

    fn nobody() -> Table {
        Table {
            devices: BTreeMap::new(),
            roles: BTreeMap::new(),
        }
    }

    fn check(tok: &str, svc: &str, revoked: &BTreeSet<String>, now: u64) -> Result<Admit, Denied> {
        let keys = Keys {
            secret: SECRET,
            revoked,
        };
        authorize(
            &reg(),
            &open(svc, Proto::Tcp, tok),
            "peer",
            &keys,
            &nobody(),
            now,
        )
    }

    // r[verify mesh.admit.keycard]
    #[test]
    fn a_net_keycard_on_the_page_opens_the_service() {
        let tok =
            keycard::mint(SECRET, &grant("k1", "", "page:ops/db", "net", NOW + 60_000)).unwrap();
        let a = check(&tok, "postgres", &BTreeSet::new(), NOW).unwrap();
        assert_eq!(
            a.basis,
            Basis::Keycard {
                ids: vec!["k1".into()]
            }
        );
        assert_eq!(a.until_ms, Some(NOW + 60_000));
        assert_eq!(a.service.target, "127.0.0.1:5432".parse().unwrap());
        // A shelf scope covers its pages; `all` covers everything.
        let shelf = keycard::mint(SECRET, &grant("k2", "", "shelf:ops", "net", 0)).unwrap();
        assert_eq!(
            check(&shelf, "postgres", &BTreeSet::new(), NOW)
                .unwrap()
                .until_ms,
            None
        );
        let all = keycard::mint(SECRET, &grant("k3", "", "all", "net", 0)).unwrap();
        assert!(check(&all, "postgres", &BTreeSet::new(), NOW).is_ok());
    }

    // r[verify mesh.admit.keycard]
    #[test]
    fn a_keycard_without_net_opens_no_socket() {
        let pure = keycard::mint(SECRET, &grant("k1", "", "all", "", 0)).unwrap();
        assert_eq!(
            check(&pure, "postgres", &BTreeSet::new(), NOW),
            Err(Denied::NoNetEffect)
        );
        // A child that drops +net is a valid narrowing, and closes the mesh.
        let root = keycard::mint(SECRET, &grant("k1", "", "all", "net", 0)).unwrap();
        let child = keycard::shrink(&root, &grant("k2", "k1", "page:ops/db", "", 0)).unwrap();
        assert_eq!(
            check(&child, "postgres", &BTreeSet::new(), NOW),
            Err(Denied::NoNetEffect)
        );
    }

    // r[verify mesh.admit.keycard]
    // r[verify mesh.admit.deadline]
    #[test]
    fn scope_attenuation_expiry_and_revocation_hold() {
        let root = keycard::mint(
            SECRET,
            &grant("k1", "", "shelf:ops", "net", NOW + 3_600_000),
        )
        .unwrap();
        // Narrowed to one page: that page opens, the other does not.
        let child = keycard::shrink(
            &root,
            &grant("k2", "k1", "page:ops/db", "net", NOW + 60_000),
        )
        .unwrap();
        let a = check(&child, "postgres", &BTreeSet::new(), NOW).unwrap();
        assert_eq!(
            a.until_ms,
            Some(NOW + 60_000),
            "the shortest expiry in the chain wins"
        );
        let keys = Keys {
            secret: SECRET,
            revoked: &BTreeSet::new(),
        };
        let dns = authorize(
            &reg(),
            &open("dns", Proto::Udp, &child),
            "peer",
            &keys,
            &nobody(),
            NOW,
        );
        assert_eq!(
            dns,
            Err(Denied::OutOfScope {
                page: "ops/dns".into()
            })
        );
        // A hand-appended wider block fails verification.
        let k = keycard::parse(&child).unwrap();
        let wider =
            keycard::append_unchecked(&k, &grant("k3", "k2", "all", "net", NOW + 60_000)).unwrap();
        assert!(matches!(
            check(&wider, "postgres", &BTreeSet::new(), NOW),
            Err(Denied::BadKeycard(_))
        ));
        // Expired.
        assert!(matches!(
            check(&child, "postgres", &BTreeSet::new(), NOW + 60_000),
            Err(Denied::BadKeycard(_))
        ));
        // Revoking the parent revokes the child.
        let revoked: BTreeSet<String> = ["k1".to_string()].into();
        assert!(matches!(
            check(&child, "postgres", &revoked, NOW),
            Err(Denied::BadKeycard(_))
        ));
        // Another account's keycard.
        let foreign = keycard::mint("someone-else", &grant("k9", "", "all", "net", 0)).unwrap();
        assert!(matches!(
            check(&foreign, "postgres", &BTreeSet::new(), NOW),
            Err(Denied::BadKeycard(_))
        ));
    }

    // r[verify mesh.admit.keycard]
    #[test]
    fn a_guarded_keycard_is_refused() {
        let mut g = grant("k1", "", "all", "net", 0);
        g.guard = "fn guard(req: Req) -> bool { true }".into();
        let tok = keycard::mint(SECRET, &g).unwrap();
        assert_eq!(
            check(&tok, "postgres", &BTreeSet::new(), NOW),
            Err(Denied::Guarded)
        );
    }

    // r[verify mesh.admit.service]
    #[test]
    fn unknown_services_and_wrong_protocols_are_refused() {
        let tok = keycard::mint(SECRET, &grant("k1", "", "all", "net", 0)).unwrap();
        let e = check(&tok, "redis", &BTreeSet::new(), NOW).unwrap_err();
        assert_eq!(e, Denied::UnknownService("redis".into()));
        assert_eq!(e.status(), Status::UnknownService);
        let keys = Keys {
            secret: SECRET,
            revoked: &BTreeSet::new(),
        };
        let udp = authorize(
            &reg(),
            &open("postgres", Proto::Udp, &tok),
            "peer",
            &keys,
            &nobody(),
            NOW,
        );
        assert_eq!(
            udp,
            Err(Denied::WrongProto {
                service: "postgres".into(),
                has: Proto::Tcp
            })
        );
    }

    // r[verify mesh.admit.circle]
    #[test]
    fn a_circle_member_dials_without_a_keycard() {
        let dir = Table {
            devices: [
                ("ep-maya".to_string(), "maya".to_string()),
                ("ep-sam".to_string(), "sam".to_string()),
            ]
            .into(),
            roles: [(("ops/db".to_string(), "maya".to_string()), Role::Read)].into(),
        };
        let keys = Keys {
            secret: SECRET,
            revoked: &BTreeSet::new(),
        };
        let a = authorize(
            &reg(),
            &open("postgres", Proto::Tcp, ""),
            "ep-maya",
            &keys,
            &dir,
            NOW,
        )
        .unwrap();
        assert_eq!(
            a.basis,
            Basis::Roster {
                person: "maya".into(),
                role: Role::Read
            }
        );
        assert_eq!(a.until_ms, None);
        let not_member = Err(Denied::NotMember {
            page: "ops/db".into(),
        });
        assert_eq!(
            authorize(
                &reg(),
                &open("postgres", Proto::Tcp, ""),
                "ep-sam",
                &keys,
                &dir,
                NOW
            ),
            not_member
        );
        assert_eq!(
            authorize(
                &reg(),
                &open("postgres", Proto::Tcp, ""),
                "ep-unknown",
                &keys,
                &dir,
                NOW
            ),
            not_member
        );
        let keycards_only = authorize(
            &reg(),
            &open("postgres", Proto::Tcp, ""),
            "ep-maya",
            &keys,
            &KeycardsOnly,
            NOW,
        );
        assert_eq!(
            keycards_only, not_member,
            "with no directory, no keycard means no entry"
        );
    }

    /// Real seal rosters, as a keeper holds them: persons, a circle (a
    /// group roster) and a page roster that grants the circle.
    mod seal_rosters {
        use super::*;
        use literate_seal::b64;
        use literate_seal::boxkey::{BoxKey, History};
        use literate_seal::identity::IdentityKey;
        use literate_seal::roster::{
            device_slot, keycard_slot, make_epoch, new_id, wrap_for, Access, Alone, Body, Draft,
            Mode, Principal, Recipient, Signer,
        };

        const HOST: Mode = Mode::Host { now: NOW };
        /// The page key. A fixed value is enough for a test.
        const PAGE_KEY: [u8; 32] = [9; 32];

        struct Person {
            dev: IdentityKey,
            ro: Roster,
        }

        impl Person {
            fn new(name: &str) -> Person {
                let keycard = IdentityKey::generate();
                let dev = IdentityKey::generate();
                let bk = BoxKey::mint(0);
                let to = [
                    Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap(),
                    Recipient::ed(keycard_slot(&keycard.device_id()), &keycard.device_id())
                        .unwrap(),
                ];
                let key = make_epoch(
                    &keycard.device_id(),
                    0,
                    bk.secret(),
                    Some(bk.public()),
                    &to,
                    &History::default(),
                    false,
                )
                .unwrap();
                let body = Body::Person {
                    keycard: keycard.device_id(),
                    device: dev.device_id(),
                    name: name.into(),
                    index: new_id(),
                    key,
                    bot: false,
                    controller: None,
                };
                let op = Draft::genesis(&keycard.device_id(), NOW, body).sign(
                    Signer::Keycard {
                        keycard: keycard.device_id(),
                    },
                    &keycard,
                );
                let ro = Roster::genesis(&op, &Alone, HOST).unwrap();
                Person { dev, ro }
            }

            fn id(&self) -> String {
                self.ro.id.clone()
            }

            fn endpoint(&self) -> String {
                self.dev.device_id()
            }

            fn signer(&self) -> Signer {
                Signer::Device {
                    device: self.dev.device_id(),
                    person: self.id(),
                    as_of: self.ro.seq(),
                }
            }
        }

        fn world(rs: &[&Roster]) -> BTreeMap<String, Roster> {
            rs.iter().map(|r| (r.id.clone(), (*r).clone())).collect()
        }

        /// A group (`page` false) or page roster that `admin` makes, with
        /// each of `members` set at its role.
        fn shared(
            admin: &Person,
            page: bool,
            members: &[(Principal, Role)],
            world: &BTreeMap<String, Roster>,
        ) -> Roster {
            let id = new_id();
            let to = [Recipient::boxed(Principal::Person(admin.id()).slot(), &admin.ro).unwrap()];
            let gk = BoxKey::mint(0);
            let (body, secret) = if page {
                let key =
                    make_epoch(&id, 0, &PAGE_KEY, None, &to, &History::default(), false).unwrap();
                (
                    Body::Page {
                        admin: admin.id(),
                        key,
                    },
                    PAGE_KEY,
                )
            } else {
                let key = make_epoch(
                    &id,
                    0,
                    gk.secret(),
                    Some(gk.public()),
                    &to,
                    &History::default(),
                    false,
                )
                .unwrap();
                (
                    Body::Group {
                        admin: admin.id(),
                        key,
                    },
                    *gk.secret(),
                )
            };
            let op = Draft::genesis(&id, NOW, body).sign(admin.signer(), &admin.dev);
            let mut ro = Roster::genesis(&op, world, HOST).unwrap();
            for (member, role) in members {
                let to = Recipient::member(member, world).unwrap();
                let wrap = wrap_for(&id, 0, &to, &secret).unwrap();
                let op = ro
                    .next(
                        NOW,
                        Body::Set {
                            member: member.clone(),
                            role: Some(*role),
                            wrap: Some(wrap),
                            rotate: None,
                        },
                    )
                    .sign(admin.signer(), &admin.dev);
                ro.append(op, world, HOST).unwrap();
            }
            ro
        }

        /// Alice runs the page `ops/db`. Carol reaches it only through
        /// the circle. Dave is in no roster of the page.
        struct Scene {
            alice: Person,
            carol: Person,
            dave: Person,
            circle: Roster,
            page: Roster,
        }

        fn scene() -> Scene {
            let alice = Person::new("alice");
            let carol = Person::new("carol");
            let dave = Person::new("dave");
            let people = world(&[&alice.ro, &carol.ro, &dave.ro]);
            let circle = shared(
                &alice,
                false,
                &[(Principal::Person(carol.id()), Role::Read)],
                &people,
            );
            let all = world(&[&alice.ro, &carol.ro, &dave.ro, &circle]);
            let page = shared(
                &alice,
                true,
                &[(Principal::Group(circle.id.clone()), Role::Read)],
                &all,
            );
            Scene {
                alice,
                carol,
                dave,
                circle,
                page,
            }
        }

        fn pages(page: &Roster) -> BTreeMap<String, String> {
            [("ops/db".to_string(), page.id.clone())].into()
        }

        /// The chains travel as JSON, page first, the way a keeper's
        /// files list them in no set order.
        fn chains(rs: &[&Roster]) -> Vec<Vec<Op>> {
            rs.iter()
                .map(|r| {
                    let json = serde_json::to_string(r.ops()).unwrap();
                    parse_chain(&json).unwrap()
                })
                .collect()
        }

        fn dial(dir: &RosterDirectory, endpoint: &str) -> Result<Admit, Denied> {
            let revoked = BTreeSet::new();
            let keys = Keys {
                secret: SECRET,
                revoked: &revoked,
            };
            authorize(
                &reg(),
                &open("postgres", Proto::Tcp, ""),
                endpoint,
                &keys,
                dir,
                NOW,
            )
        }

        // r[verify mesh.admit.circle]
        #[test]
        fn a_circle_member_opens_with_no_keycard() {
            let s = scene();
            let (dir, unloaded) = RosterDirectory::replay(
                chains(&[&s.page, &s.circle, &s.alice.ro, &s.carol.ro, &s.dave.ro]),
                pages(&s.page),
            );
            assert!(unloaded.is_empty(), "every chain replays: {unloaded:?}");
            assert_eq!(dir.rosters().len(), 5);
            assert_eq!(dir.page_roster("ops/db"), Some(s.page.id.as_str()));

            assert_eq!(dir.person_of(&s.carol.endpoint()), Some(s.carol.id()));
            let carol = dial(&dir, &s.carol.endpoint()).unwrap();
            assert_eq!(
                carol.basis,
                Basis::Roster {
                    person: s.carol.id(),
                    role: Role::Read,
                }
            );
            assert_eq!(carol.until_ms, None);

            let alice = dial(&dir, &s.alice.endpoint()).unwrap();
            assert_eq!(
                alice.basis,
                Basis::Roster {
                    person: s.alice.id(),
                    role: Role::Admin,
                }
            );

            let not_member = Err(Denied::NotMember {
                page: "ops/db".into(),
            });
            assert_eq!(dial(&dir, &s.dave.endpoint()), not_member);
            assert_eq!(
                dial(&dir, &IdentityKey::generate().device_id()),
                not_member,
                "a device in no person roster"
            );
        }

        #[test]
        fn a_missing_circle_closes_the_page_to_its_members() {
            let s = scene();
            let (dir, unloaded) = RosterDirectory::replay(
                chains(&[&s.page, &s.alice.ro, &s.carol.ro]),
                pages(&s.page),
            );
            assert!(unloaded.is_empty(), "{unloaded:?}");
            assert!(dial(&dir, &s.carol.endpoint()).is_err());
            assert!(dial(&dir, &s.alice.endpoint()).is_ok());
        }

        // r[verify mesh.admit.rosters]
        #[test]
        fn a_chain_that_cannot_replay_is_reported() {
            let s = scene();
            let (dir, unloaded) =
                RosterDirectory::replay(chains(&[&s.circle, &s.carol.ro]), pages(&s.page));
            assert_eq!(unloaded.len(), 1, "the circle needs alice, its admin");
            assert_eq!(unloaded[0].roster, s.circle.id);
            assert_eq!(dir.rosters().len(), 1);
            let (_, unloaded) = RosterDirectory::replay(vec![vec![]], BTreeMap::new());
            assert_eq!(unloaded[0].roster, "");
            assert!(parse_chain("{\"not\": \"a chain\"}").is_err());
        }

        #[test]
        fn a_public_page_does_not_open_its_services() {
            let s = scene();
            let all = world(&[&s.alice.ro, &s.carol.ro, &s.dave.ro, &s.circle]);
            let mut page = s.page.clone();
            let op = page
                .next(
                    NOW,
                    Body::Public {
                        access: Access::Read,
                        open: Some(b64(&PAGE_KEY)),
                        rotate: None,
                    },
                )
                .sign(s.alice.signer(), &s.alice.dev);
            page.append(op, &all, HOST).unwrap();
            assert_eq!(page.role_of(&s.dave.id(), &all), Some(Role::Read));
            let (dir, _) = RosterDirectory::replay(
                chains(&[&page, &s.circle, &s.alice.ro, &s.carol.ro, &s.dave.ro]),
                pages(&page),
            );
            assert_eq!(
                dial(&dir, &s.dave.endpoint()),
                Err(Denied::NotMember {
                    page: "ops/db".into(),
                })
            );
            assert!(dial(&dir, &s.carol.endpoint()).is_ok());
        }
    }
}
