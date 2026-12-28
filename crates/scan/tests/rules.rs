//! Seam (d): rule engine + secret scanning + predicate vocabulary on fixtures
//! and inline sources. Every implemented rule has a positive case and a clean
//! negative case.

use duyarga_contract::finding::FixGuidance;
use duyarga_contract::vocab::{Confidence, Severity};
use duyarga_knowledge::rulepack::{validate_rulepack, Predicate, QuerySpec, Rule, RuleClass, RulePack};
use duyarga_knowledge::seed::parse_seed_rulepacks;
use duyarga_scan::rules::secrets::{is_placeholder, mask_secret, shannon_entropy};
use duyarga_scan::rules::{RuleEngine, RuleHit, SecretHit};
use duyarga_scan::walk::FileLang;
use std::fs;
use std::path::Path;

fn engine() -> RuleEngine {
    let packs = parse_seed_rulepacks().expect("seed packs validate");
    let engine = RuleEngine::compile(&packs);
    assert!(
        engine.skipped_rules.is_empty(),
        "all seed rules must compile: {:?}",
        engine.skipped_rules
    );
    engine
}

fn rule_ids(hits: &[RuleHit<'_>]) -> Vec<String> {
    let mut ids: Vec<String> = hits.iter().map(|h| h.rule.rule.id.clone()).collect();
    ids.sort();
    ids
}

fn secret_ids(hits: &[SecretHit<'_>]) -> Vec<String> {
    let mut ids: Vec<String> = hits.iter().map(|h| h.rule.rule.id.clone()).collect();
    ids.sort();
    ids
}

// ---------------------------------------------------------------------------
// .NET rules
// ---------------------------------------------------------------------------

#[test]
fn net001_unsafe_deserialization_positive_and_negative() {
    let e = engine();
    let positive = r#"
using System.IO;
using System.Runtime.Serialization.Formatters.Binary;
class A {
    object Load(Stream s) {
        var bf = new BinaryFormatter();
        return bf.Deserialize(s);
    }
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "A.cs", positive);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-001"]);
    let hit = &hits[0];
    assert_eq!(hit.rule.rule.cwe, "CWE-502");
    assert_eq!(hit.rule.rule.severity, Severity::Critical);
    assert_eq!(hit.start_line, 6, "line of `new BinaryFormatter()`");
    assert!(hit.matched_text.contains("new BinaryFormatter()"));

    let ndcs = "class B { object Load() { return new NetDataContractSerializer(); } }";
    assert_eq!(rule_ids(&e.scan_code(&FileLang::CSharp, "B.cs", ndcs)), vec!["DUY-NET-001"]);

    let type_name = r#"
class C {
    void M() {
        var settings = new JsonSerializerSettings { TypeNameHandling = TypeNameHandling.All };
    }
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "C.cs", type_name);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-001"], "nested matches of one rule collapse to one finding");
    assert_eq!(hits[0].matched_text, "TypeNameHandling = TypeNameHandling.All");
    assert_eq!(hits[0].start_line, 4);

    let negative = r#"
using System.Text.Json;
class Safe {
    Order? Load(string json) => JsonSerializer.Deserialize<Order>(json);
}"#;
    assert!(e.scan_code(&FileLang::CSharp, "Safe.cs", negative).is_empty());
}

#[test]
fn net002_overposting_positive_and_negative() {
    let e = engine();
    let bind = r#"
public class OrderController : Controller {
    [Bind(Include = "Id,Total,IsAdmin")]
    public IActionResult Edit(Order order) => View(order);

    public IActionResult Patch(Order order) {
        TryUpdateModel(order);
        return Ok();
    }
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "OrderController.cs", bind);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-002", "DUY-NET-002"]);
    assert!(hits.iter().all(|h| h.rule.rule.cwe == "CWE-915"));
    assert!(hits.iter().all(|h| h.rule.rule.category == "overposting"));

    let negative = r#"
public class OrderController : Controller {
    [HttpPost]
    [ValidateAntiForgeryToken]
    public IActionResult Update(int id, [FromBody] OrderUpdateDto dto) {
        if (!ModelState.IsValid) return BadRequest(ModelState);
        return Ok();
    }
}"#;
    // The DTO-bound action is not an overposting hit (the POST has its antiforgery token).
    assert!(e.scan_code(&FileLang::CSharp, "OrderController.cs", negative).is_empty());
}

#[test]
fn net003_razor_html_raw_positive_and_negative() {
    let e = engine();
    // Razor view (.cshtml) — raw-file rule
    let razor = "<div class=\"bio\">@Html.Raw(Model.Icerik)</div>\n";
    let hits = e.scan_code(&FileLang::Razor, "Views/Bio.cshtml", razor);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-003"]);
    assert_eq!(hits[0].start_line, 1);
    assert_eq!(hits[0].rule.rule.cwe, "CWE-79");

    // Controller (.cs) — same rule applies to C# source
    let cs = "class H { void M(string bio) { ViewData[\"Bio\"] = Html.Raw(bio); } }";
    assert_eq!(rule_ids(&e.scan_code(&FileLang::CSharp, "H.cs", cs)), vec!["DUY-NET-003"]);

    let negative_razor = "<div class=\"bio\">@Model.Icerik</div>\n<p>@Html.Encode(Model.Bio)</p>\n";
    assert!(e.scan_code(&FileLang::Razor, "Views/Bio.cshtml", negative_razor).is_empty());
    let negative_cs = "class H { string M(string bio) => Html.Encode(bio); }";
    assert!(e.scan_code(&FileLang::CSharp, "H.cs", negative_cs).is_empty());
}

#[test]
fn net006_sql_string_concatenation_positive_and_negative() {
    let e = engine();
    let positive = r#"
class Repo {
    void Load(AppDbContext db, int customerId, string table) {
        var a = db.Orders.FromSqlRaw($"SELECT * FROM Orders WHERE CustomerId = {customerId}").ToList();
        var b = db.Database.ExecuteSqlRaw("DELETE FROM Orders WHERE Id = " + customerId);
    }
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "Repo.cs", positive);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-006", "DUY-NET-006"]);
    assert!(hits.iter().all(|h| h.rule.rule.cwe == "CWE-89"));
    assert_eq!(hits[0].start_line, 4);
    assert_eq!(hits[1].start_line, 5);

    let negative = r#"
class Repo {
    void Load(AppDbContext db, int id) {
        var a = db.Orders.FromSqlRaw("SELECT * FROM Orders WHERE Id = {0}", id).ToList();
        var b = db.Orders.FromSqlInterpolated($"SELECT * FROM Orders WHERE Id = {id}").ToList();
    }
}"#;
    assert!(e.scan_code(&FileLang::CSharp, "Repo.cs", negative).is_empty());
}

// ---------------------------------------------------------------------------
// Angular / TypeScript rules
// ---------------------------------------------------------------------------

#[test]
fn ng001_dom_xss_positive_and_negative() {
    let e = engine();
    let positive = r#"
export class P {
  render(html: string) {
    const trusted = this.sanitizer.bypassSecurityTrustHtml(html);
    this.el.nativeElement.innerHTML = html;
    document.write(html);
    return trusted;
  }
}"#;
    let hits = e.scan_code(&FileLang::TypeScript, "p.component.ts", positive);
    assert_eq!(rule_ids(&hits), vec!["DUY-NG-001", "DUY-NG-001", "DUY-NG-001"]);
    let lines: Vec<u32> = hits.iter().map(|h| h.start_line).collect();
    assert_eq!(lines, vec![4, 5, 6]);
    assert!(hits.iter().all(|h| h.rule.rule.cwe == "CWE-79"));

    // two sibling sinks on the same line stay two findings
    let same_line = "function f(a: string) { el.innerHTML = a; document.write(a); }";
    assert_eq!(rule_ids(&e.scan_code(&FileLang::TypeScript, "same.ts", same_line)).len(), 2);

    let negative = r#"
export class Safe {
  render(value: string) {
    this.el.nativeElement.textContent = value;
    this.stream.write(value);
    const clean = this.sanitizer.sanitize(SecurityContext.HTML, value);
    return clean;
  }
}"#;
    assert!(e.scan_code(&FileLang::TypeScript, "safe.component.ts", negative).is_empty());
}

#[test]
fn ng002_prototype_pollution_positive_and_negative() {
    let e = engine();
    let positive = r#"
export function merge(userInput: any, target: any) {
  const a = Object.assign({}, userInput);
  $.extend(true, target, userInput);
  const b = _.merge(target, userInput);
  return [a, b];
}"#;
    let hits = e.scan_code(&FileLang::TypeScript, "merge.ts", positive);
    assert_eq!(rule_ids(&hits), vec!["DUY-NG-002", "DUY-NG-002", "DUY-NG-002"]);
    assert!(hits.iter().all(|h| h.rule.rule.cwe == "CWE-1321"));
    assert!(hits.iter().all(|h| h.rule.rule.confidence == Confidence::Medium));

    let negative = r#"
export function copy(userInput: any) {
  const literal = Object.assign({}, { id: 1 });
  const spread = { ...userInput };
  return [literal, spread];
}"#;
    assert!(e.scan_code(&FileLang::TypeScript, "copy.ts", negative).is_empty());
}

#[test]
fn ng004_eval_and_new_function_positive_and_negative() {
    let e = engine();
    let positive = r#"
export function run(code: string) {
  const a = eval(code);
  const b = new Function("return 1");
  return [a, b];
}"#;
    let hits = e.scan_code(&FileLang::TypeScript, "run.ts", positive);
    assert_eq!(rule_ids(&hits), vec!["DUY-NG-004", "DUY-NG-004"]);
    assert!(hits.iter().all(|h| h.rule.rule.cwe == "CWE-95"));
    assert_eq!(hits[0].start_line, 3);
    assert_eq!(hits[1].start_line, 4);

    let negative = r#"
export function safe(text: string) {
  const evaluate = (s: string) => JSON.parse(s);
  const data = evaluate(text);
  return data;
}"#;
    assert!(e.scan_code(&FileLang::TypeScript, "safe.ts", negative).is_empty());
}

// ---------------------------------------------------------------------------
// closed predicate vocabulary
// ---------------------------------------------------------------------------

fn custom_rule(id: &str, query: &str, predicates: Vec<Predicate>) -> Rule {
    Rule {
        id: id.into(),
        title: "t".into(),
        cwe: "CWE-89".into(),
        cwe_title: None,
        severity: Severity::High,
        category: "test".into(),
        confidence: Confidence::High,
        class: RuleClass::Code,
        query: Some(QuerySpec::One(query.into())),
        predicates,
        pattern: None,
        capture_group: 1,
        min_entropy: None,
        message: "m".into(),
        why: None,
        fix_guidance: FixGuidance {
            summary: "s".into(),
            steps: vec!["step".into()],
            safe_example: None,
        },
        references: vec![],
        tags: vec![],
    }
}

fn pred(on: Option<&str>, kind: &str, pattern: Option<&str>, node_type: Option<&str>, value: Option<i64>) -> Predicate {
    Predicate {
        on: on.map(String::from),
        kind: kind.into(),
        pattern: pattern.map(String::from),
        node_type: node_type.map(String::from),
        value,
    }
}

#[test]
fn predicate_vocabulary_argument_count_ancestor_not_within_and_path_filters() {
    let packs = vec![RulePack {
        schema: "duyarga.rulepack/v1".into(),
        pack_id: "dotnet_csharp".into(),
        version: "2026.12.1".into(),
        language: "csharp".into(),
        engine_min_version: "1.0.0".into(),
        released_at: "2026-12-21".into(),
        rules: vec![
            custom_rule(
                "DUY-NET-900",
                "(invocation_expression function: (identifier) @fn arguments: (argument_list) @args) @node",
                vec![
                    pred(Some("@fn"), "text_matches", Some("^Bar$"), None, None),
                    pred(Some("@args"), "argument_count_min", None, None, Some(2)),
                    pred(Some("@node"), "ancestor_type", None, Some("class_declaration"), None),
                    pred(Some("@node"), "not_within", Some("Suppress"), Some("method_declaration"), None),
                    pred(Some("@node"), "ancestor_type", Some("NeverMatchesXYZ"), Some("method_declaration"), None),
                ],
            ),
            custom_rule(
                "DUY-NET-901",
                "(invocation_expression function: (identifier) @fn) @node",
                vec![
                    pred(Some("@fn"), "not_text_matches", Some("^Skip"), None, None),
                    pred(Some("@fn"), "const_prefix_matches", Some("^Log"), None, None),
                ],
            ),
        ],
    }];
    // sanity: the custom pack validates
    validate_rulepack(&packs[0]).unwrap();
    let e = RuleEngine::compile(&packs);
    assert!(e.skipped_rules.is_empty(), "{:?}", e.skipped_rules);

    let source = r#"
class Foo {
    void Run() { Bar(1, 2); LogInfo("x"); SkipLog("hidden"); Other(); }
    void RunOne() { Bar(1); }
    void RunSuppressed() { Bar(1, 2); }
    void RunWrongAncestor() { Bar(1, 2); }
}
"#;
    // file path predicate test: a rule with a file_path_matches predicate only applies to matching paths
    let hits = e.scan_code(&FileLang::CSharp, "Foo.cs", source);
    // DUY-NET-900: ancestor_type pattern NeverMatchesXYZ in method_declaration is never present -> filtered
    assert!(hits.iter().all(|h| h.rule.rule.id != "DUY-NET-900"));
    // DUY-NET-901: only LogInfo matches both not_text_matches(Skip) and const_prefix(Log)
    let ids = rule_ids(&hits);
    assert_eq!(ids, vec!["DUY-NET-901"]);
    assert_eq!(hits[0].rule.rule.id, "DUY-NET-901");

    // argument_count / ancestor without the impossible "Other" predicate: build a second engine
    let packs = vec![RulePack {
        schema: "duyarga.rulepack/v1".into(),
        pack_id: "dotnet_csharp".into(),
        version: "2026.12.1".into(),
        language: "csharp".into(),
        engine_min_version: "1.0.0".into(),
        released_at: "2026-12-21".into(),
        rules: vec![
            custom_rule(
                "DUY-NET-902",
                "(invocation_expression function: (identifier) @fn arguments: (argument_list) @args) @node",
                vec![
                    pred(Some("@fn"), "text_matches", Some("^Bar$"), None, None),
                    pred(Some("@args"), "argument_count_min", None, None, Some(2)),
                    pred(Some("@args"), "argument_count_max", None, None, Some(3)),
                    pred(Some("@node"), "ancestor_type", None, Some("class_declaration"), None),
                    pred(Some("@node"), "not_within", Some("Suppress"), Some("method_declaration"), None),
                ],
            ),
            custom_rule(
                "DUY-NET-903",
                "(invocation_expression function: (identifier) @fn) @node",
                vec![
                    pred(Some("@fn"), "text_matches", Some("^Bar$"), None, None),
                    pred(None, "file_path_matches", Some("\\.razor\\.cs$"), None, None),
                ],
            ),
        ],
    }];
    let e = RuleEngine::compile(&packs);
    let hits = e.scan_code(&FileLang::CSharp, "Foo.cs", source);
    // Run(): 2 args, inside class Foo, method without "Suppress" -> hit
    // RunOne(): 1 arg -> filtered by argument_count_min
    // RunSuppressed(): not_within "Suppress" in ancestor method_declaration -> filtered
    // RunWrongAncestor(): also 2 args -> hit
    let hits_902: Vec<&RuleHit<'_>> = hits.iter().filter(|h| h.rule.rule.id == "DUY-NET-902").collect();
    let lines: Vec<u32> = hits_902.iter().map(|h| h.start_line).collect();
    assert_eq!(lines, vec![3, 6]);
    assert!(hits.iter().all(|h| h.rule.rule.id != "DUY-NET-903"), "path predicate must filter .cs");
    // and with a matching path the file_path_matches rule fires
    let hits_razor = e.scan_code(&FileLang::CSharp, "Views/Home.razor.cs", source);
    assert!(hits_razor.iter().any(|h| h.rule.rule.id == "DUY-NET-903"));
}

// ---------------------------------------------------------------------------
// secrets
// ---------------------------------------------------------------------------

#[test]
fn masking_follows_the_4_plus_8_plus_4_rule() {
    assert_eq!(mask_secret("AKIAZ7Q2M4X9T8K3L5P6"), "AKIA••••••••L5P6");
    assert_eq!(mask_secret("Sup3rS3cret!Pass"), "Sup3••••••••Pass");
    assert_eq!(mask_secret("abcdefgh"), "••••••••", "short secrets are fully masked");
    // 4 + 8 + 4 on a value shorter than 16 characters would reveal most of it
    // (9 characters: first 4 + last 4 = 8 of 9); those lengths are fully masked.
    assert_eq!(mask_secret("abcdefghi"), "••••••••", "9 characters are fully masked");
    assert_eq!(mask_secret("abcdefghijkl"), "••••••••", "12 characters are fully masked");
    assert_eq!(mask_secret("abcdefghijklmno"), "••••••••", "15 characters are fully masked");
    assert_eq!(mask_secret("abcdefghijklmnop"), "abcd••••••••mnop", "16 characters use 4 + 8 + 4");
    assert_eq!(mask_secret("line1\nline2\nline3"), "••••••••", "multi-line blocks are fully masked");
}

#[test]
fn shannon_entropy_and_placeholder_allowlist() {
    assert_eq!(shannon_entropy("aaaaaaaa"), 0.0);
    assert!((shannon_entropy("ab") - 1.0).abs() < 1e-9);
    assert!((shannon_entropy("abcd") - 2.0).abs() < 1e-9);
    assert_eq!(shannon_entropy(""), 0.0);

    for placeholder in [
        "changeme",
        "change_me",
        "your-api-key",
        "AKIAIOSFODNN7EXAMPLE",
        "ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        "my-sample-secret",
        "dummy",
        "placeholder",
        "aaaaaaaaaaaa",
        "abc",
        "${DB_PASSWORD}",
        "<password>",
        "password",
        "null",
    ] {
        assert!(is_placeholder(placeholder), "{placeholder} should be allowlisted");
    }
    for real in ["Sup3rS3cret!Pass", "AKIAZ7Q2M4X9T8K3L5P6", "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg"] {
        assert!(!is_placeholder(real), "{real} must not be allowlisted");
    }
}

#[test]
fn secret_rules_detect_each_supported_class() {
    let e = engine();

    let aws = e.scan_secrets("appsettings.json", r#"{"AccessKey": "AKIAZ7Q2M4X9T8K3L5P6"}"#, false);
    assert_eq!(secret_ids(&aws), vec!["DUY-SEC-AWSKEY"]);

    // the classic AWS documentation key is a placeholder and must not be reported
    let aws_example = e.scan_secrets("appsettings.json", r#"{"AccessKey": "AKIAIOSFODNN7EXAMPLE"}"#, false);
    assert!(aws_example.is_empty());

    let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234567890abcdef\nMIIEowIBAAKCAQEA1234567890abcdef\n-----END RSA PRIVATE KEY-----\n";
    let hits = e.scan_secrets("keys/dev.pem", pem, false);
    assert_eq!(secret_ids(&hits), vec!["DUY-SEC-PRIVATEKEY"]);
    assert_eq!(hits[0].start_line, 1);
    assert_eq!(hits[0].end_line, 4);

    let conn = "Server=sql.local;Database=Siparis;User Id=sa;Password=Sup3rS3cret!Pass;TrustServerCertificate=True";
    let hits = e.scan_secrets("appsettings.json", conn, false);
    assert_eq!(secret_ids(&hits), vec!["DUY-SEC-CONNSTR"]);
    // placeholder password is ignored
    let placeholder_conn = "Server=sql.local;Password=changeme;";
    assert!(e.scan_secrets("appsettings.json", placeholder_conn, false).is_empty());

    let jwt = r#"const jwtSecret = "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg";"#;
    let hits = e.scan_secrets("auth.ts", jwt, false);
    assert_eq!(secret_ids(&hits), vec!["DUY-SEC-JWT"]);
    let jwt_json = r#"{ "JwtSecret": "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg" }"#;
    assert_eq!(secret_ids(&e.scan_secrets("appsettings.json", jwt_json, false)), vec!["DUY-SEC-JWT"]);
    // low-entropy JWT secret is filtered out
    let weak_jwt = r#"const jwtSecret = "ababababababababab";"#;
    assert!(e.scan_secrets("auth.ts", weak_jwt, false).is_empty());

    let github = r#"const token = "ghp_1a2B3c4D5e6F7g8H9i0J1k2L3m4N5o6P7q8R";"#;
    assert_eq!(secret_ids(&e.scan_secrets("deploy.sh", github, false)), vec!["DUY-SEC-GITHUB"]);
    let github_pat = r#"token: github_pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"#;
    assert_eq!(secret_ids(&e.scan_secrets("ci.yml", github_pat, false)), vec!["DUY-SEC-GITHUB"]);

    // Assembled at runtime so the source contains no key-shaped literal
    // (GitHub push protection false positive; the value is not a real key).
    let google = format!(
        r#"apiKey: "{}""#,
        format!("{}{}", "AIza", "SyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q")
    );
    assert_eq!(secret_ids(&e.scan_secrets("config.ts", &google, false)), vec!["DUY-SEC-GOOGLE"]);

    let azure = "DefaultEndpointsProtocol=https;AccountName=duyarga;AccountKey=Zm9vYmFyYmF6cXV4MTIzNDU2Nzg5MGFiY2RlZmdoaWprbG1ub3A=;EndpointSuffix=core.windows.net";
    assert_eq!(secret_ids(&e.scan_secrets("appsettings.json", azure, false)), vec!["DUY-SEC-AZURE"]);

    // Assembled at runtime so the repository itself does not contain a literal secret-shaped
    // string (GitHub push protection blocks such literals; the fixture is not a real key).
    let stripe = format!(r#"const key = "{}{}";"#, "sk_live_", "51Hq2Zx9AbCdEfGhIjKlMnOpQr");
    assert_eq!(secret_ids(&e.scan_secrets("billing.ts", &stripe, false)), vec!["DUY-SEC-STRIPE"]);
}

#[test]
fn secret_hits_never_expose_the_raw_value_and_are_low_confidence_in_docs() {
    let e = engine();
    let raw_key = "AKIAZ7Q2M4X9T8K3L5P6";
    let source = format!("{{\"AccessKey\": \"{raw_key}\"}}");
    let hits = e.scan_secrets("appsettings.json", &source, false);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    // fingerprint is a hash, not the secret
    assert_eq!(hit.fingerprint.len(), 64);
    assert!(!hit.fingerprint.contains(raw_key));
    let debug = format!("{hit:?}");
    assert!(!debug.contains(raw_key), "Debug output must not contain the raw secret: {debug}");
    // deterministic fingerprint
    let again = e.scan_secrets("appsettings.json", &source, false);
    assert_eq!(again[0].fingerprint, hit.fingerprint);
    // context matters: same value in a different file -> different fingerprint
    let other = e.scan_secrets("other.json", &source, false);
    assert_ne!(other[0].fingerprint, hit.fingerprint);

    // documentation is scanned with low confidence
    let doc = format!("Example key: {raw_key}");
    let hits = e.scan_secrets("README.md", &doc, false);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].low_confidence);
    let code_hits = e.scan_secrets("Program.cs", &format!("var key = \"{raw_key}\";"), false);
    assert!(!code_hits[0].low_confidence);
}

#[test]
fn redaction_masks_every_secret_and_partial_pem_blocks() {
    let e = engine();
    let raw_key = "AKIAZ7Q2M4X9T8K3L5P6";
    let line = format!("{{\"Aws\": {{ \"AccessKey\": \"{raw_key}\" }} }}");
    let redacted = e.redact(&line);
    assert!(redacted.contains("AKIA••••••••L5P6"), "redacted: {redacted}");
    assert!(!redacted.contains(raw_key));

    let conn = "Server=sql.local;Password=Sup3rS3cret!Pass;Database=Siparis";
    let redacted = e.redact(conn);
    assert!(redacted.contains("Sup3••••••••Pass"), "redacted: {redacted}");
    assert!(!redacted.contains("Sup3rS3cret!Pass"));

    let pem = "-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIExampleLine1\nMHcCAQEEIExampleLine2\n-----END EC PRIVATE KEY-----";
    let redacted = e.redact(pem);
    assert_eq!(redacted, "••••••••");
    assert!(!redacted.contains("MHcCAQEE"));

    // truncated PEM (no END marker in the text) must not leak key material
    let truncated = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAsecretkeymaterial";
    let redacted = e.redact(truncated);
    assert!(redacted.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
    assert!(!redacted.contains("MIIEowIBAAKCAQEA"));
    assert!(redacted.ends_with("••••••••"));

    // ordinary code is untouched
    let code = "public IActionResult Get(int id) { return Ok(id); }";
    assert_eq!(e.redact(code), code);
}

// ---------------------------------------------------------------------------
// Round 2 (#03): DUY-NET-004 / DUY-NET-005
// ---------------------------------------------------------------------------

#[test]
fn net004_hardcoded_crypto_key_positive_and_negative() {
    let e = engine();
    let positive = r#"
using System.Security.Cryptography;
using System.Text;
class Store {
    byte[] Make() {
        using var aes = Aes.Create();
        aes.Key = Encoding.UTF8.GetBytes("0123456789abcdef0123456789abcdef");
        aes.IV = new byte[] { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 };
        return aes.Key;
    }
    Rfc2898DeriveBytes Derive() => new Rfc2898DeriveBytes("hardcoded-pass", new byte[] { 1, 2, 3, 4 });
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "Store.cs", positive);
    assert_eq!(
        rule_ids(&hits),
        vec!["DUY-NET-004", "DUY-NET-004", "DUY-NET-004"]
    );
    let lines: Vec<u32> = hits.iter().map(|h| h.start_line).collect();
    assert_eq!(lines, vec![7, 8, 11]);
    for hit in &hits {
        assert_eq!(hit.rule.rule.cwe, "CWE-321");
        assert_eq!(hit.rule.rule.severity, Severity::High);
        assert_eq!(hit.rule.rule.category, "hardcoded_crypto_key");
        assert!(hit.rule.rule.fix_guidance.safe_example.is_some());
    }

    let negative = r#"
using System.Security.Cryptography;
using System.Text;
class SafeStore {
    byte[] Make(string fromConfig, byte[] fromVault) {
        using var aes = Aes.Create();
        aes.Key = Convert.FromBase64String(fromConfig);
        aes.IV = RandomNumberGenerator.GetBytes(16);
        var derived = new Rfc2898DeriveBytes(fromVault, RandomNumberGenerator.GetBytes(16));
        return RandomNumberGenerator.GetBytes(32);
    }
}"#;
    assert!(
        e.scan_code(&FileLang::CSharp, "SafeStore.cs", negative).is_empty(),
        "keys coming from configuration/vault/random must not be flagged"
    );
    // encryption APIs alone (no hard-coded key material) are not this rule
    let only_api = "class A { void M() { using var aes = Aes.Create(); aes.GenerateKey(); } }";
    assert!(e.scan_code(&FileLang::CSharp, "A.cs", only_api).is_empty());
}

#[test]
fn net005_csrf_post_without_antiforgery_token_positive_and_negative() {
    let e = engine();
    let positive = r#"
using Microsoft.AspNetCore.Mvc;
public class OrdersController : Controller {
    [HttpPost]
    public IActionResult Delete(int id) => Ok(id);

    [HttpPost("cancel/{id}")]
    public IActionResult Cancel(int id) => Ok(id);

    [HttpPost, Route("archive")]
    public IActionResult Archive(int id) => Ok(id);
}"#;
    let hits = e.scan_code(&FileLang::CSharp, "OrdersController.cs", positive);
    assert_eq!(
        rule_ids(&hits),
        vec!["DUY-NET-005", "DUY-NET-005", "DUY-NET-005"]
    );
    let lines: Vec<u32> = hits.iter().map(|h| h.start_line).collect();
    // the method_declaration node starts at its attribute line ([HttpPost])
    assert_eq!(lines, vec![4, 7, 10]);
    for hit in &hits {
        assert_eq!(hit.rule.rule.cwe, "CWE-352");
        assert_eq!(hit.rule.rule.severity, Severity::Medium);
        assert_eq!(hit.rule.rule.confidence, Confidence::Medium);
    }

    let negative = r#"
using Microsoft.AspNetCore.Mvc;
public class SafeController : Controller {
    [HttpPost]
    [ValidateAntiForgeryToken]
    public IActionResult Delete(int id) => Ok(id);

    [HttpPost]
    [AutoValidateAntiforgeryToken]
    public IActionResult Cancel(int id) => Ok(id);

    [HttpGet]
    public IActionResult Index() => View();

    public IActionResult Helper() => Ok();
}"#;
    assert!(e.scan_code(&FileLang::CSharp, "SafeController.cs", negative).is_empty());
}

// ---------------------------------------------------------------------------
// Round 2 (#04): DUY-NG-003 / DUY-NG-005
// ---------------------------------------------------------------------------

#[test]
fn ng003_ssrf_dynamic_http_client_url_positive_and_negative() {
    let e = engine();
    let positive = r#"
export class OrdersService {
  constructor(private readonly http: HttpClient) {}
  load(path: string) {
    return this.http.get(path);
  }
  byTemplate(id: string) {
    return this.http.get(`/api/orders/${id}`);
  }
  byConcat(id: string) {
    return this.http.delete('/api/orders/' + id);
  }
  viaBase(base: string) {
    return this.httpClient.post(base + '/orders', {});
  }
}"#;
    let hits = e.scan_code(&FileLang::TypeScript, "orders.service.ts", positive);
    assert_eq!(rule_ids(&hits).len(), 4);
    assert!(hits.iter().all(|h| h.rule.rule.id == "DUY-NG-003"));
    let lines: Vec<u32> = hits.iter().map(|h| h.start_line).collect();
    assert_eq!(lines, vec![5, 8, 11, 14]);
    for hit in &hits {
        assert_eq!(hit.rule.rule.cwe, "CWE-918");
        assert_eq!(hit.rule.rule.severity, Severity::High);
        assert_eq!(hit.rule.rule.confidence, Confidence::Medium);
    }

    let negative = r#"
export class SafeService {
  constructor(private readonly http: HttpClient, private readonly cache: Cache) {}
  list() {
    return this.http.get('/api/orders');
  }
  one() {
    return this.http.get<Order[]>('/api/orders/current');
  }
  cached(key: string) {
    return this.cache.get(key);
  }
  stored(id: string) {
    return this.store.get(id);
  }
}"#;
    assert!(
        e.scan_code(&FileLang::TypeScript, "safe.service.ts", negative).is_empty(),
        "literal URLs and non-HTTP clients must not be flagged"
    );
}

#[test]
fn ng005_insecure_web_storage_positive_and_negative() {
    let e = engine();
    let positive = r#"
export class AuthStore {
  remember(token: string, password: string) {
    localStorage.setItem('token', token);
    sessionStorage.setItem("user_password", password);
    window.localStorage.setItem('jwt', token);
    localStorage.setItem('api_key', token);
  }
}"#;
    let hits = e.scan_code(&FileLang::TypeScript, "auth.store.ts", positive);
    assert_eq!(rule_ids(&hits).len(), 4);
    assert!(hits.iter().all(|h| h.rule.rule.id == "DUY-NG-005"));
    let lines: Vec<u32> = hits.iter().map(|h| h.start_line).collect();
    assert_eq!(lines, vec![4, 5, 6, 7]);
    for hit in &hits {
        assert_eq!(hit.rule.rule.cwe, "CWE-922");
        assert_eq!(hit.rule.rule.severity, Severity::High);
        assert_eq!(hit.rule.rule.confidence, Confidence::High);
    }

    let negative = r#"
export class SafeStore {
  theme(theme: string) {
    localStorage.setItem('theme', theme);
    sessionStorage.setItem('ui.locale', 'tr');
    window.localStorage.setItem('lastVisited', '/dashboard');
  }
  readToken() {
    return sessionStorage.getItem('token');
  }
  otherStorage(token: string) {
    this.storage.setItem('token', token);
  }
}"#;
    assert!(
        e.scan_code(&FileLang::TypeScript, "safe.store.ts", negative).is_empty(),
        "non-sensitive keys, reads and non-web storage must not be flagged"
    );
}

#[test]
fn round2_fixtures_trigger_exactly_the_new_rules() {
    let e = engine();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");

    let cs = fs::read_to_string(fixtures.join("rules-dotnet/Vulnerable.cs")).unwrap();
    let hits = e.scan_code(&FileLang::CSharp, "Vulnerable.cs", &cs);
    assert_eq!(rule_ids(&hits), vec!["DUY-NET-004", "DUY-NET-005"]);

    let ts = fs::read_to_string(fixtures.join("rules-angular/vulnerable.component.ts")).unwrap();
    let hits = e.scan_code(&FileLang::TypeScript, "vulnerable.component.ts", &ts);
    assert_eq!(
        rule_ids(&hits),
        vec!["DUY-NG-003", "DUY-NG-003", "DUY-NG-005"]
    );
}
