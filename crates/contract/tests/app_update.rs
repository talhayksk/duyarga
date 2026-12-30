//! Round 14 / P0: `appUpdate.*` contract DTOs, the four error codes and the
//! `evt.appUpdate` event (architecture §5.2, §13.6 P0).

use duyarga_contract::commands::*;
use duyarga_contract::event::*;
use duyarga_contract::{ErrorCode, Event};
use serde_json::json;

#[test]
fn app_update_error_codes_round_trip() {
    let cases = [
        (ErrorCode::AppUpdateNetwork, "APP_UPDATE_NETWORK"),
        (ErrorCode::AppUpdateSignature, "APP_UPDATE_SIGNATURE"),
        (ErrorCode::AppUpdateNotAvailable, "APP_UPDATE_NOT_AVAILABLE"),
        (ErrorCode::AppUpdateFailed, "APP_UPDATE_FAILED"),
    ];
    for (code, wire) in cases {
        assert_eq!(code.code_str(), wire);
        assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
        let parsed: ErrorCode = serde_json::from_value(json!(wire)).unwrap();
        assert_eq!(parsed, code);
        assert!(ErrorCode::ALL.contains(&code));
    }
}

#[test]
fn app_update_vocabularies_serialize_as_snake_case() {
    assert_eq!(serde_json::to_value(AppUpdateChannel::Stable).unwrap(), json!("stable"));
    assert_eq!(serde_json::to_value(AppUpdateChannel::Beta).unwrap(), json!("beta"));
    let statuses: Vec<String> = [
        AppUpdateCheckStatus::Idle,
        AppUpdateCheckStatus::UpToDate,
        AppUpdateCheckStatus::Available,
        AppUpdateCheckStatus::Offline,
        AppUpdateCheckStatus::Error,
    ]
    .iter()
    .map(|s| serde_json::to_value(s).unwrap().as_str().unwrap().to_string())
    .collect();
    assert_eq!(statuses, vec!["idle", "up_to_date", "available", "offline", "error"]);
    let states: Vec<String> = [
        AppUpdateState::Idle,
        AppUpdateState::Downloading,
        AppUpdateState::Ready,
        AppUpdateState::Installing,
        AppUpdateState::Failed,
    ]
    .iter()
    .map(|s| serde_json::to_value(s).unwrap().as_str().unwrap().to_string())
    .collect();
    assert_eq!(states, vec!["idle", "downloading", "ready", "installing", "failed"]);
    let sigs: Vec<String> = [
        AppUpdateSignatureStatus::Pending,
        AppUpdateSignatureStatus::Verified,
        AppUpdateSignatureStatus::Rejected,
    ]
    .iter()
    .map(|s| serde_json::to_value(s).unwrap().as_str().unwrap().to_string())
    .collect();
    assert_eq!(sigs, vec!["pending", "verified", "rejected"]);
}

#[test]
fn app_update_check_result_omits_absent_optionals() {
    let available = AppUpdateCheckResult {
        current_version: "1.0.0".into(),
        channel: AppUpdateChannel::Stable,
        latest_version: Some("1.1.0".into()),
        status: AppUpdateCheckStatus::Available,
        error_code: None,
    };
    let wire = serde_json::to_value(&available).unwrap();
    assert_eq!(
        wire,
        json!({
            "current_version": "1.0.0",
            "channel": "stable",
            "latest_version": "1.1.0",
            "status": "available"
        })
    );
    assert!(wire.get("error_code").is_none(), "error_code is omitted when absent");
    let back: AppUpdateCheckResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, available);

    let offline = AppUpdateCheckResult {
        current_version: "1.0.0".into(),
        channel: AppUpdateChannel::Stable,
        latest_version: None,
        status: AppUpdateCheckStatus::Offline,
        error_code: Some("APP_UPDATE_NETWORK".into()),
    };
    let wire = serde_json::to_value(&offline).unwrap();
    assert!(wire.get("latest_version").is_none());
    assert_eq!(wire["error_code"], "APP_UPDATE_NETWORK");
    assert_eq!(wire["status"], "offline");
    let back: AppUpdateCheckResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, offline);
}

#[test]
fn app_update_params_reject_unknown_fields_and_results_round_trip() {
    let prepare: AppUpdatePrepareInstallParams =
        serde_json::from_value(json!({ "version": "1.1.0" })).unwrap();
    assert_eq!(prepare.version, "1.1.0");
    assert!(serde_json::from_value::<AppUpdatePrepareInstallParams>(
        json!({ "version": "1.1.0", "extra": true })
    )
    .is_err());
    let install: AppUpdateInstallParams =
        serde_json::from_value(json!({ "confirm_token": "a".repeat(64) })).unwrap();
    assert_eq!(install.confirm_token.len(), 64);
    assert!(serde_json::from_value::<AppUpdateInstallParams>(
        json!({ "confirm_token": "t", "bogus": 1 })
    )
    .is_err());

    let prepared = AppUpdatePrepareInstallResult { confirm_token: "t0k".into() };
    assert_eq!(serde_json::to_value(&prepared).unwrap(), json!({ "confirm_token": "t0k" }));
    let result = AppUpdateInstallResult {
        state: AppUpdateState::Installing,
        installed_version: Some("1.1.0".into()),
    };
    let wire = serde_json::to_value(&result).unwrap();
    assert_eq!(wire, json!({ "state": "installing", "installed_version": "1.1.0" }));
    let back: AppUpdateInstallResult = serde_json::from_value(wire).unwrap();
    assert_eq!(back, result);
    let no_version = AppUpdateInstallResult { state: AppUpdateState::Failed, installed_version: None };
    let wire = serde_json::to_value(&no_version).unwrap();
    assert_eq!(wire, json!({ "state": "failed" }));
    assert!(wire.get("installed_version").is_none());
}

#[test]
fn evt_app_update_event_has_stable_name_and_payload() {
    assert_eq!(Event::APP_UPDATE, "evt.appUpdate");
    assert_eq!(
        Event::AppUpdate(AppUpdateEvent { state: AppUpdateState::Installing, latest_version: None }).name(),
        "evt.appUpdate"
    );
    let available = Event::AppUpdate(AppUpdateEvent {
        state: AppUpdateState::Idle,
        latest_version: Some("1.1.0".into()),
    });
    assert_eq!(
        available.to_json(),
        json!({
            "name": "evt.appUpdate",
            "payload": { "state": "idle", "latest_version": "1.1.0" }
        })
    );
    let failed = Event::AppUpdate(AppUpdateEvent { state: AppUpdateState::Failed, latest_version: None });
    assert_eq!(
        failed.to_json(),
        json!({ "name": "evt.appUpdate", "payload": { "state": "failed" } })
    );
    let back: AppUpdateEvent =
        serde_json::from_value(json!({ "state": "installing", "latest_version": "1.1.0" })).unwrap();
    assert_eq!(back.state, AppUpdateState::Installing);
}
