//! Seam tests for `duyarga-testkit` (#13/#15): TRX parsing, build errors,
//! .NET discovery/target resolution, launcher orchestration (completed,
//! build_failed, timeout, cancel, crashed, missing SDK), Angular discovery,
//! Vitest JSON mapping and the sidecar NDJSON protocol helpers. No real
//! `dotnet`, `node` or `ng` process is ever started here.

use duyarga_contract::vocab::{TestFramework, TestOutcome, TestRunner};
use duyarga_testkit::angular::{
    discover_angular, parse_angular_json, resolve_angular_project, unsupported_project_error,
    REASON_KARMA_UNSUPPORTED, REASON_NO_TEST_TARGET, REASON_UNSUPPORTED_RUNNER,
};
use duyarga_testkit::dotnet::{
    build_dotnet_args, build_dotnet_args_exact, discover_dotnet, escape_dotnet_filter, infer_dotnet_runner,
    resolve_dotnet_target, run_dotnet_with, validate_target_path, DotnetRunRequest, DotnetRunStatus,
    ProcessLauncher, SpawnOutput, SpawnSpec,
};
use duyarga_testkit::error::{TestkitError, TestkitErrorKind};
use duyarga_testkit::model::{
    disambiguate_keys, normalize_path, truncate_chars, CancelToken, RunTotals, TestResultData,
};
use duyarga_testkit::sidecar::{
    map_e2e_result, map_error_reason, map_run_result, notification_line, parse_e2e_discovery, parse_hello, parse_line,
    request_line, resolve_runner_path, resolve_runner_path_in, strip_verbatim_path, Incoming, RunnerEvent,
    SidecarHello, SidecarStatus, SIDECAR_PROTOCOL,
};
use duyarga_testkit::trx::{
    decode_xml_entities, extract_location_from_stack, format_build_errors, map_trx_outcome, parse_build_errors,
    parse_trx, parse_trx_duration, summarize_stack,
};
use duyarga_testkit::vitest::{
    map_protocol_results, map_protocol_results_for, map_vitest_report, map_vitest_status, parse_vitest_location,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-testkit-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

// ---------------------------------------------------------------------------
// TRX parsing
// ---------------------------------------------------------------------------

fn canned_trx() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun id="0f2c" name="t" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Results>
    <UnitTestResult executionId="e1" testId="t1" testName="Siparis.Tests.OrderTests.Creates_Order" computerName="DEV" duration="00:00:00.0123456" outcome="Passed" />
    <UnitTestResult executionId="e2" testId="t2" testName="Siparis.Tests.OrderTests.Import_Throws" computerName="DEV" duration="00:00:00.5000000" outcome="Failed">
      <Output>
        <ErrorInfo>
          <Message>Assert.Equal() Failure: expected &lt;13.0.1&gt; but got &lt;12.0.3&gt;
  at Siparis.Tests.OrderTests.Import_Throws() in C:\work\siparis\tests\Siparis.Tests\OrderTests.cs:line 42</Message>
          <StackTrace>   at Siparis.Tests.OrderTests.Import_Throws() in C:\work\siparis\tests\Siparis.Tests\OrderTests.cs:line 42
   at System.RuntimeMethodHandle.InvokeMethod(Object target, Void[] arguments, Signature sig, Boolean isConstructor)</StackTrace>
        </ErrorInfo>
      </Output>
    </UnitTestResult>
    <UnitTestResult executionId="e3" testId="t3" testName="Siparis.Tests.OrderTests.Error_Case" duration="00:00:01.0000000" outcome="Error">
      <Output><ErrorInfo><Message>boom</Message></ErrorInfo></Output>
    </UnitTestResult>
    <UnitTestResult executionId="e4" testId="t4" testName="Siparis.Tests.OrderTests.Timeout_Case" duration="00:00:02.0000000" outcome="Timeout" />
    <UnitTestResult executionId="e5" testId="t5" testName="Siparis.Tests.OrderTests.Aborted_Case" duration="00:00:00.0000000" outcome="Aborted" />
    <UnitTestResult executionId="e6" testId="t6" testName="Siparis.Tests.OrderTests.NotRun" duration="00:00:00.0000000" outcome="NotExecuted" />
    <UnitTestResult executionId="e7" testId="t7" testName="Siparis.Tests.OrderTests.Inconclusive_Case" duration="00:00:00.0000000" outcome="Inconclusive" />
    <UnitTestResult executionId="e8" testId="t8" testName="Siparis.Tests.OrderTests.Unknown_Case" duration="00:00:00.0000000" outcome="Pending" />
  </Results>
  <ResultSummary outcome="Failed">
    <Counters total="8" executed="8" passed="1" failed="3" />
  </ResultSummary>
</TestRun>"#
        .to_string()
}

#[test]
fn trx_outcomes_map_to_the_single_result_model() {
    let ws = Path::new(r"C:\work\siparis");
    let parsed = parse_trx(&canned_trx(), Some(ws));
    assert!(!parsed.had_malformed);
    assert_eq!(parsed.results.len(), 8);

    let by_key = |key: &str| parsed.results.iter().find(|r| r.test_key == key).unwrap();

    let passed = by_key("Siparis.Tests.OrderTests.Creates_Order");
    assert_eq!(passed.outcome, TestOutcome::Passed);
    assert_eq!(passed.duration_ms, Some(12), "00:00:00.0123456 rounds to 12 ms");
    assert!(passed.failure_message.is_none());
    assert_eq!(passed.name, "Siparis.Tests.OrderTests.Creates_Order");

    // Failed: message + location from the last `in <file>:line <n>` frame, relative to the workspace.
    let failed = by_key("Siparis.Tests.OrderTests.Import_Throws");
    assert_eq!(failed.outcome, TestOutcome::Failed);
    assert_eq!(failed.duration_ms, Some(500));
    assert_eq!(
        failed.failure_message.as_deref(),
        Some("Assert.Equal() Failure: expected <13.0.1> but got <12.0.3>\n  at Siparis.Tests.OrderTests.Import_Throws() in C:\\work\\siparis\\tests\\Siparis.Tests\\OrderTests.cs:line 42")
    );
    assert_eq!(failed.location_file.as_deref(), Some("tests/Siparis.Tests/OrderTests.cs"));
    assert_eq!(failed.location_line, Some(42));
    let stack = failed.stack_trace.as_deref().unwrap();
    assert!(stack.contains("OrderTests.cs:line 42"));
    assert!(!stack.to_lowercase().contains("assert.equal"), "stack summary holds only the StackTrace");

    // Error / Timeout / Aborted are failures too.
    for key in [
        "Siparis.Tests.OrderTests.Error_Case",
        "Siparis.Tests.OrderTests.Timeout_Case",
        "Siparis.Tests.OrderTests.Aborted_Case",
    ] {
        assert_eq!(by_key(key).outcome, TestOutcome::Failed, "{key}");
    }
    assert_eq!(by_key("Siparis.Tests.OrderTests.Timeout_Case").duration_ms, Some(2000));
    assert_eq!(by_key("Siparis.Tests.OrderTests.Error_Case").failure_message.as_deref(), Some("boom"));

    // NotExecuted / Inconclusive / unknown outcomes are skipped, never passed.
    for key in [
        "Siparis.Tests.OrderTests.NotRun",
        "Siparis.Tests.OrderTests.Inconclusive_Case",
        "Siparis.Tests.OrderTests.Unknown_Case",
    ] {
        assert_eq!(by_key(key).outcome, TestOutcome::Skipped, "{key}");
        assert!(by_key(key).failure_message.is_none());
    }

    let totals = RunTotals::from_results(&parsed.results);
    assert_eq!((totals.passed, totals.failed, totals.skipped, totals.total), (1, 4, 3, 8));
}

#[test]
fn trx_outcome_mapping_is_closed_and_never_counts_unknown_as_passed() {
    assert_eq!(map_trx_outcome("Passed"), TestOutcome::Passed);
    for raw in ["Failed", "Error", "Timeout", "Aborted"] {
        assert_eq!(map_trx_outcome(raw), TestOutcome::Failed, "{raw}");
    }
    for raw in ["NotExecuted", "Inconclusive", "", "Weird", "PassedButStopped"] {
        assert_eq!(map_trx_outcome(raw), TestOutcome::Skipped, "{raw}");
    }
}

#[test]
fn trx_duration_parsing_and_entities() {
    assert_eq!(parse_trx_duration("00:00:00.0123456"), Some(12));
    assert_eq!(parse_trx_duration("00:00:01.5000000"), Some(1500));
    assert_eq!(parse_trx_duration("01:02:03.0000000"), Some(3_723_000));
    assert_eq!(parse_trx_duration("not-a-duration"), None);
    assert_eq!(decode_xml_entities("a &lt;b&gt; &amp; &quot;c&quot; &apos;d&apos; &#65; &#x42; &unknown;"), "a <b> & \"c\" 'd' A B &unknown;");
}

#[test]
fn malformed_trx_never_panics_and_is_flagged() {
    // Garbage / empty
    let empty = parse_trx("", None);
    assert!(empty.results.is_empty());
    assert!(!empty.had_malformed);
    let garbage = parse_trx("<TestRun><Results><UnitTestResult testName=\"x\"", None);
    assert!(garbage.had_malformed);
    // A result element with neither testName nor outcome
    let odd = parse_trx("<UnitTestResult><Output/></UnitTestResult>", None);
    assert!(odd.had_malformed);
    assert!(odd.results.is_empty());
    // Self-closing passed test without body
    let ok = parse_trx(r#"<UnitTestResult testName="A.B" outcome="Passed" duration="00:00:00.0000000"/>"#, None);
    assert!(!ok.had_malformed);
    assert_eq!(ok.results.len(), 1);
    assert_eq!(ok.results[0].outcome, TestOutcome::Passed);
    // Filter-not-run style: NotExecuted with body
    let skipped = parse_trx(
        r#"<UnitTestResult testName="A.C" outcome="NotExecuted"><Output><StdOut>skipped</StdOut></Output></UnitTestResult>"#,
        None,
    );
    assert_eq!(skipped.results[0].outcome, TestOutcome::Skipped);
    assert!(skipped.results[0].failure_message.is_none());
}

#[test]
fn stack_location_uses_the_last_source_frame_and_summary_is_bounded() {
    let stack = "   at A.M1() in C:\\proj\\src\\A.cs:line 10\n   at A.M2() in C:\\proj\\src\\B.cs:line 99\n   at System.Thing()";
    let (file, line) = extract_location_from_stack(stack, Some(Path::new("C:\\proj"))).unwrap();
    assert_eq!(file, "src/B.cs");
    assert_eq!(line, 99);
    assert!(extract_location_from_stack("   at X.Y()", None).is_none());
    assert!(extract_location_from_stack("   at X.Y() in C:\\a\\B.cs:line 0", None).is_none());

    let long: String = (1..=30).map(|i| format!("   at Ns.C{i}() in C:\\p\\F{i}.cs:line {i}")).collect::<Vec<_>>().join("\n");
    let summary = summarize_stack(&long).unwrap();
    let lines: Vec<&str> = summary.lines().collect();
    assert_eq!(lines.len(), duyarga_testkit::trx::STACK_SUMMARY_MAX_LINES + 1);
    assert!(lines.last().unwrap().contains("18 satır daha"));
    assert!(summary.chars().count() <= duyarga_testkit::trx::STACK_SUMMARY_MAX_CHARS);
    assert!(summarize_stack("   ").is_none());
}

// ---------------------------------------------------------------------------
// Build errors
// ---------------------------------------------------------------------------

#[test]
fn build_errors_are_parsed_from_cs_compiler_lines() {
    let output = "\
  Determining projects to restore...
  C:\\work\\siparis\\tests\\Siparis.Tests\\OrderTests.cs(12,5): error CS0246: The type or namespace name 'Xunit' could not be found [C:\\work\\siparis\\tests\\Siparis.Tests\\Siparis.Tests.csproj]
C:\\work\\siparis\\src\\Order.cs(7,9): error CS1002: ; expected
C:\\work\\siparis\\src\\Order.cs(7,9): error CS1002: ; expected
warning CS0168: The variable 'e' is declared but never used
Build FAILED.
";
    let errors = parse_build_errors(output, Some(Path::new("C:\\work\\siparis")));
    assert_eq!(errors.len(), 2, "deduplicated, warnings ignored");
    assert_eq!(errors[0].code, "CS0246");
    assert_eq!(errors[0].file.as_deref(), Some("tests/Siparis.Tests/OrderTests.cs"));
    assert_eq!(errors[0].line, Some(12));
    assert!(errors[0].message.starts_with("The type or namespace name 'Xunit'"));
    assert_eq!(errors[1].code, "CS1002");
    assert_eq!(errors[1].file.as_deref(), Some("src/Order.cs"));

    let formatted = format_build_errors(&errors);
    assert!(formatted.contains("tests/Siparis.Tests/OrderTests.cs(12): error CS0246:"));
    assert!(formatted.contains("src/Order.cs(7): error CS1002: ; expected"));
    // Bounded to 5 errors.
    let many: Vec<_> = (0..8)
        .map(|i| duyarga_testkit::trx::BuildError {
            code: format!("CS{:04}", 1000 + i),
            message: format!("m{i}"),
            file: Some(format!("f{i}.cs")),
            line: Some(i + 1),
        })
        .collect();
    let formatted = format_build_errors(&many);
    assert!(formatted.contains("3 hata daha"));
    assert_eq!(parse_build_errors("nothing here", None).len(), 0);
}

// ---------------------------------------------------------------------------
// .NET discovery and target resolution
// ---------------------------------------------------------------------------

#[test]
fn dotnet_discovery_finds_xunit_nunit_mstest_testsdk_and_istestproject() {
    let ws = temp_dir("dotnet-discovery");
    write_file(&ws.join("Siparis.sln"), "Microsoft Visual Studio Solution File");
    write_file(
        &ws.join("src/Siparis.Api/Siparis.Api.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    write_file(
        &ws.join("tests/Order.Tests/Order.Tests.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup>
            <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
            <PackageReference Include="xunit" Version="2.9.0" />
        </ItemGroup></Project>"#,
    );
    write_file(
        &ws.join("tests/Legacy.Tests/Legacy.Tests.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="NUnit" Version="4.0.0" /></ItemGroup></Project>"#,
    );
    write_file(
        &ws.join("tests/Mstest.Tests/Mstest.Tests.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="MSTest.TestFramework" Version="3.0.0" /></ItemGroup></Project>"#,
    );
    write_file(
        &ws.join("tests/Flagged.Tests/Flagged.Tests.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><IsTestProject>true</IsTestProject></PropertyGroup></Project>"#,
    );
    // Build outputs and node_modules are never walked.
    write_file(
        &ws.join("tests/Order.Tests/bin/Debug/Hidden.Tests.csproj"),
        r#"<Project><ItemGroup><PackageReference Include="xunit" /></ItemGroup></Project>"#,
    );
    write_file(
        &ws.join("node_modules/pkg/Fake.Tests.csproj"),
        r#"<Project><ItemGroup><PackageReference Include="xunit" /></ItemGroup></Project>"#,
    );

    let discovery = discover_dotnet(&ws);
    assert_eq!(discovery.csproj_count, 5, "4 test + 1 non-test project");
    let names: Vec<&str> = discovery.test_projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Flagged.Tests", "Legacy.Tests", "Mstest.Tests", "Order.Tests"], "sorted by relative path");
    let runner = |name: &str| discovery.test_projects.iter().find(|p| p.name == name).unwrap().runner;
    assert_eq!(runner("Order.Tests"), TestRunner::Xunit);
    assert_eq!(runner("Legacy.Tests"), TestRunner::Nunit);
    assert_eq!(runner("Mstest.Tests"), TestRunner::Mstest);
    assert_eq!(runner("Flagged.Tests"), TestRunner::Other);
    assert_eq!(discovery.solution.as_deref(), Some("Siparis.sln"));
    assert_eq!(
        discovery.test_projects[0].rel_path,
        "tests/Flagged.Tests/Flagged.Tests.csproj"
    );

    // Single project: no explicit target needed.
    let single = resolve_dotnet_target(
        &ws,
        &duyarga_testkit::dotnet::DotnetDiscovery {
            csproj_count: 2,
            test_projects: vec![discovery.test_projects[3].clone()],
            solution: Some("Siparis.sln".into()),
        },
        None,
    )
    .unwrap();
    assert_eq!(single.rel_path, "tests/Order.Tests/Order.Tests.csproj");
    assert!(!single.is_solution);
    assert_eq!(single.runner, Some(TestRunner::Xunit));

    // Several test projects + solution: solution-level single call.
    let multiple = resolve_dotnet_target(&ws, &discovery, None).unwrap();
    assert_eq!(multiple.rel_path, "Siparis.sln");
    assert!(multiple.is_solution);

    // Several test projects, no solution: the user must pick one.
    let no_solution = duyarga_testkit::dotnet::DotnetDiscovery {
        csproj_count: discovery.csproj_count,
        test_projects: discovery.test_projects.clone(),
        solution: None,
    };
    let error = resolve_dotnet_target(&ws, &no_solution, None).unwrap_err();
    assert_eq!(error.kind, TestkitErrorKind::TargetRequired);
    assert_eq!(error.targets.len(), 4);
    assert_eq!(error.reason_code(), "TARGET_REQUIRED");

    // Explicit target is validated and resolved.
    let explicit = resolve_dotnet_target(&ws, &discovery, Some("tests/Order.Tests/Order.Tests.csproj")).unwrap();
    assert_eq!(explicit.rel_path, "tests/Order.Tests/Order.Tests.csproj");
    for bad in [
        "../escape/Evil.csproj",
        "C:/abs/Evil.csproj",
        "tests/Order.Tests/Missing.csproj",
        "tests/Order.Tests/Order.Tests.cs",
    ] {
        let err = resolve_dotnet_target(&ws, &discovery, Some(bad)).unwrap_err();
        assert_eq!(err.kind, TestkitErrorKind::TargetRequired, "{bad}");
    }
    // An empty/blank explicit target is treated as absent (default resolution).
    assert!(resolve_dotnet_target(&ws, &discovery, Some("   ")).unwrap().is_solution);
    assert!(validate_target_path(&ws, "Siparis.sln").is_ok());
    // No test projects at all.
    let none = duyarga_testkit::dotnet::DotnetDiscovery {
        csproj_count: 1,
        test_projects: vec![],
        solution: None,
    };
    assert_eq!(
        resolve_dotnet_target(&ws, &none, None).unwrap_err().kind,
        TestkitErrorKind::NoTestProjects
    );
    // Discovery on an empty/angular workspace finds nothing.
    let empty = temp_dir("dotnet-empty");
    let discovery = discover_dotnet(&empty);
    assert!(discovery.test_projects.is_empty());
    assert_eq!(discovery.csproj_count, 0);
}

#[test]
fn dotnet_command_args_are_fixed_and_filter_is_escaped() {
    let args = build_dotnet_args("run-1", "tests/Order.Tests/Order.Tests.csproj", Path::new(r"C:\data\runs\run-1"), None);
    assert_eq!(
        args,
        vec![
            "test",
            "tests/Order.Tests/Order.Tests.csproj",
            "--logger",
            "trx;LogFileName=run-1.trx",
            "--results-directory",
            r"C:\data\runs\run-1",
            "--nologo",
            "-v",
            "minimal",
        ]
    );
    let args = build_dotnet_args("run-1", "Siparis.sln", Path::new("/data/runs/run-1"), Some(r#"Order "quoted" \ test"#));
    let filter_pos = args.iter().position(|a| a == "--filter").unwrap();
    assert_eq!(args[filter_pos + 1], r#"FullyQualifiedName~Order \"quoted\" \\ test"#);
    assert_eq!(escape_dotnet_filter(r#"a"b\c"#), r#"a\"b\\c"#);
    assert_eq!(infer_dotnet_runner("<Project></Project>"), None);
}

#[test]
fn dotnet_exact_filter_is_emitted_for_the_single_test_rerun() {
    // Substring filter stays the default (`~`).
    let approx = build_dotnet_args_exact("run-1", "T.csproj", Path::new("/runs/run-1"), Some("OrderTests"), false);
    let pos = approx.iter().position(|a| a == "--filter").unwrap();
    assert_eq!(approx[pos + 1], "FullyQualifiedName~OrderTests");
    // Exact FullyQualifiedName filter for the single-test rerun (#16).
    let exact = build_dotnet_args_exact(
        "run-1",
        "T.csproj",
        Path::new("/runs/run-1"),
        Some(r#"Siparis.Tests.OrderTests.Import "quoted""#),
        true,
    );
    let pos = exact.iter().position(|a| a == "--filter").unwrap();
    assert_eq!(
        exact[pos + 1],
        r#"FullyQualifiedName=Siparis.Tests.OrderTests.Import \"quoted\""#
    );
}

/// Fake launcher: records the spec, optionally writes a TRX file into the
/// results directory and returns a scripted output.
struct FakeLauncher {
    script: Mutex<Vec<Scripted>>,
    specs: Mutex<Vec<SpawnSpec>>,
}

struct Scripted {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
    cancelled: bool,
    trx: Option<(&'static str, &'static str)>,
}

impl FakeLauncher {
    fn new(script: Vec<Scripted>) -> Self {
        Self {
            script: Mutex::new(script),
            specs: Mutex::new(Vec::new()),
        }
    }
    fn specs(&self) -> Vec<SpawnSpec> {
        self.specs.lock().unwrap().clone()
    }
}

impl ProcessLauncher for FakeLauncher {
    fn launch(&self, spec: &SpawnSpec, _cancel: &CancelToken) -> Result<SpawnOutput, TestkitError> {
        self.specs.lock().unwrap().push(spec.clone());
        let item = self.script.lock().unwrap().remove(0);
        if let Some((name, content)) = item.trx {
            let dir = spec
                .args
                .iter()
                .position(|a| a == "--results-directory")
                .map(|i| PathBuf::from(&spec.args[i + 1]))
                .unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            write_file(&dir.join(name), content);
        }
        Ok(SpawnOutput {
            exit_code: item.exit_code,
            stdout: item.stdout,
            stderr: item.stderr,
            timed_out: item.timed_out,
            cancelled: item.cancelled,
            duration_ms: 42,
        })
    }
}

fn dotnet_request(ws: &Path, results_dir: &Path, filter: Option<&str>) -> DotnetRunRequest {
    DotnetRunRequest {
        run_id: "0193b7c4-0000-7000-8000-0000000000aa".into(),
        workspace: ws.to_path_buf(),
        target: "tests/Order.Tests/Order.Tests.csproj".into(),
        filter: filter.map(|f| f.to_string()),
        filter_exact: false,
        results_dir: results_dir.to_path_buf(),
        timeout_ms: 60_000,
    }
}

#[test]
fn run_dotnet_with_parses_trx_merges_files_and_reports_totals() {
    let ws = temp_dir("dotnet-run-ws");
    let results = temp_dir("dotnet-run-results");
    let trx = r#"<TestRun><Results>
        <UnitTestResult testName="A.T1" outcome="Passed" duration="00:00:00.0050000" />
        <UnitTestResult testName="A.T2" outcome="Failed" duration="00:00:00.0100000"><Output><ErrorInfo><Message>bad</Message><StackTrace>at A.T2() in C:\ws\tests\T.cs:line 7</StackTrace></ErrorInfo></Output></UnitTestResult>
    </Results></TestRun>"#;
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: Some(1),
        stdout: "Failed! - Failed: 1, Passed: 1".into(),
        stderr: String::new(),
        timed_out: false,
        cancelled: false,
        trx: Some(("0193b7c4-0000-7000-8000-0000000000aa.trx", trx)),
    }]);
    let cancel = CancelToken::new();
    let result = run_dotnet_with(&launcher, &|| Some(PathBuf::from("dotnet.exe")), &dotnet_request(&ws, &results, None), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::Completed, "exit code 1 with a TRX is a completed run with failures");
    assert_eq!((result.totals.passed, result.totals.failed, result.totals.skipped, result.totals.total), (1, 1, 0, 2));
    assert_eq!(result.duration_ms, 42);
    assert!(result.error_code.is_none());
    let failed = result.results.iter().find(|r| r.outcome == TestOutcome::Failed).unwrap();
    assert_eq!(failed.failure_message.as_deref(), Some("bad"));
    // The TRX frame uses an absolute path outside the temp workspace, so it is kept absolute.
    assert_eq!(failed.location_file.as_deref(), Some("C:/ws/tests/T.cs"));
    assert_eq!(failed.location_line, Some(7));

    // The spawned command: program, fixed args, workspace cwd, cleaned env.
    let spec = &launcher.specs()[0];
    assert_eq!(spec.program, PathBuf::from("dotnet.exe"));
    assert_eq!(spec.cwd, ws);
    assert_eq!(spec.args[0], "test");
    assert_eq!(spec.args[1], "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(spec.args[2], "--logger");
    assert_eq!(spec.args[3], "trx;LogFileName=0193b7c4-0000-7000-8000-0000000000aa.trx");
    assert!(spec.args.contains(&"--nologo".to_string()));
    assert!(spec.env_remove_prefixes.contains(&"DOTNET_".to_string()));
    assert!(spec.env_set.iter().any(|(k, v)| k == "DOTNET_CLI_TELEMETRY_OPTOUT" && v == "1"));
    assert!(spec.env_set.iter().any(|(k, _)| k == "DOTNET_NOLOGO"));
    assert_eq!(spec.timeout_ms, 60_000);

    // A filter is appended as --filter FullyQualifiedName~<escaped>.
    let results_filter = temp_dir("dotnet-run-results-filter");
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
        timed_out: false,
        cancelled: false,
        trx: None,
    }]);
    let result = run_dotnet_with(&launcher, &|| Some(PathBuf::from("dotnet.exe")), &dotnet_request(&ws, &results_filter, Some("Order.Tests")), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::Completed);
    assert_eq!(result.totals.total, 0);
    let spec = &launcher.specs()[0];
    let pos = spec.args.iter().position(|a| a == "--filter").unwrap();
    assert_eq!(spec.args[pos + 1], "FullyQualifiedName~Order.Tests");
}

#[test]
fn run_dotnet_with_maps_build_failure_timeout_cancel_crash_and_missing_sdk() {
    let ws = temp_dir("dotnet-run-ws2");
    let cancel = CancelToken::new();
    let locate = || Some(PathBuf::from("dotnet.exe"));

    // Build failure: compiler errors, no TRX.
    let results = temp_dir("dotnet-run-results-build");
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: Some(1),
        stdout: r"C:\ws\tests\T.cs(4,5): error CS1002: ; expected".into(),
        stderr: String::new(),
        timed_out: false,
        cancelled: false,
        trx: None,
    }]);
    let result = run_dotnet_with(&launcher, &locate, &dotnet_request(&ws, &results, None), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::BuildFailed);
    assert_eq!(result.error_code.as_deref(), Some("BUILD_FAILED"));
    let message = result.error_message.as_deref().unwrap();
    assert!(message.contains("CS1002"));
    assert!(message.contains("; expected"));

    // Timeout.
    let results = temp_dir("dotnet-run-results-timeout");
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: None,
        stdout: String::new(),
        stderr: String::new(),
        timed_out: true,
        cancelled: false,
        trx: None,
    }]);
    let result = run_dotnet_with(&launcher, &locate, &dotnet_request(&ws, &results, None), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::Failed);
    assert_eq!(result.error_code.as_deref(), Some("TIMEOUT"));

    // Cancelled mid-run: a TRX written before the stop is preserved and counted.
    let results = temp_dir("dotnet-run-results-cancel");
    let partial_trx = r#"<TestRun><Results><UnitTestResult testName="A.Done" outcome="Passed" duration="00:00:00.0010000" /></Results></TestRun>"#;
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: None,
        stdout: String::new(),
        stderr: String::new(),
        timed_out: false,
        cancelled: true,
        trx: Some(("0193b7c4-0000-7000-8000-0000000000aa.trx", partial_trx)),
    }]);
    let result = run_dotnet_with(&launcher, &locate, &dotnet_request(&ws, &results, None), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::Cancelled);
    assert_eq!(result.totals.passed, 1, "completed TRX preserved on cancel");
    assert!(result.error_code.is_none());

    // Crash: non-zero exit, no TRX, no compiler errors.
    let results = temp_dir("dotnet-run-results-crash");
    let launcher = FakeLauncher::new(vec![Scripted {
        exit_code: Some(134),
        stdout: String::new(),
        stderr: "The active test run was aborted. Reason: Test host process crashed".into(),
        timed_out: false,
        cancelled: false,
        trx: None,
    }]);
    let result = run_dotnet_with(&launcher, &locate, &dotnet_request(&ws, &results, None), &cancel).unwrap();
    assert_eq!(result.status, DotnetRunStatus::Crashed);
    assert_eq!(result.error_code.as_deref(), Some("RUNNER_CRASHED"));
    assert!(result.error_message.as_deref().unwrap().contains("Test host process crashed"));

    // Missing .NET SDK: typed error, nothing is spawned.
    let launcher = FakeLauncher::new(vec![]);
    let error = run_dotnet_with(&launcher, &|| None, &dotnet_request(&ws, &results, None), &cancel).unwrap_err();
    assert_eq!(error.kind, TestkitErrorKind::DotnetSdkNotFound);
    assert_eq!(error.reason_code(), "DOTNET_SDK_NOT_FOUND");
    assert!(launcher.specs().is_empty());
}

// ---------------------------------------------------------------------------
// Angular discovery
// ---------------------------------------------------------------------------

fn angular_json(variant: &str) -> String {
    let test_target = match variant {
        "vitest-default" => r#"{ "builder": "@angular/build:unit-test", "options": { "tsConfig": "tsconfig.spec.json" } }"#,
        "vitest-explicit" => r#"{ "builder": "@angular/build:unit-test", "options": { "runner": "vitest" } }"#,
        "karma-runner" => r#"{ "builder": "@angular/build:unit-test", "options": { "runner": "karma" } }"#,
        "karma-builder" => r#"{ "builder": "@angular-devkit/build-angular:karma", "options": { "main": "src/test.ts" } }"#,
        "jest" => r#"{ "builder": "@angular-devkit/build-angular:jest" }"#,
        "other-runner" => r#"{ "builder": "@angular/build:unit-test", "options": { "runner": "jest" } }"#,
        _ => "",
    };
    if variant == "no-target" {
        return r#"{ "projects": { "siparis-app": { "root": "", "targets": { "build": { "builder": "@angular/build:application" } } } } }"#.to_string();
    }
    format!(
        r#"{{ "projects": {{ "siparis-app": {{ "root": "", "targets": {{ "test": {test_target} }} }} }} }}"#
    )
}

#[test]
fn angular_discovery_supports_vitest_unit_test_and_rejects_karma_or_other_builders() {
    let ok_cases = ["vitest-default", "vitest-explicit"];
    for variant in ok_cases {
        let discovery = parse_angular_json(&angular_json(variant));
        assert!(discovery.has_angular_json);
        assert_eq!(discovery.projects.len(), 1);
        let project = &discovery.projects[0];
        assert_eq!(project.name, "siparis-app");
        assert!(project.supported, "{variant}");
        assert_eq!(project.runner, Some(TestRunner::Vitest));
        assert!(project.reason.is_none());
        let resolved = resolve_angular_project(&discovery, None).unwrap();
        assert!(resolved.supported);
        assert!(unsupported_project_error(&resolved).is_none());
    }

    let karma_runner = parse_angular_json(&angular_json("karma-runner"));
    assert!(!karma_runner.projects[0].supported);
    assert_eq!(karma_runner.projects[0].runner, Some(TestRunner::Karma));
    assert_eq!(karma_runner.projects[0].reason, Some(REASON_KARMA_UNSUPPORTED));
    let resolved = resolve_angular_project(&karma_runner, None).unwrap();
    let error = unsupported_project_error(&resolved).unwrap();
    assert_eq!(error.kind, TestkitErrorKind::KarmaUnsupported);
    assert_eq!(error.reason_code(), "KARMA_UNSUPPORTED");
    assert!(error.message.contains(".NET/C#") && error.message.contains("Angular/TypeScript"));

    let karma_builder = parse_angular_json(&angular_json("karma-builder"));
    assert_eq!(karma_builder.projects[0].reason, Some(REASON_KARMA_UNSUPPORTED));
    assert_eq!(
        unsupported_project_error(&karma_builder.projects[0]).unwrap().kind,
        TestkitErrorKind::KarmaUnsupported
    );

    for variant in ["jest", "other-runner"] {
        let discovery = parse_angular_json(&angular_json(variant));
        assert_eq!(discovery.projects[0].reason, Some(REASON_UNSUPPORTED_RUNNER), "{variant}");
        let error = unsupported_project_error(&discovery.projects[0]).unwrap();
        assert_eq!(error.kind, TestkitErrorKind::UnsupportedRunner);
        assert_eq!(error.reason_code(), "UNSUPPORTED_RUNNER");
    }

    let no_target = parse_angular_json(&angular_json("no-target"));
    assert_eq!(no_target.projects[0].reason, Some(REASON_NO_TEST_TARGET));
    assert_eq!(no_target.projects[0].runner, None);
    assert_eq!(
        unsupported_project_error(&no_target.projects[0]).unwrap().kind,
        TestkitErrorKind::NoTestTarget
    );

    // No angular.json at all -> NotAngular.
    let empty = temp_dir("angular-empty");
    let discovery = discover_angular(&empty);
    assert!(!discovery.has_angular_json);
    let error = resolve_angular_project(&discovery, None).unwrap_err();
    assert_eq!(error.kind, TestkitErrorKind::NotAngular);
    assert_eq!(error.reason_code(), "NOT_ANGULAR");
    assert!(error.message.contains(".NET/C#") && error.message.contains("Angular/TypeScript"));

    // Invalid JSON is not a usable Angular project.
    let invalid = parse_angular_json("{ not json");
    assert!(!invalid.has_angular_json);
}

#[test]
fn angular_resolution_picks_a_single_supported_project_and_requires_target_when_ambiguous() {
    let ws = temp_dir("angular-multi");
    write_file(
        &ws.join("angular.json"),
        r#"{ "projects": {
            "alpha": { "root": "projects/alpha", "targets": { "test": { "builder": "@angular/build:unit-test" } } },
            "beta": { "root": "projects/beta", "targets": { "test": { "builder": "@angular/build:unit-test", "options": { "runner": "vitest" } } } },
            "legacy": { "root": "projects/legacy", "architect": { "test": { "builder": "@angular-devkit/build-angular:karma" } } }
        } }"#,
    );
    let discovery = discover_angular(&ws);
    assert!(discovery.has_angular_json);
    assert_eq!(discovery.projects.len(), 3);
    // Both alpha and beta are supported -> ambiguous without a target.
    let error = resolve_angular_project(&discovery, None).unwrap_err();
    assert_eq!(error.kind, TestkitErrorKind::TargetRequired);
    assert_eq!(error.targets, vec!["alpha".to_string(), "beta".to_string()]);
    // Explicit target picks the project (including an unsupported one, which then reports its reason).
    assert_eq!(resolve_angular_project(&discovery, Some("beta")).unwrap().name, "beta");
    let legacy = resolve_angular_project(&discovery, Some("legacy")).unwrap();
    assert_eq!(legacy.reason, Some(REASON_KARMA_UNSUPPORTED));
    let missing = resolve_angular_project(&discovery, Some("nope")).unwrap_err();
    assert_eq!(missing.kind, TestkitErrorKind::TargetRequired);
    assert_eq!(missing.targets.len(), 3);

    // One supported + one karma -> the supported one is chosen without a target.
    let ws2 = temp_dir("angular-single-supported");
    write_file(
        &ws2.join("angular.json"),
        r#"{ "projects": {
            "app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } },
            "legacy": { "root": "legacy", "targets": { "test": { "builder": "@angular-devkit/build-angular:karma" } } }
        } }"#,
    );
    let discovery = discover_angular(&ws2);
    assert_eq!(resolve_angular_project(&discovery, None).unwrap().name, "app");
}

// ---------------------------------------------------------------------------
// Vitest JSON mapping (reference rules mirrored by packages/runner)
// ---------------------------------------------------------------------------

fn canned_vitest_report() -> Value {
    json!({
        "numTotalTests": 5,
        "success": false,
        "testResults": [
            {
                "name": "C:/ws/src/app/orders.spec.ts",
                "status": "failed",
                "assertionResults": [
                    { "ancestorTitles": ["OrdersComponent"], "title": "filters by status", "fullName": "OrdersComponent filters by status", "status": "passed", "duration": 12.4, "failureMessages": [] },
                    { "ancestorTitles": ["OrdersComponent"], "title": "shows an error", "fullName": "OrdersComponent shows an error", "status": "failed", "duration": 30, "failureMessages": ["AssertionError: expected 'Hata' to be 'Hata!'\n    at src/app/orders.spec.ts:42:17\n    at file:///C:/ws/node_modules/vitest/dist/chunk.js:1:1"] },
                    { "ancestorTitles": ["OrdersComponent"], "title": "pending case", "fullName": "OrdersComponent pending case", "status": "pending", "duration": null, "failureMessages": [] },
                    { "ancestorTitles": ["OrdersComponent"], "title": "todo case", "fullName": "OrdersComponent todo case", "status": "todo", "duration": null, "failureMessages": [] },
                    { "ancestorTitles": ["OrdersComponent"], "title": "skipped case", "fullName": "OrdersComponent skipped case", "status": "skipped", "duration": 0, "failureMessages": [] }
                ]
            }
        ]
    })
}

#[test]
fn vitest_report_maps_passed_failed_pending_todo_skipped_and_failure_location() {
    let ws = Path::new("C:/ws");
    let results = map_vitest_report(&canned_vitest_report(), Some(ws));
    assert_eq!(results.len(), 5);
    assert_eq!(results[0].outcome, TestOutcome::Passed);
    assert_eq!(results[0].duration_ms, Some(12));
    assert_eq!(results[0].test_key, "src/app/orders.spec.ts > OrdersComponent filters by status");
    assert_eq!(results[0].name, "filters by status");
    assert_eq!(results[0].framework, duyarga_contract::vocab::TestFramework::Angular);

    let failed = &results[1];
    assert_eq!(failed.outcome, TestOutcome::Failed);
    assert_eq!(failed.test_key, "src/app/orders.spec.ts > OrdersComponent shows an error");
    assert!(failed.failure_message.as_deref().unwrap().contains("expected 'Hata' to be 'Hata!'"));
    assert_eq!(failed.location_file.as_deref(), Some("src/app/orders.spec.ts"), "prefers the test file frame");
    assert_eq!(failed.location_line, Some(42));
    assert!(failed.stack_trace.is_some());

    for idx in [2, 3, 4] {
        assert_eq!(results[idx].outcome, TestOutcome::Skipped, "index {idx}");
        assert!(results[idx].failure_message.is_none());
    }
    let totals = RunTotals::from_results(&results);
    assert_eq!((totals.passed, totals.failed, totals.skipped, totals.total), (1, 1, 3, 5));

    // Status mapping is closed: unknown statuses are skipped, never passed.
    assert_eq!(map_vitest_status("passed"), TestOutcome::Passed);
    assert_eq!(map_vitest_status("failed"), TestOutcome::Failed);
    for raw in ["pending", "todo", "skipped", "disabled", "", "weird"] {
        assert_eq!(map_vitest_status(raw), TestOutcome::Skipped, "{raw}");
    }
    // Malformed reports map to no results.
    assert!(map_vitest_report(&json!({}), None).is_empty());
    assert!(map_vitest_report(&json!("nope"), None).is_empty());

    // Location parsing falls back to the first source frame when the test file is not named.
    let loc = parse_vitest_location(
        &["Error: x\n    at foo (/ws/src/app/store.ts:17:3)".to_string()],
        Some("src/app/other.spec.ts"),
        Some(Path::new("/ws")),
    )
    .unwrap();
    assert_eq!(loc, ("src/app/store.ts".to_string(), 17));
    assert!(parse_vitest_location(&["no frames".to_string()], None, None).is_none());
}

#[test]
fn protocol_results_map_into_the_unified_model() {
    let results = map_protocol_results(&json!([
        { "test_key": "src/app/a.spec.ts > A > ok", "test_name": "ok", "full_name": "A ok", "suite": "A", "outcome": "passed", "duration_ms": 4, "failure": null },
        { "test_key": "src/app/a.spec.ts > A > bad", "test_name": "bad", "full_name": "A bad", "suite": "A", "outcome": "failed", "duration_ms": 9,
          "failure": { "message": "expected 1 to be 2", "file": "src\\app\\a.spec.ts", "line": 12, "stack": "at a.spec.ts:12" } },
        { "test_key": "src/app/a.spec.ts > A > skip", "test_name": "skip", "full_name": "A skip", "suite": "A", "outcome": "skipped", "duration_ms": null, "failure": null },
        { "test_key": "src/app/a.spec.ts > A > unknown", "test_name": "unknown", "full_name": "A unknown", "suite": "A", "outcome": "mystery", "duration_ms": 1, "failure": null }
    ]));
    assert_eq!(results.len(), 4);
    assert_eq!(results[0].outcome, TestOutcome::Passed);
    assert_eq!(results[0].test_key, "src/app/a.spec.ts > A > ok");
    assert_eq!(results[1].outcome, TestOutcome::Failed);
    assert_eq!(results[1].failure_message.as_deref(), Some("expected 1 to be 2"));
    assert_eq!(results[1].location_file.as_deref(), Some("src/app/a.spec.ts"));
    assert_eq!(results[1].location_line, Some(12));
    assert_eq!(results[1].stack_trace.as_deref(), Some("at a.spec.ts:12"));
    assert_eq!(results[2].outcome, TestOutcome::Skipped);
    assert_eq!(results[3].outcome, TestOutcome::Skipped, "unknown protocol outcome is never passed");
    let totals = RunTotals::from_results(&results);
    assert_eq!((totals.passed, totals.failed, totals.skipped, totals.total), (1, 1, 2, 4));
    assert!(map_protocol_results(&json!({})).is_empty());
}

// ---------------------------------------------------------------------------
// Sidecar protocol helpers
// ---------------------------------------------------------------------------

#[test]
fn ndjson_jsonrpc_framing_helpers() {
    let line = request_line(2, "runner.runUnit", &json!({ "run_id": "r1", "project": "app" }));
    assert!(line.ends_with('\n'));
    let parsed: Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(parsed["jsonrpc"], "2.0");
    assert_eq!(parsed["id"], 2);
    assert_eq!(parsed["method"], "runner.runUnit");
    assert_eq!(parsed["params"]["run_id"], "r1");

    let note = notification_line("runner.cancel", &json!({ "run_id": "r1" }));
    let parsed: Value = serde_json::from_str(note.trim()).unwrap();
    assert!(parsed.get("id").is_none());
    assert_eq!(parsed["method"], "runner.cancel");

    // Response with result.
    let incoming = parse_line(r#"{"jsonrpc":"2.0","id":2,"result":{"status":"completed","build_ok":true,"totals":{"passed":1,"failed":0,"skipped":0,"total":1},"results":[]}}"#).unwrap();
    match incoming {
        Incoming::Response { id: 2, result: Ok(value) } => {
            assert_eq!(value["status"], "completed");
            assert_eq!(value["build_ok"], true);
        }
        other => panic!("unexpected: {other:?}"),
    }
    // Response with error + data.reason.
    let incoming = parse_line(r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"no karma","data":{"reason":"KARMA_UNSUPPORTED"}}}"#).unwrap();
    match incoming {
        Incoming::Response { id: 2, result: Err(err) } => {
            assert_eq!(err.code, -32000);
            assert_eq!(err.message, "no karma");
            assert_eq!(err.reason.as_deref(), Some("KARMA_UNSUPPORTED"));
        }
        other => panic!("unexpected: {other:?}"),
    }
    // Progress notification.
    let incoming = parse_line(r#"{"jsonrpc":"2.0","method":"runner.progress","params":{"run_id":"r1","passed":3,"failed":1,"skipped":2,"completed":6,"total":10}}"#).unwrap();
    match incoming {
        Incoming::Notification { method, params } => {
            assert_eq!(method, "runner.progress");
            assert_eq!(params["completed"], 6);
            assert_eq!(params["total"], 10);
        }
        other => panic!("unexpected: {other:?}"),
    }
    // Blank lines, log noise and non-JSON-RPC objects are ignored.
    assert!(parse_line("").is_none());
    assert!(parse_line("   ").is_none());
    assert!(parse_line("Angular Live Development Server").is_none());
    assert!(parse_line(r#"{"id":2,"result":{}}"#).is_none());
}

#[test]
fn sidecar_error_reasons_map_to_run_status_and_error_code() {
    let cases = [
        ("NOT_ANGULAR", SidecarStatus::Unsupported, "NOT_ANGULAR"),
        ("UNSUPPORTED_RUNNER", SidecarStatus::Unsupported, "UNSUPPORTED_RUNNER"),
        ("KARMA_UNSUPPORTED", SidecarStatus::Unsupported, "KARMA_UNSUPPORTED"),
        ("NPM_DEPS_MISSING", SidecarStatus::RunnerMissing, "NPM_DEPS_MISSING"),
        ("BROWSER_CRASH", SidecarStatus::Crashed, "BROWSER_CRASH"),
        ("TIMEOUT", SidecarStatus::Failed, "TIMEOUT"),
        ("SOMETHING_ELSE", SidecarStatus::Failed, "SOMETHING_ELSE"),
    ];
    for (reason, status, code) in cases {
        let (got_status, got_code, message) = map_error_reason(Some(reason), "runner said no");
        assert_eq!(got_status, status, "{reason}");
        assert_eq!(got_code, code, "{reason}");
        assert_eq!(message, "runner said no");
    }
    let (status, code, _) = map_error_reason(None, "   ");
    assert_eq!(status, SidecarStatus::Failed);
    assert_eq!(code, "RUNNER_ERROR");
}

#[test]
fn sidecar_run_result_maps_completed_build_failed_and_cancelled() {
    let completed = map_run_result(&json!({
        "status": "completed",
        "build_ok": true,
        "totals": { "passed": 1, "failed": 1, "skipped": 0, "total": 2 },
        "results": [
            { "test_key": "src/a.spec.ts > A > one", "test_name": "one", "full_name": "A one", "suite": "A", "outcome": "passed", "duration_ms": 3, "failure": null },
            { "test_key": "src/a.spec.ts > A > two", "test_name": "two", "full_name": "A two", "suite": "A", "outcome": "failed", "duration_ms": 4,
              "failure": { "message": "expected true to be false", "file": "src/a.spec.ts", "line": 9, "stack": "at src/a.spec.ts:9" } }
        ]
    }));
    assert_eq!(completed.status, SidecarStatus::Completed);
    assert!(completed.build_ok);
    assert_eq!((completed.totals.passed, completed.totals.failed, completed.totals.total), (1, 1, 2));
    assert_eq!(completed.results[1].location_file.as_deref(), Some("src/a.spec.ts"));
    assert_eq!(completed.results[1].location_line, Some(9));
    assert!(completed.error_code.is_none());

    let build_failed = map_run_result(&json!({
        "status": "completed",
        "build_ok": false,
        "totals": { "passed": 0, "failed": 0, "skipped": 0, "total": 0 },
        "results": [],
        "error_message": "error TS2322: Type 'number' is not assignable to type 'string'"
    }));
    assert_eq!(build_failed.status, SidecarStatus::BuildFailed);
    assert_eq!(build_failed.error_code.as_deref(), Some("BUILD_FAILED"));
    assert!(build_failed.error_message.as_deref().unwrap().contains("TS2322"));
    assert_eq!(build_failed.totals.total, 0);

    let cancelled = map_run_result(&json!({
        "status": "cancelled",
        "build_ok": true,
        "totals": { "passed": 0, "failed": 0, "skipped": 0, "total": 0 },
        "results": []
    }));
    assert_eq!(cancelled.status, SidecarStatus::Cancelled);
    assert!(cancelled.error_code.is_none());

    let unexpected = map_run_result(&json!({ "status": "exploded", "build_ok": true, "results": [] }));
    assert_eq!(unexpected.status, SidecarStatus::Failed);
    assert_eq!(unexpected.error_code.as_deref(), Some("RUNNER_ERROR"));
}

#[test]
fn runner_path_resolution_prefers_env_then_dev_layout_then_packaged() {
    let exe_dir = temp_dir("runner-exe");
    let override_path = temp_dir("runner-override").join("runner.js");
    write_file(&override_path, "// runner");
    // 1) DUYARGA_RUNNER_PATH wins.
    let resolved = resolve_runner_path(&exe_dir, Some(&override_path)).unwrap();
    assert_eq!(resolved, override_path);
    // A set-but-missing override is an explicit error (no silent fallback).
    let missing = resolve_runner_path(&exe_dir, Some(&exe_dir.join("missing.js"))).unwrap_err();
    assert_eq!(missing.kind, TestkitErrorKind::RunnerMissing);
    assert_eq!(missing.reason_code(), "RUNNER_MISSING");
    // 2) Nothing present anywhere -> RunnerMissing.
    let none = resolve_runner_path(&exe_dir, None).unwrap_err();
    assert_eq!(none.kind, TestkitErrorKind::RunnerMissing);
    // 3) Packaged layout: <exe_dir>/runner/runner.js.
    let packaged = exe_dir.join("runner").join("runner.js");
    write_file(&packaged, "// packaged");
    let resolved_packaged = resolve_runner_path(&exe_dir, None).unwrap();
    assert_eq!(
        resolved_packaged,
        node_loadable(packaged.canonicalize().unwrap()),
        "resolved path is the canonical path without a Windows verbatim prefix"
    );
    assert!(resolved_packaged.is_absolute());
    assert!(resolved_packaged.is_file());
    assert_eq!(
        resolved_packaged.file_name().and_then(|n| n.to_str()),
        Some("runner.js")
    );
    if cfg!(windows) {
        assert!(
            !resolved_packaged.to_string_lossy().starts_with(r"\\?\"),
            "Node 22 cannot load a verbatim path: {}",
            resolved_packaged.display()
        );
    }
    // 4) Development layout: <exe_dir>/../../packages/runner/runner.js wins over packaged.
    let dev_root = temp_dir("runner-dev");
    let dev_exe = dev_root.join("target").join("debug");
    std::fs::create_dir_all(&dev_exe).unwrap();
    let dev_runner = dev_root.join("packages").join("runner").join("runner.js");
    write_file(&dev_runner, "// dev");
    let resolved_dev = resolve_runner_path(&dev_exe, None).unwrap();
    assert_eq!(resolved_dev, node_loadable(dev_runner.canonicalize().unwrap()));
    assert!(resolved_dev.is_absolute());
    assert!(resolved_dev.is_file());
    assert_eq!(resolved_dev.file_name().and_then(|n| n.to_str()), Some("runner.js"));
    if cfg!(windows) {
        assert!(
            !resolved_dev.to_string_lossy().starts_with(r"\\?\"),
            "Node 22 cannot load a verbatim path: {}",
            resolved_dev.display()
        );
    }
}

#[test]
fn runner_path_resolution_finds_the_macos_app_bundle_resources_candidate() {
    let bundle = temp_dir("runner-macos");
    let exe_dir = bundle.join("Contents").join("MacOS");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let resource_runner = bundle
        .join("Contents")
        .join("Resources")
        .join("runner")
        .join("runner.js");
    write_file(&resource_runner, "// macos resource");
    let unused_lib = temp_dir("runner-macos-lib");

    let resolved = resolve_runner_path_in(&exe_dir, None, &unused_lib).unwrap();
    assert_eq!(resolved, node_loadable(resource_runner.canonicalize().unwrap()));
    assert!(resolved.is_file());
    assert!(resolved.ends_with("Resources/runner/runner.js") || resolved.ends_with(r"Resources\runner\runner.js"));
    if cfg!(windows) {
        assert!(
            !resolved.to_string_lossy().starts_with(r"\\?\"),
            "verbatim prefix must be stripped: {}",
            resolved.display()
        );
    }
}

#[test]
fn runner_path_resolution_finds_the_linux_resource_dir_and_usr_bin_sibling_candidates() {
    // Candidate 5: absolute Linux FHS resource dir `<lib_root>/Duyarga/runner/runner.js`.
    let root = temp_dir("runner-linux-lib");
    let exe_dir = root.join("opt").join("duyarga").join("bin");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let lib_root = root.join("usr").join("lib");
    let resource_runner = lib_root.join("Duyarga").join("runner").join("runner.js");
    write_file(&resource_runner, "// linux lib");
    let resolved = resolve_runner_path_in(&exe_dir, None, &lib_root).unwrap();
    assert_eq!(resolved, node_loadable(resource_runner.canonicalize().unwrap()));
    assert!(resolved.is_file());

    // Candidate 6: `<exe_dir>/../lib/Duyarga/runner/runner.js` (exe in .../usr/bin).
    // The absolute lib root points elsewhere here, so only the sibling candidate can match.
    let root = temp_dir("runner-linux-sibling");
    let exe_dir = root.join("usr").join("bin");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let sibling_runner = root.join("usr").join("lib").join("Duyarga").join("runner").join("runner.js");
    write_file(&sibling_runner, "// usr bin sibling");
    let unrelated_lib_root = temp_dir("runner-linux-empty-lib");
    let resolved = resolve_runner_path_in(&exe_dir, None, &unrelated_lib_root).unwrap();
    assert_eq!(resolved, node_loadable(sibling_runner.canonicalize().unwrap()));
    assert!(resolved.is_file());
}

#[test]
fn runner_path_resolution_keeps_env_and_packaged_precedence_over_the_resource_candidates() {
    let bundle = temp_dir("runner-precedence");
    let exe_dir = bundle.join("Contents").join("MacOS");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let resource_runner = bundle.join("Contents").join("Resources").join("runner").join("runner.js");
    write_file(&resource_runner, "// resource");
    let packaged_runner = exe_dir.join("runner").join("runner.js");
    write_file(&packaged_runner, "// packaged");
    let lib_root = temp_dir("runner-precedence-lib");
    let lib_runner = lib_root.join("Duyarga").join("runner").join("runner.js");
    write_file(&lib_runner, "// linux lib");

    // Packaged next-to-exe (3) wins over the macOS resource (4) and the Linux dir (5).
    let resolved = resolve_runner_path_in(&exe_dir, None, &lib_root).unwrap();
    assert_eq!(resolved, node_loadable(packaged_runner.canonicalize().unwrap()));

    // DUYARGA_RUNNER_PATH still wins over every candidate.
    let override_path = temp_dir("runner-precedence-env").join("runner.js");
    write_file(&override_path, "// env override");
    let resolved = resolve_runner_path_in(&exe_dir, Some(&override_path), &lib_root).unwrap();
    assert_eq!(resolved, override_path);

    // The production wrapper uses `/usr/lib`; a temp lib root is never consulted.
    let plain = temp_dir("runner-precedence-plain");
    std::fs::create_dir_all(plain.join("bin")).unwrap();
    let none = resolve_runner_path_in(&plain.join("bin"), None, &temp_dir("runner-precedence-nolib"))
        .unwrap_err();
    assert_eq!(none.kind, TestkitErrorKind::RunnerMissing);
}

/// Expected form of a canonicalised path on the current platform: Windows
/// `canonicalize()` returns `\\?\...`, which is stripped before `node` sees it.
fn node_loadable(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(strip_verbatim_path(&path.to_string_lossy()))
    } else {
        path
    }
}

#[test]
fn verbatim_windows_prefix_is_stripped_from_runner_paths() {
    // Drive-letter verbatim path -> plain drive path.
    assert_eq!(
        strip_verbatim_path(r"\\?\D:\a\b\runner.js"),
        r"D:\a\b\runner.js"
    );
    // UNC verbatim path -> plain UNC path.
    assert_eq!(
        strip_verbatim_path(r"\\?\UNC\srv\share\runner.js"),
        r"\\srv\share\runner.js"
    );
    // Already-normal Windows paths are unchanged.
    assert_eq!(strip_verbatim_path(r"D:\a\b"), r"D:\a\b");
    // POSIX-like paths are unchanged (and non-Windows never gets a verbatim prefix).
    assert_eq!(strip_verbatim_path("/a/b"), "/a/b");
    assert_eq!(strip_verbatim_path("relative/runner.js"), "relative/runner.js");
    // Degenerate prefixes with nothing after them stay untouched.
    assert_eq!(strip_verbatim_path(r"\\?\"), r"\\?\");
    assert_eq!(strip_verbatim_path(r"\\?\UNC\"), r"\\?\UNC\");
    // A double-verbatim-looking string is stripped once only.
    assert_eq!(strip_verbatim_path(r"\\?\D:\a"), r"D:\a");
}

#[test]
fn env_override_path_is_returned_node_loadable() {
    let exe_dir = temp_dir("runner-override-exe");
    let override_path = temp_dir("runner-override-env").join("runner.js");
    write_file(&override_path, "// override");
    let resolved = resolve_runner_path(&exe_dir, Some(&override_path)).unwrap();
    assert_eq!(resolved, override_path);
    assert_eq!(resolved.file_name().and_then(|n| n.to_str()), Some("runner.js"));

    if cfg!(windows) {
        // An override written as a verbatim path is normalised too, so the
        // automatic and override branches behave the same for `node`.
        let verbatim = PathBuf::from(format!(r"\\?\{}", override_path.display()));
        let resolved = resolve_runner_path(&exe_dir, Some(&verbatim)).unwrap();
        assert!(
            !resolved.to_string_lossy().starts_with(r"\\?\"),
            "verbatim override must be stripped: {}",
            resolved.display()
        );
        assert!(resolved.is_file());
        assert!(resolved.ends_with("runner.js"));
    }
}

// ---------------------------------------------------------------------------
// Unified model helpers
// ---------------------------------------------------------------------------

#[test]
fn unified_model_helpers_keep_totals_honest() {
    // Totals: skipped is separate and never added to passed.
    let results = vec![
        TestResultData {
            test_key: "k1".into(),
            name: "k1".into(),
            framework: duyarga_contract::vocab::TestFramework::Dotnet,
            outcome: TestOutcome::Passed,
            duration_ms: None,
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps: None,
            screenshot_path: None,
            output_excerpt: None,
        },
        TestResultData {
            test_key: "k2".into(),
            name: "k2".into(),
            framework: duyarga_contract::vocab::TestFramework::Dotnet,
            outcome: TestOutcome::Skipped,
            duration_ms: None,
            failure_message: None,
            location_file: None,
            location_line: None,
            stack_trace: None,
            remaining_steps: None,
            screenshot_path: None,
            output_excerpt: None,
        },
    ];
    let totals = RunTotals::from_results(&results);
    assert_eq!(totals.as_tuple(), (1, 0, 1, 2));

    // Duplicate test keys are disambiguated, not dropped.
    let mut dupes = results.clone();
    dupes.push(results[0].clone());
    dupes.push(results[0].clone());
    disambiguate_keys(&mut dupes);
    let keys: Vec<&str> = dupes.iter().map(|r| r.test_key.as_str()).collect();
    assert_eq!(keys, vec!["k1", "k2", "k1 [2]", "k1 [3]"]);
    assert_eq!(RunTotals::from_results(&dupes).total, 4);

    assert_eq!(truncate_chars("abcdef", 4), "abc…");
    assert_eq!(truncate_chars("abc", 4), "abc");
    assert_eq!(normalize_path(r".\src\app\a.spec.ts", Some(Path::new("C:\\ws"))), "src/app/a.spec.ts");
    assert_eq!(normalize_path(r"C:\ws\src\a.ts", Some(Path::new("C:\\ws"))), "src/a.ts");
    // A cancelled token is observable.
    let cancel = CancelToken::new();
    assert!(!cancel.is_cancelled());
    cancel.cancel();
    assert!(cancel.is_cancelled());
    // Progress events carry all six documented fields.
    let event = RunnerEvent::Progress { run_id: "r1".into(), passed: 1, failed: 2, skipped: 3, completed: 6, total: 9 };
    match event {
        RunnerEvent::Progress { completed, total, .. } => assert_eq!((completed, total), (6, 9)),
    }
    assert_eq!(SIDECAR_PROTOCOL, 1);
}

// ---------------------------------------------------------------------------
// #17 Angular e2e (Playwright): sidecar hello/discovery/error/result mapping
// ---------------------------------------------------------------------------

#[test]
fn e2e_sidecar_hello_discovery_and_error_reasons_map_to_the_protocol() {
    // runner.hello: Playwright fields are null/[] when not resolvable.
    let absent = parse_hello(&json!({
        "protocol": 1,
        "runner_version": "0.1.0",
        "playwright_version": null,
        "node_version": "v22.0.0",
        "browsers": []
    }));
    assert_eq!(
        absent,
        SidecarHello {
            protocol: 1,
            runner_version: "0.1.0".into(),
            playwright_version: None,
            node_version: "v22.0.0".into(),
            browsers: vec![],
        }
    );
    let present = parse_hello(&json!({
        "protocol": 1,
        "runner_version": "0.1.0",
        "playwright_version": "1.55.0",
        "node_version": "v22.0.0",
        "browsers": ["chromium"]
    }));
    assert_eq!(present.playwright_version.as_deref(), Some("1.55.0"));
    assert_eq!(present.browsers, vec!["chromium".to_string()]);

    // runner.discoverE2e result shapes.
    let supported = parse_e2e_discovery(&json!({ "supported": true, "config_path": "playwright.config.ts" }));
    assert!(supported.supported);
    assert_eq!(supported.config_path.as_deref(), Some("playwright.config.ts"));
    assert_eq!(supported.reason, None);
    let unsupported = parse_e2e_discovery(&json!({ "supported": false, "reason": "NO_PLAYWRIGHT" }));
    assert!(!unsupported.supported);
    assert_eq!(unsupported.config_path, None);
    assert_eq!(unsupported.reason.as_deref(), Some("NO_PLAYWRIGHT"));

    // Error reasons -> test_runs.status + error_code.
    let cases = [
        ("NO_PLAYWRIGHT", SidecarStatus::RunnerMissing, "PLAYWRIGHT_UNAVAILABLE"),
        ("NO_E2E_CONFIG", SidecarStatus::Unsupported, "NO_E2E_CONFIG"),
        ("NO_E2E_TESTS", SidecarStatus::Failed, "NO_E2E_TESTS"),
        ("BROWSER_MISSING", SidecarStatus::RunnerMissing, "BROWSER_MISSING"),
        ("BROWSER_CRASH", SidecarStatus::Crashed, "BROWSER_CRASH"),
        ("NPM_DEPS_MISSING", SidecarStatus::RunnerMissing, "NPM_DEPS_MISSING"),
        ("E2E_RUN_FAILED", SidecarStatus::Failed, "E2E_RUN_FAILED"),
        ("TIMEOUT", SidecarStatus::Failed, "TIMEOUT"),
        ("UNSUPPORTED_RUNNER", SidecarStatus::Unsupported, "UNSUPPORTED_RUNNER"),
    ];
    for (reason, status, code) in cases {
        let (got_status, got_code, message) = map_error_reason(Some(reason), "runner said no");
        assert_eq!((got_status, got_code.as_str()), (status, code), "{reason}");
        assert_eq!(message, "runner said no");
    }
}

#[test]
fn e2e_protocol_results_map_failure_steps_screenshot_output_and_framework() {
    let long_excerpt = format!("HEAD{}tail", "x".repeat(2500));
    let result = json!({
        "status": "completed",
        "build_ok": true,
        "results": [
            {
                "test_key": "e2e/orders.spec.ts > Sipariş listesi",
                "test_name": "Sipariş listesi",
                "full_name": "Sipariş listesi",
                "suite": "",
                "outcome": "passed",
                "duration_ms": 120,
                "failure": null
            },
            {
                "test_key": "e2e/orders.spec.ts > Sipariş detayı",
                "test_name": "Sipariş detayı",
                "full_name": "Sipariş detayı",
                "suite": "",
                "outcome": "failed",
                "duration_ms": 250,
                "failure": {
                    "message": "expect(locator).toBeVisible() failed\nKanıt: ilk denemede kaldı (son denemede geçti; flaky).",
                    "file": "e2e/orders.spec.ts",
                    "line": 14,
                    "stack": "Error: expect(locator).toBeVisible() failed\n    at e2e/orders.spec.ts:14:9",
                    "remaining_steps": ["formu doldur", "gönder"]
                },
                "remaining_steps": ["formu doldur", "gönder"],
                "screenshot_path": "shots/0123456789abcdef.png",
                "output_excerpt": long_excerpt
            },
            {
                "test_key": "e2e/checkout.spec.ts > Satır atlama",
                "test_name": "Satır atlama",
                "full_name": "Satır atlama",
                "suite": "",
                "outcome": "skipped",
                "duration_ms": null,
                "failure": null
            }
        ]
    });
    let outcome = map_e2e_result(&result);
    assert_eq!(outcome.status, SidecarStatus::Completed);
    assert!(outcome.build_ok);
    assert_eq!(outcome.error_code, None);
    assert_eq!(outcome.totals.as_tuple(), (1, 1, 1, 3));
    assert_eq!(outcome.results.len(), 3);
    for item in &outcome.results {
        assert_eq!(item.framework, TestFramework::AngularE2e, "e2e results carry angular_e2e");
    }

    let passed = &outcome.results[0];
    assert_eq!(passed.outcome, TestOutcome::Passed);
    assert_eq!(passed.test_key, "e2e/orders.spec.ts > Sipariş listesi");
    assert_eq!(passed.duration_ms, Some(120));
    assert_eq!(passed.failure_message, None);
    assert_eq!(passed.remaining_steps, None);
    assert_eq!(passed.screenshot_path, None);
    assert_eq!(passed.output_excerpt, None);

    let failed = &outcome.results[1];
    assert_eq!(failed.outcome, TestOutcome::Failed);
    assert!(failed.failure_message.as_deref().unwrap().contains("Kanıt: ilk denemede kaldı"));
    assert_eq!(failed.location_file.as_deref(), Some("e2e/orders.spec.ts"));
    assert_eq!(failed.location_line, Some(14));
    assert!(failed.stack_trace.as_deref().unwrap().contains("orders.spec.ts:14:9"));
    assert_eq!(
        failed.remaining_steps,
        Some(vec!["formu doldur".to_string(), "gönder".to_string()])
    );
    assert_eq!(failed.screenshot_path.as_deref(), Some("shots/0123456789abcdef.png"));
    let excerpt = failed.output_excerpt.as_deref().unwrap();
    assert_eq!(excerpt.chars().count(), duyarga_testkit::model::MAX_OUTPUT_CHARS);
    assert!(excerpt.ends_with('…'));
    assert!(excerpt.starts_with("HEAD"));

    let skipped = &outcome.results[2];
    assert_eq!(skipped.outcome, TestOutcome::Skipped);
    assert_eq!(skipped.duration_ms, None);
    assert_eq!(skipped.failure_message, None);

    // Unit mapping stays `angular`, and item-level remaining_steps is still accepted.
    let unit = map_protocol_results(&json!([{
        "test_key": "src/a.spec.ts > A shows one",
        "test_name": "shows one",
        "full_name": "A shows one",
        "suite": "A",
        "outcome": "failed",
        "duration_ms": 5,
        "failure": { "message": "boom", "file": "src/a.spec.ts", "line": 3, "stack": "stack" },
        "remaining_steps": ["legacy step"]
    }]));
    assert_eq!(unit[0].framework, TestFramework::Angular);
    assert_eq!(unit[0].remaining_steps, Some(vec!["legacy step".to_string()]));
    let explicit_e2e = map_protocol_results_for(
        &json!([{ "test_key": "e2e/x.spec.ts > X", "outcome": "passed" }]),
        TestFramework::AngularE2e,
    );
    assert_eq!(explicit_e2e[0].framework, TestFramework::AngularE2e);
}
