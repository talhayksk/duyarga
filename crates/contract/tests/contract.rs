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

#[test]
fn round_three_error_codes_use_stable_wire_names() {
    let cases = [
        (ErrorCode::AiKeyMissing, "AI_KEY_MISSING"),
        (ErrorCode::AiAuthFailed, "AI_AUTH_FAILED"),
        (ErrorCode::AiRateLimited, "AI_RATE_LIMITED"),
        (ErrorCode::AiTimeout, "AI_TIMEOUT"),
        (ErrorCode::AiOffline, "AI_OFFLINE"),
        (ErrorCode::AiBadResponse, "AI_BAD_RESPONSE"),
        (ErrorCode::AiContentFilter, "AI_CONTENT_FILTER"),
        (ErrorCode::AiCallAlreadyDecided, "AI_CALL_ALREADY_DECIDED"),
        (ErrorCode::AiCallNotFound, "AI_CALL_NOT_FOUND"),
        (ErrorCode::AiKeyStoreFailed, "AI_KEY_STORE_FAILED"),
        (ErrorCode::ApprovalNotFound, "APPROVAL_NOT_FOUND"),
        (ErrorCode::ApprovalContextChanged, "APPROVAL_CONTEXT_CHANGED"),
        (ErrorCode::ApprovalConfirmationRequired, "APPROVAL_CONFIRMATION_REQUIRED"),
        (ErrorCode::ApprovalAlreadyDecided, "APPROVAL_ALREADY_DECIDED"),
        (ErrorCode::FixBadResponse, "FIX_BAD_RESPONSE"),
        (ErrorCode::FixGuardBlocked, "FIX_GUARD_BLOCKED"),
        (ErrorCode::FixInvalidState, "FIX_INVALID_STATE"),
        (ErrorCode::FixNotFound, "FIX_NOT_FOUND"),
        (ErrorCode::FixApplyFailed, "FIX_APPLY_FAILED"),
        (ErrorCode::FixRevertConflict, "FIX_REVERT_CONFLICT"),
        (ErrorCode::FixNotApplicable, "FIX_NOT_APPLICABLE"),
        (ErrorCode::FindingNotDecidable, "FINDING_NOT_DECIDABLE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }
}

#[test]
fn round_three_vocabularies_round_trip() {
    assert_eq!(
        AiProvider::ALL.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        vec!["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"]
    );
    assert!(AiProvider::AzureOpenAi.needs_base_url());
    assert!(AiProvider::OpenAiCompatible.needs_base_url());
    assert!(!AiProvider::OpenAi.needs_base_url());
    assert_eq!(AiProvider::Gemini.display_name(), "Google Gemini");
    assert_eq!(
        FindingDecisionOption::ALL.iter().map(|o| o.as_str()).collect::<Vec<_>>(),
        vec!["leave", "accept_risk"]
    );
    assert_eq!(ApprovalDecision::Approve.as_str(), "approve");
    assert_eq!(AiCallDecision::Deny.as_str(), "deny");
    assert_eq!(FixPrepareMode::Solve.as_str(), "solve");
    assert_eq!(FixPrepareMode::OwnProposal.as_str(), "own_proposal");
    assert_eq!(
        serde_json::to_value(AiProvider::OpenAiCompatible).unwrap(),
        json!("openai_compatible")
    );
}

#[test]
fn round_three_events_carry_documented_payloads() {
    let ai = Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: Some("call-1".into()),
        status: "succeeded".into(),
        fix_id: Some("fix-1".into()),
    });
    assert_eq!(ai.name(), "evt.ai.updated");
    assert_eq!(
        ai.payload(),
        json!({ "ai_call_id": "call-1", "status": "succeeded", "fix_id": "fix-1" })
    );
    let disconnect = Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: None,
        status: "disconnected".into(),
        fix_id: None,
    });
    assert_eq!(disconnect.payload(), json!({ "status": "disconnected" }));

    let fix = Event::FixUpdated(FixUpdatedEvent {
        fix_id: "fix-1".into(),
        state: "applied".into(),
        rescan_outcome: Some("still_open".into()),
    });
    assert_eq!(fix.name(), "evt.fix.updated");
    assert_eq!(
        fix.payload(),
        json!({ "fix_id": "fix-1", "state": "applied", "rescan_outcome": "still_open" })
    );
    let proposed = Event::FixUpdated(FixUpdatedEvent {
        fix_id: "fix-1".into(),
        state: "proposed".into(),
        rescan_outcome: None,
    });
    assert_eq!(proposed.payload(), json!({ "fix_id": "fix-1", "state": "proposed" }));
}

#[test]
fn round_three_command_dtos_round_trip_and_validate_params() {
    let decide = FindingsDecideParams {
        finding_ids: vec!["f1".into(), "f2".into()],
        option: FindingDecisionOption::Leave,
        note: Some("kabul".into()),
        client_request_id: None,
    };
    let v = serde_json::to_value(&decide).unwrap();
    assert_eq!(v["option"], "leave");
    let back: FindingsDecideParams = serde_json::from_value(v).unwrap();
    assert_eq!(back, decide);
    assert!(serde_json::from_value::<FindingsDecideParams>(json!({
        "finding_ids": ["f1"], "option": "solve"
    }))
    .is_err());

    let key_set: AiKeySetParams = serde_json::from_value(json!({
        "provider": "openai", "api_key": "sk-test", "model": "gpt-4o-mini"
    }))
    .unwrap();
    assert_eq!(key_set.base_url, None);
    assert!(serde_json::from_value::<AiKeySetParams>(json!({
        "provider": "gemini", "api_key": "x", "model": "m", "extra": true
    }))
    .is_err());

    let confirm = ApprovalConfirmations {
        major_risk: None,
        test_expectation_change: Some(true),
        major_ack: None,
    };
    assert_eq!(serde_json::to_value(&confirm).unwrap(), json!({ "test_expectation_change": true }));
    let confirm_back: ApprovalConfirmations = serde_json::from_value(json!({})).unwrap();
    assert_eq!(confirm_back, ApprovalConfirmations::default());

    let approval = Approval {
        approval_id: "a1".into(),
        session_id: Some("s1".into()),
        kind: "fix_apply".into(),
        subject_type: "fix".into(),
        subject_id: "fix-1".into(),
        status: "pending".into(),
        payload: json!({ "fix_id": "fix-1" }),
        payload_hash: "b".repeat(64),
        confirmations: None,
        client_request_id: Some("c1".into()),
        requested_at: "2026-12-22T10:00:00.000Z".into(),
        decided_at: None,
        decided_by: None,
        executed_at: None,
        invalidated_reason: None,
        result: None,
        generated_test_id: None,
        test_run_id: None,
    };
    let v = serde_json::to_value(&approval).unwrap();
    assert!(v["result"].is_null());
    let back: Approval = serde_json::from_value(v).unwrap();
    assert_eq!(back, approval);

    let prepare: FixPrepareAiParams = serde_json::from_value(json!({
        "finding_id": "f1", "mode": "solve"
    }))
    .unwrap();
    assert_eq!(prepare.mode, FixPrepareMode::Solve);
    assert_eq!(prepare.instruction, None);
    // #09: own_proposal accepts the user instruction.
    let own: FixPrepareAiParams = serde_json::from_value(json!({
        "finding_id": "f1", "mode": "own_proposal", "instruction": "BinaryFormatter yerine System.Text.Json kullan"
    }))
    .unwrap();
    assert_eq!(own.mode, FixPrepareMode::OwnProposal);
    assert_eq!(own.instruction.as_deref(), Some("BinaryFormatter yerine System.Text.Json kullan"));
    assert!(serde_json::from_value::<FixPrepareAiParams>(json!({
        "finding_id": "f1", "mode": "solve", "unexpected": true
    }))
    .is_err());
}

#[test]
fn decision_record_carries_optional_history_references() {
    let wire = json!({
        "id": "d1",
        "option": "solve",
        "status_before": "open",
        "status_after": "verified",
        "user_note": null,
        "outcome": "verified",
        "fix_id": "fix-1",
        "approval_id": "a1",
        "rescan_scan_id": "scan-2",
        "is_bulk": false,
        "decided_by": "yerel kullanıcı",
        "decided_at": "2026-12-22T10:00:00.000Z"
    });
    let record: DecisionRecord = serde_json::from_value(wire).unwrap();
    assert_eq!(record.status_after, FindingStatus::Verified);
    let out = serde_json::to_value(&record).unwrap();
    assert!(out.get("own_proposal_text").is_none());
    assert_eq!(out["outcome"], "verified");
    // Legacy four-field entries (no refs) still parse.
    let simple: DecisionRecord = serde_json::from_value(json!({
        "id": "d2",
        "option": "leave",
        "status_before": "open",
        "status_after": "untouched_user_decision",
        "user_note": "dokunma",
        "is_bulk": false,
        "decided_by": "yerel kullanıcı",
        "decided_at": "2026-12-22T10:00:00.000Z"
    }))
    .unwrap();
    assert_eq!(simple.option, "leave");
}

#[test]
fn round_four_error_codes_use_stable_wire_names() {
    let cases = [
        (ErrorCode::ReportFormatUnsupported, "REPORT_FORMAT_UNSUPPORTED"),
        (ErrorCode::ReportTargetInvalid, "REPORT_TARGET_INVALID"),
        (ErrorCode::ReportTargetExists, "REPORT_TARGET_EXISTS"),
        (ErrorCode::ReportWriteFailed, "REPORT_WRITE_FAILED"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }
}

#[test]
fn round_four_report_format_and_dtos_round_trip() {
    assert_eq!(
        ReportFormat::ALL.iter().map(|f| f.as_str()).collect::<Vec<_>>(),
        vec!["pdf", "html", "markdown"]
    );
    assert_eq!(serde_json::to_value(ReportFormat::Markdown).unwrap(), json!("markdown"));

    let preview_params: ReportsPreviewParams =
        serde_json::from_value(json!({ "session_id": "s1" })).unwrap();
    assert_eq!(preview_params.session_id, "s1");
    assert!(serde_json::from_value::<ReportsPreviewParams>(json!({ "session_id": "s1", "x": 1 })).is_err());

    let export: ReportsExportParams = serde_json::from_value(json!({
        "session_id": "s1", "format": "html", "target_path": "C:/temp/rapor.html"
    }))
    .unwrap();
    assert_eq!(export.format, ReportFormat::Html);
    assert_eq!(export.overwrite, None);
    assert!(serde_json::from_value::<ReportsExportParams>(json!({
        "session_id": "s1", "format": "docx", "target_path": "C:/temp/rapor.docx"
    }))
    .is_err());

    let content = ReportContent {
        session_id: "s1".into(),
        session_title: "Tarama oturumu".into(),
        workspace_name: "SiparisYonetimi".into(),
        generated_at: "2026-12-22T14:18:00.000Z".into(),
        suggested_file_name: "duyarga-kanit-raporu-2026-12-22-1418-siparisyontetimi".into(),
        sections: vec![ReportSection {
            key: "summary".into(),
            title: "Özet".into(),
            items: vec![ReportItem {
                title: "Oturum".into(),
                fields: vec![ReportField {
                    label: "Oturum".into(),
                    value: "Tarama oturumu".into(),
                }],
                body: None,
            }],
            tables: vec![ReportTable {
                title: "Tablo".into(),
                columns: vec!["A".into()],
                rows: vec![vec!["1".into()]],
            }],
            groups: vec![],
        }],
        summary: ReportSummary {
            findings_total: 0,
            findings_by_status: std::collections::BTreeMap::new(),
            decisions_total: 0,
            applied_changes: 0,
            rescans_verified: 0,
            rescans_still_open: 0,
            rescans_unverified: 0,
            included_sections: vec!["summary".into()],
            omitted_sections: vec![],
        },
    };
    let v = serde_json::to_value(&content).unwrap();
    let back: ReportContent = serde_json::from_value(v).unwrap();
    assert_eq!(back, content);

    let preview = ReportPreviewResult {
        content,
        formats: vec![
            ReportFormatStatus {
                format: ReportFormat::Pdf,
                supported: false,
                reason_code: Some("pdf_not_supported_in_build".into()),
            },
            ReportFormatStatus {
                format: ReportFormat::Html,
                supported: true,
                reason_code: None,
            },
        ],
    };
    let v = serde_json::to_value(&preview).unwrap();
    let back: ReportPreviewResult = serde_json::from_value(v).unwrap();
    assert_eq!(back, preview);
    assert_eq!(serde_json::to_value(&back.formats[1]).unwrap(), json!({ "format": "html", "supported": true }));

    let exported = ReportExportResult {
        report_id: "r1".into(),
        session_id: "s1".into(),
        format: ReportFormat::Markdown,
        file_name: "rapor.md".into(),
        target_path: "C:/temp/rapor.md".into(),
        bytes: 1234,
        sha256: "c".repeat(64),
        created_at: "2026-12-22T14:19:00.000Z".into(),
    };
    let back: ReportExportResult = serde_json::from_value(serde_json::to_value(&exported).unwrap()).unwrap();
    assert_eq!(back, exported);

    let user_diff: FixPrepareUserDiffParams = serde_json::from_value(json!({
        "finding_id": "f1",
        "files": [{ "path": "src/File.cs", "content_after": "new content" }]
    }))
    .unwrap();
    assert_eq!(user_diff.files[0].path, "src/File.cs");
    assert!(serde_json::from_value::<FixPrepareUserDiffParams>(json!({
        "finding_id": "f1", "files": [{ "path": "src/File.cs", "content_after": "x", "extra": 1 }]
    }))
    .is_err());

    let compose = ComposeUserEditResult {
        fix_id: "fix-1".into(),
        finding_id: Some("f1".into()),
        origin: "user_edited".into(),
        state: "proposed".into(),
        summary: "Kullanıcı düzenlemesi".into(),
        base_manifest: vec![],
        files: vec![UserEditFile {
            path: "src/File.cs".into(),
            before: "old".into(),
            after: "new".into(),
            is_test_file: false,
        }],
    };
    let back: ComposeUserEditResult = serde_json::from_value(serde_json::to_value(&compose).unwrap()).unwrap();
    assert_eq!(back, compose);
}

#[test]
fn round_four_fix_user_edit_base_and_instruction_contract() {
    // QA-R4-01 fix: new error codes use stable wire names.
    let cases = [
        (ErrorCode::FixNoFileLocation, "FIX_NO_FILE_LOCATION"),
        (ErrorCode::FixFileUnreadable, "FIX_FILE_UNREADABLE"),
        (ErrorCode::FixUnsupportedFile, "FIX_UNSUPPORTED_FILE"),
        (ErrorCode::FixFileTooLarge, "FIX_FILE_TOO_LARGE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // `fix.getUserEditBase` params + result DTO.
    let params: FixUserEditBaseParams =
        serde_json::from_value(json!({ "finding_id": "f1" })).unwrap();
    assert_eq!(params.finding_id, "f1");
    assert!(serde_json::from_value::<FixUserEditBaseParams>(json!({ "finding_id": "f1", "x": 1 })).is_err());
    let base = UserEditBase {
        finding_id: "f1".into(),
        file_path: "src/File.cs".into(),
        content: "class A {}\n".into(),
        sha256: "a".repeat(64),
        byte_len: 11,
    };
    let wire = serde_json::to_value(&base).unwrap();
    assert_eq!(wire["byte_len"], json!(11));
    let back: UserEditBase = serde_json::from_value(wire).unwrap();
    assert_eq!(back, base);

    // `fix.prepareUserDiff` optional instruction: absent stays omitted, present is accepted.
    let absent: FixPrepareUserDiffParams = serde_json::from_value(json!({
        "finding_id": "f1",
        "files": [{ "path": "src/File.cs", "content_after": "new" }]
    }))
    .unwrap();
    assert_eq!(absent.instruction, None);
    let present: FixPrepareUserDiffParams = serde_json::from_value(json!({
        "finding_id": "f1",
        "files": [{ "path": "src/File.cs", "content_after": "new" }],
        "instruction": "System.Text.Json kullan"
    }))
    .unwrap();
    assert_eq!(present.instruction.as_deref(), Some("System.Text.Json kullan"));
}

#[test]
fn round_five_local_ai_discovery_contract() {
    // New error codes (#33).
    let cases = [
        (ErrorCode::AiCliNotFound, "AI_CLI_NOT_FOUND"),
        (ErrorCode::AiCliFailed, "AI_CLI_FAILED"),
        (ErrorCode::AiLocalUnavailable, "AI_LOCAL_UNAVAILABLE"),
        (ErrorCode::AiModelNotFound, "AI_MODEL_NOT_FOUND"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // New vocabularies.
    assert_eq!(
        AiConnectionKind::ALL.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
        vec!["byok", "cli", "local"]
    );
    assert_eq!(
        CliAgentId::ALL.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
        vec!["opencode", "claude", "codex", "gemini"]
    );
    assert_eq!(serde_json::to_value(CliAgentId::Opencode).unwrap(), json!("opencode"));
    assert!("claude".parse::<CliAgentId>().is_ok());
    assert!("cursor".parse::<CliAgentId>().is_err());

    // Discovery DTOs.
    let found = CliAgentInfo {
        id: CliAgentId::Opencode,
        display_name: "opencode".into(),
        found: true,
        binary_path: Some("C:/bin/opencode.exe".into()),
    };
    let missing = CliAgentInfo {
        id: CliAgentId::Codex,
        display_name: "codex".into(),
        found: false,
        binary_path: None,
    };
    assert_eq!(serde_json::to_value(&missing).unwrap().get("binary_path"), None);
    let local = LocalEndpointInfo {
        id: "ollama".into(),
        display_name: "Ollama".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        models: vec!["llama3.2".into()],
    };
    let discovery = AiDiscoveryResult {
        cli_agents: vec![found, missing],
        local_endpoints: vec![local],
    };
    let wire = serde_json::to_value(&discovery).unwrap();
    assert_eq!(wire["cli_agents"][0]["id"], "opencode");
    assert_eq!(wire["cli_agents"][0]["binary_path"], "C:/bin/opencode.exe");
    assert_eq!(wire["cli_agents"][1]["found"], false);
    assert_eq!(wire["local_endpoints"][0]["models"][0], "llama3.2");
    let back: AiDiscoveryResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, discovery);

    // Connect params: closed allowlist + deny_unknown_fields.
    let cli: AiConnectCliParams = serde_json::from_value(json!({ "agent_id": "claude" })).unwrap();
    assert_eq!(cli.agent_id, CliAgentId::Claude);
    assert!(serde_json::from_value::<AiConnectCliParams>(json!({ "agent_id": "cursor" })).is_err());
    assert!(serde_json::from_value::<AiConnectCliParams>(json!({ "agent_id": "claude", "x": 1 })).is_err());
    let local_params: AiConnectLocalParams = serde_json::from_value(json!({
        "base_url": "http://127.0.0.1:11434/v1", "model": "llama3.2"
    }))
    .unwrap();
    assert_eq!(local_params.model, "llama3.2");
    assert!(serde_json::from_value::<AiConnectLocalParams>(json!({
        "base_url": "http://127.0.0.1:11434/v1", "model": "llama3.2", "extra": true
    }))
    .is_err());

    // Additive keyStatus fields: present (null) when disconnected, populated for cli/local.
    let status = AiKeyStatusResult {
        connected: false,
        provider: None,
        connection_kind: None,
        provider_label: None,
        display_name: None,
        model: None,
        base_url: None,
        masked_hint: None,
        connected_at: None,
        last_used_at: None,
    };
    let wire = serde_json::to_value(&status).unwrap();
    assert!(wire.as_object().unwrap().contains_key("connection_kind"));
    assert!(wire.as_object().unwrap().contains_key("provider_label"));
    assert_eq!(wire["connection_kind"], Value::Null);
    let cli_status = AiKeyStatusResult {
        connected: true,
        provider: None,
        connection_kind: Some(AiConnectionKind::Cli),
        provider_label: Some("CLI: opencode (kendi oturumu)".into()),
        display_name: Some("CLI: opencode (kendi oturumu)".into()),
        model: Some("cli-default".into()),
        base_url: None,
        masked_hint: None,
        connected_at: Some("2026-12-22T10:00:00.000Z".into()),
        last_used_at: None,
    };
    let wire = serde_json::to_value(&cli_status).unwrap();
    assert_eq!(wire["connection_kind"], "cli");
    assert_eq!(wire["provider"], Value::Null);
    assert_eq!(wire["masked_hint"], Value::Null);
    assert_eq!(wire["display_name"], wire["provider_label"]);

    // FixPrepareAiResult: provider is nullable, connection_kind + provider_label always present.
    let prepared = FixPrepareAiResult {
        ai_call_id: "c1".into(),
        finding_id: "f1".into(),
        provider: None,
        connection_kind: AiConnectionKind::Local,
        provider_label: "Yerel model — Ollama (veri cihazdan çıkmaz)".into(),
        display_name: "Yerel model — Ollama (veri cihazdan çıkmaz)".into(),
        model: "llama3.2".into(),
        context_hash: "a".repeat(64),
        context_bytes: 10,
        status: "awaiting_approval".into(),
        items: vec![],
        not_sent: vec![],
    };
    let wire = serde_json::to_value(&prepared).unwrap();
    assert_eq!(wire["provider"], Value::Null);
    assert_eq!(wire["connection_kind"], "local");
    assert_eq!(wire["display_name"], wire["provider_label"]);
    let back: FixPrepareAiResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, prepared);
}

#[test]
fn round_six_active_testing_contract() {
    // #11/#12 error codes have stable wire names.
    let cases = [
        (ErrorCode::AuthorizationRequired, "AUTHORIZATION_REQUIRED"),
        (ErrorCode::AuthorizationScopeMismatch, "AUTHORIZATION_SCOPE_MISMATCH"),
        (ErrorCode::ActiveOutOfScope, "ACTIVE_OUT_OF_SCOPE"),
        (ErrorCode::ActiveBudgetExhausted, "ACTIVE_BUDGET_EXHAUSTED"),
        (ErrorCode::ActiveStopped, "ACTIVE_STOPPED"),
        (ErrorCode::ActiveNetwork, "ACTIVE_NETWORK"),
        (ErrorCode::ActiveRunNotFound, "ACTIVE_RUN_NOT_FOUND"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }
    assert_eq!(duyarga_contract::ACTIVE_STATEMENT_VERSION, "duyarga-active-terms-v1");

    // Closed vocabularies.
    assert_eq!(
        ActiveCheckClass::ALL.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        vec![
            "security_headers_config",
            "tls_basics",
            "auth_required_probe",
            "input_reflection_probe"
        ]
    );
    assert!("tls_basics".parse::<ActiveCheckClass>().is_ok());
    assert!("port_scan".parse::<ActiveCheckClass>().is_err());
    assert_eq!(
        ActiveRunStatus::ALL.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        vec!["running", "completed", "stopped", "stopped_out_of_scope", "failed"]
    );
    let status: ActiveRunStatus = "stopped_out_of_scope".parse().unwrap();
    assert_eq!(serde_json::to_value(status).unwrap(), json!("stopped_out_of_scope"));

    // authorization.save params: strict, required flags.
    let save: AuthorizationSaveParams = serde_json::from_value(json!({
        "targets": [{ "origin": "https://staging.example.com", "path_prefix": "/" }],
        "statement_version": "duyarga-active-terms-v1",
        "confirm_ownership": true,
        "confirm_terms": true,
    }))
    .unwrap();
    assert!(save.confirm_ownership && save.confirm_terms);
    assert_eq!(save.targets[0].path_prefix, "/");
    assert!(serde_json::from_value::<AuthorizationSaveParams>(json!({
        "targets": [{ "origin": "https://staging.example.com", "path_prefix": "/", "extra": 1 }],
        "statement_version": "duyarga-active-terms-v1",
        "confirm_ownership": true,
        "confirm_terms": true,
    }))
    .is_err());
    let get: AuthorizationGetParams = serde_json::from_value(json!({ "workspace_id": "ws-1" })).unwrap();
    assert_eq!(get.workspace_id, "ws-1");
    assert!(serde_json::from_value::<AuthorizationGetParams>(json!({})).is_err());

    // run.prepare params: optional fields default to None; unknown rejected.
    let prep: ActiveRunPrepareParams = serde_json::from_value(json!({
        "authorization_id": "auth-1",
        "check_classes": ["security_headers_config", "input_reflection_probe"],
        "budget_requests": 200,
        "rate_limit_per_sec": 5,
    }))
    .unwrap();
    assert_eq!(prep.protected_paths, None);
    assert_eq!(prep.reflection_probes, None);
    assert_eq!(prep.client_request_id, None);
    let prep_full: ActiveRunPrepareParams = serde_json::from_value(json!({
        "authorization_id": "auth-1",
        "check_classes": ["auth_required_probe", "input_reflection_probe"],
        "budget_requests": 200,
        "rate_limit_per_sec": 5,
        "protected_paths": ["/admin"],
        "reflection_probes": [{ "path": "/search", "param": "q" }],
        "client_request_id": "cid-1",
    }))
    .unwrap();
    assert_eq!(prep_full.protected_paths.as_deref(), Some(&["/admin".to_string()][..]));
    assert_eq!(prep_full.reflection_probes.as_ref().unwrap()[0].param, "q");
    assert!(serde_json::from_value::<ActiveRunPrepareParams>(json!({
        "authorization_id": "auth-1",
        "check_classes": ["tls_basics"],
        "budget_requests": 1,
        "rate_limit_per_sec": 1,
        "unexpected": true,
    }))
    .is_err());

    // Authorization + get result.
    let auth = Authorization {
        id: "auth-1".into(),
        workspace_id: "ws-1".into(),
        targets: vec![ActiveTarget { origin: "https://staging.example.com".into(), path_prefix: "/".into() }],
        scope_hash: "a".repeat(64),
        statement_version: "duyarga-active-terms-v1".into(),
        accepted_by: "yerel kullanıcı".into(),
        accepted_at: "2026-12-23T10:00:00.000Z".into(),
    };
    let back: Authorization = serde_json::from_value(serde_json::to_value(&auth).unwrap()).unwrap();
    assert_eq!(back, auth);
    let none = AuthorizationGetResult {
        authorization: None,
        statement_version: "duyarga-active-terms-v1".into(),
    };
    let wire = serde_json::to_value(&none).unwrap();
    assert!(wire.as_object().unwrap().contains_key("authorization"));
    assert_eq!(wire["authorization"], Value::Null);

    // Approval payload + prepare result carry the fixed safety flags.
    let payload = ActiveRunApprovalPayload {
        authorization_id: "auth-1".into(),
        scope_hash: "a".repeat(64),
        targets: auth.targets.clone(),
        check_classes: vec![ActiveCheckClass::SecurityHeadersConfig],
        budget_requests: 200,
        rate_limit_per_sec: 5,
        protected_paths: vec![],
        reflection_probes: vec![],
        statement_version: "duyarga-active-terms-v1".into(),
        accepted_by: "yerel kullanıcı".into(),
        accepted_at: "2026-12-23T10:00:00.000Z".into(),
        statement: "Yıkıcı veya DoS payload gönderilmez.".into(),
        destructive_payloads: false,
        out_of_scope_requests: false,
        includes_plain_http_targets: false,
    };
    let wire = serde_json::to_value(&payload).unwrap();
    assert_eq!(wire["destructive_payloads"], false);
    assert_eq!(wire["out_of_scope_requests"], false);
    assert_eq!(wire["includes_plain_http_targets"], false);
    let prepared = ActiveRunPrepareResult {
        approval_id: "appr-1".into(),
        payload: payload.clone(),
    };
    let back: ActiveRunPrepareResult = serde_json::from_value(serde_json::to_value(&prepared).unwrap()).unwrap();
    assert_eq!(back, prepared);

    // ActiveRun + evidence + finding + detail round-trip.
    let run = ActiveRun {
        id: "run-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        authorization_id: "auth-1".into(),
        scope_hash: "a".repeat(64),
        check_classes: vec![ActiveCheckClass::SecurityHeadersConfig],
        budget_requests: 200,
        rate_limit_per_sec: 5,
        requests_sent: 84,
        findings_count: 1,
        status: ActiveRunStatus::Completed,
        stop_reason: None,
        started_at: "2026-12-23T10:00:00.000Z".into(),
        finished_at: Some("2026-12-23T10:00:42.000Z".into()),
        last_request_summary: Some("GET /api/siparisler → 200".into()),
    };
    let wire = serde_json::to_value(&run).unwrap();
    assert!(wire.get("stop_reason").is_none(), "absent optional field is omitted");
    assert_eq!(wire["rate_limit_per_sec"], 5);
    let stopped = ActiveRun {
        status: ActiveRunStatus::StoppedOutOfScope,
        stop_reason: Some("out_of_scope_redirect".into()),
        ..run.clone()
    };
    assert_eq!(serde_json::to_value(&stopped).unwrap()["stop_reason"], "out_of_scope_redirect");

    let evidence = ActiveEvidence {
        check_class: ActiveCheckClass::TlsBasics,
        method: "TLS".into(),
        url: "https://staging.example.com".into(),
        request_summary: "TLS el sıkışma: staging.example.com:443".into(),
        response_summary: "TLS el sıkışma: TLSv1.2 · bitiş: 2026-12-26".into(),
        reproduction_steps: vec!["1. staging.example.com adresine TLS el sıkışması yapın.".into()],
    };
    let finding = ActiveRunFinding {
        finding_id: "f-1".into(),
        rule_id: "DUY-ACT-010".into(),
        title: "TLS sertifikası 7 gün içinde bitiyor".into(),
        severity: Severity::Medium,
        origin: Origin::Active,
        status: FindingStatus::Open,
        url: "https://staging.example.com".into(),
        evidence: evidence.clone(),
    };
    let detail = ActiveRunDetail {
        run: run.clone(),
        authorization: auth.clone(),
        findings: vec![finding.clone()],
    };
    let back: ActiveRunDetail = serde_json::from_value(serde_json::to_value(&detail).unwrap()).unwrap();
    assert_eq!(back, detail);
    let list = ActiveRunListResult { runs: vec![run.clone()] };
    let wire = serde_json::to_value(&list).unwrap();
    assert_eq!(wire["runs"].as_array().unwrap().len(), 1);
    assert_eq!(
        serde_json::from_value::<ActiveRunIdParams>(json!({ "run_id": "run-1" })).unwrap().run_id,
        "run-1"
    );
    assert_eq!(
        serde_json::from_value::<ActiveRunListParams>(json!({ "session_id": "sess-1" })).unwrap().session_id,
        "sess-1"
    );

    // Location gains the `{url, host}` variant for active findings.
    let location: Location =
        serde_json::from_value(json!({ "url": "https://staging.example.com/app/admin", "host": "staging.example.com" }))
            .unwrap();
    assert_eq!(
        location,
        Location::Active {
            url: "https://staging.example.com/app/admin".into(),
            host: "staging.example.com".into(),
        }
    );
    assert_eq!(location.file_path(), None);
    assert_eq!(location.start_line(), None);
    assert!(matches!(
        serde_json::from_value::<Location>(json!({ "file": "a.cs", "start_line": 1, "end_line": 1 })).unwrap(),
        Location::File { .. }
    ));

    // FindingDetail: active_evidence is optional and omitted when absent.
    let base_detail = || FindingDetail {
        item: FindingListItem {
            finding_id: "f-1".into(),
            origin: Origin::Active,
            title: "t".into(),
            description: "d".into(),
            cwe_id: Some("CWE-693".into()),
            cwe_title: Some("Protection Mechanism Failure".into()),
            severity: Severity::Medium,
            severity_source: Some("active_catalog".into()),
            confidence: Some(Confidence::High),
            location: location.clone(),
            snippet_masked: None,
            status: FindingStatus::Open,
            status_note: None,
            rule_id: Some("DUY-ACT-001".into()),
            rule_pack_version: None,
            category: Some("active".into()),
            fix_guidance: None,
            dependency: None,
            decision_history: vec![],
        },
        why: Some("w".into()),
        fingerprint: "f".repeat(64),
        first_seen_at: "2026-12-23T10:00:00.000Z".into(),
        last_seen_at: "2026-12-23T10:00:00.000Z".into(),
        verified_at: None,
        fixed_at: None,
        first_scan_id: None,
        last_scan_id: None,
        created_at: "2026-12-23T10:00:00.000Z".into(),
        updated_at: "2026-12-23T10:00:00.000Z".into(),
        active_evidence: None,
    };
    let wire = serde_json::to_value(base_detail()).unwrap();
    assert!(wire.get("active_evidence").is_none());
    let with_evidence = FindingDetail {
        active_evidence: Some(evidence.clone()),
        ..base_detail()
    };
    let back: FindingDetail =
        serde_json::from_value(serde_json::to_value(&with_evidence).unwrap()).unwrap();
    assert_eq!(back.active_evidence, Some(evidence.clone()));
    assert_eq!(back.item.location, Location::Active {
        url: "https://staging.example.com/app/admin".into(),
        host: "staging.example.com".into(),
    });

    // ApprovalsDecideResult: active_run_id only on approve(active_run).
    let approval = Approval {
        approval_id: "appr-1".into(),
        session_id: Some("sess-1".into()),
        kind: "active_run".into(),
        subject_type: "active_run".into(),
        subject_id: "run-1".into(),
        status: "executed".into(),
        payload: serde_json::to_value(&payload).unwrap(),
        payload_hash: "h".repeat(64),
        confirmations: None,
        client_request_id: None,
        requested_at: "2026-12-23T10:00:00.000Z".into(),
        decided_at: Some("2026-12-23T10:00:01.000Z".into()),
        decided_by: Some("yerel kullanıcı".into()),
        executed_at: Some("2026-12-23T10:00:01.000Z".into()),
        invalidated_reason: None,
        result: Some(json!({ "active_run_id": "run-1" })),
        generated_test_id: None,
        test_run_id: None,
    };
    let decided = ApprovalsDecideResult {
        approval: approval.clone(),
        active_run_id: None,
        generated_test_id: None,
        test_run_id: None,
        update_id: None,
        git_action_id: None,
        pr_id: None,
        commit_sha: None,
        pr_number: None,
        pr_url: None,
        plan_id: None,
        step_id: None,
        d_status: None,
    };
    assert!(serde_json::to_value(&decided).unwrap().get("active_run_id").is_none());
    let decided = ApprovalsDecideResult {
        approval,
        active_run_id: Some("run-1".into()),
        generated_test_id: None,
        test_run_id: None,
        update_id: None,
        git_action_id: None,
        pr_id: None,
        commit_sha: None,
        pr_number: None,
        pr_url: None,
        plan_id: None,
        step_id: None,
        d_status: None,
    };
    let back: ApprovalsDecideResult =
        serde_json::from_value(serde_json::to_value(&decided).unwrap()).unwrap();
    assert_eq!(back, decided);

    // runtime.stopAll reports stopped active runs as well.
    let stop_all = RuntimeStopAllResult {
        cancelled_scan_ids: vec!["scan-1".into()],
        stopped_active_run_ids: vec!["run-1".into()],
        cancelled_test_run_ids: vec![],
        d_stopped: false,
    };
    let wire = serde_json::to_value(&stop_all).unwrap();
    assert_eq!(wire["stopped_active_run_ids"], json!(["run-1"]));
    // Older payloads without the new field still deserialize.
    let legacy: RuntimeStopAllResult =
        serde_json::from_value(json!({ "cancelled_scan_ids": [] })).unwrap();
    assert!(legacy.stopped_active_run_ids.is_empty());

    // Events: evt.active.progress / evt.active.updated names and payloads.
    assert_eq!(Event::ACTIVE_PROGRESS, "evt.active.progress");
    assert_eq!(Event::ACTIVE_UPDATED, "evt.active.updated");
    let progress = Event::ActiveProgress(ActiveProgressEvent {
        run_id: "run-1".into(),
        requests_sent: 84,
        budget_requests: 200,
        last_request_summary: "GET /api/siparisler → 200".into(),
    });
    assert_eq!(progress.name(), "evt.active.progress");
    let wire = progress.to_json();
    assert_eq!(wire["name"], "evt.active.progress");
    assert_eq!(wire["payload"]["run_id"], "run-1");
    assert_eq!(wire["payload"]["requests_sent"], 84);
    assert_eq!(wire["payload"]["budget_requests"], 200);
    assert_eq!(wire["payload"]["last_request_summary"], "GET /api/siparisler → 200");
    let updated = Event::ActiveUpdated(ActiveUpdatedEvent {
        run_id: "run-1".into(),
        status: ActiveRunStatus::Stopped,
    });
    let wire = updated.to_json();
    assert_eq!(wire["name"], "evt.active.updated");
    assert_eq!(wire["payload"]["status"], "stopped");
}

#[test]
fn round_seven_tests_contract() {
    // Vocabularies: single result model; skipped is its own outcome.
    let frameworks: Vec<&str> = TestFramework::ALL.iter().map(|f| f.as_str()).collect();
    // Round 9 (#17) adds `angular_e2e` and the Playwright runner.
    assert_eq!(frameworks, vec!["dotnet", "angular", "angular_e2e"]);
    let outcomes: Vec<&str> = TestOutcome::ALL.iter().map(|o| o.as_str()).collect();
    assert_eq!(outcomes, vec!["passed", "failed", "skipped"]);
    let statuses: Vec<&str> = TestRunStatus::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(
        statuses,
        vec![
            "running",
            "completed",
            "failed",
            "cancelled",
            "build_failed",
            "runner_missing",
            "unsupported",
            "crashed"
        ]
    );
    let runners: Vec<&str> = TestRunner::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(runners, vec!["xunit", "nunit", "mstest", "vitest", "karma", "playwright", "other"]);
    for outcome in TestOutcome::ALL {
        assert_eq!(serde_json::to_value(outcome).unwrap(), json!(outcome.as_str()));
        assert_eq!(outcome.as_str().parse::<TestOutcome>().unwrap(), *outcome);
    }

    // New error codes and their stable wire strings.
    let cases = [
        (ErrorCode::TestFrameworkUnsupported, "TEST_FRAMEWORK_UNSUPPORTED"),
        (ErrorCode::DotnetSdkNotFound, "DOTNET_SDK_NOT_FOUND"),
        (ErrorCode::KarmaUnsupported, "KARMA_UNSUPPORTED"),
        (ErrorCode::UnsupportedRunner, "UNSUPPORTED_RUNNER"),
        (ErrorCode::NpmDepsMissing, "NPM_DEPS_MISSING"),
        (ErrorCode::NodeNotFound, "NODE_NOT_FOUND"),
        (ErrorCode::RunnerMissing, "RUNNER_MISSING"),
        (ErrorCode::TestRunNotFound, "TEST_RUN_NOT_FOUND"),
        (ErrorCode::TestRunAlreadyRunning, "TEST_RUN_ALREADY_RUNNING"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // TestRun: optional fields are omitted when absent and serialize to the documented names.
    let run = TestRun {
        id: "run-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        framework: TestFramework::Dotnet,
        target: Some("tests/Siparis.Tests/Siparis.Tests.csproj".into()),
        filter: None,
        trigger: None,
        status: TestRunStatus::Completed,
        totals_passed: 38,
        totals_failed: 2,
        totals_skipped: 1,
        totals_total: 41,
        started_at: "2026-12-23T10:00:00.000Z".into(),
        finished_at: Some("2026-12-23T10:00:05.000Z".into()),
        duration_ms: Some(5000),
        error_code: None,
        error_message: None,
    };
    let wire = serde_json::to_value(&run).unwrap();
    assert!(wire.get("filter").is_none());
    assert!(wire.get("error_code").is_none());
    assert_eq!(wire["framework"], "dotnet");
    assert_eq!(wire["status"], "completed");
    assert_eq!(wire["totals_skipped"], 1);
    assert_eq!(wire["duration_ms"], 5000);
    let back: TestRun = serde_json::from_value(wire).unwrap();
    assert_eq!(back, run);

    // TestResultItem: skipped carries its own status; failed carries message + location.
    let failed = TestResultItem {
        id: "res-1".into(),
        run_id: "run-1".into(),
        test_key: "Siparis.Tests.OrderTests.Import_Throws".into(),
        name: "Siparis.Tests.OrderTests.Import_Throws".into(),
        framework: TestFramework::Dotnet,
        status: TestOutcome::Failed,
        duration_ms: Some(12),
        failure_message: Some("Assert.Equal() Failure".into()),
        location_file: Some("tests/Siparis.Tests/OrderTests.cs".into()),
        location_line: Some(42),
        stack_trace: Some("at Siparis.Tests.OrderTests.Import_Throws() in tests/Siparis.Tests/OrderTests.cs:line 42".into()),
        remaining_steps: None,
        screenshot_path: None,
        output_excerpt: None,
        is_generated: None,
    };
    let wire = serde_json::to_value(&failed).unwrap();
    assert_eq!(wire["status"], "failed");
    assert_eq!(wire["location_file"], "tests/Siparis.Tests/OrderTests.cs");
    assert_eq!(wire["location_line"], 42);
    assert!(wire.get("remaining_steps").is_none());
    assert!(wire.get("screenshot_path").is_none());
    let back: TestResultItem = serde_json::from_value(wire).unwrap();
    assert_eq!(back, failed);

    let skipped = TestResultItem {
        id: "res-2".into(),
        run_id: "run-1".into(),
        test_key: "src/app/orders.spec.ts > OrdersComponent > filters".into(),
        name: "filters".into(),
        framework: TestFramework::Angular,
        status: TestOutcome::Skipped,
        duration_ms: None,
        failure_message: None,
        location_file: None,
        location_line: None,
        stack_trace: None,
        remaining_steps: None,
        screenshot_path: None,
        output_excerpt: None,
        is_generated: None,
    };
    assert_eq!(serde_json::to_value(&skipped).unwrap()["status"], "skipped");

    // Discovery result names the supported first set and per-project support/reason.
    let discovery = TestDiscoveryResult {
        supported_frameworks: vec![TestFramework::Dotnet, TestFramework::Angular],
        workspace_kind: WorkspaceKind::Angular,
        projects: vec![TestProjectInfo {
            framework: TestFramework::Angular,
            name: "siparis-app".into(),
            path: "angular.json".into(),
            runner: Some(TestRunner::Karma),
            supported: false,
            reason: Some("KARMA_UNSUPPORTED".into()),
        }],
    };
    let wire = serde_json::to_value(&discovery).unwrap();
    assert_eq!(wire["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(wire["projects"][0]["runner"], "karma");
    assert_eq!(wire["projects"][0]["supported"], false);
    assert_eq!(wire["projects"][0]["reason"], "KARMA_UNSUPPORTED");

    // tests.run params: framework required, target/filter optional, unknown fields rejected.
    let params: TestsRunParams = serde_json::from_value(json!({ "framework": "dotnet" })).unwrap();
    assert_eq!(params.target, None);
    assert_eq!(params.filter, None);
    assert!(serde_json::from_value::<TestsRunParams>(json!({
        "framework": "dotnet", "extra": true
    }))
    .is_err());
    assert!(serde_json::from_value::<TestsRunParams>(json!({ "framework": "rust" })).is_err());

    // History / results shapes.
    let history = TestHistoryResult { items: vec![run.clone()] };
    assert_eq!(serde_json::to_value(&history).unwrap()["items"][0]["id"], "run-1");
    let results = TestResultsResult {
        items: vec![failed.clone()],
        next_cursor: Some("abc".into()),
    };
    let wire = serde_json::to_value(&results).unwrap();
    assert_eq!(wire["items"][0]["test_key"], "Siparis.Tests.OrderTests.Import_Throws");
    assert_eq!(wire["next_cursor"], "abc");
    let detail = TestRunDetail {
        run,
        results: vec![failed, skipped],
    };
    assert_eq!(serde_json::to_value(&detail).unwrap()["results"].as_array().unwrap().len(), 2);

    // runtime.stopAll reports cancelled test runs as well (additive, defaults empty).
    let stop_all = RuntimeStopAllResult {
        cancelled_scan_ids: vec![],
        stopped_active_run_ids: vec![],
        cancelled_test_run_ids: vec!["run-1".into()],
        d_stopped: false,
    };
    assert_eq!(serde_json::to_value(&stop_all).unwrap()["cancelled_test_run_ids"], json!(["run-1"]));
    let legacy: RuntimeStopAllResult =
        serde_json::from_value(json!({ "cancelled_scan_ids": [] })).unwrap();
    assert!(legacy.cancelled_test_run_ids.is_empty());

    // Events: evt.tests.progress / evt.tests.updated names and payloads.
    assert_eq!(Event::TESTS_PROGRESS, "evt.tests.progress");
    assert_eq!(Event::TESTS_UPDATED, "evt.tests.updated");
    let progress = Event::TestsProgress(TestsProgressEvent {
        run_id: "run-1".into(),
        passed: 38,
        failed: 2,
        skipped: 1,
        completed: 40,
        total: 51,
    });
    let wire = progress.to_json();
    assert_eq!(wire["name"], "evt.tests.progress");
    assert_eq!(
        wire["payload"],
        json!({ "run_id": "run-1", "passed": 38, "failed": 2, "skipped": 1, "completed": 40, "total": 51 })
    );
    let updated = Event::TestsUpdated(TestsUpdatedEvent {
        run_id: "run-1".into(),
        status: TestRunStatus::Cancelled,
    });
    let wire = updated.to_json();
    assert_eq!(wire["name"], "evt.tests.updated");
    assert_eq!(wire["payload"], json!({ "run_id": "run-1", "status": "cancelled" }));
}

#[test]
fn round_eight_generated_tests_and_test_fix_contract() {
    // New error codes and their stable wire strings.
    let cases = [
        (ErrorCode::GeneratedTestNotFound, "GENERATED_TEST_NOT_FOUND"),
        (ErrorCode::TestResultNotFound, "TEST_RESULT_NOT_FOUND"),
        (ErrorCode::TargetFileChanged, "TARGET_FILE_CHANGED"),
        (ErrorCode::TestGenerationBadResponse, "TEST_GENERATION_BAD_RESPONSE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // Vocabularies: generation targets and HTTP methods.
    assert_eq!(
        TestGenerationTarget::ALL.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        vec!["dotnet", "angular_e2e"]
    );
    assert_eq!(
        TestHttpMethod::ALL.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
        vec!["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]
    );
    assert_eq!(serde_json::to_value(TestHttpMethod::Post).unwrap(), json!("POST"));
    assert_eq!(serde_json::to_value(TestGenerationTarget::Dotnet).unwrap(), json!("dotnet"));

    // Selection params: optional parts default to absent, unknown fields rejected.
    let selection: TestGenerateSelection = serde_json::from_value(json!({
        "endpoints": [{ "method": "GET", "path": "/api/siparisler", "description": "Sipariş listesi" }],
        "modules": [{ "name": "Siparis.Application/SiparisService" }],
        "project": "tests/Siparis.Tests/Siparis.Tests.csproj",
        "test_env_url": "https://staging.example.com"
    }))
    .unwrap();
    assert_eq!(selection.endpoints.as_ref().unwrap().len(), 1);
    assert_eq!(selection.endpoints.as_ref().unwrap()[0].method, TestHttpMethod::Get);
    assert_eq!(selection.modules.as_ref().unwrap()[0].description, None);
    let wire = serde_json::to_value(&selection).unwrap();
    let back: TestGenerateSelection = serde_json::from_value(wire).unwrap();
    assert_eq!(back, selection);
    let empty: TestGenerateSelection = serde_json::from_value(json!({})).unwrap();
    assert_eq!(empty, TestGenerateSelection::default());
    assert!(serde_json::from_value::<TestEndpointSelection>(json!({ "method": "TRACE", "path": "/x" })).is_err());
    assert!(serde_json::from_value::<TestEndpointSelection>(json!({
        "method": "GET", "path": "/x", "extra": true
    }))
    .is_err());

    let prepare_params: TestsGeneratePrepareParams = serde_json::from_value(json!({
        "target": "dotnet",
        "selection": { "modules": [{ "name": "SiparisService" }] }
    }))
    .unwrap();
    assert_eq!(prepare_params.target, TestGenerationTarget::Dotnet);
    assert_eq!(prepare_params.client_request_id, None);
    assert!(serde_json::from_value::<TestsGeneratePrepareParams>(json!({
        "target": "dotnet", "selection": {}, "extra": true
    }))
    .is_err());

    let write_params: TestsGeneratePrepareWriteParams =
        serde_json::from_value(json!({ "generated_test_id": "gt-1" })).unwrap();
    assert_eq!(write_params.generated_test_id, "gt-1");
    let get_params: TestsGenerateGetParams =
        serde_json::from_value(json!({ "generated_test_id": "gt-1" })).unwrap();
    assert_eq!(get_params.generated_test_id, "gt-1");
    let fix_params: TestsFixPrepareAiParams =
        serde_json::from_value(json!({ "test_result_id": "res-1" })).unwrap();
    assert_eq!(fix_params.test_result_id, "res-1");
    assert!(serde_json::from_value::<TestsFixPrepareAiParams>(json!({ "test_result_id": "r", "x": 1 })).is_err());

    // Generated test proposal DTOs.
    let file = GeneratedTestFile {
        path: "tests/Siparis.Tests/OrderApiTests.cs".into(),
        is_new: true,
        change_type: "add".into(),
        content_sha256: "a".repeat(64),
        diff: "--- a/x\n+++ b/x\n".into(),
        content: Some("public class OrderApiTests {}".into()),
        expectation_changed: false,
    };
    let wire = serde_json::to_value(&file).unwrap();
    assert_eq!(wire["is_new"], true);
    assert_eq!(wire["change_type"], "add");
    assert_eq!(wire["content"], "public class OrderApiTests {}");
    let back: GeneratedTestFile = serde_json::from_value(wire).unwrap();
    assert_eq!(back, file);
    let no_content = GeneratedTestFile { content: None, ..file.clone() };
    assert!(serde_json::to_value(&no_content).unwrap().get("content").is_none());

    let generated = GeneratedTest {
        id: "gt-1".into(),
        session_id: "sess-1".into(),
        target: TestGenerationTarget::Dotnet,
        selection: selection.clone(),
        files: vec![file.clone()],
        state: "proposed".into(),
        approval_id: None,
        snapshot_id: None,
        ai_call_id: Some("call-1".into()),
        run_id: None,
        test_expectation_changed: true,
        expectation_change_files: vec!["tests/Siparis.Tests/OrderTests.cs".into()],
        created_at: "2026-12-24T09:00:00.000Z".into(),
        written_at: None,
    };
    let wire = serde_json::to_value(&generated).unwrap();
    assert_eq!(wire["state"], "proposed");
    assert_eq!(wire["target"], "dotnet");
    assert_eq!(wire["test_expectation_changed"], true);
    let back: GeneratedTest = serde_json::from_value(wire).unwrap();
    assert_eq!(back, generated);

    let write_payload = TestWriteApprovalPayload {
        kind: "test_write".into(),
        generated_test_id: "gt-1".into(),
        target: TestGenerationTarget::Dotnet,
        session_id: "sess-1".into(),
        test_env_url: Some("https://staging.example.com".into()),
        test_project: "tests/Siparis.Tests/Siparis.Tests.csproj".into(),
        files: vec![TestWriteFile {
            path: "tests/Siparis.Tests/OrderApiTests.cs".into(),
            change_type: "add".into(),
            is_new: true,
            content_sha256: "a".repeat(64),
            content: "public class OrderApiTests {}".into(),
            diff: "--- a/x\n+++ b/x\n".into(),
        }],
        run_after_approval: true,
        test_expectation_changed: false,
        expectation_change_files: vec![],
        requires_confirmations: vec![],
        statements: vec!["1 yeni dosya yazılacak; 0 mevcut dosya değiştirilecek.".into()],
        reversibility: "Geri alınabilir".into(),
    };
    let wire = serde_json::to_value(&write_payload).unwrap();
    assert_eq!(wire["kind"], "test_write");
    assert_eq!(wire["run_after_approval"], true);
    assert_eq!(wire["files"][0]["content"], "public class OrderApiTests {}");
    let back: TestWriteApprovalPayload = serde_json::from_value(wire).unwrap();
    assert_eq!(back, write_payload);

    let prepare_result = TestGeneratePrepareResult {
        ai_call_id: "call-1".into(),
        provider: Some(AiProvider::OpenAi),
        connection_kind: AiConnectionKind::Byok,
        provider_label: "OpenAI".into(),
        display_name: "OpenAI".into(),
        model: "gpt-4o-mini".into(),
        context_hash: "b".repeat(64),
        context_bytes: 120,
        status: "awaiting_approval".into(),
        items: vec![],
        not_sent: vec!["projenin geri kalanı".into()],
    };
    let wire = serde_json::to_value(&prepare_result).unwrap();
    assert_eq!(wire["connection_kind"], "byok");
    assert_eq!(wire["provider"], "openai");
    let back: TestGeneratePrepareResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, prepare_result);
    let write_result = TestGeneratePrepareWriteResult {
        approval_id: "ap-1".into(),
        payload_hash: "c".repeat(64),
        payload: write_payload,
    };
    let back: TestGeneratePrepareWriteResult =
        serde_json::from_value(serde_json::to_value(&write_result).unwrap()).unwrap();
    assert_eq!(back, write_result);

    let fix_result = TestFixPrepareAiResult {
        ai_call_id: "call-2".into(),
        test_result_id: "res-1".into(),
        provider: None,
        connection_kind: AiConnectionKind::Cli,
        provider_label: "CLI: opencode (kendi oturumu)".into(),
        display_name: "CLI: opencode (kendi oturumu)".into(),
        model: "cli-default".into(),
        context_hash: "d".repeat(64),
        context_bytes: 200,
        status: "awaiting_approval".into(),
        items: vec![],
        not_sent: vec![],
    };
    let wire = serde_json::to_value(&fix_result).unwrap();
    assert_eq!(wire["provider"], Value::Null);
    assert_eq!(wire["connection_kind"], "cli");
    let back: TestFixPrepareAiResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, fix_result);

    // Additive fields on existing DTOs: optional when absent, carried when present.
    let run = TestRun {
        id: "run-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        framework: TestFramework::Dotnet,
        target: Some("tests/T/T.csproj".into()),
        filter: None,
        trigger: Some("generated_tests".into()),
        status: TestRunStatus::Running,
        totals_passed: 0,
        totals_failed: 0,
        totals_skipped: 0,
        totals_total: 0,
        started_at: "2026-12-24T09:00:00.000Z".into(),
        finished_at: None,
        duration_ms: None,
        error_code: None,
        error_message: None,
    };
    let wire = serde_json::to_value(&run).unwrap();
    assert_eq!(wire["trigger"], "generated_tests");
    let legacy_run: TestRun = serde_json::from_value(json!({
        "id": "run-1", "session_id": "s", "workspace_id": "w", "framework": "dotnet",
        "status": "running", "totals_passed": 0, "totals_failed": 0, "totals_skipped": 0,
        "totals_total": 0, "started_at": "2026-12-24T09:00:00.000Z"
    }))
    .unwrap();
    assert_eq!(legacy_run.trigger, None);

    let result_with_flag = TestResultItem {
        id: "res-1".into(),
        run_id: "run-1".into(),
        test_key: "T.Generated".into(),
        name: "T.Generated".into(),
        framework: TestFramework::Dotnet,
        status: TestOutcome::Passed,
        duration_ms: Some(3),
        failure_message: None,
        location_file: None,
        location_line: None,
        stack_trace: None,
        remaining_steps: None,
        screenshot_path: None,
        output_excerpt: None,
        is_generated: Some(true),
    };
    assert_eq!(serde_json::to_value(&result_with_flag).unwrap()["is_generated"], true);
    let legacy_item: TestResultItem = serde_json::from_value(json!({
        "id": "res-1", "run_id": "run-1", "test_key": "k", "name": "n", "framework": "dotnet",
        "status": "passed"
    }))
    .unwrap();
    assert_eq!(legacy_item.is_generated, None);
    assert!(serde_json::to_value(&legacy_item).unwrap().get("is_generated").is_none());

    let decide = AiDecideResult {
        ai_call_id: "call-1".into(),
        status: "succeeded".into(),
        decision: AiCallDecision::Approve,
        fix_id: None,
        guard_result: Some("ok".into()),
        summary: Some("özet".into()),
        generated_test_id: Some("gt-1".into()),
    };
    let wire = serde_json::to_value(&decide).unwrap();
    assert_eq!(wire["generated_test_id"], "gt-1");
    assert_eq!(serde_json::to_value(&AiDecideResult { generated_test_id: None, ..decide }).unwrap().get("generated_test_id"), None);

    let approval = Approval {
        approval_id: "ap-1".into(),
        session_id: Some("sess-1".into()),
        kind: "test_write".into(),
        subject_type: "generated_test".into(),
        subject_id: "gt-1".into(),
        status: "executed".into(),
        payload: json!({ "kind": "test_write" }),
        payload_hash: "e".repeat(64),
        confirmations: None,
        client_request_id: None,
        requested_at: "2026-12-24T09:00:00.000Z".into(),
        decided_at: Some("2026-12-24T09:00:01.000Z".into()),
        decided_by: Some("yerel kullanıcı".into()),
        executed_at: Some("2026-12-24T09:00:01.000Z".into()),
        invalidated_reason: None,
        result: Some(json!({ "test_run_id": "run-1" })),
        generated_test_id: Some("gt-1".into()),
        test_run_id: Some("run-1".into()),
    };
    let wire = serde_json::to_value(&approval).unwrap();
    assert_eq!(wire["generated_test_id"], "gt-1");
    assert_eq!(wire["test_run_id"], "run-1");
    let back: Approval = serde_json::from_value(wire).unwrap();
    assert_eq!(back, approval);
    let no_new_fields = Approval {
        generated_test_id: None,
        test_run_id: None,
        ..approval.clone()
    };
    assert!(serde_json::to_value(&no_new_fields).unwrap().get("generated_test_id").is_none());
    assert!(serde_json::to_value(&no_new_fields).unwrap().get("test_run_id").is_none());
    let decided = ApprovalsDecideResult {
        approval: approval.clone(),
        active_run_id: None,
        generated_test_id: Some("gt-1".into()),
        test_run_id: Some("run-1".into()),
        update_id: None,
        git_action_id: None,
        pr_id: None,
        commit_sha: None,
        pr_number: None,
        pr_url: None,
        plan_id: None,
        step_id: None,
        d_status: None,
    };
    let wire = serde_json::to_value(&decided).unwrap();
    assert_eq!(wire["generated_test_id"], "gt-1");
    assert_eq!(wire["test_run_id"], "run-1");
    let back: ApprovalsDecideResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, decided);

    // FixDetail additive test-fix fields (always present; null for finding fixes).
    let detail = FixDetail {
        fix_id: "fix-1".into(),
        session_id: "sess-1".into(),
        finding_id: None,
        ai_call_id: Some("call-2".into()),
        approval_id: None,
        origin: "ai_test_fix".into(),
        state: "proposed".into(),
        summary: "Test beklentisini düzelt".into(),
        files: vec![],
        summary_added: 1,
        summary_removed: 1,
        guard_result: "ok".into(),
        touches_tests: true,
        test_expectation_changed: false,
        base_manifest: vec![],
        snapshot_id: None,
        rescan_scan_id: None,
        rescan_outcome: None,
        created_at: "2026-12-24T09:00:00.000Z".into(),
        applied_at: None,
        reverted_at: None,
        invalidated_reason: None,
        own_proposal_text: None,
        root_cause: Some("Beklenen değer güncel değil.".into()),
        test_result_id: Some("res-1".into()),
        rerun_run_id: Some("run-2".into()),
        rerun_outcome: Some("passed".into()),
        rerun_note: None,
        update_id: None,
    };
    let wire = serde_json::to_value(&detail).unwrap();
    assert_eq!(wire["root_cause"], "Beklenen değer güncel değil.");
    assert_eq!(wire["test_result_id"], "res-1");
    assert_eq!(wire["rerun_run_id"], "run-2");
    assert_eq!(wire["rerun_outcome"], "passed");
    assert_eq!(wire["rerun_note"], Value::Null);
    let back: FixDetail = serde_json::from_value(wire).unwrap();
    assert_eq!(back, detail);
}

#[test]
fn round_nine_angular_e2e_contract() {
    // New error codes and their stable wire strings.
    let cases = [
        (ErrorCode::PlaywrightUnavailable, "PLAYWRIGHT_UNAVAILABLE"),
        (ErrorCode::TestScreenshotNotFound, "TEST_SCREENSHOT_NOT_FOUND"),
        (ErrorCode::TestScreenshotTooLarge, "TEST_SCREENSHOT_TOO_LARGE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // Vocabularies: angular_e2e framework and Playwright runner.
    assert_eq!(
        TestFramework::ALL.iter().map(|f| f.as_str()).collect::<Vec<_>>(),
        vec!["dotnet", "angular", "angular_e2e"]
    );
    assert_eq!("angular_e2e".parse::<TestFramework>().unwrap(), TestFramework::AngularE2e);
    assert_eq!(TestFramework::AngularE2e.as_str(), "angular_e2e");
    assert_eq!(
        TestRunner::ALL.iter().map(|r| r.as_str()).collect::<Vec<_>>(),
        vec!["xunit", "nunit", "mstest", "vitest", "karma", "playwright", "other"]
    );
    assert_eq!(serde_json::to_value(TestRunner::Playwright).unwrap(), json!("playwright"));
    assert_eq!(serde_json::to_value(TestFramework::AngularE2e).unwrap(), json!("angular_e2e"));

    // Flow selection + additive selection fields.
    let flow: TestFlowSelection = serde_json::from_value(json!({
        "name": "Sipariş listesi",
        "description": "Giriş yapmış kullanıcı sipariş listesini görür"
    }))
    .unwrap();
    assert_eq!(flow.name, "Sipariş listesi");
    assert!(serde_json::from_value::<TestFlowSelection>(json!({ "name": "x", "description": "y", "extra": 1 })).is_err());

    let selection: TestGenerateSelection = serde_json::from_value(json!({
        "base_url": "https://staging.example.com",
        "flows": [
            { "name": "Sipariş listesi", "description": "Sipariş listesi açılır" },
            { "name": "Sipariş detayı", "description": "Siparişe tıklanır ve detay görülür" }
        ]
    }))
    .unwrap();
    assert_eq!(selection.base_url.as_deref(), Some("https://staging.example.com"));
    assert_eq!(selection.flows.as_ref().unwrap().len(), 2);
    assert_eq!(selection.endpoints, None);
    assert_eq!(selection.modules, None);
    let wire = serde_json::to_value(&selection).unwrap();
    let back: TestGenerateSelection = serde_json::from_value(wire).unwrap();
    assert_eq!(back, selection);
    // .NET selection shape is unchanged and new optional fields stay absent when not sent.
    let dotnet: TestGenerateSelection = serde_json::from_value(json!({
        "modules": [{ "name": "SiparisService" }]
    }))
    .unwrap();
    assert_eq!(dotnet.base_url, None);
    assert_eq!(dotnet.flows, None);
    let wire = serde_json::to_value(&dotnet).unwrap();
    assert!(wire["base_url"].is_null());
    assert!(wire["flows"].is_null());

    let params: TestsGeneratePrepareParams = serde_json::from_value(json!({
        "target": "angular_e2e",
        "selection": { "base_url": "https://staging.example.com", "flows": [{ "name": "A", "description": "B" }] }
    }))
    .unwrap();
    assert_eq!(params.target, TestGenerationTarget::AngularE2e);

    // tests.screenshot params/result.
    let shot_params: TestsScreenshotParams =
        serde_json::from_value(json!({ "test_result_id": "res-1" })).unwrap();
    assert_eq!(shot_params.test_result_id, "res-1");
    assert!(serde_json::from_value::<TestsScreenshotParams>(json!({ "test_result_id": "r", "x": 1 })).is_err());
    let shot = TestScreenshotResult {
        test_result_id: "res-1".into(),
        mime: "image/png".into(),
        data_url: format!("data:image/png;base64,{}", "AAAA"),
        bytes: 3,
    };
    let wire = serde_json::to_value(&shot).unwrap();
    assert_eq!(wire["mime"], "image/png");
    assert_eq!(wire["bytes"], 3);
    assert!(wire["data_url"].as_str().unwrap().starts_with("data:image/png;base64,"));
    let back: TestScreenshotResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, shot);

    // TestRun carries angular_e2e; TestResultItem keeps the e2e evidence fields.
    let run = TestRun {
        id: "run-e2e".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        framework: TestFramework::AngularE2e,
        target: Some("playwright.config.ts".into()),
        filter: None,
        trigger: Some("generated_tests".into()),
        status: TestRunStatus::Completed,
        totals_passed: 1,
        totals_failed: 1,
        totals_skipped: 1,
        totals_total: 3,
        started_at: "2026-12-24T09:00:00.000Z".into(),
        finished_at: Some("2026-12-24T09:00:05.000Z".into()),
        duration_ms: Some(5000),
        error_code: None,
        error_message: None,
    };
    let wire = serde_json::to_value(&run).unwrap();
    assert_eq!(wire["framework"], "angular_e2e");
    let back: TestRun = serde_json::from_value(wire).unwrap();
    assert_eq!(back, run);
    let result = TestResultItem {
        id: "res-e2e".into(),
        run_id: "run-e2e".into(),
        test_key: "e2e/orders.spec.ts > Sipariş listesi".into(),
        name: "Sipariş listesi".into(),
        framework: TestFramework::AngularE2e,
        status: TestOutcome::Failed,
        duration_ms: Some(1200),
        failure_message: Some("expect(locator).toBeVisible() failed".into()),
        location_file: Some("e2e/orders.spec.ts".into()),
        location_line: Some(12),
        stack_trace: Some("Error: ...".into()),
        remaining_steps: Some(vec!["formu doldur".into(), "gönder".into()]),
        screenshot_path: Some("shots/0123456789abcdef.png".into()),
        output_excerpt: Some("stdout tail".into()),
        is_generated: Some(true),
    };
    let wire = serde_json::to_value(&result).unwrap();
    assert_eq!(wire["framework"], "angular_e2e");
    assert_eq!(wire["remaining_steps"], json!(["formu doldur", "gönder"]));
    assert_eq!(wire["screenshot_path"], "shots/0123456789abcdef.png");
    assert_eq!(wire["output_excerpt"], "stdout tail");
    let back: TestResultItem = serde_json::from_value(wire).unwrap();
    assert_eq!(back, result);
}

#[test]
fn round_ten_packages_contract() {
    // New error codes and their stable wire strings (#18/#19/#20).
    let cases = [
        (ErrorCode::InventoryNotFound, "INVENTORY_NOT_FOUND"),
        (ErrorCode::UpdateNotFound, "UPDATE_NOT_FOUND"),
        (ErrorCode::UpdateInvalidState, "UPDATE_INVALID_STATE"),
        (ErrorCode::UpdateRevertConflict, "UPDATE_REVERT_CONFLICT"),
        (ErrorCode::UpdateFixNotApplicable, "UPDATE_FIX_NOT_APPLICABLE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // Params validate strictly.
    let refresh: PackagesInventoryRefreshParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(refresh.session_id, None);
    let refresh: PackagesInventoryRefreshParams =
        serde_json::from_value(json!({ "session_id": "sess-1" })).unwrap();
    assert_eq!(refresh.session_id.as_deref(), Some("sess-1"));
    assert!(serde_json::from_value::<PackagesInventoryRefreshParams>(json!({ "extra": 1 })).is_err());
    let latest: PackagesInventoryLatestParams = serde_json::from_value(json!({ "session_id": "s" })).unwrap();
    assert_eq!(latest.session_id.as_deref(), Some("s"));
    let prepare: PackagesPrepareUpdateParams = serde_json::from_value(json!({
        "inventory_id": "inv-1",
        "items": [{ "inventory_item_id": "item-1", "to_version": "13.0.3" }]
    }))
    .unwrap();
    assert_eq!(prepare.items.len(), 1);
    assert_eq!(prepare.items[0].to_version, "13.0.3");
    assert!(serde_json::from_value::<PackagesPrepareUpdateParams>(json!({
        "inventory_id": "inv-1",
        "items": [{ "inventory_item_id": "item-1", "to_version": "13.0.3", "extra": true }]
    }))
    .is_err());
    let fix_ai: PackagesFixPrepareAiParams = serde_json::from_value(json!({ "update_id": "u-1" })).unwrap();
    assert_eq!(fix_ai.update_id, "u-1");
    let get: PackagesInventoryGetParams = serde_json::from_value(json!({ "inventory_id": "inv-1" })).unwrap();
    assert_eq!(get.inventory_id, "inv-1");
    let upd: PackagesUpdateIdParams = serde_json::from_value(json!({ "update_id": "u-1" })).unwrap();
    assert_eq!(upd.update_id, "u-1");

    // Advisory: unknown KEV/EPSS stay null/nullable; optional fields are omitted when absent.
    let advisory = PackageAdvisory {
        id: "adv-1".into(),
        osv_id: "GHSA-xxxx-yyyy-zzzz".into(),
        aliases: vec!["CVE-2020-8203".into()],
        cve_ids: vec!["CVE-2020-8203".into()],
        summary: Some("Prototype pollution".into()),
        severity: "high".into(),
        severity_source: Some("cvss_v3".into()),
        cvss_score: Some(7.4),
        cvss_vector: Some("CVSS:3.1/AV:N".into()),
        kev: None,
        kev_due_date: None,
        epss_score: None,
        epss_percentile: None,
        fixed_versions: vec!["4.17.19".into()],
        kb_snapshot_version: "2026.12.21".into(),
        knowledge: "partial".into(),
    };
    let wire = serde_json::to_value(&advisory).unwrap();
    assert_eq!(wire["kev"], Value::Null);
    assert!(wire.get("epss_score").is_none(), "absent epss is omitted");
    assert!(wire.get("kev_due_date").is_none());
    let back: PackageAdvisory = serde_json::from_value(wire).unwrap();
    assert_eq!(back, advisory);

    // Inventory + item round trip.
    let item = InventoryItem {
        id: "item-1".into(),
        ecosystem: "nuget".into(),
        name: "Newtonsoft.Json".into(),
        installed_version: Some("12.0.3".into()),
        requested_range: Some("12.0.3".into()),
        is_direct: true,
        is_dev: false,
        latest_version: Some("13.0.3".into()),
        latest_source: "registry".into(),
        proposed_version: Some("13.0.3".into()),
        update_type: "major".into(),
        is_outdated: true,
        advisory_count: 1,
        source_file: Some("src/Api/Api.csproj".into()),
        dependency_kind: Some("package_reference".into()),
        knowledge: "known".into(),
        advisories: vec![advisory.clone()],
    };
    let inventory = PackageInventory {
        id: "inv-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        state: "complete".into(),
        dotnet_tfm: vec![PackageTfms {
            project: "src/Api/Api.csproj".into(),
            tfms: vec!["net10.0".into()],
        }],
        dotnet_sdk: PackageDotnetSdk {
            global_json_pin: Some("10.0.405".into()),
            installed_sdks: vec!["10.0.405 [C:\\Program Files\\dotnet\\sdk]".into()],
            installed_runtimes: vec!["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]".into()],
        },
        sdk_guidance: SdkGuidance {
            status: "ok".into(),
            message: "SDK hazır".into(),
            guidance: None,
        },
        angular_version: Some("22.1.0".into()),
        lockfiles: vec!["package-lock.json".into()],
        summary: PackageInventorySummary {
            total_items: 1,
            vuln_items: 1,
            outdated_items: 1,
        },
        created_at: "2026-12-28T10:00:00.000Z".into(),
        items: vec![item.clone()],
    };
    let wire = serde_json::to_value(&inventory).unwrap();
    assert!(wire["dotnet_sdk"].get("global_json_pin").is_some());
    assert!(wire["sdk_guidance"].get("guidance").is_none());
    assert_eq!(wire["items"][0]["latest_source"], "registry");
    let back: PackageInventory = serde_json::from_value(wire).unwrap();
    assert_eq!(back, inventory);
    let latest = InventoryLatestResult { inventory: None };
    assert_eq!(serde_json::to_value(&latest).unwrap(), json!({ "inventory": null }));
    let got = InventoryGetResult {
        inventory: inventory.clone(),
    };
    assert_eq!(serde_json::to_value(&got).unwrap()["inventory"]["id"], "inv-1");
    let refreshed = InventoryRefreshResult {
        inventory: inventory.clone(),
    };
    assert_eq!(serde_json::to_value(&refreshed).unwrap()["inventory"]["state"], "complete");

    // Prepare update payload + result.
    let payload = PackageUpdateApprovalPayload {
        update_id: "upd-1".into(),
        inventory_id: "inv-1".into(),
        items: vec![PackageUpdatePlanItem {
            inventory_item_id: "item-1".into(),
            package: "Newtonsoft.Json".into(),
            ecosystem: "nuget".into(),
            from_version: "12.0.3".into(),
            to_version: "13.0.3".into(),
            update_type: "major".into(),
        }],
        files: vec![PackageUpdatePlanFile {
            path: "src/Api/Api.csproj".into(),
            change_type: "modify".into(),
        }],
        has_major: true,
        steps: vec!["Geri dönüş noktası".into()],
        reversibility_note: "Geri alınabilir".into(),
        statements: vec!["Yalnız onaylanan dosyalar değişir".into()],
    };
    let prepared = PackageUpdatePrepareResult {
        approval_id: "ap-1".into(),
        payload_hash: "c".repeat(64),
        payload: payload.clone(),
    };
    let wire = serde_json::to_value(&prepared).unwrap();
    assert_eq!(wire["payload"]["has_major"], true);
    let back: PackageUpdatePrepareResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, prepared);

    // Stored update DTO + optional fields are omitted when absent.
    let update = PackageUpdate {
        id: "upd-1".into(),
        inventory_id: "inv-1".into(),
        session_id: "sess-1".into(),
        state: "unverified".into(),
        has_major: true,
        items: vec![PackageUpdateItem {
            item_id: Some("item-1".into()),
            package: "Newtonsoft.Json".into(),
            ecosystem: "nuget".into(),
            from_version: "12.0.3".into(),
            to_version: "13.0.3".into(),
            update_type: "major".into(),
        }],
        files: vec![PackageUpdateFile {
            path: "src/Api/Api.csproj".into(),
            change_type: "modify".into(),
            before_sha256: Some("a".repeat(64)),
            after_sha256: Some("b".repeat(64)),
        }],
        steps: vec![PackageUpdateStep {
            step: "build".into(),
            status: "failed".into(),
            message: Some("error CS0246".into()),
        }],
        diff: Some("--- a/src/Api/Api.csproj\n+++ b/src/Api/Api.csproj\n".into()),
        build_ok: Some(false),
        test_summary: Some(PackageUpdateTestSummary {
            passed: 1,
            failed: 1,
            skipped: 0,
            total: 2,
        }),
        error_message: Some("error CS0246".into()),
        guidance: Some("Güncellemeyi geri alın.".into()),
        fix_id: Some("fix-1".into()),
        created_at: "2026-12-28T10:00:00.000Z".into(),
        started_at: Some("2026-12-28T10:00:01.000Z".into()),
        finished_at: Some("2026-12-28T10:00:05.000Z".into()),
        reverted_at: None,
    };
    let wire = serde_json::to_value(&update).unwrap();
    assert!(wire.get("reverted_at").is_none());
    assert_eq!(wire["steps"][0]["status"], "failed");
    let back: PackageUpdate = serde_json::from_value(wire).unwrap();
    assert_eq!(back, update);
    let minimal = PackageUpdate {
        diff: None,
        build_ok: None,
        test_summary: None,
        error_message: None,
        guidance: None,
        fix_id: None,
        started_at: None,
        finished_at: None,
        reverted_at: None,
        ..update.clone()
    };
    let wire = serde_json::to_value(&minimal).unwrap();
    for absent in [
        "diff",
        "build_ok",
        "test_summary",
        "error_message",
        "guidance",
        "fix_id",
        "started_at",
        "finished_at",
        "reverted_at",
    ] {
        assert!(wire.get(absent).is_none(), "{absent} omitted when absent");
    }

    // E-13-shaped prepareAi result for update fix.
    let prepare_ai = UpdateFixPrepareAiResult {
        ai_call_id: "call-1".into(),
        update_id: "upd-1".into(),
        provider: Some(AiProvider::OpenAi),
        connection_kind: AiConnectionKind::Byok,
        provider_label: "OpenAI".into(),
        display_name: "OpenAI".into(),
        model: "gpt-4o-mini".into(),
        context_hash: "d".repeat(64),
        context_bytes: 1234,
        status: "awaiting_approval".into(),
        items: vec![AiContextItem {
            key: "instruction".into(),
            label: "Talimat".into(),
            kind: "system".into(),
            bytes: 100,
            sha256: "e".repeat(64),
            preview: "Sen Duyarga…".into(),
            truncated: false,
        }],
        not_sent: vec!["projenin geri kalanı".into()],
    };
    let wire = serde_json::to_value(&prepare_ai).unwrap();
    assert_eq!(wire["update_id"], "upd-1");
    assert_eq!(wire["connection_kind"], "byok");
    let back: UpdateFixPrepareAiResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, prepare_ai);

    // Additive approval/fix fields.
    let confirm = ApprovalConfirmations {
        major_ack: Some(true),
        ..ApprovalConfirmations::default()
    };
    assert_eq!(serde_json::to_value(&confirm).unwrap(), json!({ "major_ack": true }));
    assert!(!confirm.is_empty());
    assert!(ApprovalConfirmations::default().is_empty());
    let detail = FixDetail {
        fix_id: "fix-1".into(),
        session_id: "sess-1".into(),
        finding_id: None,
        ai_call_id: Some("call-1".into()),
        approval_id: None,
        origin: "ai_update_fix".into(),
        state: "proposed".into(),
        summary: "Derleme hatasını düzelt".into(),
        files: vec![],
        summary_added: 1,
        summary_removed: 1,
        guard_result: "ok".into(),
        touches_tests: false,
        test_expectation_changed: false,
        base_manifest: vec![],
        snapshot_id: None,
        rescan_scan_id: None,
        rescan_outcome: None,
        created_at: "2026-12-28T10:00:00.000Z".into(),
        applied_at: None,
        reverted_at: None,
        invalidated_reason: None,
        own_proposal_text: None,
        root_cause: Some("API değişti.".into()),
        test_result_id: None,
        rerun_run_id: None,
        rerun_outcome: None,
        rerun_note: None,
        update_id: Some("upd-1".into()),
    };
    let wire = serde_json::to_value(&detail).unwrap();
    assert_eq!(wire["update_id"], "upd-1");
    let back: FixDetail = serde_json::from_value(wire).unwrap();
    assert_eq!(back, detail);
    let decided = ApprovalsDecideResult {
        approval: Approval {
            approval_id: "ap-1".into(),
            session_id: Some("sess-1".into()),
            kind: "package_update".into(),
            subject_type: "update".into(),
            subject_id: "upd-1".into(),
            status: "approved".into(),
            payload: json!({ "update_id": "upd-1" }),
            payload_hash: "f".repeat(64),
            confirmations: Some(ApprovalConfirmations::default()),
            client_request_id: None,
            requested_at: "2026-12-28T10:00:00.000Z".into(),
            decided_at: Some("2026-12-28T10:00:01.000Z".into()),
            decided_by: Some("yerel kullanıcı".into()),
            executed_at: None,
            invalidated_reason: None,
            result: None,
            generated_test_id: None,
            test_run_id: None,
        },
        active_run_id: None,
        generated_test_id: None,
        test_run_id: None,
        update_id: Some("upd-1".into()),
        git_action_id: None,
        pr_id: None,
        commit_sha: None,
        pr_number: None,
        pr_url: None,
        plan_id: None,
        step_id: None,
        d_status: None,
    };
    let wire = serde_json::to_value(&decided).unwrap();
    assert_eq!(wire["update_id"], "upd-1");
    let back: ApprovalsDecideResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, decided);

    // Events: evt.packages.updated {inventory_id} and evt.packages.progress.
    assert_eq!(Event::PACKAGES_UPDATED, "evt.packages.updated");
    let updated = Event::PackagesUpdated(PackagesUpdatedEvent {
        inventory_id: "inv-1".into(),
    });
    assert_eq!(updated.name(), "evt.packages.updated");
    assert_eq!(updated.payload(), json!({ "inventory_id": "inv-1" }));
    let progress = Event::PackagesProgress(PackagesProgressEvent {
        update_id: "upd-1".into(),
        step: "build".into(),
        status: "running".into(),
        inventory_id: "inv-1".into(),
    });
    assert_eq!(progress.name(), "evt.packages.progress");
    assert_eq!(
        progress.payload(),
        json!({ "update_id": "upd-1", "step": "build", "status": "running", "inventory_id": "inv-1" })
    );
}

#[test]
fn round_eleven_git_ci_autoplan_contract() {
    // New error codes and their stable wire strings (#21/#22/#23).
    let cases = [
        (ErrorCode::GithubNotConnected, "GITHUB_NOT_CONNECTED"),
        (ErrorCode::GithubAuthFailed, "GITHUB_AUTH_FAILED"),
        (ErrorCode::GithubAppNotConfigured, "GITHUB_APP_NOT_CONFIGURED"),
        (ErrorCode::GithubApiError, "GITHUB_API_ERROR"),
        (ErrorCode::GithubProtectedBranch, "GITHUB_PROTECTED_BRANCH"),
        (ErrorCode::GithubPrExists, "GITHUB_PR_EXISTS"),
        (ErrorCode::NotAGitRepo, "NOT_A_GIT_REPO"),
        (ErrorCode::GitBranchInvalid, "GIT_BRANCH_INVALID"),
        (ErrorCode::GitCommitFailed, "GIT_COMMIT_FAILED"),
        (ErrorCode::GitPushFailed, "GIT_PUSH_FAILED"),
        (ErrorCode::GitNothingToCommit, "GIT_NOTHING_TO_COMMIT"),
        (ErrorCode::GitActionFailed, "GIT_ACTION_FAILED"),
        (ErrorCode::AutoSelectDisabled, "AUTO_SELECT_DISABLED"),
        (ErrorCode::AutoPlanNotFound, "AUTO_PLAN_NOT_FOUND"),
        (ErrorCode::AutoPlanInvalidState, "AUTO_PLAN_INVALID_STATE"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // Params parse strictly and validate required fields.
    let status_params: GitStatusParams = serde_json::from_value(json!({ "workspace_id": "ws-1" })).unwrap();
    assert_eq!(status_params.workspace_id, "ws-1");
    assert!(serde_json::from_value::<GitStatusParams>(json!({ "workspace_id": "ws-1", "extra": 1 })).is_err());
    let commit_params: GitPrepareCommitParams =
        serde_json::from_value(json!({ "files": ["a.cs", "b.cs"], "message": "fix: x" })).unwrap();
    assert_eq!(commit_params.files, vec!["a.cs".to_string(), "b.cs".to_string()]);
    assert_eq!(commit_params.session_id, None);
    assert!(serde_json::from_value::<GitPrepareCommitParams>(json!({ "files": ["a.cs"] })).is_err());
    assert!(serde_json::from_value::<GitPreparePrParams>(json!({ "title": "t", "body": "b" })).is_err());
    let pr_params: GitPreparePrParams = serde_json::from_value(json!({
        "title": "fix", "body": "body", "include_evidence": true, "session_id": "sess-1"
    }))
    .unwrap();
    assert!(pr_params.include_evidence);
    assert_eq!(pr_params.session_id.as_deref(), Some("sess-1"));
    let pat: GitAuthSetPatParams =
        serde_json::from_value(json!({ "token": "github_pat_test" })).unwrap();
    assert_eq!(pat.token, "github_pat_test");
    let gen: AutoPlanGenerateParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(gen.session_id, None);
    let edit: AutoPlanEditStepParams = serde_json::from_value(json!({
        "step_id": "step-1", "params": { "message": "fix: new" }
    }))
    .unwrap();
    assert_eq!(edit.params.message.as_deref(), Some("fix: new"));
    assert!(serde_json::from_value::<AutoPlanEditStepParams>(json!({
        "step_id": "step-1", "params": { "bogus": true }
    }))
    .is_err());

    // git.status DTO with nested remote / changes / diff summary.
    let remote = GitRemote {
        name: Some("origin".into()),
        url_sanitized: Some("https://github.com/acme/app".into()),
        kind: GitRemoteKind::Github,
        owner: Some("acme".into()),
        repo: Some("app".into()),
        host: Some("github.com".into()),
    };
    let status = GitStatus {
        is_repo: true,
        workspace_id: "ws-1".into(),
        remote: remote.clone(),
        branch: Some("main".into()),
        default_branch: Some("main".into()),
        is_protected_branch: Some(true),
        changes: vec![GitChange {
            path: "src/App.cs".into(),
            status: GitChangeStatus::Modified,
            added: Some(3),
            removed: Some(1),
        }],
        diff_summary: Some(GitDiffSummary {
            files_changed: 1,
            added: 3,
            removed: 1,
        }),
        suggested_commit_message: Some("chore: Duyarga değişiklikleri".into()),
        github_connected: false,
        auto_select_enabled: false,
        blocked_reason: Some("github_not_connected".into()),
    };
    let wire = serde_json::to_value(&status).unwrap();
    assert_eq!(wire["remote"]["kind"], "github");
    assert_eq!(wire["changes"][0]["status"], "modified");
    assert_eq!(wire["is_protected_branch"], true);
    let back: GitStatus = serde_json::from_value(wire).unwrap();
    assert_eq!(back, status);

    // Auth / device-flow DTOs.
    let auth = GitAuthStatus {
        connected: true,
        method: Some(GitAuthMethod::Pat),
        login: Some("octo".into()),
        app_configured: false,
    };
    assert_eq!(serde_json::to_value(&auth).unwrap()["method"], "pat");
    let start = DeviceFlowStart {
        user_code: "ABCD-1234".into(),
        verification_uri: "https://github.com/login/device".into(),
        expires_in: 900,
        interval: 5,
    };
    let back: DeviceFlowStart = serde_json::from_value(serde_json::to_value(&start).unwrap()).unwrap();
    assert_eq!(back, start);
    let poll = DeviceFlowPoll {
        state: DeviceFlowState::SlowDown,
        login: None,
        error_code: Some("slow_down".into()),
    };
    let wire = serde_json::to_value(&poll).unwrap();
    assert_eq!(wire["state"], "slow_down");
    assert!(wire.get("login").is_none());
    let poll: DeviceFlowPoll = serde_json::from_value(wire).unwrap();
    assert_eq!(poll.state, DeviceFlowState::SlowDown);

    // Approval payloads + prepare result.
    let branch_payload = GitBranchApprovalPayload {
        kind: "git_branch_create".into(),
        workspace_id: "ws-1".into(),
        workspace_name: "App".into(),
        session_id: "sess-1".into(),
        name: "feature/x".into(),
        from_branch: "main".into(),
        remote: remote.clone(),
        statements: vec!["stmt".into()],
    };
    assert_eq!(serde_json::to_value(&branch_payload).unwrap()["kind"], "git_branch_create");
    let commit_payload = GitCommitApprovalPayload {
        kind: "git_commit".into(),
        workspace_id: "ws-1".into(),
        workspace_name: "App".into(),
        session_id: "sess-1".into(),
        files: vec!["a.cs".into()],
        changes: status.changes.clone(),
        branch: "feature/x".into(),
        message: "fix(guvenlik): XSS (CWE-79)".into(),
        remote: remote.clone(),
        diff_summary: GitDiffSummary {
            files_changed: 1,
            added: 3,
            removed: 1,
        },
        statements: vec!["stmt".into()],
    };
    let back: GitCommitApprovalPayload =
        serde_json::from_value(serde_json::to_value(&commit_payload).unwrap()).unwrap();
    assert_eq!(back, commit_payload);
    let push_payload = GitPushApprovalPayload {
        kind: "git_push".into(),
        workspace_id: "ws-1".into(),
        workspace_name: "App".into(),
        session_id: "sess-1".into(),
        branch: "feature/x".into(),
        remote: remote.clone(),
        commit_sha: "0123456789abcdef0123456789abcdef01234567".into(),
        commit_subject: "fix: x".into(),
        statements: vec!["stmt".into()],
    };
    assert_eq!(serde_json::to_value(&push_payload).unwrap()["kind"], "git_push");
    let pr_payload = GitPrApprovalPayload {
        kind: "git_pr_create".into(),
        workspace_id: "ws-1".into(),
        workspace_name: "App".into(),
        session_id: "sess-1".into(),
        title: "fix: x".into(),
        body: "body".into(),
        head: "feature/x".into(),
        base: "main".into(),
        remote,
        files: vec!["a.cs".into()],
        commit_sha: "0123456789abcdef0123456789abcdef01234567".into(),
        include_evidence: true,
        evidence_summary: Some("# Rapor".into()),
        statements: vec!["stmt".into()],
    };
    let back: GitPrApprovalPayload =
        serde_json::from_value(serde_json::to_value(&pr_payload).unwrap()).unwrap();
    assert_eq!(back, pr_payload);
    let prepare = GitPrepareResult {
        approval_id: "ap-1".into(),
        payload_hash: "f".repeat(64),
        payload: serde_json::to_value(&commit_payload).unwrap(),
    };
    let wire = serde_json::to_value(&prepare).unwrap();
    assert_eq!(wire["approval_id"], "ap-1");
    assert_eq!(wire["payload"]["kind"], "git_commit");

    // GitAction + CI summary + PullRequestRecord.
    let action = GitAction {
        id: "ga-1".into(),
        session_id: "sess-1".into(),
        kind: GitActionKind::Commit,
        status: GitActionStatus::Succeeded,
        files: Some(vec!["a.cs".into()]),
        branch: Some("feature/x".into()),
        remote: Some("origin".into()),
        commit_sha: Some("abc1234".into()),
        pr_number: None,
        pr_url: None,
        output_summary: Some("stdout: ok".into()),
        error_code: None,
        error_message: None,
        started_at: "2026-12-28T10:00:00.000Z".into(),
        finished_at: Some("2026-12-28T10:00:01.000Z".into()),
    };
    let wire = serde_json::to_value(&action).unwrap();
    assert_eq!(wire["kind"], "commit");
    assert_eq!(wire["status"], "succeeded");
    assert!(wire.get("pr_number").is_none());
    let back: GitAction = serde_json::from_value(wire).unwrap();
    assert_eq!(back, action);

    let summary = CiSummary {
        overall: CiStatus::Failed,
        failed_step_name: Some("test".into()),
        failed_step_url: Some("https://github.com/acme/app/runs/1".into()),
        failed_step_summary: Some("2 tests failed".into()),
        checks: vec![CiCheck {
            name: "test".into(),
            status: Some("completed".into()),
            conclusion: Some("failure".into()),
            url: Some("https://github.com/acme/app/runs/1".into()),
        }],
        error: None,
    };
    let pr = PullRequestRecord {
        id: "pr-1".into(),
        workspace_id: "ws-1".into(),
        session_id: "sess-1".into(),
        number: 7,
        url: "https://github.com/acme/app/pull/7".into(),
        title: "fix: x".into(),
        head_branch: "feature/x".into(),
        base_branch: "main".into(),
        state: "open".into(),
        last_ci_status: CiStatus::Failed,
        last_ci_checked_at: Some("2026-12-28T10:05:00.000Z".into()),
        last_ci_summary: Some(summary),
    };
    let wire = serde_json::to_value(&pr).unwrap();
    assert_eq!(wire["number"], 7);
    assert_eq!(wire["last_ci_status"], "failed");
    assert_eq!(wire["last_ci_summary"]["failed_step_name"], "test");
    let back: PullRequestRecord = serde_json::from_value(wire).unwrap();
    assert_eq!(back, pr);

    // AutoPlan + AutoPlanStep + prepareStep result.
    let step = AutoPlanStep {
        id: "step-1".into(),
        ord: 1,
        kind: AutoPlanStepKind::BranchCreate,
        params: AutoPlanStepParams {
            branch: Some("duzeltme/duy-001-xss".into()),
            ..Default::default()
        },
        params_edited: false,
        state: AutoPlanStepState::AwaitingApproval,
        approval_id: None,
        git_action_id: None,
        error_message: None,
        result_summary: None,
    };
    let plan = AutoPlan {
        id: "plan-1".into(),
        session_id: "sess-1".into(),
        workspace_id: "ws-1".into(),
        state: AutoPlanState::Proposed,
        base_head_sha: "abc1234".into(),
        created_at: "2026-12-28T10:00:00.000Z".into(),
        closed_at: None,
        close_reason: None,
        steps: vec![step.clone()],
    };
    let wire = serde_json::to_value(&plan).unwrap();
    assert_eq!(wire["state"], "proposed");
    assert_eq!(wire["steps"][0]["kind"], "branch_create");
    assert_eq!(wire["steps"][0]["state"], "awaiting_approval");
    let back: AutoPlan = serde_json::from_value(wire).unwrap();
    assert_eq!(back, plan);
    let prepared = AutoPlanPrepareStepResult {
        approval_id: "ap-2".into(),
        step_id: "step-1".into(),
        plan_id: "plan-1".into(),
        kind: AutoPlanStepKind::BranchCreate,
        payload_hash: "a".repeat(64),
        payload: serde_json::to_value(&branch_payload).unwrap(),
    };
    let wire = serde_json::to_value(&prepared).unwrap();
    assert_eq!(wire["kind"], "branch_create");
    assert_eq!(wire["payload"]["statements"][0], "stmt");

    // ApprovalsDecideResult additive git fields are omitted when absent.
    let decided = ApprovalsDecideResult {
        approval: Approval {
            approval_id: "ap-3".into(),
            session_id: Some("sess-1".into()),
            kind: "git_push".into(),
            subject_type: "workspace".into(),
            subject_id: "ws-1".into(),
            status: "executed".into(),
            payload: serde_json::to_value(&push_payload).unwrap(),
            payload_hash: "b".repeat(64),
            confirmations: None,
            client_request_id: None,
            requested_at: "2026-12-28T10:00:00.000Z".into(),
            decided_at: Some("2026-12-28T10:00:01.000Z".into()),
            decided_by: Some("yerel kullanıcı".into()),
            executed_at: Some("2026-12-28T10:00:02.000Z".into()),
            invalidated_reason: None,
            result: Some(serde_json::to_value(&action).unwrap()),
            generated_test_id: None,
            test_run_id: None,
        },
        active_run_id: None,
        generated_test_id: None,
        test_run_id: None,
        update_id: None,
        git_action_id: Some("ga-1".into()),
        pr_id: None,
        commit_sha: Some("abc1234".into()),
        pr_number: None,
        pr_url: None,
        plan_id: None,
        step_id: None,
        d_status: None,
    };
    let wire = serde_json::to_value(&decided).unwrap();
    assert_eq!(wire["git_action_id"], "ga-1");
    assert_eq!(wire["commit_sha"], "abc1234");
    assert!(wire.get("pr_id").is_none());
    assert!(wire.get("plan_id").is_none());
    let back: ApprovalsDecideResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, decided);

    // Events: evt.git.updated, evt.ci.updated, evt.autoPlan.updated.
    assert_eq!(Event::GIT_UPDATED, "evt.git.updated");
    assert_eq!(Event::CI_UPDATED, "evt.ci.updated");
    assert_eq!(Event::AUTOPLAN_UPDATED, "evt.autoPlan.updated");
    let git_event = Event::GitUpdated(GitUpdatedEvent {
        workspace_id: "ws-1".into(),
    });
    assert_eq!(git_event.name(), "evt.git.updated");
    assert_eq!(git_event.payload(), json!({ "workspace_id": "ws-1" }));
    let ci_event = Event::CiUpdated(CiUpdatedEvent {
        pr_id: "pr-1".into(),
        last_ci_status: CiStatus::Passed,
    });
    assert_eq!(ci_event.name(), "evt.ci.updated");
    assert_eq!(ci_event.payload(), json!({ "pr_id": "pr-1", "last_ci_status": "passed" }));
    let plan_event = Event::AutoPlanUpdated(AutoPlanUpdatedEvent {
        plan_id: "plan-1".into(),
    });
    assert_eq!(plan_event.name(), "evt.autoPlan.updated");
    assert_eq!(plan_event.payload(), json!({ "plan_id": "plan-1" }));
}
