//! QA round 4 cross-layer contract check (#09/#10): replays the request
//! envelopes the UI sends (`fixtures/qa-contract/fe-r4-requests.json`,
//! consumed on the FE side by `packages/ui/src/r4-cross-layer.test.tsx`)
//! against the real Rust core with an in-memory secret store and a scripted
//! AI transport (no real network, no OS keychain, no AI provider).
//!
//! Beyond shape acceptance it proves the round-4 commands work end to end:
//! the user-edited diff fix and the own-proposal AI call are accepted, the
//! report preview/export reflect the real session and write the file, and the
//! own proposal can then be approved -> proposed -> rejected with the
//! instruction recorded in the decision history and the file untouched.

mod support;

use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r4-requests.json");
const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const INSTRUCTION: &str = "BinaryFormatter yerine System.Text.Json kullan ve içe aktarılan türleri beyaz listeye al.";
const FIXTURE_TARGET: &str =
    "C:\\Users\\kullanici\\Belgeler\\duyarga-kanit-raporu-2026-12-21-1405-siparisyonetimi.html";

fn substitute(value: &Value, bindings: &BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) => {
            let mut out = text.clone();
            for (placeholder, bound) in bindings {
                out = out.replace(placeholder.as_str(), bound.as_str());
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| substitute(v, bindings)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, bindings)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn fixed_full_file() -> String {
    let original = fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap();
    assert!(original.contains(SERVICE_FIND), "fixture file carries the vulnerable block");
    original.replace(SERVICE_FIND, SERVICE_REPLACE)
}

#[test]
fn core_accepts_every_round4_fe_request_shape_and_runs_the_report_and_own_proposal_flow() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 5);

    let env = TestEnv::new("qa-r4-cross-layer", Some("sample-dotnet"));
    let (session_id, _scan_id) = setup_scanned(&env);
    connect_openai(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original_service = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let export_dir = env.root.join("qa-exports");
    fs::create_dir_all(&export_dir).unwrap();
    let html_target = export_dir.join("rapor.html");

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<FINDING_ID>".into(), finding_id.clone());
    bindings.insert("<SESSION_ID>".into(), session_id.clone());
    bindings.insert("<CONTENT_AFTER>".into(), fixed_full_file());
    bindings.insert("<INSTRUCTION>".into(), INSTRUCTION.into());

    let mut seen: Vec<String> = Vec::new();
    let mut own_call_id = String::new();
    let mut user_fix_id = String::new();
    let mut user_approval_id = String::new();
    let mut html_bytes: Vec<u8> = Vec::new();
    let mut preview_content = Value::Null;

    for (index, step) in steps.iter().enumerate() {
        let name = step["step"].as_str().expect("step name").to_string();
        let method = step["method"].as_str().expect("step method").to_string();
        let mut params = substitute(&step["params"], &bindings);
        if name == "reports-export" {
            // The fixture carries a placeholder Windows user path; write into the temp dir instead.
            assert_eq!(params["target_path"], FIXTURE_TARGET);
            params["target_path"] = json!(html_target.to_string_lossy());
        }
        let envelope = json!({
            "id": format!("qa-r4-cross-{index}"),
            "method": method,
            "params": params,
        });
        let raw = env.engine.handle_json(&envelope.to_string());
        let response: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("{name}: non-JSON response ({e}): {raw}"));
        assert_eq!(response["id"], format!("qa-r4-cross-{index}"));
        assert!(
            response.get("error").is_none(),
            "{name} ({method}) must be accepted by the core, got: {response}"
        );
        let result = &response["result"];

        let expect_keys = step["expectKeys"].as_array().expect("expectKeys array");
        for key in expect_keys {
            let key = key.as_str().unwrap();
            assert!(
                result.get(key).is_some(),
                "{name}: FE reads `{key}` from the `{method}` result, but the core omitted it; keys: {:?}",
                result.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())
            );
        }

        match name.as_str() {
            "fix-get-user-edit-base" => {
                // QA-R4-01 regression: the editor base is the real, unmasked, full file.
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["file_path"], SERVICE_FILE);
                let original_text = fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap();
                assert_eq!(result["content"], original_text.as_str(), "full real file, not snippet_masked");
                let original_bytes = fs::read(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap();
                assert_eq!(result["byte_len"].as_u64().unwrap() as usize, original_bytes.len());
                assert_eq!(result["sha256"], sha256_hex(&original_bytes));
                assert!(result["content"].as_str().unwrap().lines().count() >= 10, "multi-line full file");
                let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
                assert!(
                    result["content"].as_str().unwrap().lines().count()
                        > detail["snippet_masked"].as_str().unwrap_or("").lines().count(),
                    "base is much larger than the masked snippet"
                );
            }
            "fix-prepare-user-diff" => {
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["origin"], "user_edited");
                assert_eq!(result["state"], "proposed");
                assert!(result["ai_call_id"].is_null(), "AI-free user edit creates no AI call");
                // QA-R4-01 / #09-1: the trimmed instruction is recorded on the fix.
                assert_eq!(result["own_proposal_text"], INSTRUCTION);
                let files = result["files"].as_array().unwrap();
                assert_eq!(files.len(), 1);
                assert_eq!(files[0]["path"], SERVICE_FILE);
                assert_eq!(files[0]["is_test_file"], false);
                // Only the vulnerable two lines change; the rest of the file is context.
                assert_eq!(result["summary_added"], 1);
                assert_eq!(result["summary_removed"], 2);
                assert_eq!(files[0]["added"], 1);
                assert_eq!(files[0]["removed"], 2);
                let diff = files[0]["diff"].as_str().unwrap();
                assert!(diff.contains("--- a/"));
                assert!(diff.starts_with("--- a/"), "unified diff starts with the old file header");
                let removed_lines = diff.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count();
                let added_lines = diff.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count();
                let context_lines = diff.lines().filter(|l| l.starts_with(' ')).count();
                assert_eq!(removed_lines, 2, "only the two vulnerable lines are removed");
                assert_eq!(added_lines, 1);
                assert!(context_lines >= 4, "the rest of the file stays as diff context ({context_lines})");
                assert_eq!(result["guard_result"], "ok");
                assert_eq!(result["touches_tests"], false);
                assert_eq!(
                    fs::read(env.workspace.join(SERVICE_FILE)).unwrap(),
                    original_service,
                    "prepareUserDiff never writes the file"
                );
                user_fix_id = result["fix_id"].as_str().unwrap().to_string();

                // The approval payload (E-20) carries the instruction as well.
                let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": user_fix_id })));
                assert_eq!(prepared["payload"]["own_proposal_text"], INSTRUCTION);
                assert_eq!(prepared["payload"]["kind"], "fix_apply");
                assert_eq!(prepared["payload_hash"].as_str().unwrap().len(), 64);
                assert_eq!(prepared["requires_confirmations"], json!([]));
                user_approval_id = prepared["approval_id"].as_str().unwrap().to_string();
            }
            "fix-prepare-ai-own-proposal" => {
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["provider"], "openai");
                assert_eq!(result["display_name"], "OpenAI");
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["context_hash"].as_str().unwrap().len(), 64);
                let items = result["items"].as_array().unwrap();
                let own = items
                    .iter()
                    .find(|i| i["key"] == "own_instruction")
                    .expect("own_instruction context item");
                assert_eq!(own["kind"], "instruction");
                assert_eq!(own["label"], "Kullanıcının kendi önerisi");
                assert!(own["preview"].as_str().unwrap().contains("BinaryFormatter yerine"));
                assert!(own.get("content").is_none(), "manifest content is never exposed");
                assert_eq!(result["not_sent"].as_array().unwrap().len(), 3);
                own_call_id = result["ai_call_id"].as_str().unwrap().to_string();
            }
            "reports-preview" => {
                let content = &result["content"];
                preview_content = content.clone();
                assert_eq!(content["session_id"], session_id.as_str());
                assert_eq!(content["suggested_file_name"].as_str().unwrap().starts_with("duyarga-kanit-raporu-"), true);
                let sections = content["sections"].as_array().unwrap();
                let keys: Vec<&str> = sections.iter().map(|s| s["key"].as_str().unwrap()).collect();
                // Proposed fixes (user-edited + own-proposal call) already exist in this
                // session, so the changes section is present; no verification rescan happened yet.
                assert_eq!(keys, vec!["summary", "kb_versions", "findings_decisions", "approvals_changes"]);
                let summary = &content["summary"];
                assert_eq!(summary["findings_total"], 6);
                assert_eq!(summary["findings_by_status"]["open"], 6);
                assert_eq!(
                    summary["included_sections"],
                    json!(["summary", "kb_versions", "findings_decisions", "approvals_changes"])
                );
                let omitted: Vec<&str> = summary["omitted_sections"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
                for future in ["package_updates", "active_test", "test_results", "git_ci", "d_events"] {
                    assert!(omitted.contains(&future), "omitted_sections lists {future}: {omitted:?}");
                }
                // Format status: PDF is an honest unsupported gap; HTML/Markdown are supported.
                let formats = result["formats"].as_array().unwrap();
                let get = |fmt: &str| formats.iter().find(|f| f["format"] == fmt).unwrap().clone();
                assert_eq!(get("pdf")["supported"], false);
                assert_eq!(get("pdf")["reason_code"], "pdf_not_supported_in_build");
                assert_eq!(get("html")["supported"], true);
                assert_eq!(get("markdown")["supported"], true);
            }
            "reports-export" => {
                assert_eq!(result["session_id"], session_id.as_str());
                assert_eq!(result["format"], "html");
                assert_eq!(result["file_name"], "rapor.html");
                let bytes = result["bytes"].as_u64().unwrap() as usize;
                assert!(bytes > 500, "exported HTML is non-trivial");
                html_bytes = fs::read(&html_target).expect("export wrote the file");
                assert_eq!(html_bytes.len(), bytes, "bytes matches the file");
                assert_eq!(result["sha256"], sha256_hex(&html_bytes), "sha256 matches the file");
                assert!(result["report_id"].as_str().unwrap().len() > 10);
                assert!(result["created_at"].as_str().unwrap().ends_with('Z'));
            }
            other => panic!("unexpected fixture step: {other}"),
        }
        seen.push(name);
    }
    assert_eq!(
        seen,
        vec![
            "fix-get-user-edit-base",
            "fix-prepare-user-diff",
            "fix-prepare-ai-own-proposal",
            "reports-preview",
            "reports-export"
        ]
    );

    // The exported HTML is self-contained, escaped HTML that matches the preview model.
    let html = String::from_utf8(html_bytes.clone()).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>") || html.starts_with("<!doctype html>"), "html document");
    assert!(html.contains("<html lang=\"tr\">"));
    assert!(html.contains("<title>"));
    for section in preview_content["sections"].as_array().unwrap() {
        assert!(
            html.contains(section["title"].as_str().unwrap()),
            "section title `{}` appears in the exported HTML",
            section["title"]
        );
    }
    // Omitted/future sections are not rendered as headings.
    for absent in ["Paket güncellemeleri", "Aktif test", "Test sonuçları", "Git/CI", "D olayları"] {
        assert!(!html.contains(absent), "omitted section `{absent}` must not appear in the HTML");
    }
    assert!(html.contains("Bu rapor cihazınızda oluşturuldu"));
    // The user's instruction is visible in the report while the fix is proposed.
    assert!(html.contains(INSTRUCTION), "the user instruction appears in the exported report");

    // ---- Extra round-4 flow on the same session ---------------------------
    // 1) The user-edited fix can be rejected (recorded as apply_own / not_applicable, no AI text).
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": user_fix_id })));
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
    let invalidated = ok(env.engine.call("approvals.get", json!({ "approval_id": user_approval_id })));
    assert_eq!(invalidated["status"], "invalidated");
    assert_eq!(invalidated["invalidated_reason"], "fix_rejected");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    let last = detail["decision_history"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert_eq!(last["fix_id"], user_fix_id.as_str());
    // QA-R4-01 hotfix: the AI-free instruction is now recorded in the decision history too.
    assert_eq!(last["own_proposal_text"], INSTRUCTION);

    // 2) The pending own-proposal AI call is approved -> ai proposal fix -> rejected.
    env.transport.push_text(
        openai_fix("BinaryFormatter yerine System.Text.Json kullan", SERVICE_FILE, SERVICE_FIND, SERVICE_REPLACE)
            .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": own_call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    let own_fix_id = decided["fix_id"].as_str().expect("fix_id").to_string();
    let own_fix = ok(env.engine.call("fix.get", json!({ "fix_id": own_fix_id })));
    assert_eq!(own_fix["origin"], "ai_own_proposal");
    assert_eq!(own_fix["state"], "proposed");
    assert_eq!(own_fix["own_proposal_text"], INSTRUCTION);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service, "proposal never writes");
    // composeUserEdit is read-only and returns the before/after content for this proposed fix.
    let composed = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": own_fix_id })));
    assert_eq!(composed["fix_id"], own_fix_id.as_str());
    assert_eq!(composed["origin"], "ai_own_proposal");
    assert_eq!(composed["files"][0]["path"], SERVICE_FILE);
    assert!(composed["files"][0]["before"].as_str().unwrap().contains("new BinaryFormatter()"));
    assert!(composed["files"][0]["after"].as_str().unwrap().contains("System.Text.Json"));
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service, "composeUserEdit never writes");

    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": own_fix_id })));
    assert_eq!(rejected["state"], "rejected");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    let last = detail["decision_history"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert_eq!(last["own_proposal_text"], INSTRUCTION);
    assert_eq!(last["fix_id"], own_fix_id.as_str());
    assert_eq!(last["decided_by"], "yerel kullanıcı");

    // 3) The report now picks up the changes section; Markdown export works and matches.
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let keys2: Vec<&str> = preview2["content"]["sections"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert!(keys2.contains(&"approvals_changes"), "changes section appears once fixes exist: {keys2:?}");
    let md_target = export_dir.join("rapor.md");
    let md = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_target.to_string_lossy() }),
    ));
    assert_eq!(md["format"], "markdown");
    let md_bytes = fs::read(&md_target).unwrap();
    assert_eq!(md_bytes.len() as u64, md["bytes"].as_u64().unwrap());
    assert_eq!(md["sha256"], sha256_hex(&md_bytes));
    let md_text = String::from_utf8(md_bytes).unwrap();
    assert!(md_text.starts_with("# "), "markdown starts with a top-level heading");
    assert!(md_text.contains("Özet"));
    assert!(md_text.contains(INSTRUCTION));

    // 4) Existing target without overwrite is refused and untouched; with overwrite it is replaced.
    let before = fs::read(&md_target).unwrap();
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_target.to_string_lossy() }),
    ));
    assert_eq!(e.code, ErrorCode::ReportTargetExists);
    assert_eq!(fs::read(&md_target).unwrap(), before, "existing file untouched without overwrite");
    let overwritten = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_target.to_string_lossy(), "overwrite": true }),
    ));
    assert_ne!(overwritten["report_id"], md["report_id"]);
    assert!(fs::read(&md_target).unwrap().len() > 0);

    // 5) PDF is refused with a typed error and writes nothing.
    let pdf_target = export_dir.join("rapor.pdf");
    let e = err(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "pdf", "target_path": pdf_target.to_string_lossy() }),
    ));
    assert_eq!(e.code, ErrorCode::ReportFormatUnsupported);
    let details = e.details.unwrap();
    assert_eq!(details["format"], "pdf");
    assert_eq!(details["supported_formats"], json!(["html", "markdown"]));
    assert!(!Path::new(&pdf_target).exists(), "no fake PDF is written");

    // 6) Unknown session and invalid targets fail with typed errors.
    for method in ["reports.preview", "reports.export"] {
        let params = if method == "reports.preview" {
            json!({ "session_id": "no-such-session" })
        } else {
            json!({ "session_id": "no-such-session", "format": "html", "target_path": html_target.to_string_lossy(), "overwrite": true })
        };
        let e = err(env.engine.call(method, params));
        assert_eq!(e.code, ErrorCode::SessionNotFound, "{method}");
    }
    for bad in [
        "relative/rapor.html".to_string(),
        env.root.join("missing-dir").join("rapor.html").to_string_lossy().to_string(),
        export_dir.to_string_lossy().to_string(),
    ] {
        let e = err(env.engine.call(
            "reports.export",
            json!({ "session_id": session_id, "format": "html", "target_path": bad, "overwrite": true }),
        ));
        assert_eq!(e.code, ErrorCode::ReportTargetInvalid, "target: {bad}");
    }
}
