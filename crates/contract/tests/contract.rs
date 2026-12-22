//! Seam (a): contract type / envelope serialization.

use duyarga_contract::commands::*;
use duyarga_contract::event::*;
use duyarga_contract::finding::*;
use duyarga_contract::vocab::*;
use duyarga_contract::{ApiError, ErrorCode, Event, EventSink, Request, Response, CONTRACT_VERSION};
use serde_json::{json, Value};

#[test]
fn request_parses_from_wire_json() {
    let raw = r#"{ "id": "0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10", "method": "findings.list",
                   "params": { "session_id": "s1", "limit": 2 } }"#;
    let req: Request = serde_json::from_str(raw).unwrap();
    assert_eq!(req.id, "0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10");
    assert_eq!(req.method, "findings.list");
    assert_eq!(req.params["limit"], 2);
    let back = serde_json::to_value(&req).unwrap();
    assert_eq!(back["method"], "findings.list");
}

#[test]
fn request_params_default_to_null_when_absent() {
    let req: Request = serde_json::from_str(r#"{ "id": "a", "method": "app.info" }"#).unwrap();
    assert_eq!(req.params, Value::Null);
}

#[test]
fn success_envelope_has_exactly_id_and_result() {
    let resp = Response::ok("req-1", json!({ "ok": true }));
    let value = serde_json::to_value(&resp).unwrap();
    assert_eq!(value, json!({ "id": "req-1", "result": { "ok": true } }));
    let parsed: Response = serde_json::from_value(value).unwrap();
    assert!(parsed.is_ok());
    assert_eq!(parsed.result().unwrap()["ok"], true);
}

#[test]
fn error_envelope_has_exactly_id_and_error() {
    let err = ApiError::with_details(
        ErrorCode::ConsentRequired,
        "Privacy consent has not been granted.",
        json!({ "consent_kind": "privacy_onboarding" }),
    );
    let resp = Response::err("req-2", err);
    let value = serde_json::to_value(&resp).unwrap();
    assert_eq!(
        value,
        json!({
            "id": "req-2",
            "error": {
                "code": "CONSENT_REQUIRED",
                "message": "Privacy consent has not been granted.",
                "details": { "consent_kind": "privacy_onboarding" }
            }
        })
    );
    let parsed: Response = serde_json::from_value(value).unwrap();
    assert_eq!(parsed.error().unwrap().code, ErrorCode::ConsentRequired);
}

#[test]
fn error_details_are_omitted_when_none() {
    let err = ApiError::new(ErrorCode::FindingNotFound, "No such finding.");
    let value = serde_json::to_value(&err).unwrap();
    assert_eq!(
        value,
        json!({ "code": "FINDING_NOT_FOUND", "message": "No such finding." })
    );
}

#[test]
fn error_codes_serialize_as_stable_upper_snake_strings() {
    let cases = [
        (ErrorCode::InvalidRequest, "INVALID_REQUEST"),
        (ErrorCode::InvalidParams, "INVALID_PARAMS"),
        (ErrorCode::UnknownMethod, "UNKNOWN_METHOD"),
        (ErrorCode::InternalError, "INTERNAL_ERROR"),
        (ErrorCode::DbError, "DB_ERROR"),
        (ErrorCode::DbWriteFailed, "DB_WRITE_FAILED"),
        (ErrorCode::SchemaMigrationFailed, "SCHEMA_MIGRATION_FAILED"),
        (ErrorCode::SchemaTooNew, "SCHEMA_TOO_NEW"),
        (ErrorCode::ConsentRequired, "CONSENT_REQUIRED"),
        (ErrorCode::WorkspaceUnreadable, "WORKSPACE_UNREADABLE"),
        (ErrorCode::WorkspaceNotFound, "WORKSPACE_NOT_FOUND"),
        (ErrorCode::NoActiveWorkspace, "NO_ACTIVE_WORKSPACE"),
        (ErrorCode::ScanNotFound, "SCAN_NOT_FOUND"),
        (ErrorCode::ScanAlreadyRunning, "SCAN_ALREADY_RUNNING"),
        (ErrorCode::SessionNotFound, "SESSION_NOT_FOUND"),
        (ErrorCode::FindingNotFound, "FINDING_NOT_FOUND"),
        (ErrorCode::ConsentNotFound, "CONSENT_NOT_FOUND"),
        (ErrorCode::SettingUnknown, "SETTING_UNKNOWN"),
        (ErrorCode::KbUnavailable, "KB_UNAVAILABLE"),
        (ErrorCode::RulePackBadFormat, "RULE_PACK_BAD_FORMAT"),
        (ErrorCode::KbNetwork, "KB_NETWORK"),
        (ErrorCode::KbHttpStatus, "KB_HTTP_STATUS"),
        (ErrorCode::KbBadFormat, "KB_BAD_FORMAT"),
        (ErrorCode::RulePackNetwork, "RULE_PACK_NETWORK"),
        (ErrorCode::RulePackBadSignature, "RULE_PACK_BAD_SIGNATURE"),
        (ErrorCode::Offline, "OFFLINE"),
        (ErrorCode::Unsupported, "UNSUPPORTED"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
        assert_eq!(code.code_str(), wire);
    }
}

#[test]
fn finding_status_vocabulary_is_the_five_fixed_values() {
    let wires: Vec<&str> = FindingStatus::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(
        wires,
        vec![
            "open",
            "untouched_user_decision",
            "risk_accepted",
            "fixed_unverified",
            "verified"
        ]
    );
    for status in FindingStatus::ALL {
        assert_eq!(serde_json::to_value(status).unwrap(), json!(status.as_str()));
        assert_eq!(status.as_str().parse::<FindingStatus>().unwrap(), *status);
    }
    assert!("closed".parse::<FindingStatus>().is_err());
}

#[test]
fn severity_vocabulary_rank_and_serialization() {
    let expected = [
        (Severity::Critical, "critical", 5),
        (Severity::High, "high", 4),
        (Severity::Medium, "medium", 3),
        (Severity::Low, "low", 2),
        (Severity::Info, "info", 1),
        (Severity::Unknown, "unknown", 0),
    ];
    for (sev, wire, rank) in expected {
        assert_eq!(serde_json::to_value(sev).unwrap(), json!(wire));
        assert_eq!(sev.rank(), rank);
    }
    assert_eq!(Origin::ALL.iter().map(|o| o.as_str()).collect::<Vec<_>>(), vec!["code", "secret", "dependency", "active"]);
    assert_eq!(Confidence::ALL.iter().map(|c| c.as_str()).collect::<Vec<_>>(), vec!["high", "medium", "low"]);
}

#[test]
fn location_file_and_package_round_trip() {
    let file = Location::File {
        file: "src/Siparis.Api/Services/OrderImportService.cs".into(),
        start_line: 48,
        end_line: 48,
        start_col: None,
        end_col: None,
    };
    let v = serde_json::to_value(&file).unwrap();
    assert_eq!(
        v,
        json!({ "file": "src/Siparis.Api/Services/OrderImportService.cs", "start_line": 48, "end_line": 48 })
    );
    assert_eq!(serde_json::from_value::<Location>(v).unwrap(), file);

    let pkg = Location::Package {
        package: "Newtonsoft.Json".into(),
        ecosystem: "nuget".into(),
        version: "12.0.3".into(),
    };
    let v = serde_json::to_value(&pkg).unwrap();
    assert_eq!(
        v,
        json!({ "package": "Newtonsoft.Json", "ecosystem": "nuget", "version": "12.0.3" })
    );
    assert_eq!(serde_json::from_value::<Location>(v).unwrap(), pkg);
    assert_eq!(file.file_path(), Some("src/Siparis.Api/Services/OrderImportService.cs"));
    assert_eq!(pkg.file_path(), None);
}

#[test]
fn findings_list_item_matches_architecture_example_shape() {
    // Shape taken from architecture §5.10 (finding item example).
    let wire = json!({
        "finding_id": "0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44",
        "origin": "secret",
        "title": "Gömülü sır: AWS erişim anahtarı",
        "description": "Kaynak kodda AWS erişim anahtarı bulundu.",
        "cwe_id": "CWE-798",
        "cwe_title": null,
        "severity": "high",
        "severity_source": "rule",
        "confidence": "high",
        "location": { "file": "src/Siparis.Api/appsettings.json", "start_line": 17, "end_line": 17 },
        "snippet_masked": "\"AccessKey\": \"AKIA••••••••7Q2M\"",
        "status": "open",
        "status_note": null,
        "rule_id": "DUY-SEC-AWSKEY",
        "rule_pack_version": "2026.12.1",
        "category": "secret",
        "fix_guidance": {
            "summary": "Anahtarı koddan çıkarın, ortam değişkeni/secret store kullanın ve anahtarı döndürün (rotate).",
            "steps": ["AWS hesabında anahtarı iptal edip yenisini oluşturun.", "appsettings.json yerine ortam değişkeni kullanın."]
        },
        "dependency": null,
        "decision_history": []
    });
    let item: FindingListItem = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(item.status, FindingStatus::Open);
    assert_eq!(item.severity, Severity::High);
    let back = serde_json::to_value(&item).unwrap();
    assert_eq!(back["location"]["start_line"], 17);
    assert_eq!(back["snippet_masked"], "\"AccessKey\": \"AKIA••••••••7Q2M\"");
    assert_eq!(back["decision_history"], json!([]));
}

#[test]
fn dependency_finding_keeps_unknown_kev_and_epss_as_null() {
    let dep = DependencyInfo {
        ecosystem: "nuget".into(),
        name: "Newtonsoft.Json".into(),
        installed_version: "12.0.3".into(),
        osv_id: "GHSA-5crp-9r3c-p9vr".into(),
        aliases: vec!["CVE-2024-21907".into()],
        cve_ids: vec!["CVE-2024-21907".into()],
        kev: None,
        kev_due_date: None,
        epss: None,
        epss_percentile: None,
        fixed_versions: vec!["13.0.1".into()],
        recommended_version: Some("13.0.1".into()),
        summary: Some("Improper Handling …".into()),
        cvss_score: Some(7.5),
        cvss_vector: None,
    };
    let v = serde_json::to_value(&dep).unwrap();
    assert!(v.get("kev").is_some());
    assert!(v["kev"].is_null());
    assert!(v["epss"].is_null());
    let back: DependencyInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back, dep);
}

#[test]
fn scan_events_carry_the_documented_names_and_payloads() {
    let events = vec![
        Event::ScanProgress(ScanProgressEvent {
            scan_id: "scan-1".into(),
            step: ScanStep::Secrets,
            current: 4,
            total: 6,
        }),
        Event::ScanUpdated(ScanUpdatedEvent {
            scan_id: "scan-1".into(),
            status: ScanStatus::Completed,
        }),
        Event::FindingsUpdated(FindingsUpdatedEvent {
            session_id: "sess-1".into(),
        }),
    ];
    assert_eq!(events[0].name(), "evt.scan.progress");
    assert_eq!(events[0].payload(), json!({ "scan_id": "scan-1", "step": "secrets", "current": 4, "total": 6 }));
    assert_eq!(events[1].name(), "evt.scan.updated");
    assert_eq!(events[1].payload(), json!({ "scan_id": "scan-1", "status": "completed" }));
    assert_eq!(events[2].name(), "evt.findings.updated");
    assert_eq!(events[2].payload(), json!({ "session_id": "sess-1" }));
    assert_eq!(
        events[0].to_json(),
        json!({ "name": "evt.scan.progress", "payload": { "scan_id": "scan-1", "step": "secrets", "current": 4, "total": 6 } })
    );
    assert_eq!(
        ScanStep::ORDERED.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        vec!["detect", "dotnet_rules", "angular_rules", "secrets", "dependencies", "report"]
    );

    struct Recorder(std::sync::Mutex<Vec<String>>);
    impl EventSink for Recorder {
        fn emit(&self, event: &Event) {
            self.0.lock().unwrap().push(event.name().to_string());
        }
    }
    let sink = Recorder(std::sync::Mutex::new(Vec::new()));
    for e in &events {
        sink.emit(e);
    }
    assert_eq!(sink.0.lock().unwrap().len(), 3);
}

#[test]
fn app_info_reports_contract_version_one() {
    assert_eq!(CONTRACT_VERSION, 1);
    let info = AppInfo {
        app_version: "0.1.0".into(),
        contract_version: CONTRACT_VERSION,
        db_schema: 2,
        platform: "windows".into(),
    };
    let v = serde_json::to_value(&info).unwrap();
    assert_eq!(v["contract_version"], 1);
    let back: AppInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back, info);
}

#[test]
fn params_reject_unknown_fields() {
    let bad = json!({ "scan_id": "x", "unexpected": 1 });
    assert!(serde_json::from_value::<ScanIdParams>(bad).is_err());
    let ok = json!({ "scan_id": "x" });
    assert_eq!(serde_json::from_value::<ScanIdParams>(ok).unwrap().scan_id, "x");
}

#[test]
fn kb_updated_event_carries_state_and_optional_error_code() {
    let with_error = Event::KbUpdated(KbUpdatedEvent {
        state: "error".into(),
        active_version: "2026.12.21".into(),
        error_code: Some("KB_NETWORK".into()),
    });
    assert_eq!(with_error.name(), "evt.kb.updated");
    assert_eq!(
        with_error.payload(),
        json!({ "state": "error", "active_version": "2026.12.21", "error_code": "KB_NETWORK" })
    );
    let ok = Event::KbUpdated(KbUpdatedEvent {
        state: "up_to_date".into(),
        active_version: "2026.12.22".into(),
        error_code: None,
    });
    assert_eq!(
        ok.payload(),
        json!({ "state": "up_to_date", "active_version": "2026.12.22" }),
        "error_code is omitted when absent"
    );
    assert_eq!(
        ok.to_json()["name"],
        "evt.kb.updated"
    );
}

#[test]
fn kb_status_and_update_dtos_round_trip() {
    let status = KbStatus {
        active_version: "2026.12.22".into(),
        built_at: "2026-12-22T09:30:00.000Z".into(),
        origin: "downloaded".into(),
        signature_status: "unsigned_https".into(),
        source_label: "OSV/GHSA (NuGet, npm) + CISA KEV + FIRST EPSS — indirilen anlık görüntü".into(),
        ecosystems: vec!["NuGet".into(), "npm".into()],
        counts: KbCounts { advisories: 3, kev: 1, epss: 2 },
        rule_packs: vec![],
        state: "up_to_date".into(),
        update_available: false,
        last_checked_at: Some("2026-12-22T09:30:00.000Z".into()),
        last_success_at: Some("2026-12-22T09:30:00.000Z".into()),
        last_error_code: None,
    };
    let v = serde_json::to_value(&status).unwrap();
    assert_eq!(v["state"], "up_to_date");
    assert_eq!(v["update_available"], false);
    assert!(v["last_error_code"].is_null());
    let back: KbStatus = serde_json::from_value(v).unwrap();
    assert_eq!(back, status);

    let run = UpdateRunItem {
        id: "run-1".into(),
        kind: "kb".into(),
        trigger: "manual".into(),
        started_at: "2026-12-22T09:28:00.000Z".into(),
        finished_at: Some("2026-12-22T09:30:00.000Z".into()),
        status: "succeeded".into(),
        from_version: Some("2026.12.21".into()),
        to_version: Some("2026.12.22".into()),
        source: Some("osv+kev+epss".into()),
        bytes_in: 4096,
        error_code: None,
        error_message: None,
    };
    let v = serde_json::to_value(&run).unwrap();
    assert_eq!(v["trigger"], "manual");
    assert_eq!(v["bytes_in"], 4096);
    let back: UpdateRunItem = serde_json::from_value(v).unwrap();
    assert_eq!(back, run);

    let check = KbCheckResult {
        checked_at: "2026-12-22T09:31:00.000Z".into(),
        active_version: "2026.12.22".into(),
        available_version: Some("2026.12.22".into()),
        kb_update_available: false,
        rules_update_available: true,
        newer_rule_packs: vec!["dotnet_csharp".into()],
    };
    let back: KbCheckResult = serde_json::from_value(serde_json::to_value(&check).unwrap()).unwrap();
    assert_eq!(back, check);

    let history: KbHistoryParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(history.limit, None);
    assert_eq!(serde_json::from_value::<KbHistoryParams>(json!({ "limit": 5 })).unwrap().limit, Some(5));
    assert!(serde_json::from_value::<KbHistoryParams>(json!({ "limit": 5, "x": 1 })).is_err());
}

#[test]
fn consent_grant_params_round_trip() {
    let p = ConsentGrantParams {
        kind: ConsentKind::PrivacyOnboarding,
        text_id: "privacy.v1".into(),
        text_version: "1.0".into(),
        text_sha256: "a".repeat(64),
        subject_label: "Elif Kaya".into(),
    };
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["kind"], "privacy_onboarding");
    assert_eq!(serde_json::from_value::<ConsentGrantParams>(v).unwrap(), p);
}
