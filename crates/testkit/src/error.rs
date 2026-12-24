//! Typed errors of the `testkit` crate (running existing .NET and Angular tests).
//!
//! Every error carries a stable `reason_code` that becomes `test_runs.error_code`
//! (or the `details.reason` of the command error envelope in the core).

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestkitErrorKind {
    /// The `dotnet` executable is not on PATH.
    DotnetSdkNotFound,
    /// The `node` executable is not on PATH.
    NodeNotFound,
    /// The Node sidecar entry (`runner.js`) could not be found.
    RunnerMissing,
    /// The Angular project uses Karma (not supported by this build).
    KarmaUnsupported,
    /// The Angular test builder/runner is not `@angular/build:unit-test` + Vitest.
    UnsupportedRunner,
    /// No `angular.json` exists in the workspace.
    NotAngular,
    /// The Angular project has no `test` target.
    NoTestTarget,
    /// The project's npm dependencies (`@angular/cli`) are missing.
    NpmDepsMissing,
    /// The project has no test projects of the requested framework.
    NoTestProjects,
    /// The target is ambiguous or invalid and the caller must choose one.
    TargetRequired,
    /// The test run exceeded its time budget.
    Timeout,
    /// The sidecar process died or broke the NDJSON protocol.
    SidecarCrashed,
    /// The sidecar answered with a JSON-RPC error.
    SidecarError,
    /// The child process could not be spawned.
    SpawnFailed,
    /// A file-system operation failed.
    Io,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TestkitError {
    pub kind: TestkitErrorKind,
    /// English diagnostic message (never shown to users directly).
    pub message: String,
    /// Candidate targets when `kind == TargetRequired`.
    pub targets: Vec<String>,
}

impl TestkitError {
    pub fn new(kind: TestkitErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            targets: Vec::new(),
        }
    }

    pub fn with_targets(mut self, targets: Vec<String>) -> Self {
        self.targets = targets;
        self
    }

    /// Stable upper-snake reason code stored in `test_runs.error_code`.
    pub fn reason_code(&self) -> &'static str {
        use TestkitErrorKind::*;
        match self.kind {
            DotnetSdkNotFound => "DOTNET_SDK_NOT_FOUND",
            NodeNotFound => "NODE_NOT_FOUND",
            RunnerMissing => "RUNNER_MISSING",
            KarmaUnsupported => "KARMA_UNSUPPORTED",
            UnsupportedRunner => "UNSUPPORTED_RUNNER",
            NotAngular => "NOT_ANGULAR",
            NoTestTarget => "NO_TEST_TARGET",
            NpmDepsMissing => "NPM_DEPS_MISSING",
            NoTestProjects => "NO_TEST_PROJECTS",
            TargetRequired => "TARGET_REQUIRED",
            Timeout => "TIMEOUT",
            SidecarCrashed => "RUNNER_CRASHED",
            SidecarError => "RUNNER_ERROR",
            SpawnFailed => "SPAWN_FAILED",
            Io => "IO_ERROR",
        }
    }

    /// JSON details used by the core error envelope.
    pub fn details(&self) -> Value {
        let mut details = json!({ "reason": self.reason_code() });
        if !self.targets.is_empty() {
            details["targets"] = json!(self.targets);
        }
        details
    }
}

impl std::fmt::Display for TestkitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.reason_code(), self.message)
    }
}

impl std::error::Error for TestkitError {}
