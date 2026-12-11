use literate_seal::cap::{self, Caveat};
use literate_seal::identity::IdentityKey;
use literate_sqlite_repo::{
    decode_frame, decode_wire, decode_wire_json, encode_frame, execute_query, mint_sqlite_read,
    verify_sqlite_read, CallerIdentity, Freshness, MountRegistry, PeerRequest, PeerResponse,
    ProtoError, ProtoValue, QueryOptions, SqlParam, SqlValue, SqliteRepo, SqliteRepoError,
    SqliteTarget, SqliteUri, UseTracker, WireType, DATA_QUERY_ALPN, MAX_DATA_FRAME,
    VIRTUAL_DB_FILE_COL,
};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

fn create_sample_db(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE sessions (
             id INTEGER PRIMARY KEY,
             title TEXT NOT NULL,
             cost REAL NOT NULL,
             note TEXT,
             meta BLOB
         );
         CREATE TABLE secrets (
             id INTEGER PRIMARY KEY,
             token TEXT NOT NULL
         );
         INSERT INTO sessions (id, title, cost, note, meta) VALUES
             (1, 'alpha', 1.25, NULL, X'089601120568656C6C6F'),
             (2, 'beta', 3.50, 'ok', X'0801'),
             (3, 'gamma', 7.75, 'done', NULL);
         INSERT INTO secrets (id, token) VALUES (1, 'super-secret-value');",
    )
    .unwrap();
}

fn registry_for_single(db_path: &Path, max_rows: usize, timeout_ms: u64) -> MountRegistry {
    let toml = format!(
        r#"
[mounts.devin-sessions]
path = "{}"
tables = ["sessions"]
max_rows = {}
timeout_ms = {}
audience = "self"
"#,
        db_path.display(),
        max_rows,
        timeout_ms,
    );
    MountRegistry::from_toml_str(&toml, None).unwrap()
}

#[test]
fn uri_parser_accepts_logical_targets_and_rejects_raw_paths() {
    let u = SqliteUri::parse("sqlite://macbook-m3/devin-sessions").unwrap();
    assert_eq!(u.target, SqliteTarget::Device("macbook-m3".into()));
    assert_eq!(u.mount_id, "devin-sessions");
    assert_eq!(u.to_string(), "sqlite://macbook-m3/devin-sessions");

    let s = SqliteUri::parse("sqlite://@self/orca-sessions").unwrap();
    assert_eq!(s.target, SqliteTarget::SelfDevice);
    assert!(s.targets_local("any-device-id", None));

    let c = SqliteUri::parse("sqlite://circle:my-pcs/devin-sessions").unwrap();
    assert_eq!(c.target, SqliteTarget::Circle("my-pcs".into()));
    assert!(!c.targets_local("any-device-id", None));

    for bad in [
        "http://macbook/devin",
        "sqlite:///etc/passwd",
        "sqlite://~/sessions.db",
        "sqlite://@self/../../etc/passwd",
        "sqlite://@self/.hidden",
        "sqlite://macbook-m3/a/b",
        "sqlite://macbook-m3/devin?mode=rw",
        "sqlite://macbook-m3/devin#frag",
        "sqlite://@other/devin",
        "sqlite://circle:/devin",
        "sqlite://macbook-m3/",
        "sqlite://",
    ] {
        assert!(
            matches!(SqliteUri::parse(bad), Err(SqliteRepoError::InvalidUri(_))),
            "expected URI {bad:?} to be rejected"
        );
    }
}

#[test]
fn mounts_toml_enforces_unix_0600_permissions_and_schema() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("app.db");
    create_sample_db(&db_path);

    let cfg_path = dir.path().join("mounts.toml");
    let toml = format!(
        r#"
[mounts.app]
path = "{}"
tables = ["sessions"]
"#,
        db_path.display()
    );
    std::fs::write(&cfg_path, &toml).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            MountRegistry::load_from_path(&cfg_path),
            Err(SqliteRepoError::UnsafePermissions(_))
        ));

        let link_path = dir.path().join("mounts-link.toml");
        std::os::unix::fs::symlink(&cfg_path, &link_path).unwrap();
        assert!(matches!(
            MountRegistry::load_from_path(&link_path),
            Err(SqliteRepoError::UnsafePermissions(_))
        ));

        std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let reg = MountRegistry::load_from_path(&cfg_path).unwrap();
        assert_eq!(reg.len(), 1);
    }

    // Reject empty table allowlist and conflicting path+glob.
    let bad_empty_tables = format!(
        "[mounts.a]\npath = \"{}\"\ntables = []\n",
        db_path.display()
    );
    assert!(matches!(
        MountRegistry::from_toml_str(&bad_empty_tables, None),
        Err(SqliteRepoError::InvalidConfig(_))
    ));

    let bad_both = format!(
        "[mounts.a]\npath = \"{}\"\nglob = [\"*.db\"]\ntables = [\"sessions\"]\n",
        db_path.display()
    );
    assert!(matches!(
        MountRegistry::from_toml_str(&bad_both, None),
        Err(SqliteRepoError::InvalidConfig(_))
    ));

    // Verify tilde expansion works and MountSummary never leaks raw paths.
    let tilde_toml = r#"
[mounts.tilde-test]
path = "~/app.db"
tables = ["sessions"]
"#;
    let reg = MountRegistry::from_toml_str(tilde_toml, Some(dir.path())).unwrap();
    let summary_json = serde_json::to_string(&reg.summaries()).unwrap();
    assert!(!summary_json.contains(&dir.path().to_string_lossy().to_string()));
    assert_eq!(reg.summaries()[0].matched_files, 1);
}

#[test]
fn wal_mode_concurrent_writer_never_blocks_and_ro_reader_sees_committed_rows() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("wal.db");
    create_sample_db(&db_path);

    let reg = registry_for_single(&db_path, 1000, 5000);
    let mount = reg.get("devin-sessions").unwrap().clone();

    let writer_path = db_path.clone();
    let start_barrier = Arc::new(Barrier::new(2));
    let committed_barrier = Arc::new(Barrier::new(2));
    let done_barrier = Arc::new(Barrier::new(2));

    let sb = start_barrier.clone();
    let cb = committed_barrier.clone();
    let db = done_barrier.clone();

    let writer = thread::spawn(move || {
        let mut wconn = Connection::open(&writer_path).unwrap();
        wconn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 2000;").unwrap();

        // Start a write transaction, insert row 4, hold it open while reader runs.
        {
            let tx = wconn.transaction().unwrap();
            tx.execute(
                "INSERT INTO sessions (id, title, cost, note, meta) VALUES (4, 'wal-live', 9.5, 'committed', NULL)",
                [],
            )
            .unwrap();
            sb.wait(); // Reader queries while write tx is open (must not block or fail!)
            thread::sleep(Duration::from_millis(20));
            tx.commit().unwrap();
        }
        cb.wait(); // Now reader queries again and must see row 4 in the WAL!

        // Start another write transaction and verify the writer is never blocked by RO reader.
        {
            let tx = wconn.transaction().unwrap();
            tx.execute(
                "INSERT INTO sessions (id, title, cost, note, meta) VALUES (5, 'wal-second', 10.0, 'ok', NULL)",
                [],
            )
            .unwrap();
            tx.commit().unwrap();
        }
        db.wait();
    });

    // Wait until writer holds an open uncommitted WAL transaction.
    start_barrier.wait();
    let res_before = execute_query(
        &mount,
        "SELECT count(*) FROM sessions",
        &[],
        &QueryOptions::default(),
    )
    .unwrap();
    assert_eq!(res_before.rows[0][0], SqlValue::Integer(3));

    // Wait until writer commits row 4 to the WAL (without checkpointing).
    committed_barrier.wait();
    let res_after = execute_query(
        &mount,
        "SELECT id, title, cost, note, meta FROM sessions WHERE id = $1",
        &[SqlParam::Int(4)],
        &QueryOptions::default(),
    )
    .unwrap();
    assert_eq!(res_after.rows.len(), 1);
    assert_eq!(res_after.rows[0][0], SqlValue::Integer(4));
    assert_eq!(res_after.rows[0][1], SqlValue::Text("wal-live".into()));
    assert_eq!(res_after.rows[0][2], SqlValue::Real(9.5));

    done_barrier.wait();
    writer.join().unwrap();

    let res_final = execute_query(
        &mount,
        "SELECT count(*) FROM sessions",
        &[],
        &QueryOptions::default(),
    )
    .unwrap();
    assert_eq!(res_final.rows[0][0], SqlValue::Integer(5));
}

#[test]
fn authorizer_hard_denies_all_unsafe_statements_and_unlisted_tables() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("sec.db");
    create_sample_db(&db_path);
    let other_path = dir.path().join("other.db");
    create_sample_db(&other_path);

    let reg = registry_for_single(&db_path, 1000, 5000);
    let mount = reg.get("devin-sessions").unwrap();

    // Positive control: allowed table + pure scalar/aggregate functions + positional params.
    let ok = execute_query(
        mount,
        "SELECT id, upper(title), cost, note, meta FROM sessions WHERE id >= $1 ORDER BY id",
        &[SqlParam::Int(1)],
        &QueryOptions::default(),
    )
    .unwrap();
    assert_eq!(ok.rows.len(), 3);
    assert_eq!(ok.rows[0][1], SqlValue::Text("ALPHA".into()));
    assert_eq!(ok.rows[0][3], SqlValue::Null);
    assert_eq!(
        ok.rows[0][4],
        SqlValue::Blob(vec![0x08, 0x96, 0x01, 0x12, 0x05, b'h', b'e', b'l', b'l', b'o'])
    );

    // Every dangerous operation MUST be hard-denied by the authorizer.
    let attacks = [
        format!("ATTACH DATABASE '{}' AS hacked", other_path.display()),
        "PRAGMA table_info(sessions)".to_string(),
        "PRAGMA journal_mode = DELETE".to_string(),
        "PRAGMA query_only = OFF".to_string(),
        "INSERT INTO sessions (id, title, cost) VALUES (99, 'x', 0.0)".to_string(),
        "UPDATE sessions SET title = 'pwned' WHERE id = 1".to_string(),
        "DELETE FROM sessions WHERE id = 1".to_string(),
        "DROP TABLE sessions".to_string(),
        "CREATE TABLE evil (x INT)".to_string(),
        "SELECT token FROM secrets".to_string(),
        "SELECT name FROM sqlite_master".to_string(),
        "SELECT name FROM sqlite_schema".to_string(),
        "SELECT load_extension('/tmp/evil.so')".to_string(),
        "SELECT id FROM sessions; DROP TABLE sessions".to_string(),
    ];

    for sql in &attacks {
        let err = execute_query(mount, sql, &[], &QueryOptions::default())
            .expect_err(&format!("attack SQL MUST fail: {sql}"));
        assert!(
            matches!(err, SqliteRepoError::AuthorizerDenied(_)),
            "expected AuthorizerDenied for {sql:?}, got {err:?}"
        );
    }

    // Confirm parameterized SQL injection payload stays pure data and never alters syntax.
    let inj = execute_query(
        mount,
        "SELECT id FROM sessions WHERE title = $1",
        &[SqlParam::Text("alpha' OR '1'='1".into())],
        &QueryOptions::default(),
    )
    .unwrap();
    assert!(inj.rows.is_empty());
}

#[test]
fn capability_gate_enforces_right_device_mount_expiry_issuer_and_uses() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("cap.db");
    create_sample_db(&db_path);

    let owner = IdentityKey::from_seed(&[7u8; 32]);
    let rogue = IdentityKey::from_seed(&[9u8; 32]);
    let device_id = owner.device_id();
    let now = 1_700_000_100_000u64;

    let mut trusted = BTreeSet::new();
    trusted.insert(owner.device_id());

    let repo = SqliteRepo::new(
        device_id.clone(),
        registry_for_single(&db_path, 1000, 5000),
        trusted.clone(),
    );

    // Valid sqlite:read capability succeeds.
    let valid_tok = mint_sqlite_read(
        &owner,
        &device_id,
        "devin-sessions",
        1_700_000_000_000,
        Some(now + 60_000),
        None,
    )
    .unwrap();
    let res = repo
        .query(
            "devin-sessions",
            "SELECT count(*) FROM sessions",
            &[],
            &valid_tok.wire(),
            &QueryOptions::default(),
            now,
        )
        .unwrap();
    assert_eq!(res.rows[0][0], SqlValue::Integer(3));

    // Wrong mount fails.
    let wrong_mount = mint_sqlite_read(
        &owner,
        &device_id,
        "other-mount",
        1_700_000_000_000,
        Some(now + 60_000),
        None,
    )
    .unwrap();
    assert!(matches!(
        repo.query(
            "devin-sessions",
            "SELECT 1",
            &[],
            &wrong_mount.wire(),
            &QueryOptions::default(),
            now,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Wrong device fails.
    let wrong_device = mint_sqlite_read(
        &owner,
        "some-other-device",
        "devin-sessions",
        1_700_000_000_000,
        Some(now + 60_000),
        None,
    )
    .unwrap();
    assert!(matches!(
        verify_sqlite_read(
            &wrong_device.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now,
            None,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Expired token fails.
    assert!(matches!(
        verify_sqlite_read(
            &valid_tok.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now + 60_001,
            None,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Missing sqlite:read right fails.
    let wrong_right = cap::mint(
        &owner,
        cap::scope([("device", device_id.as_str()), ("mount", "devin-sessions")]),
        cap::rights(["read"]),
        1_700_000_000_000,
    )
    .unwrap();
    assert!(matches!(
        verify_sqlite_read(
            &wrong_right.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now,
            None,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Unconstrained (wildcard) mount scope fails — must be explicitly bound.
    let wildcard_mount = cap::mint(
        &owner,
        cap::scope([("device", device_id.as_str())]),
        cap::rights(["sqlite:read"]),
        1_700_000_000_000,
    )
    .unwrap();
    assert!(matches!(
        verify_sqlite_read(
            &wildcard_mount.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now,
            None,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Untrusted issuer fails.
    let rogue_tok = mint_sqlite_read(
        &rogue,
        &device_id,
        "devin-sessions",
        1_700_000_000_000,
        Some(now + 60_000),
        None,
    )
    .unwrap();
    assert!(matches!(
        verify_sqlite_read(
            &rogue_tok.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now,
            None,
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Single-use token succeeds once, then fails even if attenuated into a child!
    let tracker = UseTracker::new();
    let one_shot = mint_sqlite_read(
        &owner,
        &device_id,
        "devin-sessions",
        1_700_000_000_000,
        Some(now + 60_000),
        Some(1),
    )
    .unwrap();
    let child = one_shot
        .attenuate(vec![Caveat::exp(now + 30_000)])
        .unwrap();

    assert!(verify_sqlite_read(
        &one_shot.wire(),
        &trusted,
        &device_id,
        "devin-sessions",
        now,
        Some(&tracker),
    )
    .is_ok());
    assert!(matches!(
        verify_sqlite_read(
            &child.wire(),
            &trusted,
            &device_id,
            "devin-sessions",
            now,
            Some(&tracker),
        ),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));
}

#[test]
fn glob_multi_db_mount_unions_files_with_anonymized_db_file_and_row_cap() {
    let dir = TempDir::new().unwrap();
    let conv_dir = dir.path().join("conversations");
    std::fs::create_dir_all(&conv_dir).unwrap();

    for (fname, rows) in [
        ("c1.db", vec![(1, "s1"), (2, "s2")]),
        ("c2.db", vec![(3, "s3"), (4, "s4")]),
        ("c3.db", vec![(5, "s5")]),
    ] {
        let p = conv_dir.join(fname);
        let conn = Connection::open(&p).unwrap();
        conn.execute_batch("CREATE TABLE steps (id INT, label TEXT);")
            .unwrap();
        for (id, label) in rows {
            conn.execute("INSERT INTO steps VALUES (?1, ?2)", (id, label))
                .unwrap();
        }
    }

    let pattern = conv_dir.join("*.db");
    let toml = format!(
        r#"
[mounts.agy-convos]
glob = ["{}"]
tables = ["steps"]
max_rows = 4
timeout_ms = 5000
"#,
        pattern.display()
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
    let mount = reg.get("agy-convos").unwrap();

    let res = execute_query(
        mount,
        "SELECT id, label FROM steps ORDER BY id",
        &[],
        &QueryOptions::default(),
    )
    .unwrap();

    assert_eq!(res.columns, vec![VIRTUAL_DB_FILE_COL, "id", "label"]);
    // 5 rows total across 3 DBs, capped at mount.max_rows = 4.
    assert_eq!(res.rows.len(), 4);
    assert!(res.truncated);

    // Every _db_file must be an anonymized db:<12hex> id, never leaking OS directory path.
    let mut distinct_files = BTreeSet::new();
    for row in &res.rows {
        let f = row[0].as_str().unwrap();
        assert!(f.starts_with("db:") && f.len() == 15, "unexpected _db_file: {f}");
        assert!(!f.contains("conversations"));
        distinct_files.insert(f.to_string());
    }
    assert_eq!(distinct_files.len(), 2);

    // Caller request option can narrow max_rows further (2), never widen above 4.
    let narrowed = execute_query(
        mount,
        "SELECT id FROM steps ORDER BY id",
        &[],
        &QueryOptions {
            max_rows: Some(2),
            ..QueryOptions::default()
        },
    )
    .unwrap();
    assert_eq!(narrowed.rows.len(), 2);
    assert!(narrowed.truncated);

    let widened = execute_query(
        mount,
        "SELECT id FROM steps ORDER BY id",
        &[],
        &QueryOptions {
            max_rows: Some(999_999),
            ..QueryOptions::default()
        },
    )
    .unwrap();
    assert_eq!(widened.rows.len(), 4);
    assert!(widened.truncated);
}

#[test]
fn progress_handler_enforces_hard_wall_clock_timeout() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("slow.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch("CREATE TABLE nums (n INT);").unwrap();
    {
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..400 {
            tx.execute("INSERT INTO nums VALUES (?1)", [i]).unwrap();
        }
        tx.commit().unwrap();
    }
    drop(conn);

    let toml = format!(
        r#"
[mounts.slow]
path = "{}"
tables = ["nums"]
max_rows = 100
timeout_ms = 25
"#,
        db_path.display()
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
    let mount = reg.get("slow").unwrap();

    // 400^4 = 25.6 billion row cross join — guaranteed to trigger 25ms timeout immediately.
    let err = execute_query(
        mount,
        "SELECT count(*) FROM nums a, nums b, nums c, nums d",
        &[],
        &QueryOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(err, SqliteRepoError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
}

#[test]
fn protobuf_wire_decoder_decodes_nested_gen_metadata_and_rejects_malformed() {
    // Build a realistic nested protobuf message:
    // field 1 (string): "gemini-2.5-pro"
    // field 2 (submessage usage):
    //   field 1 (varint input_tokens): 1234
    //   field 2 (varint output_tokens): 567
    // field 3 (fixed64 f64): 0.42
    // field 4 (fixed32 f32): 1.5
    // field 5 (packed varints): [10, 20, 300]
    // field 6 (varint zigzag sint64 -5 -> 9)
    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    let mut sub = Vec::new();
    encode_varint((1 << 3) | 0, &mut sub);
    encode_varint(1234, &mut sub);
    encode_varint((2 << 3) | 0, &mut sub);
    encode_varint(567, &mut sub);

    let mut packed = Vec::new();
    encode_varint(10, &mut packed);
    encode_varint(20, &mut packed);
    encode_varint(300, &mut packed);

    let mut msg = Vec::new();
    // field 1: string
    let model = b"gemini-2.5-pro";
    encode_varint((1 << 3) | 2, &mut msg);
    encode_varint(model.len() as u64, &mut msg);
    msg.extend_from_slice(model);
    // field 2: submessage
    encode_varint((2 << 3) | 2, &mut msg);
    encode_varint(sub.len() as u64, &mut msg);
    msg.extend_from_slice(&sub);
    // field 3: fixed64
    encode_varint((3 << 3) | 1, &mut msg);
    msg.extend_from_slice(&0.42f64.to_le_bytes());
    // field 4: fixed32
    encode_varint((4 << 3) | 5, &mut msg);
    msg.extend_from_slice(&1.5f32.to_le_bytes());
    // field 5: packed varints
    encode_varint((5 << 3) | 2, &mut msg);
    encode_varint(packed.len() as u64, &mut msg);
    msg.extend_from_slice(&packed);
    // field 6: sint64(-5) = 9
    encode_varint((6 << 3) | 0, &mut msg);
    encode_varint(9, &mut msg);

    let fields = decode_wire(&msg).unwrap();
    assert_eq!(fields.len(), 6);
    assert_eq!(fields[0].field_number, 1);
    assert_eq!(fields[0].wire_type, WireType::LengthDelimited);
    assert_eq!(fields[0].value.as_str(), Some("gemini-2.5-pro"));

    let sub_fields = fields[1].value.decode_submessage().unwrap();
    assert_eq!(sub_fields[0].value, ProtoValue::Varint(1234));
    assert_eq!(sub_fields[1].value, ProtoValue::Varint(567));

    assert_eq!(fields[2].value.as_f64(), Some(0.42));
    assert_eq!(fields[3].value.as_f32(), Some(1.5));
    assert_eq!(
        fields[4].value.decode_packed_varints().unwrap(),
        vec![10, 20, 300]
    );
    assert_eq!(fields[5].value.as_sint64(), Some(-5));

    // Recursive JSON inspection works cleanly.
    let json = decode_wire_json(&msg, 8).unwrap();
    assert_eq!(json["1"], "gemini-2.5-pro");
    assert_eq!(json["2"]["1"], 1234);
    assert_eq!(json["2"]["2"], 567);

    // Malformed buffers fail cleanly.
    assert_eq!(decode_wire(&[0x00]), Err(ProtoError::ZeroFieldNumber));
    assert_eq!(
        decode_wire(&[(1 << 3) | 3]),
        Err(ProtoError::UnsupportedWireType(3))
    );
    assert_eq!(
        decode_wire(&[(1 << 3) | 2, 0x05, b'a', b'b']),
        Err(ProtoError::LengthOutOfBounds)
    );
    assert_eq!(decode_wire(&[0x80]), Err(ProtoError::UnexpectedEof));
}

#[test]
fn peer_wire_framing_roundtrips_and_bounds_frames() {
    assert_eq!(DATA_QUERY_ALPN, b"lit/data-query/1");
    let req = PeerRequest::Query {
        mount: "devin-sessions".into(),
        sql: "SELECT id FROM sessions WHERE id = $1".into(),
        params: vec![SqlParam::Int(7), SqlParam::blob([1u8, 2, 3])],
        cap: "lit/cap/1/ed25519.fake".into(),
        max_rows: Some(100),
        max_bytes: None,
        timeout_ms: Some(2000),
    };
    let framed = encode_frame(&req).unwrap();
    let decoded: PeerRequest = decode_frame(&framed).unwrap();
    assert_eq!(decoded, req);

    let resp = PeerResponse::Error {
        code: 403,
        error: "denied".into(),
    };
    let framed_resp = encode_frame(&resp).unwrap();
    let decoded_resp: PeerResponse = decode_frame(&framed_resp).unwrap();
    assert_eq!(decoded_resp, resp);

    let _ = Freshness::Live;
    assert!(decode_frame::<PeerRequest>(&[0, 0]).is_err());
    assert!(decode_frame::<PeerRequest>(&[0xff, 0xff, 0xff, 0xff]).is_err());

    // Oversized frame is rejected incrementally before serializing the full payload.
    let huge = "x".repeat(MAX_DATA_FRAME + 1024);
    assert!(matches!(
        encode_frame(&huge),
        Err(SqliteRepoError::ByteBudgetExceeded(_))
    ));
}

#[test]
fn audience_enforcement_blocks_remote_peers_on_self_mounts_and_honors_explicit_peers() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("aud.db");
    create_sample_db(&db_path);

    let owner = IdentityKey::from_seed(&[51u8; 32]);
    let owner_second_dev = IdentityKey::from_seed(&[52u8; 32]);
    let friend_peer = IdentityKey::from_seed(&[53u8; 32]);
    let stranger_peer = IdentityKey::from_seed(&[54u8; 32]);
    let device_id = owner.device_id();

    let toml = format!(
        r#"
[mounts.private-self]
path = "{}"
tables = ["sessions"]
audience = "self"

[mounts.friend-only]
path = "{}"
tables = ["sessions"]
audience = "peers"
allowed_peers = ["{}"]

[mounts.open-delegated]
path = "{}"
tables = ["sessions"]
audience = "delegated"
"#,
        db_path.display(),
        db_path.display(),
        friend_peer.device_id(),
        db_path.display(),
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();

    let mut trusted = BTreeSet::new();
    trusted.insert(device_id.clone());
    trusted.insert(owner_second_dev.device_id());
    trusted.insert(friend_peer.device_id());

    let mut self_devs = BTreeSet::new();
    self_devs.insert(device_id.clone());
    self_devs.insert(owner_second_dev.device_id());

    let repo = SqliteRepo::new(device_id.clone(), reg, trusted).with_self_devices(self_devs);
    let now = 1_700_000_010_000u64;

    let self_cap = mint_sqlite_read(&owner, &device_id, "private-self", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    // LocalSelf and owner's second device succeed on self-only mount.
    assert!(repo.query_as(&CallerIdentity::LocalSelf, "private-self", "SELECT count(*) FROM sessions", &[], &self_cap, &QueryOptions::default(), now).is_ok());
    assert!(repo.query_as(&CallerIdentity::RemotePeer(owner_second_dev.device_id()), "private-self", "SELECT count(*) FROM sessions", &[], &self_cap, &QueryOptions::default(), now).is_ok());
    // Remote friend and stranger are denied on self-only mount EVEN with a valid token.
    assert!(matches!(
        repo.query_as(&CallerIdentity::RemotePeer(friend_peer.device_id()), "private-self", "SELECT count(*) FROM sessions", &[], &self_cap, &QueryOptions::default(), now),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));
    assert!(matches!(
        repo.query_as(&CallerIdentity::RemotePeer(stranger_peer.device_id()), "private-self", "SELECT count(*) FROM sessions", &[], &self_cap, &QueryOptions::default(), now),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));
    // Non-self trusted issuer cannot authorize a self-only mount even locally.
    let friend_issued_self_cap = mint_sqlite_read(&friend_peer, &device_id, "private-self", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    assert!(matches!(
        repo.query_as(&CallerIdentity::LocalSelf, "private-self", "SELECT count(*) FROM sessions", &[], &friend_issued_self_cap, &QueryOptions::default(), now),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Explicit peers mount allows listed friend and denies unlisted stranger.
    let peer_cap = mint_sqlite_read(&owner, &device_id, "friend-only", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    assert!(repo.query_as(&CallerIdentity::RemotePeer(friend_peer.device_id()), "friend-only", "SELECT count(*) FROM sessions", &[], &peer_cap, &QueryOptions::default(), now).is_ok());
    assert!(matches!(
        repo.query_as(&CallerIdentity::RemotePeer(stranger_peer.device_id()), "friend-only", "SELECT count(*) FROM sessions", &[], &peer_cap, &QueryOptions::default(), now),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Delegated mount allows remote peer holding a valid cap.
    let del_cap = mint_sqlite_read(&owner, &device_id, "open-delegated", now - 1000, Some(now + 60_000), None)
        .unwrap()
        .wire();
    assert!(repo.query_as(&CallerIdentity::RemotePeer(stranger_peer.device_id()), "open-delegated", "SELECT count(*) FROM sessions", &[], &del_cap, &QueryOptions::default(), now).is_ok());
}

#[test]
fn unknown_scope_dimensions_are_rejected_and_use_counts_persist_across_reopen() {
    let dir = TempDir::new().unwrap();
    let uses_db = dir.path().join("spends.sqlite");

    let owner = IdentityKey::from_seed(&[61u8; 32]);
    let device_id = owner.device_id();
    let mut trusted = BTreeSet::new();
    trusted.insert(device_id.clone());
    let now = 1_700_000_010_000u64;

    let base_tok = mint_sqlite_read(&owner, &device_id, "devin-sessions", now - 1000, Some(now + 60_000), Some(2)).unwrap();
    // Attenuating with an additional scope dimension SQLite cannot enforce MUST fail closed.
    let narrowed_unknown = base_tok
        .attenuate(vec![Caveat::scope([("table", "sessions")])])
        .unwrap();
    assert!(matches!(
        verify_sqlite_read(&narrowed_unknown.wire(), &trusted, &device_id, "devin-sessions", now, None),
        Err(SqliteRepoError::CapabilityDenied(_))
    ));

    // Persistent UseTracker records spends across reopen (daemon restart).
    {
        let t1 = UseTracker::open(&uses_db, &device_id).unwrap();
        assert!(verify_sqlite_read(&base_tok.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t1)).is_ok());
        assert!(verify_sqlite_read(&base_tok.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t1)).is_ok());
        assert!(matches!(
            verify_sqlite_read(&base_tok.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t1)),
            Err(SqliteRepoError::CapabilityDenied(_))
        ));
    }
    // Re-open the exact same DB as a simulated process restart: token MUST remain exhausted!
    {
        let t2 = UseTracker::open(&uses_db, &device_id).unwrap();
        let child = base_tok.attenuate(vec![Caveat::exp(now + 30_000)]).unwrap();
        assert!(matches!(
            verify_sqlite_read(&base_tok.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t2)),
            Err(SqliteRepoError::CapabilityDenied(_))
        ));
        assert!(matches!(
            verify_sqlite_read(&child.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t2)),
            Err(SqliteRepoError::CapabilityDenied(_))
        ));
    }
    // Different verifier_id has its own isolated spend namespace.
    {
        let t_other = UseTracker::open(&uses_db, "other-verifier").unwrap();
        assert!(verify_sqlite_read(&base_tok.wire(), &trusted, &device_id, "devin-sessions", now, Some(&t_other)).is_ok());
    }
}

#[test]
fn byte_budget_and_sqlite_allocation_limits_prevent_oversized_cells_and_zeroblob() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("big.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE blobs (id INTEGER PRIMARY KEY, payload TEXT);
             INSERT INTO blobs VALUES (1, 'hello'), (2, 'world');",
        )
        .unwrap();
        let big = "A".repeat(40_000);
        conn.execute("INSERT INTO blobs VALUES (3, ?1)", [&big]).unwrap();
    }
    let toml = format!(
        r#"
[mounts.big]
path = "{}"
tables = ["blobs"]
max_rows = 100
max_bytes = 2048
timeout_ms = 2000
"#,
        db_path.display()
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
    let mount = reg.get("big").unwrap();

    // Small rows succeed under 2048-byte budget.
    let small = execute_query(mount, "SELECT id, payload FROM blobs WHERE id <= 2", &[], &QueryOptions::default()).unwrap();
    assert_eq!(small.rows.len(), 2);

    // 40 KiB cell is rejected before copying into the Rust result set.
    assert!(matches!(
        execute_query(mount, "SELECT id, payload FROM blobs WHERE id = 3", &[], &QueryOptions::default()),
        Err(SqliteRepoError::ByteBudgetExceeded(_))
    ));

    // zeroblob is no longer on the pure function allowlist.
    assert!(matches!(
        execute_query(mount, "SELECT zeroblob(100000000)", &[], &QueryOptions::default()),
        Err(SqliteRepoError::AuthorizerDenied(_))
    ));

    // Giant printf allocation bomb is stopped inside SQLite by SQLITE_LIMIT_LENGTH
    // (SQLite refuses the allocation in <1ms, yielding either TooBig or NULL).
    let printf_res = execute_query(mount, "SELECT printf('%50000000s', '')", &[], &QueryOptions::default());
    assert!(
        matches!(printf_res, Err(SqliteRepoError::ByteBudgetExceeded(_)))
            || matches!(&printf_res, Ok(r) if r.rows == vec![vec![SqlValue::Null]]),
        "expected SQLITE_LIMIT_LENGTH to block printf bomb, got {printf_res:?}"
    );

    // Exponential replace() blowup is aborted inside SQLite with SQLITE_TOOBIG -> ByteBudgetExceeded.
    let replace_res = execute_query(
        mount,
        "SELECT replace(replace(replace('aaaaaaaaaa', 'a', 'bbbbbbbbbb'), 'b', 'cccccccccc'), 'c', 'dddddddddd')",
        &[],
        &QueryOptions::default(),
    );
    assert!(
        matches!(replace_res, Err(SqliteRepoError::ByteBudgetExceeded(_))),
        "expected ByteBudgetExceeded for replace bomb, got {replace_res:?}"
    );
}

#[test]
fn glob_mounts_reject_symlinks_and_enforce_file_and_deadline_budgets() {
    let dir = TempDir::new().unwrap();
    let root_dir = dir.path().join("allowed");
    let outside_dir = dir.path().join("outside");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let inside_db = root_dir.join("inside.db");
    let outside_db = outside_dir.join("secret.db");
    create_sample_db(&inside_db);
    create_sample_db(&outside_db);

    #[cfg(unix)]
    {
        // Symlinked DB file and symlinked directory inside root pointing outside.
        std::os::unix::fs::symlink(&outside_db, root_dir.join("escape.db")).unwrap();
        std::os::unix::fs::symlink(&outside_dir, root_dir.join("linkdir")).unwrap();
    }

    let pattern = root_dir.join("**/*.db");
    let toml = format!(
        r#"
[mounts.confined]
root = "{}"
glob = ["{}"]
tables = ["sessions"]
max_files = 10
timeout_ms = 2000
"#,
        root_dir.display(),
        pattern.display(),
    );
    let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
    let mount = reg.get("confined").unwrap();

    // Only the real file inside root is matched; symlinked file & dir are ignored!
    let files = mount.resolve_files().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path.file_name().unwrap(), "inside.db");

    // Reject '..' in glob pattern at config parse time.
    let bad_toml = format!(
        "[mounts.bad]\nglob = [\"{}/../outside/*.db\"]\ntables = [\"sessions\"]\n",
        root_dir.display()
    );
    assert!(matches!(
        MountRegistry::from_toml_str(&bad_toml, None),
        Err(SqliteRepoError::InvalidConfig(_))
    ));

    // File budget enforcement: create 5 files, cap at max_files = 2.
    let many_dir = dir.path().join("many");
    std::fs::create_dir_all(&many_dir).unwrap();
    for i in 0..5 {
        create_sample_db(&many_dir.join(format!("d{i}.db")));
    }
    let many_toml = format!(
        r#"
[mounts.many]
glob = ["{}"]
tables = ["sessions"]
max_files = 2
timeout_ms = 2000
"#,
        many_dir.join("*.db").display()
    );
    let many_reg = MountRegistry::from_toml_str(&many_toml, None).unwrap();
    let many_mount = many_reg.get("many").unwrap();
    assert!(matches!(
        execute_query(many_mount, "SELECT count(*) FROM sessions", &[], &QueryOptions::default()),
        Err(SqliteRepoError::ByteBudgetExceeded(_))
    ));

    // Expired deadline stops glob resolution immediately with Timeout.
    assert!(matches!(
        many_mount.resolve_files_with_budget(100, std::time::Instant::now()),
        Err(SqliteRepoError::Timeout(_))
    ));
}
