//! QA-R4-01 fix: `fix.getUserEditBase` returns the complete, unmasked current
//! text of the finding's file (read-only) so the no-AI editor never starts
//! from the masked snippet, and its failures are typed errors.

mod support;

use duyarga_contract::vocab::{Confidence, Origin, Severity};
use duyarga_contract::ErrorCode;
use duyarga_store::repos::findings as findings_repo;
use duyarga_store::rows::NewFindingRow;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SETTINGS_FILE: &str = "src/Siparis.Api/appsettings.json";

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Inserts a synthetic finding row (file or package location) into the scanned session.
fn insert_finding(
    env: &TestEnv,
    session_id: &str,
    scan_id: &str,
    id: &str,
    file_path: Option<&str>,
) -> String {
    let workspace_id: String = {
        let db = env.db();
        let conn = db.conn();
        conn.query_row(
            "SELECT workspace_id FROM sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let location_json = match file_path {
        Some(file) => json!({ "file": file, "start_line": 1, "end_line": 1 }).to_string(),
        None => json!({
            "package": "Newtonsoft.Json", "ecosystem": "nuget", "version": "12.0.1"
        })
        .to_string(),
    };
    let db = env.db();
    let conn = db.conn();
    findings_repo::insert_many(
        &conn,
        &[NewFindingRow {
            id: id.to_string(),
            session_id: session_id.to_string(),
            workspace_id,
            origin: if file_path.is_some() { Origin::Code } else { Origin::Dependency },
            rule_id: Some("DUY-TEST-900".into()),
            rule_pack_version: Some("test".into()),
            title: format!("Synthetic finding {id}"),
            description: "synthetic".into(),
            why: None,
            fix_guidance_json: None,
            cwe_id: None,
            cwe_title: None,
            category: None,
            severity: Severity::Medium,
            severity_source: None,
            confidence: Some(Confidence::High),
            file_path: file_path.map(str::to_string),
            start_line: file_path.map(|_| 1),
            end_line: file_path.map(|_| 1),
            location_json,
            snippet_masked: Some("snippet".into()),
            snippet_sha256: None,
            dependency_json: None,
            fingerprint: format!("fp-{id}"),
            scan_id: scan_id.to_string(),
            supersedes_finding_id: None,
        }],
        "2026-12-22T00:00:00.000Z",
    )
    .unwrap();
    id.to_string()
}

#[test]
fn user_edit_base_returns_the_real_unmasked_file_and_never_writes() {
    let env = TestEnv::new("user-edit-base", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = f1["finding_id"].as_str().unwrap().to_string();
    let original = original_service();
    let file_abs = env.workspace.join(SERVICE_FILE);
    let mtime_before = fs::metadata(&file_abs).unwrap().modified().unwrap();
    let snippet = f1["snippet_masked"].as_str().unwrap().to_string();
    env.sink.clear();

    let base = ok(env.engine.call(
        "fix.getUserEditBase",
        json!({ "finding_id": finding_id }),
    ));
    assert_eq!(base["finding_id"], finding_id.as_str());
    assert_eq!(base["file_path"], SERVICE_FILE);
    assert_eq!(base["content"], original, "content equals the real file on disk");
    assert_eq!(base["sha256"], sha256_hex(original.as_bytes()));
    assert_eq!(base["byte_len"], original.len() as u64);
    assert_eq!(base["sha256"].as_str().unwrap().len(), 64);
    assert!(base["sha256"].as_str().unwrap().chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert_ne!(base["content"], snippet.as_str(), "the editor base is not the masked snippet");
    assert!(base["content"].as_str().unwrap().contains("namespace Siparis.Api.Services"));
    assert!(base["content"].as_str().unwrap().contains("BinaryFormatter"));

    // Read-only: no file change, no row, no event.
    assert_eq!(fs::metadata(&file_abs).unwrap().modified().unwrap(), mtime_before);
    assert_eq!(fs::read_to_string(&file_abs).unwrap(), original);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert!(env.sink.names().is_empty(), "no events emitted: {:?}", env.sink.names());

    // Secret finding: the base is the raw file text, not the masked snippet.
    let secret = finding_by_rule(&env.engine, &session_id, "DUY-SEC-AWSKEY");
    let secret_id = secret["finding_id"].as_str().unwrap().to_string();
    let secret_snippet = secret["snippet_masked"].as_str().unwrap().to_string();
    let settings = fs::read_to_string(env.workspace.join(SETTINGS_FILE)).unwrap();
    let secret_base = ok(env.engine.call(
        "fix.getUserEditBase",
        json!({ "finding_id": secret_id }),
    ));
    assert_eq!(secret_base["file_path"], SETTINGS_FILE);
    assert_eq!(secret_base["content"], settings);
    assert!(secret_base["content"].as_str().unwrap().contains("AKIAZ7Q2M4X9T8K3L5P6"));
    assert_ne!(secret_base["content"], secret_snippet.as_str());
    assert_eq!(secret_base["sha256"], sha256_hex(settings.as_bytes()));

    // Allowed regardless of the finding's decision status (read-only).
    let f3 = finding_by_rule(&env.engine, &session_id, "DUY-NET-003")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f3], "option": "leave" }),
    ));
    let after_decision = ok(env.engine.call(
        "fix.getUserEditBase",
        json!({ "finding_id": f3 }),
    ));
    assert_eq!(after_decision["file_path"], "src/Siparis.Api/Controllers/HomeController.cs");
    assert_eq!(
        after_decision["content"],
        fs::read_to_string(env.workspace.join("src/Siparis.Api/Controllers/HomeController.cs")).unwrap()
    );
}

#[test]
fn user_edit_base_errors_are_typed_and_leave_no_rows() {
    // Consent gate comes first.
    let env = TestEnv::new("user-edit-base-errors", Some("sample-dotnet"));
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": "x" })));
    assert_eq!(e.code, ErrorCode::ConsentRequired, "{e:?}");

    let (session_id, scan_id) = setup_scanned(&env);

    // Params validation.
    for params in [json!({}), json!({ "finding_id": "   " }), json!({ "finding_id": "x", "extra": 1 })] {
        let e = err(env.engine.call("fix.getUserEditBase", params));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{e:?}");
    }
    // Unknown finding.
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": "missing" })));
    assert_eq!(e.code, ErrorCode::FindingNotFound, "{e:?}");

    // Finding without a file location (package finding).
    let pkg_id = insert_finding(&env, &session_id, &scan_id, "pkg-1", None);
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": pkg_id })));
    assert_eq!(e.code, ErrorCode::FixNoFileLocation, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["finding_id"], pkg_id.as_str());

    // Missing file, path escapes / .git / absolute path, directory target.
    for (id, path, reason) in [
        ("missing-file", "src/does-not-exist.cs", "not_found"),
        ("traversal", "../outside.cs", "invalid_path"),
        ("absolute", "C:/temp/outside.cs", "invalid_path"),
        ("gitdir", ".git/config", "invalid_path"),
        ("directory", "src/Siparis.Api", "not_a_file"),
    ] {
        let finding_id = insert_finding(&env, &session_id, &scan_id, id, Some(path));
        let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
        assert_eq!(e.code, ErrorCode::FixFileUnreadable, "{path}: {e:?}");
        assert_eq!(e.details.as_ref().unwrap()["reason"], reason, "{path}");
        assert_eq!(e.details.as_ref().unwrap()["file_path"], path);
    }

    // Binary (NUL in the first bytes), NUL later in the file, invalid UTF-8.
    fs::write(env.workspace.join("src/nul-head.cs"), b"\x00\x01\x02class A {}").unwrap();
    let mut nul_late = vec![b'a'; 2048];
    nul_late.push(0);
    fs::write(env.workspace.join("src/nul-late.cs"), &nul_late).unwrap();
    fs::write(env.workspace.join("src/bad-utf8.cs"), [0xFF, 0xFE, 0x41, 0x42]).unwrap();
    for (id, path) in [
        ("binary-head", "src/nul-head.cs"),
        ("binary-late", "src/nul-late.cs"),
        ("bad-utf8", "src/bad-utf8.cs"),
    ] {
        let finding_id = insert_finding(&env, &session_id, &scan_id, id, Some(path));
        let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
        assert_eq!(e.code, ErrorCode::FixUnsupportedFile, "{path}: {e:?}");
    }

    // Size limit: exactly 256 KiB is accepted, one byte more is rejected.
    let limit_content = "a".repeat(256 * 1024);
    fs::write(env.workspace.join("src/limit.cs"), &limit_content).unwrap();
    let ok_id = insert_finding(&env, &session_id, &scan_id, "size-ok", Some("src/limit.cs"));
    let base = ok(env.engine.call("fix.getUserEditBase", json!({ "finding_id": ok_id })));
    assert_eq!(base["byte_len"], 262144);
    assert_eq!(base["content"].as_str().unwrap().len(), 262144);
    assert_eq!(base["sha256"], sha256_hex(limit_content.as_bytes()));

    fs::write(env.workspace.join("src/too-big.cs"), "a".repeat(256 * 1024 + 1)).unwrap();
    let big_id = insert_finding(&env, &session_id, &scan_id, "size-big", Some("src/too-big.cs"));
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": big_id })));
    assert_eq!(e.code, ErrorCode::FixFileTooLarge, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["max_bytes"], 262144);

    // None of the rejected calls wrote rows or changed files.
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), original_service());
    let _: Value = base;
}
