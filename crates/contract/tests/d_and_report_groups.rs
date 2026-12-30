//! Round 13 / S0: module-D contract types, four D events, +9 error codes,
//! `ReportGroup` (always-serialized `groups: []`), additive response fields
//! and the local IPC / native-messaging wire shapes.

use duyarga_contract::commands::*;
use duyarga_contract::d_cmd::*;
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::*;
use duyarga_contract::event::*;
use duyarga_contract::vocab::*;
use duyarga_contract::{ErrorCode, Event};
use serde_json::{json, Value};

#[test]
fn error_code_catalogue_is_complete_and_unique() {
    assert_eq!(ErrorCode::ALL.len(), 118, "105 base + 9 module-D codes + 4 app-update codes");
    let mut wires: Vec<&'static str> = ErrorCode::ALL.iter().map(|c| c.code_str()).collect();
    wires.sort();
    let before = wires.len();
    wires.dedup();
    assert_eq!(wires.len(), before, "error code wire strings must be unique");
    for code in ErrorCode::ALL {
        let wire = code.code_str();
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire), "{wire}");
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, *code);
    }
}

#[test]
fn round_thirteen_d_contract_and_report_groups() {
    // +9 module-D error codes with stable wire names.
    let cases = [
        (ErrorCode::UnsupportedKernel, "UNSUPPORTED_KERNEL"),
        (ErrorCode::DNotActivated, "D_NOT_ACTIVATED"),
        (ErrorCode::DAlreadyEnabled, "D_ALREADY_ENABLED"),
        (ErrorCode::DInstallFailed, "D_INSTALL_FAILED"),
        (ErrorCode::DElevationDenied, "D_ELEVATION_DENIED"),
        (ErrorCode::DPermissionRequired, "D_PERMISSION_REQUIRED"),
        (ErrorCode::DServiceUnavailable, "D_SERVICE_UNAVAILABLE"),
        (ErrorCode::DExtensionNotAvailable, "D_EXTENSION_NOT_AVAILABLE"),
        (ErrorCode::DStopNotPending, "D_STOP_NOT_PENDING"),
    ];
    for (code, wire) in cases {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        assert_eq!(code.code_str(), wire);
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
    }

    // D vocabularies serialize as the frozen snake_case wire values.
    assert_eq!(DServiceState::ALL.len(), 5);
    assert_eq!(DPlatform::ALL.len(), 3);
    assert_eq!(
        DServiceState::ALL.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        vec!["disabled", "enabling", "enabled", "stopping", "error"]
    );
    assert_eq!(
        DPlatform::ALL.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        vec!["windows", "macos", "linux"]
    );
    assert_eq!(DCaptureBackend::WinEtwKernelNetwork.as_str(), "win_etw_kernel_network");
    assert_eq!(DHostSource::FlowHostname.as_str(), "flow_hostname");
    assert_eq!(DExtensionKind::FormSubmit.as_str(), "form_submit");
    assert_eq!(DInstallStep::Elevation.as_str(), "elevation");
    assert_eq!(DInstallStepStatus::Denied.as_str(), "denied");
    assert_eq!(DRecordsAction::Pending.as_str(), "pending");
    assert_eq!(DStopChoiceAction::Delete.as_str(), "delete");
    assert_eq!("not_visible".parse::<DContentVisibility>().unwrap(), DContentVisibility::NotVisible);
    assert_eq!("tcp".parse::<DProtocol>().unwrap(), DProtocol::Tcp);

    // DEvent: optional fields are omitted; content_visibility is always not_visible.
    let event = DEvent {
        event_uuid: "0193d0c4-0000-7000-8000-000000000001".into(),
        ts_utc: "2026-12-29T10:00:00.000Z".into(),
        app: DApp {
            name: "msedge.exe".into(),
            path: Some("C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe".into()),
            signer: None,
            bundle_id: None,
        },
        pid: Some(4242),
        dest: DDest {
            host: Some("app.example.com".into()),
            host_source: DHostSource::Dns,
            sni: None,
            ip: Some("203.0.113.10".into()),
            port: Some(443),
            protocol: DProtocol::Tcp,
        },
        direction: DDirection::Outbound,
        bytes_out: 2048,
        bytes_quality: DBytesQuality::Approximate,
        capture_backend: DCaptureBackend::WinEtwKernelNetwork,
        content_visibility: DContentVisibility::NotVisible,
        agent_version: "0.1.0".into(),
    };
    let wire = serde_json::to_value(&event).unwrap();
    assert_eq!(wire["direction"], "outbound");
    assert_eq!(wire["content_visibility"], "not_visible");
    assert_eq!(wire["dest"]["host_source"], "dns");
    assert_eq!(wire["dest"]["protocol"], "tcp");
    assert_eq!(wire["bytes_quality"], "approximate");
    assert_eq!(wire["capture_backend"], "win_etw_kernel_network");
    assert!(wire["app"].get("signer").is_none());
    assert!(wire["dest"].get("sni").is_none());
    let back: DEvent = serde_json::from_value(wire).unwrap();
    assert_eq!(back, event);

    let extension_event = DExtensionEvent {
        id: "ext-1".into(),
        period_id: Some("period-1".into()),
        ts_utc: "2026-12-29T10:00:01.000Z".into(),
        browser: DBrowser::Edge,
        extension_version: "1.0.0".into(),
        site_host: "app.example.com".into(),
        kind: DExtensionKind::FormSubmit,
        field_types: vec![DFieldType::Email, DFieldType::Password, DFieldType::Text],
        files: vec![DExtensionFile { name: "teklif.pdf".into(), mime: "application/pdf".into() }],
    };
    let back: DExtensionEvent =
        serde_json::from_value(serde_json::to_value(&extension_event).unwrap()).unwrap();
    assert_eq!(back, extension_event);

    let period = DMonitoringPeriod {
        id: "period-1".into(),
        started_at: "2026-12-29T10:00:00.000Z".into(),
        ended_at: None,
        stop_reason: None,
        records_action: DRecordsAction::Pending,
        event_count: 3,
    };
    let wire = serde_json::to_value(&period).unwrap();
    assert!(wire.get("ended_at").is_none());
    assert!(wire.get("stop_reason").is_none());
    let back: DMonitoringPeriod = serde_json::from_value(wire).unwrap();
    assert_eq!(back, period);

    let status = DStatus {
        state: DServiceState::Disabled,
        platform: DPlatform::Windows,
        supported: true,
        unsupported_reason_code: None,
        service_installed: false,
        service_running: false,
        consent_id: None,
        service_version: None,
        enabled_at: None,
        started_at: None,
        stopped_at: None,
        last_event_at: None,
        lost_events: 0,
        last_error_code: None,
        last_error_message: None,
        active_period: None,
        pending_stop_period: None,
        retention_days: 30,
        retention_max_events: 1_000_000,
        extension: vec![DExtensionStatus {
            browser: DBrowser::Chrome,
            state: DExtensionInstallState::NotInstalled,
            extension_version: None,
            connected_at: None,
            last_seen_at: None,
            disabled_at: None,
        }],
    };
    let wire = serde_json::to_value(&status).unwrap();
    assert_eq!(wire["state"], "disabled");
    assert_eq!(wire["platform"], "windows");
    assert_eq!(wire["extension"][0]["state"], "not_installed");
    assert!(wire.get("active_period").is_none());
    assert!(wire.get("unsupported_reason_code").is_none());
    let back: DStatus = serde_json::from_value(wire).unwrap();
    assert_eq!(back, status);

    // d.* params reject unknown fields and have the documented shape.
    let prepare: DPrepareActivateParams = serde_json::from_value(json!({
        "consent_ids": ["c1", "c2"], "client_request_id": "req-1"
    }))
    .unwrap();
    assert_eq!(prepare.consent_ids.len(), 2);
    assert_eq!(prepare.client_request_id.as_deref(), Some("req-1"));
    assert!(serde_json::from_value::<DPrepareActivateParams>(json!({
        "consent_ids": ["c1", "c2"], "extra": true
    }))
    .is_err());
    assert!(serde_json::from_value::<DNoParams>(json!({ "bogus": 1 })).is_err());
    assert!(serde_json::from_value::<DNoParams>(json!({})).is_ok());
    let resolve: DResolveStopChoiceParams =
        serde_json::from_value(json!({ "period_id": "p1", "action": "delete" })).unwrap();
    assert_eq!(resolve.action, DStopChoiceAction::Delete);
    assert!(serde_json::from_value::<DResolveStopChoiceParams>(json!({
        "period_id": "p1", "action": "forget"
    }))
    .is_err());
    let filter: DEventsFilter = serde_json::from_value(json!({})).unwrap();
    assert_eq!(filter, DEventsFilter::default());
    assert!(serde_json::from_value::<DEventsFilter>(json!({ "bogus": "x" })).is_err());
    let list: DEventsListParams = serde_json::from_value(json!({
        "filter": { "app_name": "chrome.exe", "from_utc": "2026-12-29T00:00:00.000Z" },
        "limit": 200
    }))
    .unwrap();
    assert_eq!(list.filter.app_name.as_deref(), Some("chrome.exe"));
    assert_eq!(list.limit, Some(200));
    assert!(serde_json::from_value::<DEventsListParams>(json!({ "cursor": "x" })).is_err());
    let get: DEventsGetParams =
        serde_json::from_value(json!({ "event_uuid": "u-1" })).unwrap();
    assert_eq!(get.event_uuid, "u-1");
    let delete: DEventsDeleteParams =
        serde_json::from_value(json!({ "event_uuids": ["u-1", "u-2"] })).unwrap();
    assert_eq!(delete.event_uuids.len(), 2);
    let ext: DExtensionSetEnabledParams = serde_json::from_value(json!({
        "browser": "firefox", "enabled": true, "consent_id": "c3"
    }))
    .unwrap();
    assert_eq!(ext.browser, DBrowser::Firefox);
    assert!(serde_json::from_value::<DExtensionSetEnabledParams>(json!({
        "browser": "safari", "enabled": true
    }))
    .is_err());

    let item = DEventItem {
        id: 7,
        period_id: Some("period-1".into()),
        event: event.clone(),
        extension_match: Some(DExtensionMatch {
            event_id: "ext-1".into(),
            browser: DBrowser::Edge,
            extension_version: "1.0.0".into(),
            site_host: "app.example.com".into(),
            kind: DExtensionKind::FormSubmit,
            field_types: vec![DFieldType::Email],
            files: Vec::new(),
            observed_at: "2026-12-29T10:00:01.000Z".into(),
        }),
    };
    let wire = serde_json::to_value(&item).unwrap();
    assert_eq!(wire["id"], 7);
    assert_eq!(wire["extension_match"]["kind"], "form_submit");
    let back: DEventItem = serde_json::from_value(wire).unwrap();
    assert_eq!(back, item);

    // ReportGroup additive contract: ReportSection.groups always serializes ([]).
    let legacy: ReportSection = serde_json::from_value(json!({
        "key": "summary", "title": "Özet", "items": [], "tables": []
    }))
    .unwrap();
    assert!(legacy.groups.is_empty());
    assert_eq!(serde_json::to_value(&legacy).unwrap()["groups"], json!([]));

    let group = ReportGroup {
        key: "cwe-79".into(),
        title: "XSS (CWE-79)".into(),
        count: 2,
        highest_severity: Some(Severity::High),
        severity_counts: ReportSeverityCounts {
            critical: 0,
            high: 1,
            medium: 1,
            low: 0,
            info: 0,
            unknown: 0,
        },
        status_counts: Some(
            [
                ("open".to_string(), 2u32),
                ("untouched_user_decision".to_string(), 0),
                ("risk_accepted".to_string(), 0),
                ("fixed_unverified".to_string(), 0),
                ("verified".to_string(), 0),
            ]
            .into_iter()
            .collect(),
        ),
        items: vec![],
        tables: vec![ReportTable {
            title: "Bulgular — XSS (CWE-79)".into(),
            columns: vec!["Önem".into()],
            rows: vec![vec!["Yüksek".into()]],
        }],
    };
    let wire = serde_json::to_value(&group).unwrap();
    assert_eq!(wire["highest_severity"], "high");
    assert_eq!(wire["severity_counts"]["unknown"], 0);
    assert_eq!(wire["status_counts"]["open"], 2);
    let back: ReportGroup = serde_json::from_value(wire).unwrap();
    assert_eq!(back, group);
    let no_severity = ReportGroup {
        highest_severity: None,
        status_counts: None,
        ..group.clone()
    };
    let wire = serde_json::to_value(&no_severity).unwrap();
    assert!(wire.get("highest_severity").is_none());
    assert!(wire.get("status_counts").is_none());
    let section = ReportSection {
        key: "findings_decisions".into(),
        title: "Bulgular ve kararlar".into(),
        items: Vec::new(),
        tables: Vec::new(),
        groups: vec![group],
    };
    let wire = serde_json::to_value(&section).unwrap();
    assert_eq!(wire["groups"][0]["key"], "cwe-79");
    assert_eq!(wire["groups"][0]["count"], 2);
    let back: ReportSection = serde_json::from_value(wire).unwrap();
    assert_eq!(back, section);

    // RuntimeStopAllResult.d_stopped defaults to false and serializes additively.
    let legacy_stop: RuntimeStopAllResult = serde_json::from_value(json!({
        "cancelled_scan_ids": ["s1"], "stopped_active_run_ids": [], "cancelled_test_run_ids": []
    }))
    .unwrap();
    assert!(!legacy_stop.d_stopped);
    let stopped = RuntimeStopAllResult { d_stopped: true, ..legacy_stop };
    assert_eq!(serde_json::to_value(&stopped).unwrap()["d_stopped"], true);

    // ApprovalsDecideResult.d_status is omitted unless a d_activate approval ran.
    let approval = Approval {
        approval_id: "ap-d".into(),
        session_id: None,
        kind: "d_activate".into(),
        subject_type: "d_service".into(),
        subject_id: "activate".into(),
        status: "executed".into(),
        payload: json!({ "consent_ids": ["c1", "c2"], "platform": "windows", "app_version": "0.1.0" }),
        payload_hash: "c".repeat(64),
        confirmations: None,
        client_request_id: None,
        requested_at: "2026-12-29T10:00:00.000Z".into(),
        decided_at: Some("2026-12-29T10:00:01.000Z".into()),
        decided_by: Some("yerel kullanıcı".into()),
        executed_at: Some("2026-12-29T10:00:02.000Z".into()),
        invalidated_reason: None,
        result: Some(json!({ "state": "enabled" })),
        generated_test_id: None,
        test_run_id: None,
    };
    let decided = ApprovalsDecideResult {
        approval,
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
        d_status: Some(status.clone()),
    };
    let wire = serde_json::to_value(&decided).unwrap();
    assert_eq!(wire["d_status"]["state"], "disabled");
    assert_eq!(wire["approval"]["session_id"], Value::Null);
    let back: ApprovalsDecideResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, decided);
    let without_d = ApprovalsDecideResult { d_status: None, ..decided };
    assert!(serde_json::to_value(&without_d).unwrap().get("d_status").is_none());

    // Four D events: names and payload shapes.
    assert_eq!(Event::D_STATUS, "evt.d.status");
    assert_eq!(Event::D_EVENTS, "evt.d.events");
    assert_eq!(Event::D_INSTALL_PROGRESS, "evt.d.install_progress");
    assert_eq!(Event::D_EXTENSION_STATUS, "evt.d.extension_status");
    let status_event = Event::DStatus(DStatusEvent {
        state: DServiceState::Enabled,
        lost_events: 2,
        last_event_at: Some("2026-12-29T10:00:00.000Z".into()),
    });
    assert_eq!(status_event.name(), "evt.d.status");
    assert_eq!(
        status_event.payload(),
        json!({ "state": "enabled", "lost_events": 2, "last_event_at": "2026-12-29T10:00:00.000Z" })
    );
    let events_event = Event::DEvents(DEventsEvent { events: vec![item.clone()], dropped: 1 });
    assert_eq!(events_event.name(), "evt.d.events");
    assert_eq!(events_event.payload()["events"][0]["id"], 7);
    assert_eq!(events_event.payload()["dropped"], 1);
    let install_event = Event::DInstallProgress(DInstallProgressEvent {
        step: DInstallStep::Register,
        status: DInstallStepStatus::Failed,
        error_code: Some("D_INSTALL_FAILED".into()),
    });
    assert_eq!(install_event.name(), "evt.d.install_progress");
    assert_eq!(
        install_event.payload(),
        json!({ "step": "register", "status": "failed", "error_code": "D_INSTALL_FAILED" })
    );
    let ext_event = Event::DExtensionStatus(DExtensionStatusEvent {
        browser: DBrowser::Firefox,
        state: DExtensionInstallState::Enabled,
    });
    assert_eq!(ext_event.name(), "evt.d.extension_status");
    assert_eq!(ext_event.payload(), json!({ "browser": "firefox", "state": "enabled" }));

    // d_ipc wire shapes (architecture §13.4).
    let auth = DIpcAuth { v: 1, kind: DMsgAuth::Tag, token: "a".repeat(64) };
    assert_eq!(
        serde_json::to_value(&auth).unwrap(),
        json!({ "v": 1, "type": "auth", "token": "a".repeat(64) })
    );
    let auth_ok: DIpcAuthOk =
        serde_json::from_value(json!({ "v": 1, "type": "auth_ok", "service_version": "0.1.0" }))
            .unwrap();
    assert_eq!(auth_ok.service_version, "0.1.0");
    let req = DIpcReq {
        v: 1,
        kind: DMsgReq::Tag,
        id: "req-1".into(),
        method: DIpcMethod::StartPeriod,
        params: serde_json::to_value(DIpcStartPeriodParams {
            period_id: "p1".into(),
            agent_version: "0.1.0".into(),
        })
        .unwrap(),
    };
    let wire = serde_json::to_value(&req).unwrap();
    assert_eq!(wire["type"], "req");
    assert_eq!(wire["method"], "start_period");
    assert_eq!(wire["params"]["period_id"], "p1");
    let back: DIpcReq = serde_json::from_value(wire).unwrap();
    assert_eq!(back, req);
    let res: DIpcRes = serde_json::from_value(json!({
        "v": 1, "type": "res", "id": "req-1", "ok": true,
        "result": { "period_id": "p1", "ended_at": null, "event_count": 0 }
    }))
    .unwrap();
    assert!(res.ok);
    let stop_result: DIpcStopResult = serde_json::from_value(res.result.unwrap()).unwrap();
    assert_eq!(stop_result.event_count, 0);
    let res_err: DIpcRes = serde_json::from_value(json!({
        "v": 1, "type": "res", "id": "req-2", "ok": false,
        "error": { "code": "D_SERVICE_UNAVAILABLE", "message": "no answer" }
    }))
    .unwrap();
    assert!(!res_err.ok);
    assert_eq!(res_err.error.unwrap().code, "D_SERVICE_UNAVAILABLE");
    let push = DIpcEvents {
        v: 1,
        kind: DMsgEvents::Tag,
        period_id: "p1".into(),
        events: vec![event],
        lost_events: 0,
    };
    assert_eq!(serde_json::to_value(&push).unwrap()["type"], "events");
    let status_push = DIpcStatusPush {
        v: 1,
        kind: DMsgStatus::Tag,
        state: DServiceState::Enabled,
        lost_events: 0,
        last_event_at: None,
    };
    let wire = serde_json::to_value(&status_push).unwrap();
    assert_eq!(wire["type"], "status");
    assert!(wire.get("last_event_at").is_none());
    let ping: DIpcPingResult = serde_json::from_value(json!({})).unwrap();
    assert_eq!(ping, DIpcPingResult::default());
    let set_config = DIpcSetConfigParams { retention_days: 30, retention_max_events: 1_000_000 };
    assert_eq!(serde_json::to_value(&set_config).unwrap()["retention_days"], 30);

    // app_ipc + native messaging payloads; page_submit rejects unknown fields.
    let app_auth = AppIpcAuth {
        v: 1,
        kind: DMsgAuth::Tag,
        token: "b".repeat(64),
        browser: DBrowser::Chrome,
        ext_id: "abcdefghijklmnop".into(),
        ext_version: "1.0.0".into(),
    };
    assert_eq!(serde_json::to_value(&app_auth).unwrap()["type"], "auth");
    let page_submit: AppIpcPageSubmit = serde_json::from_value(json!({
        "v": 1, "type": "page_submit", "observed_at": "2026-12-29T10:00:00.000Z",
        "browser": "chrome", "extension_version": "1.0.0", "site_host": "app.example.com",
        "kind": "xhr_submit", "field_types": ["email", "files"],
        "files": [{ "name": "a.pdf", "mime": "application/pdf" }]
    }))
    .unwrap();
    assert_eq!(page_submit.submission_kind, DExtensionKind::XhrSubmit);
    let wire = serde_json::to_value(&page_submit).unwrap();
    assert_eq!(wire["type"], "page_submit");
    assert_eq!(wire["kind"], "xhr_submit");
    assert!(serde_json::from_value::<AppIpcPageSubmit>(json!({
        "v": 1, "type": "page_submit", "observed_at": "2026-12-29T10:00:00.000Z",
        "browser": "chrome", "extension_version": "1.0.0", "site_host": "app.example.com",
        "kind": "form_submit", "field_types": ["password"], "files": [],
        "content": "<html>secret</html>"
    }))
    .is_err(), "page_submit must reject unknown fields (no page content)");
    let app_config = AppIpcConfig { v: 1, kind: DMsgConfig::Tag, d_enabled: true, collect: true };
    assert_eq!(
        serde_json::to_value(&app_config).unwrap(),
        json!({ "v": 1, "type": "config", "d_enabled": true, "collect": true })
    );
    let ack = AppIpcAck { v: 1, kind: DMsgAck::Tag, ok: false, error_code: Some("INVALID_PARAMS".into()) };
    assert_eq!(serde_json::to_value(&ack).unwrap()["error_code"], "INVALID_PARAMS");
    let hello: NmHello = serde_json::from_value(json!({
        "v": 1, "type": "hello", "browser": "firefox", "ext_version": "1.0.0", "ext_id": "duyarga@duyarga.app"
    }))
    .unwrap();
    assert_eq!(hello.browser, DBrowser::Firefox);
    let nm_submit: NmPageSubmit = serde_json::from_value(json!({
        "v": 1, "type": "page_submit", "observed_at": "2026-12-29T10:00:00.000Z",
        "browser": "edge", "site_host": "app.example.com", "kind": "form_submit",
        "field_types": ["text"], "files": []
    }))
    .unwrap();
    assert_eq!(nm_submit.submission_kind, DExtensionKind::FormSubmit);
    assert!(serde_json::from_value::<NmPageSubmit>(json!({
        "v": 1, "type": "page_submit", "observed_at": "2026-12-29T10:00:00.000Z",
        "browser": "edge", "site_host": "app.example.com", "kind": "form_submit",
        "field_types": ["text"], "files": [], "values": ["secret"]
    }))
    .is_err());
    let nm_config: NmConfig =
        serde_json::from_value(json!({ "v": 1, "type": "config", "d_enabled": false, "collect": false }))
            .unwrap();
    assert!(!nm_config.collect);
    let nm_ack: NmAck =
        serde_json::from_value(json!({ "v": 1, "type": "ack", "ok": true })).unwrap();
    assert!(nm_ack.error_code.is_none());
}
