//! Shared `page_submit` validation tests (architecture 13.4): host format,
//! closed `field_types`, file metadata bounds, ISO-8601 UTC `observed_at`,
//! `deny_unknown_fields` including nested file entries.

use duyarga_contract::d_event::{DBrowser, DExtensionFile, DExtensionKind, DFieldType};
use duyarga_contract::d_ipc::{AppIpcPageSubmit, DMsgPageSubmit, NmHello, DMsgHello, D_IPC_PROTOCOL_VERSION};
use duyarga_nm_host::validate::{
    parse_nm_page_submit_json, parse_page_submit_json, validate_hello, validate_observed_at,
    validate_page_submit, validate_site_host,
};
use serde_json::{json, Value};

fn valid_submit() -> AppIpcPageSubmit {
    AppIpcPageSubmit {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgPageSubmit::Tag,
        observed_at: "2026-12-21T14:32:10.123Z".to_string(),
        browser: DBrowser::Chrome,
        extension_version: "0.1.0".to_string(),
        site_host: "app.example.com".to_string(),
        submission_kind: DExtensionKind::FormSubmit,
        field_types: vec![DFieldType::Email, DFieldType::Password, DFieldType::Text],
        files: vec![DExtensionFile {
            name: "teklif-2026.pdf".to_string(),
            mime: "application/pdf".to_string(),
        }],
    }
}

fn valid_wire() -> Value {
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-21T14:32:10.123Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "app.example.com",
        "kind": "form_submit",
        "field_types": ["email", "password", "text"],
        "files": [{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]
    })
}

#[test]
fn valid_submit_and_wire_payload_are_accepted() {
    validate_page_submit(&valid_submit()).unwrap();
    let submit = parse_page_submit_json(&serde_json::to_vec(&valid_wire()).unwrap()).unwrap();
    assert_eq!(submit.browser, DBrowser::Chrome);
    assert_eq!(submit.submission_kind, DExtensionKind::FormSubmit);
    assert_eq!(submit.field_types.len(), 3);
    assert_eq!(submit.files[0].name, "teklif-2026.pdf");
    // Empty files list is valid.
    let mut no_files = valid_submit();
    no_files.files.clear();
    validate_page_submit(&no_files).unwrap();
}

#[test]
fn site_host_format_is_enforced() {
    for good in ["app.example.com", "a.b", "intranet", "192.168.1.1", "x-1.example.co"] {
        validate_site_host(good).unwrap_or_else(|e| panic!("{good} should be valid: {e}"));
    }
    for (bad, why) in [
        ("", "empty"),
        ("App.Example.com", "uppercase"),
        ("app_example.com", "underscore"),
        ("app..example.com", "double dot"),
        ("app.example.com..", "trailing double dot"),
        ("-app.example.com", "leading dash"),
        ("app-.example.com", "trailing dash label"),
        (".example.com", "leading dot"),
        ("example.com.", "trailing dot"),
        ("app.example.com:8080", "port"),
        ("https://app.example.com", "scheme"),
        ("app example.com", "space"),
        (&"a".repeat(64), "label over 63"),
        (&format!("{}.{}", "a".repeat(253), "b"), "over 253"),
    ] {
        let err = validate_site_host(bad).unwrap_err();
        assert_eq!(err.field, "site_host", "case: {why}");
    }
    // 253 characters exactly is accepted (four 63-char labels + 3 dots = 255 - no:
    // 62 + 1 + 62 + 1 + 62 + 1 + 62 = 251; use 63*3 + 3 dots + 59 = 251+... build one exact 253).
    let host = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(host.len(), 63 * 3 + 61 + 3);
    assert_eq!(host.len(), 253);
    validate_site_host(&host).unwrap();
}

#[test]
fn observed_at_must_be_iso8601_utc() {
    for good in [
        "2026-12-21T14:32:10Z",
        "2026-12-21T14:32:10.1Z",
        "2026-12-21T14:32:10.123Z",
        "2026-12-21T14:32:10.123456789Z",
        "2024-02-29T00:00:00.000Z",
        "1999-12-31T23:59:59.999Z",
    ] {
        validate_observed_at(good).unwrap_or_else(|e| panic!("{good} should be valid: {e}"));
    }
    for (bad, why) in [
        ("", "empty"),
        ("2026-12-21 14:32:10.123Z", "space instead of T"),
        ("2026-12-21t14:32:10.123Z", "lowercase t"),
        ("2026-12-21T14:32:10.123z", "lowercase z"),
        ("2026-12-21T14:32:10.123+03:00", "offset instead of Z"),
        ("2026-12-21T14:32:10", "no zone"),
        ("2026-12-21T14:32:10.Z", "empty fraction"),
        ("2026-12-21T14:32:10.1234567890Z", "ten fraction digits"),
        ("2026-13-21T14:32:10.123Z", "month 13"),
        ("2026-00-21T14:32:10.123Z", "month 00"),
        ("2026-12-32T14:32:10.123Z", "day 32"),
        ("2026-02-30T14:32:10.123Z", "feb 30"),
        ("2023-02-29T14:32:10.123Z", "feb 29 non-leap"),
        ("2026-12-21T24:00:00.000Z", "hour 24"),
        ("2026-12-21T14:60:00.000Z", "minute 60"),
        ("2026-12-21T14:32:60.000Z", "second 60"),
        ("2026-12-21T14:32:10,123Z", "comma fraction"),
    ] {
        let err = validate_observed_at(bad).unwrap_err();
        assert_eq!(err.field, "observed_at", "case: {why}");
    }
}

#[test]
fn unknown_fields_are_rejected_including_page_content_and_nested_file_fields() {
    let mut with_value = valid_wire();
    with_value["value"] = json!("gizli-alan-degeri");
    let err = parse_page_submit_json(&serde_json::to_vec(&with_value).unwrap()).unwrap_err();
    assert_eq!(err.field, "page_submit");

    let mut with_content = valid_wire();
    with_content["page_content"] = json!("<html>...</html>");
    assert!(parse_page_submit_json(&serde_json::to_vec(&with_content).unwrap()).is_err());

    let mut with_file_content = valid_wire();
    with_file_content["files"][0]["content"] = json!("base64...");
    let err = parse_page_submit_json(&serde_json::to_vec(&with_file_content).unwrap()).unwrap_err();
    assert_eq!(err.field, "files");

    let mut wrong_type = valid_wire();
    wrong_type["type"] = json!("submission");
    assert!(parse_page_submit_json(&serde_json::to_vec(&wrong_type).unwrap()).is_err());
}

#[test]
fn field_types_must_come_from_the_closed_list() {
    let mut unknown = valid_wire();
    unknown["field_types"] = json!(["email", "credit_card"]);
    let err = parse_page_submit_json(&serde_json::to_vec(&unknown).unwrap()).unwrap_err();
    assert_eq!(err.field, "page_submit");

    let mut files_type = valid_wire();
    files_type["field_types"] = json!(["files", "password"]);
    assert!(parse_page_submit_json(&serde_json::to_vec(&files_type).unwrap()).is_ok());
}

#[test]
fn files_metadata_bounds_are_enforced() {
    let mut too_many = valid_wire();
    too_many["files"] = Value::Array(
        (0..21).map(|i| json!({ "name": format!("f{i}.pdf"), "mime": "application/pdf" })).collect(),
    );
    let err = parse_page_submit_json(&serde_json::to_vec(&too_many).unwrap()).unwrap_err();
    assert_eq!(err.field, "files");

    let mut name_too_long = valid_wire();
    name_too_long["files"] = json!([{ "name": "a".repeat(256), "mime": "application/pdf" }]);
    let err = parse_page_submit_json(&serde_json::to_vec(&name_too_long).unwrap()).unwrap_err();
    assert_eq!(err.field, "files.name");

    let mut mime_too_long = valid_wire();
    mime_too_long["files"] = json!([{ "name": "a.pdf", "mime": "x".repeat(101) }]);
    let err = parse_page_submit_json(&serde_json::to_vec(&mime_too_long).unwrap()).unwrap_err();
    assert_eq!(err.field, "files.mime");

    for (name, mime) in [("", "application/pdf"), ("a.pdf", "")] {
        let mut empty = valid_wire();
        empty["files"] = json!([{ "name": name, "mime": mime }]);
        assert!(parse_page_submit_json(&serde_json::to_vec(&empty).unwrap()).is_err());
    }

    let mut twenty = valid_wire();
    twenty["files"] = Value::Array(
        (0..20).map(|i| json!({ "name": format!("f{i}.pdf"), "mime": "application/pdf" })).collect(),
    );
    assert!(parse_page_submit_json(&serde_json::to_vec(&twenty).unwrap()).is_ok());

    let mut max_lengths = valid_wire();
    max_lengths["files"] = json!([{ "name": "a".repeat(255), "mime": "m".repeat(100) }]);
    assert!(parse_page_submit_json(&serde_json::to_vec(&max_lengths).unwrap()).is_ok());
}

#[test]
fn extension_version_and_hello_are_validated() {
    let mut bad_version = valid_submit();
    bad_version.extension_version = String::new();
    assert_eq!(validate_page_submit(&bad_version).unwrap_err().field, "extension_version");
    let mut long_version = valid_submit();
    long_version.extension_version = "v".repeat(65);
    assert_eq!(validate_page_submit(&long_version).unwrap_err().field, "extension_version");

    let hello = NmHello {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgHello::Tag,
        browser: DBrowser::Firefox,
        ext_version: "0.1.0".to_string(),
        ext_id: "duyarga@duyarga.app".to_string(),
    };
    validate_hello(&hello).unwrap();
    let mut bad_id = hello.clone();
    bad_id.ext_id = String::new();
    assert_eq!(validate_hello(&bad_id).unwrap_err().field, "ext_id");
    let mut bad_v = hello.clone();
    bad_v.v = 2;
    assert_eq!(validate_hello(&bad_v).unwrap_err().field, "v");
    let mut bad_ver = hello;
    bad_ver.ext_version = String::new();
    assert_eq!(validate_hello(&bad_ver).unwrap_err().field, "extension_version");
}

#[test]
fn extension_payload_has_no_extension_version_and_rejects_unknown_fields() {
    let nm = json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-21T14:32:10.123Z",
        "browser": "edge",
        "site_host": "forms.example.org",
        "kind": "xhr_submit",
        "field_types": ["search"],
        "files": []
    });
    let parsed = parse_nm_page_submit_json(&serde_json::to_vec(&nm).unwrap()).unwrap();
    assert_eq!(parsed.browser, DBrowser::Edge);
    assert_eq!(parsed.submission_kind, DExtensionKind::XhrSubmit);

    // The extension payload must not carry extension_version (host adds it).
    let mut spoofed = nm.clone();
    spoofed["extension_version"] = json!("9.9.9");
    assert!(parse_nm_page_submit_json(&serde_json::to_vec(&spoofed).unwrap()).is_err());

    // Nested file fields are rejected here too.
    let mut nested = nm.clone();
    nested["files"] = json!([{ "name": "a.pdf", "mime": "application/pdf", "size": 10 }]);
    assert!(parse_nm_page_submit_json(&serde_json::to_vec(&nested).unwrap()).is_err());

    let mut bad_host = nm.clone();
    bad_host["site_host"] = json!("bad..host");
    assert!(parse_nm_page_submit_json(&serde_json::to_vec(&bad_host).unwrap()).is_err());

    let mut bad_union = nm;
    bad_union["field_types"] = json!(["secret"]);
    assert!(parse_nm_page_submit_json(&serde_json::to_vec(&bad_union).unwrap()).is_err());
}

#[test]
fn invalid_json_and_non_object_payloads_are_rejected() {
    assert_eq!(parse_page_submit_json(b"not-json").unwrap_err().field, "json");
    assert_eq!(parse_page_submit_json(b"[]").unwrap_err().field, "page_submit");
    assert_eq!(parse_nm_page_submit_json(b"\"text\"").unwrap_err().field, "page_submit");
    let mut wrong_browser = valid_wire();
    wrong_browser["browser"] = json!("safari");
    assert!(parse_page_submit_json(&serde_json::to_vec(&wrong_browser).unwrap()).is_err());
    let mut no_version = valid_wire();
    no_version["v"] = json!(2);
    assert!(parse_page_submit_json(&serde_json::to_vec(&no_version).unwrap()).is_err());
}
