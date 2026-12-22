//! QA round 4 edge-case tests (#09/#10), added by the QA stage.
//!
//! Covers the documented integration risk of the AI-free own-edit flow, the
//! `fix.composeUserEdit` read-only helper edges, HTML/Markdown escaping and
//! secret masking of user-entered text in the evidence report, and the report
//! consent/parameter gates.

mod support;

use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn read_service(env: &TestEnv) -> String {
    fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap()
}

fn fixed_full_file() -> String {
    original_service().replace(SERVICE_FIND, SERVICE_REPLACE)
}

fn section_keys(content: &Value) -> Vec<String> {
    content["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap().to_string())
        .collect()
}

/// OPEN BUG REPRO (QA-R4-01, high): the AI-free `OwnDiffEditor` starts its
/// "before/after" content from the finding's `snippet_masked`, but
/// `fix.prepareUserDiff` interprets `content_after` as the FULL new file
/// content. With the real core, editing the masked snippet and approving the
/// change truncates the whole source file to the edited snippet (the rest of
/// the file is deleted) and the verification rescan then reports the finding
/// as `verified`. This test captures the current (defective) behaviour and
/// must be updated when the flow is fixed (e.g. by feeding the real file
/// content into the editor and/or rewiring to `fix.composeUserEdit`).
#[test]
fn bug_repro_masked_snippet_as_user_diff_truncates_the_whole_file_and_still_verifies() {
    let env = TestEnv::new("qa-r4-snippet-edit", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let detail = ok(env.engine.call(
        "findings.get",
        json!({ "finding_id": finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"] }),
    ));
    let finding_id = detail["finding_id"].as_str().unwrap().to_string();
    let snippet = detail["snippet_masked"].as_str().expect("code findings carry snippet_masked").to_string();
    assert!(snippet.contains("BinaryFormatter"), "masked snippet: {snippet}");
    let original = original_service();
    assert!(original.lines().count() >= 10, "the real file is much larger than the snippet");
    assert_ne!(snippet.trim(), original.trim(), "snippet != file content");

    // Exactly what the UI does: edit the masked snippet (one token changed).
    let edited_snippet = snippet.replace("BinaryFormatter", "JsonSerializer");
    assert_ne!(edited_snippet, snippet);
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": finding_id,
            "files": [{ "path": SERVICE_FILE, "content_after": edited_snippet }]
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    // The proposal is accepted and the diff is a whole-file replacement:
    // every original line is removed, only the snippet lines are added.
    let removed = fix["summary_removed"].as_u64().unwrap();
    let added = fix["summary_added"].as_u64().unwrap();
    assert!(
        removed >= 10,
        "the diff deletes the whole original file ({removed} removed lines), not just the snippet"
    );
    assert!(added <= 3, "the replacement is just the edited snippet ({added} added lines)");
    assert_eq!(read_service(&env), original, "nothing written before approval");

    // Approve the proposal through the normal approval gate.
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    // A snippet edit removes the rule match, so the verification rescan says "verified"...
    assert_eq!(decided["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(decided["approval"]["result"]["finding_status"], "verified");
    // ...while the on-disk file has been truncated to the edited snippet.
    let after = read_service(&env);
    assert_eq!(after, edited_snippet, "the whole file was replaced by the snippet");
    assert!(!after.contains("using System.IO;"), "using directives are gone");
    assert!(!after.contains("namespace Siparis.Api.Services"), "namespace/class are gone");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "verified", "the finding is reported as verified on a destroyed file");
}

#[test]
fn compose_user_edit_edges_are_read_only_and_typed() {
    let env = TestEnv::new("qa-r4-compose-edges", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    let fixed = fixed_full_file();

    // Unknown fix id -> FIX_NOT_FOUND.
    let e = err(env.engine.call("fix.composeUserEdit", json!({ "fix_id": "nope" })));
    assert_eq!(e.code, ErrorCode::FixNotFound);

    // Create a proposed user-edited fix (AI-free) and compose it read-only.
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": finding_id,
            "files": [{ "path": SERVICE_FILE, "content_after": fixed }]
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["origin"], "user_edited");
    let composed = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(composed["fix_id"], fix_id.as_str());
    assert_eq!(composed["finding_id"], finding_id.as_str());
    assert_eq!(composed["origin"], "user_edited");
    assert_eq!(composed["state"], "proposed");
    assert_eq!(composed["files"][0]["path"], SERVICE_FILE);
    assert_eq!(composed["files"][0]["before"], original.as_str());
    assert_eq!(composed["files"][0]["after"], fixed.as_str());
    assert_eq!(composed["files"][0]["is_test_file"], false);
    assert_eq!(composed["base_manifest"][0]["path"], SERVICE_FILE);
    assert_eq!(read_service(&env), original, "composeUserEdit never writes");

    // Extra: the user-edited proposal can be applied through the same approval
    // gate as #08 (prepareApply -> approvals.decide -> rescan -> verified).
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(prepared["requires_confirmations"], json!([]));
    // ...but first: an external edit while the fix is proposed must be detected
    // by composeUserEdit without mutating anything.
    let externally_edited = format!("{original}\n// external edit\n");
    fs::write(env.workspace.join(SERVICE_FILE), &externally_edited).unwrap();
    let e = err(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    let details = e.details.unwrap();
    assert_eq!(details["reason"], "file_hash_changed");
    assert_eq!(details["retryable"], true);
    assert_eq!(details["files"][0], SERVICE_FILE);
    assert_eq!(read_service(&env), externally_edited, "context change never overwrites the edit");

    // Rejecting the still-proposed fix turns it into rejected; compose then fails typed.
    ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    let e = err(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    assert_eq!(e.details.as_ref().unwrap()["state"], "rejected");
}

#[test]
fn report_html_escapes_user_text_and_masks_secrets_from_a_real_flow() {
    let env = TestEnv::new("qa-r4-report-escaping", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();

    // A decision note with HTML/script injection attempts.
    let note = "Kabul <script>alert('x')</script> & <b>not</b>";
    ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [finding_id], "option": "leave", "note": note }),
    ));
    let cleared = ok(env.engine.call("findings.clearDecision", json!({ "finding_id": finding_id })));
    assert_eq!(cleared["status"], "open");

    // An own-proposal instruction containing markup and an AI-key-looking token.
    let raw_key = "sk-qa-dummy-1234567890abcd";
    let instruction = format!("<img src=x onerror=alert(1)> kullan ve {raw_key} ile doğrula");
    let call = ok(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": finding_id, "mode": "own_proposal", "instruction": instruction }),
    ));
    let call_id = call["ai_call_id"].as_str().unwrap().to_string();
    let requests_before = env.transport.request_count();
    let denied = ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), requests_before, "deny sends nothing");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    let last = detail["decision_history"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert_eq!(last["own_proposal_text"], instruction.as_str());

    // Preview model: the instruction is recorded in the decision history and the
    // model keeps the raw text; rendering must escape/mask it.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let content = &preview["content"];
    assert!(section_keys(content).contains(&"findings_decisions".to_string()));
    assert!(section_keys(content).contains(&"approvals_changes".to_string()), "the denied AI call/decision shows up");
    let model_text = content.to_string();
    assert!(
        model_text.contains("Kendi önerimi uygula") || model_text.contains("apply_own"),
        "own-proposal decision label recorded in the model"
    );
    // Masking happens while building the model: the preview already carries the
    // masked form of the key-shaped token and never the raw secret.
    assert!(!model_text.contains(raw_key), "the preview model is already masked");
    assert!(
        model_text.contains("sk-q") && model_text.contains("abcd"),
        "the masked key form is present in the model"
    );

    let out = env.root.join("qa-report-out");
    fs::create_dir_all(&out).unwrap();

    // HTML export: escaped markup, masked key, no raw secret anywhere.
    let html_path = out.join("rapor.html");
    let html_res = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    assert_eq!(html.len() as u64, html_res["bytes"].as_u64().unwrap());
    assert!(!html.contains("<script>alert"), "raw script tag must be escaped");
    assert!(html.contains("&lt;script&gt;alert"), "note script is HTML-escaped");
    assert!(!html.contains("<img src=x"), "raw img tag must be escaped");
    assert!(html.contains("&lt;img src=x"), "instruction img is HTML-escaped");
    assert!(!html.contains(raw_key), "raw AI-key-shaped token must be masked in HTML");
    assert!(html.contains("sk-q"), "the masked form keeps the first 4 characters");
    assert!(html.contains("abcd"), "the masked form keeps the last 4 characters");
    // Masked secret snippets from the scan findings (e.g. the bundled AWS-like fixture).
    assert!(!html.contains("AKIAIOSFODNN7EXAMPLE"), "raw fixture secret never appears in the report");
    // Preview/export equivalence: every included section title is in the HTML.
    for section in content["sections"].as_array().unwrap() {
        assert!(
            html.contains(section["title"].as_str().unwrap()),
            "section title `{}` present in HTML",
            section["title"]
        );
    }

    // Markdown export: same masking, no raw key, no raw tag.
    let md_path = out.join("rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let md = fs::read_to_string(&md_path).unwrap();
    assert!(!md.contains(raw_key), "raw AI-key-shaped token must be masked in Markdown");
    assert!(!md.contains("<script>alert"), "raw script tag must not appear in Markdown");
    assert!(!md.contains("AKIAIOSFODNN7EXAMPLE"), "raw fixture secret never appears in Markdown");
    assert!(md.contains("sk-q"), "masked key prefix in Markdown");

    // Both exports are recorded in the `reports` table (format/bytes/sha256/target).
    let db = env.db();
    let conn = db.conn();
    let rows: Vec<(String, i64, String, String)> = conn
        .prepare("SELECT format, bytes, sha256, target_path FROM reports ORDER BY created_at ASC, id ASC")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 2, "two export rows: {rows:?}");
    assert_eq!(rows[0].0, "html");
    assert_eq!(rows[0].1 as u64, html.len() as u64);
    assert_eq!(rows[0].2.len(), 64);
    assert_eq!(rows[0].3, html_path.to_string_lossy());
    assert_eq!(rows[1].0, "markdown");
    assert_eq!(rows[1].1 as u64, md.len() as u64);
    assert_eq!(rows[1].2.len(), 64);
    assert_eq!(rows[1].3, md_path.to_string_lossy());
}

#[test]
fn report_commands_require_privacy_consent_and_validate_params() {
    let env = TestEnv::new("qa-r4-report-gates", Some("sample-dotnet"));
    // Before privacy consent: both commands are gated.
    for (method, params) in [
        ("reports.preview", json!({ "session_id": "s" })),
        ("reports.export", json!({ "session_id": "s", "format": "html", "target_path": "x.html" })),
    ] {
        let e = err(env.engine.call(method, params));
        assert_eq!(e.code, ErrorCode::ConsentRequired, "{method}");
    }
    let (session_id, _) = setup_scanned(&env);
    let out = env.root.join("qa-gates-out");
    fs::create_dir_all(&out).unwrap();
    let target = out.join("rapor.html");

    // Invalid params on preview/export (typed INVALID_PARAMS; serde-level field errors report `params`).
    for (method, params) in [
        ("reports.preview", json!({})),
        ("reports.preview", json!({ "session_id": "  " })),
        ("reports.preview", json!({ "session_id": session_id, "extra": true })),
        ("reports.export", json!({ "session_id": session_id, "format": "docx", "target_path": target.to_string_lossy() })),
        ("reports.export", json!({ "session_id": session_id, "format": "html" })),
        ("reports.export", json!({ "session_id": session_id, "format": "html", "target_path": target.to_string_lossy(), "overwrite": "yes" })),
    ] {
        let e = err(env.engine.call(method, params.clone()));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{method} {params} -> {e:?}");
    }
    // Blank session id is an explicit field error; a blank target path is a typed target error.
    let e = err(env.engine.call("reports.preview", json!({ "session_id": "  " })));
    assert_eq!(e.details.as_ref().unwrap()["field"], "session_id");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": "  " }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetInvalid);
    // None of the rejected calls created an export row or a file.
    assert!(!target.exists());
    let db = env.db();
    let count: i64 = db.conn().query_row("SELECT COUNT(*) FROM reports", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 0);

    // Overwrite=false is accepted as "do not overwrite" (same as omitted).
    let first = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": target.to_string_lossy(), "overwrite": false }),
    ));
    assert_eq!(first["format"], "html");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": target.to_string_lossy(), "overwrite": false }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetExists);
}
