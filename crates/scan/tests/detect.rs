//! Seam (c): project detection (A1) on the fixtures and on synthetic workspaces.

use duyarga_contract::vocab::{ModuleStatus, WorkspaceKind};
use duyarga_scan::detect::detect;
use duyarga_scan::walk::walk_workspace;
use duyarga_scan::ScanErrorKind;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(name: &str) -> PathBuf {
    fixtures().join(name)
}

struct TempWorkspace {
    dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "duyarga-scan-detect-{}-{}-{}",
            std::process::id(),
            name,
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempWorkspace { dir }
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn write_bytes(&self, rel: &str, content: &[u8]) {
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn sample_dotnet_is_detected_as_dotnet_net10() {
    let d = detect(&fixture("sample-dotnet")).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Dotnet);
    assert_eq!(d.name, "sample-dotnet");
    let dotnet = d.dotnet.as_ref().expect(".NET detection");
    assert_eq!(dotnet.tfms, vec!["net10.0".to_string()]);
    assert_eq!(dotnet.sdk_pin.as_deref(), Some("10.0.405"));
    assert_eq!(dotnet.project_count, 1);
    assert_eq!(dotnet.project_paths, vec!["src/Siparis.Api/Siparis.Api.csproj".to_string()]);
    assert!(dotnet.web_sdk);
    assert_eq!(dotnet.package_count, 1);
    assert!(d.angular.is_none());
    assert!(d
        .signals
        .iter()
        .any(|s| s == "Siparis.sln"), "signals: {:?}", d.signals);
    assert!(d.signals.iter().any(|s| s == "global.json"));
    assert!(d.signals.iter().any(|s| s == "src/Siparis.Api/Siparis.Api.csproj"));
    assert!(d.notes.is_empty(), "net10.0 must not produce a note: {:?}", d.notes);
    assert_eq!(d.counts.total, 6);
    assert_eq!(d.counts.scanned, 6);
    assert_eq!(d.counts.dotnet, 4); // 2 .cs + 1 .csproj + 1 .sln
    assert_eq!(d.counts.angular, 0);
    assert_eq!(d.counts.other, 2); // global.json + appsettings.json
    assert_eq!(d.counts.unsupported, 0);
    assert_eq!(d.counts.skipped, 0);
    assert!(d.unsupported.is_empty());
    assert!(!d.is_git_repo);
    assert_eq!(d.modules.a.status, ModuleStatus::Ready);
    assert_eq!(d.modules.b.status, ModuleStatus::Ready);
    assert_eq!(d.modules.c.status, ModuleStatus::NotConnected);
    assert_eq!(d.modules.d.status, ModuleStatus::DeviceLevel);
    assert!(d.saved_workspace_id.is_none());
    assert!(d.path.ends_with("fixtures/sample-dotnet"));
}

#[test]
fn sample_angular_is_detected_as_angular_22() {
    let d = detect(&fixture("sample-angular")).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Angular);
    let angular = d.angular.as_ref().expect("angular detection");
    assert_eq!(angular.angular_version.as_deref(), Some("22.1.0"));
    assert_eq!(angular.major, Some(22));
    assert!(angular.has_angular_json);
    assert!(angular.has_lockfile);
    assert_eq!(angular.package_count, 6);
    assert!(d.dotnet.is_none());
    assert!(d.notes.is_empty(), "Angular 22 must not produce a note: {:?}", d.notes);
    assert_eq!(d.counts.total, 4);
    assert_eq!(d.counts.angular, 1); // profile.component.ts
    assert_eq!(d.counts.other, 3); // angular.json + package.json + package-lock.json
    assert_eq!(d.counts.dotnet, 0);
    assert!(d.signals.iter().any(|s| s.contains("@angular/core 22.1.0")));
}

#[test]
fn sample_unsupported_reports_python_as_desteklenmiyor() {
    let d = detect(&fixture("sample-unsupported")).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Unsupported);
    assert_eq!(d.counts.unsupported, 1);
    assert_eq!(d.unsupported.len(), 1);
    let group = &d.unsupported[0];
    assert_eq!(group.language, "python");
    assert_eq!(group.extensions, vec![".py".to_string()]);
    assert_eq!(group.file_count, 1);
    assert_eq!(group.label, "desteklenmiyor");
    assert!(d.notes.iter().any(|n| n.code == "UNSUPPORTED_FILES"));
    assert!(d.notes.iter().any(|n| n.code == "NOT_A_PROJECT_ROOT"));
    assert_eq!(d.modules.a.status, ModuleStatus::Unavailable);
    assert_eq!(d.modules.b.status, ModuleStatus::Unavailable);
    assert_eq!(d.modules.a.detail.as_deref(), Some("unsupported_language"));
}

#[test]
fn dotnet_eol_and_unsupported_tfm_notes() {
    let ws = TempWorkspace::new("eol");
    ws.write(
        "Legacy/Legacy.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFrameworks>net8.0;net9.0</TargetFrameworks></PropertyGroup></Project>"#,
    );
    let d = detect(ws.path()).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Dotnet);
    let eol: Vec<_> = d.notes.iter().filter(|n| n.code == "DOTNET_EOL").collect();
    assert_eq!(eol.len(), 2);
    assert!(eol.iter().any(|n| n.message.contains("net8.0") && n.message.contains("10.11.2026")));
    assert!(eol.iter().any(|n| n.message.contains("net9.0")));
    // EOL frameworks are recognised, not reported as unsupported
    assert!(!d.notes.iter().any(|n| n.code == "DOTNET_UNSUPPORTED_TFM"));

    let ws = TempWorkspace::new("net48");
    ws.write(
        "Old/Old.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net48</TargetFramework></PropertyGroup></Project>"#,
    );
    let d = detect(ws.path()).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Dotnet, "kind is preserved for unsupported TFMs");
    assert!(d.notes.iter().any(|n| n.code == "DOTNET_UNSUPPORTED_TFM" && n.message.contains("net48")));

    let ws = TempWorkspace::new("net11");
    ws.write(
        "Next/Next.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net11.0</TargetFramework></PropertyGroup></Project>"#,
    );
    let d = detect(ws.path()).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Dotnet);
    assert!(d.notes.is_empty(), "net11.0 is recognised: {:?}", d.notes);
}

#[test]
fn angular_outside_supported_range_keeps_kind_and_adds_note() {
    let ws = TempWorkspace::new("ng16");
    ws.write(
        "package.json",
        r#"{"name":"legacy-web","dependencies":{"@angular/core":"^16.2.0"}}"#,
    );
    ws.write("angular.json", r#"{"version":1,"projects":{}}"#);
    ws.write("src/app/app.component.ts", "export class AppComponent {}\n");
    let d = detect(ws.path()).unwrap();
    assert_eq!(d.kind, WorkspaceKind::Angular);
    let angular = d.angular.as_ref().unwrap();
    assert_eq!(angular.major, Some(16));
    let note = d
        .notes
        .iter()
        .find(|n| n.code == "ANGULAR_UNSUPPORTED_VERSION")
        .expect("unsupported angular note");
    assert!(note.message.contains("16"));
    assert!(note.message.contains("21–22"));
    assert_eq!(d.modules.a.status, ModuleStatus::Ready, "scan still runs");
}

#[test]
fn combined_workspace_is_dotnet_angular() {
    let ws = TempWorkspace::new("both");
    ws.write(
        "Api/Api.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ws.write("Web/package.json", r#"{"dependencies":{"@angular/core":"^22.1.0"}}"#);
    ws.write("Web/angular.json", r#"{"version":1}"#);
    let d = detect(ws.path()).unwrap();
    assert_eq!(d.kind, WorkspaceKind::DotnetAngular);
    assert!(d.dotnet.is_some() && d.angular.is_some());
    assert_eq!(d.dotnet.as_ref().unwrap().tfms, vec!["net10.0".to_string()]);
    assert_eq!(d.angular.as_ref().unwrap().major, Some(22));
}

#[test]
fn walk_skips_binary_minified_ignored_and_oversized_files() {
    let ws = TempWorkspace::new("skips");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ws.write(".gitignore", "ignored-dir/\n*.log\n!keep.log\n");
    ws.write(".git/config", "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = https://github.com/anadolulojistik/siparis-yonetimi.git\n");
    ws.write(".git/HEAD", "ref: refs/heads/main\n");
    ws.write("ignored-dir/Secret.cs", "class Ignored {}\n");
    ws.write("logs/debug.log", "log line\n");
    ws.write("logs/keep.log", "kept log\n");
    ws.write("wwwroot/app.min.js", "console.log(1);");
    ws.write("wwwroot/app.js.map", "{}");
    ws.write_bytes("wwwroot/logo.png", &[0x89, b'P', b'N', b'G', 0, 0, 0, 1]);
    ws.write_bytes("data/blob.dat", &[1, 2, 3, 0, 4, 5]);
    ws.write("node_modules/pkg/index.js", "module.exports = 1;\n");
    ws.write("bin/Debug/App.dll", "MZ");
    ws.write("obj/project.assets.json", "{}");
    ws.write("dist/main.js", "console.log(1);\n");
    ws.write(".angular/cache.json", "{}");
    ws.write("TestResults/run.trx", "<test/>");
    ws.write("coverage/lcov.info", "SF:App.cs\n");
    ws.write("src/Big.cs", &"// filler line\n".repeat(80_000)); // > 1 MB
    ws.write("src/Program.cs", "class Program {}\n");
    ws.write("unreadable_note.txt", "hello\n");

    let walk = walk_workspace(ws.path()).unwrap();
    let paths: Vec<&str> = walk.files.iter().map(|f| f.rel_path.as_str()).collect();
    assert!(paths.contains(&"App.csproj"));
    assert!(paths.contains(&"src/Program.cs"));
    assert!(paths.contains(&".gitignore"));
    assert!(paths.contains(&"logs/keep.log"), "negated gitignore rule keeps the file");
    assert!(!paths.contains(&"ignored-dir/Secret.cs"));
    assert!(!paths.contains(&"logs/debug.log"));
    assert!(!paths.contains(&"wwwroot/app.min.js"));
    assert!(!paths.contains(&"wwwroot/app.js.map"));
    assert!(!paths.contains(&"wwwroot/logo.png"));
    assert!(!paths.contains(&"data/blob.dat"));
    assert!(!paths.contains(&"node_modules/pkg/index.js"));
    assert!(!paths.contains(&"bin/Debug/App.dll"));
    assert!(!paths.contains(&"obj/project.assets.json"));
    assert!(!paths.contains(&"dist/main.js"));
    assert!(!paths.contains(&"src/Big.cs"));

    let reason_of = |path: &str| {
        walk.skipped
            .iter()
            .find(|s| s.path == path)
            .map(|s| s.reason.as_str())
    };
    // an ignored directory is pruned like node_modules (not walked, no per-file entries)
    assert!(reason_of("ignored-dir/Secret.cs").is_none());
    assert_eq!(reason_of("logs/debug.log"), Some("gitignored"));
    assert_eq!(reason_of("wwwroot/app.min.js"), Some("minified"));
    assert_eq!(reason_of("wwwroot/app.js.map"), Some("source_map"));
    assert_eq!(reason_of("wwwroot/logo.png"), Some("binary"));
    assert_eq!(reason_of("data/blob.dat"), Some("binary"), "NUL sniff");
    assert_eq!(reason_of("src/Big.cs"), Some("too_large"));

    // excluded directories never appear at all (not even as skipped files)
    for excluded in ["node_modules", "bin", "obj", "dist", ".angular", "TestResults", "coverage"] {
        assert!(
            !walk.files.iter().any(|f| f.rel_path.starts_with(excluded)),
            "{excluded} should be excluded"
        );
    }
    assert!(!walk.files.iter().any(|f| f.rel_path.starts_with(".git/")));

    let d = detect(ws.path()).unwrap();
    assert!(d.is_git_repo);
    assert_eq!(d.git_remote_provider.as_deref(), Some("github"));
    assert_eq!(
        d.git_remote_url.as_deref(),
        Some("https://github.com/anadolulojistik/siparis-yonetimi.git")
    );
    assert_eq!(d.git_default_branch.as_deref(), Some("main"));
    assert_eq!(d.modules.c.detail.as_deref(), Some("anadolulojistik/siparis-yonetimi"));
    assert_eq!(d.counts.skipped, walk.skipped.len() as u32);
    assert!(d.counts.skipped >= 6);
}

#[test]
fn non_github_remote_is_reported_as_other() {
    let ws = TempWorkspace::new("gitlab");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ws.write(".git/config", "[remote \"origin\"]\n\turl = https://gitlab.com/team/app.git\n");
    let d = detect(ws.path()).unwrap();
    assert!(d.is_git_repo);
    assert_eq!(d.git_remote_provider.as_deref(), Some("other"));
    assert!(d.modules.c.detail.is_none(), "no GitHub slug for non-GitHub remote");
}

#[test]
fn git_remote_url_credentials_are_stripped_before_reporting() {
    // `.git/config` is untrusted workspace content: a remote URL with an embedded
    // token/credentials (common in CI clones) must not be returned or persisted.
    let ws = TempWorkspace::new("git-creds");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ws.write(
        ".git/config",
        "[remote \"origin\"]\n\turl = https://x-access-token:fake-token-value@github.com/acme/app.git\n",
    );
    let d = detect(ws.path()).unwrap();
    assert_eq!(
        d.git_remote_url.as_deref(),
        Some("https://github.com/acme/app.git"),
        "userinfo must be stripped from the reported remote URL"
    );
    assert_eq!(d.git_remote_provider.as_deref(), Some("github"));
    assert_eq!(d.modules.c.detail.as_deref(), Some("acme/app"));

    let ssh = TempWorkspace::new("git-ssh");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ssh.write(".git/config", "[remote \"origin\"]\n\turl = git@github.com:acme/app.git\n");
    let d = detect(ssh.path()).unwrap();
    assert_eq!(
        d.git_remote_url.as_deref(),
        Some("git@github.com:acme/app.git"),
        "scp-like SSH remotes carry no URL userinfo and stay unchanged"
    );
}

#[test]
fn unreadable_roots_produce_typed_errors() {
    let missing = std::env::temp_dir().join("duyarga-definitely-missing-dir-xyz");
    let err = detect(&missing).unwrap_err();
    assert_eq!(err.kind, ScanErrorKind::UnreadableRoot);
    assert_eq!(err.reason, "not_found");

    let ws = TempWorkspace::new("file-root");
    ws.write("file.txt", "x");
    let err = detect(&ws.path().join("file.txt")).unwrap_err();
    assert_eq!(err.kind, ScanErrorKind::UnreadableRoot);
    assert_eq!(err.reason, "not_a_directory");
}
