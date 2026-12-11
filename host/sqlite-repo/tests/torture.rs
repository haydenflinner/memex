//! Reusable deterministic torture & load-testing suite for `literate-sqlite-repo`.
//!
//! Invoked directly via `tools/nina torture` (or `cargo test -p literate-sqlite-repo --test torture -- --nocapture`).
//! Emits structured `TORTURE_METRIC { ... }` JSON lines for automated aggregation and timing reports.

use literate_seal::cap::Caveat;
use literate_seal::identity::IdentityKey;
use literate_sqlite_repo::{
    encode_frame, execute_query, mint_sqlite_read, verify_sqlite_read, CallerIdentity,
    MountRegistry, QueryOptions, SqlValue, SqliteRepo, SqliteRepoError, UseTracker, MAX_DATA_FRAME,
};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn emit_metric(scenario: &str, elapsed_ms: u128, details: serde_json::Value) {
    let line = serde_json::json!({
        "suite": "sqlite-repo",
        "scenario": scenario,
        "status": "pass",
        "elapsed_ms": elapsed_ms,
        "metrics": details,
    });
    println!("TORTURE_METRIC {line}");
}

fn seed_torture_db(path: &Path, initial_rows: i64) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE events (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             worker INTEGER NOT NULL,
             payload TEXT NOT NULL
         );
         CREATE TABLE big_blobs (
             id INTEGER PRIMARY KEY,
             data BLOB NOT NULL
         );
         CREATE TABLE secret_vault (
             id INTEGER PRIMARY KEY,
             secret TEXT NOT NULL
         );
         INSERT INTO secret_vault VALUES (1, 'must-never-leak');",
    )
    .unwrap();
    let mut stmt = conn
        .prepare("INSERT INTO events (worker, payload) VALUES (?1, ?2)")
        .unwrap();
    for i in 0..initial_rows {
        stmt.execute((0i64, format!("seed-{i}"))).unwrap();
    }
    let big = vec![0xABu8; 256 * 1024]; // 256 KiB blob -> > 340 KiB base64 JSON
    conn.execute("INSERT INTO big_blobs VALUES (1, ?1)", [&big])
        .unwrap();
}

#[test]
fn torture_wal_writers_plus_blob_allocation_and_runaway_queries() {
    let started = Instant::now();
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("wal-torture.db");
    seed_torture_db(&db_path, 80);

    let toml = format!(
        r#"
[mounts.events]
path = "{}"
tables = ["events", "big_blobs"]
max_rows = 500
max_bytes = 32768
timeout_ms = 500
"#,
        db_path.display()
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
    let mount = Arc::new(reg.get("events").unwrap().clone());

    let stop = Arc::new(AtomicBool::new(false));
    let writes_committed = Arc::new(AtomicUsize::new(0));

    // Spawn 4 concurrent WAL writers hammering the same SQLite file.
    let mut writers = Vec::new();
    for wid in 1..=4i64 {
        let p = db_path.clone();
        let stop_c = Arc::clone(&stop);
        let cnt = Arc::clone(&writes_committed);
        writers.push(thread::spawn(move || {
            let conn = Connection::open(&p).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 3000;")
                .unwrap();
            let mut seq = 0i64;
            while !stop_c.load(Ordering::Relaxed) && seq < 120 {
                if conn
                    .execute(
                        "INSERT INTO events (worker, payload) VALUES (?1, ?2)",
                        (wid, format!("w{wid}-seq-{seq}")),
                    )
                    .is_ok()
                {
                    cnt.fetch_add(1, Ordering::Relaxed);
                }
                seq += 1;
            }
        }));
    }

    let ok_reads = Arc::new(AtomicUsize::new(0));
    let byte_cap_blocks = Arc::new(AtomicUsize::new(0));
    let alloc_bomb_blocks = Arc::new(AtomicUsize::new(0));
    let auth_denials = Arc::new(AtomicUsize::new(0));
    let timeout_aborts = Arc::new(AtomicUsize::new(0));

    // Spawn 12 concurrent adversarial + legitimate readers while WAL writers run.
    let mut readers = Vec::new();
    for tid in 0..12usize {
        let m = Arc::clone(&mount);
        let ok_c = Arc::clone(&ok_reads);
        let byte_c = Arc::clone(&byte_cap_blocks);
        let bomb_c = Arc::clone(&alloc_bomb_blocks);
        let auth_c = Arc::clone(&auth_denials);
        let to_c = Arc::clone(&timeout_aborts);
        readers.push(thread::spawn(move || {
            for iter in 0..15 {
                match (tid + iter) % 5 {
                    0 => {
                        let res = execute_query(
                            &m,
                            "SELECT count(*) FROM events",
                            &[],
                            &QueryOptions::default(),
                        )
                        .expect("legitimate WAL read must succeed");
                        assert!(matches!(res.rows[0][0], SqlValue::Integer(n) if n >= 80));
                        ok_c.fetch_add(1, Ordering::Relaxed);
                    }
                    1 => {
                        // Huge 256 KiB blob exceeds 32 KiB max_bytes budget BEFORE copying.
                        let err = execute_query(
                            &m,
                            "SELECT id, data FROM big_blobs",
                            &[],
                            &QueryOptions::default(),
                        )
                        .expect_err("256 KiB blob must exceed 32 KiB byte cap");
                        assert!(matches!(err, SqliteRepoError::ByteBudgetExceeded(_)));
                        byte_c.fetch_add(1, Ordering::Relaxed);
                    }
                    2 => {
                        // Exponential replace() allocation bomb (100 KiB > 32 KiB SQLITE_LIMIT_LENGTH) stopped inside SQLite.
                        let err = execute_query(
                            &m,
                            "SELECT replace(replace(replace(replace('aaaaaaaaaa', 'a', 'bbbbbbbbbb'), 'b', 'cccccccccc'), 'c', 'dddddddddd'), 'd', 'eeeeeeeeee')",
                            &[],
                            &QueryOptions::default(),
                        )
                        .expect_err("replace allocation bomb must fail");
                        assert!(matches!(err, SqliteRepoError::ByteBudgetExceeded(_)));
                        bomb_c.fetch_add(1, Ordering::Relaxed);
                    }
                    3 => {
                        // Disallowed zeroblob / unlisted table denied by authorizer.
                        let sql = if iter % 2 == 0 {
                            "SELECT zeroblob(50000000)"
                        } else {
                            "SELECT secret FROM secret_vault"
                        };
                        let err = execute_query(&m, sql, &[], &QueryOptions::default())
                            .expect_err("unsafe SQL must be authorizer-denied");
                        assert!(matches!(err, SqliteRepoError::AuthorizerDenied(_)));
                        auth_c.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {
                        // Runaway 4-way Cartesian product preempted by 20ms progress deadline.
                        let err = execute_query(
                            &m,
                            "SELECT count(*) FROM events a, events b, events c, events d",
                            &[],
                            &QueryOptions {
                                timeout_ms: Some(20),
                                ..QueryOptions::default()
                            },
                        )
                        .expect_err("runaway cross-join must time out");
                        assert!(matches!(err, SqliteRepoError::Timeout(_)));
                        to_c.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }));
    }

    for r in readers {
        r.join().unwrap();
    }
    stop.store(true, Ordering::Relaxed);
    for w in writers {
        w.join().unwrap();
    }

    // Verify bounded wire frame encoder rejects oversized frames incrementally.
    let huge = "Z".repeat(MAX_DATA_FRAME + 4096);
    assert!(matches!(
        encode_frame(&huge),
        Err(SqliteRepoError::ByteBudgetExceeded(_))
    ));

    let committed = writes_committed.load(Ordering::Relaxed);
    let final_res = execute_query(&mount, "SELECT count(*) FROM events", &[], &QueryOptions::default()).unwrap();
    let total_rows = final_res.rows[0][0].as_i64().unwrap();
    assert_eq!(total_rows, 80 + committed as i64);

    emit_metric(
        "wal_writers_blob_alloc_and_runaway_queries",
        started.elapsed().as_millis(),
        serde_json::json!({
            "wal_writes_committed": committed,
            "ok_reads": ok_reads.load(Ordering::Relaxed),
            "byte_cap_blocks": byte_cap_blocks.load(Ordering::Relaxed),
            "alloc_bomb_blocks": alloc_bomb_blocks.load(Ordering::Relaxed),
            "auth_denials": auth_denials.load(Ordering::Relaxed),
            "timeout_aborts": timeout_aborts.load(Ordering::Relaxed),
            "final_rows": total_rows,
        }),
    );
}

#[test]
fn torture_capability_restart_persistence_unknown_scope_and_audience_isolation() {
    let started = Instant::now();
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("cap-stress.db");
    seed_torture_db(&db_path, 10);
    let uses_db = dir.path().join("uses-state.sqlite");

    let owner = IdentityKey::from_seed(&[71u8; 32]);
    let owner_laptop = IdentityKey::from_seed(&[72u8; 32]);
    let peer_ok = IdentityKey::from_seed(&[73u8; 32]);
    let peer_evil = IdentityKey::from_seed(&[74u8; 32]);
    let device_id = owner.device_id();

    let toml = format!(
        r#"
[mounts.self-vault]
path = "{}"
tables = ["events"]
audience = "self"

[mounts.peer-feed]
path = "{}"
tables = ["events"]
audience = "peers"
allowed_peers = ["{}"]

[mounts.delegated-feed]
path = "{}"
tables = ["events"]
audience = "delegated"
"#,
        db_path.display(),
        db_path.display(),
        peer_ok.device_id(),
        db_path.display(),
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();

    let mut self_devs = BTreeSet::new();
    self_devs.insert(device_id.clone());
    self_devs.insert(owner_laptop.device_id());

    let mut trusted = self_devs.clone();
    trusted.insert(peer_ok.device_id());

    let now = 1_700_000_050_000u64;
    let bounded_limit = 10u32;
    let bounded_tok = mint_sqlite_read(
        &owner,
        &device_id,
        "self-vault",
        now - 1000,
        Some(now + 60_000),
        Some(bounded_limit),
    )
    .unwrap();
    let bounded_wire = bounded_tok.wire();

    // Unknown-scope attenuated variants MUST be 100% rejected.
    let unknown_variants: Vec<String> = ["table", "row", "column", "purpose", "tenant"]
        .into_iter()
        .map(|dim| {
            bounded_tok
                .attenuate(vec![Caveat::scope([(dim, "restricted")])])
                .unwrap()
                .wire()
        })
        .collect();
    for w in &unknown_variants {
        assert!(matches!(
            verify_sqlite_read(w, &trusted, &device_id, "self-vault", now, None),
            Err(SqliteRepoError::CapabilityDenied(_))
        ));
    }

    // Wave 1..=3 across 3 simulated daemon restarts, each with 8 concurrent threads
    // hammering the SAME 10-use token (plus attenuated descendants).
    let mut total_admitted = 0usize;
    let mut total_denied = 0usize;
    for restart_wave in 0..3 {
        let tracker = Arc::new(UseTracker::open(&uses_db, &device_id).unwrap());
        let admitted_wave = Arc::new(AtomicUsize::new(0));
        let denied_wave = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for t in 0..8 {
            let tr = Arc::clone(&tracker);
            let tr_iss = trusted.clone();
            let dev = device_id.clone();
            let wire = if t % 2 == 0 {
                bounded_wire.clone()
            } else {
                bounded_tok
                    .attenuate(vec![Caveat::exp(now + 30_000 + (restart_wave * 100 + t) as u64)])
                    .unwrap()
                    .wire()
            };
            let adm = Arc::clone(&admitted_wave);
            let den = Arc::clone(&denied_wave);
            handles.push(thread::spawn(move || {
                for _ in 0..6 {
                    match verify_sqlite_read(&wire, &tr_iss, &dev, "self-vault", now, Some(&tr)) {
                        Ok(_) => {
                            adm.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(SqliteRepoError::CapabilityDenied(_)) => {
                            den.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(other) => panic!("unexpected cap error: {other:?}"),
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        total_admitted += admitted_wave.load(Ordering::Relaxed);
        total_denied += denied_wave.load(Ordering::Relaxed);
    }

    // Across 144 concurrent attempts spanning 3 daemon restarts, EXACTLY 10 uses were admitted!
    assert_eq!(total_admitted, bounded_limit as usize);
    assert_eq!(total_denied, 3 * 8 * 6 - bounded_limit as usize);

    // Audience isolation stress across all 3 audience modes & caller identities.
    let repo = SqliteRepo::new(device_id.clone(), reg, trusted).with_self_devices(self_devs);
    let self_cap = mint_sqlite_read(&owner, &device_id, "self-vault", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    let peer_cap = mint_sqlite_read(&owner, &device_id, "peer-feed", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    let del_cap = mint_sqlite_read(&owner, &device_id, "delegated-feed", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();

    let mut audience_denials = 0usize;
    for _ in 0..25 {
        assert!(repo.query_as(&CallerIdentity::LocalSelf, "self-vault", "SELECT count(*) FROM events", &[], &self_cap, &QueryOptions::default(), now).is_ok());
        assert!(repo.query_as(&CallerIdentity::RemotePeer(owner_laptop.device_id()), "self-vault", "SELECT count(*) FROM events", &[], &self_cap, &QueryOptions::default(), now).is_ok());
        assert!(repo.query_as(&CallerIdentity::RemotePeer(peer_ok.device_id()), "self-vault", "SELECT count(*) FROM events", &[], &self_cap, &QueryOptions::default(), now).is_err());
        audience_denials += 1;
        assert!(repo.query_as(&CallerIdentity::RemotePeer(peer_evil.device_id()), "self-vault", "SELECT count(*) FROM events", &[], &self_cap, &QueryOptions::default(), now).is_err());
        audience_denials += 1;
        assert!(repo.query_as(&CallerIdentity::RemotePeer(peer_ok.device_id()), "peer-feed", "SELECT count(*) FROM events", &[], &peer_cap, &QueryOptions::default(), now).is_ok());
        assert!(repo.query_as(&CallerIdentity::RemotePeer(peer_evil.device_id()), "peer-feed", "SELECT count(*) FROM events", &[], &peer_cap, &QueryOptions::default(), now).is_err());
        audience_denials += 1;
        assert!(repo.query_as(&CallerIdentity::RemotePeer(peer_evil.device_id()), "delegated-feed", "SELECT count(*) FROM events", &[], &del_cap, &QueryOptions::default(), now).is_ok());
    }

    emit_metric(
        "capability_restart_persistence_unknown_scope_and_audience",
        started.elapsed().as_millis(),
        serde_json::json!({
            "restart_waves": 3,
            "total_attempts": 144,
            "admitted_exact": total_admitted,
            "exhausted_denials": total_denied,
            "unknown_scope_variants_blocked": unknown_variants.len(),
            "audience_denials": audience_denials,
        }),
    );
}

#[test]
fn torture_glob_symlink_escape_and_massive_directory_enumeration() {
    let started = Instant::now();
    let dir = TempDir::new().unwrap();
    let root_dir = dir.path().join("sandbox");
    let outside_dir = dir.path().join("outside-secret");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    // Place legitimate DBs inside root and a sensitive DB outside root.
    seed_torture_db(&root_dir.join("ok1.db"), 2);
    seed_torture_db(&root_dir.join("ok2.db"), 2);
    seed_torture_db(&outside_dir.join("outside.db"), 99);

    #[cfg(unix)]
    {
        for i in 0..10 {
            std::os::unix::fs::symlink(
                outside_dir.join("outside.db"),
                root_dir.join(format!("escape_{i}.db")),
            )
            .unwrap();
        }
        std::os::unix::fs::symlink(&outside_dir, root_dir.join("escape_dir")).unwrap();
    }

    let confined_toml = format!(
        r#"
[mounts.confined]
root = "{}"
glob = ["{}"]
tables = ["events"]
max_files = 16
timeout_ms = 2000
"#,
        root_dir.display(),
        root_dir.join("**/*.db").display()
    );
    let reg = MountRegistry::from_toml_str(&confined_toml, None).unwrap();
    let mount = reg.get("confined").unwrap();
    let resolved = mount.resolve_files().unwrap();
    assert_eq!(resolved.len(), 2, "must match only real in-root DBs, zero symlinks");
    let res = execute_query(mount, "SELECT count(*) FROM events", &[], &QueryOptions::default()).unwrap();
    assert_eq!(res.files_scanned, 2);

    // Massive directory flood: 5,000 decoy files must hit the entry-scan budget fast
    // rather than scanning unbounded filesystem trees.
    let flood_dir = dir.path().join("flood");
    std::fs::create_dir_all(&flood_dir).unwrap();
    for i in 0..5_000 {
        std::fs::write(flood_dir.join(format!("decoy_{i:05}.txt")), b"").unwrap();
    }
    let flood_toml = format!(
        r#"
[mounts.flood]
root = "{}"
glob = ["{}"]
tables = ["events"]
max_files = 8
timeout_ms = 2000
"#,
        flood_dir.display(),
        flood_dir.join("*.db").display()
    );
    let flood_reg = MountRegistry::from_toml_str(&flood_toml, None).unwrap();
    let flood_mount = flood_reg.get("flood").unwrap();

    let scan_t0 = Instant::now();
    let flood_err = execute_query(
        flood_mount,
        "SELECT count(*) FROM events",
        &[],
        &QueryOptions::default(),
    )
    .expect_err("5,000-entry flood must trip glob entry scan budget");
    let scan_ms = scan_t0.elapsed().as_millis();
    assert!(matches!(flood_err, SqliteRepoError::ByteBudgetExceeded(_)));

    // Already-expired deadline trips Timeout immediately before scanning.
    let timeout_err = flood_mount
        .resolve_files_with_budget(8, Instant::now() - Duration::from_millis(1))
        .expect_err("expired deadline must return Timeout");
    assert!(matches!(timeout_err, SqliteRepoError::Timeout(_)));

    emit_metric(
        "glob_symlink_escape_and_massive_dir_budget",
        started.elapsed().as_millis(),
        serde_json::json!({
            "symlinks_ignored": 11,
            "valid_dbs_matched": resolved.len(),
            "decoy_files_created": 5000,
            "flood_abort_ms": scan_ms,
        }),
    );
}
