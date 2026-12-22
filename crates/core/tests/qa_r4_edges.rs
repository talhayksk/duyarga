//! QA round 4 edge-case tests (#09/#10), added by the QA stage and updated for
//! the QA-R4-01 hotfix.
//!
//! Covers the fixed AI-free own-edit flow end to end (`fix.getUserEditBase`
//! returns the real full file; a one-token edit keeps every other line, the
//! diff is tiny, the applied file is not truncated and revert is byte-identical;
//! the instruction is recorded in the fix, history, approval payload and
//! report), the typed `getUserEditBase` errors and instruction validation,
//! the `fix.composeUserEdit` read-only helper edges, HTML/Markdown escaping and
//! secret masking of user-entered text in the evidence report, and the report
//! consent/parameter gates.

mod support;

use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const INSTRUCTION: &str = "BinaryFormatter yerine System.Text.Json kullan";

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn read_service(env: &TestEnv) -> String {
    fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap()
}

fn fixed_full_file() -> String {
    original_service().replace(SERVICE_FIND, SERVICE_REPLACE)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    let count = guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap();
    count
}

fn set_finding_file_path(env: &TestEnv, finding_id: &str, file_path: &str) {
    let sql = format!(
        "UPDATE findings SET file_path = '{}' WHERE id = '{}'",
        file_path.replace('\'', "''"),
        finding_id.replace('\'', "")
    );
    let db = env.db();
    let changed = db.conn().execute(&sql, []).unwrap();
    assert_eq!(changed, 1, "synthetic finding path updated");
}

fn section_keys(content: &Value) -> Vec<String> {
    content["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap().to_string())
        .collect()
}

/// QA-R4-01 regression (the fixed AI-free flow): the editor base is the real
/// full file, editing one token on that full content produces a `+1 −1` diff
/// with the rest of the file as context, the applied file is the full file
/// with only that token changed, the rescan marks it `verified`, and the
/// revert restores the exact original bytes. The trimmed instruction is
/// recorded in the fix, the approval payload, the decision history and the
/// evidence report.
#[test]
fn user_edit_base_returns_the_full_file_and_a_one_token_edit_keeps_every_other_line() {
    let env = TestEnv::new("qa-r4b-full-file-edit", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let original = original_service();
    let original_bytes = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();
    let line_count = original.lines().count();
    assert!(line_count >= 10, "fixture file is multi-line: {line_count}");

    // 1) The editor base is the real, unmasked, full file (never snippet_masked).
    let base = ok(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(base["finding_id"], finding_id.as_str());
    assert_eq!(base["file_path"], SERVICE_FILE);
    assert_eq!(base["content"], original.as_str());
    assert_eq!(base["byte_len"].as_u64().unwrap() as usize, original_bytes.len());
    assert_eq!(base["sha256"], sha256_hex(&original_bytes));
    assert_eq!(base["sha256"].as_str().unwrap().len(), 64);
    let snippet = finding["snippet_masked"].as_str().expect("code finding carries snippet_masked");
    assert_ne!(base["content"], snippet, "base is not the masked snippet");
    assert!(base["content"].as_str().unwrap().lines().count() > snippet.lines().count());
    // Read-only: no fix/snapshot/AI rows, no writes, no events.
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(read_service(&env), original);

    // 2) The user edits ONE token on the full file content the editor displays.
    let edited = original.replace("new BinaryFormatter()", "new JsonSerializer()");
    assert_ne!(edited, original);
    assert_eq!(edited.lines().count(), line_count);

    // 3) prepareUserDiff with the trimmed instruction: whole-file contract, tiny diff.
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": finding_id,
            "files": [{ "path": base["file_path"], "content_after": edited }],
            "instruction": format!("  {INSTRUCTION}  ")
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["origin"], "user_edited");
    assert_eq!(fix["state"], "proposed");
    assert!(fix["ai_call_id"].is_null());
    assert_eq!(fix["own_proposal_text"], INSTRUCTION, "instruction trimmed and stored");
    assert_eq!(fix["summary_added"], 1, "only one line added");
    assert_eq!(fix["summary_removed"], 1, "only one line removed (not +1 -14)");
    let files = fix["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], SERVICE_FILE);
    assert_eq!(files[0]["added"], 1);
    assert_eq!(files[0]["removed"], 1);
    let diff = files[0]["diff"].as_str().unwrap();
    assert!(diff.contains("-        var formatter = new BinaryFormatter();"));
    assert!(diff.contains("+        var formatter = new JsonSerializer();"));
    let context_lines = diff.lines().filter(|l| l.starts_with(' ')).count();
    assert!(
        context_lines >= 4 && context_lines < line_count,
        "other lines stay as diff context instead of being deleted ({context_lines} context lines for a {line_count}-line file)"
    );
    assert!(
        diff.contains(" public object Import(Stream stream)"),
        "surrounding method lines stay as untouched context"
    );
    assert!(diff.contains(" return formatter.Deserialize(stream);"));
    assert_eq!(read_service(&env), original, "proposal never writes the file");

    // 4) Approval payload (E-20) carries the instruction; pending preparation is idempotent.
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["payload"]["own_proposal_text"], INSTRUCTION);
    assert_eq!(prepared["payload"]["fix_id"], fix_id.as_str());
    assert_eq!(prepared["payload"]["kind"], "fix_apply");
    assert_eq!(prepared["payload_hash"].as_str().unwrap().len(), 64);
    assert_eq!(prepared["requires_confirmations"], json!([]));
    let again = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(again["approval_id"], approval_id.as_str());
    assert_eq!(again["payload_hash"], prepared["payload_hash"]);

    // 5) Approve -> snapshot -> atomic write of the FULL file -> rescan verified.
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(decided["approval"]["result"]["finding_status"], "verified");
    let rescan_scan_id = decided["approval"]["result"]["rescan_scan_id"].as_str().unwrap().to_string();
    let on_disk = read_service(&env);
    assert_eq!(on_disk, edited, "file on disk is the full edited file (not truncated)");
    assert_eq!(on_disk.lines().count(), line_count, "line count unchanged");
    assert!(on_disk.starts_with("using System.IO;"));
    assert!(on_disk.contains("namespace Siparis.Api.Services;"));
    assert!(on_disk.contains("public class OrderImportService"));
    assert!(on_disk.contains("new JsonSerializer()"));
    assert!(!on_disk.contains("BinaryFormatter"));
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "verified");
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "verified");
    assert_eq!(last["own_proposal_text"], INSTRUCTION);
    assert_eq!(last["fix_id"], fix_id.as_str());
    assert_eq!(last["approval_id"], approval_id.as_str());
    assert_eq!(last["rescan_scan_id"], rescan_scan_id.as_str());
    assert_eq!(last["decided_by"], "yerel kullanıcı");
    assert!(last["decided_at"].as_str().unwrap().ends_with('Z'));

    // 6) Evidence report: instruction and the small change appear in the model and HTML.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let content = &preview["content"];
    let keys = section_keys(content);
    assert!(keys.contains(&"approvals_changes".to_string()));
    assert!(keys.contains(&"rescans".to_string()));
    assert!(
        content.to_string().contains(INSTRUCTION),
        "the user instruction is part of the report model"
    );
    let out_dir = env.root.join("qa-r4b-out");
    fs::create_dir_all(&out_dir).unwrap();
    let html_path = out_dir.join("rapor.html");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    assert!(html.contains(INSTRUCTION), "instruction in the exported HTML");
    assert!(html.contains("new JsonSerializer()"));
    assert!(html.contains("new BinaryFormatter()"), "the before/after diff is in the report");

    // 7) Revert restores the exact original bytes; history records reverted + instruction.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(
        fs::read(env.workspace.join(SERVICE_FILE)).unwrap(),
        original_bytes,
        "byte-identical restore"
    );
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "open");
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "reverted");
    assert_eq!(last["own_proposal_text"], INSTRUCTION);
    assert_eq!(last["fix_id"], fix_id.as_str());
}

#[test]
fn user_edit_base_errors_and_instruction_validation_are_typed() {
    let env = TestEnv::new("qa-r4b-base-errors", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();

    // Parameter / lookup errors.
    let e = err(env.engine.call("fix.getUserEditBase", json!({})));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": "   " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "finding_id");
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id, "extra": 1 })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call(
        "fix.getUserEditBase",
        json!({ "finding_id": "00000000-0000-7000-8000-000000000000" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotFound);

    // A dependency finding (package location) has no file location.
    let items = findings_list(&env.engine, &session_id);
    let dep = items.iter().find(|f| f["origin"] == "dependency").expect("dependency finding");
    let dep_id = dep["finding_id"].as_str().unwrap().to_string();
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": dep_id })));
    assert_eq!(e.code, ErrorCode::FixNoFileLocation);
    assert_eq!(e.details.as_ref().unwrap()["finding_id"], dep_id.as_str());

    // Missing file -> FIX_FILE_UNREADABLE reason not_found; restored afterwards.
    set_finding_file_path(&env, &finding_id, "src/Siparis.Api/Services/Missing.cs");
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(e.code, ErrorCode::FixFileUnreadable);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "not_found");
    set_finding_file_path(&env, &finding_id, SERVICE_FILE);
    assert_eq!(
        ok(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })))["content"],
        original.as_str()
    );

    // Path escape attempt -> FIX_FILE_UNREADABLE reason invalid_path.
    set_finding_file_path(&env, &finding_id, "../outside.cs");
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(e.code, ErrorCode::FixFileUnreadable);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "invalid_path");
    set_finding_file_path(&env, &finding_id, SERVICE_FILE);

    // Binary file (NUL byte) -> FIX_UNSUPPORTED_FILE.
    fs::write(env.workspace.join("blob.dat"), [b'v', b'a', 0u8, b'l', b'u', b'e']).unwrap();
    set_finding_file_path(&env, &finding_id, "blob.dat");
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(e.code, ErrorCode::FixUnsupportedFile);
    let reason = e.details.as_ref().unwrap()["reason"].as_str().unwrap().to_string();
    assert!(
        reason == "binary" || reason == "binary_or_not_utf8",
        "binary/NUL rejection reason: {reason}"
    );
    set_finding_file_path(&env, &finding_id, SERVICE_FILE);

    // >256 KiB -> FIX_FILE_TOO_LARGE; exactly 256 KiB is accepted.
    let big = env.workspace.join("big.txt");
    fs::write(&big, vec![b'a'; 262_145]).unwrap();
    set_finding_file_path(&env, &finding_id, "big.txt");
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(e.code, ErrorCode::FixFileTooLarge);
    assert_eq!(e.details.as_ref().unwrap()["max_bytes"], 262_144);
    fs::write(&big, vec![b'b'; 262_144]).unwrap();
    let exact = ok(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(exact["byte_len"], 262_144);
    assert_eq!(exact["content"].as_str().unwrap().len(), 262_144);
    set_finding_file_path(&env, &finding_id, SERVICE_FILE);
    let _ = fs::remove_file(&big);
    let _ = fs::remove_file(env.workspace.join("blob.dat"));

    // No rejected getUserEditBase call created rows or changed the workspace file.
    assert_eq!(read_service(&env), original);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 0);

    // Instruction validation on fix.prepareUserDiff (AI-free path).
    let fixed = fixed_full_file();
    let fixes_before = count_rows(&env, "fixes");
    for bad in [json!(""), json!("   "), json!("x".repeat(4001))] {
        let e = err(env.engine.call(
            "fix.prepareUserDiff",
            json!({
                "finding_id": finding_id,
                "files": [{ "path": SERVICE_FILE, "content_after": fixed }],
                "instruction": bad
            }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams);
        assert_eq!(e.details.as_ref().unwrap()["field"], "instruction");
    }
    assert_eq!(count_rows(&env, "fixes"), fixes_before, "rejected instructions create no fix");

    // Absent instruction keeps the old shape: no own_proposal_text anywhere.
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": finding_id,
            "files": [{ "path": SERVICE_FILE, "content_after": fixed }]
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert!(fix["own_proposal_text"].is_null());
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert!(
        prepared["payload"].get("own_proposal_text").is_none(),
        "absent instruction adds no payload field"
    );
    ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    let last = detail["decision_history"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert!(last["own_proposal_text"].is_null());

    // Low-level contract note (documented): `fix.prepareUserDiff` still treats
    // `content_after` as the WHOLE file, so handing it the masked snippet is
    // accepted and means whole-file replacement (+1 -14). The guard for
    // QA-R4-01 is now the UI base (`fix.getUserEditBase`) plus the E-20 diff.
    let snippet = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["snippet_masked"]
        .as_str()
        .unwrap()
        .to_string();
    let edited_snippet = snippet.replace("BinaryFormatter", "JsonSerializer");
    let low = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": finding_id,
            "files": [{ "path": SERVICE_FILE, "content_after": edited_snippet }]
        }),
    ));
    assert!(
        low["summary_removed"].as_u64().unwrap() >= 10,
        "whole-file contract: a snippet input still means whole-file replacement"
    );
    assert!(low["own_proposal_text"].is_null());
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

    // prepareApply succeeds, but an external edit while the fix is proposed must
    // be detected by composeUserEdit without mutating anything.
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(prepared["requires_confirmations"], json!([]));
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
    // model is masked immediately; rendering must escape markup.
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
    assert!(!html.contains("AKIAIOSFODNN7EXAMPLE"), "raw fixture secret never appears in the report");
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
    assert_eq!(rows[0].2, sha256_hex(html.as_bytes()));
    assert_eq!(rows[0].3, html_path.to_string_lossy());
    assert_eq!(rows[1].0, "markdown");
    assert_eq!(rows[1].1 as u64, md.len() as u64);
    assert_eq!(rows[1].2, sha256_hex(md.as_bytes()));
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
