//! #10 evidence report: content model from a real session (scan + leave /
//! accept_risk / clear decisions + AI fix verified + still_open + unverified +
//! revert), section presence, masking, preview/export consistency, HTML and
//! Markdown export to a temp file, overwrite semantics, path errors, PDF typed
//! error, `reports` rows and reopen persistence.

mod support;

use duyarga_contract::ErrorCode;
use duyarga_store::repos::reports as reports_repo;
use serde_json::{json, Value};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const HOME_FILE: &str = "src/Siparis.Api/Controllers/HomeController.cs";
const HOME_FIND: &str = "    // Fixture: unescaped output in a controller (DUY-NET-003).";
const HOME_REPLACE: &str = "    // Fixture: unescaped output in a controller (DUY-NET-003).\n    // Reviewed by the team.";
const APPSETTINGS_FILE: &str = "src/Siparis.Api/appsettings.json";
const AWS_LINE_FIND: &str = "    \"AccessKey\": \"AKIAZ7Q2M4X9T8K3L5P6\",";
const AWS_LINE_REPLACE: &str = "    \"AccessKey\": \"\",";

const RAW_AWS: &str = "AKIAZ7Q2M4X9T8K3L5P6";
const RAW_PASSWORD: &str = "Sup3rS3cret!Pass";
const RAW_JWT: &str = "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg";
const MASKED_AWS: &str = "AKIA••••••••L5P6";
const MASKED_PASSWORD: &str = "Sup3••••••••Pass";

fn section_keys(preview: &Value) -> Vec<String> {
    preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap().to_string())
        .collect()
}

fn approve_fix(env: &TestEnv, fix_id: &str) -> (String, Value) {
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    (approval_id, decided)
}

fn solve_fix(env: &TestEnv, finding_id: &str, reply: String) -> String {
    let prepared = prepare_solve(&env.engine, finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(reply);
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    decided["fix_id"].as_str().expect("fix_id").to_string()
}

fn build_full_session(env: &TestEnv) -> String {
    let (session_id, _) = setup_scanned(env);
    connect_openai(env);
    let all = findings_list(&env.engine, &session_id);
    assert_eq!(all.len(), 6, "sample-dotnet scan finds 6 findings");

    // Decisions: leave on the JWT secret, accept_risk with a note holding raw
    // secret shapes (must be masked in the report), then clear the decision.
    let jwt_id = finding_by_rule(&env.engine, &session_id, "DUY-SEC-JWT")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let conn_id = finding_by_rule(&env.engine, &session_id, "DUY-SEC-CONNSTR")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [jwt_id], "option": "leave" }),
    ));
    let note = format!(
        "Risk kabul notu: {RAW_AWS}; Password={RAW_PASSWORD}; \"JwtSecret\": \"{RAW_JWT}\"; {OPENAI_KEY}"
    );
    ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [conn_id], "option": "accept_risk", "note": note }),
    ));
    ok(env.engine.call("findings.clearDecision", json!({ "finding_id": conn_id })));

    // 1) AI "Çöz" → apply → rescan verified → revert.
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let reply = openai_fix(
        "BinaryFormatter yerine System.Text.Json kullan",
        SERVICE_FILE,
        SERVICE_FIND,
        SERVICE_REPLACE,
    )
    .to_string();
    let fix_verified = solve_fix(env, &f1, reply);
    let (_, applied) = approve_fix(env, &fix_verified);
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "verified");
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_verified })));
    assert_eq!(reverted["state"], "reverted");

    // 2) AI "Çöz" that does not remove the vulnerable pattern → still_open.
    let f2 = finding_by_rule(&env.engine, &session_id, "DUY-NET-003")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let harmless = openai_fix("Sadece not eklendi", HOME_FILE, HOME_FIND, HOME_REPLACE).to_string();
    let fix_still_open = solve_fix(env, &f2, harmless);
    let (_, applied) = approve_fix(env, &fix_still_open);
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "still_open");
    assert_eq!(applied["approval"]["result"]["finding_status"], "open");

    // 3) Own proposal whose verification rescan is cancelled → unverified.
    let f3 = finding_by_rule(&env.engine, &session_id, "DUY-SEC-AWSKEY")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let instruction = "AWS anahtarını appsettings dosyasından kaldır";
    let prepared = ok(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": f3, "mode": "own_proposal", "instruction": instruction }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(
        openai_fix(
            "AWS erişim anahtarını kaldır",
            APPSETTINGS_FILE,
            AWS_LINE_FIND,
            AWS_LINE_REPLACE,
        )
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    let fix_unverified = decided["fix_id"].as_str().unwrap().to_string();
    env.sink.arm_cancel_rescan(env.engine.clone());
    let (_, applied) = approve_fix(env, &fix_unverified);
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "unverified");
    assert_eq!(applied["approval"]["result"]["finding_status"], "fixed_unverified");
    session_id
}

#[test]
fn report_model_and_export_cover_the_full_session_and_mask_secrets() {
    let env = TestEnv::new("report-full", Some("sample-dotnet"));
    let session_id = build_full_session(&env);

    // Preview: sections present/omitted, summary counts, formats.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let keys = section_keys(&preview);
    assert_eq!(
        keys,
        vec![
            "summary".to_string(),
            "kb_versions".to_string(),
            "findings_decisions".to_string(),
            "approvals_changes".to_string(),
            "rescans".to_string(),
        ]
    );
    let omitted: Vec<&str> = preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for key in ["package_updates", "active_test", "test_results", "git_ci", "d_events"] {
        assert!(omitted.contains(&key), "omitted section {key}: {omitted:?}");
    }
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    let summary = &preview["content"]["summary"];
    assert_eq!(summary["findings_total"], counts["total"]);
    assert_eq!(counts["total"], 7, "6 findings + 1 superseding finding from the still_open rescan");
    for status in ["open", "untouched_user_decision", "risk_accepted", "fixed_unverified", "verified"] {
        assert_eq!(
            summary["findings_by_status"][status], counts["by_status"][status],
            "status count mirrors findings.counts for {status}"
        );
    }
    assert_eq!(summary["findings_by_status"]["fixed_unverified"], 1);
    assert_eq!(summary["findings_by_status"]["untouched_user_decision"], 1);
    assert_eq!(summary["findings_by_status"]["risk_accepted"], 0);
    assert_eq!(summary["findings_by_status"]["verified"], 0);
    assert_eq!(summary["decisions_total"], 7);
    assert_eq!(summary["applied_changes"], 3);
    assert_eq!(summary["rescans_verified"], 1);
    assert_eq!(summary["rescans_still_open"], 1);
    assert_eq!(summary["rescans_unverified"], 1);
    let formats = preview["formats"].as_array().unwrap();
    assert_eq!(formats[0], json!({ "format": "pdf", "supported": false, "reason_code": "pdf_not_supported_in_build" }));
    assert_eq!(formats[1], json!({ "format": "html", "supported": true }));
    assert_eq!(formats[2], json!({ "format": "markdown", "supported": true }));
    let stem = preview["content"]["suggested_file_name"].as_str().unwrap();
    assert!(stem.starts_with("duyarga-kanit-raporu-"), "file name stem: {stem}");
    assert!(stem.ends_with("-ws"), "file name carries date + session info: {stem}");

    // Masking in the preview model: no raw secret shape, masked forms present,
    // and the AI key (present in the decision note) never appears.
    let preview_text = preview.to_string();
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, OPENAI_KEY] {
        assert!(!preview_text.contains(raw), "raw secret leaked into preview: {raw}");
    }
    assert!(preview_text.contains(MASKED_AWS), "masked AWS key shown");
    assert!(preview_text.contains(MASKED_PASSWORD), "masked connection-string password shown");
    assert!(preview_text.contains("k9Qv••••••••d5Sg"), "masked JWT secret shown");
    assert!(preview_text.contains("sk-t••••••••7kQ2"), "AI key shape masked in free-text note");
    assert!(preview_text.contains("Kendi önerimi uygula"));
    assert!(preview_text.contains("AWS anahtarını appsettings dosyasından kaldır"));
    assert!(preview_text.contains("hâlâ açık"));
    assert!(preview_text.contains("düzeltildi (doğrulanmadı)"));

    // Export to a temp directory (outside the workspace).
    let out_dir = env.root.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let html_path = out_dir.join("rapor.html");
    let html_path_str = html_path.to_string_lossy().to_string();
    let exported = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path_str }),
    ));
    assert_eq!(exported["session_id"], session_id.as_str());
    assert_eq!(exported["format"], "html");
    assert_eq!(exported["file_name"], "rapor.html");
    assert_eq!(exported["target_path"], html_path_str.as_str());
    assert!(exported["report_id"].as_str().unwrap().len() > 10);
    assert!(exported["created_at"].as_str().unwrap().ends_with('Z'));
    let html_bytes = fs::read(&html_path).unwrap();
    assert_eq!(exported["bytes"], html_bytes.len());
    assert_eq!(exported["sha256"], duyarga_wsops::sha256_hex(&html_bytes));
    let html = String::from_utf8(html_bytes.clone()).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("lang=\"tr\""));
    // preview matches export content: every preview section title, table title
    // and the suggested file name appear in the exported HTML.
    for section in preview["content"]["sections"].as_array().unwrap() {
        let title = section["title"].as_str().unwrap();
        assert!(html.contains(title), "exported HTML contains section title {title}");
        for table in section["tables"].as_array().unwrap() {
            let ttitle = table["title"].as_str().unwrap();
            assert!(html.contains(ttitle), "exported HTML contains table {ttitle}");
        }
    }
    assert!(html.contains(stem), "suggested file name is rendered");
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, OPENAI_KEY] {
        assert!(!html.contains(raw), "raw secret leaked into exported HTML: {raw}");
    }
    assert!(html.contains(MASKED_AWS));
    assert!(!html.contains("Paket güncellemeleri"), "omitted sections are not rendered");

    // Existing target without overwrite → typed error, file untouched, no row.
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path_str }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetExists, "{e:?}");
    assert_eq!(fs::read(&html_path).unwrap(), html_bytes);

    // Overwrite true → succeeds and records a new row.
    let overwritten = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path_str, "overwrite": true }),
    ));
    assert_ne!(overwritten["report_id"], exported["report_id"]);
    let html2 = fs::read_to_string(&html_path).unwrap();
    assert!(html2.starts_with("<!DOCTYPE html>"));
    assert_eq!(fs::read(&html_path).unwrap().len(), overwritten["bytes"].as_u64().unwrap() as usize);

    // Markdown export: same model, masked, deterministic structure.
    let md_path = out_dir.join("rapor.md");
    let md_path_str = md_path.to_string_lossy().to_string();
    let md_export = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path_str }),
    ));
    assert_eq!(md_export["format"], "markdown");
    let md = fs::read_to_string(&md_path).unwrap();
    assert!(md.starts_with("# Kanıt Raporu\n"));
    for section in preview["content"]["sections"].as_array().unwrap() {
        let title = section["title"].as_str().unwrap();
        assert!(md.contains(title), "exported Markdown contains section title {title}");
    }
    assert!(md.contains(&format!("- **Dosya:** {stem}")));
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, OPENAI_KEY] {
        assert!(!md.contains(raw), "raw secret leaked into exported Markdown: {raw}");
    }
    assert!(md.contains(MASKED_AWS));
    assert!(md.contains(MASKED_PASSWORD));

    // PDF: honest typed error, nothing written.
    let pdf_path = out_dir.join("rapor.pdf");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "pdf", "target_path": pdf_path.to_string_lossy() }),
    ));
    assert_eq!(e.code, ErrorCode::ReportFormatUnsupported, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["supported_formats"], json!(["html", "markdown"]));
    assert!(!pdf_path.exists(), "no fake PDF is written");

    // Bad paths and unknown session.
    let missing_dir = out_dir.join("no-such-dir").join("rapor.html");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": missing_dir.to_string_lossy() }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetInvalid, "{e:?}");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": "relative/rapor.html" }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetInvalid);
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": out_dir.to_string_lossy() }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetInvalid);
    let e = err(env.engine.call("reports.preview", json!({ "session_id": "no-such-session" })));
    assert_eq!(e.code, ErrorCode::SessionNotFound);
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": "no-such-session", "format": "html", "target_path": html_path_str }),
    ));
    assert_eq!(e.code, ErrorCode::SessionNotFound);

    // `reports` rows: one per successful export (html, html overwrite, markdown).
    let db = env.db();
    let conn = db.conn();
    let rows = reports_repo::for_session(&conn, &session_id).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].id, exported["report_id"].as_str().unwrap());
    assert_eq!(rows[0].format, "html");
    assert_eq!(rows[0].target_path, html_path_str);
    assert_eq!(rows[0].bytes, html_bytes.len() as u64);
    assert_eq!(rows[0].sha256, duyarga_wsops::sha256_hex(&html_bytes));
    assert_eq!(rows[0].created_at.ends_with('Z'), true);
    assert_eq!(rows[1].id, overwritten["report_id"].as_str().unwrap());
    assert_eq!(rows[2].format, "markdown");
    assert_eq!(rows[2].target_path, md_path_str);
    let stored = reports_repo::get(&conn, rows[2].id.as_str()).unwrap().unwrap();
    assert_eq!(stored, rows[2]);
    drop(conn);
    drop(db);

    // Reopen persistence: a fresh engine on the same data dir still previews
    // the session and sees the same report rows.
    let reopened = TestEnv::open_engine(&env.data_dir, &env.sink, &env.transport, &env.secrets);
    let preview_again = ok(reopened.call("reports.preview", json!({ "session_id": session_id })));
    assert_eq!(section_keys(&preview_again), keys);
    assert_eq!(preview_again["content"]["summary"]["decisions_total"], 7);
    let db2 = env.db();
    let conn2 = db2.conn();
    let rows_again = reports_repo::for_session(&conn2, &session_id).unwrap();
    assert_eq!(rows_again.len(), 3);
}

#[test]
fn preview_after_a_scan_only_session_omits_change_sections() {
    let env = TestEnv::new("report-scan-only", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);

    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    assert_eq!(
        section_keys(&preview),
        vec!["summary".to_string(), "kb_versions".to_string(), "findings_decisions".to_string()]
    );
    let omitted: Vec<&str> = preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for key in [
        "approvals_changes",
        "rescans",
        "package_updates",
        "active_test",
        "test_results",
        "git_ci",
        "d_events",
    ] {
        assert!(omitted.contains(&key), "omitted {key}: {omitted:?}");
    }
    let summary = &preview["content"]["summary"];
    assert_eq!(summary["findings_total"], 6);
    assert_eq!(summary["decisions_total"], 0);
    assert_eq!(summary["applied_changes"], 0);
    assert_eq!(summary["rescans_verified"], 0);

    // Export an HTML file from this session: change sections stay absent.
    let out_dir = env.root.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let target = out_dir.join("tarama.html");
    let exported = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": target.to_string_lossy() }),
    ));
    assert_eq!(exported["format"], "html");
    let html = fs::read_to_string(&target).unwrap();
    assert!(html.contains("Özet"));
    assert!(html.contains("Bilgi tabanı ve kural sürümleri"));
    assert!(html.contains("Bulgular ve kararlar"));
    for absent in [
        "Onaylar ve değişiklikler",
        "Yeniden tarama doğrulamaları",
        "Paket güncellemeleri",
        "Aktif test",
        "Test sonuçları",
        "Git/CI eylemleri",
        "D olay özeti",
    ] {
        assert!(!html.contains(absent), "empty section rendered: {absent}");
    }
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, OPENAI_KEY] {
        assert!(!html.contains(raw));
    }
    // The masked secret snippet from the scan finding is present.
    assert!(html.contains("AKIA••••••••"), "masked snippet from the scan finding");
}
