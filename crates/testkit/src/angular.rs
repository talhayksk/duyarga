//! Angular (TypeScript) unit-test discovery (#15, architecture §6.4).
//!
//! File-based: reads `<workspace>/angular.json` and inspects every project's
//! `test` target (`targets` or legacy `architect`). Supported: builder
//! `@angular/build:unit-test` with `options.runner` absent or `vitest`. Karma
//! (or any other builder/runner) is reported as unsupported. Discovery never
//! spawns `node` or `ng`; the actual run goes through the Node sidecar
//! (`runner.runUnit`, see `sidecar.rs`).

use crate::error::{TestkitError, TestkitErrorKind};
use duyarga_contract::vocab::TestRunner;
use serde_json::Value;
use std::path::Path;

/// Stable reason codes for unsupported Angular projects.
pub const REASON_KARMA_UNSUPPORTED: &str = "KARMA_UNSUPPORTED";
pub const REASON_UNSUPPORTED_RUNNER: &str = "UNSUPPORTED_RUNNER";
pub const REASON_NO_TEST_TARGET: &str = "NO_TEST_TARGET";

/// One `angular.json` project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AngularProject {
    pub name: String,
    /// Project root as written in `angular.json` (default `.`).
    pub root: String,
    /// Detected unit-test runner when a `test` target exists.
    pub runner: Option<TestRunner>,
    pub supported: bool,
    /// `KARMA_UNSUPPORTED` | `UNSUPPORTED_RUNNER` | `NO_TEST_TARGET` when unsupported.
    pub reason: Option<&'static str>,
}

/// File-based discovery result.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AngularDiscovery {
    /// True when a parseable `angular.json` with a `projects` object exists.
    pub has_angular_json: bool,
    /// Projects sorted by name.
    pub projects: Vec<AngularProject>,
}

fn classify_test_target(builder: &str, runner_option: Option<&str>) -> (Option<TestRunner>, bool, Option<&'static str>) {
    let builder = builder.trim().to_ascii_lowercase();
    if builder == "@angular/build:unit-test" {
        let runner = runner_option.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
        if runner.is_empty() || runner == "vitest" || runner.contains("vitest") {
            return (Some(TestRunner::Vitest), true, None);
        }
        if runner.contains("karma") {
            return (Some(TestRunner::Karma), false, Some(REASON_KARMA_UNSUPPORTED));
        }
        return (Some(TestRunner::Other), false, Some(REASON_UNSUPPORTED_RUNNER));
    }
    if builder.contains("karma") {
        return (Some(TestRunner::Karma), false, Some(REASON_KARMA_UNSUPPORTED));
    }
    (Some(TestRunner::Other), false, Some(REASON_UNSUPPORTED_RUNNER))
}

/// Classifies one project object from `angular.json`.
fn classify_project(name: &str, project: &Value) -> AngularProject {
    let root = project
        .get("root")
        .and_then(|v| v.as_str())
        .unwrap_or(".")
        .to_string();
    let targets = project
        .get("targets")
        .or_else(|| project.get("architect"))
        .and_then(|v| v.as_object());
    let Some(test_target) = targets.and_then(|t| t.get("test")).and_then(|v| v.as_object()) else {
        return AngularProject {
            name: name.to_string(),
            root,
            runner: None,
            supported: false,
            reason: Some(REASON_NO_TEST_TARGET),
        };
    };
    let builder = test_target
        .get("builder")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let runner_option = test_target
        .get("options")
        .and_then(|o| o.get("runner"))
        .and_then(|v| v.as_str());
    let (runner, supported, reason) = classify_test_target(builder, runner_option);
    AngularProject {
        name: name.to_string(),
        root,
        runner,
        supported,
        reason,
    }
}

/// Parses an `angular.json` document into projects (sorted by name).
pub fn parse_angular_json(text: &str) -> AngularDiscovery {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return AngularDiscovery::default();
    };
    let Some(projects) = value.get("projects").and_then(|p| p.as_object()) else {
        return AngularDiscovery::default();
    };
    let mut out: Vec<AngularProject> = projects
        .iter()
        .map(|(name, project)| classify_project(name, project))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    AngularDiscovery {
        has_angular_json: true,
        projects: out,
    }
}

/// File-based Angular discovery for `workspace`.
pub fn discover_angular(workspace: &Path) -> AngularDiscovery {
    let path = workspace.join("angular.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse_angular_json(&text),
        Err(_) => AngularDiscovery::default(),
    }
}

/// Maps an unsupported project to its typed error (Karma / other runner / no target).
pub fn unsupported_project_error(project: &AngularProject) -> Option<TestkitError> {
    match project.reason {
        Some(REASON_KARMA_UNSUPPORTED) => Some(TestkitError::new(
            TestkitErrorKind::KarmaUnsupported,
            format!(
                "The Angular project '{}' uses Karma, which this build does not support. \
                 Supported frameworks: .NET/C# and Angular/TypeScript (Angular unit tests require the Vitest runner).",
                project.name
            ),
        )),
        Some(REASON_UNSUPPORTED_RUNNER) => Some(TestkitError::new(
            TestkitErrorKind::UnsupportedRunner,
            format!(
                "The Angular project '{}' does not use the supported @angular/build:unit-test (Vitest) test runner. \
                 Supported frameworks: .NET/C# and Angular/TypeScript.",
                project.name
            ),
        )),
        Some(REASON_NO_TEST_TARGET) => Some(TestkitError::new(
            TestkitErrorKind::NoTestTarget,
            format!(
                "The Angular project '{}' has no test target. Supported frameworks: .NET/C# and Angular/TypeScript.",
                project.name
            ),
        )),
        _ => None,
    }
}

/// Picks the Angular project to run: an explicit name, the single project, or
/// the single supported project. Returns `TargetRequired` when ambiguous and
/// `NotAngular` when there is no `angular.json`.
pub fn resolve_angular_project(
    discovery: &AngularDiscovery,
    explicit: Option<&str>,
) -> Result<AngularProject, TestkitError> {
    if !discovery.has_angular_json {
        return Err(TestkitError::new(
            TestkitErrorKind::NotAngular,
            "No angular.json was found in this workspace. Supported frameworks: .NET/C# and Angular/TypeScript.",
        ));
    }
    if let Some(name) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return discovery
            .projects
            .iter()
            .find(|p| p.name == name)
            .cloned()
            .ok_or_else(|| {
                TestkitError::new(
                    TestkitErrorKind::TargetRequired,
                    format!("No Angular project named '{name}' exists in angular.json."),
                )
                .with_targets(discovery.projects.iter().map(|p| p.name.clone()).collect())
            });
    }
    if discovery.projects.len() == 1 {
        return Ok(discovery.projects[0].clone());
    }
    let supported: Vec<&AngularProject> = discovery.projects.iter().filter(|p| p.supported).collect();
    if supported.len() == 1 {
        return Ok(supported[0].clone());
    }
    if supported.len() > 1 {
        return Err(TestkitError::new(
            TestkitErrorKind::TargetRequired,
            "Several Angular projects have a test target; choose a target.",
        )
        .with_targets(supported.iter().map(|p| p.name.clone()).collect()));
    }
    // No supported project: surface the most specific unsupported reason.
    if let Some(karma) = discovery
        .projects
        .iter()
        .find(|p| p.reason == Some(REASON_KARMA_UNSUPPORTED))
    {
        return Ok(karma.clone());
    }
    if let Some(other) = discovery
        .projects
        .iter()
        .find(|p| p.reason == Some(REASON_UNSUPPORTED_RUNNER))
    {
        return Ok(other.clone());
    }
    discovery
        .projects
        .first()
        .cloned()
        .ok_or_else(|| TestkitError::new(TestkitErrorKind::NoTestTarget, "angular.json declares no projects."))
}
