//! Seam (b): store repositories against a temporary SQLite file —
//! migrations, constraints, FK behaviour, queries.

use duyarga_contract::vocab::{
    Confidence, ConsentKind, FindingStatus, Origin, ScanKind, ScanStatus, ScanTrigger, Severity,
    WorkspaceKind,
};
use duyarga_store::migrate::{self, Migration};
use duyarga_store::repos::{consents, findings, kb, scans, sessions, settings, workspaces};
use duyarga_store::rows::*;
use duyarga_store::{Database, StoreErrorKind, StoreError, MIGRATIONS};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Unique temp directory per test (cleaned up by the OS temp folder policy).
fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-store-test-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const NOW: &str = "2026-12-21T15:00:00.000Z";
const NOW2: &str = "2026-12-21T15:05:00.000Z";

fn open_db(name: &str) -> (Database, PathBuf) {
    let dir = temp_dir(name);
    let path = dir.join("duyarga.db");
    let db = Database::open(&path, NOW).unwrap();
    (db, dir)
}

fn insert_workspace(conn: &Connection, id: &str, path: &str) {
    let row = WorkspaceRow {
        id: id.into(),
        name: "SiparisYonetimi".into(),
        path: path.into(),
        kind: WorkspaceKind::Dotnet,
        dotnet_tfm: Some("net10.0".into()),
        dotnet_sdk_pin: None,
        angular_version: None,
        is_git_repo: false,
        git_remote_url: None,
        git_remote_provider: None,
        git_default_branch: None,
        last_opened_at: Some(NOW.into()),
        created_at: NOW.into(),
        updated_at: NOW.into(),
    };
    workspaces::insert(conn, &row).unwrap();
}

fn insert_session(conn: &Connection, id: &str, workspace_id: &str) {
    sessions::insert(
        conn,
        &sessions::NewSession {
            id,
            workspace_id,
            title: "Tarama oturumu".into(),
            started_at: NOW,
            app_version: "0.1.0",
            kb_snapshot_version: Some("2026.12.21"),
            rule_pack_versions_json: Some("{}"),
        },
    )
    .unwrap();
}

fn insert_scan(conn: &Connection, id: &str, session_id: &str, workspace_id: &str, started_at: &str) {
    scans::insert_running(
        conn,
        &scans::NewScan {
            id,
            session_id,
            workspace_id,
            kind: ScanKind::Passive,
            trigger: ScanTrigger::User,
            parents_json: None,
            started_at,
            kb_snapshot_version: "2026.12.21",
            rule_pack_versions_json: r#"{"dotnet_csharp":"2026.12.1","angular_ts":"2026.12.1"}"#,
        },
    )
    .unwrap();
}

fn finding(
    id: &str,
    session_id: &str,
    workspace_id: &str,
    scan_id: &str,
    origin: Origin,
    severity: Severity,
    fingerprint: &str,
    file_path: Option<&str>,
    dependency_json: Option<&str>,
) -> NewFindingRow {
    NewFindingRow {
        id: id.into(),
        session_id: session_id.into(),
        workspace_id: workspace_id.into(),
        origin,
        rule_id: Some("DUY-TEST-001".into()),
        rule_pack_version: Some("2026.12.1".into()),
        title: format!("Finding {id}"),
        description: "desc".into(),
        why: None,
        fix_guidance_json: None,
        cwe_id: Some("CWE-79".into()),
        cwe_title: None,
        category: None,
        severity,
        severity_source: Some("rule".into()),
        confidence: Some(Confidence::High),
        file_path: file_path.map(|f| f.to_string()),
        start_line: Some(1),
        end_line: Some(1),
        location_json: file_path
            .map(|f| format!(r#"{{"file":"{f}","start_line":1,"end_line":1}}"#))
            .unwrap_or_else(|| r#"{"package":"lodash","ecosystem":"npm","version":"4.17.15"}"#.to_string()),
        snippet_masked: Some("snippet".into()),
        snippet_sha256: Some("0".repeat(64)),
        dependency_json: dependency_json.map(|d| d.to_string()),
        fingerprint: fingerprint.into(),
        scan_id: scan_id.into(),
        supersedes_finding_id: None,
    }
}

#[test]
fn open_configures_pragmas_and_records_migrations() {
    let (db, _dir) = open_db("pragmas");
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
    let secure: i64 = conn.query_row("PRAGMA secure_delete", [], |r| r.get(0)).unwrap();
    assert_eq!(secure, 1);
    let busy: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
    assert_eq!(busy, 5000);

    let mut stmt = conn
        .prepare("SELECT version, name, applied_at FROM schema_migrations ORDER BY version")
        .unwrap();
    let rows: Vec<(u32, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        rows,
        vec![
            (1, "core_onboarding".to_string(), NOW.to_string()),
            (2, "module_a_scan".to_string(), NOW.to_string()),
            (3, "kb_update_runs".to_string(), NOW.to_string()),
            (4, "decisions_ai_fixes".to_string(), NOW.to_string()),
            (5, "reports".to_string(), NOW.to_string()),
            (6, "ai_local_connections".to_string(), NOW.to_string()),
            (7, "active_testing".to_string(), NOW.to_string()),
            (8, "test_runs".to_string(), NOW.to_string()),
            (9, "generated_tests_and_fixes".to_string(), NOW.to_string()),
            (10, "e2e_runs".to_string(), NOW.to_string()),
            (11, "packages_updates".to_string(), NOW.to_string()),
            (12, "git_ci_autoplan".to_string(), NOW.to_string()),
            (13, "d_monitoring".to_string(), NOW.to_string()),
            (14, "app_update".to_string(), NOW.to_string()),
        ]
    );
}

#[test]
fn round_three_tables_record_decisions_ai_calls_approvals_snapshots_and_fixes() {
    let (db, _dir) = open_db("round3");
    let conn = db.conn();
    insert_workspace(&conn, "ws-r3", "C:/work/r3");
    insert_session(&conn, "sess-r3", "ws-r3");
    insert_scan(&conn, "scan-r3", "sess-r3", "ws-r3", NOW);
    findings::insert_many(
        &conn,
        &[finding(
            "f-r3",
            "sess-r3",
            "ws-r3",
            "scan-r3",
            Origin::Code,
            Severity::High,
            "fp-r3",
            Some("src/A.cs"),
            None,
        )],
        NOW,
    )
    .unwrap();

    // finding_decisions: valid rows + CHECK rejections.
    duyarga_store::repos::decisions::insert(
        &conn,
        &NewDecisionRow {
            id: "d-r3",
            finding_id: "f-r3",
            session_id: "sess-r3",
            option: "leave",
            status_before: FindingStatus::Open,
            status_after: FindingStatus::UntouchedUserDecision,
            user_note: Some("not"),
            own_proposal_text: None,
            ai_call_id: None,
            fix_id: None,
            approval_id: None,
            rescan_scan_id: None,
            outcome: Some("not_applicable"),
            is_bulk: false,
            decided_by: "yerel kullanıcı",
            decided_at: NOW,
            client_request_id: Some("req-r3"),
        },
    )
    .unwrap();
    let history = duyarga_store::repos::decisions::for_finding(&conn, "f-r3").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status_after, FindingStatus::UntouchedUserDecision);
    let bad_option = duyarga_store::repos::decisions::insert(
        &conn,
        &NewDecisionRow {
            id: "d-bad",
            finding_id: "f-r3",
            session_id: "sess-r3",
            option: "closed",
            status_before: FindingStatus::Open,
            status_after: FindingStatus::Open,
            user_note: None,
            own_proposal_text: None,
            ai_call_id: None,
            fix_id: None,
            approval_id: None,
            rescan_scan_id: None,
            outcome: None,
            is_bulk: false,
            decided_by: "yerel kullanıcı",
            decided_at: NOW,
            client_request_id: None,
        },
    );
    assert!(bad_option.is_err(), "unknown decision option must be rejected by CHECK");

    // ai_calls: key_verify may exist without session/workspace; finding_fix requires both.
    let manifest = r#"{"schema":"duyarga.ai_context/v1"}"#;
    duyarga_store::repos::ai::insert_call(
        &conn,
        &NewAiCallRow {
            id: "call-r3",
            session_id: None,
            workspace_id: None,
            provider: "openai",
            model: "gpt-4o-mini",
            base_url: None,
            purpose: "key_verify",
            linked_entity_type: None,
            linked_entity_id: None,
            context_manifest_json: manifest,
            context_hash: "h",
            context_bytes: 1,
            status: "approved",
            decided_at: Some(NOW),
            decided_by: Some("yerel kullanıcı"),
            client_request_id: None,
            created_at: NOW,
        },
    )
    .unwrap();
    let orphan_fix_call = duyarga_store::repos::ai::insert_call(
        &conn,
        &NewAiCallRow {
            id: "call-bad",
            session_id: None,
            workspace_id: None,
            provider: "openai",
            model: "gpt-4o-mini",
            base_url: None,
            purpose: "finding_fix",
            linked_entity_type: None,
            linked_entity_id: None,
            context_manifest_json: manifest,
            context_hash: "h",
            context_bytes: 1,
            status: "awaiting_approval",
            decided_at: None,
            decided_by: None,
            client_request_id: None,
            created_at: NOW,
        },
    );
    assert!(orphan_fix_call.is_err(), "finding_fix calls need session and workspace");
    assert!(duyarga_store::repos::ai::get_call(&conn, "call-r3").unwrap().is_some());
    duyarga_store::repos::ai::insert_call(
        &conn,
        &NewAiCallRow {
            id: "call-r3-fix",
            session_id: Some("sess-r3"),
            workspace_id: Some("ws-r3"),
            provider: "openai",
            model: "gpt-4o-mini",
            base_url: None,
            purpose: "finding_fix",
            linked_entity_type: Some("finding"),
            linked_entity_id: Some("f-r3"),
            context_manifest_json: manifest,
            context_hash: "h",
            context_bytes: 1,
            status: "awaiting_approval",
            decided_at: None,
            decided_by: None,
            client_request_id: None,
            created_at: NOW,
        },
    )
    .unwrap();
    assert!(duyarga_store::repos::ai::mark_denied(&conn, "call-r3-fix", NOW, "yerel kullanıcı").unwrap());
    assert!(!duyarga_store::repos::ai::mark_approved(&conn, "call-r3-fix", NOW, "x").unwrap());

    // approvals: pending → approved → executed; unique client_request_id.
    duyarga_store::repos::approvals::insert(
        &conn,
        &NewApprovalRow {
            id: "ap-r3",
            session_id: Some("sess-r3"),
            kind: "fix_apply",
            subject_type: "fix",
            subject_id: "fix-r3",
            payload_json: r#"{"kind":"fix_apply"}"#,
            payload_hash: "hash",
            confirmations_json: None,
            client_request_id: Some("client-ap"),
            requested_at: NOW,
        },
    )
    .unwrap();
    assert!(duyarga_store::repos::approvals::insert(
        &conn,
        &NewApprovalRow {
            id: "ap-dup",
            session_id: Some("sess-r3"),
            kind: "fix_apply",
            subject_type: "fix",
            subject_id: "fix-r3",
            payload_json: r#"{"kind":"fix_apply"}"#,
            payload_hash: "hash",
            confirmations_json: None,
            client_request_id: Some("client-ap"),
            requested_at: NOW,
        }
    )
    .is_err());
    assert!(duyarga_store::repos::approvals::mark_approved(&conn, "ap-r3", NOW, "yerel kullanıcı", None).unwrap());
    assert!(!duyarga_store::repos::approvals::mark_approved(&conn, "ap-r3", NOW, "x", None).unwrap());
    assert!(duyarga_store::repos::approvals::mark_executed(&conn, "ap-r3", NOW, "{}").unwrap());
    assert_eq!(
        duyarga_store::repos::approvals::get(&conn, "ap-r3").unwrap().unwrap().status,
        "executed"
    );
    assert_eq!(
        duyarga_store::repos::approvals::list(&conn, "sess-r3", None, 10, None).unwrap().total,
        1
    );

    // snapshots + fixes with FKs.
    duyarga_store::repos::snapshots::insert(
        &conn,
        &NewSnapshotRow {
            id: "snap-r3",
            session_id: "sess-r3",
            workspace_id: "ws-r3",
            purpose: "fix_apply",
            ref_id: "fix-r3",
            dir_path: "snapshots/snap-r3",
            manifest_json: "[]",
            file_count: 0,
            bytes: 0,
            created_at: NOW,
        },
    )
    .unwrap();
    duyarga_store::repos::fixes::insert(
        &conn,
        &NewFixRow {
            id: "fix-r3",
            session_id: "sess-r3",
            finding_id: Some("f-r3"),
            origin: "ai_solve",
            ai_call_id: Some("call-r3-fix"),
            state: "proposed",
            base_manifest_json: "[]",
            files_json: "[]",
            diff_json: "{}",
            summary_added: 1,
            summary_removed: 1,
            guard_result: "ok",
            touches_tests: false,
            test_expectation_changed: false,
            test_result_id: None,
            update_id: None,
            created_at: NOW,
            root_cause: None,
        },
    )
    .unwrap();
    assert!(duyarga_store::repos::fixes::mark_applied(&conn, "fix-r3", "ap-r3", "snap-r3", NOW).unwrap());
    assert!(duyarga_store::repos::fixes::mark_rescan(&conn, "fix-r3", "scan-r3", "verified").unwrap());
    let fix = duyarga_store::repos::fixes::get(&conn, "fix-r3").unwrap().unwrap();
    assert_eq!(fix.state, "applied");
    assert_eq!(fix.rescan_outcome.as_deref(), Some("verified"));
    assert!(duyarga_store::repos::fixes::insert(
        &conn,
        &NewFixRow {
            id: "fix-bad",
            session_id: "sess-missing",
            finding_id: None,
            origin: "ai_solve",
            ai_call_id: None,
            state: "proposed",
            base_manifest_json: "[]",
            files_json: "[]",
            diff_json: "{}",
            summary_added: 0,
            summary_removed: 0,
            guard_result: "ok",
            touches_tests: false,
            test_expectation_changed: false,
            test_result_id: None,
            update_id: None,
            created_at: NOW,
            root_cause: None,
        }
    )
    .is_err());

    // Deleting the session cascades to decisions, calls, approvals-fed rows, fixes, snapshots.
    conn.execute("DELETE FROM sessions WHERE id = 'sess-r3'", []).unwrap();
    assert!(duyarga_store::repos::decisions::for_finding(&conn, "f-r3").unwrap().is_empty());
    assert!(duyarga_store::repos::ai::get_call(&conn, "call-r3-fix").unwrap().is_none());
    assert!(duyarga_store::repos::ai::get_call(&conn, "call-r3").unwrap().is_some(), "key_verify calls have no session");
    assert!(duyarga_store::repos::fixes::get(&conn, "fix-r3").unwrap().is_none());
    assert!(duyarga_store::repos::snapshots::get(&conn, "snap-r3").unwrap().is_none());
    assert!(duyarga_store::repos::approvals::get(&conn, "ap-r3").unwrap().is_none());
}

#[test]
fn reopening_an_up_to_date_database_is_a_noop() {
    let dir = temp_dir("reopen");
    let path = dir.join("duyarga.db");
    {
        let db = Database::open(&path, NOW).unwrap();
        settings::set(&db.conn(), "telemetry_enabled", &serde_json::json!(false), NOW).unwrap();
    }
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    assert!(!dir.join("backups").exists(), "no backup when nothing is pending");
    let value = settings::get(&db.conn(), "telemetry_enabled").unwrap();
    assert_eq!(value, Some(serde_json::json!(false)));
}

#[test]
fn pending_migration_takes_a_backup_first_and_prunes_old_ones() {
    let dir = temp_dir("backup");
    let path = dir.join("duyarga.db");
    // Simulate an installation that only has migration 1 applied.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..1], NOW).unwrap();
        insert_workspace(&db.conn(), "ws-1", "C:/work/a");
    }
    // Same database opened by the newer build -> pending migrations + backup.
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let backups: Vec<PathBuf> = std::fs::read_dir(dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    let backup_name = backups[0].file_name().unwrap().to_string_lossy().to_string();
    assert!(backup_name.starts_with("duyarga-pre-1-"), "name was {backup_name}");
    // The backup still holds the version-1 schema and the earlier data.
    let backup_conn = Connection::open(&backups[0]).unwrap();
    let version = migrate::current_version(&backup_conn).unwrap();
    assert_eq!(version, 1);
    let ws = workspaces::get(&backup_conn, "ws-1").unwrap();
    assert!(ws.is_some());
}

#[test]
fn newer_schema_is_rejected_with_schema_too_new() {
    let dir = temp_dir("toonew");
    let path = dir.join("duyarga.db");
    let extra = [
        Migration {
            version: MIGRATIONS[0].version,
            name: MIGRATIONS[0].name,
            sql: MIGRATIONS[0].sql,
            foreign_keys_off: MIGRATIONS[0].foreign_keys_off,
        },
        Migration {
            version: 99,
            name: "future",
            sql: "CREATE TABLE future_table (id TEXT PRIMARY KEY);",
            foreign_keys_off: false,
        },
    ];
    {
        let db = Database::open_with_migrations(&path, &extra, NOW).unwrap();
        assert_eq!(db.schema_version(), 99);
    }
    let err = match Database::open(&path, NOW2) {
        Ok(_) => panic!("expected SCHEMA_TOO_NEW"),
        Err(e) => e,
    };
    assert_eq!(err.kind, StoreErrorKind::SchemaTooNew);
}

#[test]
fn check_constraints_reject_values_outside_the_vocabularies() {
    let (db, _dir) = open_db("checks");
    let conn = db.conn();
    insert_workspace(&conn, "ws-1", "C:/work/a");
    insert_session(&conn, "sess-1", "ws-1");
    insert_scan(&conn, "scan-1", "sess-1", "ws-1", NOW);

    // workspace kind CHECK
    let bad_ws = WorkspaceRow {
        id: "ws-bad".into(),
        name: "x".into(),
        path: "C:/work/bad".into(),
        kind: WorkspaceKind::Dotnet,
        dotnet_tfm: None,
        dotnet_sdk_pin: None,
        angular_version: None,
        is_git_repo: false,
        git_remote_url: None,
        git_remote_provider: Some("bitbucket".into()), // not allowed by CHECK
        git_default_branch: None,
        last_opened_at: None,
        created_at: NOW.into(),
        updated_at: NOW.into(),
    };
    assert!(workspaces::insert(&conn, &bad_ws).is_err());

    // settings JSON CHECK
    let bad_setting = conn.execute(
        "INSERT INTO settings (key, value_json, updated_at) VALUES ('k', 'not-json', ?1)",
        rusqlite::params![NOW],
    );
    assert!(bad_setting.is_err());

    // consent kind CHECK
    let bad_consent = conn.execute(
        "INSERT INTO consents (id, kind, text_id, text_version, text_sha256, subject_label, granted, granted_at)
         VALUES ('c-bad', 'marketing', 'x', '1', 'h', 'me', 1, ?1)",
        rusqlite::params![NOW],
    );
    assert!(bad_consent.is_err());

    // finding status / severity / origin / confidence CHECKs
    let raw_bad = |sql: &str| conn.execute(sql, rusqlite::params![NOW]);
    assert!(raw_bad("INSERT INTO findings (id, session_id, workspace_id, origin, title, description, severity, location_json, fingerprint, status, first_seen_at, last_seen_at, created_at, updated_at) VALUES ('f1','sess-1','ws-1','code','t','d','high','{}','fp','closed',?1,?1,?1,?1)").is_err());
    assert!(raw_bad("INSERT INTO findings (id, session_id, workspace_id, origin, title, description, severity, location_json, fingerprint, status, first_seen_at, last_seen_at, created_at, updated_at) VALUES ('f2','sess-1','ws-1','code','t','d','urgent','{}','fp','open',?1,?1,?1,?1)").is_err());
    assert!(raw_bad("INSERT INTO findings (id, session_id, workspace_id, origin, title, description, severity, location_json, fingerprint, status, first_seen_at, last_seen_at, created_at, updated_at) VALUES ('f3','sess-1','ws-1','network','t','d','high','{}','fp','open',?1,?1,?1,?1)").is_err());
    assert!(raw_bad("INSERT INTO findings (id, session_id, workspace_id, origin, title, description, severity, confidence, location_json, fingerprint, status, first_seen_at, last_seen_at, created_at, updated_at) VALUES ('f4','sess-1','ws-1','code','t','d','high','certain','{}','fp','open',?1,?1,?1,?1)").is_err());

    // scan status CHECK
    assert!(raw_bad("INSERT INTO scans (id, session_id, workspace_id, kind, trigger, status, started_at, kb_snapshot_version, rule_pack_versions_json) VALUES ('s-bad','sess-1','ws-1','passive','user','paused',?1,'2026.12.21','{}')").is_err());
}

#[test]
fn foreign_keys_are_enforced_and_restrict_deletes() {
    let (db, _dir) = open_db("fks");
    let conn = db.conn();
    // session referencing a missing workspace
    let err = sessions::insert(
        &conn,
        &sessions::NewSession {
            id: "sess-x",
            workspace_id: "missing",
            title: "t",
            started_at: NOW,
            app_version: "0.1.0",
            kb_snapshot_version: None,
            rule_pack_versions_json: None,
        },
    );
    assert!(err.is_err());

    insert_workspace(&conn, "ws-1", "C:/work/a");
    insert_session(&conn, "sess-1", "ws-1");
    insert_scan(&conn, "scan-1", "sess-1", "ws-1", NOW);

    // workspace with a session cannot be deleted (ON DELETE RESTRICT)
    assert!(conn.execute("DELETE FROM workspaces WHERE id = 'ws-1'", []).is_err());
    // finding referencing a missing session
    let bad = finding("f-x", "missing", "ws-1", "scan-1", Origin::Code, Severity::Low, "fp", Some("a.cs"), None);
    let tx_conn_err = conn.execute(
        "INSERT INTO findings (id, session_id, workspace_id, origin, title, description, severity, location_json, fingerprint, status, first_seen_at, last_seen_at, created_at, updated_at)
         VALUES (?1, 'missing', 'ws-1', 'code', 't', 'd', 'low', '{}', 'fp', 'open', ?2, ?2, ?2, ?2)",
        rusqlite::params![bad.id, NOW],
    );
    assert!(tx_conn_err.is_err());
    // consent linked to a missing session is rejected
    let bad_consent = consents::insert(
        &conn,
        &consents::NewConsent {
            id: "c-x",
            kind: ConsentKind::DActivation,
            text_id: "d_disclosure.v1",
            text_version: "1.0",
            text_sha256: &"a".repeat(64),
            subject_label: "Elif",
            granted_at: NOW,
            related_session_id: Some("missing"),
        },
    );
    assert!(bad_consent.is_err());
    // deleting the session cascades to scans and findings
    findings::insert_many(
        &conn,
        &[finding("f-1", "sess-1", "ws-1", "scan-1", Origin::Code, Severity::High, "fp1", Some("a.cs"), None)],
        NOW,
    )
    .unwrap();
    conn.execute("DELETE FROM sessions WHERE id = 'sess-1'", []).unwrap();
    assert!(scans::get(&conn, "scan-1").unwrap().is_none());
    assert!(findings::get(&conn, "f-1").unwrap().is_none());
}

#[test]
fn settings_round_trip_and_upsert() {
    let (db, _dir) = open_db("settings");
    let conn = db.conn();
    assert_eq!(settings::get(&conn, "telemetry_enabled").unwrap(), None);
    settings::set(&conn, "telemetry_enabled", &serde_json::json!(false), NOW).unwrap();
    settings::set(&conn, "telemetry_enabled", &serde_json::json!(true), NOW2).unwrap();
    settings::set(&conn, "active_test_default_budget", &serde_json::json!(200), NOW2).unwrap();
    let all = settings::get_all(&conn).unwrap();
    assert_eq!(all.get("telemetry_enabled"), Some(&serde_json::json!(true)));
    assert_eq!(all.get("active_test_default_budget"), Some(&serde_json::json!(200)));
    assert_eq!(all.len(), 2);
}

#[test]
fn consents_insert_find_revoke() {
    let (db, _dir) = open_db("consents");
    let conn = db.conn();
    let sha = "a".repeat(64);
    consents::insert(
        &conn,
        &consents::NewConsent {
            id: "c-1",
            kind: ConsentKind::PrivacyOnboarding,
            text_id: "privacy.v1",
            text_version: "1.0",
            text_sha256: &sha,
            subject_label: "Elif Kaya",
            granted_at: NOW,
            related_session_id: None,
        },
    )
    .unwrap();
    let active = consents::find_active(&conn, ConsentKind::PrivacyOnboarding, "privacy.v1", "1.0")
        .unwrap()
        .expect("consent found");
    assert_eq!(active.subject_label, "Elif Kaya");
    assert_eq!(active.granted_at, NOW);
    assert!(active.granted);
    assert!(consents::latest_granted(&conn, ConsentKind::PrivacyOnboarding).unwrap().is_some());
    assert!(consents::latest_granted(&conn, ConsentKind::DActivation).unwrap().is_none());

    assert!(consents::revoke(&conn, "c-1", NOW2).unwrap());
    assert!(!consents::revoke(&conn, "c-1", NOW2).unwrap(), "second revoke is a no-op");
    assert!(consents::find_active(&conn, ConsentKind::PrivacyOnboarding, "privacy.v1", "1.0")
        .unwrap()
        .is_none());
    let row = consents::get(&conn, "c-1").unwrap().unwrap();
    assert!(!row.granted);
    assert_eq!(row.revoked_at.as_deref(), Some(NOW2));
    assert_eq!(consents::list(&conn).unwrap().len(), 1);
}

#[test]
fn workspaces_are_unique_by_path_and_updatable() {
    let (db, _dir) = open_db("workspaces");
    let conn = db.conn();
    insert_workspace(&conn, "ws-1", "C:/work/a");
    assert!(workspaces::insert(
        &conn,
        &WorkspaceRow {
            id: "ws-2".into(),
            name: "dup".into(),
            path: "C:/work/a".into(),
            kind: WorkspaceKind::Angular,
            dotnet_tfm: None,
            dotnet_sdk_pin: None,
            angular_version: Some("22.1.0".into()),
            is_git_repo: false,
            git_remote_url: None,
            git_remote_provider: None,
            git_default_branch: None,
            last_opened_at: None,
            created_at: NOW.into(),
            updated_at: NOW.into(),
        }
    )
    .is_err());
    let mut row = workspaces::get_by_path(&conn, "C:/work/a").unwrap().unwrap();
    assert_eq!(row.id, "ws-1");
    row.kind = WorkspaceKind::DotnetAngular;
    row.angular_version = Some("22.1.0".into());
    row.updated_at = NOW2.into();
    workspaces::update(&conn, &row).unwrap();
    let updated = workspaces::get(&conn, "ws-1").unwrap().unwrap();
    assert_eq!(updated.kind, WorkspaceKind::DotnetAngular);
    assert_eq!(updated.angular_version.as_deref(), Some("22.1.0"));
    // update of a missing row reports NotFound
    let mut ghost = updated.clone();
    ghost.id = "ws-ghost".into();
    assert_eq!(workspaces::update(&conn, &ghost).unwrap_err().kind, StoreErrorKind::NotFound);
}

#[test]
fn scans_lifecycle_cancel_recover_and_cursor_listing() {
    let (db, _dir) = open_db("scans");
    let conn = db.conn();
    insert_workspace(&conn, "ws-1", "C:/work/a");
    insert_session(&conn, "sess-1", "ws-1");

    insert_scan(&conn, "scan-1", "sess-1", "ws-1", "2026-12-21T15:00:00.000Z");
    insert_scan(&conn, "scan-2", "sess-1", "ws-1", "2026-12-21T15:01:00.000Z");
    insert_scan(&conn, "scan-3", "sess-1", "ws-1", "2026-12-21T15:02:00.000Z");

    // newest first, limit 2 -> cursor -> remaining
    let (page1, cursor1) = scans::list(&conn, 2, None).unwrap();
    assert_eq!(page1.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["scan-3", "scan-2"]);
    let cursor1 = cursor1.expect("next cursor");
    let (page2, cursor2) = scans::list(&conn, 2, Some(&cursor1)).unwrap();
    assert_eq!(page2.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["scan-1"]);
    assert!(cursor2.is_none());

    // complete: only when running
    let ok = scans::complete_running(
        &conn,
        &scans::CompleteScan {
            id: "scan-1",
            finished_at: NOW2,
            duration_ms: 1200,
            files_total: 10,
            files_scanned: 9,
            files_skipped_json: "[]",
            summary_json: r#"{"findings_total":0,"by_class":{},"by_severity":{},"unsupported_files":0,"skipped_rules":[],"secret_scan_skipped_files":0}"#,
        },
    )
    .unwrap();
    assert!(ok);
    assert!(!scans::complete_running(
        &conn,
        &scans::CompleteScan {
            id: "scan-1",
            finished_at: NOW2,
            duration_ms: 1200,
            files_total: 10,
            files_scanned: 9,
            files_skipped_json: "[]",
            summary_json: "{}",
        }
    )
    .unwrap());
    let completed = scans::get(&conn, "scan-1").unwrap().unwrap();
    assert_eq!(completed.status, ScanStatus::Completed);
    assert_eq!(completed.duration_ms, Some(1200));

    // cancel: running -> cancelled; a completed scan cannot be cancelled
    assert!(scans::mark_cancelled(&conn, "scan-2", NOW2, Some(10), Some(3), Some(1)).unwrap());
    assert!(!scans::mark_cancelled(&conn, "scan-2", NOW2, None, None, None).unwrap());
    assert!(!scans::mark_cancelled(&conn, "scan-1", NOW2, None, None, None).unwrap());
    assert_eq!(scans::get(&conn, "scan-2").unwrap().unwrap().status, ScanStatus::Cancelled);

    // crash recovery marks leftover running scans interrupted
    let changed = scans::recover_interrupted(&conn, NOW2).unwrap();
    assert_eq!(changed, 1);
    let interrupted = scans::get(&conn, "scan-3").unwrap().unwrap();
    assert_eq!(interrupted.status, ScanStatus::Interrupted);
    assert_eq!(interrupted.error_code.as_deref(), Some("APP_RESTARTED"));
}

#[test]
fn findings_sort_filters_paginate_and_count() {
    let (db, _dir) = open_db("findings");
    let conn = db.conn();
    insert_workspace(&conn, "ws-1", "C:/work/a");
    insert_session(&conn, "sess-1", "ws-1");
    insert_scan(&conn, "scan-1", "sess-1", "ws-1", NOW);

    let dep_kev = r#"{"ecosystem":"npm","name":"a","installed_version":"1.0.0","osv_id":"OSV-1","aliases":[],"cve_ids":[],"kev":true,"kev_due_date":null,"epss":0.5,"epss_percentile":0.9,"fixed_versions":["1.0.1"],"recommended_version":"1.0.1"}"#;
    let dep_epss = r#"{"ecosystem":"npm","name":"b","installed_version":"1.0.0","osv_id":"OSV-2","aliases":[],"cve_ids":[],"kev":null,"kev_due_date":null,"epss":0.9,"epss_percentile":0.9,"fixed_versions":["1.0.1"],"recommended_version":"1.0.1"}"#;
    let dep_unknown = r#"{"ecosystem":"npm","name":"c","installed_version":"1.0.0","osv_id":"OSV-3","aliases":[],"cve_ids":[],"kev":null,"kev_due_date":null,"epss":null,"epss_percentile":null,"fixed_versions":["1.0.1"],"recommended_version":"1.0.1"}"#;

    let rows = vec![
        finding("f1", "sess-1", "ws-1", "scan-1", Origin::Code, Severity::Critical, "aaa", Some("src/A.cs"), None),
        finding("f2", "sess-1", "ws-1", "scan-1", Origin::Dependency, Severity::High, "bbb", None, Some(dep_kev)),
        finding("f3", "sess-1", "ws-1", "scan-1", Origin::Dependency, Severity::High, "ccc", None, Some(dep_epss)),
        finding("f4", "sess-1", "ws-1", "scan-1", Origin::Secret, Severity::High, "ddd", Some("appsettings.json"), None),
        finding("f5", "sess-1", "ws-1", "scan-1", Origin::Code, Severity::Medium, "eee", Some("src/A.cs"), None),
        finding("f6", "sess-1", "ws-1", "scan-1", Origin::Dependency, Severity::High, "fff", None, Some(dep_unknown)),
    ];
    findings::insert_many(&conn, &rows, NOW).unwrap();

    // every inserted finding starts as "open"
    let first = findings::get(&conn, "f1").unwrap().unwrap();
    assert_eq!(first.status, FindingStatus::Open);
    assert_eq!(first.first_scan_id.as_deref(), Some("scan-1"));
    assert_eq!(first.last_scan_id.as_deref(), Some("scan-1"));

    // default order: severity_rank DESC, kev DESC, epss DESC, fingerprint ASC
    let query = findings::FindingQuery {
        session_id: "sess-1".into(),
        ..Default::default()
    };
    let page1 = findings::list(&conn, &query, None, Some(2)).unwrap();
    assert_eq!(page1.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f1", "f2"]);
    assert_eq!(page1.total, 6);
    let cursor = page1.next_cursor.expect("has next");
    let page2 = findings::list(&conn, &query, Some(&cursor), Some(2)).unwrap();
    assert_eq!(page2.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f3", "f4"]);
    let cursor = page2.next_cursor.expect("has next");
    let page3 = findings::list(&conn, &query, Some(&cursor), Some(2)).unwrap();
    assert_eq!(page3.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f6", "f5"]);
    assert!(page3.next_cursor.is_none());

    // walking with limit 1 yields each finding exactly once in the same order
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = findings::list(&conn, &query, cursor.as_deref(), Some(1)).unwrap();
        for r in &page.rows {
            seen.push(r.id.clone());
        }
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(seen, vec!["f1", "f2", "f3", "f4", "f6", "f5"]);

    // limit above the cap is clamped to 200 (no error)
    let big = findings::list(&conn, &query, None, Some(9999)).unwrap();
    assert_eq!(big.rows.len(), 6);

    // filters
    let by_sev = findings::FindingQuery {
        session_id: "sess-1".into(),
        severity: vec![Severity::High],
        ..Default::default()
    };
    let page = findings::list(&conn, &by_sev, None, None).unwrap();
    assert_eq!(page.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f2", "f3", "f4", "f6"]);
    assert_eq!(page.total, 4);

    let by_origin = findings::FindingQuery {
        session_id: "sess-1".into(),
        origin: vec![Origin::Dependency],
        ..Default::default()
    };
    let page = findings::list(&conn, &by_origin, None, None).unwrap();
    assert_eq!(page.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f2", "f3", "f6"]);

    let by_file = findings::FindingQuery {
        session_id: "sess-1".into(),
        file: Some("src/A.cs".into()),
        ..Default::default()
    };
    let page = findings::list(&conn, &by_file, None, None).unwrap();
    assert_eq!(page.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["f1", "f5"]);

    let by_status = findings::FindingQuery {
        session_id: "sess-1".into(),
        status: vec![FindingStatus::Verified],
        ..Default::default()
    };
    let page = findings::list(&conn, &by_status, None, None).unwrap();
    assert!(page.rows.is_empty());
    assert_eq!(page.total, 0);

    // counts cover every vocabulary key
    let counts = findings::counts(&conn, "sess-1").unwrap();
    assert_eq!(counts.total, 6);
    assert_eq!(counts.by_status.get("open"), Some(&6));
    assert_eq!(counts.by_status.get("verified"), Some(&0));
    assert_eq!(counts.by_status.len(), 5);
    assert_eq!(counts.by_severity.get("high"), Some(&4));
    assert_eq!(counts.by_severity.get("critical"), Some(&1));
    assert_eq!(counts.by_severity.get("unknown"), Some(&0));
    assert_eq!(counts.by_severity.len(), 6);
    assert_eq!(counts.by_origin.get("dependency"), Some(&3));
    assert_eq!(counts.by_origin.get("active"), Some(&0));
    assert_eq!(counts.by_origin.len(), 4);

    // invalid cursor is a store error, not a panic
    let bad = findings::list(&conn, &query, Some("!!!not-base64!!!"), None);
    assert!(matches!(bad, Err(StoreError { kind: StoreErrorKind::InvalidData, .. })));
}

#[test]
fn kb_snapshot_and_rule_pack_rows_upsert() {
    let (db, _dir) = open_db("kb");
    let conn = db.conn();
    let snap = KbSnapshotRow {
        id: "kb-1".into(),
        version: "2026.12.21".into(),
        built_at: NOW.into(),
        activated_at: Some(NOW.into()),
        state: "active".into(),
        origin: "bundled_seed".into(),
        source_manifest_json: "[]".into(),
        ecosystems_json: r#"["NuGet","npm"]"#.into(),
        counts_json: r#"{"advisories":2,"kev":0,"epss":1}"#.into(),
        manifest_sha256: "sha".into(),
        signature_status: "bundled_seed".into(),
        db_path: "kb/seed/kb.db".into(),
    };
    kb::upsert_snapshot(&conn, &snap).unwrap();
    kb::upsert_snapshot(&conn, &snap).unwrap();
    let active = kb::get_active_snapshot(&conn).unwrap().unwrap();
    assert_eq!(active.version, "2026.12.21");

    let pack = RulePackRow {
        id: "rp-1".into(),
        pack_id: "dotnet_csharp".into(),
        version: "2026.12.1".into(),
        language: "csharp".into(),
        engine_min_version: "1.0.0".into(),
        rule_count: 12,
        sha256: "sha".into(),
        signature_status: "bundled_seed".into(),
        signer_key_id: None,
        installed_at: NOW.into(),
        activated_at: Some(NOW.into()),
        state: "active".into(),
    };
    kb::upsert_rule_pack(&conn, &pack).unwrap();
    kb::upsert_rule_pack(&conn, &pack).unwrap();
    let packs = kb::list_active_rule_packs(&conn).unwrap();
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].rule_count, 12);

    // pack_id CHECK keeps the architecture's two language packs
    let mut bad = pack.clone();
    bad.id = "rp-bad".into();
    bad.pack_id = "secrets".into();
    assert!(kb::upsert_rule_pack(&conn, &bad).is_err());
}

#[test]
fn update_runs_lifecycle_order_recovery_and_supersede_helpers() {
    let (db, _dir) = open_db("update-runs");
    let conn = db.conn();

    // insert (running) -> finish -> list newest first
    kb::insert_update_run(
        &conn,
        &NewUpdateRun {
            id: "run-1",
            kind: "kb",
            trigger: "manual",
            started_at: "2026-12-22T09:00:00.000Z",
            from_version: Some("2026.12.21"),
        },
    )
    .unwrap();
    kb::insert_update_run(
        &conn,
        &NewUpdateRun {
            id: "run-2",
            kind: "kb",
            trigger: "auto",
            started_at: "2026-12-22T10:00:00.000Z",
            from_version: Some("2026.12.22"),
        },
    )
    .unwrap();
    kb::insert_update_run(
        &conn,
        &NewUpdateRun {
            id: "run-3",
            kind: "rule_pack",
            trigger: "auto",
            started_at: "2026-12-22T10:00:01.000Z",
            from_version: None,
        },
    )
    .unwrap();
    assert!(kb::finish_update_run(
        &conn,
        "run-1",
        "succeeded",
        "2026-12-22T09:01:00.000Z",
        Some("2026.12.22"),
        Some("osv+kev+epss"),
        12345,
        None,
        None,
    )
    .unwrap());
    assert!(!kb::finish_update_run(&conn, "run-1", "failed", "2026-12-22T09:02:00.000Z", None, None, 0, None, None)
        .unwrap(), "a finished run cannot be finished again");
    assert!(kb::finish_update_run(
        &conn,
        "run-2",
        "no_update",
        "2026-12-22T10:00:02.000Z",
        None,
        Some("osv+kev+epss"),
        0,
        None,
        None,
    )
    .unwrap());

    let runs = kb::list_update_runs(&conn, 10).unwrap();
    let ids: Vec<&str> = runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["run-3", "run-2", "run-1"]);
    let first = &runs[2];
    assert_eq!(first.kind, "kb");
    assert_eq!(first.trigger, "manual");
    assert_eq!(first.status, "succeeded");
    assert_eq!(first.from_version.as_deref(), Some("2026.12.21"));
    assert_eq!(first.to_version.as_deref(), Some("2026.12.22"));
    assert_eq!(first.bytes_in, 12345);
    assert_eq!(first.error_code, None);
    // limit is clamped and respected
    assert_eq!(kb::list_update_runs(&conn, 1).unwrap().len(), 1);
    assert_eq!(kb::list_update_runs(&conn, 0).unwrap().len(), 1);

    let latest = kb::latest_succeeded_update_run(&conn, "kb").unwrap().unwrap();
    assert_eq!(latest.id, "run-1");

    // crash recovery: running rows become failed with APP_RESTARTED
    let changed = kb::recover_running_update_runs(&conn, "2026-12-22T11:00:00.000Z").unwrap();
    assert_eq!(changed, 1);
    let runs = kb::list_update_runs(&conn, 10).unwrap();
    let recovered = runs.iter().find(|r| r.id == "run-3").unwrap();
    assert_eq!(recovered.status, "failed");
    assert_eq!(recovered.error_code.as_deref(), Some("APP_RESTARTED"));
    assert_eq!(recovered.finished_at.as_deref(), Some("2026-12-22T11:00:00.000Z"));

    // failed keyword status constraint (e.g. bogus status is rejected by CHECK)
    let bad = conn.execute(
        "INSERT INTO update_runs (id, kind, \"trigger\", started_at, status) VALUES ('bad', 'kb', 'manual', ?1, 'paused')",
        rusqlite::params![NOW],
    );
    assert!(bad.is_err());

    // snapshot / rule-pack supersede helpers keep the active row
    let snapshot = |version: &str, state: &str| KbSnapshotRow {
        id: format!("kb-{version}"),
        version: version.into(),
        built_at: NOW.into(),
        activated_at: Some(NOW.into()),
        state: state.into(),
        origin: "downloaded".into(),
        source_manifest_json: "[]".into(),
        ecosystems_json: "[\"NuGet\",\"npm\"]".into(),
        counts_json: "{}".into(),
        manifest_sha256: "sha".into(),
        signature_status: "unsigned_https".into(),
        db_path: format!("kb/snapshots/{version}/kb.db"),
    };
    kb::upsert_snapshot(&conn, &snapshot("2026.12.21", "active")).unwrap();
    kb::upsert_snapshot(&conn, &snapshot("2026.12.22", "active")).unwrap();
    let superseded = kb::mark_snapshots_superseded_except(&conn, "2026.12.22").unwrap();
    assert_eq!(superseded, 1);
    assert_eq!(kb::get_active_snapshot(&conn).unwrap().unwrap().version, "2026.12.22");
    assert_eq!(kb::get_snapshot(&conn, "2026.12.21").unwrap().unwrap().state, "superseded");

    let pack = |id: &str, pack_id: &str, version: &str, state: &str| RulePackRow {
        id: id.into(),
        pack_id: pack_id.into(),
        version: version.into(),
        language: if pack_id == "dotnet_csharp" { "csharp".into() } else { "typescript".into() },
        engine_min_version: "1.0.0".into(),
        rule_count: 12,
        sha256: "sha".into(),
        signature_status: "verified".into(),
        signer_key_id: Some("duyarga-rules-test-11".into()),
        installed_at: NOW.into(),
        activated_at: Some(NOW.into()),
        state: state.into(),
    };
    kb::upsert_rule_pack(&conn, &pack("rp-a", "dotnet_csharp", "2026.12.2", "active")).unwrap();
    kb::upsert_rule_pack(&conn, &pack("rp-b", "dotnet_csharp", "2026.12.3", "active")).unwrap();
    kb::upsert_rule_pack(&conn, &pack("rp-c", "angular_ts", "2026.12.2", "active")).unwrap();
    let superseded = kb::mark_rule_packs_superseded_except(&conn, "dotnet_csharp", "2026.12.3").unwrap();
    assert_eq!(superseded, 1, "only the older dotnet pack is superseded");
    let active = kb::list_active_rule_packs(&conn).unwrap();
    let active_ids: Vec<&str> = active.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(active_ids, vec!["rp-c", "rp-b"]);
}

#[test]
fn round_four_reports_table_enforces_check_fk_and_cascade() {
    let (db, _dir) = open_db("round4-reports");
    let conn = db.conn();
    insert_workspace(&conn, "ws-r4", "C:/work/r4");
    insert_session(&conn, "sess-r4", "ws-r4");
    let row = NewReportRow {
        id: "rep-1",
        session_id: "sess-r4",
        format: "html",
        target_path: "C:/out/rapor.html",
        bytes: 4096,
        sha256: &"a".repeat(64),
        created_at: NOW,
    };
    duyarga_store::repos::reports::insert(&conn, &row).unwrap();
    let got = duyarga_store::repos::reports::get(&conn, "rep-1").unwrap().unwrap();
    assert_eq!(got.format, "html");
    assert_eq!(got.bytes, 4096);
    assert_eq!(got.target_path, "C:/out/rapor.html");
    let listed = duyarga_store::repos::reports::for_session(&conn, "sess-r4").unwrap();
    assert_eq!(listed.len(), 1);

    // CHECK on format.
    let bad = NewReportRow {
        id: "rep-2",
        session_id: "sess-r4",
        format: "docx",
        target_path: "C:/out/rapor.docx",
        bytes: 1,
        sha256: &"b".repeat(64),
        created_at: NOW,
    };
    assert!(duyarga_store::repos::reports::insert(&conn, &bad).is_err());

    // FK: unknown session is rejected.
    let orphan = NewReportRow {
        id: "rep-3",
        session_id: "no-such-session",
        format: "markdown",
        target_path: "C:/out/rapor.md",
        bytes: 1,
        sha256: &"c".repeat(64),
        created_at: NOW,
    };
    assert!(duyarga_store::repos::reports::insert(&conn, &orphan).is_err());

    // Deleting the session cascades to its report rows.
    conn.execute("DELETE FROM sessions WHERE id = ?1", ["sess-r4"]).unwrap();
    assert!(duyarga_store::repos::reports::get(&conn, "rep-1").unwrap().is_none());
}

#[test]
fn migration_0006_preserves_ai_rows_fk_links_and_extends_the_provider_check() {
    let dir = temp_dir("round5-migration-0006");
    let path = dir.join("duyarga.db");
    let manifest = r#"{"schema":"duyarga.ai_context/v1"}"#;

    // Build a schema-5 database (migrations 1..=5, the state shipped before #33).
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..5], NOW).unwrap();
        assert_eq!(db.schema_version(), 5);
        let conn = db.conn();
        insert_workspace(&conn, "ws-6", "C:/work/r6");
        insert_session(&conn, "sess-6", "ws-6");
        insert_scan(&conn, "scan-6", "sess-6", "ws-6", NOW);
        findings::insert_many(
            &conn,
            &[finding(
                "f-6",
                "sess-6",
                "ws-6",
                "scan-6",
                Origin::Code,
                Severity::High,
                "fp-6",
                Some("src/A.cs"),
                None,
            )],
            NOW,
        )
        .unwrap();
        // BYOK connection row + BYOK ai_call + fixes/finding_decisions links to it.
        duyarga_store::repos::ai::upsert_connection(
            &conn,
            "openai",
            "gpt-4o-mini",
            None,
            Some("••••••••7kQ2"),
            NOW,
        )
        .unwrap();
        duyarga_store::repos::ai::insert_call(
            &conn,
            &NewAiCallRow {
                id: "call-6",
                session_id: Some("sess-6"),
                workspace_id: Some("ws-6"),
                provider: "openai",
                model: "gpt-4o-mini",
                base_url: None,
                purpose: "finding_fix",
                linked_entity_type: Some("finding"),
                linked_entity_id: Some("f-6"),
                context_manifest_json: manifest,
                context_hash: "hash-6",
                context_bytes: 42,
                status: "awaiting_approval",
                decided_at: None,
                decided_by: None,
                client_request_id: None,
                created_at: NOW,
            },
        )
        .unwrap();
        // Seed with the schema-5 column set (the repo insert targets the latest
        // schema; `root_cause`/`test_result_id` arrive with migration 0009).
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, origin, ai_call_id, state, base_manifest_json,
                                files_json, diff_json, summary_added, summary_removed, guard_result,
                                touches_tests, test_expectation_changed, created_at)
             VALUES ('fix-6', 'sess-6', 'f-6', 'ai_solve', 'call-6', 'proposed', '[]', '[]', '{}', 1, 1,
                     'ok', 0, 0, ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        duyarga_store::repos::decisions::insert(
            &conn,
            &NewDecisionRow {
                id: "dec-6",
                finding_id: "f-6",
                session_id: "sess-6",
                option: "solve",
                status_before: FindingStatus::Open,
                status_after: FindingStatus::Open,
                user_note: None,
                own_proposal_text: None,
                ai_call_id: Some("call-6"),
                fix_id: Some("fix-6"),
                approval_id: None,
                rescan_scan_id: None,
                outcome: Some("not_applicable"),
                is_bulk: false,
                decided_by: "yerel kullanıcı",
                decided_at: NOW,
                client_request_id: None,
            },
        )
        .unwrap();
    }

    // Upgrade to the latest schema: migration 0006 rebuilds both tables with foreign keys off
    // (and later migrations apply on top).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    assert!(dir.join("backups").exists(), "pre-5 backup was taken");
    let mut backup_names: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    backup_names.sort();
    assert!(backup_names.iter().any(|n| n.starts_with("duyarga-pre-5-")), "backup names: {backup_names:?}");

    let conn = db.conn();
    // Foreign keys are re-enabled after the migration.
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);

    // All rows survived and the links into ai_calls were NOT nulled.
    let call = duyarga_store::repos::ai::get_call(&conn, "call-6").unwrap().expect("ai_calls row preserved");
    assert_eq!(call.provider, "openai");
    assert_eq!(call.model, "gpt-4o-mini");
    assert_eq!(call.context_hash, "hash-6");
    assert_eq!(call.context_bytes, 42);
    let connection = duyarga_store::repos::ai::get_connection(&conn)
        .unwrap()
        .expect("ai_connections row preserved");
    assert_eq!(connection.provider, "openai");
    assert_eq!(connection.masked_hint.as_deref(), Some("••••••••7kQ2"));
    let fix = duyarga_store::repos::fixes::get(&conn, "fix-6").unwrap().unwrap();
    assert_eq!(fix.ai_call_id.as_deref(), Some("call-6"), "fixes.ai_call_id must survive the rebuild");
    let decisions = duyarga_store::repos::decisions::for_finding(&conn, "f-6").unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].ai_call_id.as_deref(), Some("call-6"), "finding_decisions.ai_call_id must survive");

    // Extended provider CHECK on ai_connections: cli:/local: accepted, others rejected.
    let insert_connection = |provider: &str, masked: Option<&str>, now: &str| {
        conn.execute(
            "INSERT INTO ai_connections (id, provider, model, base_url, masked_hint, connected_at, last_used_at)
             VALUES (1, ?1, 'm', NULL, ?2, ?3, NULL)
             ON CONFLICT(id) DO UPDATE SET provider = excluded.provider, masked_hint = excluded.masked_hint",
            rusqlite::params![provider, masked, now],
        )
    };
    insert_connection("cli:opencode", None, NOW2).unwrap();
    insert_connection("local:http://127.0.0.1:11434/v1", None, NOW2).unwrap();
    assert!(insert_connection("foo", None, NOW2).is_err(), "unknown provider must be rejected");
    assert!(insert_connection("cli:", None, NOW2).is_ok(), "GLOB cli:* is the coarse CHECK (validated in code)");
    assert!(
        insert_connection("local:http://localhost:11434/v1", None, NOW2).is_err(),
        "local endpoints must be literal 127.0.0.1"
    );
    assert!(
        insert_connection("local:http://127.0.0.1:9999/v1", None, NOW2).is_ok(),
        "the CHECK only covers the 127.0.0.1 prefix; candidates are validated in code"
    );
    // masked_hint is nullable now (cli/local have no key).
    let masked: Option<String> = conn
        .query_row("SELECT masked_hint FROM ai_connections WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(masked, None);
    let stored = duyarga_store::repos::ai::get_connection(&conn).unwrap().unwrap();
    assert_eq!(stored.masked_hint, None);
    // BYOK masked_hint still round-trips through the Option field.
    duyarga_store::repos::ai::upsert_connection(&conn, "openai", "gpt-4o-mini", None, Some("••••••••7kQ2"), NOW2).unwrap();
    assert_eq!(
        duyarga_store::repos::ai::get_connection(&conn).unwrap().unwrap().masked_hint.as_deref(),
        Some("••••••••7kQ2")
    );

    // Extended provider CHECK on ai_calls (same rule as ai_connections).
    let insert_call = |id: &str, provider: &str| {
        duyarga_store::repos::ai::insert_call(
            &conn,
            &NewAiCallRow {
                id,
                session_id: Some("sess-6"),
                workspace_id: Some("ws-6"),
                provider,
                model: "cli-default",
                base_url: None,
                purpose: "finding_fix",
                linked_entity_type: Some("finding"),
                linked_entity_id: Some("f-6"),
                context_manifest_json: manifest,
                context_hash: "h",
                context_bytes: 1,
                status: "awaiting_approval",
                decided_at: None,
                decided_by: None,
                client_request_id: None,
                created_at: NOW2,
            },
        )
    };
    insert_call("call-cli", "cli:opencode").unwrap();
    insert_call("call-local", "local:http://127.0.0.1:11434/v1").unwrap();
    assert!(insert_call("call-bad", "foo").is_err(), "unknown provider must be rejected on ai_calls");
    assert!(
        insert_call("call-bad-local", "local:http://localhost:11434/v1").is_err(),
        "local:http://localhost:... must be rejected on ai_calls"
    );

    // The indexes of ai_calls exist after the rebuild.
    let index_names: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'ai_calls'")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert!(index_names.iter().any(|n| n == "idx_ai_calls_session"), "indexes: {index_names:?}");
    assert!(index_names.iter().any(|n| n == "idx_ai_calls_client_req"), "indexes: {index_names:?}");
}

#[test]
fn migration_0007_adds_active_testing_tables_and_rebuilds_approvals_without_nulling_links() {
    let dir = temp_dir("round6-migration-0007");
    let path = dir.join("duyarga.db");

    // Build a schema-6 database (migrations 1..=6, the state shipped before #11/#12).
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..6], NOW).unwrap();
        assert_eq!(db.schema_version(), 6);
        let conn = db.conn();
        insert_workspace(&conn, "ws-7", "C:/work/r7");
        insert_session(&conn, "sess-7", "ws-7");
        insert_scan(&conn, "scan-7", "sess-7", "ws-7", NOW);
        findings::insert_many(
            &conn,
            &[finding(
                "f-7",
                "sess-7",
                "ws-7",
                "scan-7",
                Origin::Code,
                Severity::High,
                "fp-7",
                Some("src/A.cs"),
                None,
            )],
            NOW,
        )
        .unwrap();
        duyarga_store::repos::approvals::insert(
            &conn,
            &NewApprovalRow {
                id: "appr-7",
                session_id: Some("sess-7"),
                kind: "fix_apply",
                subject_type: "fix",
                subject_id: "fix-7",
                payload_json: "{\"fix_id\":\"fix-7\"}",
                payload_hash: "hash-7",
                confirmations_json: None,
                client_request_id: Some("cid-7"),
                requested_at: NOW,
            },
        )
        .unwrap();
        // Seed with the schema-6 column set (the repo insert targets the latest
        // schema; `root_cause`/`test_result_id` arrive with migration 0009).
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, origin, ai_call_id, state, base_manifest_json,
                                files_json, diff_json, summary_added, summary_removed, guard_result,
                                touches_tests, test_expectation_changed, created_at)
             VALUES ('fix-7', 'sess-7', 'f-7', 'ai_solve', NULL, 'proposed', '[]', '[]', '{}', 1, 1,
                     'ok', 0, 0, ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute("UPDATE fixes SET approval_id = 'appr-7' WHERE id = 'fix-7'", []).unwrap();
        duyarga_store::repos::decisions::insert(
            &conn,
            &NewDecisionRow {
                id: "dec-7",
                finding_id: "f-7",
                session_id: "sess-7",
                option: "solve",
                status_before: FindingStatus::Open,
                status_after: FindingStatus::Open,
                user_note: None,
                own_proposal_text: None,
                ai_call_id: None,
                fix_id: Some("fix-7"),
                approval_id: Some("appr-7"),
                rescan_scan_id: None,
                outcome: Some("not_applicable"),
                is_bulk: false,
                decided_by: "yerel kullanıcı",
                decided_at: NOW,
                client_request_id: None,
            },
        )
        .unwrap();
    }

    // Upgrade to the latest schema: migration 0007 rebuilds `approvals` with foreign keys off.
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");

    // The approval survived and both links into approvals were NOT nulled.
    let approval = duyarga_store::repos::approvals::get(&conn, "appr-7").unwrap().expect("approval row preserved");
    assert_eq!(approval.kind, "fix_apply");
    assert_eq!(approval.status, "pending");
    assert_eq!(approval.client_request_id.as_deref(), Some("cid-7"));
    let fix = duyarga_store::repos::fixes::get(&conn, "fix-7").unwrap().unwrap();
    assert_eq!(fix.approval_id.as_deref(), Some("appr-7"), "fixes.approval_id must survive the rebuild");
    let decisions = duyarga_store::repos::decisions::for_finding(&conn, "f-7").unwrap();
    assert_eq!(decisions[0].approval_id.as_deref(), Some("appr-7"), "finding_decisions.approval_id must survive");
    let index_names: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'approvals'")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert!(index_names.iter().any(|n| n == "idx_approvals_session_status"), "indexes: {index_names:?}");

    // The rebuilt CHECK accepts the new `active_run` kind (and keeps the architecture spelling).
    let insert_approval = |id: &str, kind: &str| {
        conn.execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, status, payload_json,
                                    payload_hash, requested_at)
             VALUES (?1, 'sess-7', ?2, 'active_run', ?1, 'pending', '{}', 'h', ?3)",
            rusqlite::params![id, kind, NOW2],
        )
    };
    insert_approval("appr-active", "active_run").unwrap();
    insert_approval("appr-legacy", "active_test_run").unwrap();
    assert!(insert_approval("appr-bogus", "bogus_kind").is_err(), "unknown approval kinds stay rejected");

    // New tables exist.
    for table in ["authorizations", "active_runs", "active_test_requests", "active_test_evidence"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                rusqlite::params![table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "table {table} exists");
    }

    // One authorization per workspace; scope_hash / accepted_by round-trip.
    let auth = duyarga_store::repos::active::upsert_authorization(
        &conn,
        &NewAuthorizationRow {
            id: "auth-7",
            workspace_id: "ws-7",
            targets_json: r#"[{"origin":"https://a.example","path_prefix":"/"}]"#,
            scope_hash: "scope-1",
            statement_version: "duyarga-active-terms-v1",
            accepted_by: "yerel kullanıcı",
            accepted_at: NOW2,
        },
    )
    .unwrap();
    assert_eq!(auth.id, "auth-7");
    assert!(auth.confirm_ownership && auth.confirm_terms);
    // Re-saving updates the single row in place (same id) and changes the hash.
    let updated = duyarga_store::repos::active::upsert_authorization(
        &conn,
        &NewAuthorizationRow {
            id: "auth-other-id",
            workspace_id: "ws-7",
            targets_json: r#"[{"origin":"https://b.example","path_prefix":"/app"}]"#,
            scope_hash: "scope-2",
            statement_version: "duyarga-active-terms-v1",
            accepted_by: "yerel kullanıcı",
            accepted_at: NOW2,
        },
    )
    .unwrap();
    assert_eq!(updated.id, "auth-7", "one row per workspace, updated in place");
    assert_eq!(updated.scope_hash, "scope-2");
    let auth_count: i64 = conn.query_row("SELECT COUNT(*) FROM authorizations", [], |r| r.get(0)).unwrap();
    assert_eq!(auth_count, 1);
    // The raw CHECK refuses unconfirmed rows.
    assert!(conn
        .execute(
            "INSERT INTO authorizations (id, workspace_id, targets_json, scope_hash, statement_version,
                                         confirm_ownership, confirm_terms, accepted_by, accepted_at)
             VALUES ('a2', 'ws-2', '[]', 'h', 'v', 0, 1, 'x', ?1)",
            rusqlite::params![NOW2],
        )
        .is_err());

    // Check constraints of the new tables.
    let insert_run = |id: &str, status: &str, budget: i64, rate: i64| {
        conn.execute(
            "INSERT INTO active_runs (id, session_id, workspace_id, authorization_id, approval_id, scope_hash,
                                      check_classes_json, budget_requests, rate_limit_per_sec,
                                      protected_paths_json, reflection_probes_json, status, started_at)
             VALUES (?1, 'sess-7', 'ws-7', 'auth-7', 'appr-active', 'scope-2', '[]', ?3, ?4, '[]', '[]', ?2, ?5)",
            rusqlite::params![id, status, budget, rate, NOW2],
        )
    };
    insert_run("run-7", "running", 200, 5).unwrap();
    insert_run("run-13", "completed", 1000, 20).unwrap();
    assert!(insert_run("run-bad-budget", "running", 0, 5).is_err());
    assert!(insert_run("run-bad-budget2", "running", 1001, 5).is_err());
    assert!(insert_run("run-bad-rate", "running", 10, 21).is_err());
    assert!(insert_run("run-bad-status", "interrupted", 10, 5).is_err());
    // Restart recovery marks live-looking runs failed/interrupted (no auto resume).
    let recovered = duyarga_store::repos::active::recover_running(&conn, NOW2).unwrap();
    assert_eq!(recovered, 1);
    let run = duyarga_store::repos::active::get_run(&conn, "run-7").unwrap().unwrap();
    assert_eq!(run.status, "failed");
    assert_eq!(run.stop_reason.as_deref(), Some("interrupted"));
    assert!(run.finished_at.is_some());

    conn.execute(
        "INSERT INTO active_test_requests (id, run_id, seq, check_class, method, url, host,
                                           request_summary_json, created_at)
         VALUES ('req-7', 'run-7', 1, 'security_headers_config', 'GET', 'https://a.example/', 'a.example', '{}', ?1)",
        rusqlite::params![NOW2],
    )
    .unwrap();
    let bad_method = conn.execute(
        "INSERT INTO active_test_requests (id, run_id, seq, check_class, method, url, host,
                                           request_summary_json, created_at)
         VALUES ('req-bad', 'run-7', 2, 'security_headers_config', 'POST', 'https://a.example/', 'a.example', '{}', ?1)",
        rusqlite::params![NOW2],
    );
    assert!(bad_method.is_err(), "POST is not an allowed active-test method");
    conn.execute(
        "INSERT INTO active_test_evidence (id, run_id, request_id, finding_id, check_class, summary,
                                           reproduction_steps_json, created_at)
         VALUES ('ev-7', 'run-7', 'req-7', 'f-7', 'security_headers_config', 's', '[]', ?1)",
        rusqlite::params![NOW2],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO active_test_evidence (id, run_id, request_id, finding_id, check_class, summary,
                                               reproduction_steps_json, created_at)
             VALUES ('ev-dup', 'run-7', 'req-7', 'f-7', 'security_headers_config', 's', '[]', ?1)",
            rusqlite::params![NOW2],
        )
        .is_err(), "one evidence row per finding");
    // Deleting the session cascades to active runs (and keeps the authorization record).
    conn.execute("DELETE FROM sessions WHERE id = 'sess-7'", []).unwrap();
    let runs_left: i64 = conn.query_row("SELECT COUNT(*) FROM active_runs", [], |r| r.get(0)).unwrap();
    assert_eq!(runs_left, 0, "active_runs cascade with the session");
    let auth_left: i64 = conn.query_row("SELECT COUNT(*) FROM authorizations", [], |r| r.get(0)).unwrap();
    assert_eq!(auth_left, 1, "the written authorization record is preserved (gate decision #10)");
}

#[test]
fn migration_0008_adds_test_runs_and_results_with_constraints_and_recovery() {
    use duyarga_store::repos::tests as tests_repo;

    let dir = temp_dir("round7-migration-0008");
    let path = dir.join("duyarga.db");

    // Build a schema-7 database (migrations 1..=7, the state shipped before #13/#15).
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..7], NOW).unwrap();
        assert_eq!(db.schema_version(), 7);
        let conn = db.conn();
        insert_workspace(&conn, "ws-8", "C:/work/r8");
        insert_session(&conn, "sess-8", "ws-8");
        insert_scan(&conn, "scan-8", "sess-8", "ws-8", NOW);
    }

    // Upgrade to the latest schema: migration 0008 applies on the schema-7 DB
    // (and 0009/0010 apply on top; the 0008 tables/constraints stay as asserted).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();

    // A run row starts as running with zero totals.
    tests_repo::insert_run(
        &conn,
        &NewTestRunRow {
            id: "run-8",
            session_id: "sess-8",
            workspace_id: "ws-8",
            framework: "dotnet",
            target: Some("tests/Siparis.Tests/Siparis.Tests.csproj"),
            filter: None,
            trigger: "manual",
            started_at: NOW,
            created_at: NOW,
        },
    )
    .unwrap();
    let run = tests_repo::get_run(&conn, "run-8").unwrap().expect("run row exists");
    assert_eq!(run.status, "running");
    assert_eq!(run.totals_total, 0);
    assert_eq!(run.framework, "dotnet");
    assert_eq!(run.target.as_deref(), Some("tests/Siparis.Tests/Siparis.Tests.csproj"));

    // CHECK constraints: framework, status and result status are closed sets.
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, started_at, created_at)
             VALUES ('bad-fw', 'sess-8', 'ws-8', 'java', 'running', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, started_at, created_at)
             VALUES ('bad-status', 'sess-8', 'ws-8', 'angular', 'interrupted', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, totals_passed, started_at, created_at)
             VALUES ('bad-total', 'sess-8', 'ws-8', 'angular', 'completed', -1, ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, created_at)
             VALUES ('bad-outcome', 'run-8', 'k', 'n', 'dotnet', 'error', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, remaining_steps_json, created_at)
             VALUES ('bad-json', 'run-8', 'k', 'n', 'dotnet', 'failed', 'not-json', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());

    // Results are inserted; UNIQUE(run_id, test_key) rejects duplicates.
    tests_repo::insert_results(
        &conn,
        &[
            NewTestResultRow {
                id: "res-8-pass",
                run_id: "run-8",
                test_key: "Siparis.Tests.OrderTests.Creates",
                name: "Siparis.Tests.OrderTests.Creates",
                framework: "dotnet",
                status: "passed",
                duration_ms: Some(5),
                failure_message: None,
                location_file: None,
                location_line: None,
                stack_trace: None,
                remaining_steps_json: None,
                screenshot_path: None,
                output_excerpt: None,
                is_generated: false,
                created_at: NOW2,
            },
            NewTestResultRow {
                id: "res-8-fail",
                run_id: "run-8",
                test_key: "Siparis.Tests.OrderTests.Imports",
                name: "Siparis.Tests.OrderTests.Imports",
                framework: "dotnet",
                status: "failed",
                duration_ms: Some(12),
                failure_message: Some("Assert.Equal() Failure"),
                location_file: Some("tests/Siparis.Tests/OrderTests.cs"),
                location_line: Some(42),
                stack_trace: Some("at ... in tests/Siparis.Tests/OrderTests.cs:line 42"),
                remaining_steps_json: None,
                screenshot_path: None,
                output_excerpt: None,
                is_generated: false,
                created_at: NOW2,
            },
            NewTestResultRow {
                id: "res-8-skip",
                run_id: "run-8",
                test_key: "Siparis.Tests.OrderTests.Pending",
                name: "Siparis.Tests.OrderTests.Pending",
                framework: "dotnet",
                status: "skipped",
                duration_ms: None,
                failure_message: None,
                location_file: None,
                location_line: None,
                stack_trace: None,
                remaining_steps_json: None,
                screenshot_path: None,
                output_excerpt: None,
                is_generated: false,
                created_at: NOW2,
            },
        ],
    )
    .unwrap();
    assert!(tests_repo::insert_results(
        &conn,
        &[NewTestResultRow {
            id: "res-8-dup",
            run_id: "run-8",
            test_key: "Siparis.Tests.OrderTests.Creates",
            name: "dup",
            framework: "dotnet",
            status: "passed",
            duration_ms: None,
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            is_generated: false,
            created_at: NOW2,
        }],
    )
    .is_err());

    // Result order: failed -> skipped -> passed, then name.
    let ordered = tests_repo::results_for_run(&conn, "run-8").unwrap();
    let statuses: Vec<&str> = ordered.iter().map(|r| r.status.as_str()).collect();
    assert_eq!(statuses, vec!["failed", "skipped", "passed"]);

    // Cursor pagination with limit 1 walks failed -> skipped -> passed to the end.
    let mut collected: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let (rows, next) = tests_repo::results_page(&conn, "run-8", None, 1, cursor.as_deref()).unwrap();
        pages += 1;
        collected.extend(rows.iter().map(|r| r.id.clone()));
        match next {
            Some(c) => cursor = Some(c),
            None => break,
        }
        assert!(pages < 10, "pagination must terminate");
    }
    assert_eq!(pages, 3);
    assert_eq!(collected, vec!["res-8-fail", "res-8-skip", "res-8-pass"]);
    // Invalid cursor is an invalid-data error (mapped to INVALID_PARAMS by the core).
    let bad = tests_repo::results_page(&conn, "run-8", None, 10, Some("!!!bad!!!")).unwrap_err();
    assert_eq!(bad.kind, StoreErrorKind::InvalidData);
    // Outcome filter.
    let failed_only = tests_repo::results_for_run_filtered(&conn, "run-8", Some(&["failed".to_string()])).unwrap();
    assert_eq!(failed_only.len(), 1);
    assert_eq!(failed_only[0].id, "res-8-fail");

    // finish_run moves running -> completed with totals; a second finish is a no-op.
    assert!(tests_repo::finish_run(
        &conn,
        "run-8",
        "completed",
        (1, 1, 1, 3),
        NOW2,
        Some(1200),
        None,
        None,
    )
    .unwrap());
    assert!(!tests_repo::finish_run(&conn, "run-8", "failed", (0, 0, 0, 0), NOW2, None, None, None).unwrap());
    let done = tests_repo::get_run(&conn, "run-8").unwrap().unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!((done.totals_passed, done.totals_failed, done.totals_skipped, done.totals_total), (1, 1, 1, 3));
    assert_eq!(done.duration_ms, Some(1200));

    // History is newest first and filterable by framework.
    tests_repo::insert_run(
        &conn,
        &NewTestRunRow {
            id: "run-8b",
            session_id: "sess-8",
            workspace_id: "ws-8",
            framework: "angular",
            target: Some("siparis-app"),
            filter: Some("orders"),
            trigger: "manual",
            started_at: NOW2,
            created_at: NOW2,
        },
    )
    .unwrap();
    let history = tests_repo::list_history(&conn, None, 10).unwrap();
    assert_eq!(history.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["run-8b", "run-8"]);
    let angular_only = tests_repo::list_history(&conn, Some("angular"), 10).unwrap();
    assert_eq!(angular_only.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["run-8b"]);
    assert_eq!(angular_only[0].filter.as_deref(), Some("orders"));

    // Cancel is idempotent: running -> cancelled, terminal runs are untouched.
    assert!(tests_repo::mark_cancelled(&conn, "run-8b", NOW2).unwrap());
    assert!(!tests_repo::mark_cancelled(&conn, "run-8b", NOW2).unwrap());
    assert!(!tests_repo::mark_cancelled(&conn, "run-8", NOW2).unwrap(), "completed run is not cancelled");
    // finalize_cancelled only fills a cancelled row.
    assert!(tests_repo::finalize_cancelled(&conn, "run-8b", (2, 0, 0, 2), NOW2, Some(300)).unwrap());
    assert!(!tests_repo::finalize_cancelled(&conn, "run-8", (9, 9, 9, 27), NOW2, None).unwrap());
    let cancelled = tests_repo::get_run(&conn, "run-8b").unwrap().unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.totals_total, 2);

    // Startup recovery: a run left `running` becomes `crashed`/`APP_RESTARTED`, results stay.
    tests_repo::insert_run(
        &conn,
        &NewTestRunRow {
            id: "run-8c",
            session_id: "sess-8",
            workspace_id: "ws-8",
            framework: "dotnet",
            target: None,
            filter: None,
            trigger: "manual",
            started_at: NOW2,
            created_at: NOW2,
        },
    )
    .unwrap();
    let recovered = tests_repo::recover_running(&conn, NOW2).unwrap();
    assert_eq!(recovered, 1);
    let crashed = tests_repo::get_run(&conn, "run-8c").unwrap().unwrap();
    assert_eq!(crashed.status, "crashed");
    assert_eq!(crashed.error_code.as_deref(), Some("APP_RESTARTED"));
    assert!(crashed.finished_at.is_some());

    // Session delete cascades to runs and results; the workspace is RESTRICT.
    conn.execute("DELETE FROM sessions WHERE id = 'sess-8'", []).unwrap();
    let runs_left: i64 = conn.query_row("SELECT COUNT(*) FROM test_runs", [], |r| r.get(0)).unwrap();
    let results_left: i64 = conn.query_row("SELECT COUNT(*) FROM test_results", [], |r| r.get(0)).unwrap();
    assert_eq!(runs_left, 0, "test_runs cascade with the session");
    assert_eq!(results_left, 0, "test_results cascade with the run");
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, started_at, created_at)
             VALUES ('bad-fk', '0193b7c4-0000-7000-8000-000000000000', 'ws-8', 'dotnet', 'running', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
}

#[test]
fn migration_0009_adds_generated_tests_and_test_fix_columns_preserving_rows() {
    use duyarga_store::repos::{
        ai as ai_repo, approvals as approvals_repo, decisions as decisions_repo,
        fixes as fixes_repo, generated as generated_repo, snapshots as snapshots_repo,
        tests as tests_repo,
    };

    let dir = temp_dir("round8-migration-0009");
    let path = dir.join("duyarga.db");

    // Build a schema-8 database with rows that reference ai_calls/approvals.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..8], NOW).unwrap();
        assert_eq!(db.schema_version(), 8);
        let conn = db.conn();
        insert_workspace(&conn, "ws-9", "C:/work/r9");
        insert_session(&conn, "sess-9", "ws-9");
        insert_scan(&conn, "scan-9", "sess-9", "ws-9", NOW);
        findings::insert_many(
            &conn,
            &[finding(
                "f-9",
                "sess-9",
                "ws-9",
                "scan-9",
                Origin::Code,
                Severity::High,
                "fp-9",
                Some("src/A.cs"),
                None,
            )],
            NOW,
        )
        .unwrap();
        ai_repo::insert_call(
            &conn,
            &NewAiCallRow {
                id: "call-9",
                session_id: Some("sess-9"),
                workspace_id: Some("ws-9"),
                provider: "openai",
                model: "gpt-4o-mini",
                base_url: None,
                purpose: "finding_fix",
                linked_entity_type: Some("finding"),
                linked_entity_id: Some("f-9"),
                context_manifest_json: "{}",
                context_hash: "hash-9",
                context_bytes: 2,
                status: "awaiting_approval",
                decided_at: None,
                decided_by: None,
                client_request_id: None,
                created_at: NOW,
            },
        )
        .unwrap();
        approvals_repo::insert(
            &conn,
            &NewApprovalRow {
                id: "ap-9",
                session_id: Some("sess-9"),
                kind: "fix_apply",
                subject_type: "fix",
                subject_id: "fix-9",
                payload_json: "{\"fix_id\":\"fix-9\"}",
                payload_hash: "h9",
                confirmations_json: None,
                client_request_id: None,
                requested_at: NOW,
            },
        )
        .unwrap();
        // Schema-8 column sets for the rebuilt/altered tables.
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, origin, ai_call_id, state, base_manifest_json,
                                files_json, diff_json, summary_added, summary_removed, guard_result,
                                touches_tests, test_expectation_changed, approval_id, created_at)
             VALUES ('fix-9', 'sess-9', 'f-9', 'ai_solve', 'call-9', 'proposed', '[]', '[]', '{}', 0, 0,
                     'ok', 0, 0, 'ap-9', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        decisions_repo::insert(
            &conn,
            &NewDecisionRow {
                id: "dec-9",
                finding_id: "f-9",
                session_id: "sess-9",
                option: "solve",
                status_before: FindingStatus::Open,
                status_after: FindingStatus::Open,
                user_note: None,
                own_proposal_text: None,
                ai_call_id: Some("call-9"),
                fix_id: Some("fix-9"),
                approval_id: Some("ap-9"),
                rescan_scan_id: None,
                outcome: Some("not_applicable"),
                is_bulk: false,
                decided_by: "yerel kullanıcı",
                decided_at: NOW,
                client_request_id: None,
            },
        )
        .unwrap();
        conn.execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, target, filter, status,
                                     totals_passed, totals_failed, totals_skipped, totals_total,
                                     started_at, created_at)
             VALUES ('run-9', 'sess-9', 'ws-9', 'dotnet', 'tests/T/T.csproj', NULL, 'completed',
                     1, 0, 0, 1, ?1, ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, created_at)
             VALUES ('res-9', 'run-9', 'T.Pass', 'T.Pass', 'dotnet', 'passed', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
    }

    // Upgrade to schema 10 (migration 0009 rebuilds ai_calls/approvals with FKs off;
    // 0010 extends the test framework CHECKs).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");

    // Existing rows survived; links into ai_calls/approvals were not nulled.
    let call = ai_repo::get_call(&conn, "call-9").unwrap().expect("ai_calls row preserved");
    assert_eq!(call.status, "awaiting_approval");
    let fix = fixes_repo::get(&conn, "fix-9").unwrap().unwrap();
    assert_eq!(fix.ai_call_id.as_deref(), Some("call-9"));
    assert_eq!(fix.approval_id.as_deref(), Some("ap-9"));
    assert!(fix.root_cause.is_none());
    assert!(fix.rerun_run_id.is_none());
    assert!(fix.rerun_outcome.is_none());
    let dec_call: Option<String> = conn
        .query_row("SELECT ai_call_id FROM finding_decisions WHERE id = 'dec-9'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(dec_call.as_deref(), Some("call-9"), "finding_decisions.ai_call_id must survive");
    let run = tests_repo::get_run(&conn, "run-9").unwrap().unwrap();
    assert_eq!(run.trigger, "manual", "existing runs default to the manual trigger");
    let res = tests_repo::get_result(&conn, "res-9").unwrap().unwrap();
    assert!(!res.is_generated, "existing results are not generated");

    // Extended CHECK vocabularies.
    conn.execute(
        "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose, context_manifest_json,
                               context_hash, context_bytes, status, created_at)
         VALUES ('gen-call', 'sess-9', 'ws-9', 'openai', 'gpt-4o-mini', 'generate_tests', '{}', 'h', 2,
                 'awaiting_approval', ?1)",
        rusqlite::params![NOW],
    )
    .expect("ai_calls.purpose accepts generate_tests (and still test_fix)");
    conn.execute(
        "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose, context_manifest_json,
                               context_hash, context_bytes, status, created_at)
         VALUES ('test-fix-call', 'sess-9', 'ws-9', 'openai', 'gpt-4o-mini', 'test_fix', '{}', 'h', 2,
                 'awaiting_approval', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose, context_manifest_json,
                                   context_hash, context_bytes, status, created_at)
             VALUES ('bad-purpose', 'sess-9', 'ws-9', 'openai', 'm', 'unknown_purpose', '{}', 'h', 2,
                     'awaiting_approval', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    approvals_repo::insert(
        &conn,
        &NewApprovalRow {
            id: "ap-gen",
            session_id: Some("sess-9"),
            kind: "test_write",
            subject_type: "generated_test",
            subject_id: "gen-1",
            payload_json: "{}",
            payload_hash: "h",
            confirmations_json: None,
            client_request_id: None,
            requested_at: NOW,
        },
    )
    .expect("approvals.kind accepts test_write");

    // generated_tests repository + state machine.
    generated_repo::insert(
        &conn,
        &NewGeneratedTestRow {
            id: "gen-1",
            session_id: "sess-9",
            workspace_id: "ws-9",
            target: "dotnet",
            ai_call_id: Some("gen-call"),
            selection_json: r#"{"modules":[{"name":"SiparisService"}]}"#,
            files_json: "[]",
            state: "proposed",
            guard_result: "ok",
            test_expectation_changed: false,
            expectation_change_files_json: "[]",
            created_at: NOW,
        },
    )
    .unwrap();
    let gen = generated_repo::get(&conn, "gen-1").unwrap().unwrap();
    assert_eq!(gen.state, "proposed");
    assert_eq!(gen.workspace_id, "ws-9");
    assert!(!gen.test_expectation_changed);
    assert!(generated_repo::set_approval(&conn, "gen-1", "ap-gen").unwrap());
    snapshots_repo::insert(
        &conn,
        &NewSnapshotRow {
            id: "snap-9",
            session_id: "sess-9",
            workspace_id: "ws-9",
            purpose: "test_write",
            ref_id: "gen-1",
            dir_path: "snapshots/snap-9",
            manifest_json: "[]",
            file_count: 0,
            bytes: 0,
            created_at: NOW,
        },
    )
    .unwrap();
    assert!(generated_repo::mark_approved_written(&conn, "gen-1", "ap-gen", "snap-9", NOW2).unwrap());
    assert!(!generated_repo::mark_rejected(&conn, "gen-1").unwrap(), "approved_written is terminal");
    assert!(!generated_repo::mark_failed(&conn, "gen-1").unwrap());
    assert!(generated_repo::set_run(&conn, "gen-1", "run-9").unwrap());
    let gen = generated_repo::get(&conn, "gen-1").unwrap().unwrap();
    assert_eq!(gen.state, "approved_written");
    assert_eq!(gen.snapshot_id.as_deref(), Some("snap-9"));
    assert_eq!(gen.run_id.as_deref(), Some("run-9"));
    assert_eq!(generated_repo::list_for_session(&conn, "sess-9").unwrap().len(), 1);

    // generated_tests CHECKs: state and target are closed vocabularies.
    assert!(conn
        .execute(
            "INSERT INTO generated_tests (id, session_id, workspace_id, target, selection_json, files_json, state, created_at)
             VALUES ('gen-bad-state', 'sess-9', 'ws-9', 'dotnet', '{}', '[]', 'done', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO generated_tests (id, session_id, workspace_id, target, selection_json, files_json, state, created_at)
             VALUES ('gen-bad-target', 'sess-9', 'ws-9', 'angular', '{}', '[]', 'proposed', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());

    // test_runs.trigger accepts generated_tests / fix_rerun, rejects unknown values.
    conn.execute(
        "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, \"trigger\", started_at, created_at)
         VALUES ('run-gen', 'sess-9', 'ws-9', 'dotnet', 'running', 'generated_tests', ?1, ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, \"trigger\", started_at, created_at)
         VALUES ('run-rerun', 'sess-9', 'ws-9', 'dotnet', 'running', 'fix_rerun', ?1, ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, \"trigger\", started_at, created_at)
             VALUES ('run-bad-trigger', 'sess-9', 'ws-9', 'dotnet', 'running', 'scheduled', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());

    // fixes.rerun_outcome CHECK + accepted values.
    assert!(conn
        .execute("UPDATE fixes SET rerun_outcome = 'error' WHERE id = 'fix-9'", [])
        .is_err());
    conn.execute("UPDATE fixes SET rerun_outcome = 'passed', rerun_run_id = 'run-rerun' WHERE id = 'fix-9'", [])
        .unwrap();
    let fix = fixes_repo::get(&conn, "fix-9").unwrap().unwrap();
    assert_eq!(fix.rerun_outcome.as_deref(), Some("passed"));
    assert_eq!(fix.rerun_run_id.as_deref(), Some("run-rerun"));

    // Session delete cascades new rows; workspace stays RESTRICT.
    conn.execute("DELETE FROM sessions WHERE id = 'sess-9'", []).unwrap();
    assert!(generated_repo::get(&conn, "gen-1").unwrap().is_none(), "generated_tests cascade with the session");
    assert!(ai_repo::get_call(&conn, "gen-call").unwrap().is_none());
    insert_session(&conn, "sess-keep", "ws-9");
    assert!(
        conn.execute("DELETE FROM workspaces WHERE id = 'ws-9'", []).is_err(),
        "workspace stays RESTRICT while any session references it"
    );
}

#[test]
fn migration_0010_extends_test_framework_checks_and_preserves_runs_results_and_links() {
    use duyarga_store::repos::{generated as generated_repo, tests as tests_repo};

    let dir = temp_dir("round9-migration-0010");
    let path = dir.join("duyarga.db");

    // Build a schema-9 database (migrations 1..=9) with a completed run, its
    // results (including the e2e evidence columns), a written generated test
    // and a test fix whose rerun points at the run.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..9], NOW).unwrap();
        assert_eq!(db.schema_version(), 9);
        let conn = db.conn();
        insert_workspace(&conn, "ws-10", "C:/work/r10");
        insert_session(&conn, "sess-10", "ws-10");
        conn.execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, target, filter, \"trigger\", status,
                                    totals_passed, totals_failed, totals_skipped, totals_total,
                                    started_at, finished_at, duration_ms, created_at)
             VALUES ('run-10', 'sess-10', 'ws-10', 'angular', 'orders', 'siparis', 'manual', 'completed',
                     1, 1, 1, 3, ?1, ?1, 42, ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, duration_ms,
                                       failure_message, location_file, location_line, stack_trace,
                                       remaining_steps_json, screenshot_path, output_excerpt, created_at,
                                       is_generated)
             VALUES ('res-10-pass', 'run-10', 'src/a.spec.ts > A passes', 'A passes', 'angular', 'passed', 5,
                     NULL, NULL, NULL, NULL, NULL, NULL, NULL, ?1, 1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, duration_ms,
                                       failure_message, location_file, location_line, stack_trace,
                                       remaining_steps_json, screenshot_path, output_excerpt, created_at,
                                       is_generated)
             VALUES ('res-10-fail', 'run-10', 'src/a.spec.ts > A fails', 'A fails', 'angular', 'failed', 7,
                     'boom', 'src/a.spec.ts', 12, 'Error: boom', '[\"step one\"]', 'shots/a.png', 'tail', ?1, 1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO generated_tests (id, session_id, workspace_id, target, selection_json, files_json,
                                          state, guard_result, test_expectation_changed,
                                          expectation_change_files_json, run_id, created_at, written_at)
             VALUES ('gen-10', 'sess-10', 'ws-10', 'angular_e2e', '{}', '[]', 'approved_written', 'ok', 0,
                     '[]', 'run-10', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, test_result_id, origin, state, base_manifest_json,
                                files_json, diff_json, summary_added, summary_removed, guard_result,
                                touches_tests, test_expectation_changed, rerun_run_id, rerun_outcome,
                                created_at)
             VALUES ('fix-10', 'sess-10', NULL, 'res-10-fail', 'ai_test_fix', 'applied', '[]', '[]', '{}',
                     0, 0, 'ok', 0, 0, 'run-10', 'failed', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
    }

    // Upgrade to schema 10 (migration 0010 rebuilds both test tables with the
    // `angular_e2e` framework value and FKs off + foreign_key_check).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");
    let fk_violations: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk_violations, 0, "foreign_key_check is clean after 0010");

    // Existing rows and every column survived byte-for-byte.
    let run = tests_repo::get_run(&conn, "run-10").unwrap().expect("run preserved");
    assert_eq!(run.framework, "angular");
    assert_eq!(run.target.as_deref(), Some("orders"));
    assert_eq!(run.filter.as_deref(), Some("siparis"));
    assert_eq!(run.trigger, "manual");
    assert_eq!(run.status, "completed");
    assert_eq!((run.totals_passed, run.totals_failed, run.totals_skipped, run.totals_total), (1, 1, 1, 3));
    assert_eq!(run.duration_ms, Some(42));
    let results = tests_repo::results_for_run(&conn, "run-10").unwrap();
    assert_eq!(results.len(), 2);
    let failed = results.iter().find(|r| r.id == "res-10-fail").unwrap();
    assert_eq!(failed.framework, "angular");
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.failure_message.as_deref(), Some("boom"));
    assert_eq!(failed.location_file.as_deref(), Some("src/a.spec.ts"));
    assert_eq!(failed.location_line, Some(12));
    assert_eq!(failed.stack_trace.as_deref(), Some("Error: boom"));
    assert_eq!(failed.remaining_steps_json.as_deref(), Some("[\"step one\"]"));
    assert_eq!(failed.screenshot_path.as_deref(), Some("shots/a.png"));
    assert_eq!(failed.output_excerpt.as_deref(), Some("tail"));
    assert!(failed.is_generated);
    let passed = results.iter().find(|r| r.id == "res-10-pass").unwrap();
    assert_eq!(passed.status, "passed");
    assert_eq!(passed.duration_ms, Some(5));
    assert!(passed.is_generated);
    let gen = generated_repo::get(&conn, "gen-10").unwrap().unwrap();
    assert_eq!(gen.run_id.as_deref(), Some("run-10"), "generated_tests.run_id was not nulled");
    let fix_run: Option<String> = conn
        .query_row("SELECT rerun_run_id FROM fixes WHERE id = 'fix-10'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fix_run.as_deref(), Some("run-10"), "fixes.rerun_run_id was not nulled");

    // FK definitions in other tables still point at `test_runs` (the rebuilt name).
    let fk_tables = |table: &str| -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare(&format!("PRAGMA foreign_key_list({table})"))
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(3)?, r.get::<_, String>(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect::<Vec<_>>();
        rows
    };
    assert!(fk_tables("test_results").contains(&("run_id".into(), "test_runs".into())));
    assert!(fk_tables("generated_tests").contains(&("run_id".into(), "test_runs".into())));
    assert!(fk_tables("fixes").contains(&("rerun_run_id".into(), "test_runs".into())));

    // Extended CHECK vocabularies: angular_e2e is accepted for runs and results.
    conn.execute(
        "INSERT INTO test_runs (id, session_id, workspace_id, framework, target, \"trigger\", status,
                                started_at, created_at)
         VALUES ('run-10-e2e', 'sess-10', 'ws-10', 'angular_e2e', 'playwright.config.ts', 'generated_tests',
                 'running', ?1, ?1)",
        rusqlite::params![NOW],
    )
    .expect("test_runs.framework accepts angular_e2e");
    conn.execute(
        "INSERT INTO test_results (id, run_id, test_key, name, framework, status, remaining_steps_json,
                                   screenshot_path, output_excerpt, created_at, is_generated)
         VALUES ('res-10-e2e', 'run-10-e2e', 'e2e/a.spec.ts > A', 'A', 'angular_e2e', 'failed',
                 '[\"adim bir\"]', 'shots/res-10-e2e.png', 'out', ?1, 1)",
        rusqlite::params![NOW],
    )
    .expect("test_results.framework accepts angular_e2e");
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, started_at, created_at)
             VALUES ('bad-fw', 'sess-10', 'ws-10', 'dotnet-e2e', 'running', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, created_at)
             VALUES ('bad-fw', 'run-10-e2e', 'k', 'n', 'playwright', 'passed', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, remaining_steps_json, created_at)
             VALUES ('bad-json', 'run-10-e2e', 'k', 'n', 'angular_e2e', 'failed', 'not-json', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, created_at)
             VALUES ('dup-key', 'run-10', 'src/a.spec.ts > A fails', 'dup', 'angular', 'failed', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "UNIQUE(run_id, test_key) still enforced after the rebuild");

    // Deleting the run cascades results and nulls the soft links (FKs work).
    conn.execute("DELETE FROM test_runs WHERE id = 'run-10'", []).unwrap();
    assert_eq!(tests_repo::results_for_run(&conn, "run-10").unwrap().len(), 0, "results cascade");
    let gen = generated_repo::get(&conn, "gen-10").unwrap().unwrap();
    assert_eq!(gen.run_id, None, "generated_tests.run_id is set NULL when the run is deleted");
    let fix_run: Option<String> = conn
        .query_row("SELECT rerun_run_id FROM fixes WHERE id = 'fix-10'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fix_run, None, "fixes.rerun_run_id is set NULL when the run is deleted");
    // The e2e run and its result stay for the session cascade test.
    assert_eq!(tests_repo::results_for_run(&conn, "run-10-e2e").unwrap().len(), 1);
    conn.execute("DELETE FROM sessions WHERE id = 'sess-10'", []).unwrap();
    let runs_left: i64 = conn.query_row("SELECT COUNT(*) FROM test_runs", [], |r| r.get(0)).unwrap();
    let results_left: i64 = conn.query_row("SELECT COUNT(*) FROM test_results", [], |r| r.get(0)).unwrap();
    assert_eq!(runs_left, 0);
    assert_eq!(results_left, 0);
    assert!(conn.execute("DELETE FROM workspaces WHERE id = 'ws-10'", []).is_ok());
}

#[test]
fn migration_11_packages_updates_preserves_schema_10_rows_and_extends_checks() {
    let dir = temp_dir("mig11");
    let path = dir.join("duyarga.db");

    // Build a schema-10 database (migrations 1..=10) with rows in every table
    // whose CHECKs are extended by 0011 (ai_calls, approvals, fixes) plus a
    // snapshot and an approval-referenced fix.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..10], NOW).unwrap();
        assert_eq!(db.schema_version(), 10);
        let conn = db.conn();
        insert_workspace(&conn, "ws-11", "C:/work/r11");
        insert_session(&conn, "sess-11", "ws-11");
        conn.execute(
            "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose,
                                   linked_entity_type, linked_entity_id, context_manifest_json,
                                   context_hash, context_bytes, status, created_at)
             VALUES ('call-11', 'sess-11', 'ws-11', 'openai', 'gpt-4o-mini', 'test_fix', 'test_result',
                     'res-1', '{}', 'h', 2, 'succeeded', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, status,
                                    payload_json, payload_hash, requested_at)
             VALUES ('ap-11', 'sess-11', 'test_write', 'generated_test', 'gen-1', 'pending', '{}', 'ph', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO snapshots (id, session_id, workspace_id, purpose, ref_id, dir_path,
                                    manifest_json, file_count, bytes, state, created_at)
             VALUES ('snap-11', 'sess-11', 'ws-11', 'fix_apply', 'fix-11', 'snapshots/snap-11', '[]', 0, 0,
                     'available', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, origin, ai_call_id, state,
                                base_manifest_json, files_json, diff_json, approval_id, snapshot_id,
                                created_at)
             VALUES ('fix-11', 'sess-11', NULL, 'ai_test_fix', 'call-11', 'applied', '[]', '[]', '{}',
                     'ap-11', 'snap-11', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        // Pre-0011 CHECKs reject the new values.
        assert!(conn
            .execute(
                "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose,
                                       context_manifest_json, context_hash, context_bytes, created_at)
                 VALUES ('call-x', 'sess-11', 'ws-11', 'openai', 'm', 'update_fix', '{}', 'h', 2, ?1)",
                rusqlite::params![NOW],
            )
            .is_err());
        assert!(conn
            .execute(
                "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                        payload_hash, requested_at)
                 VALUES ('ap-x', 'sess-11', 'update_fix_apply', 'fix', 'fix-11', '{}', 'ph', ?1)",
                rusqlite::params![NOW],
            )
            .is_err());
    }

    // Upgrade to schema 11 (0011 rebuilds ai_calls/approvals with FKs off and
    // adds the packages tables).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");
    let fk_violations: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk_violations, 0, "foreign_key_check is clean after 0011");

    // Existing rows survive byte-for-byte and FKs are intact.
    let call = duyarga_store::repos::ai::get_call(&conn, "call-11").unwrap().unwrap();
    assert_eq!(call.purpose, "test_fix");
    assert_eq!(call.status, "succeeded");
    let fix = duyarga_store::repos::fixes::get(&conn, "fix-11").unwrap().unwrap();
    assert_eq!(fix.ai_call_id.as_deref(), Some("call-11"), "fixes.ai_call_id was not nulled");
    assert_eq!(fix.approval_id.as_deref(), Some("ap-11"));
    assert_eq!(fix.snapshot_id.as_deref(), Some("snap-11"));
    assert_eq!(fix.origin, "ai_test_fix");
    let ap = duyarga_store::repos::approvals::get(&conn, "ap-11").unwrap().unwrap();
    assert_eq!(ap.kind, "test_write");
    assert_eq!(ap.status, "pending");

    // Extended CHECK vocabularies.
    conn.execute(
        "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, purpose,
                               linked_entity_type, linked_entity_id, context_manifest_json,
                               context_hash, context_bytes, created_at)
         VALUES ('call-11-u', 'sess-11', 'ws-11', 'openai', 'gpt-4o-mini', 'update_fix', 'update',
                 'upd-11', '{}', 'h', 2, ?1)",
        rusqlite::params![NOW],
    )
    .expect("ai_calls.purpose accepts update_fix");
    conn.execute(
        "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                payload_hash, requested_at)
         VALUES ('ap-11-u', 'sess-11', 'package_update', 'update', 'upd-11', '{}', 'ph', ?1)",
        rusqlite::params![NOW],
    )
    .expect("approvals.kind accepts package_update");
    conn.execute(
        "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                payload_hash, requested_at)
         VALUES ('ap-11-f', 'sess-11', 'update_fix_apply', 'fix', 'fix-11', '{}', 'ph', ?1)",
        rusqlite::params![NOW],
    )
    .expect("approvals.kind accepts update_fix_apply");
    assert!(conn
        .execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                    payload_hash, requested_at)
             VALUES ('ap-11-bad', 'sess-11', 'nope', 'fix', 'fix-11', '{}', 'ph', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());

    // New packages tables enforce their vocabularies and FKs.
    conn.execute(
        "INSERT INTO package_inventories (id, session_id, workspace_id, state, created_at)
         VALUES ('inv-11', 'sess-11', 'ws-11', 'complete', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO package_inventories (id, session_id, workspace_id, state, created_at)
             VALUES ('inv-bad', 'sess-11', 'ws-11', 'weird', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    conn.execute(
        "INSERT INTO inventory_items (id, inventory_id, ecosystem, name, installed_version,
                                      latest_source, update_type, is_direct, is_dev, is_outdated,
                                      advisory_count, knowledge)
         VALUES ('item-11', 'inv-11', 'nuget', 'Newtonsoft.Json', '12.0.3', 'registry', 'major', 1, 0, 1, 0, 'unknown')",
        [],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO inventory_items (id, inventory_id, ecosystem, name)
             VALUES ('item-bad', 'inv-11', 'pypi', 'x')",
            [],
        )
        .is_err());
    conn.execute(
        "INSERT INTO package_advisories (id, inventory_item_id, osv_id, aliases_json, cve_ids_json,
                                         severity, kb_snapshot_version, knowledge)
         VALUES ('adv-11', 'item-11', 'GHSA-x', '[]', '[\"CVE-1\"]', 'high', '2026.12.21', 'known')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO update_plans (id, session_id, inventory_id, state, has_major, created_at)
         VALUES ('plan-11', 'sess-11', 'inv-11', 'proposed', 1, ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO updates (id, plan_id, session_id, inventory_id, approval_id, state, has_major,
                              items_json, created_at)
         VALUES ('upd-11', 'plan-11', 'sess-11', 'inv-11', 'ap-11-u', 'running', 1, '[]', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO update_plan_items (id, plan_id, inventory_item_id, package, ecosystem,
                                        from_version, to_version, update_type)
         VALUES ('upi-11', 'plan-11', 'item-11', 'Newtonsoft.Json', 'nuget', '12.0.3', '13.0.3', 'major')",
        [],
    )
    .unwrap();
    // Snapshots already accepted the package purposes from 0004.
    conn.execute(
        "INSERT INTO snapshots (id, session_id, workspace_id, purpose, ref_id, dir_path,
                                manifest_json, file_count, bytes, state, created_at)
         VALUES ('snap-11-u', 'sess-11', 'ws-11', 'package_update', 'upd-11', 'snapshots/snap-11-u', '[]', 0, 0,
                 'available', ?1)",
        rusqlite::params![NOW],
    )
    .expect("snapshots.purpose accepts package_update");
    conn.execute(
        "INSERT INTO snapshots (id, session_id, workspace_id, purpose, ref_id, dir_path,
                                manifest_json, file_count, bytes, state, created_at)
         VALUES ('snap-11-f', 'sess-11', 'ws-11', 'update_fix_apply', 'fix-11', 'snapshots/snap-11-f', '[]',
                 0, 0, 'available', ?1)",
        rusqlite::params![NOW],
    )
    .expect("snapshots.purpose accepts update_fix_apply");

    // Startup recovery: approved/running updates become failed/APP_RESTARTED.
    let changed = duyarga_store::repos::packages::recover_running(&conn, NOW2).unwrap();
    assert_eq!(changed, 1);
    let upd = duyarga_store::repos::packages::get_update(&conn, "upd-11").unwrap().unwrap();
    assert_eq!(upd.state, "failed");
    assert_eq!(upd.error_code.as_deref(), Some("APP_RESTARTED"));
    assert_eq!(upd.finished_at.as_deref(), Some(NOW2));

    // Deleting the session cascades through inventories/items/advisories/plans/updates.
    conn.execute("DELETE FROM sessions WHERE id = 'sess-11'", []).unwrap();
    assert!(duyarga_store::repos::packages::get_inventory(&conn, "inv-11").unwrap().is_none());
    assert!(duyarga_store::repos::packages::get_item(&conn, "item-11").unwrap().is_none());
    assert!(duyarga_store::repos::packages::list_advisories(&conn, "item-11").unwrap().is_empty());
    assert!(duyarga_store::repos::packages::get_plan(&conn, "plan-11").unwrap().is_none());
    assert!(duyarga_store::repos::packages::get_update(&conn, "upd-11").unwrap().is_none());
    // fix-11 has no session FK cascade for update_id; the fix row itself cascades via session.
    let fix_left: i64 = conn
        .query_row("SELECT COUNT(*) FROM fixes WHERE id = 'fix-11'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fix_left, 0);
}

#[test]
fn migration_12_git_ci_autoplan_preserves_schema_11_rows_and_adds_tables() {
    let dir = temp_dir("mig12");
    let path = dir.join("duyarga.db");

    // Schema-11 database (migrations 1..=11) with an existing approval row.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..11], NOW).unwrap();
        assert_eq!(db.schema_version(), 11);
        let conn = db.conn();
        insert_workspace(&conn, "ws-12", "C:/work/r12");
        insert_session(&conn, "sess-12", "ws-12");
        conn.execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, status,
                                    payload_json, payload_hash, requested_at)
             VALUES ('ap-12', 'sess-12', 'test_write', 'generated_test', 'gen-12', 'pending', '{}', 'ph', ?1)",
            rusqlite::params![NOW],
        )
        .unwrap();
        // Pre-0012 CHECKs reject the git approval kinds.
        assert!(conn
            .execute(
                "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                        payload_hash, requested_at)
                 VALUES ('ap-12-g', 'sess-12', 'git_commit', 'workspace', 'ws-12', '{}', 'ph', ?1)",
                rusqlite::params![NOW],
            )
            .is_err());
    }

    // Upgrade to the latest schema.
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");
    let fk_violations: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk_violations, 0, "foreign_key_check is clean after 0012");

    // Existing approval rows survive untouched.
    let ap = duyarga_store::repos::approvals::get(&conn, "ap-12").unwrap().unwrap();
    assert_eq!(ap.kind, "test_write");
    assert_eq!(ap.status, "pending");

    // The four git approval kinds are accepted; unknown kinds still rejected.
    for kind in ["git_branch_create", "git_commit", "git_push", "git_pr_create"] {
        conn.execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                    payload_hash, requested_at)
             VALUES (?1, 'sess-12', ?2, 'workspace', 'ws-12', '{}', 'ph', ?3)",
            rusqlite::params![format!("ap-12-{kind}"), kind, NOW],
        )
        .unwrap_or_else(|e| panic!("approval kind {kind} rejected: {e}"));
    }
    assert!(conn
        .execute(
            "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, payload_json,
                                    payload_hash, requested_at)
             VALUES ('ap-12-bad', 'sess-12', 'git_rebase', 'workspace', 'ws-12', '{}', 'ph', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());

    // git_actions: kind/status CHECKs + cascade with the session.
    conn.execute(
        "INSERT INTO git_actions (id, session_id, approval_id, kind, status, files_json, branch, remote,
                                  remote_url, commit_sha, pr_number, pr_url, output_summary, started_at, finished_at)
         VALUES ('ga-1', 'sess-12', 'ap-12-git_commit', 'commit', 'succeeded', '[\"a.cs\"]', 'feature/x', 'origin',
                 'https://github.com/o/r', 'abc1234', NULL, NULL, 'ok', ?1, ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO git_actions (id, session_id, kind, status, started_at)
             VALUES ('ga-bad', 'sess-12', 'rebase', 'succeeded', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO git_actions (id, session_id, kind, status, started_at)
             VALUES ('ga-bad2', 'sess-12', 'push', 'running', ?1)",
            rusqlite::params![NOW],
        )
        .is_err());
    conn.execute("DELETE FROM git_actions WHERE id = 'ga-1'", []).unwrap();

    // auto_plans / auto_plan_steps: UNIQUE(plan_id, ord), state CHECK, cascade.
    conn.execute(
        "INSERT INTO auto_plans (id, session_id, state, base_head_sha, created_at)
         VALUES ('plan-1', 'sess-12', 'proposed', 'abc1234', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state, error_message, result_summary)
         VALUES ('step-1', 'plan-1', 1, 'branch_create', '{}', 'awaiting_approval', NULL, NULL)",
        [],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state)
             VALUES ('step-dup', 'plan-1', 1, 'commit', '{}', 'awaiting_approval')",
            [],
        )
        .is_err(), "UNIQUE(plan_id, ord) holds");
    assert!(conn
        .execute(
            "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state)
             VALUES ('step-bad', 'plan-1', 2, 'commit', '{}', 'blocked')",
            [],
        )
        .is_err());

    // pr_records UNIQUE(workspace_id, number) + ci_polls cascade + last 100 prune.
    conn.execute(
        "INSERT INTO pr_records (id, session_id, workspace_id, git_action_id, number, url, title,
                                 head_branch, base_branch, repo_owner, repo_name, remote_name, head_sha,
                                 state, last_ci_status)
         VALUES ('pr-1', 'sess-12', 'ws-12', NULL, 7, 'https://github.com/o/r/pull/7', 'Fix',
                 'feature/x', 'main', 'o', 'r', 'origin', 'abc1234', 'open', 'unknown')",
        [],
    )
    .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO pr_records (id, session_id, workspace_id, number, url, title, head_branch, base_branch, state)
             VALUES ('pr-dup', 'sess-12', 'ws-12', 7, 'u', 't', 'h', 'b', 'open')",
            [],
        )
        .is_err());
    for i in 0..5 {
        conn.execute(
            "INSERT INTO ci_polls (id, pr_id, polled_at, overall, checks_json, error)
             VALUES (?1, 'pr-1', ?2, 'pending', '[]', NULL)",
            rusqlite::params![format!("poll-{i}"), format!("2026-12-28T10:00:0{i}.000Z")],
        )
        .unwrap();
    }
    duyarga_store::repos::git::prune_ci_polls(&conn, "pr-1", 3).unwrap();
    assert_eq!(duyarga_store::repos::git::list_ci_polls(&conn, "pr-1").unwrap().len(), 3);

    // Startup recovery: a running step becomes failed (APP_RESTARTED), later
    // awaiting steps stop, its pending approval is invalidated, plan stopped_failed.
    conn.execute(
        "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state)
         VALUES ('step-2', 'plan-1', 2, 'commit', '{}', 'running')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state)
         VALUES ('step-3', 'plan-1', 3, 'push', '{}', 'awaiting_approval')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO auto_plans (id, session_id, state, base_head_sha, created_at)
         VALUES ('plan-2', 'sess-12', 'in_progress', 'abc1234', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, state)
         VALUES ('step-r', 'plan-2', 1, 'commit', '{}', 'running')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, status, payload_json, payload_hash, requested_at)
         VALUES ('ap-step-r', 'sess-12', 'git_commit', 'auto_plan_step', 'step-r', 'pending', '{}', 'ph', ?1)",
        rusqlite::params![NOW],
    )
    .unwrap();
    let recovered = duyarga_store::repos::auto_plan::recover_running(&conn, NOW2).unwrap();
    assert_eq!(recovered, 2);
    let step2 = duyarga_store::repos::auto_plan::get_step(&conn, "step-2").unwrap().unwrap();
    assert_eq!(step2.state, "failed");
    assert!(step2.error_message.as_deref().unwrap_or("").contains("APP_RESTARTED"));
    let step3 = duyarga_store::repos::auto_plan::get_step(&conn, "step-3").unwrap().unwrap();
    assert_eq!(step3.state, "stopped");
    let plan1 = duyarga_store::repos::auto_plan::get_plan(&conn, "plan-1").unwrap().unwrap();
    assert_eq!(plan1.state, "stopped_failed");
    assert_eq!(plan1.close_reason.as_deref(), Some("app_restarted"));
    let plan2 = duyarga_store::repos::auto_plan::get_plan(&conn, "plan-2").unwrap().unwrap();
    assert_eq!(plan2.state, "stopped_failed");
    let ap_step = duyarga_store::repos::approvals::get(&conn, "ap-step-r").unwrap().unwrap();
    assert_eq!(ap_step.status, "invalidated");
    assert_eq!(ap_step.invalidated_reason.as_deref(), Some("app_restarted"));

    // Deleting the session cascades to plans, steps, PRs, polls and git actions.
    conn.execute("DELETE FROM sessions WHERE id = 'sess-12'", []).unwrap();
    let remaining: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM auto_plans) + (SELECT COUNT(*) FROM auto_plan_steps)
                  + (SELECT COUNT(*) FROM pr_records) + (SELECT COUNT(*) FROM ci_polls)
                  + (SELECT COUNT(*) FROM git_actions)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0, "session delete cascades through the module C tables");
}

#[test]
fn migration_13_d_monitoring_schema_constraints_repo_and_recovery() {
    use duyarga_contract::d_event::{
        DBrowser, DBytesQuality, DCaptureBackend, DContentVisibility, DDirection,
        DExtensionInstallState, DExtensionKind, DHostSource, DPlatform, DProtocol,
        DRecordsAction, DServiceState, DStopReason,
    };
    use duyarga_store::repos::d as d_repo;
    use duyarga_store::repos::d::DEventQuery;

    let dir = temp_dir("mig13");
    let path = dir.join("duyarga.db");

    // Schema-12 database with a granted d_activation consent.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..12], NOW).unwrap();
        assert_eq!(db.schema_version(), 12);
        let conn = db.conn();
        conn.execute(
            "INSERT INTO consents (id, kind, text_id, text_version, text_sha256, subject_label,
                                   granted, granted_at, revoked_at, related_session_id)
             VALUES ('c-act', 'd_activation', 'd_disclosure.v1', '1.0', ?1, 'yerel kullanıcı', 1, ?2, NULL, NULL)",
            rusqlite::params!["0".repeat(64), NOW],
        )
        .unwrap();
        for table in [
            "d_service_state",
            "d_monitoring_periods",
            "d_events",
            "d_extension_events",
            "d_extension_installations",
        ] {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    rusqlite::params![table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 0, "{table} must not exist before 0013");
        }
    }

    // Upgrade to schema 13.
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys stay enabled after 0013");
    let fk_violations: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk_violations, 0, "foreign_key_check is clean after 0013");

    let indexes: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index'
                 AND (name LIKE 'idx_d_events%' OR name LIKE 'idx_d_ext_events%') ORDER BY name",
            )
            .unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(
        indexes,
        vec![
            "idx_d_events_app_ts".to_string(),
            "idx_d_events_host_ts".to_string(),
            "idx_d_events_ip_ts".to_string(),
            "idx_d_events_period".to_string(),
            "idx_d_events_period_ts".to_string(),
            "idx_d_events_ts".to_string(),
            "idx_d_ext_events_period".to_string(),
            "idx_d_ext_events_ts".to_string(),
        ]
    );

    // No seed rows: state/periods/events/installations start empty.
    assert!(d_repo::get_state(&conn).unwrap().is_none());
    assert!(d_repo::list_periods(&conn).unwrap().is_empty());
    assert!(d_repo::list_installations(&conn).unwrap().is_empty());

    // d_service_state CHECKs + FK RESTRICT on consent_id.
    assert!(conn
        .execute(
            "INSERT INTO d_service_state (id, state, platform) VALUES (2, 'disabled', 'windows')",
            [],
        )
        .is_err(), "id must be 1");
    assert!(conn
        .execute(
            "INSERT INTO d_service_state (id, state, platform) VALUES (1, 'paused', 'windows')",
            [],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO d_service_state (id, state, platform) VALUES (1, 'disabled', 'solaris')",
            [],
        )
        .is_err());
    let mut state = d_repo::new_state_row(DPlatform::Windows);
    state.state = DServiceState::Disabled;
    state.consent_id = Some("c-act".into());
    d_repo::upsert_state(&conn, &state).unwrap();
    assert_eq!(d_repo::get_state(&conn).unwrap().unwrap().state, DServiceState::Disabled);
    assert!(conn.execute("DELETE FROM consents WHERE id = 'c-act'", []).is_err(), "consent_id is ON DELETE RESTRICT");

    // d_monitoring_periods CHECKs + defaults.
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p1", started_at: NOW })
        .unwrap();
    let p1 = d_repo::get_period(&conn, "p1").unwrap().unwrap();
    assert_eq!(p1.records_action, DRecordsAction::Pending);
    assert_eq!(p1.event_count, 0);
    assert_eq!(d_repo::open_period(&conn).unwrap().unwrap().id, "p1");
    assert!(conn
        .execute(
            "INSERT INTO d_monitoring_periods (id, started_at, stop_reason) VALUES ('p-bad', ?1, 'bored')",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO d_monitoring_periods (id, started_at, records_action) VALUES ('p-bad2', ?1, 'forgotten')",
            rusqlite::params![NOW],
        )
        .is_err());
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p2", started_at: NOW2 })
        .unwrap();

    // d_events: insert via repository + CHECK rejections + autoincrement order.
    fn new_event<'a>(uuid: &'a str, ts: &'a str, app: &'a str, host: Option<&'a str>, period: Option<&'a str>) -> NewDEventRow<'a> {
        NewDEventRow {
            event_uuid: uuid,
            period_id: period,
            ts_utc: ts,
            app_name: app,
            app_path: Some("C:/Apps/app.exe"),
            app_signer: None,
            app_bundle_id: None,
            pid: Some(1234),
            dest_host: host,
            dest_host_source: if host.is_some() { DHostSource::Dns } else { DHostSource::Unknown },
            dest_sni: None,
            dest_ip: Some("203.0.113.10"),
            dest_port: Some(443),
            protocol: DProtocol::Tcp,
            bytes_out: 2048,
            bytes_quality: DBytesQuality::Approximate,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            agent_version: "0.1.0",
            created_at: ts,
        }
    }
    d_repo::insert_event(&conn, &new_event("e1", "2026-12-29T10:00:00.000Z", "chrome.exe", Some("a.example.com"), Some("p1"))).unwrap();
    d_repo::insert_event(&conn, &new_event("e2", "2026-12-29T10:00:01.000Z", "msedge.exe", Some("b.example.com"), Some("p1"))).unwrap();
    d_repo::insert_event(&conn, &new_event("e3", "2026-12-29T10:00:02.000Z", "chrome.exe", Some("a.example.com"), None)).unwrap();
    assert!(conn
        .execute(
            "INSERT INTO d_events (event_uuid, ts_utc, app_name, dest_host_source, protocol, direction,
                                   bytes_out, bytes_quality, capture_backend, content_visibility,
                                   agent_version, created_at)
             VALUES ('e-bad', ?1, 'x', 'rdns', 'tcp', 'outbound', 1, 'exact', 'unknown', 'not_visible', '0.1.0', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "dest_host_source CHECK");
    assert!(conn
        .execute(
            "INSERT INTO d_events (event_uuid, ts_utc, app_name, protocol, direction, bytes_out,
                                   bytes_quality, capture_backend, content_visibility, agent_version, created_at)
             VALUES ('e-bad2', ?1, 'x', 'tcp', 'inbound', 1, 'exact', 'unknown', 'not_visible', '0.1.0', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "direction CHECK outbound");
    assert!(conn
        .execute(
            "INSERT INTO d_events (event_uuid, ts_utc, app_name, protocol, direction, bytes_out,
                                   bytes_quality, capture_backend, content_visibility, agent_version, created_at)
             VALUES ('e-bad3', ?1, 'x', 'tcp', 'outbound', 1, 'exact', 'unknown', 'visible', '0.1.0', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "content_visibility CHECK not_visible");
    assert!(conn
        .execute(
            "INSERT INTO d_events (event_uuid, ts_utc, app_name, protocol, direction, bytes_out,
                                   bytes_quality, capture_backend, content_visibility, agent_version, created_at)
             VALUES ('e1', ?1, 'x', 'tcp', 'outbound', 1, 'exact', 'unknown', 'not_visible', '0.1.0', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "event_uuid UNIQUE");
    let e1_row = d_repo::get_event_by_uuid(&conn, "e1").unwrap().unwrap();
    let contract = e1_row.to_contract();
    assert_eq!(contract.content_visibility, DContentVisibility::NotVisible);
    assert_eq!(contract.direction, DDirection::Outbound);
    assert_eq!(contract.dest.host.as_deref(), Some("a.example.com"));
    assert_eq!(contract.bytes_out, 2048);

    // List: newest first, AND filters, cursor pagination.
    let all = d_repo::list_events(&conn, &DEventQuery::default(), 50, None).unwrap();
    assert_eq!(all.0.iter().map(|e| e.event_uuid.as_str()).collect::<Vec<_>>(), vec!["e3", "e2", "e1"]);
    assert!(all.1.is_none());
    let page1 = d_repo::list_events(&conn, &DEventQuery::default(), 2, None).unwrap();
    assert_eq!(page1.0.iter().map(|e| e.event_uuid.as_str()).collect::<Vec<_>>(), vec!["e3", "e2"]);
    let cursor = page1.1.clone().expect("next cursor");
    let page2 = d_repo::list_events(&conn, &DEventQuery::default(), 2, Some(&cursor)).unwrap();
    assert_eq!(page2.0.iter().map(|e| e.event_uuid.as_str()).collect::<Vec<_>>(), vec!["e1"]);
    assert!(page2.1.is_none());
    // Limit is clamped to 1..=200 and invalid cursors are InvalidData.
    let clamped = d_repo::list_events(&conn, &DEventQuery::default(), 999, None).unwrap();
    assert_eq!(clamped.0.len(), 3);
    let bad_cursor = d_repo::list_events(&conn, &DEventQuery::default(), 2, Some("!!not-base64!!")).unwrap_err();
    assert_eq!(bad_cursor.kind, StoreErrorKind::InvalidData);
    let filtered = d_repo::list_events(
        &conn,
        &DEventQuery { app_name: Some("chrome.exe"), ..DEventQuery::default() },
        50,
        None,
    )
    .unwrap();
    assert_eq!(filtered.0.iter().map(|e| e.event_uuid.as_str()).collect::<Vec<_>>(), vec!["e3", "e1"]);
    let by_host = d_repo::list_events(
        &conn,
        &DEventQuery { dest_host: Some("b.example.com"), ..DEventQuery::default() },
        50,
        None,
    )
    .unwrap();
    assert_eq!(by_host.0.len(), 1);
    let by_ip = d_repo::list_events(
        &conn,
        &DEventQuery { dest_ip: Some("203.0.113.10"), ..DEventQuery::default() },
        50,
        None,
    )
    .unwrap();
    assert_eq!(by_ip.0.len(), 3);
    let by_range = d_repo::list_events(
        &conn,
        &DEventQuery {
            from_utc: Some("2026-12-29T10:00:01.000Z"),
            to_utc: Some("2026-12-29T10:00:01.000Z"),
            ..DEventQuery::default()
        },
        50,
        None,
    )
    .unwrap();
    assert_eq!(by_range.0.iter().map(|e| e.event_uuid.as_str()).collect::<Vec<_>>(), vec!["e2"]);
    let by_period = d_repo::list_events(
        &conn,
        &DEventQuery { period_id: Some("p1"), ..DEventQuery::default() },
        50,
        None,
    )
    .unwrap();
    assert_eq!(by_period.0.len(), 2);
    let missing = d_repo::list_events(
        &conn,
        &DEventQuery { app_name: Some("nope.exe"), ..DEventQuery::default() },
        50,
        None,
    )
    .unwrap();
    assert!(missing.0.is_empty());

    // d_extension_events: CHECKs, json_valid, UNIQUE ignore, range listing.
    fn ext_row<'a>(id: &'a str, ts: &'a str, browser: DBrowser, host: &'a str, kind: DExtensionKind, period: Option<&'a str>) -> NewDExtensionEventRow<'a> {
        NewDExtensionEventRow {
            id,
            period_id: period,
            ts_utc: ts,
            browser,
            extension_version: "1.0.0",
            site_host: host,
            kind,
            field_types_json: r#"["email","password"]"#,
            files_json: Some(r#"[{"name":"a.pdf","mime":"application/pdf"}]"#),
        }
    }
    assert!(d_repo::insert_extension_event(&conn, &ext_row("x1", "2026-12-29T10:00:00.500Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some("p1"))).unwrap());
    assert!(!d_repo::insert_extension_event(&conn, &ext_row("x1-dup", "2026-12-29T10:00:00.500Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some("p1"))).unwrap(), "UNIQUE(ts_utc, browser, site_host, kind) ignores duplicates");
    assert!(d_repo::insert_extension_event(&conn, &ext_row("x2", "2026-12-29T10:00:04.000Z", DBrowser::Edge, "b.example.com", DExtensionKind::XhrSubmit, None)).unwrap());
    assert!(conn
        .execute(
            "INSERT INTO d_extension_events (id, ts_utc, browser, extension_version, site_host, kind, field_types_json)
             VALUES ('x-bad', ?1, 'safari', '1', 'h', 'form_submit', '[]')",
            rusqlite::params![NOW],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO d_extension_events (id, ts_utc, browser, extension_version, site_host, kind, field_types_json)
             VALUES ('x-bad2', ?1, 'chrome', '1', 'h', 'form_submit', 'not-json')",
            rusqlite::params![NOW],
        )
        .is_err(), "field_types_json must be valid JSON");
    let ext_all = d_repo::list_extension_events(&conn, None, None, 50).unwrap();
    assert_eq!(ext_all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["x2", "x1"]);
    let ext_range = d_repo::list_extension_events(
        &conn,
        Some("2026-12-29T10:00:00.000Z"),
        Some("2026-12-29T10:00:02.000Z"),
        50,
    )
    .unwrap();
    assert_eq!(ext_range.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["x1"]);

    // d_extension_installations: upsert, CHECK, consent ON DELETE SET NULL.
    conn.execute(
        "INSERT INTO consents (id, kind, text_id, text_version, text_sha256, subject_label, granted, granted_at)
         VALUES ('c-ext', 'extension_activation', 'extension.v1', '1.0', ?1, 'yerel kullanıcı', 1, ?2)",
        rusqlite::params!["1".repeat(64), NOW],
    )
    .unwrap();
    d_repo::upsert_installation(
        &conn,
        &DExtensionInstallationRow {
            browser: DBrowser::Chrome,
            state: DExtensionInstallState::InstalledDisabled,
            extension_version: Some("1.0.0".into()),
            connected_at: Some(NOW.into()),
            last_seen_at: Some(NOW.into()),
            disabled_at: None,
            consent_id: Some("c-ext".into()),
        },
    )
    .unwrap();
    let install = d_repo::get_installation(&conn, DBrowser::Chrome).unwrap().unwrap();
    assert_eq!(install.state, DExtensionInstallState::InstalledDisabled);
    assert_eq!(install.to_contract().browser, DBrowser::Chrome);
    assert!(conn
        .execute(
            "INSERT INTO d_extension_installations (browser, state) VALUES ('safari', 'enabled')",
            [],
        )
        .is_err());
    conn.execute("DELETE FROM consents WHERE id = 'c-ext'", []).unwrap();
    let install = d_repo::get_installation(&conn, DBrowser::Chrome).unwrap().unwrap();
    assert_eq!(install.consent_id, None, "installations.consent_id is ON DELETE SET NULL");

    // FK ON DELETE SET NULL: deleting a period keeps events but clears period_id.
    conn.execute("DELETE FROM d_monitoring_periods WHERE id = 'p1'", []).unwrap();
    assert_eq!(d_repo::get_event_by_uuid(&conn, "e1").unwrap().unwrap().period_id, None);
    assert_eq!(d_repo::get_extension_event(&conn, "x1").unwrap().unwrap().period_id, None);

    // Delete helpers and stop choice.
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p3", started_at: NOW }).unwrap();
    d_repo::insert_event(&conn, &new_event("e4", "2026-12-29T10:01:00.000Z", "app.exe", None, Some("p3"))).unwrap();
    assert_eq!(d_repo::delete_events_by_uuids(&conn, &["e4".into(), "unknown".into()]).unwrap(), 1);
    assert_eq!(d_repo::delete_events_by_uuids(&conn, &["e4".into()]).unwrap(), 0, "delete is idempotent");
    assert_eq!(d_repo::delete_all_events(&conn).unwrap(), 3);
    assert_eq!(d_repo::delete_all_extension_events(&conn).unwrap(), 2);
    assert!(d_repo::close_period(&conn, "p3", NOW2, DStopReason::UserStop, Some(7)).unwrap());
    let p3 = d_repo::get_period(&conn, "p3").unwrap().unwrap();
    assert_eq!(p3.stop_reason, Some(DStopReason::UserStop));
    assert_eq!(p3.event_count, 7);
    assert!(d_repo::set_records_action(&conn, "p3", DRecordsAction::Deleted).unwrap());
    assert!(!d_repo::set_records_action(&conn, "p3", DRecordsAction::Kept).unwrap(), "only pending can be decided");
    assert!(d_repo::latest_pending_stop_period(&conn).unwrap().is_none());

    // Startup recovery rules (architecture §13.3).
    // (1) enabling -> disabled + D_INSTALL_FAILED (and an open period closes as crash).
    let mut st = d_repo::get_state(&conn).unwrap().unwrap();
    st.state = DServiceState::Enabling;
    st.last_error_code = None;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-en", started_at: NOW }).unwrap();
    d_repo::recover_on_open(&conn, NOW2, true).unwrap();
    let st = d_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(st.state, DServiceState::Disabled);
    assert_eq!(st.last_error_code.as_deref(), Some("D_INSTALL_FAILED"));
    let p_en = d_repo::get_period(&conn, "p-en").unwrap().unwrap();
    assert_eq!(p_en.stop_reason, Some(DStopReason::Crash));
    assert_eq!(p_en.ended_at.as_deref(), Some(NOW2));
    assert_eq!(p_en.records_action, DRecordsAction::Pending);

    // (2) stopping -> disabled + stopped_at, open period closed as crash.
    let mut st = d_repo::get_state(&conn).unwrap().unwrap();
    st.state = DServiceState::Stopping;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-st", started_at: NOW }).unwrap();
    d_repo::recover_on_open(&conn, NOW2, true).unwrap();
    let st = d_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(st.state, DServiceState::Disabled);
    assert_eq!(st.stopped_at.as_deref(), Some(NOW2));
    let p_st = d_repo::get_period(&conn, "p-st").unwrap().unwrap();
    assert_eq!(p_st.stop_reason, Some(DStopReason::Crash));
    assert_eq!(p_st.records_action, DRecordsAction::Pending);

    // (3) enabled + no IPC answer -> error + D_SERVICE_UNAVAILABLE, open period stays open.
    let mut st = d_repo::get_state(&conn).unwrap().unwrap();
    st.state = DServiceState::Enabled;
    st.last_error_code = None;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-ok", started_at: NOW }).unwrap();
    d_repo::recover_on_open(&conn, NOW2, false).unwrap();
    let st = d_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(st.state, DServiceState::Error);
    assert_eq!(st.last_error_code.as_deref(), Some("D_SERVICE_UNAVAILABLE"));
    let p_ok = d_repo::get_period(&conn, "p-ok").unwrap().unwrap();
    assert!(p_ok.ended_at.is_none(), "the open period is not closed while the service may restart");

    // (4) ended_at NULL + state 'disabled' -> crash.
    let mut st = d_repo::get_state(&conn).unwrap().unwrap();
    st.state = DServiceState::Disabled;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::recover_on_open(&conn, NOW2, true).unwrap();
    let p_ok = d_repo::get_period(&conn, "p-ok").unwrap().unwrap();
    assert_eq!(p_ok.stop_reason, Some(DStopReason::Crash));
    assert_eq!(p_ok.ended_at.as_deref(), Some(NOW2));

    // (5) enabled + IPC answers -> unchanged.
    let mut st = d_repo::get_state(&conn).unwrap().unwrap();
    st.state = DServiceState::Enabled;
    st.last_error_code = None;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-live", started_at: NOW }).unwrap();
    d_repo::recover_on_open(&conn, NOW2, true).unwrap();
    let st = d_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(st.state, DServiceState::Enabled);
    assert!(st.last_error_code.is_none());
    assert!(d_repo::get_period(&conn, "p-live").unwrap().unwrap().ended_at.is_none());
}

#[test]
fn d_recovery_without_state_row_is_a_noop() {
    let (db, _dir) = open_db("d-noop");
    let conn = db.conn();
    duyarga_store::repos::d::recover_on_open(&conn, NOW2, false).unwrap();
    assert!(duyarga_store::repos::d::get_state(&conn).unwrap().is_none());
}
#[test]
fn migration_14_app_update_state_constraints_repo_and_recovery() {
    use duyarga_contract::commands::{
        AppUpdateChannel, AppUpdateCheckStatus, AppUpdateSignatureStatus, AppUpdateState,
    };
    use duyarga_contract::d_event::{DPlatform, DRecordsAction, DServiceState, DStopReason};
    use duyarga_store::repos::d as d_repo;
    use duyarga_store::repos::update as update_repo;

    let dir = temp_dir("mig14");
    let path = dir.join("duyarga.db");

    // Schema-13 database without app_update_state.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..13], NOW).unwrap();
        assert_eq!(db.schema_version(), 13);
        let conn = db.conn();
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'app_update_state'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(exists, 0, "app_update_state must not exist before 0014");
    }

    // Upgrade to schema 14.
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys stay enabled after 0014");
    let fk_violations: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk_violations, 0, "foreign_key_check is clean after 0014");
    assert!(update_repo::get_state(&conn).unwrap().is_none(), "no seed row");

    // CHECKs: id = 1, channel, last_check_status, state, signature_status.
    assert!(conn
        .execute("INSERT INTO app_update_state (id, current_version) VALUES (2, '1.0.0')", [])
        .is_err(), "id must be 1");
    assert!(conn
        .execute(
            "INSERT INTO app_update_state (id, channel, current_version) VALUES (1, 'nightly', '1.0.0')",
            [],
        )
        .is_err(), "channel CHECK");
    assert!(conn
        .execute(
            "INSERT INTO app_update_state (id, current_version, last_check_status) VALUES (1, '1.0.0', 'pending')",
            [],
        )
        .is_err(), "last_check_status CHECK");
    assert!(conn
        .execute(
            "INSERT INTO app_update_state (id, current_version, state) VALUES (1, '1.0.0', 'verified')",
            [],
        )
        .is_err(), "state CHECK");
    assert!(conn
        .execute(
            "INSERT INTO app_update_state (id, current_version, signature_status) VALUES (1, '1.0.0', 'signed')",
            [],
        )
        .is_err(), "signature_status CHECK");

    // Column defaults + repository round trip.
    conn.execute("INSERT INTO app_update_state (id, current_version) VALUES (1, '1.0.0')", [])
        .unwrap();
    let row = update_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(row.channel, AppUpdateChannel::Stable);
    assert_eq!(row.last_check_status, AppUpdateCheckStatus::Idle);
    assert_eq!(row.state, AppUpdateState::Idle);
    assert_eq!(row.signature_status, None);
    assert_eq!(row.latest_version, None);
    assert_eq!(row.current_version, "1.0.0");

    let mut row = AppUpdateStateRow::initial("1.0.0");
    row.latest_version = Some("1.1.0".into());
    row.last_checked_at = Some(NOW2.into());
    row.last_check_status = AppUpdateCheckStatus::Available;
    row.state = AppUpdateState::Downloading;
    row.signature_status = Some(AppUpdateSignatureStatus::Pending);
    row.last_error = Some("APP_UPDATE_NETWORK".into());
    update_repo::upsert_state(&conn, &row).unwrap();
    assert_eq!(update_repo::get_state(&conn).unwrap().unwrap(), row);

    // Recovery: downloading (in-memory token lost) -> failed APP_UPDATE_FAILED.
    let rec = update_repo::recover_on_open(&conn, "1.0.0").unwrap();
    assert!(rec.interrupted && !rec.installed && !rec.d_should_resume);
    let after = update_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(after.state, AppUpdateState::Failed);
    assert_eq!(after.last_error.as_deref(), Some("APP_UPDATE_FAILED"));
    assert_eq!(after.current_version, "1.0.0");

    // Recovery: installing without a D upgrade stop -> idle, version aligned, D stays closed.
    let mut row = update_repo::get_state(&conn).unwrap().unwrap();
    row.state = AppUpdateState::Installing;
    row.signature_status = Some(AppUpdateSignatureStatus::Verified);
    row.last_error = None;
    update_repo::upsert_state(&conn, &row).unwrap();
    let rec = update_repo::recover_on_open(&conn, "1.1.0").unwrap();
    assert!(rec.installed && !rec.interrupted && !rec.d_should_resume, "D disabled before update stays closed");
    let after = update_repo::get_state(&conn).unwrap().unwrap();
    assert_eq!(after.state, AppUpdateState::Idle);
    assert_eq!(after.current_version, "1.1.0");
    assert_eq!(after.latest_version, None);
    assert_eq!(after.last_check_status, AppUpdateCheckStatus::Idle);
    assert_eq!(after.last_error, None);
    assert_eq!(after.signature_status, Some(AppUpdateSignatureStatus::Verified));

    // D upgrade stop: records kept, never a pending stop choice; installing
    // recovery then reports that D was enabled before the update.
    let mut st = d_repo::new_state_row(DPlatform::Windows);
    st.state = DServiceState::Disabled;
    d_repo::upsert_state(&conn, &st).unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-up", started_at: NOW }).unwrap();
    assert!(d_repo::close_period_for_upgrade(&conn, "p-up", NOW2, Some(3)).unwrap());
    let p = d_repo::get_period(&conn, "p-up").unwrap().unwrap();
    assert_eq!(p.stop_reason, Some(DStopReason::Upgrade));
    assert_eq!(p.records_action, DRecordsAction::Kept);
    assert_eq!(p.event_count, 3);
    assert!(d_repo::latest_pending_stop_period(&conn).unwrap().is_none(), "upgrade stop never asks keep/delete");
    let mut row = update_repo::get_state(&conn).unwrap().unwrap();
    row.state = AppUpdateState::Installing;
    update_repo::upsert_state(&conn, &row).unwrap();
    let rec = update_repo::recover_on_open(&conn, "1.1.0").unwrap();
    assert!(rec.installed && rec.d_should_resume, "D was enabled before the update stop");

    // An open period (D re-enabled later) clears the resume marker.
    update_repo::upsert_state(&conn, &{
        let mut r = update_repo::get_state(&conn).unwrap().unwrap();
        r.state = AppUpdateState::Installing;
        r
    })
    .unwrap();
    d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-open", started_at: NOW2 }).unwrap();
    let rec = update_repo::recover_on_open(&conn, "1.1.0").unwrap();
    assert!(rec.installed && !rec.d_should_resume, "an open period means D is already running");
}

#[test]
fn migration_0010_extends_test_framework_checks_preserving_rows_and_fks() {
    use duyarga_store::repos::{generated as generated_repo, tests as tests_repo};

    let dir = temp_dir("round9-migration-0010");
    let path = dir.join("duyarga.db");

    // Build a schema-9 database (the state shipped before #17) with test runs,
    // results, a generated e2e proposal and a test fix pointing at the run.
    {
        let db = Database::open_with_migrations(&path, &MIGRATIONS[..9], NOW).unwrap();
        assert_eq!(db.schema_version(), 9);
        let conn = db.conn();
        insert_workspace(&conn, "ws-10", "C:/work/r10");
        insert_session(&conn, "sess-10", "ws-10");
        insert_scan(&conn, "scan-10", "sess-10", "ws-10", NOW);
        findings::insert_many(
            &conn,
            &[finding(
                "f-10",
                "sess-10",
                "ws-10",
                "scan-10",
                Origin::Code,
                Severity::Medium,
                "fp-10",
                Some("src/A.cs"),
                None,
            )],
            NOW,
        )
        .unwrap();
        tests_repo::insert_run(
            &conn,
            &NewTestRunRow {
                id: "run-10",
                session_id: "sess-10",
                workspace_id: "ws-10",
                framework: "angular",
                target: Some("siparis-app"),
                filter: None,
                trigger: "generated_tests",
                started_at: NOW,
                created_at: NOW,
            },
        )
        .unwrap();
        assert!(tests_repo::finish_run(&conn, "run-10", "completed", (1, 1, 1, 3), NOW, Some(42), None, None).unwrap());
        tests_repo::insert_results(
            &conn,
            &[
                NewTestResultRow {
                    id: "res-10-a",
                    run_id: "run-10",
                    test_key: "src/a.spec.ts > A fails",
                    name: "A fails",
                    framework: "angular",
                    status: "failed",
                    duration_ms: Some(5),
                    failure_message: Some("mesaj"),
                    location_file: Some("src/a.spec.ts"),
                    location_line: Some(3),
                    stack_trace: Some("stack"),
                    remaining_steps_json: None,
                    screenshot_path: None,
                    output_excerpt: None,
                    created_at: NOW,
                    is_generated: true,
                },
                NewTestResultRow {
                    id: "res-10-b",
                    run_id: "run-10",
                    test_key: "src/a.spec.ts > A skips",
                    name: "A skips",
                    framework: "angular",
                    status: "skipped",
                    duration_ms: None,
                    failure_message: None,
                    location_file: None,
                    location_line: None,
                    stack_trace: None,
                    remaining_steps_json: None,
                    screenshot_path: None,
                    output_excerpt: None,
                    created_at: NOW,
                    is_generated: true,
                },
                NewTestResultRow {
                    id: "res-10-c",
                    run_id: "run-10",
                    test_key: "src/a.spec.ts > A passes",
                    name: "A passes",
                    framework: "angular",
                    status: "passed",
                    duration_ms: Some(1),
                    failure_message: None,
                    location_file: None,
                    location_line: None,
                    stack_trace: None,
                    remaining_steps_json: None,
                    screenshot_path: None,
                    output_excerpt: None,
                    created_at: NOW,
                    is_generated: true,
                },
            ],
        )
        .unwrap();
        generated_repo::insert(
            &conn,
            &NewGeneratedTestRow {
                id: "gen-10",
                session_id: "sess-10",
                workspace_id: "ws-10",
                target: "angular_e2e",
                ai_call_id: None,
                selection_json: "{}",
                files_json: "[]",
                state: "approved_written",
                guard_result: "ok",
                test_expectation_changed: false,
                expectation_change_files_json: "[]",
                created_at: NOW,
            },
        )
        .unwrap();
        generated_repo::set_run(&conn, "gen-10", "run-10").unwrap();
        conn.execute(
            "INSERT INTO fixes (id, session_id, finding_id, origin, state, base_manifest_json,
                                files_json, diff_json, summary_added, summary_removed, guard_result,
                                touches_tests, test_expectation_changed, created_at, rerun_run_id)
             VALUES ('fix-10', 'sess-10', 'f-10', 'ai_test_fix', 'proposed', '[]', '[]', '{}', 0, 0,
                     'ok', 0, 0, ?1, 'run-10')",
            rusqlite::params![NOW],
        )
        .unwrap();
    }

    // Upgrade to the latest schema (migration 0010 rebuilds test_runs/test_results
    // with FKs off; 0011..0014 apply on top).
    let db = Database::open(&path, NOW2).unwrap();
    assert_eq!(db.schema_version(), 14);
    let conn = db.conn();
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys are re-enabled after the migration");
    let mut check = conn.prepare("PRAGMA foreign_key_check").unwrap();
    assert!(check.query([]).unwrap().next().unwrap().is_none(), "foreign_key_check is clean");

    // Existing rows and columns survived the rebuild unchanged.
    let run = tests_repo::get_run(&conn, "run-10").unwrap().expect("run preserved");
    assert_eq!(run.framework, "angular");
    assert_eq!(run.trigger, "generated_tests");
    assert_eq!(run.status, "completed");
    assert_eq!((run.totals_passed, run.totals_failed, run.totals_skipped, run.totals_total), (1, 1, 1, 3));
    assert_eq!(run.duration_ms, Some(42));
    let results = tests_repo::results_for_run(&conn, "run-10").unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].status, "failed");
    assert_eq!(results[0].failure_message.as_deref(), Some("mesaj"));
    assert!(results[0].is_generated);
    assert_eq!(results[1].status, "skipped");
    assert_eq!(results[2].status, "passed");
    let gen = generated_repo::get(&conn, "gen-10").unwrap().expect("generated test preserved");
    assert_eq!(gen.run_id.as_deref(), Some("run-10"));
    assert_eq!(gen.target, "angular_e2e");
    let rerun_run: Option<String> = conn
        .query_row("SELECT rerun_run_id FROM fixes WHERE id = 'fix-10'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rerun_run.as_deref(), Some("run-10"), "fixes.rerun_run_id link preserved");

    // Extended CHECK: angular_e2e accepted in both tables; unknown frameworks rejected.
    tests_repo::insert_run(
        &conn,
        &NewTestRunRow {
            id: "run-e2e-10",
            session_id: "sess-10",
            workspace_id: "ws-10",
            framework: "angular_e2e",
            target: Some("playwright.config.ts"),
            filter: Some("Sipariş"),
            trigger: "manual",
            started_at: NOW,
            created_at: NOW,
        },
    )
    .expect("test_runs.framework accepts angular_e2e");
    tests_repo::insert_results(
        &conn,
        &[NewTestResultRow {
            id: "res-e2e-10",
            run_id: "run-e2e-10",
            test_key: "e2e/orders.spec.ts > Sipariş listesi",
            name: "Sipariş listesi",
            framework: "angular_e2e",
            status: "failed",
            duration_ms: Some(250),
            failure_message: Some("expect(locator).toBeVisible() failed"),
            location_file: Some("e2e/orders.spec.ts"),
            location_line: Some(14),
            stack_trace: Some("Error: ..."),
            remaining_steps_json: Some("[\"Detayı doğrula\"]"),
            screenshot_path: Some("shots/0123456789abcdef.png"),
            output_excerpt: Some("tail"),
            created_at: NOW,
            is_generated: true,
        }],
    )
    .expect("test_results.framework accepts angular_e2e");
    let e2e_row = tests_repo::get_result(&conn, "res-e2e-10").unwrap().unwrap();
    assert_eq!(e2e_row.remaining_steps_json.as_deref(), Some("[\"Detayı doğrula\"]"));
    assert_eq!(e2e_row.screenshot_path.as_deref(), Some("shots/0123456789abcdef.png"));
    assert_eq!(e2e_row.output_excerpt.as_deref(), Some("tail"));
    assert!(conn
        .execute(
            "INSERT INTO test_runs (id, session_id, workspace_id, framework, status, started_at, created_at)
             VALUES ('run-bad', 'sess-10', 'ws-10', 'karma', 'completed', ?1, ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "unknown test_runs.framework is rejected");
    assert!(conn
        .execute(
            "INSERT INTO test_results (id, run_id, test_key, name, framework, status, created_at)
             VALUES ('res-bad', 'run-10', 'k', 'n', 'karma', 'passed', ?1)",
            rusqlite::params![NOW],
        )
        .is_err(), "unknown test_results.framework is rejected");

    // FK actions still fire: deleting run-10 cascades results and nulls the links.
    conn.execute("DELETE FROM test_runs WHERE id = 'run-10'", []).unwrap();
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM test_results WHERE run_id = 'run-10'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0, "test_results cascade with the run");
    let gen = generated_repo::get(&conn, "gen-10").unwrap().unwrap();
    assert_eq!(gen.run_id, None, "generated_tests.run_id is set NULL on run delete");
    let rerun_run: Option<String> = conn
        .query_row("SELECT rerun_run_id FROM fixes WHERE id = 'fix-10'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rerun_run, None, "fixes.rerun_run_id is set NULL on run delete");
}
