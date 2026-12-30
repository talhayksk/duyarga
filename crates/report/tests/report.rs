//! Seam: report crate - masking parity with the bundled secret rules, content
//! model, HTML/Markdown renderers, PDF typed error, export path handling.
//! Core integration tests (`crates/core/tests/report.rs`) cover the full
//! session flow through `reports.preview` / `reports.export`.

use duyarga_contract::commands::ReportContent;
use duyarga_contract::vocab::{
    Confidence, FindingStatus, Origin, ReportFormat, ScanKind, ScanStatus, ScanTrigger, Severity,
    SessionStatus, WorkspaceKind,
};
use duyarga_report::mask::{redact, SECRET_PATTERNS};
use duyarga_report::{
    build_content, export_bytes, render, render_html, render_markdown, ReportErrorKind,
};
use duyarga_store::repos::reports::SessionReportData;
use duyarga_store::rows::*;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const RAW_AWS: &str = "AKIAZ7Q2M4X9T8K3L5P6";
const RAW_PASSWORD: &str = "Sup3rS3cret!Pass";
const RAW_JWT: &str = "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg";
const RAW_AI_KEY: &str = "sk-test-SECRET-key-7kQ2";
const NOW: &str = "2026-12-22T14:18:05.123Z";

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-report-test-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn secret_patterns_from_seed() -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kb/seed/rules");
    let mut out = Vec::new();
    for pack in ["dotnet_csharp.rulepack.json", "angular_ts.rulepack.json"] {
        let raw = fs::read_to_string(root.join(pack)).unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        for rule in value["rules"].as_array().unwrap() {
            if rule["class"] == "secret" {
                out.push(rule["pattern"].as_str().unwrap().to_string());
            }
        }
    }
    assert!(!out.is_empty());
    out
}

#[test]
fn secret_patterns_mirror_every_bundled_secret_rule() {
    let seed = secret_patterns_from_seed();
    let ours: Vec<&str> = SECRET_PATTERNS.iter().map(|p| p.pattern).collect();
    for pattern in seed {
        assert!(
            ours.contains(&pattern.as_str()),
            "bundled secret rule pattern is missing from report masking: {pattern}"
        );
    }
}

#[test]
fn redact_masks_bundled_secrets_and_ai_key_shapes() {
    let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIBogIBAAJBAK\n-----END RSA PRIVATE KEY-----";
    let text = format!(
        "AccessKey: {RAW_AWS}\nConn: Server=x;Password={RAW_PASSWORD};Trusted=1\n\"JwtSecret\": \"{RAW_JWT}\"\nkey: {RAW_AI_KEY}\nGoogle: AIza{}\nStripe: sk_live_0123456789abcdef0123\nGitHub: ghp_{}\n{pem}\nAlready masked: AKIA••••••••L5P6",
        "A".repeat(35),
        "b".repeat(36)
    );
    let masked = redact(&text);
    for raw in [
        RAW_AWS,
        RAW_PASSWORD,
        RAW_JWT,
        RAW_AI_KEY,
        "sk_live_0123456789abcdef0123",
        "MIIBogIBAAJBAK",
    ] {
        assert!(!masked.contains(raw), "raw secret survived redaction: {raw}");
    }
    assert!(!masked.contains(&"A".repeat(35)), "google key masked");
    assert!(!masked.contains(&"b".repeat(36)), "github token masked");
    assert!(masked.contains("AKIA••••••••L5P6"), "aws mask present");
    assert!(masked.contains("Sup3••••••••Pass"), "connection string password mask");
    assert!(masked.contains("••••••••"), "mask marker present");
    assert!(
        masked.contains("Already masked: AKIA••••••••L5P6"),
        "already-masked values are left untouched"
    );
}

fn workspace_row() -> WorkspaceRow {
    WorkspaceRow {
        id: "ws-1".into(),
        name: "Sipariş Yönetimi".into(),
        path: "C:/work/SiparisYonetimi".into(),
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
    }
}

fn session_row() -> SessionRow {
    SessionRow {
        id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        title: "Tarama oturumu - 2026-12-22".into(),
        status: SessionStatus::Active,
        started_at: NOW.into(),
        ended_at: None,
        app_version: "0.1.0".into(),
        kb_snapshot_version: Some("2026.12.21".into()),
        rule_pack_versions_json: Some(r#"{"angular_ts":"2026.12.1","dotnet_csharp":"2026.12.1"}"#.into()),
    }
}

fn scan_row(id: &str, kind: ScanKind) -> ScanRow {
    ScanRow {
        id: id.into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        kind,
        trigger: if kind == ScanKind::Rescan { ScanTrigger::Verification } else { ScanTrigger::User },
        parents_json: None,
        status: ScanStatus::Completed,
        started_at: NOW.into(),
        finished_at: Some(NOW.into()),
        duration_ms: Some(1200),
        files_total: Some(12),
        files_scanned: Some(12),
        files_skipped_json: Some("[]".into()),
        kb_snapshot_version: "2026.12.21".into(),
        rule_pack_versions_json: r#"{"angular_ts":"2026.12.1","dotnet_csharp":"2026.12.1"}"#.into(),
        summary_json: None,
        error_code: None,
        error_message: None,
    }
}

fn finding_row(id: &str, title: &str, origin: Origin, severity: Severity, status: FindingStatus) -> FindingRow {
    FindingRow {
        id: id.into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        origin,
        rule_id: Some("DUY-TEST-001".into()),
        rule_pack_version: Some("2026.12.1".into()),
        title: title.into(),
        description: "desc".into(),
        why: None,
        fix_guidance_json: None,
        cwe_id: Some("CWE-79".into()),
        cwe_title: None,
        category: None,
        severity,
        severity_source: Some("rule".into()),
        confidence: Some(Confidence::High),
        file_path: Some("src/App.cs".into()),
        start_line: Some(3),
        end_line: Some(3),
        location_json: r#"{"file":"src/App.cs","start_line":3,"end_line":3}"#.into(),
        snippet_masked: Some("\"AccessKey\": \"AKIA••••••••L5P6\"".into()),
        snippet_sha256: Some("0".repeat(64)),
        dependency_json: None,
        fingerprint: format!("fp-{id}"),
        status,
        status_note: None,
        first_scan_id: Some("scan-1".into()),
        last_scan_id: Some("scan-1".into()),
        verified_by_scan_id: None,
        supersedes_finding_id: None,
        first_seen_at: NOW.into(),
        last_seen_at: NOW.into(),
        verified_at: None,
        fixed_at: None,
        created_at: NOW.into(),
        updated_at: NOW.into(),
    }
}

fn empty_data() -> SessionReportData {
    SessionReportData {
        session: session_row(),
        workspace: workspace_row(),
        scans: Vec::new(),
        findings: Vec::new(),
        decisions: Vec::new(),
        fixes: Vec::new(),
        approvals: Vec::new(),
        ai_calls: Vec::new(),
        snapshots: Vec::new(),
        update_runs: Vec::new(),
        active_runs: Vec::new(),
        active_authorizations: Vec::new(),
        active_evidence: Vec::new(),
        test_runs: Vec::new(),
        test_results: Vec::new(),
        generated_tests: Vec::new(),
        updates: Vec::new(),
        git_actions: Vec::new(),
        pr_records: Vec::new(),
        auto_plans: Vec::new(),
        auto_plan_steps: Vec::new(),
    }
}

fn rich_data() -> SessionReportData {
    let mut data = empty_data();
    data.scans = vec![
        scan_row("scan-1", ScanKind::Passive),
        scan_row("scan-2", ScanKind::Rescan),
    ];
    data.findings = vec![
        finding_row("f1", "XSS <script>alert('x')</script>", Origin::Code, Severity::High, FindingStatus::Verified),
        finding_row("f2", "Gömülü sır", Origin::Secret, Severity::High, FindingStatus::FixedUnverified),
    ];
    data.decisions = vec![
        DecisionRow {
            id: "d1".into(),
            finding_id: "f1".into(),
            session_id: "sess-1".into(),
            option: "apply_own".into(),
            status_before: FindingStatus::Open,
            status_after: FindingStatus::Verified,
            user_note: Some(format!("Not: {RAW_AWS}; Password={RAW_PASSWORD}; {RAW_AI_KEY}")),
            own_proposal_text: Some(format!("Talimat: {RAW_AI_KEY} ve Password={RAW_PASSWORD};"),),
            ai_call_id: Some("ai-1".into()),
            fix_id: Some("fix-1".into()),
            approval_id: Some("ap-1".into()),
            rescan_scan_id: Some("scan-2".into()),
            outcome: Some("verified".into()),
            is_bulk: false,
            decided_by: "yerel kullanıcı".into(),
            decided_at: NOW.into(),
            client_request_id: None,
        },
        DecisionRow {
            id: "d2".into(),
            finding_id: "f2".into(),
            session_id: "sess-1".into(),
            option: "solve".into(),
            status_before: FindingStatus::Open,
            status_after: FindingStatus::FixedUnverified,
            user_note: None,
            own_proposal_text: None,
            ai_call_id: None,
            fix_id: Some("fix-2".into()),
            approval_id: Some("ap-2".into()),
            rescan_scan_id: None,
            outcome: Some("unverified".into()),
            is_bulk: false,
            decided_by: "yerel kullanıcı".into(),
            decided_at: NOW.into(),
            client_request_id: None,
        },
    ];
    let diff = format!(
        "--- a/src/App.cs\n+++ b/src/App.cs\n@@ -1,2 +1,2 @@\n-\"AccessKey\": \"{RAW_AWS}\"\n+\"AccessKey\": \"\"\n"
    );
    data.fixes = vec![
        FixRow {
            id: "fix-1".into(),
            session_id: "sess-1".into(),
            finding_id: Some("f1".into()),
            test_result_id: None,
            update_id: None,
            origin: "ai_own_proposal".into(),
            ai_call_id: Some("ai-1".into()),
            state: "applied".into(),
            base_manifest_json: r#"[{"path":"src/App.cs","sha256":"aa"}]"#.into(),
            files_json: serde_json::to_string(&vec![serde_json::json!({
                "path": "src/App.cs",
                "change_type": "modified",
                "added": 1,
                "removed": 1,
                "is_test_file": false,
                "diff": diff
            })])
            .unwrap(),
            diff_json: serde_json::to_string(&serde_json::json!({
                "schema": "duyarga.fixdiff/v1",
                "summary": "Kullanıcı talimatı uygulandı",
                "edits": [],
                "own_proposal_text": "Talimat: BinaryFormatter yerine System.Text.Json kullan"
            }))
            .unwrap(),
            summary_added: 1,
            summary_removed: 1,
            guard_result: "ok".into(),
            touches_tests: false,
            test_expectation_changed: false,
            approval_id: Some("ap-1".into()),
            snapshot_id: Some("snap-1".into()),
            applied_at: Some(NOW.into()),
            rescan_scan_id: Some("scan-2".into()),
            rescan_outcome: Some("verified".into()),
            reverted_at: None,
            invalidated_reason: None,
            created_at: NOW.into(),
            root_cause: None,
            rerun_run_id: None,
            rerun_outcome: None,
            rerun_note: None,
        },
        FixRow {
            id: "fix-2".into(),
            session_id: "sess-1".into(),
            finding_id: Some("f2".into()),
            test_result_id: None,
            update_id: None,
            origin: "ai_solve".into(),
            ai_call_id: None,
            state: "applied".into(),
            base_manifest_json: r#"[{"path":"src/App.cs","sha256":"bb"}]"#.into(),
            files_json: "[]".into(),
            diff_json: r#"{"schema":"duyarga.fixdiff/v1","summary":"Düzeltme denemesi","edits":[]}"#.into(),
            summary_added: 0,
            summary_removed: 0,
            guard_result: "ok".into(),
            touches_tests: false,
            test_expectation_changed: false,
            approval_id: Some("ap-2".into()),
            snapshot_id: None,
            applied_at: Some(NOW.into()),
            rescan_scan_id: None,
            rescan_outcome: Some("unverified".into()),
            reverted_at: None,
            invalidated_reason: None,
            created_at: NOW.into(),
            root_cause: None,
            rerun_run_id: None,
            rerun_outcome: None,
            rerun_note: None,
        },
    ];
    data.approvals = vec![ApprovalRow {
        id: "ap-1".into(),
        session_id: Some("sess-1".into()),
        kind: "fix_apply".into(),
        subject_type: "fix".into(),
        subject_id: "fix-1".into(),
        status: "executed".into(),
        payload_json: r#"{"kind":"fix_apply"}"#.into(),
        payload_hash: "h".into(),
        confirmations_json: None,
        client_request_id: None,
        requested_at: NOW.into(),
        decided_at: Some(NOW.into()),
        decided_by: Some("yerel kullanıcı".into()),
        executed_at: Some(NOW.into()),
        invalidated_reason: None,
        result_json: Some(
            r#"{"fix_id":"fix-1","snapshot_id":"snap-1","rescan_scan_id":"scan-2","rescan_outcome":"verified","finding_id":"f1","finding_status":"verified"}"#.into(),
        ),
    }];
    data.ai_calls = vec![AiCallRow {
        id: "ai-1".into(),
        session_id: Some("sess-1".into()),
        workspace_id: Some("ws-1".into()),
        provider: "openai".into(),
        model: "gpt-4o-mini".into(),
        base_url: None,
        purpose: "own_proposal_to_diff".into(),
        linked_entity_type: Some("finding".into()),
        linked_entity_id: Some("f1".into()),
        context_manifest_json: r#"{"items":[{"content":"SECRET-CONTEXT-CONTENT-NEVER-IN-REPORT"}],"schema":"duyarga.ai_context/v1","provider":"openai","model":"gpt-4o-mini","request_kind":"own_proposal_to_diff","not_sent":[]}"#.into(),
        context_hash: "ctx-hash".into(),
        context_bytes: 10,
        status: "succeeded".into(),
        decided_at: Some(NOW.into()),
        decided_by: Some("yerel kullanıcı".into()),
        started_at: Some(NOW.into()),
        finished_at: Some(NOW.into()),
        http_status: Some(200),
        error_code: None,
        error_message: Some("raw AI response body must not appear".into()),
        prompt_tokens: None,
        completion_tokens: None,
        response_sha256: Some("r".into()),
        client_request_id: None,
        created_at: NOW.into(),
    }];
    data.update_runs = vec![UpdateRunRow {
        id: "run-1".into(),
        kind: "kb".into(),
        trigger: "manual".into(),
        started_at: NOW.into(),
        finished_at: Some(NOW.into()),
        status: "succeeded".into(),
        from_version: Some("2026.12.21".into()),
        to_version: Some("2026.12.22".into()),
        source: Some("osv+kev+epss".into()),
        bytes_in: 1024,
        error_code: None,
        error_message: None,
    }];
    data
}

#[test]
fn content_model_has_only_sections_with_data_and_masks_everything() {
    let mut empty = empty_data();
    empty.session.kb_snapshot_version = None;
    empty.session.rule_pack_versions_json = None;
    let content = build_content(&empty, NOW).unwrap();
    assert_eq!(
        content.sections.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(),
        vec!["summary"]
    );
    assert_eq!(content.summary.included_sections, vec!["summary".to_string()]);
    for omitted in [
        "kb_versions",
        "findings_decisions",
        "approvals_changes",
        "rescans",
        "package_updates",
        "active_test",
        "test_results",
        "git_ci",
        "d_events",
    ] {
        assert!(content.summary.omitted_sections.contains(&omitted.to_string()), "omitted {omitted}");
    }
    assert_eq!(content.suggested_file_name, "duyarga-kanit-raporu-2026-12-22-1418-siparisyonetimi");

    let rich = build_content(&rich_data(), NOW).unwrap();
    assert_eq!(
        rich.sections.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(),
        vec!["summary", "kb_versions", "findings_decisions", "approvals_changes", "rescans"]
    );
    for omitted in ["package_updates", "active_test", "test_results", "git_ci", "d_events"] {
        assert!(rich.summary.omitted_sections.contains(&omitted.to_string()));
        assert!(!rich.summary.included_sections.contains(&omitted.to_string()));
    }
    assert_eq!(rich.summary.findings_total, 2);
    assert_eq!(rich.summary.findings_by_status.len(), 5);
    assert_eq!(rich.summary.findings_by_status["verified"], 1);
    assert_eq!(rich.summary.findings_by_status["fixed_unverified"], 1);
    assert_eq!(rich.summary.decisions_total, 2);
    assert_eq!(rich.summary.applied_changes, 2);
    assert_eq!(rich.summary.rescans_verified, 1);
    assert_eq!(rich.summary.rescans_unverified, 1);
    assert_eq!(rich.summary.rescans_still_open, 0);

    let json = serde_json::to_string(&rich).unwrap();
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, RAW_AI_KEY] {
        assert!(!json.contains(raw), "raw secret in preview model: {raw}");
    }
    assert!(!json.contains("SECRET-CONTEXT-CONTENT-NEVER-IN-REPORT"), "AI context content is never included");
    assert!(json.contains("AKIA••••••••L5P6"), "masked secret kept");
    assert!(json.contains("sk-t••••••••7kQ2"), "AI key shape masked in notes/instructions");
    assert!(json.contains("Kendi önerimi uygula"), "decision option label");
    assert!(json.contains("Kendi öneri metni"), "own proposal text is included");
    assert!(json.contains("doğrulanamadı"), "unverified outcome is shown honestly");
}

#[test]
fn html_is_escaped_self_contained_and_deterministic() {
    let content = build_content(&rich_data(), NOW).unwrap();
    let html = render_html(&content);
    let again = render_html(&content);
    assert_eq!(html, again, "HTML rendering is deterministic");
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("<html lang=\"tr\">"));
    assert!(html.contains("<style>"));
    assert!(!html.contains("<script>alert"), "user text is escaped, no raw script tag");
    assert!(html.contains("&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"));
    assert!(!html.contains("Paket güncellemeleri"), "omitted sections are not rendered");
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, RAW_AI_KEY, "SECRET-CONTEXT-CONTENT-NEVER-IN-REPORT"] {
        assert!(!html.contains(raw), "raw secret in HTML: {raw}");
    }
    assert!(html.contains("Bu rapor cihazınızda oluşturuldu; hiçbir yere otomatik gönderilmez."));
    assert!(html.contains("id=\"bolum-rescans\""));
    assert!(html.contains("Yeniden tarama doğrulamaları"));
    assert!(html.contains("src/App.cs"), "file path rendered");
}

#[test]
fn markdown_is_deterministic_and_matches_the_same_model() {
    let content = build_content(&rich_data(), NOW).unwrap();
    let md = render_markdown(&content);
    assert_eq!(md, render_markdown(&content), "Markdown rendering is deterministic");
    assert!(md.starts_with("# Kanıt Raporu\n"));
    assert!(md.contains("## Özet"));
    assert!(md.contains("## Bulgular ve kararlar"));
    assert!(md.contains("## Onaylar ve değişiklikler"));
    assert!(md.contains("## Yeniden tarama doğrulamaları"));
    assert!(!md.contains("## Paket güncellemeleri"));
    assert!(!md.contains("<script>alert"), "user text is escaped in Markdown too");
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, RAW_AI_KEY] {
        assert!(!md.contains(raw), "raw secret in Markdown: {raw}");
    }
    assert!(md.contains("AKIA••••••••L5P6"));
}

#[test]
fn pdf_export_returns_a_typed_unsupported_error() {
    let content = build_content(&empty_data(), NOW).unwrap();
    let err = render(ReportFormat::Pdf, &content).expect_err("pdf is not supported");
    assert_eq!(err.kind, ReportErrorKind::FormatUnsupported);
    assert!(err.message.contains("PDF"));
    let html = render(ReportFormat::Html, &content).unwrap();
    assert!(html.contains("Kanıt Raporu"));
    let md = render(ReportFormat::Markdown, &content).unwrap();
    assert!(md.contains("Kanıt Raporu"));
}

#[test]
fn export_helpers_validate_paths_check_overwrite_and_write_atomically() {
    let dir = temp_dir("export");
    assert_eq!(
        export_bytes("relative/rapor.html", b"x", false).unwrap_err().kind,
        ReportErrorKind::TargetInvalid
    );
    let missing_parent = dir.join("no-such-dir").join("rapor.html");
    assert_eq!(
        export_bytes(&missing_parent.to_string_lossy(), b"x", false).unwrap_err().kind,
        ReportErrorKind::TargetInvalid
    );
    assert_eq!(
        export_bytes(&dir.to_string_lossy(), b"x", false).unwrap_err().kind,
        ReportErrorKind::TargetInvalid,
        "a directory is not a target"
    );

    let target = dir.join("rapor.html");
    let target_str = target.to_string_lossy().to_string();
    export_bytes(&target_str, b"first", false).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"first");
    let err = export_bytes(&target_str, b"second", false).unwrap_err();
    assert_eq!(err.kind, ReportErrorKind::TargetExists);
    assert_eq!(fs::read(&target).unwrap(), b"first", "existing target is left untouched");
    export_bytes(&target_str, b"second", true).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"second");

    let names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["rapor.html".to_string()], "no temp files are left behind");
}

#[test]
fn preview_content_and_rendered_output_use_the_same_sections() {
    let content: ReportContent = build_content(&rich_data(), NOW).unwrap();
    let html = render_html(&content);
    let md = render_markdown(&content);
    for section in &content.sections {
        assert!(html.contains(&section.title), "html contains section {}", section.key);
        assert!(md.contains(&section.title), "markdown contains section {}", section.key);
        for table in &section.tables {
            assert!(html.contains(&table.title), "html contains table {}", table.title);
            assert!(md.contains(&table.title), "markdown contains table {}", table.title);
            for cell in table.columns.iter().chain(table.rows.iter().flatten()) {
                let escaped = duyarga_report::html::escape_html(cell);
                assert!(html.contains(&escaped), "html contains table cell {cell:?}");
            }
        }
    }
    assert!(md.contains(&content.suggested_file_name));
    assert!(html.contains(&content.suggested_file_name));
}

#[test]
fn test_results_section_lists_runs_failed_tests_location_and_the_skipped_note() {
    let mut data = empty_data();
    data.test_runs = vec![TestRunRow {
        id: "run-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        framework: "dotnet".into(),
        target: Some("tests/Siparis.Tests/Siparis.Tests.csproj".into()),
        filter: None,
        trigger: "manual".into(),
        status: "completed".into(),
        totals_passed: 1,
        totals_failed: 1,
        totals_skipped: 1,
        totals_total: 3,
        started_at: "2026-12-23T10:00:00.000Z".into(),
        finished_at: Some("2026-12-23T10:00:02.000Z".into()),
        duration_ms: Some(2000),
        error_code: None,
        error_message: None,
        created_at: "2026-12-23T10:00:00.000Z".into(),
    }];
    data.test_results = vec![
        TestResultRow {
            id: "res-f".into(),
            run_id: "run-1".into(),
            test_key: "Siparis.Tests.OrderTests.Import_Throws".into(),
            name: "Siparis.Tests.OrderTests.Import_Throws".into(),
            framework: "dotnet".into(),
            status: "failed".into(),
            duration_ms: Some(12),
            failure_message: Some(format!("Assert.Equal() Failure: key {RAW_AWS} rejected")),
            location_file: Some("tests/Siparis.Tests/OrderTests.cs".into()),
            location_line: Some(42),
            stack_trace: Some("at ... in tests/Siparis.Tests/OrderTests.cs:line 42".into()),
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            is_generated: false,
            created_at: NOW.into(),
        },
        TestResultRow {
            id: "res-s".into(),
            run_id: "run-1".into(),
            test_key: "Siparis.Tests.OrderTests.Pending".into(),
            name: "Siparis.Tests.OrderTests.Pending".into(),
            framework: "dotnet".into(),
            status: "skipped".into(),
            duration_ms: None,
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            is_generated: false,
            created_at: NOW.into(),
        },
        TestResultRow {
            id: "res-p".into(),
            run_id: "run-1".into(),
            test_key: "Siparis.Tests.OrderTests.Creates".into(),
            name: "Siparis.Tests.OrderTests.Creates".into(),
            framework: "dotnet".into(),
            status: "passed".into(),
            duration_ms: Some(5),
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            is_generated: false,
            created_at: NOW.into(),
        },
    ];
    let content = build_content(&data, NOW).unwrap();
    assert!(content.summary.included_sections.contains(&"test_results".to_string()));
    assert!(!content.summary.omitted_sections.contains(&"test_results".to_string()));
    let section = content
        .sections
        .iter()
        .find(|s| s.key == "test_results")
        .expect("test_results section present");
    assert_eq!(section.title, "Test sonuçları");

    let runs = section
        .tables
        .iter()
        .find(|t| t.title == "Test çalıştırmaları")
        .expect("runs table");
    assert_eq!(&runs.rows[0][..4], &["run-1", ".NET/C#", "tests/Siparis.Tests/Siparis.Tests.csproj", "tamamlandı"]);
    assert_eq!(&runs.rows[0][4..8], &["1", "1", "1", "3"]);
    assert_eq!(runs.rows[0][8], "2000 ms");
    assert_eq!(runs.rows[0][10], "2026-12-23T10:00:02.000Z");
    assert_eq!(runs.rows[0][11], "—");

    let failed = section
        .tables
        .iter()
        .find(|t| t.title == "Başarısız testler")
        .expect("failed tests table");
    assert_eq!(failed.rows.len(), 1, "passed and skipped tests are not in the failed table");
    assert_eq!(failed.rows[0][0], "run-1");
    assert_eq!(failed.rows[0][1], "Siparis.Tests.OrderTests.Import_Throws");
    assert!(failed.rows[0][2].contains("Assert.Equal() Failure"));
    assert!(!failed.rows[0][2].contains(RAW_AWS), "failure message is masked");
    assert_eq!(failed.rows[0][3], "tests/Siparis.Tests/OrderTests.cs:42");

    // Skipped tests are listed separately with the "never passed" note.
    let skipped = section
        .items
        .iter()
        .find(|i| i.title == "Atlanan testler")
        .expect("skipped note");
    assert!(skipped.fields.iter().any(|f| f.label == "Atlanan test sayısı" && f.value == "1"));
    assert!(skipped.fields.iter().any(|f| f.value == "Atlanan testler geçti sayılmaz."));
    assert_eq!(skipped.body.as_deref(), Some("Siparis.Tests.OrderTests.Pending"));

    // HTML and Markdown carry the same masked section.
    let html = render_html(&content);
    let md = render_markdown(&content);
    for doc in [&html, &md] {
        assert!(doc.contains("Test sonuçları"));
        assert!(doc.contains("Test çalıştırmaları"));
        assert!(doc.contains("Başarısız testler"));
        assert!(doc.contains("tests/Siparis.Tests/OrderTests.cs:42"));
        assert!(doc.contains("Atlanan testler geçti sayılmaz."));
        assert!(!doc.contains(RAW_AWS), "raw secret masked in rendered output");
    }
}

#[test]
fn test_results_section_reports_generated_files_test_fixes_expectation_and_revert() {
    let mut data = empty_data();
    data.test_runs = vec![
        TestRunRow {
            id: "run-gen".into(),
            session_id: "sess-1".into(),
            workspace_id: "ws-1".into(),
            framework: "dotnet".into(),
            target: Some("tests/Order.Tests/Order.Tests.csproj".into()),
            filter: None,
            trigger: "generated_tests".into(),
            status: "completed".into(),
            totals_passed: 2,
            totals_failed: 1,
            totals_skipped: 1,
            totals_total: 4,
            started_at: "2026-12-24T09:00:00.000Z".into(),
            finished_at: Some("2026-12-24T09:00:02.000Z".into()),
            duration_ms: Some(2000),
            error_code: None,
            error_message: None,
            created_at: "2026-12-24T09:00:00.000Z".into(),
        },
        TestRunRow {
            id: "run-rerun".into(),
            session_id: "sess-1".into(),
            workspace_id: "ws-1".into(),
            framework: "dotnet".into(),
            target: Some("tests/Order.Tests/Order.Tests.csproj".into()),
            filter: Some("Siparis.Tests.OrderTests.Import_Throws".into()),
            trigger: "fix_rerun".into(),
            status: "completed".into(),
            totals_passed: 1,
            totals_failed: 0,
            totals_skipped: 0,
            totals_total: 1,
            started_at: "2026-12-24T09:01:00.000Z".into(),
            finished_at: Some("2026-12-24T09:01:01.000Z".into()),
            duration_ms: Some(1000),
            error_code: None,
            error_message: None,
            created_at: "2026-12-24T09:01:00.000Z".into(),
        },
    ];
    data.test_results = vec![TestResultRow {
        id: "res-gen".into(),
        run_id: "run-gen".into(),
        test_key: "Siparis.Tests.OrderApiTests.ListsOrders".into(),
        name: "Siparis.Tests.OrderApiTests.ListsOrders".into(),
        framework: "dotnet".into(),
        status: "passed".into(),
        duration_ms: Some(5),
        failure_message: None,
        location_file: None,
        location_line: None,
        stack_trace: None,
        remaining_steps_json: None,
        screenshot_path: None,
        output_excerpt: None,
        created_at: "2026-12-24T09:00:01.000Z".into(),
        is_generated: true,
    }];
    let generated_files = serde_json::json!([
        {
            "path": "tests/Order.Tests/OrderApiTests.cs",
            "is_new": true,
            "change_type": "add",
            "content_sha256": "a",
            "diff": "+public class OrderApiTests {}",
            "content": "public class OrderApiTests {}",
            "expectation_changed": false
        },
        {
            "path": "tests/Order.Tests/OrderTests.cs",
            "is_new": false,
            "change_type": "modify",
            "content_sha256": "b",
            "base_sha256": "c",
            "diff": "-        Assert.Equal(1, 1);\n+        Assert.Equal(2, 1 + 1);",
            "content": "x",
            "expectation_changed": true
        }
    ])
    .to_string();
    data.generated_tests = vec![GeneratedTestRow {
        id: "gen-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        target: "dotnet".into(),
        ai_call_id: Some("call-1".into()),
        selection_json: r#"{"modules":[{"name":"Siparis.Application/SiparisService"}]}"#.into(),
        files_json: generated_files,
        state: "approved_written".into(),
        approval_id: Some("ap-gen".into()),
        snapshot_id: Some("snap-gen".into()),
        run_id: Some("run-gen".into()),
        guard_result: "expectation_requires_confirm".into(),
        test_expectation_changed: true,
        expectation_change_files_json: r#"["tests/Order.Tests/OrderTests.cs"]"#.into(),
        created_at: "2026-12-24T08:59:00.000Z".into(),
        written_at: Some("2026-12-24T09:00:00.000Z".into()),
    }];
    let secret_root_cause = format!("ImportLimit 1.0m döndürüyor; anahtar {RAW_AWS} sızdı");
    let expected_root_cause = redact(&secret_root_cause);
    let expectation_files = serde_json::json!([{
        "path": "tests/Order.Tests/OrderTests.cs",
        "change_type": "modified",
        "added": 1,
        "removed": 1,
        "is_test_file": true,
        "diff": "-        Assert.Equal(13.0m, x);\n+        Assert.Equal(12.0m, x);"
    }])
    .to_string();
    data.fixes = vec![
        FixRow {
            id: "fix-1".into(),
            session_id: "sess-1".into(),
            finding_id: None,
            test_result_id: Some("res-failed".into()),
            update_id: None,
            origin: "ai_test_fix".into(),
            ai_call_id: Some("call-2".into()),
            state: "applied".into(),
            base_manifest_json: r#"[{"path":"src/OrderService.cs","sha256":"aa"}]"#.into(),
            files_json: serde_json::json!([{
                "path": "src/OrderService.cs",
                "change_type": "modified",
                "added": 1,
                "removed": 1,
                "is_test_file": false,
                "diff": "-        return 1.0m;\n+        return 13.0m;"
            }])
            .to_string(),
            diff_json: serde_json::json!({
                "schema": "duyarga.fixdiff/v1",
                "summary": "Sınırı düzelt",
                "root_cause": secret_root_cause,
                "edits": [],
                "test_key": "Siparis.Tests.OrderTests.Import_Throws",
                "test_name": "Siparis.Tests.OrderTests.Import_Throws"
            })
            .to_string(),
            summary_added: 1,
            summary_removed: 1,
            guard_result: "ok".into(),
            touches_tests: false,
            test_expectation_changed: false,
            approval_id: Some("ap-fix".into()),
            snapshot_id: Some("snap-fix".into()),
            applied_at: Some("2026-12-24T09:01:00.000Z".into()),
            rescan_scan_id: None,
            rescan_outcome: Some("verified".into()),
            reverted_at: None,
            invalidated_reason: None,
            created_at: "2026-12-24T08:59:30.000Z".into(),
            root_cause: Some(secret_root_cause.clone()),
            rerun_run_id: Some("run-rerun".into()),
            rerun_outcome: Some("passed".into()),
            rerun_note: None,
        },
        FixRow {
            id: "fix-2".into(),
            session_id: "sess-1".into(),
            finding_id: None,
            test_result_id: Some("res-failed-2".into()),
            update_id: None,
            origin: "ai_test_fix".into(),
            ai_call_id: Some("call-3".into()),
            state: "reverted".into(),
            base_manifest_json: r#"[{"path":"tests/Order.Tests/OrderTests.cs","sha256":"bb"}]"#.into(),
            files_json: expectation_files,
            diff_json: serde_json::json!({
                "schema": "duyarga.fixdiff/v1",
                "summary": "Beklenen değeri güncelle",
                "root_cause": "Beklenen değer güncel değil.",
                "edits": [],
                "test_key": "Siparis.Tests.OrderTests.Import_Throws",
                "test_name": "Siparis.Tests.OrderTests.Import_Throws"
            })
            .to_string(),
            summary_added: 1,
            summary_removed: 1,
            guard_result: "expectation_requires_confirm".into(),
            touches_tests: true,
            test_expectation_changed: true,
            approval_id: Some("ap-fix-2".into()),
            snapshot_id: Some("snap-fix-2".into()),
            applied_at: Some("2026-12-24T09:02:00.000Z".into()),
            rescan_scan_id: None,
            rescan_outcome: Some("still_open".into()),
            reverted_at: Some("2026-12-24T09:03:00.000Z".into()),
            invalidated_reason: None,
            created_at: "2026-12-24T09:01:30.000Z".into(),
            root_cause: Some("Beklenen değer güncel değil.".into()),
            rerun_run_id: Some("run-rerun-2".into()),
            rerun_outcome: Some("skipped".into()),
            rerun_note: Some("Test atlandı; geçti sayılmaz ve doğrulanmış sayılmaz.".into()),
        },
    ];

    let content = build_content(&data, "2026-12-24T09:05:00.000Z").unwrap();
    assert!(content.summary.included_sections.contains(&"test_results".to_string()));
    let section = content
        .sections
        .iter()
        .find(|s| s.key == "test_results")
        .expect("test_results section present");
    let section_text = format!("{section:?}");

    // Generated test files written + run totals/outcome.
    let generated = section
        .tables
        .iter()
        .find(|t| t.title == "Üretilen test dosyaları")
        .expect("generated files table");
    assert_eq!(
        &generated.rows[0][..2],
        &["gen-1", ".NET/C#"]
    );
    assert!(generated.rows[0][2].contains("tests/Order.Tests/OrderApiTests.cs (+add)"));
    assert!(generated.rows[0][2].contains("tests/Order.Tests/OrderTests.cs (modify)"));
    assert_eq!(generated.rows[0][3], "run-gen");
    assert_eq!(
        generated.rows[0][4],
        "tamamlandı (geçti 2, kaldı 1, atlandı 1, toplam 4)"
    );
    assert_eq!(generated.rows[0][5], "var");
    assert_eq!(generated.rows[0][6], "2026-12-24T09:00:00.000Z");

    // Test fix item: verified, root cause masked, rerun outcome.
    let fix_verified = section
        .items
        .iter()
        .find(|i| i.title == "Test düzeltmesi fix-1 — düzeltildi ve doğrulandı")
        .expect("verified test fix item");
    let root_cause_field = fix_verified
        .fields
        .iter()
        .find(|f| f.label == "Kök neden")
        .unwrap();
    assert_eq!(root_cause_field.value, expected_root_cause);
    assert!(!root_cause_field.value.contains(RAW_AWS), "root cause is masked");
    assert!(fix_verified.fields.iter().any(|f| f.label == "Yeniden çalıştırma" && f.value == "run-rerun (geçti)"));
    assert!(fix_verified.fields.iter().any(|f| f.label == "Yeniden çalıştırma sonucu" && f.value == "geçti"));
    assert!(fix_verified.fields.iter().any(|f| f.label == "Test" && f.value == "Siparis.Tests.OrderTests.Import_Throws"));
    let body = fix_verified.body.as_deref().unwrap_or("");
    assert!(body.contains("src/OrderService.cs"));
    assert!(body.contains("+        return 13.0m;"));

    // Second test fix: skipped rerun ⇒ "hâlâ başarısız (test atlandı...)" and revert event.
    let fix_still = section
        .items
        .iter()
        .find(|i| i.title == "Test düzeltmesi fix-2 — hâlâ başarısız (test atlandı; doğrulanmış sayılmaz)")
        .expect("skipped rerun item");
    assert!(fix_still.fields.iter().any(|f| f.label == "Not" && f.value.contains("Test atlandı")));
    assert!(fix_still.fields.iter().any(|f| f.label == "Geri alma" && f.value == "2026-12-24T09:03:00.000Z"));
    let revert_item = section
        .items
        .iter()
        .find(|i| i.title == "Geri alma — fix-2")
        .expect("revert event item");
    assert!(revert_item.fields.iter().any(|f| f.label == "Geri alma zamanı" && f.value == "2026-12-24T09:03:00.000Z"));
    assert!(revert_item.fields.iter().any(|f| f.value.contains("Dosyalar önceki haline döndürüldü")));

    // Expectation changes are separate items (one per source).
    let expectation_items: Vec<_> = section
        .items
        .iter()
        .filter(|i| i.title.starts_with("Test beklentisi değişikliği:"))
        .collect();
    assert_eq!(expectation_items.len(), 2, "generated + test fix expectation items");
    let gen_expectation = expectation_items
        .iter()
        .find(|i| i.title == "Test beklentisi değişikliği: tests/Order.Tests/OrderTests.cs" && i.fields.iter().any(|f| f.label == "Kaynak" && f.value == "Üretilen testler"))
        .expect("generated expectation item");
    assert!(gen_expectation.fields.iter().any(|f| f.value == "kullanıcı onayıyla uygulandı"));
    let fix_expectation = expectation_items
        .iter()
        .find(|i| i.fields.iter().any(|f| f.label == "Kaynak" && f.value == "AI test düzeltmesi"))
        .expect("test fix expectation item");
    assert!(fix_expectation.fields.iter().any(|f| f.label == "Düzeltme" && f.value == "fix-2"));
    assert!(fix_expectation.fields.iter().any(|f| f.value == "kullanıcı onayıyla uygulandı (geri alındı)"));

    assert!(!section_text.contains(RAW_AWS), "raw secret never reaches the test results section");

    // Deterministic across builds; HTML and Markdown carry the same model.
    let again = build_content(&data, "2026-12-24T09:05:00.000Z").unwrap();
    assert_eq!(content, again);
    let html = render_html(&content);
    let md = render_markdown(&content);
    for doc in [&html, &md] {
        for needle in [
            "Test sonuçları",
            "Üretilen test dosyaları",
            "Test düzeltmesi fix-1 — düzeltildi ve doğrulandı",
            "hâlâ başarısız (test atlandı; doğrulanmış sayılmaz)",
            "Test beklentisi değişikliği: tests/Order.Tests/OrderTests.cs",
            "Geri alma — fix-2",
        ] {
            assert!(doc.contains(needle), "rendered report missing {needle}");
        }
        assert!(!doc.contains(RAW_AWS), "raw secret leaked into rendered report");
    }

    // A proposal that was never written (no runs, no test fixes) still omits the section.
    let mut proposed_only = empty_data();
    proposed_only.generated_tests = vec![GeneratedTestRow {
        state: "proposed".into(),
        run_id: None,
        written_at: None,
        ..data.generated_tests[0].clone()
    }];
    let omitted = build_content(&proposed_only, "2026-12-24T09:05:00.000Z").unwrap();
    assert!(omitted.summary.omitted_sections.contains(&"test_results".to_string()));
    assert!(!omitted.summary.included_sections.contains(&"test_results".to_string()));
}

#[test]
fn test_results_section_reports_e2e_steps_screenshot_output_and_playwright_labels() {
    let mut data = empty_data();
    data.test_runs = vec![TestRunRow {
        id: "run-e2e".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        framework: "angular_e2e".into(),
        target: Some("playwright.config.ts".into()),
        filter: Some("siparis".into()),
        trigger: "generated_tests".into(),
        status: "completed".into(),
        totals_passed: 1,
        totals_failed: 2,
        totals_skipped: 1,
        totals_total: 4,
        started_at: "2026-12-24T10:00:00.000Z".into(),
        finished_at: Some("2026-12-24T10:00:04.000Z".into()),
        duration_ms: Some(4000),
        error_code: None,
        error_message: None,
        created_at: "2026-12-24T10:00:00.000Z".into(),
    }];
    data.test_results = vec![
        TestResultRow {
            id: "res-e2e-pass".into(),
            run_id: "run-e2e".into(),
            test_key: "e2e/siparis-listesi.spec.ts > Sipariş listesi".into(),
            name: "Sipariş listesi".into(),
            framework: "angular_e2e".into(),
            status: "passed".into(),
            duration_ms: Some(900),
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            created_at: "2026-12-24T10:00:01.000Z".into(),
            is_generated: true,
        },
        TestResultRow {
            id: "res-e2e-fail".into(),
            run_id: "run-e2e".into(),
            test_key: "e2e/siparis-detayi.spec.ts > Sipariş detayı".into(),
            name: "Sipariş detayı".into(),
            framework: "angular_e2e".into(),
            status: "failed".into(),
            duration_ms: Some(1500),
            failure_message: Some(
                "expect(locator).toBeVisible() failed\nKanıt: ilk denemede kaldı (son denemede geçti; flaky)."
                    .into(),
            ),
            location_file: Some("e2e/siparis-detayi.spec.ts".into()),
            location_line: Some(14),
            stack_trace: Some("Error: expect(locator).toBeVisible() failed".into()),
            remaining_steps_json: Some(r#"["formu doldur","gönder"]"#.into()),
            screenshot_path: Some("shots/0123456789abcdef.png".into()),
            output_excerpt: Some(format!("stderr: {RAW_AWS}")),
            created_at: "2026-12-24T10:00:02.000Z".into(),
            is_generated: true,
        },
        TestResultRow {
            id: "res-e2e-fail-2".into(),
            run_id: "run-e2e".into(),
            test_key: "e2e/sepete-ekle.spec.ts > Sepete ekle".into(),
            name: "Sepete ekle".into(),
            framework: "angular_e2e".into(),
            status: "failed".into(),
            duration_ms: Some(300),
            failure_message: Some("Timeout 5000ms exceeded".into()),
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            created_at: "2026-12-24T10:00:03.000Z".into(),
            is_generated: true,
        },
        TestResultRow {
            id: "res-e2e-skip".into(),
            run_id: "run-e2e".into(),
            test_key: "e2e/iptal.spec.ts > Satır atlama".into(),
            name: "Satır atlama".into(),
            framework: "angular_e2e".into(),
            status: "skipped".into(),
            duration_ms: None,
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps_json: None,
            screenshot_path: None,
            output_excerpt: None,
            created_at: "2026-12-24T10:00:04.000Z".into(),
            is_generated: true,
        },
    ];
    let e2e_files = serde_json::json!([
        {
            "path": "e2e/siparis-detayi.spec.ts",
            "is_new": true,
            "change_type": "add",
            "content_sha256": "a",
            "diff": "+test('Sipariş detayı', async ({ page }) => {});",
            "content": "x",
            "expectation_changed": false
        },
        {
            "path": "e2e/siparis-listesi.spec.ts",
            "is_new": true,
            "change_type": "add",
            "content_sha256": "b",
            "diff": "+test('Sipariş listesi', async ({ page }) => {});",
            "content": "y",
            "expectation_changed": false
        },
        {
            "path": "playwright.config.ts",
            "is_new": true,
            "change_type": "add",
            "content_sha256": "c",
            "diff": "+export default defineConfig({});",
            "content": "z",
            "expectation_changed": false
        }
    ])
    .to_string();
    data.generated_tests = vec![GeneratedTestRow {
        id: "gen-e2e".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        target: "angular_e2e".into(),
        ai_call_id: Some("call-e2e".into()),
        selection_json: r#"{"base_url":"https://staging.example.com","flows":[{"name":"Sipariş listesi","description":"Liste görünür"}]}"#.into(),
        files_json: e2e_files,
        state: "approved_written".into(),
        approval_id: Some("ap-e2e".into()),
        snapshot_id: Some("snap-e2e".into()),
        run_id: Some("run-e2e".into()),
        guard_result: "ok".into(),
        test_expectation_changed: false,
        expectation_change_files_json: "[]".into(),
        created_at: "2026-12-24T09:59:00.000Z".into(),
        written_at: Some("2026-12-24T10:00:00.000Z".into()),
    }];
    data.approvals = vec![ApprovalRow {
        id: "ap-e2e".into(),
        session_id: Some("sess-1".into()),
        kind: "test_write".into(),
        subject_type: "generated_test".into(),
        subject_id: "gen-e2e".into(),
        status: "executed".into(),
        payload_json: "{}".into(),
        payload_hash: "hash".into(),
        confirmations_json: None,
        client_request_id: None,
        requested_at: "2026-12-24T09:59:30.000Z".into(),
        decided_at: Some("2026-12-24T10:00:00.000Z".into()),
        decided_by: Some("yerel kullanıcı".into()),
        executed_at: Some("2026-12-24T10:00:00.000Z".into()),
        invalidated_reason: None,
        result_json: Some(
            serde_json::json!({
                "generated_test_id": "gen-e2e",
                "snapshot_id": "snap-e2e",
                "test_run_id": "run-e2e"
            })
            .to_string(),
        ),
    }];
    let ai_call = |id: &str, target_kind: &str| AiCallRow {
        id: id.into(),
        session_id: Some("sess-1".into()),
        workspace_id: Some("ws-1".into()),
        provider: "openai".into(),
        model: "gpt-4o-mini".into(),
        base_url: None,
        purpose: "generate_tests".into(),
        linked_entity_type: Some("test_generation".into()),
        linked_entity_id: Some("ws-1".into()),
        context_manifest_json: serde_json::json!({
            "request_kind": "generate_tests",
            "items": [{ "key": "target_kind", "content": target_kind }]
        })
        .to_string(),
        context_hash: "h".into(),
        context_bytes: 10,
        status: "succeeded".into(),
        decided_at: Some("2026-12-24T09:59:40.000Z".into()),
        decided_by: Some("yerel kullanıcı".into()),
        started_at: Some("2026-12-24T09:59:40.000Z".into()),
        finished_at: Some("2026-12-24T09:59:45.000Z".into()),
        http_status: Some(200),
        error_code: None,
        error_message: None,
        prompt_tokens: Some(10),
        completion_tokens: Some(20),
        response_sha256: None,
        client_request_id: None,
        created_at: "2026-12-24T09:59:30.000Z".into(),
    };
    data.ai_calls = vec![
        ai_call("call-e2e", "angular_e2e"),
        ai_call("call-dotnet", "dotnet"),
    ];

    let content = build_content(&data, "2026-12-24T10:05:00.000Z").unwrap();
    assert!(content.summary.included_sections.contains(&"test_results".to_string()));
    let section = content
        .sections
        .iter()
        .find(|s| s.key == "test_results")
        .expect("test_results section present");

    // Runs table: the playwright framework label and the generated trigger run.
    let runs = section
        .tables
        .iter()
        .find(|t| t.title == "Test çalıştırmaları")
        .expect("runs table");
    assert_eq!(runs.rows[0][1], "Angular e2e (Playwright)");
    assert_eq!(runs.rows[0][2], "playwright.config.ts");
    assert_eq!(runs.rows[0][3], "tamamlandı");
    assert_eq!(&runs.rows[0][4..8], &["1", "2", "1", "4"]);

    // Failed tests table gains steps/screenshot/output columns only when present.
    let failed = section
        .tables
        .iter()
        .find(|t| t.title == "Başarısız testler")
        .expect("failed tests table");
    assert_eq!(
        failed.columns,
        vec![
            "Çalıştırma",
            "Test",
            "Hata mesajı",
            "Konum",
            "Kalan adımlar",
            "Ekran görüntüsü",
            "Çıktı"
        ]
    );
    let first = &failed.rows[0];
    assert_eq!(first[0], "run-e2e");
    assert_eq!(first[1], "Sipariş detayı");
    assert!(first[2].contains("Kanıt: ilk denemede kaldı"));
    assert_eq!(first[3], "e2e/siparis-detayi.spec.ts:14");
    assert_eq!(first[4], "formu doldur → gönder");
    assert_eq!(first[5], "shots/0123456789abcdef.png");
    assert!(first[6].starts_with("stderr: "));
    assert!(!first[6].contains(RAW_AWS), "output excerpt is masked");
    let second = &failed.rows[1];
    assert_eq!(second[1], "Sepete ekle");
    assert_eq!(&second[4..7], &["—", "—", "—"], "absent e2e evidence renders as a dash");

    // Skipped note and generated e2e files table.
    let skipped = section
        .items
        .iter()
        .find(|i| i.title == "Atlanan testler")
        .expect("skipped note");
    assert!(skipped.fields.iter().any(|f| f.value == "Atlanan testler geçti sayılmaz."));
    assert!(skipped.body.as_deref().unwrap_or("").contains("Satır atlama"));
    let generated = section
        .tables
        .iter()
        .find(|t| t.title == "Üretilen test dosyaları")
        .expect("generated files table");
    assert_eq!(&generated.rows[0][..2], &["gen-e2e", "Angular e2e"]);
    assert!(generated.rows[0][2].contains("e2e/siparis-listesi.spec.ts (+add)"));
    assert!(generated.rows[0][2].contains("playwright.config.ts (+add)"));
    assert_eq!(generated.rows[0][3], "run-e2e");
    assert_eq!(
        generated.rows[0][4],
        "tamamlandı (geçti 1, kaldı 2, atlandı 1, toplam 4)"
    );
    assert_eq!(generated.rows[0][5], "yok");

    // Approvals section: the e2e AI purpose and test-write labels, .NET label unchanged.
    let approvals = content
        .sections
        .iter()
        .find(|s| s.key == "approvals_changes")
        .expect("approvals section present");
    let ai_table = approvals
        .tables
        .iter()
        .find(|t| t.title.starts_with("AI "))
        .expect("ai calls table");
    let purposes: Vec<&str> = ai_table.rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(purposes, vec!["Test üretimi (Angular e2e)", "Test üretimi (.NET)"]);
    let approval_table = approvals
        .tables
        .iter()
        .find(|t| t.title == "Onaylar")
        .expect("approvals table");
    assert_eq!(approval_table.rows[0][1], "Test dosyası yazma");
    assert_eq!(approval_table.rows[0][2], "gen-e2e (generated_test)");

    // Determinism, masking and the rendered HTML/Markdown carry the same model.
    assert!(!format!("{content:?}").contains(RAW_AWS), "raw secret never reaches any section");
    let again = build_content(&data, "2026-12-24T10:05:00.000Z").unwrap();
    assert_eq!(content, again);
    let html = render_html(&content);
    let md = render_markdown(&content);
    for doc in [&html, &md] {
        for needle in [
            "Angular e2e (Playwright)",
            "Kalan adımlar",
            "Ekran görüntüsü",
            "formu doldur → gönder",
            "shots/0123456789abcdef.png",
            "Test üretimi (Angular e2e)",
            "Test üretimi (.NET)",
            "Angular e2e",
        ] {
            assert!(doc.contains(needle), "rendered report missing {needle}");
        }
        assert!(!doc.contains(RAW_AWS), "raw secret leaked into rendered report");
    }
}

#[test]
fn git_ci_section_lists_actions_prs_and_plan_steps_masked_and_deterministic() {
    let mut data = empty_data();
    data.git_actions = vec![
        GitActionRow {
            id: "ga-1".into(),
            session_id: "sess-1".into(),
            approval_id: Some("ap-1".into()),
            kind: "commit".into(),
            status: "succeeded".into(),
            files_json: Some(r#"["src/App.cs"]"#.into()),
            branch: Some("feature/x".into()),
            remote: Some("origin".into()),
            remote_url: Some("https://github.com/acme/app".into()),
            commit_sha: Some("abc1234def".into()),
            pr_number: None,
            pr_url: None,
            output_summary: Some("stdout: ok".into()),
            error_code: None,
            error_message: None,
            started_at: "2026-12-28T10:00:00.000Z".into(),
            finished_at: Some("2026-12-28T10:00:01.000Z".into()),
        },
        GitActionRow {
            id: "ga-2".into(),
            session_id: "sess-1".into(),
            approval_id: Some("ap-2".into()),
            kind: "push".into(),
            status: "failed".into(),
            files_json: None,
            branch: Some("feature/x".into()),
            remote: Some("origin".into()),
            remote_url: Some("https://github.com/acme/app".into()),
            commit_sha: Some("abc1234def".into()),
            pr_number: None,
            pr_url: None,
            output_summary: Some(format!("stderr: token {RAW_AWS} rejected")),
            error_code: Some("GIT_PUSH_FAILED".into()),
            error_message: Some(format!("push failed with {RAW_AWS}")),
            started_at: "2026-12-28T10:01:00.000Z".into(),
            finished_at: Some("2026-12-28T10:01:01.000Z".into()),
        },
        GitActionRow {
            id: "ga-3".into(),
            session_id: "sess-1".into(),
            approval_id: Some("ap-3".into()),
            kind: "pr_create".into(),
            status: "succeeded".into(),
            files_json: Some(r#"["src/App.cs"]"#.into()),
            branch: Some("feature/x".into()),
            remote: Some("origin".into()),
            remote_url: Some("https://github.com/acme/app".into()),
            commit_sha: Some("abc1234def".into()),
            pr_number: Some(7),
            pr_url: Some("https://github.com/acme/app/pull/7".into()),
            output_summary: Some("PR #7 açıldı".into()),
            error_code: None,
            error_message: None,
            started_at: "2026-12-28T10:02:00.000Z".into(),
            finished_at: Some("2026-12-28T10:02:01.000Z".into()),
        },
    ];
    data.pr_records = vec![PrRecordRow {
        id: "pr-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        git_action_id: Some("ga-3".into()),
        number: 7,
        url: "https://github.com/acme/app/pull/7".into(),
        title: "fix: XSS".into(),
        head_branch: "feature/x".into(),
        base_branch: "main".into(),
        repo_owner: Some("acme".into()),
        repo_name: Some("app".into()),
        remote_name: Some("origin".into()),
        head_sha: Some("abc1234def".into()),
        state: "open".into(),
        last_ci_status: "failed".into(),
        last_ci_checked_at: Some("2026-12-28T10:05:00.000Z".into()),
        last_ci_summary_json: Some(
            serde_json::json!({
                "overall": "failed",
                "failed_step_name": "test",
                "failed_step_url": "https://github.com/acme/app/runs/2",
                "failed_step_summary": "2 test kaldı",
                "checks": [
                    { "name": "build", "status": "completed", "conclusion": "success" },
                    { "name": "test", "status": "completed", "conclusion": "failure" }
                ]
            })
            .to_string(),
        ),
    }];
    data.auto_plans = vec![AutoPlanRow {
        id: "plan-1".into(),
        session_id: "sess-1".into(),
        state: "stopped_failed".into(),
        base_head_sha: "abc1234def".into(),
        created_at: "2026-12-28T10:00:00.000Z".into(),
        closed_at: Some("2026-12-28T10:06:00.000Z".into()),
        close_reason: Some("ci_failed".into()),
    }];
    data.auto_plan_steps = vec![
        AutoPlanStepRow {
            id: "step-1".into(),
            plan_id: "plan-1".into(),
            ord: 1,
            kind: "branch_create".into(),
            params_json: "{}".into(),
            params_edited: false,
            state: "succeeded".into(),
            approval_id: None,
            git_action_id: Some("ga-1".into()),
            error_message: None,
            result_summary: Some("Dal oluşturuldu".into()),
        },
        AutoPlanStepRow {
            id: "step-5".into(),
            plan_id: "plan-1".into(),
            ord: 5,
            kind: "ci_watch".into(),
            params_json: r#"{"pr_id":"pr-1"}"#.into(),
            params_edited: false,
            state: "failed".into(),
            approval_id: None,
            git_action_id: None,
            error_message: Some("CI kaldı: test".into()),
            result_summary: Some("Başarısız adım: test (https://github.com/acme/app/runs/2)".into()),
        },
    ];

    let content = build_content(&data, NOW).unwrap();
    assert!(content.summary.included_sections.contains(&"git_ci".to_string()));
    assert!(!content.summary.omitted_sections.contains(&"git_ci".to_string()));
    assert!(content.summary.omitted_sections.contains(&"d_events".to_string()));
    let section = content.sections.iter().find(|s| s.key == "git_ci").unwrap();
    assert_eq!(section.title, "Git/CI eylemleri");
    let actions = section.tables.iter().find(|t| t.title == "Git eylemleri").unwrap();
    assert_eq!(actions.columns.len(), 8);
    assert_eq!(actions.rows.len(), 3);
    assert_eq!(actions.rows[0][0], "Commit");
    assert_eq!(actions.rows[0][1], "başarılı");
    assert_eq!(actions.rows[0][4], "abc1234def");
    assert_eq!(actions.rows[1][1], "başarısız");
    assert!(actions.rows[1][7].starts_with("GIT_PUSH_FAILED: push failed with "));
    assert!(!actions.rows[1][7].contains(RAW_AWS), "the raw key never appears in the report");
    assert!(actions.rows[2][5].contains("#7 https://github.com/acme/app/pull/7"));

    let prs = section.tables.iter().find(|t| t.title == "Pull request ve CI").unwrap();
    assert_eq!(prs.rows.len(), 1);
    assert_eq!(prs.rows[0][0], "#7");
    assert_eq!(prs.rows[0][4], "kaldı");
    assert!(prs.rows[0][6].contains("test"));
    assert!(prs.rows[0][6].contains("https://github.com/acme/app/runs/2"));
    assert!(prs.rows[0][6].contains("2 test kaldı"));

    let plan_steps = section
        .tables
        .iter()
        .find(|t| t.title == "Otomatik seçim planı adımları")
        .unwrap();
    assert_eq!(plan_steps.rows.len(), 2);
    assert_eq!(plan_steps.rows[0][2], "Dal oluştur");
    assert_eq!(plan_steps.rows[0][3], "başarılı");
    assert_eq!(plan_steps.rows[1][3], "başarısız");
    assert!(plan_steps.rows[1][5].contains("CI kaldı: test"));

    // Plan items carry the state and close reason.
    assert!(section.items.iter().any(|i| i.title.contains("Otomatik seçim planı")
        && i.fields.iter().any(|f| f.label == "Kapatılma nedeni" && f.value == "ci_failed")));
    assert!(section.items.iter().any(|i| i.title == "Pull request #7 - fix: XSS"
        && i.fields.iter().any(|f| f.label == "Başarısız adım" && f.value == "test")
        && i.fields.iter().any(|f| f.label == "Başarısız adım bağlantısı")));
    assert!(section.items.iter().any(|i| i.title == "Git eylemi - Push (başarısız)"));

    // Rendered HTML/Markdown carry the section; secrets are masked; deterministic.
    let html = render_html(&content);
    let md = render_markdown(&content);
    for rendered in [&html, &md] {
        assert!(rendered.contains("Git/CI eylemleri"));
        assert!(rendered.contains("Pull request ve CI"));
        assert!(rendered.contains("abc1234def"));
        assert!(rendered.contains("Otomatik seçim planı adımları"));
        assert!(!rendered.contains(RAW_AWS));
    }
    let again = build_content(&data, NOW).unwrap();
    assert_eq!(content, again);

    // Without any git data the section is omitted again.
    let empty = build_content(&empty_data(), NOW).unwrap();
    assert!(empty.summary.omitted_sections.contains(&"git_ci".to_string()));
    assert!(!empty.summary.included_sections.contains(&"git_ci".to_string()));
}

#[test]
fn git_ci_section_renders_ci_error_and_unknown_status_without_false_pass() {
    let mut data = empty_data();
    data.pr_records = vec![PrRecordRow {
        id: "pr-2".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        git_action_id: None,
        number: 8,
        url: "https://github.com/acme/app/pull/8".into(),
        title: "fix: y".into(),
        head_branch: "feature/y".into(),
        base_branch: "main".into(),
        repo_owner: Some("acme".into()),
        repo_name: Some("app".into()),
        remote_name: Some("origin".into()),
        head_sha: Some("ffff000".into()),
        state: "open".into(),
        last_ci_status: "pending".into(),
        last_ci_checked_at: Some("2026-12-28T10:05:00.000Z".into()),
        last_ci_summary_json: Some(
            serde_json::json!({
                "overall": "pending",
                "checks": [{ "name": "build", "status": "in_progress" }],
                "error": "GITHUB_API_ERROR: connection reset"
            })
            .to_string(),
        ),
    }];
    let content = build_content(&data, NOW).unwrap();
    let md = render_markdown(&content);
    assert!(md.contains("Pull request ve CI"));
    assert!(md.contains("çalışıyor"));
    assert!(md.contains("connection reset"));
    assert!(md.contains("GITHUB"));
    assert!(!md.contains("geçti"));
}

// ---------------------------------------------------------------------------
// Round 14 / S0: ReportGroup grouping, family parity fixture, HTML/Markdown
// group rendering and VS-07 brand palette (architecture §14.1).
// ---------------------------------------------------------------------------

const FAMILY_FIXTURE: &str = include_str!("../../../fixtures/finding-families.json");

fn family_fixture() -> Value {
    serde_json::from_str(FAMILY_FIXTURE).expect("fixture is valid JSON")
}

#[test]
fn finding_families_fixture_parity_for_cases_and_summaries() {
    use duyarga_contract::commands::ReportGroup;
    use duyarga_contract::finding::Location;
    use duyarga_report::families::{classify_family, group_summary, FamilyInput};

    let fixture = family_fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 20, "fixture covers all priority rows");
    for case in cases {
        let input = &case["input"];
        let name = case["name"].as_str().unwrap_or("?");
        let origin = match input["origin"].as_str().unwrap() {
            "code" => Origin::Code,
            "secret" => Origin::Secret,
            "dependency" => Origin::Dependency,
            "active" => Origin::Active,
            other => panic!("{name}: unknown origin {other}"),
        };
        let location: Option<Location> = if input["location"].is_null() {
            None
        } else {
            Some(serde_json::from_value(input["location"].clone()).expect("location parses"))
        };
        let family = classify_family(&FamilyInput {
            origin,
            rule_id: input["rule_id"].as_str(),
            cwe_id: input["cwe_id"].as_str(),
            cwe_title: input["cwe_title"].as_str(),
            location: location.as_ref(),
            check_class: None,
        });
        assert_eq!(family.key, case["expected"]["key"].as_str().unwrap(), "{name}: key");
        assert_eq!(family.title, case["expected"]["title"].as_str().unwrap(), "{name}: title");
    }

    let summaries = fixture["summaries"].as_array().expect("summaries");
    assert!(summaries.len() >= 4, "fixture covers highest-severity/None/zero/all-status cases");
    for case in summaries {
        let name = case["name"].as_str().unwrap_or("?");
        let group: ReportGroup =
            serde_json::from_value(case["group"].clone()).expect("group parses");
        assert_eq!(group_summary(&group), case["summary"].as_str().unwrap(), "{name}");
    }
}

fn custom_finding(
    id: &str,
    title: &str,
    origin: Origin,
    severity: Severity,
    status: FindingStatus,
    rule_id: Option<&str>,
    cwe_id: Option<&str>,
    cwe_title: Option<&str>,
    location_json: &str,
) -> FindingRow {
    let mut row = finding_row(id, title, origin, severity, status);
    row.rule_id = rule_id.map(|s| s.to_string());
    row.cwe_id = cwe_id.map(|s| s.to_string());
    row.cwe_title = cwe_title.map(|s| s.to_string());
    row.location_json = location_json.to_string();
    row.file_path = None;
    row
}

fn grouped_data() -> SessionReportData {
    let mut data = empty_data();
    // 3 XSS findings (2 high + 1 medium), one critical deserialization, one
    // secret, one rule-only, one dependency family, one single-member group.
    data.findings = vec![
        custom_finding("x1", "XSS <script>alert('x')</script>", Origin::Code, Severity::High, FindingStatus::Open, Some("DUY-NG-001"), Some("CWE-79"), Some("Cross-site Scripting"), r#"{"file":"src/a.ts","start_line":1,"end_line":1}"#),
        custom_finding("x2", "İkinci XSS", Origin::Code, Severity::High, FindingStatus::Verified, Some("DUY-NET-010"), Some("CWE-79"), None, r#"{"file":"src/b.cs","start_line":2,"end_line":2}"#),
        custom_finding("x3", "Üçüncü XSS", Origin::Code, Severity::Medium, FindingStatus::UntouchedUserDecision, Some("DUY-NG-001"), Some("CWE-79"), None, r#"{"file":"src/c.ts","start_line":3,"end_line":3}"#),
        custom_finding("d1", "BinaryFormatter", Origin::Code, Severity::Critical, FindingStatus::Open, Some("DUY-NET-001"), Some("CWE-502"), Some("Deserialization"), r#"{"file":"src/d.cs","start_line":4,"end_line":4}"#),
        custom_finding("s1", "AWS anahtarı", Origin::Secret, Severity::High, FindingStatus::Open, Some("DUY-SEC-AWSKEY"), None, None, r#"{"file":"src/appsettings.json","start_line":5,"end_line":5}"#),
        custom_finding("r1", "Kural bulgusu", Origin::Code, Severity::Low, FindingStatus::Open, Some("DUY-NET-003"), None, None, r#"{"file":"src/e.cs","start_line":6,"end_line":6}"#),
        custom_finding("p1", "Newtonsoft.Json 12.0.3", Origin::Dependency, Severity::High, FindingStatus::Open, None, Some("CWE-502"), None, r#"{"package":"Newtonsoft.Json","ecosystem":"NuGet","version":"12.0.3"}"#),
        custom_finding("o1", "Diğer", Origin::Code, Severity::Unknown, FindingStatus::RiskAccepted, None, None, None, r#"{"file":"src/f.cs","start_line":7,"end_line":7}"#),
    ];
    data.decisions = vec![DecisionRow {
        id: "dec-x".into(),
        finding_id: "x1".into(),
        session_id: "sess-1".into(),
        option: "leave".into(),
        status_before: FindingStatus::Open,
        status_after: FindingStatus::UntouchedUserDecision,
        user_note: None,
        own_proposal_text: None,
        ai_call_id: None,
        fix_id: None,
        approval_id: None,
        rescan_scan_id: None,
        outcome: None,
        is_bulk: false,
        decided_by: "yerel kullanıcı".into(),
        decided_at: NOW.into(),
        client_request_id: None,
    }];
    data
}

#[test]
fn findings_are_grouped_by_family_ordered_and_deterministic() {
    let data = grouped_data();
    let content = build_content(&data, NOW).unwrap();
    let section = content
        .sections
        .iter()
        .find(|s| s.key == "findings_decisions")
        .expect("findings section");
    assert!(section.items.is_empty(), "grouped findings have no section-level items");
    let table_titles: Vec<&str> = section.tables.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(table_titles, vec!["Bulgu aileleri özeti", "Kararlar"]);
    let overview = &section.tables[0];
    assert_eq!(overview.columns, vec!["Aile", "Bulgu", "Özet"]);
    let decisions = &section.tables[1];
    assert_eq!(
        decisions.columns,
        vec![
            "Zaman",
            "Kim",
            "Bulgu",
            "Aile",
            "Seçenek",
            "Kendi önerisi",
            "Sonuç",
            "Durum değişimi",
            "Not"
        ]
    );
    assert_eq!(decisions.rows[0][1], "yerel kullanıcı");
    assert_eq!(decisions.rows[0][3], "XSS (CWE-79)", "Kararlar carries the family title after Bulgu");

    // Groups: order = highest severity desc, count desc, title, key.
    let groups = &section.groups;
    assert_eq!(groups.len(), 6, "no empty group is produced");
    let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "cwe-502",
            "cwe-79",
            "dep-nuget-newtonsoft-json-12-0-3",
            "cwe-798",
            "rule-duy-net-003",
            "origin-code",
        ]
    );
    assert_eq!(groups[0].highest_severity, Some(Severity::Critical));
    assert_eq!(groups[0].count, 1, "a single-finding group is still a group");
    let xss_group = groups.iter().find(|g| g.key == "cwe-79").unwrap();
    assert_eq!(xss_group.count, 3);
    assert_eq!(xss_group.highest_severity, Some(Severity::High));
    assert_eq!(xss_group.severity_counts.critical, 0);
    assert_eq!(xss_group.severity_counts.high, 2);
    assert_eq!(xss_group.severity_counts.medium, 1);
    assert_eq!(xss_group.severity_counts.low, 0);
    assert_eq!(xss_group.severity_counts.info, 0);
    assert_eq!(xss_group.severity_counts.unknown, 0);
    let status_counts = xss_group.status_counts.as_ref().expect("finding group has status_counts");
    assert_eq!(status_counts.len(), 5, "all five fixed status keys are always present");
    assert_eq!(status_counts["open"], 1);
    assert_eq!(status_counts["verified"], 1);
    assert_eq!(status_counts["untouched_user_decision"], 1);
    assert_eq!(status_counts["risk_accepted"], 0);
    assert_eq!(status_counts["fixed_unverified"], 0);
    assert!(xss_group.items.is_empty());
    assert_eq!(xss_group.tables.len(), 1);
    let xss_table = &xss_group.tables[0];
    assert_eq!(xss_table.title, "Bulgular — XSS (CWE-79)");
    assert_eq!(
        xss_table.columns,
        vec!["Önem", "Durum", "Bulgu", "Konum", "Kural", "Kanıt (maskeli)"]
    );
    assert_eq!(xss_table.rows.len(), 3);
    // Within-group order is the existing data order.
    assert_eq!(xss_table.rows[0][2], "XSS <script>alert('x')</script>");
    assert_eq!(xss_table.rows[0][3], "src/a.ts:1");
    assert_eq!(xss_table.rows[0][4], "DUY-NG-001");
    assert_eq!(xss_table.rows[1][2], "İkinci XSS");
    assert_eq!(xss_table.rows[2][1], "dokunulmadı (kullanıcı kararı)");
    // High count-1 groups are ordered by tr-TR title: "Bağımlılık…" before "Gömülü…".
    let high_single: Vec<&str> = groups
        .iter()
        .filter(|g| g.highest_severity == Some(Severity::High) && g.count == 1)
        .map(|g| g.title.as_str())
        .collect();
    assert_eq!(
        high_single,
        vec!["Bağımlılık açığı — Newtonsoft.Json 12.0.3 (NuGet)", "Gömülü sırlar (CWE-798)"]
    );
    // Every group has count >= 1 and matching row/item counts.
    for group in groups {
        assert!(group.count >= 1);
        assert!(group.status_counts.is_some());
        assert_eq!(group.status_counts.as_ref().unwrap().len(), 5);
        if group.tables.len() == 1 {
            assert_eq!(group.tables[0].rows.len() as u32, group.count);
        }
    }
    // No HashMap randomness: two builds serialize to identical bytes.
    let a = serde_json::to_string(&build_content(&grouped_data(), NOW).unwrap()).unwrap();
    let b = serde_json::to_string(&build_content(&grouped_data(), NOW).unwrap()).unwrap();
    assert_eq!(a, b, "ReportContent is byte-identical across builds");
    assert!(!a.contains("HashMap"));
}

#[test]
fn group_ordering_tie_breakers_use_turkish_collation_and_key() {
    use duyarga_contract::commands::{ReportGroup, ReportSeverityCounts};
    use duyarga_report::families::{compare_groups, tr_collate};
    use std::cmp::Ordering;

    // Turkish alphabet: ç after c, ğ after g, ı before i, ö after o, ş after s, ü after u.
    assert_eq!(tr_collate("ç", "d"), Ordering::Less);
    assert_eq!(tr_collate("ğ", "h"), Ordering::Less);
    assert_eq!(tr_collate("ı", "i"), Ordering::Less);
    assert_eq!(tr_collate("I", "İ"), Ordering::Less, "I → ı, İ → i");
    assert_eq!(tr_collate("ş", "t"), Ordering::Less);
    assert_eq!(tr_collate("ü", "v"), Ordering::Less);

    let make = |key: &str, title: &str, count: u32, severity: Option<Severity>| ReportGroup {
        key: key.into(),
        title: title.into(),
        count,
        highest_severity: severity,
        severity_counts: ReportSeverityCounts {
            critical: 0,
            high: 0,
            medium: 0,
            low: 0,
            info: 0,
            unknown: 0,
        },
        status_counts: None,
        items: vec![],
        tables: vec![],
    };
    // Count desc before title.
    assert_eq!(compare_groups(&make("a", "Z", 2, Some(Severity::Low)), &make("b", "A", 1, Some(Severity::Low))), Ordering::Less);
    // Title tr-TR before key.
    assert_eq!(compare_groups(&make("z", "İ", 1, Some(Severity::Low)), &make("a", "I", 1, Some(Severity::Low))), Ordering::Greater);
    // Key is the last tie-breaker.
    assert_eq!(compare_groups(&make("a", "Aynı", 1, Some(Severity::Low)), &make("b", "Aynı", 1, Some(Severity::Low))), Ordering::Less);
    // None highest severity sorts after every severity.
    assert_eq!(compare_groups(&make("a", "A", 9, None), &make("b", "B", 1, Some(Severity::Unknown))), Ordering::Greater);
}

fn active_data() -> SessionReportData {
    let mut data = empty_data();
    data.active_authorizations = vec![AuthorizationRow {
        id: "auth-1".into(),
        workspace_id: "ws-1".into(),
        targets_json: r#"[{"origin":"https://app.example.com","path_prefix":"/"}]"#.into(),
        scope_hash: "scope-hash".into(),
        statement_version: "duyarga-active-terms-v1".into(),
        confirm_ownership: true,
        confirm_terms: true,
        accepted_by: "Ayşe Yılmaz".into(),
        accepted_at: NOW.into(),
    }];
    data.active_runs = vec![ActiveRunRow {
        id: "ar-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        authorization_id: "auth-1".into(),
        approval_id: None,
        scope_hash: "scope-hash".into(),
        check_classes_json: r#"["security_headers_config","tls_basics","auth_required_probe","input_reflection_probe"]"#.into(),
        budget_requests: 200,
        rate_limit_per_sec: 5,
        protected_paths_json: "[]".into(),
        reflection_probes_json: "[]".into(),
        status: "completed".into(),
        stop_reason: None,
        requests_sent: 12,
        findings_count: 5,
        last_request_summary: None,
        started_at: NOW.into(),
        finished_at: Some(NOW.into()),
    }];
    let active_loc = r#"{"url":"https://app.example.com/","host":"app.example.com"}"#;
    data.findings = vec![
        custom_finding("a1", "CSP eksik", Origin::Active, Severity::Medium, FindingStatus::Open, Some("DUY-ACT-001"), Some("CWE-693"), Some("Protection Mechanism Failure"), active_loc),
        custom_finding("a2", "HSTS eksik", Origin::Active, Severity::Low, FindingStatus::Open, Some("DUY-ACT-002"), Some("CWE-319"), Some("Cleartext Transmission"), active_loc),
        custom_finding("a3", "Sertifika süresi", Origin::Active, Severity::Low, FindingStatus::Open, Some("DUY-ACT-010"), Some("CWE-295"), Some("Improper Certificate Validation"), active_loc),
        custom_finding("a4", "Kimlik doğrulama yok", Origin::Active, Severity::High, FindingStatus::Open, Some("DUY-ACT-020"), Some("CWE-306"), Some("Missing Authentication"), active_loc),
        custom_finding("a5", "Yansıma", Origin::Active, Severity::High, FindingStatus::Open, Some("DUY-ACT-021"), Some("CWE-79"), Some("XSS"), active_loc),
    ];
    data.active_evidence = vec![
        ActiveEvidenceViewRow { evidence_id: "e1".into(), run_id: "ar-1".into(), finding_id: "a1".into(), check_class: "security_headers_config".into(), summary: "CSP yok".into(), reproduction_steps_json: r#"["GET /"]"#.into(), created_at: NOW.into(), method: Some("GET".into()), url: Some("https://app.example.com/".into()), request_summary_json: None, response_summary_json: None },
        ActiveEvidenceViewRow { evidence_id: "e2".into(), run_id: "ar-1".into(), finding_id: "a2".into(), check_class: "security_headers_config".into(), summary: "HSTS yok".into(), reproduction_steps_json: "[]".into(), created_at: NOW.into(), method: Some("GET".into()), url: Some("https://app.example.com/".into()), request_summary_json: None, response_summary_json: None },
        ActiveEvidenceViewRow { evidence_id: "e3".into(), run_id: "ar-1".into(), finding_id: "a3".into(), check_class: "tls_basics".into(), summary: "Sertifika".into(), reproduction_steps_json: "[]".into(), created_at: NOW.into(), method: Some("TLS".into()), url: Some("app.example.com:443".into()), request_summary_json: None, response_summary_json: None },
        ActiveEvidenceViewRow { evidence_id: "e4".into(), run_id: "ar-1".into(), finding_id: "a4".into(), check_class: "auth_required_probe".into(), summary: "200 döndü".into(), reproduction_steps_json: "[]".into(), created_at: NOW.into(), method: Some("GET".into()), url: Some("https://app.example.com/admin".into()), request_summary_json: None, response_summary_json: None },
        ActiveEvidenceViewRow { evidence_id: "e5".into(), run_id: "ar-1".into(), finding_id: "a5".into(), check_class: "input_reflection_probe".into(), summary: "Yansıdı".into(), reproduction_steps_json: "[]".into(), created_at: NOW.into(), method: Some("GET".into()), url: Some("https://app.example.com/search?q=x".into()), request_summary_json: None, response_summary_json: None },
    ];
    data
}

#[test]
fn active_test_groups_by_check_class_and_labels_match_the_ui() {
    let data = active_data();
    let content = build_content(&data, NOW).unwrap();
    let section = content
        .sections
        .iter()
        .find(|s| s.key == "active_test")
        .expect("active_test section");
    // Section-level items: only the written authorization record.
    assert_eq!(section.items.len(), 1);
    assert_eq!(section.items[0].title, "Yazılı yetki onayı");
    assert_eq!(section.tables.len(), 1);
    assert_eq!(section.tables[0].title, "Aktif test çalıştırmaları");
    assert!(section.tables[0].rows[0][2].contains("Giriş doğrulama (korumalı yollar)"));
    assert!(section.tables[0].rows[0][2].contains("Girdi yansıması (GET parametresi)"));

    let groups = &section.groups;
    let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
    // High count-1 groups first (tr title: "Girdi…" < "Giriş…"), then medium, then low.
    assert_eq!(
        keys,
        vec![
            "active-input-reflection-probe",
            "active-auth-required-probe",
            "active-security-headers-config",
            "active-tls-basics"
        ]
    );
    let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Girdi yansıması (GET parametresi)",
            "Giriş doğrulama (korumalı yollar)",
            "Güvenlik başlıkları ve yapılandırma",
            "TLS temelleri"
        ]
    );
    for group in groups {
        assert!(group.tables.is_empty(), "active groups carry items, not tables");
        assert_eq!(group.items.len() as u32, group.count);
        assert!(group.items.iter().all(|item| item.title.starts_with("Aktif bulgu — ")));
        assert!(group.status_counts.is_some());
    }
    let security = groups
        .iter()
        .find(|g| g.key == "active-security-headers-config")
        .unwrap();
    assert_eq!(security.count, 2);
    assert_eq!(security.severity_counts.medium, 1);
    assert_eq!(security.severity_counts.low, 1);
    assert_eq!(security.highest_severity, Some(Severity::Medium));
    // Active findings keep their CWE in item fields, never in the group title.
    assert!(security.items[0].fields.iter().any(|f| f.label == "CWE" && f.value == "CWE-693"));
    assert!(!security.title.contains("CWE"));

    // HTML/Markdown render the same groups and items before tables/groups order.
    let html = render_html(&content);
    let md = render_markdown(&content);
    assert!(html.contains("id=\"grup-active_test-active-auth-required-probe\""));
    assert!(html.contains("<h3 id=\"grup-baslik-active_test-active-auth-required-probe\">Giriş doğrulama (korumalı yollar) — 1 bulgu</h3>"));
    assert!(html.contains("<li><a href=\"#grup-active_test-active-auth-required-probe\">Giriş doğrulama (korumalı yollar) — 1 bulgu</a></li>"));
    assert!(html.contains("<h4>Aktif bulgu — Kimlik doğrulama yok</h4>"));
    let active_section = &html[html.find("<section id=\"bolum-active_test\">").unwrap()..];
    let auth_pos = active_section.find("<article class=\"item\">\n<h3>Yazılı yetki onayı</h3>").unwrap();
    let table_pos = active_section.find("<caption>Aktif test çalıştırmaları</caption>").unwrap();
    let group_pos = active_section.find("<section class=\"group\" id=\"grup-active_test-active-").unwrap();
    assert!(
        auth_pos < table_pos && table_pos < group_pos,
        "items → tables → groups (auth={auth_pos}, table={table_pos}, group={group_pos})"
    );
    assert!(md.contains("### Giriş doğrulama (korumalı yollar) — 1 bulgu"));
    assert!(md.contains("#### Aktif bulgu — Kimlik doğrulama yok"));
}

#[test]
fn html_group_ids_are_section_scoped_so_the_same_family_never_duplicates_an_id() {
    // Active findings are grouped in both `findings_decisions` (by family) and
    // `active_test` (by check class) with the same group key (`active-*`).
    let data = active_data();
    let content = build_content(&data, NOW).unwrap();
    let html = render_html(&content);
    assert_eq!(html, render_html(&content), "HTML stays deterministic");

    let findings = content
        .sections
        .iter()
        .find(|s| s.key == "findings_decisions")
        .expect("findings section");
    let active = content
        .sections
        .iter()
        .find(|s| s.key == "active_test")
        .expect("active section");
    let findings_keys: Vec<&str> = findings.groups.iter().map(|g| g.key.as_str()).collect();
    let active_keys: Vec<&str> = active.groups.iter().map(|g| g.key.as_str()).collect();
    let shared: Vec<String> = findings_keys
        .iter()
        .filter(|k| active_keys.contains(k))
        .map(|k| (*k).to_string())
        .collect();
    assert!(
        !shared.is_empty(),
        "test data must share at least one group key across both sections (findings={findings_keys:?}, active={active_keys:?})"
    );

    for key in &shared {
        // Both section-scoped ids exist and the old unscoped id is gone.
        assert!(html.contains(&format!("id=\"grup-findings_decisions-{key}\"")), "findings id for {key}");
        assert!(html.contains(&format!("id=\"grup-baslik-findings_decisions-{key}\"")), "findings heading for {key}");
        assert!(html.contains(&format!("aria-labelledby=\"grup-baslik-findings_decisions-{key}\"")), "findings aria for {key}");
        assert!(html.contains(&format!("id=\"grup-active_test-{key}\"")), "active id for {key}");
        assert!(html.contains(&format!("id=\"grup-baslik-active_test-{key}\"")), "active heading for {key}");
        assert!(html.contains(&format!("aria-labelledby=\"grup-baslik-active_test-{key}\"")), "active aria for {key}");
        assert!(!html.contains(&format!("id=\"grup-{key}\"")), "unscoped id must not remain for {key}");
        // Table-of-contents links point at the scoped ids.
        assert!(html.contains(&format!("href=\"#grup-findings_decisions-{key}\"")), "findings TOC link for {key}");
        assert!(html.contains(&format!("href=\"#grup-active_test-{key}\"")), "active TOC link for {key}");
    }

    // Every id attribute in the whole document is unique and every TOC href
    // fragment resolves to an existing id.
    let mut ids: Vec<&str> = Vec::new();
    let mut rest = html.as_str();
    while let Some(pos) = rest.find("id=\"") {
        let after = &rest[pos + 4..];
        let end = after.find('"').expect("closing quote of id");
        ids.push(&after[..end]);
        rest = &after[end + 1..];
    }
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "duplicate HTML id attributes: {ids:?}");
    let mut rest = html.as_str();
    while let Some(pos) = rest.find("href=\"#") {
        let after = &rest[pos + 7..];
        let end = after.find('"').expect("closing quote of href");
        let target = &after[..end];
        assert!(unique.contains(&target), "dead TOC link #{target}");
        rest = &after[end + 1..];
    }

    // Markdown keeps its group headings once per section (no ids involved).
    let md = render_markdown(&content);
    assert_eq!(md, render_markdown(&content), "Markdown stays deterministic");
    let md_heading = format!("### {}", findings.groups[0].title);
    assert!(md.contains(&md_heading));
}

fn grouped_ten_xss_data() -> SessionReportData {
    let mut data = grouped_data();
    // Add 7 more XSS findings so the family has 10 members (UX-01 scenario).
    for i in 4..=10 {
        let id = format!("x{i}");
        data.findings.push(custom_finding(
            &id,
            &format!("XSS bulgusu {i}"),
            Origin::Code,
            Severity::Medium,
            FindingStatus::Open,
            Some("DUY-NG-001"),
            Some("CWE-79"),
            None,
            r#"{"file":"src/page.ts","start_line":10,"end_line":10}"#,
        ));
    }
    data
}

#[test]
fn html_markdown_render_group_sections_brand_css_and_keep_escaping() {
    let data = grouped_ten_xss_data();
    let content = build_content(&data, NOW).unwrap();
    let html = render_html(&content);
    let again = render_html(&content);
    assert_eq!(html, again, "HTML is deterministic");
    let md = render_markdown(&content);
    assert_eq!(md, render_markdown(&content), "Markdown is deterministic");

    // Group structure and heading levels: h2 section → h3 group → h4 item/table title.
    assert!(html.contains("<section class=\"group\" id=\"grup-findings_decisions-cwe-79\" aria-labelledby=\"grup-baslik-findings_decisions-cwe-79\">"));
    assert!(html.contains("<h3 id=\"grup-baslik-findings_decisions-cwe-79\">XSS (CWE-79) — 10 bulgu</h3>"));
    assert!(html.contains("<p class=\"note\">En yüksek: Yüksek • Kritik 0 · Yüksek 2 · Orta 8 · Düşük 0 · Bilgi 0 · Bilinmiyor 0 • Durum: 8 açık, 1 dokunulmadı (kullanıcı kararı), 1 doğrulandı</p>"));
    assert!(html.contains("<div class=\"table-wrap\">"));
    assert!(html.contains("<th scope=\"col\">Önem</th><th scope=\"col\">Durum</th><th scope=\"col\">Bulgu</th><th scope=\"col\">Konum</th><th scope=\"col\">Kural</th><th scope=\"col\">Kanıt (maskeli)</th>"));
    // Nested table of contents entry for the group.
    assert!(html.contains("<a href=\"#bolum-findings_decisions\">Bulgular ve kararlar</a>\n<ol>"));
    assert!(html.contains("<li><a href=\"#grup-findings_decisions-cwe-79\">XSS (CWE-79) — 10 bulgu</a></li>"));
    // Section order inside findings: overview table → decisions → groups.
    let overview_pos = html.find("Bulgu aileleri özeti").unwrap();
    let decisions_pos = html.find("Kararlar").unwrap();
    let group_pos = html.find("id=\"grup-findings_decisions-cwe-502\"").unwrap();
    assert!(overview_pos < decisions_pos && decisions_pos < group_pos);
    // Escaping inside group table cells is unchanged.
    assert!(html.contains("XSS &lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"));
    assert!(!html.contains("<script>alert"));
    // Masking unchanged.
    for raw in [RAW_AWS, RAW_PASSWORD, RAW_JWT, RAW_AI_KEY] {
        assert!(!html.contains(raw));
        assert!(!md.contains(raw));
    }

    // VS-07 brand palette, contrast borders, 13 px code, focus ring, embedded brand.
    for token in [
        "background:#f6f4ef",
        "color:#0e1f26",
        "background:#ffffff",
        "border:1px solid #74868e",
        "#dad5ca",
        "background:#e9eeef",
        "color:#52646c",
        "font:13px/1.5",
        "outline:2px solid #a8500f",
        "outline-offset:2px",
        "<span>Duyarga</span>",
        "fill=\"#CC641C\"",
    ] {
        assert!(html.contains(token), "VS-07 CSS/brand token missing: {token}");
    }
    for old in ["#c9c4b8", "#d6d1c4", "#fffdf9", "#ece7db", "#4a5a60", "font:12px"] {
        assert!(!html.contains(old), "off-palette value still present: {old}");
    }

    // Markdown: ### group heading + _summary_ + #### table title.
    assert!(md.contains("## Bulgular ve kararlar"));
    assert!(md.contains("### XSS (CWE-79) — 10 bulgu"));
    assert!(md.contains("_En yüksek: Yüksek • Kritik 0 · Yüksek 2 · Orta 8 · Düşük 0 · Bilgi 0 · Bilinmiyor 0 • Durum: 8 açık, 1 dokunulmadı (kullanıcı kararı), 1 doğrulandı_"));
    assert!(md.contains("#### Bulgular — XSS (CWE-79)"));
    assert!(md.contains("| Önem | Durum | Bulgu | Konum | Kural | Kanıt (maskeli) |"));

    // Plain path stays unchanged: non-grouped sections have groups: [] and
    // no group markup; plain items remain h3 / ###.
    for section in &content.sections {
        if section.key != "findings_decisions" {
            assert!(section.groups.is_empty(), "{} stays ungrouped", section.key);
        }
        if section.key == "summary" {
            assert!(!section.items.is_empty());
        }
    }
    assert!(html.contains("<h3>Oturum</h3>"));
    assert!(md.contains("### Oturum"));

    // Also verify the flat (groups: []) renderer path directly: a section with
    // items/tables but no groups renders h3 items and no group wrapper.
    let mut flat_section_content = content.clone();
    for section in &mut flat_section_content.sections {
        if section.key == "findings_decisions" {
            let xss_group = section
                .groups
                .iter()
                .find(|g| g.key == "cwe-79")
                .expect("cwe-79 group")
                .clone();
            section.items = vec![duyarga_contract::commands::ReportItem {
                title: "Düz item".into(),
                fields: vec![],
                body: None,
            }];
            section.tables = xss_group.tables.clone();
            section.groups.clear();
        }
    }
    let flat_html = render_html(&flat_section_content);
    let flat_md = render_markdown(&flat_section_content);
    assert!(flat_html.contains("<h3>Düz item</h3>"));
    assert!(!flat_html.contains("class=\"group\""));
    assert!(flat_md.contains("### Düz item"));
    assert!(flat_md.contains("#### Bulgular — XSS (CWE-79)"));
}
