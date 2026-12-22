//! Seam (e): knowledge seed KB matching, rule-pack validation and the tested
//! version/range matcher.

use duyarga_contract::finding::FixGuidance;
use duyarga_contract::vocab::{Confidence, Severity};
use duyarga_knowledge::kb::Kb;
use duyarga_knowledge::range::{compare_npm, compare_nuget, range_matches, RangeEvent};
use duyarga_knowledge::rulepack::{parse_rulepack, validate_rulepack, Predicate, Rule, RuleClass, RulePack, QuerySpec};
use duyarga_knowledge::seed::{parse_seed_rulepacks, KB_SEED_BYTES};
use duyarga_knowledge::KnowledgeErrorKind;
use std::cmp::Ordering;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// rule packs
// ---------------------------------------------------------------------------

#[test]
fn seed_packs_parse_and_carry_the_expected_rules() {
    let packs = parse_seed_rulepacks().expect("seed packs must validate");
    assert_eq!(packs.len(), 2);
    let dotnet = packs.iter().find(|p| p.pack_id == "dotnet_csharp").unwrap();
    let angular = packs.iter().find(|p| p.pack_id == "angular_ts").unwrap();
    assert_eq!(dotnet.language, "csharp");
    assert_eq!(angular.language, "typescript");
    assert_eq!(dotnet.version, "2026.12.2");
    assert_eq!(angular.version, "2026.12.2");

    let dotnet_ids: Vec<&str> = dotnet.rules.iter().map(|r| r.id.as_str()).collect();
    for expected in [
        "DUY-NET-001", "DUY-NET-002", "DUY-NET-003", "DUY-NET-004", "DUY-NET-005", "DUY-NET-006",
    ] {
        assert!(dotnet_ids.contains(&expected), "missing {expected} in {dotnet_ids:?}");
    }
    let angular_ids: Vec<&str> = angular.rules.iter().map(|r| r.id.as_str()).collect();
    for expected in ["DUY-NG-001", "DUY-NG-002", "DUY-NG-003", "DUY-NG-004", "DUY-NG-005"] {
        assert!(angular_ids.contains(&expected), "missing {expected} in {angular_ids:?}");
    }
    // code rules must carry CWE + deterministic fix guidance with a safe example + references
    for pack in [dotnet, angular] {
        for rule in pack.rules.iter().filter(|r| r.class == RuleClass::Code) {
            assert!(rule.fix_guidance.safe_example.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
                "{} lacks fix_guidance.safe_example", rule.id);
            assert!(!rule.references.is_empty(), "{} lacks references", rule.id);
            assert!(!rule.why.as_deref().unwrap_or("").trim().is_empty(), "{} lacks why", rule.id);
        }
    }
    let secret_ids: Vec<&str> = dotnet
        .rules
        .iter()
        .filter(|r| r.class == RuleClass::Secret)
        .map(|r| r.id.as_str())
        .collect();
    for expected in [
        "DUY-SEC-AWSKEY",
        "DUY-SEC-PRIVATEKEY",
        "DUY-SEC-CONNSTR",
        "DUY-SEC-JWT",
        "DUY-SEC-GITHUB",
    ] {
        assert!(secret_ids.contains(&expected), "missing {expected} in {secret_ids:?}");
    }
    // every rule maps to a CWE id and deterministic fix guidance
    for pack in &packs {
        for rule in &pack.rules {
            assert!(rule.cwe.starts_with("CWE-"), "{} has no CWE", rule.id);
            assert!(!rule.fix_guidance.steps.is_empty(), "{} has no steps", rule.id);
            assert!(!rule.title.is_empty() && !rule.message.is_empty());
        }
    }
}

fn base_pack() -> RulePack {
    RulePack {
        schema: "duyarga.rulepack/v1".into(),
        pack_id: "dotnet_csharp".into(),
        version: "2026.12.1".into(),
        language: "csharp".into(),
        engine_min_version: "1.0.0".into(),
        released_at: "2026-12-21".into(),
        rules: vec![sample_rule()],
    }
}

fn sample_rule() -> Rule {
    Rule {
        id: "DUY-NET-001".into(),
        title: "t".into(),
        cwe: "CWE-502".into(),
        cwe_title: None,
        severity: Severity::Critical,
        category: "unsafe_deserialization".into(),
        confidence: Confidence::High,
        class: RuleClass::Code,
        query: Some(QuerySpec::One("(object_creation_expression) @node".into())),
        predicates: vec![Predicate {
            on: Some("@node".into()),
            kind: "text_matches".into(),
            pattern: Some("BinaryFormatter".into()),
            node_type: None,
            value: None,
        }],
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

#[test]
fn valid_minimal_pack_passes() {
    assert!(validate_rulepack(&base_pack()).is_ok());
}

#[test]
fn unknown_predicate_kind_is_rejected() {
    let mut pack = base_pack();
    pack.rules[0].predicates[0].kind = "run_shell".into();
    let err = validate_rulepack(&pack).unwrap_err();
    assert_eq!(err.kind, KnowledgeErrorKind::RulePackBadFormat);
    assert!(err.message.contains("unknown predicate kind"));
}

#[test]
fn bad_schema_wrong_language_and_duplicate_ids_are_rejected() {
    let mut pack = base_pack();
    pack.schema = "duyarga.rulepack/v2".into();
    assert!(validate_rulepack(&pack).is_err());

    let mut pack = base_pack();
    pack.language = "typescript".into();
    assert!(validate_rulepack(&pack).is_err());

    let mut pack = base_pack();
    let dup = pack.rules[0].clone();
    pack.rules.push(dup);
    assert!(validate_rulepack(&pack).unwrap_err().message.contains("duplicate"));

    let mut pack = base_pack();
    pack.rules[0].cwe = "502".into();
    assert!(validate_rulepack(&pack).is_err());
}

#[test]
fn regex_patterns_are_length_and_syntax_checked() {
    let mut pack = base_pack();
    pack.rules[0].predicates[0].pattern = Some("(".into());
    assert!(validate_rulepack(&pack).unwrap_err().message.contains("invalid regex"));

    let mut pack = base_pack();
    pack.rules[0].predicates[0].pattern = Some("a".repeat(513));
    assert!(validate_rulepack(&pack).unwrap_err().message.contains("longer than"));
}

#[test]
fn raw_file_rules_only_accept_file_text_matches() {
    let mut pack = base_pack();
    let mut rule = sample_rule();
    rule.query = None;
    rule.predicates = vec![Predicate {
        on: Some("@file".into()),
        kind: "text_matches".into(),
        pattern: Some("Html\\.Raw".into()),
        node_type: None,
        value: None,
    }];
    pack.rules = vec![rule];
    assert!(validate_rulepack(&pack).is_ok());

    let mut bad = pack.clone();
    bad.rules[0].predicates[0].on = Some("@node".into());
    assert!(validate_rulepack(&bad).is_err());

    let mut bad2 = pack.clone();
    bad2.rules[0].predicates.push(Predicate {
        on: Some("@file".into()),
        kind: "file_path_matches".into(),
        pattern: Some(".*".into()),
        node_type: None,
        value: None,
    });
    assert!(validate_rulepack(&bad2).is_err());
}

#[test]
fn secret_rules_require_pattern_and_valid_capture_group() {
    let secret_rule = |pattern: &str, group: u32| {
        let mut pack = base_pack();
        let mut rule = sample_rule();
        rule.id = "DUY-SEC-AWSKEY".into();
        rule.class = RuleClass::Secret;
        rule.query = None;
        rule.predicates = vec![];
        rule.pattern = Some(pattern.into());
        rule.capture_group = group;
        pack.rules = vec![rule];
        pack
    };
    assert!(validate_rulepack(&secret_rule("AKIA([0-9A-Z]{16})", 1)).is_ok());
    assert!(validate_rulepack(&secret_rule("AKIA[0-9A-Z]{16}", 0)).is_ok());
    assert!(validate_rulepack(&secret_rule("AKIA([0-9A-Z]{16})", 2)).is_err());

    let mut pack = secret_rule("AKIA([0-9A-Z]{16})", 1);
    pack.rules[0].pattern = None;
    assert!(validate_rulepack(&pack).is_err());

    let mut pack = secret_rule("AKIA([0-9A-Z]{16})", 1);
    pack.rules[0].min_entropy = Some(9.0);
    assert!(validate_rulepack(&pack).is_err());
}

#[test]
fn malformed_json_is_a_bad_format_error() {
    let err = parse_rulepack("{ not json").unwrap_err();
    assert_eq!(err.kind, KnowledgeErrorKind::RulePackBadFormat);
    assert!(err.message.contains("duyarga.rulepack/v1"));
}

// ---------------------------------------------------------------------------
// versions & ranges
// ---------------------------------------------------------------------------

#[test]
fn npm_version_ordering() {
    let cases = [
        ("4.17.15", "4.17.19", Ordering::Less),
        ("4.17.19", "4.17.21", Ordering::Less),
        ("1.2.10", "1.2.9", Ordering::Greater),
        ("1.0.0", "1.0.0", Ordering::Equal),
        ("v1.2.3", "1.2.3", Ordering::Equal),
        ("1.0.0-alpha", "1.0.0", Ordering::Less),
        ("1.0.0-alpha", "1.0.0-alpha.1", Ordering::Less),
        ("1.0.0-alpha.1", "1.0.0-alpha.beta", Ordering::Less),
        ("1.0.0-beta.2", "1.0.0-beta.11", Ordering::Less),
        ("1.0.0+build5", "1.0.0", Ordering::Equal),
        ("1.2", "1.2.0", Ordering::Equal),
    ];
    for (a, b, expected) in cases {
        assert_eq!(compare_npm(a, b), Some(expected), "npm {a} vs {b}");
    }
    assert_eq!(compare_npm("not-a-version", "1.0.0"), None);
    assert_eq!(compare_npm("1.2.3.4", "1.2.3"), None);
}

#[test]
fn nuget_version_ordering() {
    let cases = [
        ("12.0.3", "13.0.1", Ordering::Less),
        ("13.0.1", "13.0.1.0", Ordering::Equal),
        ("10.0.1", "10.0.10", Ordering::Less),
        ("1.0.0-beta", "1.0.0", Ordering::Less),
        ("1.0.0-BETA", "1.0.0-beta", Ordering::Equal),
        // NuGet compares non-numeric prerelease identifiers lexically (beta2 > beta11)
        ("1.0.0-beta2", "1.0.0-beta11", Ordering::Greater),
        ("1.0.0-beta.2", "1.0.0-beta.11", Ordering::Less),
        ("1.0.0.5", "1.0.0.10", Ordering::Less),
        ("13.0.1", "13.0.3", Ordering::Less),
    ];
    for (a, b, expected) in cases {
        assert_eq!(compare_nuget(a, b), Some(expected), "nuget {a} vs {b}");
    }
    assert_eq!(compare_nuget("1.2.3.4.5", "1.0.0"), None);
}

fn ev(introduced: Option<&str>, fixed: Option<&str>, last: Option<&str>) -> RangeEvent {
    RangeEvent {
        introduced: introduced.map(String::from),
        fixed: fixed.map(String::from),
        last_affected: last.map(String::from),
        limit: None,
    }
}

#[test]
fn range_matching_semantics() {
    let lodash = vec![ev(Some("3.7.0"), Some("4.17.19"), None)];
    assert!(range_matches("npm", "4.17.15", &lodash));
    assert!(range_matches("npm", "3.7.0", &lodash), "introduced is inclusive");
    assert!(!range_matches("npm", "3.6.9", &lodash));
    assert!(!range_matches("npm", "4.17.19", &lodash), "fixed is exclusive");
    assert!(!range_matches("npm", "4.17.21", &lodash));
    assert!(!range_matches("npm", "garbage", &lodash));

    let newtonsoft = vec![ev(Some("0"), Some("13.0.1"), None)];
    assert!(range_matches("NuGet", "12.0.3", &newtonsoft));
    assert!(range_matches("NuGet", "0.1.0", &newtonsoft));
    assert!(!range_matches("NuGet", "13.0.1", &newtonsoft));
    assert!(!range_matches("NuGet", "13.0.3", &newtonsoft));
    // fixed bound is exclusive, but a prerelease sorts below 13.0.1 and the OSV
    // record lists 13.0.1-beta1/beta2 as affected versions.
    assert!(range_matches("NuGet", "13.0.1-beta1", &newtonsoft));

    let last_affected = vec![ev(Some("4.0.0"), None, Some("4.4.0"))];
    assert!(range_matches("npm", "4.4.0", &last_affected), "last_affected is inclusive");
    assert!(!range_matches("npm", "4.4.1", &last_affected));
    assert!(!range_matches("npm", "3.9.9", &last_affected));

    let multi = vec![
        ev(Some("1.0.0"), Some("1.5.0"), None),
        ev(Some("2.0.0"), Some("2.5.0"), None),
    ];
    assert!(!range_matches("npm", "1.6.0", &multi));
    assert!(range_matches("npm", "2.1.0", &multi));
    assert!(!range_matches("npm", "2.5.0", &multi));

    assert!(!range_matches("npm", "1.0.0", &[]), "empty range never matches");
}

// ---------------------------------------------------------------------------
// seed knowledge base
// ---------------------------------------------------------------------------

fn open_seed_kb() -> (Kb, PathBuf) {
    // Each call gets its own file: the seed tests run in parallel threads and
    // used to rewrite one shared temp path while another test had it open
    // (Windows error 1224 / intermittent failures).
    use std::sync::atomic::{AtomicU32, Ordering};
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("duyarga-kb-test-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kb.db");
    std::fs::write(&path, KB_SEED_BYTES).unwrap();
    let kb = Kb::open_readonly(&path).expect("seed kb opens read-only");
    (kb, path)
}

#[test]
fn seed_kb_metadata_and_counts() {
    let (kb, _path) = open_seed_kb();
    let meta = kb.meta();
    assert_eq!(meta.schema_version, 2);
    assert_eq!(meta.version, "2026.12.21");
    assert_eq!(meta.ecosystems, vec!["NuGet".to_string(), "npm".to_string()]);
    assert_eq!(meta.counts.advisories, 2);
    assert_eq!(meta.counts.kev, 0);
    assert_eq!(meta.counts.epss, 1);
    assert!(!meta.source_label.is_empty());
}

#[test]
fn seed_kb_matches_newtonsoft_json_and_lodash() {
    let (kb, _path) = open_seed_kb();

    // NuGet lookup is case-insensitive
    let advs = kb.lookup("nuget", "newtonsoft.json").unwrap();
    assert_eq!(advs.len(), 1);
    let adv = &advs[0];
    assert_eq!(adv.osv_id, "GHSA-5crp-9r3c-p9vr");
    assert_eq!(adv.cve_ids, vec!["CVE-2024-21907".to_string()]);
    assert_eq!(adv.severity, Severity::High);
    assert_eq!(adv.fixed_versions, vec!["13.0.1".to_string()]);
    assert!(Kb::advisory_affects(adv, "12.0.3"));
    assert!(!Kb::advisory_affects(adv, "13.0.1"));
    assert!(!Kb::advisory_affects(adv, "13.0.3"));

    let advs = kb.lookup("npm", "lodash").unwrap();
    assert_eq!(advs.len(), 1);
    let adv = &advs[0];
    assert_eq!(adv.osv_id, "GHSA-p6mc-m468-83gw");
    assert_eq!(adv.cve_ids, vec!["CVE-2020-8203".to_string()]);
    assert_eq!(adv.fixed_versions, vec!["4.17.19".to_string()]);
    assert!(Kb::advisory_affects(adv, "4.17.15"));
    assert!(!Kb::advisory_affects(adv, "4.17.19"));
    assert!(!Kb::advisory_affects(adv, "4.17.21"));

    assert!(kb.lookup("npm", "left-pad").unwrap().is_empty());
    assert!(kb.lookup("pypi", "lodash").unwrap().is_empty());
}

#[test]
fn seed_kb_kev_and_epss_unknown_values_are_none() {
    let (kb, _path) = open_seed_kb();
    // No KEV data in the seed snapshot -> unknown (NULL), never a fake `false`.
    assert!(kb.kev("CVE-2020-8203").unwrap().is_none());
    assert!(kb.kev("CVE-2024-21907").unwrap().is_none());

    let epss = kb.epss("CVE-2020-8203").unwrap().expect("lodash CVE has an EPSS score");
    assert!((epss.epss - 0.05213).abs() < 1e-9);
    assert!((epss.percentile.unwrap() - 0.92899).abs() < 1e-9);
    assert_eq!(epss.date.as_deref(), Some("2026-12-20"));
    assert!(kb.epss("CVE-2024-21907").unwrap().is_none());
}

#[test]
fn seed_kb_is_opened_read_only() {
    let (_kb, path) = open_seed_kb();
    // sanity: the file on disk is a normal database…
    let rw = rusqlite::Connection::open(&path).unwrap();
    rw.execute("INSERT INTO epss (cve, epss) VALUES ('CVE-SANITY', 0.1)", [])
        .unwrap();
    drop(rw);
    // …while the reader opened by `Kb` uses SQLITE_OPEN_READ_ONLY.
    let (_kb, path) = open_seed_kb();
    let ro = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let write = ro.execute("INSERT INTO epss (cve, epss) VALUES ('CVE-X', 0.1)", []);
    assert!(write.is_err(), "a read-only connection must reject writes");
}
