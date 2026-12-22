//! Seam (c)+(d)+(e) combined: dependency parsing/mapping (A4) and the passive
//! scan pipeline on the fixtures.

use duyarga_contract::finding::Location;
use duyarga_contract::vocab::{Confidence, Origin, ScanStep, Severity};
use duyarga_knowledge::kb::Kb;
use duyarga_knowledge::seed::{parse_seed_rulepacks, KB_SEED_BYTES};
use duyarga_scan::deps::*;
use duyarga_scan::pipeline::{run_passive, PassiveScanInput};
use duyarga_scan::rules::RuleEngine;
use duyarga_scan::walk::{walk_workspace, FileLang};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(name: &str) -> PathBuf {
    fixtures().join(name)
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "duyarga-scan-deps-{}-{}-{}",
            std::process::id(),
            name,
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn seed_kb() -> (Kb, TempDir) {
    let dir = TempDir::new("kb");
    let path = dir.path().join("kb.db");
    fs::write(&path, KB_SEED_BYTES).unwrap();
    (Kb::open_readonly(&path).unwrap(), dir)
}

fn engine() -> RuleEngine {
    let packs = parse_seed_rulepacks().unwrap();
    RuleEngine::compile(&packs)
}

// ---------------------------------------------------------------------------
// parsers
// ---------------------------------------------------------------------------

#[test]
fn csproj_parsing_reads_tfms_web_sdk_and_package_references() {
    let contents = fs::read_to_string(fixture("sample-dotnet/src/Siparis.Api/Siparis.Api.csproj")).unwrap();
    let info = parse_csproj(&contents);
    assert_eq!(info.tfms, vec!["net10.0".to_string()]);
    assert!(info.web_sdk);
    assert_eq!(info.package_references.len(), 1);
    assert_eq!(info.package_references[0].name, "Newtonsoft.Json");
    assert_eq!(info.package_references[0].version.as_deref(), Some("12.0.3"));

    let multi = r#"<Project Sdk="Microsoft.NET.Sdk">
      <PropertyGroup><TargetFrameworks>net10.0;net11.0</TargetFrameworks></PropertyGroup>
      <ItemGroup>
        <PackageReference Include="A" Version="1.2.3" />
        <PackageReference Include="B">
          <Version>4.5.6</Version>
        </PackageReference>
      </ItemGroup>
    </Project>"#;
    let info = parse_csproj(multi);
    assert_eq!(info.tfms, vec!["net10.0".to_string(), "net11.0".to_string()]);
    assert!(!info.web_sdk);
    assert_eq!(info.package_references.len(), 2);
    assert_eq!(info.package_references[1].version.as_deref(), Some("4.5.6"));
}

#[test]
fn central_package_versions_and_lockfile_parsing() {
    let props = r#"<Project>
      <ItemGroup>
        <PackageVersion Include="Newtonsoft.Json" Version="13.0.1" />
        <PackageVersion Include="Serilog" Version="4.0.0" />
      </ItemGroup>
    </Project>"#;
    let central = parse_central_package_versions(props);
    assert_eq!(central.get("Newtonsoft.Json").map(String::as_str), Some("13.0.1"));
    assert_eq!(central.get("Serilog").map(String::as_str), Some("4.0.0"));

    let lock = r#"{
      "version": 1,
      "dependencies": {
        "net10.0": {
          "Newtonsoft.Json": { "type": "Direct", "requested": "[12.0.3, )", "resolved": "12.0.3" },
          "System.Memory": { "type": "Transitive", "resolved": "4.5.5" },
          "MyProject": { "type": "Project" }
        }
      }
    }"#;
    let deps = parse_packages_lock(lock);
    assert_eq!(deps.len(), 2, "project entries are skipped: {deps:?}");
    assert_eq!(deps[0].name, "Newtonsoft.Json");
    assert_eq!(deps[0].version, "12.0.3");
    assert!(deps[0].is_direct);
    assert_eq!(deps[1].name, "System.Memory");
    assert!(!deps[1].is_direct);
}

#[test]
fn package_json_and_lock_parsing() {
    let pj = r#"{"name":"web","dependencies":{"@angular/core":"^22.1.0","lodash":"4.17.15"},"devDependencies":{"typescript":"~5.8.0"}}"#;
    let info = parse_package_json(pj).unwrap();
    assert_eq!(info.name.as_deref(), Some("web"));
    assert_eq!(info.angular_core_version.as_deref(), Some("22.1.0"));
    assert_eq!(info.dependencies.len(), 3);
    assert_eq!(plain_version_from_range("^22.1.0").as_deref(), Some("22.1.0"));
    assert_eq!(plain_version_from_range("~4.17.15").as_deref(), Some("4.17.15"));
    assert_eq!(plain_version_from_range(">=1.2.3").as_deref(), Some("1.2.3"));
    assert_eq!(plain_version_from_range("workspace:*"), None);
    assert_eq!(plain_version_from_range("^1.0.0 || ^2.0.0"), None);

    let lock = fs::read_to_string(fixture("sample-angular/package-lock.json")).unwrap();
    let deps = parse_package_lock(&lock);
    let names: Vec<&str> = deps.iter().map(|d| d.name.as_str()).collect();
    assert!(names.contains(&"lodash"));
    assert!(names.contains(&"tslib"), "transitive packages are included");
    assert!(names.contains(&"@angular/core"));
    assert!(!names.contains(&""), "root entry is skipped");
    let lodash = deps.iter().find(|d| d.name == "lodash").unwrap();
    assert_eq!(lodash.version, "4.17.15");
}

#[test]
fn collect_dependencies_uses_csproj_without_lockfile() {
    let walk = walk_workspace(&fixture("sample-dotnet")).unwrap();
    let deps = collect_dependencies(&walk);
    assert_eq!(deps.len(), 1);
    let d = &deps[0];
    assert_eq!(d.ecosystem, "nuget");
    assert_eq!(d.name, "Newtonsoft.Json");
    assert_eq!(d.installed_version, "12.0.3");
    assert!(d.is_direct);
    assert_eq!(d.dependency_kind, "package_reference");
    assert_eq!(d.source_file, "src/Siparis.Api/Siparis.Api.csproj");
}

#[test]
fn collect_dependencies_uses_central_versions_and_lockfiles() {
    let ws = TempDir::new("nuget-central");
    ws.write("Directory.Packages.props", r#"<Project><ItemGroup><PackageVersion Include="Serilog" Version="3.1.1" /></ItemGroup></Project>"#);
    ws.write("Api/Api.csproj", r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup><PackageReference Include="Serilog" /></ItemGroup></Project>"#);
    let walk = walk_workspace(ws.path()).unwrap();
    let deps = collect_dependencies(&walk);
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0].name, "Serilog");
    assert_eq!(deps[0].installed_version, "3.1.1");
    assert_eq!(deps[0].dependency_kind, "central_package");

    let ws = TempDir::new("nuget-lock");
    ws.write("Api/Api.csproj", r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup><PackageReference Include="Newtonsoft.Json" Version="12.0.3" /></ItemGroup></Project>"#);
    ws.write("Api/packages.lock.json", r#"{"version":1,"dependencies":{"net10.0":{"Newtonsoft.Json":{"type":"Direct","requested":"[12.0.3, )","resolved":"12.0.3"},"System.Memory":{"type":"Transitive","resolved":"4.5.5"}}}}"#);
    let walk = walk_workspace(ws.path()).unwrap();
    let deps = collect_dependencies(&walk);
    assert_eq!(deps.len(), 2, "lockfile is authoritative when present: {deps:?}");
    let direct = deps.iter().find(|d| d.name == "Newtonsoft.Json").unwrap();
    assert!(direct.is_direct);
    let transitive = deps.iter().find(|d| d.name == "System.Memory").unwrap();
    assert!(!transitive.is_direct);
    assert_eq!(transitive.dependency_kind, "lockfile_transitive");
}

#[test]
fn collect_dependencies_npm_from_lock_and_from_package_json() {
    let walk = walk_workspace(&fixture("sample-angular")).unwrap();
    let deps = collect_dependencies(&walk);
    let lodash = deps.iter().find(|d| d.name == "lodash").unwrap();
    assert_eq!(lodash.ecosystem, "npm");
    assert_eq!(lodash.installed_version, "4.17.15");
    assert!(lodash.is_direct);
    assert_eq!(lodash.dependency_kind, "npm_dependency");
    let tslib = deps.iter().find(|d| d.name == "tslib").unwrap();
    assert!(!tslib.is_direct);
    assert_eq!(tslib.dependency_kind, "lockfile_transitive");

    let ws = TempDir::new("npm-nolock");
    ws.write("package.json", r#"{"dependencies":{"@angular/core":"^22.1.0","lodash":"4.17.15"}}"#);
    let walk = walk_workspace(ws.path()).unwrap();
    let deps = collect_dependencies(&walk);
    let lodash = deps.iter().find(|d| d.name == "lodash").unwrap();
    assert_eq!(lodash.installed_version, "4.17.15");
    assert_eq!(lodash.requested_range.as_deref(), Some("4.17.15"));
    let ng = deps.iter().find(|d| d.name == "@angular/core").unwrap();
    assert_eq!(ng.installed_version, "22.1.0");
}

// ---------------------------------------------------------------------------
// advisory mapping
// ---------------------------------------------------------------------------

#[test]
fn dependency_findings_map_kev_and_epss_truthfully() {
    let (kb, _dir) = seed_kb();
    // lodash 4.17.15 -> GHSA-p6mc-m468-83gw (EPSS known, KEV unknown)
    let deps = vec![Dependency {
        ecosystem: "npm".into(),
        name: "lodash".into(),
        installed_version: "4.17.15".into(),
        requested_range: None,
        is_direct: true,
        is_dev: false,
        source_file: "package-lock.json".into(),
        dependency_kind: "npm_dependency".into(),
    }];
    let findings = scan_dependencies(&deps, &kb);
    assert_eq!(findings.len(), 1);
    let f = &findings[0];
    assert_eq!(f.origin, Origin::Dependency);
    assert_eq!(f.rule_id, "GHSA-p6mc-m468-83gw");
    assert_eq!(f.severity, Severity::High);
    assert_eq!(f.confidence, Some(Confidence::High));
    assert!(f.title.contains("lodash 4.17.15"));
    let dep = f.dependency.as_ref().unwrap();
    assert_eq!(dep.ecosystem, "npm");
    assert_eq!(dep.installed_version, "4.17.15");
    assert_eq!(dep.aliases, vec!["CVE-2020-8203".to_string()]);
    assert_eq!(dep.kev, None, "no KEV data in the seed snapshot -> unknown (NULL)");
    assert_eq!(dep.epss, Some(0.05213));
    assert_eq!(dep.epss_percentile, Some(0.92899));
    assert_eq!(dep.fixed_versions, vec!["4.17.19".to_string()]);
    assert_eq!(dep.recommended_version.as_deref(), Some("4.17.19"));
    assert_eq!(
        f.location,
        Location::Package {
            package: "lodash".into(),
            ecosystem: "npm".into(),
            version: "4.17.15".into()
        }
    );
    assert_eq!(f.cwe_id.as_deref(), Some("CWE-1321"));
    assert!(f.fix_guidance.as_ref().unwrap().summary.contains("4.17.19"));
    assert!(f.snippet_masked.is_none());

    // fixed version -> no finding
    let fixed = vec![Dependency {
        installed_version: "4.17.19".into(),
        ..deps[0].clone()
    }];
    assert!(scan_dependencies(&fixed, &kb).is_empty());
    let latest = vec![Dependency {
        installed_version: "4.17.21".into(),
        ..deps[0].clone()
    }];
    assert!(scan_dependencies(&latest, &kb).is_empty());
}

#[test]
fn newtonsoft_json_dependency_finding_has_unknown_kev_and_epss() {
    let (kb, _dir) = seed_kb();
    let deps = vec![Dependency {
        ecosystem: "nuget".into(),
        name: "Newtonsoft.Json".into(),
        installed_version: "12.0.3".into(),
        requested_range: Some("12.0.3".into()),
        is_direct: true,
        is_dev: false,
        source_file: "src/Siparis.Api/Siparis.Api.csproj".into(),
        dependency_kind: "package_reference".into(),
    }];
    let findings = scan_dependencies(&deps, &kb);
    assert_eq!(findings.len(), 1);
    let f = &findings[0];
    assert_eq!(f.rule_id, "GHSA-5crp-9r3c-p9vr");
    assert_eq!(f.severity, Severity::High);
    assert_eq!(f.severity_source.as_deref(), Some("cvss_v3"));
    let dep = f.dependency.as_ref().unwrap();
    assert_eq!(dep.cve_ids, vec!["CVE-2024-21907".to_string()]);
    assert_eq!(dep.kev, None);
    assert_eq!(dep.epss, None);
    assert_eq!(dep.epss_percentile, None);
    assert_eq!(dep.recommended_version.as_deref(), Some("13.0.1"));
    assert_eq!(dep.cvss_score, Some(7.5));
    // stable fingerprint across runs
    let again = scan_dependencies(&deps, &kb);
    assert_eq!(again[0].fingerprint, f.fingerprint);
    // no finding when the pinned version is fixed
    let fixed = vec![Dependency {
        installed_version: "13.0.1".into(),
        ..deps[0].clone()
    }];
    assert!(scan_dependencies(&fixed, &kb).is_empty());
}

// ---------------------------------------------------------------------------
// pipeline
// ---------------------------------------------------------------------------

struct PipelineRun {
    output: duyarga_scan::pipeline::PassiveScanOutput,
    progress: Vec<(ScanStep, u32, u32)>,
}

fn run(root: &Path, cancelled: bool) -> PipelineRun {
    let (kb, _kb_dir) = seed_kb();
    let engine = engine();
    let cancel = AtomicBool::new(cancelled);
    let mut progress = Vec::new();
    let output = run_passive(PassiveScanInput {
        root,
        engine: &engine,
        kb: &kb,
        cancel: &cancel,
        on_progress: &mut |step, current, total| progress.push((step, current, total)),
    })
    .expect("pipeline runs");
    PipelineRun { output, progress }
}

#[test]
fn pipeline_sample_dotnet_produces_all_three_finding_classes() {
    let run = run(&fixture("sample-dotnet"), false);
    let out = &run.output;
    assert!(!out.cancelled);
    assert_eq!(out.detection.kind, duyarga_contract::vocab::WorkspaceKind::Dotnet);
    assert_eq!(out.files_total, 6);
    assert_eq!(out.files_scanned, 6);
    assert_eq!(out.kb_version, "2026.12.21");
    assert_eq!(out.rule_pack_versions.get("dotnet_csharp").map(String::as_str), Some("2026.12.2"));
    assert_eq!(out.rule_pack_versions.get("angular_ts").map(String::as_str), Some("2026.12.2"));
    assert!(out.skipped_rules.is_empty());

    // progress: six ordered steps
    let steps: Vec<(ScanStep, u32, u32)> = run.progress.clone();
    assert_eq!(
        steps,
        vec![
            (ScanStep::Detect, 1, 6),
            (ScanStep::DotnetRules, 2, 6),
            (ScanStep::AngularRules, 3, 6),
            (ScanStep::Secrets, 4, 6),
            (ScanStep::Dependencies, 5, 6),
            (ScanStep::Report, 6, 6),
        ]
    );

    // class counts
    assert_eq!(out.by_class.get("code"), Some(&2));
    assert_eq!(out.by_class.get("secret"), Some(&3));
    assert_eq!(out.by_class.get("dependency"), Some(&1));
    assert_eq!(out.by_class.get("active"), Some(&0));
    assert_eq!(out.by_severity.get("critical"), Some(&1));
    assert_eq!(out.by_severity.get("high"), Some(&5)); // 3 secrets + 1 dependency + DUY-NET-003
    assert_eq!(out.by_severity.get("medium"), Some(&0));
    assert_eq!(out.findings.len(), 6);

    let by_rule = |rule: &str| {
        out.findings
            .iter()
            .filter(|f| f.rule_id == rule)
            .collect::<Vec<_>>()
    };
    let deser = by_rule("DUY-NET-001");
    assert_eq!(deser.len(), 1);
    assert_eq!(deser[0].origin, Origin::Code);
    assert_eq!(deser[0].severity, Severity::Critical);
    assert_eq!(deser[0].cwe_id.as_deref(), Some("CWE-502"));
    assert_eq!(deser[0].rule_pack_version.as_deref(), Some("2026.12.2"));
    assert_eq!(
        deser[0].location,
        Location::File {
            file: "src/Siparis.Api/Services/OrderImportService.cs".into(),
            start_line: 11,
            end_line: 11,
            start_col: None,
            end_col: None,
        }
    );
    assert!(deser[0].snippet_masked.as_deref().unwrap().contains("new BinaryFormatter()"));

    let razor = by_rule("DUY-NET-003");
    assert_eq!(razor.len(), 1);
    assert_eq!(razor[0].location.file_path(), Some("src/Siparis.Api/Controllers/HomeController.cs"));
    assert!(razor[0].snippet_masked.as_deref().unwrap().contains("Html.Raw(bio)"));

    let aws = by_rule("DUY-SEC-AWSKEY");
    assert_eq!(aws.len(), 1);
    let aws_snippet = aws[0].snippet_masked.as_deref().unwrap();
    assert!(aws_snippet.contains("AKIA••••••••L5P6"), "snippet: {aws_snippet}");
    assert!(!aws_snippet.contains("AKIAZ7Q2M4X9T8K3L5P6"));
    assert!(by_rule("DUY-SEC-CONNSTR")[0]
        .snippet_masked
        .as_deref()
        .unwrap()
        .contains("Sup3••••••••Pass"));
    assert!(!by_rule("DUY-SEC-CONNSTR")[0]
        .snippet_masked
        .as_deref()
        .unwrap()
        .contains("Sup3rS3cret!Pass"));
    assert!(by_rule("DUY-SEC-JWT")[0]
        .snippet_masked
        .as_deref()
        .unwrap()
        .contains("••••••••"));

    // no raw secret anywhere in any produced field
    let all_text = serde_json::to_string(&out.findings).unwrap();
    for raw in ["AKIAZ7Q2M4X9T8K3L5P6", "Sup3rS3cret!Pass", "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg"] {
        assert!(!all_text.contains(raw), "raw secret leaked into findings: {raw}");
    }

    let dep = by_rule("GHSA-5crp-9r3c-p9vr");
    assert_eq!(dep.len(), 1);
    assert_eq!(dep[0].origin, Origin::Dependency);
    assert_eq!(dep[0].severity, Severity::High);
    let info = dep[0].dependency.as_ref().unwrap();
    assert_eq!(info.name, "Newtonsoft.Json");
    assert_eq!(info.kev, None);
    assert_eq!(info.epss, None);
    assert_eq!(info.recommended_version.as_deref(), Some("13.0.1"));
}

#[test]
fn pipeline_sample_angular_produces_code_and_dependency_findings() {
    let run = run(&fixture("sample-angular"), false);
    let out = &run.output;
    assert!(!out.cancelled);
    assert_eq!(out.detection.kind, duyarga_contract::vocab::WorkspaceKind::Angular);
    assert_eq!(out.by_class.get("code"), Some(&3));
    assert_eq!(out.by_class.get("secret"), Some(&0));
    assert_eq!(out.by_class.get("dependency"), Some(&1));
    assert_eq!(out.by_severity.get("high"), Some(&4));
    assert_eq!(out.findings.len(), 4);

    let ng001: Vec<_> = out.findings.iter().filter(|f| f.rule_id == "DUY-NG-001").collect();
    assert_eq!(ng001.len(), 2);
    for f in &ng001 {
        assert_eq!(f.cwe_id.as_deref(), Some("CWE-79"));
        assert_eq!(f.origin, Origin::Code);
        assert_eq!(f.location.file_path(), Some("src/app/profile.component.ts"));
    }
    let ng004: Vec<_> = out.findings.iter().filter(|f| f.rule_id == "DUY-NG-004").collect();
    assert_eq!(ng004.len(), 1);
    assert_eq!(ng004[0].cwe_id.as_deref(), Some("CWE-95"));

    let lodash: Vec<_> = out.findings.iter().filter(|f| f.rule_id == "GHSA-p6mc-m468-83gw").collect();
    assert_eq!(lodash.len(), 1);
    let info = lodash[0].dependency.as_ref().unwrap();
    assert_eq!(info.epss, Some(0.05213));
    assert_eq!(info.kev, None);
    assert_eq!(info.recommended_version.as_deref(), Some("4.17.19"));
}

#[test]
fn pipeline_clean_fixtures_produce_no_findings() {
    for name in ["clean-dotnet", "clean-angular"] {
        let run = run(&fixture(name), false);
        let out = &run.output;
        assert!(!out.cancelled);
        assert!(
            out.findings.is_empty(),
            "{name} must have no false positives, got: {:?}",
            out.findings
                .iter()
                .map(|f| (&f.rule_id, &f.location))
                .collect::<Vec<_>>()
        );
        assert_eq!(out.by_class.values().sum::<u32>(), 0);
        assert_eq!(out.files_scanned, out.files_total);
    }
}

#[test]
fn pipeline_unsupported_workspace_skips_foreign_files() {
    let run = run(&fixture("sample-unsupported"), false);
    let out = &run.output;
    assert_eq!(out.detection.kind, duyarga_contract::vocab::WorkspaceKind::Unsupported);
    assert_eq!(out.unsupported_files, 1);
    assert!(out.findings.is_empty());
    assert_eq!(out.files_scanned, 1);
}

#[test]
fn pipeline_cancelled_flag_yields_no_findings() {
    let run = run(&fixture("sample-dotnet"), true);
    let out = &run.output;
    assert!(out.cancelled);
    assert!(out.findings.is_empty());
    assert!(out.by_class.values().all(|v| *v == 0));
}

#[test]
fn pipeline_skipped_files_are_reported() {
    let ws = TempDir::new("skips");
    ws.write("App.csproj", r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#);
    ws.write("Program.cs", "class Program { static void Main() {} }\n");
    ws.write("wwwroot/app.min.js", "console.log(1);");
    ws.write("wwwroot/logo.png", "not really a png");
    let walk = walk_workspace(ws.path()).unwrap();
    let walk_paths: Vec<&str> = walk.files.iter().map(|f| f.rel_path.as_str()).collect();
    assert!(!walk_paths.contains(&"wwwroot/app.min.js"));
    let run = run(ws.path(), false);
    let out = &run.output;
    assert_eq!(out.files_total, 4);
    assert_eq!(out.files_scanned, 2);
    let reasons: Vec<&str> = out.skipped.iter().map(|s| s.reason.as_str()).collect();
    assert!(reasons.contains(&"minified"));
    assert!(reasons.contains(&"binary"));
    assert_eq!(out.skipped.len(), 2);
}

#[test]
fn pipeline_is_deterministic_across_runs() {
    // same input => same findings (ids excluded: fingerprints and ordering must match)
    let a = run(&fixture("sample-dotnet"), false);
    let b = run(&fixture("sample-dotnet"), false);
    let summary = |o: &duyarga_scan::pipeline::PassiveScanOutput| {
        o.findings
            .iter()
            .map(|f| (f.fingerprint.clone(), f.rule_id.clone(), f.severity, f.title.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(summary(&a.output), summary(&b.output));
    assert_eq!(a.output.by_class, b.output.by_class);
    assert_eq!(a.output.by_severity, b.output.by_severity);
    // a second run on the same workspace is also side-effect free
    let walk_before = walk_workspace(&fixture("sample-dotnet")).unwrap();
    let files_before: Vec<(String, u64)> = walk_before
        .files
        .iter()
        .map(|f| (f.rel_path.clone(), f.size))
        .collect();
    let _ = run(&fixture("sample-dotnet"), false);
    let walk_after = walk_workspace(&fixture("sample-dotnet")).unwrap();
    let files_after: Vec<(String, u64)> = walk_after
        .files
        .iter()
        .map(|f| (f.rel_path.clone(), f.size))
        .collect();
    assert_eq!(files_before, files_after, "scanning must not modify the workspace");
    let _ = Arc::new(());
    let _ = FileLang::CSharp;
}
