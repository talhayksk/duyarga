//! duyarga-fix unit tests: tolerant proposal parsing, strict patch preparation
//! against a temp workspace, guard integration and rescan evaluation.

use duyarga_contract::finding::{FindingDraft, Location};
use duyarga_contract::vocab::{Confidence, Origin, Severity};
use duyarga_fix::verify::RescanOutcome;
use duyarga_fix::{evaluate_rescan, parse_proposal, prepare_patch, StructuredProposal};
use duyarga_wsops::guard::GuardResult;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_root(name: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("duyarga-fix-{name}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn proposal_parser_is_tolerant_about_wrapping_but_strict_about_shape() {
    let wrapped = "Here is the fix:\n```json\n{\"summary\":\"Düzeltme\",\"edits\":[{\"path\":\"src/A.cs\",\"find\":\"old\",\"replace\":\"new\"}]}\n```\nDone.";
    let p = parse_proposal(wrapped).unwrap();
    assert_eq!(p.summary, "Düzeltme");
    assert_eq!(p.edits.len(), 1);
    assert_eq!(p.edits[0].path, "src/A.cs");
    assert_eq!(p.edits[0].find, "old");
    assert_eq!(p.edits[0].replace, "new");

    let rejected = [
        "no json here",
        "{\"summary\":\"x\"}",
        "{\"summary\":\"\",\"edits\":[{\"path\":\"a\",\"find\":\"a\",\"replace\":\"b\"}]}",
        "{\"summary\":\"x\",\"edits\":[]}",
        "{\"summary\":\"x\",\"edits\":[{\"path\":\"a\",\"find\":\"\",\"replace\":\"b\"}]}",
        "{\"summary\":\"x\",\"edits\":[{\"path\":\"../escape\",\"find\":\"a\",\"replace\":\"b\"}]}",
        "{\"summary\":\"x\",\"edits\":[{\"path\":\".git/config\",\"find\":\"a\",\"replace\":\"b\"}]}",
        "{\"summary\":\"x\",\"edits\":[{\"path\":\"C:/abs\",\"find\":\"a\",\"replace\":\"b\"}]}",
    ];
    for raw in rejected {
        let err = parse_proposal(raw).unwrap_err();
        assert!(err.message.len() > 2, "expected error for {raw}");
    }
    let too_many = serde_json::json!({
        "summary": "x",
        "edits": (0..40).map(|i| serde_json::json!({"path": "a.cs", "find": format!("f{i}"), "replace": "r"})).collect::<Vec<_>>()
    })
    .to_string();
    assert!(parse_proposal(&too_many).is_err());
}

#[test]
fn prepare_patch_applies_sequential_edits_and_reports_counts() {
    let root = temp_root("prepare");
    write(&root, "src/OrderImportService.cs", "var f = new BinaryFormatter();\nvar x = 1;\nreturn f.Deserialize(s);\n");
    let proposal = parse_proposal(
        r#"{"summary":"JsonSerializer kullan","edits":[
            {"path":"src/OrderImportService.cs","find":"new BinaryFormatter()","replace":"null"},
            {"path":"src/OrderImportService.cs","find":"f.Deserialize(s)","replace":"JsonSerializer.Deserialize<Order>(s)"}
        ]}"#,
    )
    .unwrap();
    let patch = prepare_patch(&root, &proposal).unwrap();
    assert_eq!(patch.files.len(), 1);
    let file = &patch.files[0];
    assert!(file.after.contains("JsonSerializer.Deserialize<Order>(s)"));
    assert!(!file.after.contains("BinaryFormatter"));
    assert_eq!(file.diff.removed, 2);
    assert_eq!(file.diff.added, 2);
    assert!(file.diff.unified.starts_with("--- a/src/OrderImportService.cs"));
    assert_eq!(patch.base_manifest()[0].path, "src/OrderImportService.cs");
    assert_eq!(patch.base_manifest()[0].sha256.len(), 64);
    assert_eq!(patch.guard.result, GuardResult::Ok);
    assert_eq!(patch.summary_added(), 2);
    assert_eq!(patch.summary_removed(), 2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn prepare_patch_rejects_unsafe_or_ambiguous_edits() {
    let root = temp_root("reject");
    write(&root, "src/A.cs", "alpha\nbeta\nalpha\n");
    let cases = [
        ("src/Missing.cs", "a", "b"),   // missing file
        ("src/A.cs", "gamma", "b"),     // find absent
        ("src/A.cs", "alpha", "b"),     // find occurs twice
        ("src/A.cs", "beta", "beta"),   // no-op
        ("../outside.cs", "a", "b"),    // traversal
        (".git/config", "a", "b"),      // .git
    ];
    for (path, find, replace) in cases {
        let proposal = StructuredProposal {
            summary: "x".into(),
            edits: vec![duyarga_fix::StructuredEdit {
                path: path.into(),
                find: find.into(),
                replace: replace.into(),
            }],
        };
        assert!(prepare_patch(&root, &proposal).is_err(), "{path} {find} should be rejected");
    }
    // The workspace file is untouched by all rejected proposals.
    assert_eq!(fs::read_to_string(root.join("src/A.cs")).unwrap(), "alpha\nbeta\nalpha\n");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn prepare_patch_runs_the_test_guard() {
    let root = temp_root("guard");
    write(
        &root,
        "tests/OrderTests.cs",
        "public class OrderTests {\n    [Fact]\n    public void Total() {\n        Assert.Equal(1, Calc());\n    }\n}\n",
    );
    let proposal = StructuredProposal {
        summary: "expectation change".into(),
        edits: vec![duyarga_fix::StructuredEdit {
            path: "tests/OrderTests.cs".into(),
            find: "Assert.Equal(1, Calc());".into(),
            replace: "Assert.Equal(2, Calc());".into(),
        }],
    };
    let patch = prepare_patch(&root, &proposal).unwrap();
    assert_eq!(patch.guard.result, GuardResult::ExpectationRequiresConfirm);
    assert!(patch.guard.touches_tests);
    assert!(patch.guard.test_expectation_changed);
    assert!(patch.files[0].is_test_file);

    let skip = StructuredProposal {
        summary: "skip".into(),
        edits: vec![duyarga_fix::StructuredEdit {
            path: "tests/OrderTests.cs".into(),
            find: "    [Fact]\n".into(),
            replace: "    [Fact(Skip = \"x\")]\n".into(),
        }],
    };
    let patch = prepare_patch(&root, &skip).unwrap();
    assert_eq!(patch.guard.result, GuardResult::BlockedTestRemovalOrSkip);
    let _ = fs::remove_dir_all(&root);
}

fn draft(rule_id: &str, file: &str) -> FindingDraft {
    FindingDraft {
        origin: Origin::Code,
        rule_id: rule_id.into(),
        rule_pack_version: Some("2026.12.2".into()),
        title: "t".into(),
        description: "d".into(),
        why: None,
        cwe_id: Some("CWE-79".into()),
        cwe_title: None,
        category: None,
        severity: Severity::High,
        severity_source: Some("rule".into()),
        confidence: Some(Confidence::High),
        location: Location::File {
            file: file.into(),
            start_line: 1,
            end_line: 1,
            start_col: None,
            end_col: None,
        },
        snippet_masked: None,
        dependency: None,
        fix_guidance: None,
        fingerprint: format!("fp-{rule_id}-{file}"),
    }
}

#[test]
fn evaluate_rescan_matches_only_the_same_rule_and_file() {
    let drafts = vec![
        draft("DUY-NET-001", "src/A.cs"),
        draft("DUY-NET-001", "src/B.cs"),
        draft("DUY-NG-001", "src/A.cs"),
    ];
    let (outcome, matches) = evaluate_rescan(Some("DUY-NET-001"), Some("src/A.cs"), &drafts);
    assert_eq!(outcome, RescanOutcome::StillOpen);
    assert_eq!(matches, vec![0]);

    let (outcome, matches) = evaluate_rescan(Some("DUY-NET-001"), Some("src/C.cs"), &drafts);
    assert_eq!(outcome, RescanOutcome::Verified);
    assert!(matches.is_empty());

    // Without a rule/file identity nothing can be verified.
    let (outcome, _) = evaluate_rescan(None, Some("src/A.cs"), &drafts);
    assert_eq!(outcome, RescanOutcome::StillOpen);
    let (outcome, _) = evaluate_rescan(Some("DUY-NET-001"), None, &[]);
    assert_eq!(outcome, RescanOutcome::StillOpen);
}
