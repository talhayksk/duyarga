//! Read-only inventory extraction tests (#18): .NET TFM/central props/lockfile
//! transitive packages, npm package.json + package-lock, SDK guidance
//! ok/missing/mismatch, partial/failed states and the byte-identical guarantee.

use duyarga_packages::inventory::{extract, sdk_guidance, FixedDotnetProbe};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempWs {
    root: PathBuf,
}

impl TempWs {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "duyarga-packages-inv-{}-{}-{}",
            std::process::id(),
            name,
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn snapshot_bytes(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn probe_ok() -> FixedDotnetProbe {
    FixedDotnetProbe {
        sdks: vec!["10.0.405 [C:\\Program Files\\dotnet\\sdk]".to_string()],
        runtimes: vec![
            "Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]"
                .to_string(),
            "Microsoft.AspNetCore.App 10.0.0 [C:\\Program Files\\dotnet\\shared]".to_string(),
        ],
        error: None,
    }
}

fn mixed_workspace() -> TempWs {
    let ws = TempWs::new("mixed");
    ws.write(
        "src/Api/Api.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
    <PackageReference Include="Central.Pkg" />
    <PackageReference Update="Range.Pkg" Version="[1.0.0, 2.0.0)" />
  </ItemGroup>
</Project>
"#,
    );
    ws.write(
        "Directory.Packages.props",
        r#"<Project>
  <ItemGroup>
    <PackageVersion Include="Central.Pkg" Version="2.0.0" />
    <PackageVersion Include="Serilog" Version="3.1.2" />
  </ItemGroup>
</Project>
"#,
    );
    ws.write(
        "src/Api/packages.lock.json",
        r#"{
  "version": 2,
  "dependencies": {
    "net10.0": {
      "Newtonsoft.Json": { "type": "Direct", "requested": "[12.0.3, )", "resolved": "12.0.3" },
      "Central.Pkg": { "type": "Direct", "requested": "[2.0.0, )", "resolved": "2.0.0" },
      "Trans.Dep": { "type": "Transitive", "resolved": "1.0.0" },
      "Some.Project": { "type": "Project" }
    }
  }
}
"#,
    );
    ws.write(
        "global.json",
        r#"{ "sdk": { "version": "10.0.405", "rollForward": "latestFeature" } }"#,
    );
    ws.write(
        "Client/package.json",
        r#"{
  "name": "client",
  "version": "1.0.0",
  "dependencies": {
    "@angular/core": "^22.1.0",
    "lodash": "4.17.15"
  },
  "devDependencies": {
    "typescript": "~5.8.0"
  }
}
"#,
    );
    ws.write(
        "Client/package-lock.json",
        r#"{
  "name": "client",
  "lockfileVersion": 3,
  "packages": {
    "": { "name": "client", "version": "1.0.0" },
    "node_modules/@angular/core": { "version": "22.1.0" },
    "node_modules/lodash": { "version": "4.17.15" },
    "node_modules/typescript": { "version": "5.8.3", "dev": true },
    "node_modules/tslib": { "version": "2.6.2", "dev": true }
  }
}
"#,
    );
    ws
}

#[test]
fn extracts_dotnet_and_npm_inventory_without_writing_anything() {
    let ws = mixed_workspace();
    let before = snapshot_bytes(&ws.root);
    let inv = extract(&ws.root, &probe_ok());
    let after = snapshot_bytes(&ws.root);
    assert_eq!(before, after, "inventory extraction must not modify any file");

    assert_eq!(inv.state(), "complete");
    assert_eq!(inv.tfms.len(), 1);
    assert_eq!(inv.tfms[0].0, "src/Api/Api.csproj");
    assert_eq!(inv.tfms[0].1, vec!["net10.0".to_string()]);
    assert_eq!(inv.global_json_pin.as_deref(), Some("10.0.405"));
    assert_eq!(inv.angular_version.as_deref(), Some("22.1.0"));
    assert_eq!(
        inv.lockfiles,
        vec!["Client/package-lock.json".to_string(), "src/Api/packages.lock.json".to_string()]
    );
    assert_eq!(inv.sdk_guidance.status, "ok");
    assert!(inv.sdk_guidance.guidance.is_none());

    let find = |ecosystem: &str, name: &str| {
        inv.items
            .iter()
            .find(|i| i.ecosystem == ecosystem && i.name.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| panic!("missing item {ecosystem}:{name}"))
    };
    let newtonsoft = find("nuget", "Newtonsoft.Json");
    assert_eq!(newtonsoft.installed_version.as_deref(), Some("12.0.3"));
    assert_eq!(newtonsoft.requested_range.as_deref(), Some("12.0.3"));
    assert!(newtonsoft.is_direct);
    assert_eq!(newtonsoft.dependency_kind.as_deref(), Some("package_reference"));
    assert_eq!(newtonsoft.source_file.as_deref(), Some("src/Api/Api.csproj"));

    let central = find("nuget", "Central.Pkg");
    assert_eq!(central.installed_version.as_deref(), Some("2.0.0"));
    assert_eq!(central.dependency_kind.as_deref(), Some("central_package"));
    assert_eq!(central.source_file.as_deref(), Some("Directory.Packages.props"));
    assert!(central.is_direct);
    // Central entries not referenced by any csproj still count as direct.
    let serilog = find("nuget", "Serilog");
    assert_eq!(serilog.installed_version.as_deref(), Some("3.1.2"));
    // A range version has no exact installed version (never guessed).
    let range = find("nuget", "Range.Pkg");
    assert_eq!(range.installed_version, None);
    assert_eq!(range.requested_range.as_deref(), Some("[1.0.0, 2.0.0)"));
    // Lock-file transitive packages are listed; project references are not.
    let trans = find("nuget", "Trans.Dep");
    assert!(!trans.is_direct);
    assert_eq!(trans.installed_version.as_deref(), Some("1.0.0"));
    assert_eq!(trans.dependency_kind.as_deref(), Some("lockfile_transitive"));
    assert_eq!(trans.source_file.as_deref(), Some("src/Api/packages.lock.json"));
    assert!(inv.items.iter().all(|i| i.name != "Some.Project"));

    let lodash = find("npm", "lodash");
    assert_eq!(lodash.installed_version.as_deref(), Some("4.17.15"));
    assert_eq!(lodash.requested_range.as_deref(), Some("4.17.15"));
    assert!(lodash.is_direct && !lodash.is_dev);
    assert_eq!(lodash.dependency_kind.as_deref(), Some("npm_dependency"));
    let angular = find("npm", "@angular/core");
    assert_eq!(angular.installed_version.as_deref(), Some("22.1.0"));
    assert_eq!(angular.requested_range.as_deref(), Some("^22.1.0"));
    let ts = find("npm", "typescript");
    assert_eq!(ts.installed_version.as_deref(), Some("5.8.3"));
    assert!(ts.is_direct && ts.is_dev);
    let tslib = find("npm", "tslib");
    assert!(!tslib.is_direct);
    assert!(tslib.is_dev);
    assert_eq!(tslib.installed_version.as_deref(), Some("2.6.2"));
    assert_eq!(tslib.dependency_kind.as_deref(), Some("lockfile_transitive"));

    // Deterministic order: NuGet first, then npm, sorted by name.
    let keys: Vec<(String, String)> = inv
        .items
        .iter()
        .map(|i| (i.ecosystem.to_string(), i.name.to_ascii_lowercase()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
}

#[test]
fn missing_lockfile_is_noted_and_marks_the_inventory_partial() {
    let ws = TempWs::new("nolock");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Newtonsoft.Json" Version="12.0.3" /></ItemGroup>
</Project>
"#,
    );
    let inv = extract(&ws.root, &probe_ok());
    assert_eq!(inv.state(), "partial");
    assert!(inv.notes.iter().any(|n| n.contains("packages.lock.json yok")), "{:?}", inv.notes);
    assert_eq!(inv.items.len(), 1, "transitive packages are not listed without a lock file");
    assert!(inv.sdk_guidance.status == "ok");

    // A workspace with neither .csproj nor package.json is failed (not an error).
    let empty = TempWs::new("empty");
    empty.write("notes.txt", "hello");
    let inv = extract(&empty.root, &probe_ok());
    assert_eq!(inv.state(), "failed");
    assert!(inv.items.is_empty());
    assert!(inv.notes.iter().any(|n| n.contains("Desteklenen proje dosyası bulunamadı")));
}

#[test]
fn sdk_guidance_covers_ok_missing_and_mismatch() {
    let tfms = vec![("App.csproj".to_string(), vec!["net10.0".to_string()])];
    let sdks = ["10.0.405 [C:\\Program Files\\dotnet\\sdk]".to_string()];
    let rts = ["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]".to_string()];

    // ok: SDK major 10 + runtime 10.0 present.
    let ok = sdk_guidance(&tfms, Some("10.0.405"), &sdks, &rts, None);
    assert_eq!(ok.status, "ok");
    // missing: no SDK at all.
    let missing = sdk_guidance(&tfms, None, &[], &[], None);
    assert_eq!(missing.status, "missing");
    assert!(missing.guidance.unwrap().contains("kurmaz"));
    // missing: required SDK major absent (net8.0 needs SDK 8).
    let net8 = vec![("App.csproj".to_string(), vec!["net8.0".to_string()])];
    let missing8 = sdk_guidance(&net8, None, &sdks, &rts, None);
    assert_eq!(missing8.status, "missing");
    assert!(missing8.message.contains("net8.0"));
    // missing when the probe itself failed.
    let failed = sdk_guidance(&tfms, None, &sdks, &rts, Some("dotnet not on PATH"));
    assert_eq!(failed.status, "missing");
    // mismatch: SDK present but the runtime is missing.
    let mismatch_rt = sdk_guidance(&tfms, None, &sdks, &[], None);
    assert_eq!(mismatch_rt.status, "mismatch");
    assert!(mismatch_rt.message.contains("Microsoft.NETCore.App"));
    // mismatch: global.json pin major.minor not installed.
    let mismatch_pin = sdk_guidance(&tfms, Some("9.0.100"), &sdks, &rts, None);
    assert_eq!(mismatch_pin.status, "mismatch");
    assert!(mismatch_pin.message.contains("global.json"));
    // No .NET project: nothing to check.
    let none = sdk_guidance(&[], None, &[], &[], None);
    assert_eq!(none.status, "ok");
    // The probe error path of `extract` surfaces as a partial inventory.
    let ws = TempWs::new("probe-fail");
    ws.write(
        "App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    ws.write("packages.lock.json", r#"{"version":2,"dependencies":{}}"#);
    let inv = extract(
        &ws.root,
        &FixedDotnetProbe {
            sdks: vec![],
            runtimes: vec![],
            error: Some("dotnet executable not found".to_string()),
        },
    );
    assert_eq!(inv.state(), "partial");
    assert_eq!(inv.sdk_guidance.status, "missing");
    assert_eq!(inv.items.len(), 0);
}
