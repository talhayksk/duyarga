//! wsops unit tests: path confinement, diff, test guard, snapshots/atomic writes.

use duyarga_wsops::diff::{changed_lines, unified_diff};
use duyarga_wsops::guard::{classify, FilePatch, GuardResult};
use duyarga_wsops::path::{normalize_rel_path, read_text, resolve_in_workspace};
use duyarga_wsops::snapshot::{
    apply_writes, restore_snapshot, take_snapshot, verify_files, VerifyPhase,
};
use duyarga_wsops::{file_sha256, WsErrorKind};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("duyarga-wsops-{name}-{}-{nanos}", std::process::id()));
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
fn rel_paths_reject_escapes_absolute_and_git_paths() {
    for ok in ["src/Program.cs", "a/b/c.txt", "file.ts", ".gitignore"] {
        assert_eq!(normalize_rel_path(ok).unwrap(), ok, "{ok} must be accepted");
    }
    for bad in [
        "",
        "/etc/passwd",
        "C:/windows/system32",
        "c:foo",
        "src\\Program.cs",
        "../outside.txt",
        "a/../b.txt",
        "./a.txt",
        "a//b.txt",
        "a/b/",
        ".git/config",
        ".GIT/HEAD",
        "src/.git/index",
        "x\0y",
    ] {
        let err = normalize_rel_path(bad).unwrap_err();
        assert_eq!(err.kind, WsErrorKind::InvalidPath, "{bad:?} must be rejected");
    }
    let long = format!("a/{}", "b".repeat(1100));
    assert_eq!(normalize_rel_path(&long).unwrap_err().kind, WsErrorKind::InvalidPath);
}

#[test]
fn resolve_keeps_paths_inside_the_workspace() {
    let root = temp_dir("resolve");
    write(&root, "src/app.cs", "class App {}");
    let resolved = resolve_in_workspace(&root, "src/app.cs").unwrap();
    assert!(resolved.starts_with(fs::canonicalize(&root).unwrap()));
    assert_eq!(resolve_in_workspace(&root, "src/missing.cs").unwrap_err().kind, WsErrorKind::NotFound);
    assert_eq!(resolve_in_workspace(&root, "../x").unwrap_err().kind, WsErrorKind::InvalidPath);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unified_diff_is_deterministic_and_counts_added_and_removed_lines() {
    let before = "line1\nline2\nline3\nline4\nline5\n";
    let after = "line1\nline2 changed\nline3\nline4\nline5\nline6\n";
    let a = unified_diff("src/a.cs", before, after);
    let b = unified_diff("src/a.cs", before, after);
    assert_eq!(a, b, "diff must be deterministic");
    assert_eq!(a.added, 2);
    assert_eq!(a.removed, 1);
    assert!(a.unified.starts_with("--- a/src/a.cs\n+++ b/src/a.cs\n@@ "));
    assert!(a.unified.contains("-line2\n"));
    assert!(a.unified.contains("+line2 changed\n"));
    assert!(a.unified.contains("+line6\n"));
    assert!(a.unified.contains(" line1\n"));
    let (removed, added) = changed_lines(before, after);
    assert_eq!(removed, vec!["line2".to_string()]);
    assert_eq!(added, vec!["line2 changed".to_string(), "line6".to_string()]);
    let same = unified_diff("src/a.cs", before, before);
    assert!(same.unified.is_empty());
    assert_eq!((same.added, same.removed), (0, 0));
}

#[test]
fn guard_allows_production_code_edits() {
    let decision = classify(&[FilePatch {
        path: "src/Services/OrderImportService.cs".into(),
        before: "var a = new BinaryFormatter();\nreturn a.Deserialize(s);\n".into(),
        after: "return JsonSerializer.Deserialize<Order>(s);\n".into(),
    }]);
    assert_eq!(decision.result, GuardResult::Ok);
    assert!(!decision.touches_tests);
    assert!(!decision.test_expectation_changed);
}

#[test]
fn guard_blocks_test_deletion_emptying_and_skip_directives() {
    // Removing the only test (assertion + declaration) empties the test block.
    let removed_test = FilePatch {
        path: "tests/OrderTests.cs".into(),
        before: "public class OrderTests {\n    [Fact]\n    public void Works() {\n        Assert.True(true);\n    }\n}\n".into(),
        after: "public class OrderTests {\n}\n".into(),
    };
    let d = classify(&[removed_test]);
    assert_eq!(d.result, GuardResult::BlockedTestRemovalOrSkip);
    assert!(d.touches_tests);

    // A skip/only directive added to a test is blocked.
    let skip = FilePatch {
        path: "src/app/profile.component.spec.ts".into(),
        before: "it('shows profile', () => {\n  expect(1).toBe(1);\n});\n".into(),
        after: "it.skip('shows profile', () => {\n  expect(1).toBe(1);\n});\n".into(),
    };
    assert_eq!(classify(&[skip]).result, GuardResult::BlockedTestRemovalOrSkip);

    let ignore = FilePatch {
        path: "src/OrderTest.cs".into(),
        before: "public class T {\n  [Fact]\n  public void A() { Assert.True(true); }\n}\n".into(),
        after: "public class T {\n  [Fact(Skip = \"flaky\")]\n  public void A() { Assert.True(true); }\n}\n".into(),
    };
    assert_eq!(classify(&[ignore]).result, GuardResult::BlockedTestRemovalOrSkip);

    let emptied = FilePatch {
        path: "e2e/login.spec.ts".into(),
        before: "test('login', async () => { expect(true).toBe(true); });\n".into(),
        after: "  \n".into(),
    };
    assert_eq!(classify(&[emptied]).result, GuardResult::BlockedTestRemovalOrSkip);
}

#[test]
fn guard_requires_confirmation_for_expectation_changes_only() {
    let expectation = FilePatch {
        path: "tests/OrderTests.cs".into(),
        before: "Assert.Equal(1, count);\n".into(),
        after: "Assert.Equal(2, count);\n".into(),
    };
    let d = classify(&[expectation]);
    assert_eq!(d.result, GuardResult::ExpectationRequiresConfirm);
    assert!(d.touches_tests);
    assert!(d.test_expectation_changed);

    // Adding a helper inside a test file without touching expectations is ok.
    let helper = FilePatch {
        path: "src/order.service.spec.ts".into(),
        before: "describe('order', () => {\n  it('works', () => { expect(1).toBe(1); });\n});\n".into(),
        after: "function makeOrder() { return { id: 1 }; }\ndescribe('order', () => {\n  it('works', () => { expect(1).toBe(1); });\n});\n".into(),
    };
    let d = classify(&[helper]);
    assert_eq!(d.result, GuardResult::Ok);
    assert!(d.touches_tests);
    assert!(!d.test_expectation_changed);
}

#[test]
fn snapshot_apply_verify_and_restore_roundtrip() {
    let root = temp_dir("snap-root");
    let snap = temp_dir("snap-store");
    write(&root, "src/a.txt", "original A\n");
    write(&root, "src/b.txt", "untouched B\n");

    let taken = take_snapshot(&snap, &root, &["src/a.txt".to_string()]).unwrap();
    assert_eq!(taken.file_count, 1);
    assert_eq!(taken.bytes, "original A\n".len() as u64);
    let mut manifest = taken.manifest.clone();
    assert_eq!(manifest[0].path, "src/a.txt");
    assert!(manifest[0].existed);
    assert!(manifest[0].sha256_before.is_some());

    let written = apply_writes(&root, &[("src/a.txt".to_string(), b"fixed A\n".to_vec())]).unwrap();
    assert_eq!(written.len(), 1);
    let after_hash = written[0].1.clone();
    manifest[0].sha256_after = Some(after_hash);
    assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "fixed A\n");
    assert_eq!(fs::read_to_string(root.join("src/b.txt")).unwrap(), "untouched B\n");
    // No temporary files left behind by the atomic write.
    let leftovers: Vec<String> = fs::read_dir(root.join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.contains("duyarga-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");

    assert_eq!(verify_files(&root, &manifest, VerifyPhase::Before).unwrap(), vec!["src/a.txt".to_string()]);
    assert!(verify_files(&root, &manifest, VerifyPhase::After).unwrap().is_empty());
    write(&root, "src/a.txt", "user edit\n");
    assert_eq!(verify_files(&root, &manifest, VerifyPhase::After).unwrap(), vec!["src/a.txt".to_string()]);

    let restored = restore_snapshot(&snap, &root, &manifest).unwrap();
    assert_eq!(restored, 1);
    assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "original A\n");
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&snap);
}

#[test]
fn read_text_enforces_text_and_size_limits() {
    let root = temp_dir("read");
    write(&root, "ok.txt", "hello");
    assert_eq!(read_text(&root, "ok.txt", 100).unwrap(), "hello");
    assert_eq!(read_text(&root, "ok.txt", 2).unwrap_err().kind, WsErrorKind::TooLarge);
    fs::write(root.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    assert_eq!(read_text(&root, "bin.dat", 100).unwrap_err().kind, WsErrorKind::NotText);
    fs::write(root.join("bad.txt"), [0xff, 0xfe, 0xfd]).unwrap();
    assert_eq!(read_text(&root, "bad.txt", 100).unwrap_err().kind, WsErrorKind::NotText);
    assert_eq!(read_text(&root, "missing.txt", 100).unwrap_err().kind, WsErrorKind::NotFound);
    assert!(file_sha256(&root, "missing.txt").unwrap().is_none());
    assert!(file_sha256(&root, "ok.txt").unwrap().is_some());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn apply_writes_creates_new_files_inside_the_workspace_and_restore_removes_them() {
    let root = temp_dir("apply-new");
    write(&root, "src/existing.txt", "before\n");
    let snap = temp_dir("apply-new-snap");
    let paths = vec![
        "src/existing.txt".to_string(),
        "tests/New.Tests/NewTests.cs".to_string(),
    ];
    let taken = take_snapshot(&snap, &root, &paths).unwrap();
    assert_eq!(taken.file_count, 1);
    assert_eq!(taken.manifest[1].existed, false);

    // New nested file + modified existing file are written atomically.
    let written = apply_writes(
        &root,
        &[
            ("tests/New.Tests/NewTests.cs".to_string(), b"class NewTests {}\n".to_vec()),
            ("src/existing.txt".to_string(), b"after\n".to_vec()),
        ],
    )
    .unwrap();
    assert_eq!(written.len(), 2);
    assert_eq!(
        fs::read_to_string(root.join("tests/New.Tests/NewTests.cs")).unwrap(),
        "class NewTests {}\n"
    );
    assert_eq!(fs::read_to_string(root.join("src/existing.txt")).unwrap(), "after\n");

    // Escapes and absolute paths are still rejected for new files.
    assert_eq!(
        apply_writes(&root, &[("../outside.txt".to_string(), b"x".to_vec())]).unwrap_err().kind,
        WsErrorKind::InvalidPath
    );
    assert_eq!(
        apply_writes(&root, &[("/abs/outside.txt".to_string(), b"x".to_vec())]).unwrap_err().kind,
        WsErrorKind::InvalidPath
    );
    assert_eq!(
        apply_writes(&root, &[(".git/hooks/pre-commit".to_string(), b"x".to_vec())]).unwrap_err().kind,
        WsErrorKind::InvalidPath
    );

    // Restoring the snapshot puts the existing file back and removes the new file.
    restore_snapshot(&snap, &root, &taken.manifest).unwrap();
    assert_eq!(fs::read_to_string(root.join("src/existing.txt")).unwrap(), "before\n");
    assert!(!root.join("tests/New.Tests/NewTests.cs").exists());
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&snap);
}
