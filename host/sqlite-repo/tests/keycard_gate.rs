//! Keycard gate end to end: a keycard minted with `literate_seal::keycard`
//! narrows a mounted SQLite file, and SQLite's own authorizer refuses
//! what the keycard does not open.

use literate_seal::keycard::{self, Grant};
use literate_sqlite_repo::{MountRegistry, QueryOptions, SqliteRepo, SqliteRepoError};
use rusqlite::Connection;
use std::collections::BTreeSet;
use tempfile::TempDir;

const SECRET: &str = "keycard-gate-test-secret";
const NOW: u64 = 1_765_400_000_000;

fn setup() -> (TempDir, SqliteRepo) {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("analytics.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer INTEGER, total REAL);
         CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE payroll (id INTEGER PRIMARY KEY, name TEXT, salary REAL);
         INSERT INTO orders VALUES (1, 1, 9.5), (2, 2, 20.0);
         INSERT INTO customers VALUES (1, 'Ada'), (2, 'Lin');
         INSERT INTO payroll VALUES (1, 'Ada', 100000.0);",
    )
    .unwrap();
    drop(conn);
    let toml = format!(
        "[mounts.analytics]\npath = \"{}\"\ntables = [\"orders\", \"customers\", \"payroll\"]\naudience = \"self\"\n",
        db.display()
    );
    let registry = MountRegistry::from_toml_str(&toml, None).unwrap();
    (dir, SqliteRepo::new("device-a", registry, BTreeSet::new()))
}

fn grant(id: &str, parent: &str, scope: &str, powers: &str, delegate: bool) -> Grant {
    Grant {
        id: id.into(),
        parent: parent.into(),
        label: "agent".into(),
        scope: scope.into(),
        powers: powers.into(),
        delegate,
        ttl: "24h".into(),
        exp: NOW + 86_400_000,
        fx: String::new(),
        budget: 0,
        guard: String::new(),
        iat: NOW,
    }
}

fn q(repo: &SqliteRepo, token: &str, sql: &str) -> Result<usize, SqliteRepoError> {
    q_rev(repo, token, sql, &BTreeSet::new())
}

fn q_rev(repo: &SqliteRepo, token: &str, sql: &str, revoked: &BTreeSet<String>) -> Result<usize, SqliteRepoError> {
    repo.query_keycard("analytics", sql, &[], token, SECRET, revoked, &QueryOptions::default(), NOW)
        .map(|r| r.rows.len())
}

fn authorizer_denied(r: Result<usize, SqliteRepoError>) -> bool {
    matches!(r, Err(SqliteRepoError::AuthorizerDenied(_)))
}

#[test]
fn allowed_tables_read_and_forbidden_ones_fail_inside_sqlite() {
    let (_d, repo) = setup();
    let t = keycard::mint(SECRET, &grant("k_two", "", "sqlite:analytics:orders,customers", "read", true)).unwrap();
    assert_eq!(q(&repo, &t, "SELECT * FROM orders").unwrap(), 2);
    assert_eq!(
        q(&repo, &t, "SELECT o.id, c.name FROM orders o JOIN customers c ON c.id = o.customer").unwrap(),
        2
    );
    // payroll is allowed by the mount but not by the keycard: the
    // authorizer denies it, not a string check in Rust.
    assert!(authorizer_denied(q(&repo, &t, "SELECT * FROM payroll")));
    assert!(authorizer_denied(q(&repo, &t, "SELECT o.id FROM orders o JOIN payroll p ON p.id = o.id")));
    assert!(authorizer_denied(q(&repo, &t, "SELECT (SELECT salary FROM payroll LIMIT 1)")));
    // writes and schema changes fail in SQLite too
    assert!(authorizer_denied(q(&repo, &t, "INSERT INTO orders VALUES (3, 1, 1.0)")));
    assert!(authorizer_denied(q(&repo, &t, "DROP TABLE orders")));
    assert!(authorizer_denied(q(&repo, &t, "DELETE FROM customers")));
}

#[test]
fn a_shrunk_child_reads_less() {
    let (_d, repo) = setup();
    let t = keycard::mint(SECRET, &grant("k_two", "", "sqlite:analytics:orders,customers", "read", true)).unwrap();
    let child = keycard::shrink(&t, &grant("k_one", "k_two", "sqlite:analytics:orders", "read", false)).unwrap();
    assert_eq!(q(&repo, &child, "SELECT * FROM orders").unwrap(), 2);
    assert!(authorizer_denied(q(&repo, &child, "SELECT * FROM customers")));
    // widening the table list is refused before anything is signed
    assert!(keycard::shrink(&t, &grant("k_w", "k_two", "sqlite:analytics:orders,payroll", "read", false)).is_err());
}

#[test]
fn an_all_keycard_gets_the_mount_allowlist() {
    let (_d, repo) = setup();
    let t = keycard::mint(SECRET, &grant("k_all", "", "all", "read,append,edit", true)).unwrap();
    assert_eq!(q(&repo, &t, "SELECT * FROM payroll").unwrap(), 1);
    assert!(authorizer_denied(q(&repo, &t, "DROP TABLE payroll")));
}

#[test]
fn wrong_scope_revoked_forged_and_guarded_keycards_are_refused() {
    let (_d, repo) = setup();
    let denied = |r: Result<usize, SqliteRepoError>| matches!(r, Err(SqliteRepoError::CapabilityDenied(_)));
    let page = keycard::mint(SECRET, &grant("k_page", "", "page:work/plan", "read", false)).unwrap();
    assert!(denied(q(&repo, &page, "SELECT * FROM orders")));
    let other_db = keycard::mint(SECRET, &grant("k_db", "", "sqlite:other:orders", "read", false)).unwrap();
    assert!(denied(q(&repo, &other_db, "SELECT * FROM orders")));
    let t = keycard::mint(SECRET, &grant("k_two", "", "sqlite:analytics:orders", "read", false)).unwrap();
    let revoked: BTreeSet<String> = ["k_two".to_string()].into();
    assert!(denied(q_rev(&repo, &t, "SELECT * FROM orders", &revoked)));
    let forged = keycard::mint("not-the-owner", &grant("k_f", "", "sqlite:analytics:*", "read", false)).unwrap();
    assert!(denied(q(&repo, &forged, "SELECT * FROM orders")));
    let mut g = grant("k_g", "", "sqlite:analytics:orders", "read", false);
    g.guard = "fn guard(req: Req) -> bool { true }".into();
    let guarded = keycard::mint(SECRET, &g).unwrap();
    assert!(denied(q(&repo, &guarded, "SELECT * FROM orders")));
}
