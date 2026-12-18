//! The service registry: rows on a Memex page, never an IP ACL file.
//!
//! A host publishes services in a `data` card named `mesh_services`:
//!
//! ````text
//! ```data
//! mesh_services
//! name,proto,target,page
//! postgres,tcp,127.0.0.1:5432,ops/db
//! dns,udp,127.0.0.1:53,
//! ```
//! ````
//!
//! - `name` is a DNS label: `postgres.laptop.mesh` dials it.
//! - `target` is where the host sends the flow. The dialer never picks
//!   it, so the mesh is not an open proxy.
//! - `page` is the page that governs the service. A keycard must cover
//!   it, or the dialer's person must be on its roster (directly or by a
//!   circle). An empty cell means the registry page itself.
//!
//! A dialer keeps its peers on a page too, in a `mesh_peers` card with
//! the columns `name,ticket`.
//!
//! A host that checks circles maps each governing page to its roster in
//! a `mesh_rosters` card with the columns `page,roster`. The roster id is
//! the 64-hex id of the page's roster on the keeper.

use crate::wire::{service_name_ok, Proto};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// One published service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub proto: Proto,
    pub target: SocketAddr,
    /// The `shelf/page` path whose keycards and roster gate the service.
    pub page: String,
}

/// The services one host publishes, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    services: BTreeMap<String, Service>,
}

impl Registry {
    pub fn get(&self, name: &str) -> Option<&Service> {
        self.services.get(name)
    }

    pub fn len(&self) -> usize {
        self.services.len()
    }

    pub fn is_empty(&self) -> bool {
        self.services.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.services.keys().map(String::as_str)
    }

    /// Add one service. Refuses a second service with the same name.
    pub fn insert(&mut self, s: Service) -> Result<(), RegistryError> {
        if self.services.contains_key(&s.name) {
            return Err(RegistryError(format!("service {} is listed twice", s.name)));
        }
        self.services.insert(s.name.clone(), s);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryError(pub String);

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegistryError {}

fn bad<T>(msg: impl Into<String>) -> Result<T, RegistryError> {
    Err(RegistryError(msg.into()))
}

/// The body lines of the `data` card named `table`: the CSV header and
/// its rows, without the fences. `None` when the page has no such card.
pub fn data_card<'a>(page: &'a str, table: &str) -> Option<Vec<&'a str>> {
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        if line.trim_end() != "```data" {
            continue;
        }
        let name = lines.by_ref().map(str::trim).find(|l| !l.is_empty());
        let body: Vec<&str> = lines
            .by_ref()
            .take_while(|l| !l.trim_start().starts_with("```"))
            .collect();
        if name == Some(table) {
            return Some(body);
        }
    }
    None
}

struct Table<'a> {
    cols: Vec<&'a str>,
    rows: Vec<(usize, Vec<&'a str>)>,
}

fn table<'a>(body: &[&'a str], card: &str) -> Result<Table<'a>, RegistryError> {
    let mut lines = body
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let Some((_, &header)) = lines.next() else {
        return bad(format!("the {card} card has no header line"));
    };
    if header.contains('"') {
        return bad(format!("the {card} card may not quote its cells"));
    }
    let cols: Vec<&str> = header.split(',').map(str::trim).collect();
    let mut rows = Vec::new();
    for (i, &line) in lines {
        if line.contains('"') {
            return bad(format!("{card} row {i}: cells may not be quoted"));
        }
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        if cells.len() != cols.len() {
            return bad(format!(
                "{card} row {i} has {} cells, the header has {}",
                cells.len(),
                cols.len()
            ));
        }
        rows.push((i, cells));
    }
    Ok(Table { cols, rows })
}

impl<'a> Table<'a> {
    fn col(&self, name: &str) -> Option<usize> {
        self.cols.iter().position(|c| *c == name)
    }

    fn need(&self, name: &str, card: &str) -> Result<usize, RegistryError> {
        self.col(name)
            .ok_or_else(|| RegistryError(format!("the {card} card needs a {name} column")))
    }
}

/// A `shelf/page` path, in the shape a keycard `page:` scope names.
pub fn page_path_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && p.contains('/')
        && !p.starts_with('/')
        && !p.ends_with('/')
        && !p.contains([';', '=', ',', ' ', '\t', '\n', '*', ':'])
}

/// Parse a service target. `localhost:N` is `127.0.0.1:N`. A hostname
/// is refused: the host resolves nothing on a dialer's behalf. Port 0
/// and the unspecified address are refused.
pub fn parse_target(s: &str) -> Result<SocketAddr, RegistryError> {
    let addr = match s.strip_prefix("localhost:") {
        Some(port) => {
            let port: u16 = port
                .parse()
                .map_err(|_| RegistryError(format!("bad port in target {s:?}")))?;
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
        }
        None => s
            .parse::<SocketAddr>()
            .map_err(|_| RegistryError(format!("target {s:?} is not ip:port or localhost:port")))?,
    };
    if addr.port() == 0 {
        return bad(format!("target {s:?} has port 0"));
    }
    if addr.ip().is_unspecified() {
        return bad(format!("target {s:?} is the unspecified address"));
    }
    Ok(addr)
}

/// Read the `mesh_services` card of the registry page at `home`.
// r[impl mesh.registry.page]
pub fn parse_services(page: &str, home: &str) -> Result<Registry, RegistryError> {
    if !page_path_ok(home) {
        return bad(format!("registry page path {home:?} is not shelf/page"));
    }
    let Some(body) = data_card(page, "mesh_services") else {
        return bad("the page has no mesh_services data card");
    };
    let card = "mesh_services";
    let t = table(&body, card)?;
    let (ni, pi, ti) = (
        t.need("name", card)?,
        t.need("proto", card)?,
        t.need("target", card)?,
    );
    let gi = t.col("page");
    let mut reg = Registry::default();
    for (i, cells) in &t.rows {
        let name = cells[ni];
        if !service_name_ok(name) {
            return bad(format!("row {i}: service name {name:?} is not a DNS label"));
        }
        let proto = Proto::parse(cells[pi]).ok_or_else(|| {
            RegistryError(format!("row {i}: proto {:?} is not tcp or udp", cells[pi]))
        })?;
        let target = parse_target(cells[ti]).map_err(|e| RegistryError(format!("row {i}: {e}")))?;
        let page = match gi.map(|g| cells[g]).filter(|p| !p.is_empty()) {
            Some(p) if page_path_ok(p) => p.to_string(),
            Some(p) => return bad(format!("row {i}: page {p:?} is not shelf/page")),
            None => home.to_string(),
        };
        reg.insert(Service {
            name: name.to_string(),
            proto,
            target,
            page,
        })?;
    }
    Ok(reg)
}

/// Read the `mesh_peers` card: peer names to tickets.
pub fn parse_peers(page: &str) -> Result<BTreeMap<String, String>, RegistryError> {
    let card = "mesh_peers";
    let Some(body) = data_card(page, card) else {
        return bad("the page has no mesh_peers data card");
    };
    let t = table(&body, card)?;
    let (ni, ki) = (t.need("name", card)?, t.need("ticket", card)?);
    let mut out = BTreeMap::new();
    for (i, cells) in &t.rows {
        let name = cells[ni];
        if !service_name_ok(name) {
            return bad(format!("row {i}: peer name {name:?} is not a DNS label"));
        }
        if cells[ki].is_empty() {
            return bad(format!("row {i}: peer {name} has no ticket"));
        }
        if out
            .insert(name.to_string(), cells[ki].to_string())
            .is_some()
        {
            return bad(format!("peer {name} is listed twice"));
        }
    }
    Ok(out)
}

/// Read the optional `mesh_revoked` card: keycard ids the host refuses
/// whatever their chain says. No card means none.
pub fn parse_revoked(page: &str) -> Result<std::collections::BTreeSet<String>, RegistryError> {
    let card = "mesh_revoked";
    let Some(body) = data_card(page, card) else {
        return Ok(Default::default());
    };
    let t = table(&body, card)?;
    let ii = t.need("id", card)?;
    Ok(t.rows
        .iter()
        .map(|(_, cells)| cells[ii].to_string())
        .filter(|id| !id.is_empty())
        .collect())
}

/// Read the optional `mesh_rosters` card: page paths to the ids of
/// their rosters. No card means no page has a roster here, so only
/// keycards open services.
// r[impl mesh.admit.rosters]
pub fn parse_rosters(page: &str) -> Result<BTreeMap<String, String>, RegistryError> {
    let card = "mesh_rosters";
    let Some(body) = data_card(page, card) else {
        return Ok(BTreeMap::new());
    };
    let t = table(&body, card)?;
    let (pi, ri) = (t.need("page", card)?, t.need("roster", card)?);
    let mut out = BTreeMap::new();
    for (i, cells) in &t.rows {
        let (path, roster) = (cells[pi], cells[ri]);
        if !page_path_ok(path) {
            return bad(format!("row {i}: {path:?} is not a page path"));
        }
        if !roster_id_ok(roster) {
            return bad(format!("row {i}: roster {roster:?} is not a 64-hex id"));
        }
        if out.insert(path.to_string(), roster.to_string()).is_some() {
            return bad(format!("page {path} is listed twice"));
        }
    }
    Ok(out)
}

/// A roster id: 64 lowercase hex digits.
pub fn roster_id_ok(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "= Services on this laptop

Prose about the services.

```data
other
a,b
1,2
```

```data
mesh_services
name,proto,target,page,note
postgres,tcp,127.0.0.1:5432,ops/db,the main database
dns,udp,localhost:53,,resolver
printer,tcp,[::1]:631,ops/print,
```

```data
mesh_peers
name,ticket
laptop,AAAA
```
";

    // r[verify mesh.registry.page]
    #[test]
    fn services_come_from_the_page_card() {
        let reg = parse_services(PAGE, "home/services").unwrap();
        assert_eq!(reg.len(), 3);
        let pg = reg.get("postgres").unwrap();
        assert_eq!(pg.proto, Proto::Tcp);
        assert_eq!(pg.target, "127.0.0.1:5432".parse().unwrap());
        assert_eq!(pg.page, "ops/db");
        let dns = reg.get("dns").unwrap();
        assert_eq!(dns.proto, Proto::Udp);
        assert_eq!(dns.target, "127.0.0.1:53".parse().unwrap());
        assert_eq!(
            dns.page, "home/services",
            "an empty page cell means the registry page"
        );
        assert_eq!(
            reg.get("printer").unwrap().target,
            "[::1]:631".parse().unwrap()
        );
        assert_eq!(
            reg.names().collect::<Vec<_>>(),
            ["dns", "postgres", "printer"]
        );
        assert_eq!(
            parse_peers(PAGE).unwrap().get("laptop").map(String::as_str),
            Some("AAAA")
        );
    }

    fn card(rows: &str) -> String {
        format!("```data\nmesh_services\nname,proto,target\n{rows}\n```\n")
    }

    // r[verify mesh.registry.page]
    #[test]
    fn bad_rows_are_refused_with_a_reason() {
        let cases = [
            ("db,tcp,example.com:5432", "not ip:port"),
            ("db,tcp,0.0.0.0:5432", "unspecified"),
            ("db,tcp,127.0.0.1:0", "port 0"),
            ("db,sctp,127.0.0.1:1", "not tcp or udp"),
            ("Db,tcp,127.0.0.1:1", "DNS label"),
            ("db,tcp,127.0.0.1:1\ndb,udp,127.0.0.1:2", "twice"),
            ("db,tcp", "cells"),
            ("\"db\",tcp,127.0.0.1:1", "quoted"),
        ];
        for (rows, why) in cases {
            let e = parse_services(&card(rows), "a/b").unwrap_err();
            assert!(e.0.contains(why), "{rows:?}: {e}");
        }
        assert!(parse_services("no card here", "a/b").is_err());
        assert!(parse_services(&card("db,tcp,127.0.0.1:1"), "nopath").is_err());
        let no_target = "```data\nmesh_services\nname,proto\ndb,tcp\n```\n";
        assert!(parse_services(no_target, "a/b")
            .unwrap_err()
            .0
            .contains("target column"));
    }

    #[test]
    fn page_paths_match_the_keycard_page_scope() {
        assert!(page_path_ok("ops/db"));
        assert!(page_path_ok("cs101/week-1/notes"));
        for bad in ["", "ops", "/ops/db", "ops/", "ops/*", "sqlite:x/y", "a b/c"] {
            assert!(!page_path_ok(bad), "{bad}");
        }
    }

    // r[verify mesh.registry.page]
    #[test]
    fn revocations_come_from_the_page_too() {
        assert!(parse_revoked(PAGE).unwrap().is_empty());
        let page = format!("{PAGE}\n```data\nmesh_revoked\nid,why\nk1,lost laptop\nk7,\n```\n");
        let ids = parse_revoked(&page).unwrap();
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["k1", "k7"]);
    }

    #[test]
    fn an_empty_registry_is_allowed() {
        let reg =
            parse_services("```data\nmesh_services\nname,proto,target\n```\n", "a/b").unwrap();
        assert!(reg.is_empty());
    }

    // r[verify mesh.admit.rosters]
    #[test]
    fn rosters_map_pages_to_roster_ids() {
        let id = "ab".repeat(32);
        let page = format!("```data\nmesh_rosters\npage,roster\nops/db,{id}\n```\n");
        let got = parse_rosters(&page).unwrap();
        assert_eq!(got.get("ops/db"), Some(&id));
        assert!(parse_rosters("no cards").unwrap().is_empty());
        for (row, why) in [
            (format!("opsdb,{id}"), "a path with no shelf"),
            ("ops/db,abc".to_string(), "a short id"),
            (format!("ops/db,{}", "AB".repeat(32)), "an upper-case id"),
            (format!("ops/db,{id}\nops/db,{id}"), "a repeated page"),
        ] {
            let page = format!("```data\nmesh_rosters\npage,roster\n{row}\n```\n");
            assert!(parse_rosters(&page).is_err(), "{why}");
        }
    }
}
