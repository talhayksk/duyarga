//! `tests.generate.*` commands (#14): AI-generated .NET API/unit tests through
//! the E-13 context-consent gate and the E-32 `test_write` approval:
//! `tests.generate.prepare` → `ai.decide` → `generated_tests(proposed)` →
//! `tests.generate.prepareWrite` → `approvals.decide` (snapshot + atomic write
//! + automatic `generated_tests` run) and `tests.generate.get` for reload.
//!
//! Nothing here writes workspace files before an approved `test_write`
//! approval; every AI response is validated all-or-nothing before a single row
//! is created.

use crate::ai_cmd::{
    ai_call_already_decided, build_provider_request, manifest_json_and_hash, parse_provider_ref,
};
use crate::approval_cmd::{approval_already_decided, approval_confirmations_json};
use crate::engine::{
    new_id, normalize_client_request_id, now_utc, parse_params, to_value, Engine, LOCAL_USER,
};
use crate::mapping::{map_ai_error, map_store_error, map_write_error};
use crate::tests_cmd::StartRunSpec;
use duyarga_ai::canonical::hash_canonical;
use duyarga_ai::context::{
    build_item, public_items, render_context, StoredContext, StoredItem, CONTEXT_SCHEMA,
};
use duyarga_ai::{local, ProviderRef};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AiUpdatedEvent, Event};
use duyarga_contract::vocab::{AiCallDecision, TestFramework, TestGenerationTarget};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{
    ai as ai_repo, approvals, generated as generated_repo, snapshots, workspaces,
};
use duyarga_store::rows::{
    AiCallRow, GeneratedTestFileRecord, GeneratedTestRow, NewApprovalRow, NewGeneratedTestRow,
    NewSnapshotRow,
};
use duyarga_store::StoreError;
use duyarga_testkit::angular::discover_angular;
use duyarga_testkit::dotnet::{discover_dotnet, has_dotnet_files, infer_dotnet_runner};
use duyarga_wsops::guard::{classify, is_test_file, FilePatch, GuardResult};
use duyarga_wsops::path::MAX_EDIT_FILE_BYTES;
use duyarga_wsops::snapshot::{apply_writes, file_sha256, restore_snapshot, take_snapshot, ManifestEntry};
use duyarga_wsops::{normalize_rel_path, read_text, sha256_hex as ws_sha256_hex, unified_diff};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const MAX_SELECTION_ITEMS: usize = 20;
pub(crate) const MAX_ENDPOINT_PATH_CHARS: usize = 512;
pub(crate) const MAX_MODULE_NAME_CHARS: usize = 200;
pub(crate) const MAX_SELECTION_DESCRIPTION_CHARS: usize = 500;
pub(crate) const MAX_ENV_URL_CHARS: usize = 500;
/// `angular_e2e` selection bounds (#17): 1..=20 flows, name 1..=80, description 1..=2000.
pub(crate) const MAX_FLOW_ITEMS: usize = 20;
pub(crate) const MAX_FLOW_NAME_CHARS: usize = 80;
pub(crate) const MAX_FLOW_DESCRIPTION_CHARS: usize = 2000;
/// Generated Playwright config / spec file names (#17).
pub(crate) const E2E_CONFIG_FILE: &str = "playwright.config.ts";
const E2E_CONFIG_CANDIDATES: &[&str] = &[
    "playwright.config.ts",
    "playwright.config.js",
    "playwright.config.mjs",
    "playwright.config.cjs",
    "playwright.config.mts",
    "playwright.config.cts",
];
const E2E_SPEC_DIR: &str = "e2e";
const E2E_SPEC_SUFFIX: &str = ".spec.ts";
const MAX_E2E_SLUG_CHARS: usize = 64;
const MAX_E2E_ANGULAR_EXCERPT_CHARS: usize = 4000;
const MAX_E2E_PACKAGE_EXCERPT_CHARS: usize = 3000;
const MAX_E2E_APP_FILE_EXCERPT_CHARS: usize = 6000;
const MAX_E2E_CANDIDATE_APP_FILES: usize = 2;

/// Generated-test proposal limits (all-or-nothing validation).
pub(crate) const MAX_GENERATION_RESPONSE_BYTES: usize = 512 * 1024;
pub(crate) const MAX_GENERATED_FILES: usize = 10;
pub(crate) const MAX_GENERATED_FILE_BYTES: usize = 128 * 1024;
pub(crate) const MAX_GENERATION_TOTAL_BYTES: usize = 512 * 1024;
pub(crate) const MAX_GENERATED_SUMMARY_CHARS: usize = 2000;

/// Bounds of the project context sent to the model (bounded, never whole-repo).
pub(crate) const MAX_PROJECT_LIST: usize = 40;
pub(crate) const MAX_TEST_FILE_LIST: usize = 50;
pub(crate) const MAX_CSPROJ_EXCERPT_CHARS: usize = 8192;
pub(crate) const MAX_TEST_FILE_EXCERPT_CHARS: usize = 6000;
pub(crate) const MAX_TEST_FILE_EXCERPTS: usize = 3;

pub(crate) const GENERATION_INSTRUCTION: &str = "Sen Duyarga'nın .NET test üretme asistanısın. Sana gönderilen hedef, seçim (API uç noktaları ve/veya modüller, test ortamı adresi, varsa hedef test projesi) ve sınırlı proje bilgisine göre seçilenler için çalıştırılabilir .NET (C#) API ve birim testleri üret. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"files\": [{\"path\": \"<çalışma klasörüne göreli dosya yolu>\", \"content\": \"<dosyanın tam içeriği>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Kurallar: yalnızca .cs ve .csproj dosyaları üret; test dosyaları test konumunda olsun (ör. tests/<Proje>.Tests/...); en fazla 10 dosya, dosya başına en fazla 128 KiB; mevcut bir test dosyasını değiştiriyorsan mevcut testleri silme, atlama, devre dışı bırakma veya beklenen değerlerini değiştirme. Test projesi yoksa test çerçevesi referansları içeren yeni bir *.Tests.csproj öner. API testleri yalnızca verilen test ortamı adresine (test_env_url) istek göndersin; HttpClient.BaseAddress bu adresten gelsin; başka dış adres kullanma. Mevcut test projesi/çerçevesi varsa onu kullan.";

pub(crate) const E2E_GENERATION_INSTRUCTION: &str = "Sen Duyarga'nın Angular/TypeScript e2e (Playwright) test üretme asistanısın. Sana gönderilen hedef, uygulama başlangıç adresi (base_url), seçilen kullanıcı akışları (ad + açıklama) ve sınırlı proje bilgisine göre her seçili akış için çalıştırılabilir Playwright testi üret. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"files\": [{\"path\": \"<çalışma klasörüne göreli dosya yolu>\", \"content\": \"<dosyanın tam içeriği>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Kurallar: yalnızca şu dosya yollarını üret: her akış için `e2e/<slug>.spec.ts` (slug: akış adının küçük harfli ASCII karşılığı, boşluk/özel karakterler '-', ör. `e2e/siparis-listesi.spec.ts`) ve projede Playwright yapılandırması yoksa `playwright.config.ts`. En fazla 10 dosya, dosya başına en fazla 128 KiB. Her spec dosyası `import { test, expect } from '@playwright/test';` içersin ve akışı `test('<akış adı>', async ({ page }) => { ... })` içinde uygulasın; her mantıksal adımı `await test.step('<adım adı>', async () => { ... })` ile sarmalasın; gezinmeler `page.goto('/')` gibi baseURL'e göreli olsun; doğrulamalar `expect(...)` ile yapılsın. `playwright.config.ts` şablonu: `import { defineConfig, devices } from '@playwright/test'; export default defineConfig({ testDir: './e2e', use: { baseURL: '<base_url>', trace: 'retain-on-failure' }, projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }] });` ve baseURL birebir verilen base_url olsun. Hiçbir testi `.skip`, `.only`, `.fixme`, `xit`, `fit`, `xdescribe` ile atlama, devre dışı bırakma veya silme; mevcut e2e testlerine ve mevcut Playwright yapılandırmasına dokunma. Yalnızca verilen base_url adresine karşı çalışacak testler üret.";

pub(crate) fn generated_test_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::GeneratedTestNotFound,
        format!("No generated test with id {id}"),
        json!({ "generated_test_id": id }),
    )
}

fn fail_generation_call(
    engine: &Engine,
    call_id: &str,
    code: ErrorCode,
    message: &str,
    http_status: Option<i64>,
    response_sha256: Option<&str>,
    mut details: Value,
) -> ApiError {
    let at = now_utc();
    {
        let conn = engine.db.conn();
        let _ = ai_repo::mark_failed(&conn, call_id, &at, http_status, code.code_str(), message, response_sha256);
    }
    engine.emit(Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: Some(call_id.to_string()),
        status: "failed".to_string(),
        fix_id: None,
    }));
    if let Some(map) = details.as_object_mut() {
        map.entry("ai_call_id".to_string()).or_insert_with(|| json!(call_id));
    }
    ApiError::with_details(code, message, details)
}

// ---------------------------------------------------------------------------
// Selection validation
// ---------------------------------------------------------------------------

fn invalid_selection(message: impl Into<String>, reason: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::InvalidParams,
        message,
        json!({ "field": "selection", "reason": reason }),
    )
}

fn invalid_field(field: &str, message: impl Into<String>, reason: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::InvalidParams,
        message,
        json!({ "field": field, "reason": reason }),
    )
}

/// Validates an absolute `http://`/`https://` URL (host required, no whitespace,
/// no credentials, numeric port 1..=65535 when present).
pub(crate) fn validate_test_env_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("test_env_url must not be empty".to_string());
    }
    if trimmed.chars().count() > MAX_ENV_URL_CHARS {
        return Err(format!("test_env_url must be at most {MAX_ENV_URL_CHARS} characters"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("test_env_url must not contain whitespace or control characters".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        return Err("test_env_url must be an absolute http:// or https:// URL".to_string());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return Err("test_env_url has no host".to_string());
    }
    if authority.contains('@') {
        return Err("test_env_url must not contain credentials".to_string());
    }
    if let Some(stripped) = authority.strip_prefix('[') {
        let Some(close) = stripped.find(']') else {
            return Err("test_env_url has an invalid IPv6 host".to_string());
        };
        if close == 0 {
            return Err("test_env_url has no host".to_string());
        }
        let after = &stripped[close + 1..];
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return Err("test_env_url has an invalid authority".to_string());
            };
            validate_port(port)?;
        }
        return Ok(trimmed.to_string());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => {
            if port.contains(':') {
                return Err("test_env_url has an invalid host/port".to_string());
            }
            (host, Some(port))
        }
        None => (authority, None),
    };
    if host.is_empty() {
        return Err("test_env_url has no host".to_string());
    }
    if let Some(port) = port {
        validate_port(port)?;
    }
    Ok(trimmed.to_string())
}

fn validate_port(port: &str) -> Result<(), String> {
    if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
        return Err("test_env_url has an invalid port".to_string());
    }
    match port.parse::<u32>() {
        Ok(p) if (1..=65535).contains(&p) => Ok(()),
        _ => Err("test_env_url port must be between 1 and 65535".to_string()),
    }
}

fn validate_description(
    raw: Option<&str>,
    field_label: &str,
    index: usize,
) -> Result<Option<String>, ApiError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(text) => {
            if text.chars().count() > MAX_SELECTION_DESCRIPTION_CHARS {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    format!("{field_label}[{index}].description must be at most {MAX_SELECTION_DESCRIPTION_CHARS} characters"),
                    json!({ "field": "selection", "index": index, "reason": "description_too_long" }),
                ));
            }
            if text.chars().any(|c| c.is_control()) {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    format!("{field_label}[{index}].description must not contain control characters"),
                    json!({ "field": "selection", "index": index, "reason": "description_control_chars" }),
                ));
            }
            Ok(Some(text.to_string()))
        }
    }
}

/// Validates and normalizes a `tests.generate.prepare` .NET (`dotnet`) selection.
pub(crate) fn validate_selection(selection: &TestGenerateSelection) -> Result<TestGenerateSelection, ApiError> {
    if selection.base_url.as_deref().map(str::trim).is_some_and(|s| !s.is_empty()) {
        return Err(invalid_field(
            "selection.base_url",
            "base_url is only supported for the angular_e2e target",
            "not_supported_for_target",
        ));
    }
    if selection.flows.as_ref().is_some_and(|f| !f.is_empty()) {
        return Err(invalid_field(
            "selection.flows",
            "flows are only supported for the angular_e2e target",
            "not_supported_for_target",
        ));
    }
    let endpoints = selection.endpoints.clone().unwrap_or_default();
    let modules = selection.modules.clone().unwrap_or_default();
    if endpoints.is_empty() && modules.is_empty() {
        return Err(invalid_selection(
            "selection must contain at least one endpoint or module",
            "empty_selection",
        ));
    }
    if endpoints.len() > MAX_SELECTION_ITEMS {
        return Err(invalid_field(
            "selection.endpoints",
            format!("at most {MAX_SELECTION_ITEMS} endpoints can be selected"),
            "too_many_endpoints",
        ));
    }
    if modules.len() > MAX_SELECTION_ITEMS {
        return Err(invalid_field(
            "selection.modules",
            format!("at most {MAX_SELECTION_ITEMS} modules can be selected"),
            "too_many_modules",
        ));
    }
    let mut normalized_endpoints = Vec::with_capacity(endpoints.len());
    for (idx, ep) in endpoints.iter().enumerate() {
        let path = ep.path.trim();
        if path.is_empty()
            || path.chars().count() > MAX_ENDPOINT_PATH_CHARS
            || !path.starts_with('/')
            || path.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("endpoint {idx} path must start with '/' and be at most {MAX_ENDPOINT_PATH_CHARS} characters without whitespace"),
                json!({ "field": "selection.endpoints", "index": idx, "reason": "invalid_path" }),
            ));
        }
        normalized_endpoints.push(TestEndpointSelection {
            method: ep.method,
            path: path.to_string(),
            description: validate_description(ep.description.as_deref(), "endpoints", idx)?,
        });
    }
    let mut normalized_modules = Vec::with_capacity(modules.len());
    for (idx, module) in modules.iter().enumerate() {
        let name = module.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_MODULE_NAME_CHARS
            || name.chars().any(|c| c.is_control())
        {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("module {idx} name must be 1..={MAX_MODULE_NAME_CHARS} characters without control characters"),
                json!({ "field": "selection.modules", "index": idx, "reason": "invalid_name" }),
            ));
        }
        normalized_modules.push(TestModuleSelection {
            name: name.to_string(),
            description: validate_description(module.description.as_deref(), "modules", idx)?,
        });
    }
    let project = match selection.project.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => {
            if raw.chars().count() > 300 || raw.chars().any(|c| c.is_control()) {
                return Err(invalid_field(
                    "selection.project",
                    "project must be at most 300 characters without control characters",
                    "invalid_project",
                ));
            }
            let rel = normalize_rel_path(raw).map_err(|e| {
                invalid_field(
                    "selection.project",
                    format!("project is not a workspace-relative path: {}", e.message),
                    "invalid_path",
                )
            })?;
            if !rel.to_ascii_lowercase().ends_with(".csproj") {
                return Err(invalid_field(
                    "selection.project",
                    "project must be a workspace-relative .csproj path",
                    "not_csproj",
                ));
            }
            Some(rel)
        }
    };
    let test_env_url = match selection.test_env_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => Some(validate_test_env_url(raw).map_err(|message| {
            invalid_field("selection.test_env_url", message, "invalid_url")
        })?),
    };
    if !normalized_endpoints.is_empty() && test_env_url.is_none() {
        return Err(invalid_field(
            "selection.test_env_url",
            "test_env_url is required when API endpoints are selected",
            "required_with_endpoints",
        ));
    }
    Ok(TestGenerateSelection {
        endpoints: if normalized_endpoints.is_empty() { None } else { Some(normalized_endpoints) },
        modules: if normalized_modules.is_empty() { None } else { Some(normalized_modules) },
        project,
        test_env_url,
        base_url: None,
        flows: None,
    })
}

/// Derives the lowercase ASCII file slug of an e2e flow name (#17):
/// Turkish letters are transliterated, other non-ASCII-alphanumerics become
/// `-`, runs collapse, the result is trimmed to 40 chars and is never empty.
pub(crate) fn flow_slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        let mapped: Option<char> = match ch.to_ascii_lowercase() {
            'ç' => Some('c'),
            'ğ' => Some('g'),
            'ı' | 'i' | 'İ' => Some('i'),
            'ö' => Some('o'),
            'ş' => Some('s'),
            'ü' => Some('u'),
            c if c.is_ascii_lowercase() || c.is_ascii_digit() => Some(c),
            _ => None,
        };
        match mapped {
            Some(c) => {
                out.push(c);
                last_dash = false;
            }
            None => {
                if !out.is_empty() && !last_dash {
                    out.push('-');
                    last_dash = true;
                }
            }
        }
    }
    let trimmed = out.trim_matches('-');
    let mut slug: String = trimmed.chars().take(40).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "flow".to_string()
    } else {
        slug
    }
}

/// Validates and normalizes an `angular_e2e` selection (#17): absolute
/// `base_url` and 1..=20 flows with unique names/slugs; .NET-only fields are
/// rejected.
pub(crate) fn validate_e2e_selection(selection: &TestGenerateSelection) -> Result<TestGenerateSelection, ApiError> {
    for (field, present, label) in [
        ("selection.endpoints", selection.endpoints.is_some(), "endpoints"),
        ("selection.modules", selection.modules.is_some(), "modules"),
        ("selection.project", selection.project.is_some(), "project"),
        ("selection.test_env_url", selection.test_env_url.is_some(), "test_env_url"),
    ] {
        if present {
            return Err(invalid_field(
                field,
                format!("{label} is only supported for the dotnet target"),
                "not_supported_for_target",
            ));
        }
    }
    let raw_base_url = selection.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let Some(raw_base_url) = raw_base_url else {
        return Err(invalid_field(
            "selection.base_url",
            "base_url is required for angular_e2e test generation",
            "required",
        ));
    };
    let base_url = validate_test_env_url(raw_base_url)
        .map_err(|message| invalid_field("selection.base_url", message, "invalid_url"))?;
    let flows = selection.flows.clone().unwrap_or_default();
    if flows.is_empty() {
        return Err(invalid_field(
            "selection.flows",
            "at least one user flow must be selected for angular_e2e test generation",
            "empty_flows",
        ));
    }
    if flows.len() > MAX_FLOW_ITEMS {
        return Err(invalid_field(
            "selection.flows",
            format!("at most {MAX_FLOW_ITEMS} user flows can be selected"),
            "too_many_flows",
        ));
    }
    let mut normalized: Vec<TestFlowSelection> = Vec::with_capacity(flows.len());
    let mut slugs: Vec<String> = Vec::with_capacity(flows.len());
    for (idx, flow) in flows.iter().enumerate() {
        let name = flow.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_FLOW_NAME_CHARS
            || name.chars().any(|c| c == '\n' || c == '\r' || c == '\t' || c.is_control())
        {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("flow {idx} name must be 1..={MAX_FLOW_NAME_CHARS} characters without control characters"),
                json!({ "field": "selection.flows", "index": idx, "reason": "invalid_name" }),
            ));
        }
        let description = flow.description.trim();
        if description.is_empty()
            || description.chars().count() > MAX_FLOW_DESCRIPTION_CHARS
            || description.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!(
                    "flow {idx} description must be 1..={MAX_FLOW_DESCRIPTION_CHARS} characters without control characters"
                ),
                json!({ "field": "selection.flows", "index": idx, "reason": "invalid_description" }),
            ));
        }
        let slug = flow_slug(name);
        if slugs.iter().any(|s| s == &slug) {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("flow {idx} name maps to the duplicate file slug '{slug}'"),
                json!({ "field": "selection.flows", "index": idx, "reason": "duplicate_flow" }),
            ));
        }
        slugs.push(slug);
        normalized.push(TestFlowSelection {
            name: name.to_string(),
            description: description.to_string(),
        });
    }
    Ok(TestGenerateSelection {
        endpoints: None,
        modules: None,
        project: None,
        test_env_url: None,
        base_url: Some(base_url),
        flows: Some(normalized),
    })
}

// ---------------------------------------------------------------------------
// Manifest (E-13 context) building
// ---------------------------------------------------------------------------

fn skip_dir(name: &str) -> bool {
    const SKIP: &[&str] = &[
        ".git", "node_modules", "bin", "obj", "dist", ".angular", "TestResults", "coverage",
    ];
    SKIP.iter().any(|s| s.eq_ignore_ascii_case(name)) || name.starts_with('.')
}

fn walk_files(dir: &Path, root: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 12 || out.len() >= 2000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if path.is_dir() {
            if skip_dir(&name) {
                continue;
            }
            walk_files(&path, root, depth + 1, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
}

fn collect_workspace_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk_files(root, root, 0, &mut out);
    out.sort();
    out.dedup();
    out
}

fn bounded_excerpt(
    root: &Path,
    rel: &str,
    max_chars: usize,
    rules: &duyarga_scan::rules::RuleEngine,
) -> Option<String> {
    let text = read_text(root, rel, MAX_EDIT_FILE_BYTES).ok()?;
    // S2-01: redact BEFORE truncating so a secret cut at the excerpt boundary
    // can never slip through either.
    let text = crate::engine::redact_ai_context(rules, &text);
    let total = text.chars().count();
    let mut out: String = text.chars().take(max_chars).collect();
    if total > max_chars {
        out.push_str("\n…");
    }
    Some(out)
}

/// Bounded project context for the generation manifest: detected test
/// setup/framework, bounded csproj/test-file lists and excerpts. Never the
/// whole repository.
pub(crate) fn build_project_context_items(
    root: &Path,
    selection: &TestGenerateSelection,
    rules: &duyarga_scan::rules::RuleEngine,
) -> Result<Vec<StoredItem>, ApiError> {
    let discovery = discover_dotnet(root);
    let mut items = Vec::new();
    let test_projects_text = if discovery.test_projects.is_empty() {
        "Bu çalışma klasöründe .NET test projesi yok. Yeni bir test projesi (*.Tests.csproj) öner.".to_string()
    } else {
        discovery
            .test_projects
            .iter()
            .map(|p| format!("{} ({})", p.rel_path, p.runner.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    items.push(build_item(
        "test_projects",
        "Mevcut .NET test kurulumu",
        "project",
        &test_projects_text,
    ));

    let all_files = collect_workspace_files(root);
    let project_files: Vec<String> = all_files
        .iter()
        .filter(|p| {
            let lower = p.to_ascii_lowercase();
            lower.ends_with(".csproj") || lower.ends_with(".sln")
        })
        .take(MAX_PROJECT_LIST)
        .cloned()
        .collect();
    let project_list_text = if project_files.is_empty() {
        "yok".to_string()
    } else {
        project_files.join("\n")
    };
    items.push(build_item(
        "workspace_projects",
        "Çalışma klasöründeki .NET projeleri",
        "project",
        &project_list_text,
    ));

    let csproj_candidate: Option<String> = selection
        .project
        .clone()
        .or_else(|| discovery.test_projects.first().map(|p| p.rel_path.clone()))
        .or_else(|| project_files.iter().find(|p| p.to_ascii_lowercase().ends_with(".csproj")).cloned());
    if let Some(rel) = csproj_candidate {
        if let Some(excerpt) = bounded_excerpt(root, &rel, MAX_CSPROJ_EXCERPT_CHARS, rules) {
            items.push(build_item(
                "csproj_excerpt",
                &format!("Proje dosyası: {rel}"),
                "project",
                &excerpt,
            ));
        }
    }

    let test_files: Vec<String> = all_files
        .iter()
        .filter(|p| p.to_ascii_lowercase().ends_with(".cs") && is_test_file(p, ""))
        .take(MAX_TEST_FILE_LIST)
        .cloned()
        .collect();
    let test_files_text = if test_files.is_empty() {
        "yok".to_string()
    } else {
        test_files.join("\n")
    };
    items.push(build_item(
        "test_files",
        "Mevcut test dosyaları",
        "project",
        &test_files_text,
    ));

    for (idx, rel) in test_files.iter().take(MAX_TEST_FILE_EXCERPTS).enumerate() {
        if let Some(excerpt) = bounded_excerpt(root, rel, MAX_TEST_FILE_EXCERPT_CHARS, rules) {
            items.push(build_item(
                &format!("test_file_{}", idx + 1),
                &format!("Mevcut test dosyası: {rel}"),
                "file",
                &excerpt,
            ));
        }
    }
    Ok(items)
}

/// Workspace-relative path of the first existing project Playwright config
/// (`playwright.config.{ts,js,mjs,cjs,mts,cts}`), or `None` (#17).
pub(crate) fn find_existing_playwright_config(root: &Path) -> Option<String> {
    E2E_CONFIG_CANDIDATES
        .iter()
        .find(|name| root.join(name).is_file())
        .map(|name| name.to_string())
}

fn build_selection_items(
    target: TestGenerationTarget,
    selection: &TestGenerateSelection,
) -> Result<Vec<StoredItem>, ApiError> {
    let mut items = Vec::new();
    items.push(build_item(
        "target_kind",
        "Hedef türü",
        "target",
        target.as_str(),
    ));
    match target {
        TestGenerationTarget::Dotnet => {
            items.push(build_item(
                "target",
                "Hedef",
                "target",
                "Hedef: .NET/C# (dotnet) — seçilenler için çalıştırılabilir API ve birim testleri üret.",
            ));
            if let Some(endpoints) = &selection.endpoints {
                let content = serde_json::to_string_pretty(endpoints)
                    .map_err(|e| ApiError::internal(e.to_string()))?;
                items.push(build_item(
                    "endpoints",
                    "Seçilen API uç noktaları",
                    "selection",
                    &content,
                ));
            }
            if let Some(modules) = &selection.modules {
                let content = serde_json::to_string_pretty(modules)
                    .map_err(|e| ApiError::internal(e.to_string()))?;
                items.push(build_item(
                    "modules",
                    "Seçilen modüller",
                    "selection",
                    &content,
                ));
            }
            if let Some(url) = &selection.test_env_url {
                items.push(build_item(
                    "test_env_url",
                    "Test ortamı adresi",
                    "selection",
                    url,
                ));
            }
            if let Some(project) = &selection.project {
                items.push(build_item(
                    "project",
                    "Hedef test projesi",
                    "selection",
                    project,
                ));
            }
        }
        TestGenerationTarget::AngularE2e => {
            items.push(build_item(
                "target",
                "Hedef",
                "target",
                "Hedef: Angular/TypeScript e2e (angular_e2e) — seçilen kullanıcı akışları için Playwright e2e testleri üret.",
            ));
            if let Some(url) = &selection.base_url {
                items.push(build_item(
                    "base_url",
                    "Uygulama başlangıç adresi",
                    "selection",
                    url,
                ));
            }
            if let Some(flows) = &selection.flows {
                let content = serde_json::to_string_pretty(flows)
                    .map_err(|e| ApiError::internal(e.to_string()))?;
                items.push(build_item(
                    "flows",
                    "Seçilen kullanıcı akışları",
                    "selection",
                    &content,
                ));
            }
        }
    }
    Ok(items)
}

fn collect_dir_files(dir: &Path, root: &Path, depth: usize, out: &mut Vec<String>, limit: usize) {
    if depth > 8 || out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= limit {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if path.is_dir() {
            if skip_dir(&name) {
                continue;
            }
            collect_dir_files(&path, root, depth + 1, out, limit);
        } else if path.is_file() {
            out.push(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

/// Bounded Angular e2e project context (#17): `angular.json` + `package.json`
/// excerpts, src file names, at most two app/routing file excerpts and the
/// existing e2e/Playwright setup. Never the whole repository.
pub(crate) fn build_e2e_project_context_items(
    root: &Path,
    _selection: &TestGenerateSelection,
    rules: &duyarga_scan::rules::RuleEngine,
) -> Result<Vec<StoredItem>, ApiError> {
    let mut items = Vec::new();
    let angular_excerpt = bounded_excerpt(root, "angular.json", MAX_E2E_ANGULAR_EXCERPT_CHARS, rules)
        .unwrap_or_else(|| "yok".to_string());
    items.push(build_item(
        "angular_json",
        "angular.json (Angular sürümü ve proje yapısı)",
        "project",
        &angular_excerpt,
    ));
    let package_excerpt = bounded_excerpt(root, "package.json", MAX_E2E_PACKAGE_EXCERPT_CHARS, rules)
        .unwrap_or_else(|| "yok".to_string());
    items.push(build_item(
        "package_json",
        "package.json",
        "project",
        &package_excerpt,
    ));

    let mut src_files: Vec<String> = Vec::new();
    let src_dir = root.join("src");
    if src_dir.is_dir() {
        collect_dir_files(&src_dir, root, 0, &mut src_files, MAX_PROJECT_LIST);
    }
    let src_list: Vec<String> = src_files
        .iter()
        .filter(|p| p.to_ascii_lowercase().ends_with(".ts") && !p.to_ascii_lowercase().ends_with(".spec.ts"))
        .take(MAX_PROJECT_LIST)
        .cloned()
        .collect();
    let src_text = if src_list.is_empty() {
        "yok".to_string()
    } else {
        src_list.join("\n")
    };
    items.push(build_item(
        "src_files",
        "src dosyaları (Angular uygulama dosyaları)",
        "project",
        &src_text,
    ));

    let app_candidates = [
        "src/app/app.ts",
        "src/app/app.component.ts",
        "src/app/app.routes.ts",
        "src/app/app-routing.module.ts",
        "src/main.ts",
    ];
    let mut taken = 0usize;
    for rel in app_candidates {
        if taken >= MAX_E2E_CANDIDATE_APP_FILES {
            break;
        }
        if let Some(excerpt) = bounded_excerpt(root, rel, MAX_E2E_APP_FILE_EXCERPT_CHARS, rules) {
            taken += 1;
            items.push(build_item(
                &format!("app_file_{taken}"),
                &format!("Uygulama dosyası: {rel}"),
                "file",
                &excerpt,
            ));
        }
    }

    let existing_config = find_existing_playwright_config(root)
        .unwrap_or_else(|| "yok".to_string());
    let mut existing_specs: Vec<String> = Vec::new();
    let e2e_dir = root.join(E2E_SPEC_DIR);
    if e2e_dir.is_dir() {
        collect_dir_files(&e2e_dir, root, 0, &mut existing_specs, MAX_PROJECT_LIST);
    }
    let specs_text = if existing_specs.is_empty() {
        "yok".to_string()
    } else {
        existing_specs.join("\n")
    };
    let e2e_existing = format!(
        "Playwright yapılandırması: {existing_config}\nMevcut e2e dosyaları:\n{specs_text}"
    );
    items.push(build_item(
        "e2e_existing",
        "Mevcut e2e/Playwright kurulumu",
        "project",
        &e2e_existing,
    ));
    Ok(items)
}

/// Reconstructs the validated selection from the approved manifest items.
pub(crate) fn selection_from_manifest(ctx: &StoredContext) -> Option<TestGenerateSelection> {
    let find = |key: &str| ctx.items.iter().find(|i| i.key == key).map(|i| i.content.as_str());
    let endpoints = match find("endpoints") {
        Some(raw) => Some(serde_json::from_str::<Vec<TestEndpointSelection>>(raw).ok()?),
        None => None,
    };
    let modules = match find("modules") {
        Some(raw) => Some(serde_json::from_str::<Vec<TestModuleSelection>>(raw).ok()?),
        None => None,
    };
    let test_env_url = find("test_env_url").map(|s| s.to_string());
    let project = find("project").map(|s| s.to_string());
    let base_url = find("base_url").map(|s| s.to_string());
    let flows = match find("flows") {
        Some(raw) => Some(serde_json::from_str::<Vec<TestFlowSelection>>(raw).ok()?),
        None => None,
    };
    Some(TestGenerateSelection {
        endpoints,
        modules,
        project,
        test_env_url,
        base_url,
        flows,
    })
}

/// Reads the generation target recorded in the approved manifest; manifests
/// written before #17 (no `target_kind` item) are `dotnet`.
pub(crate) fn target_from_manifest(ctx: &StoredContext) -> TestGenerationTarget {
    ctx.items
        .iter()
        .find(|i| i.key == "target_kind")
        .and_then(|i| i.content.trim().parse::<TestGenerationTarget>().ok())
        .unwrap_or(TestGenerationTarget::Dotnet)
}

fn generation_prepare_result(call: &AiCallRow) -> Result<TestGeneratePrepareResult, ApiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json)
        .map_err(|e| ApiError::internal(format!("ai_calls.context_manifest_json invalid: {e}")))?;
    let provider_ref = parse_provider_ref(&call.provider)?;
    let provider_label = provider_ref.e13_label();
    Ok(TestGeneratePrepareResult {
        ai_call_id: call.id.clone(),
        provider: provider_ref.byok(),
        connection_kind: provider_ref.kind(),
        provider_label: provider_label.clone(),
        display_name: provider_label,
        model: call.model.clone(),
        context_hash: call.context_hash.clone(),
        context_bytes: call.context_bytes.max(0) as u32,
        status: call.status.clone(),
        items: public_items(&ctx)
            .into_iter()
            .map(|i| AiContextItem {
                key: i.key,
                label: i.label,
                kind: i.kind,
                bytes: i.bytes,
                sha256: i.sha256,
                preview: i.preview,
                truncated: i.truncated,
            })
            .collect(),
        not_sent: ctx.not_sent,
    })
}

// ---------------------------------------------------------------------------
// Model output parsing + workspace validation (all-or-nothing)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct ParsedGeneratedFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedGeneration {
    pub summary: Option<String>,
    pub files: Vec<ParsedGeneratedFile>,
}

fn forbidden_e2e_directive_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\.\s*(?:skip|only|fixme)\s*\(|\b(?:xit|fit|xdescribe|fdescribe|xtest)\s*\(|\b(?:test|it|describe)\s*\.\s*(?:skip|only|fixme)\b",
        )
        .expect("e2e directive regex compiles")
    })
}

/// True when generated e2e text adds a skip/only/fixme directive (the product
/// never skips, disables or narrows tests through generated files).
pub(crate) fn has_forbidden_e2e_directive(content: &str) -> bool {
    forbidden_e2e_directive_regex().is_match(content)
}

fn is_valid_e2e_spec_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("e2e/") else {
        return false;
    };
    let Some(name) = rest.strip_suffix(E2E_SPEC_SUFFIX) else {
        return false;
    };
    !name.is_empty()
        && name.chars().count() <= MAX_E2E_SLUG_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// Deterministic template rule for a generated `playwright.config.ts` (#17):
/// imports `@playwright/test`, `testDir: './e2e'`, `use.baseURL` equal to the
/// selected base URL, `trace: 'retain-on-failure'` and no skip/only directive.
fn validate_e2e_config_content(content: &str, base_url: &str) -> Result<(), String> {
    let has_base_url = content.contains(&format!("'{base_url}'")) || content.contains(&format!("\"{base_url}\""));
    let ok = content.contains("@playwright/test")
        && content.contains("defineConfig")
        && content.contains("testDir")
        && (content.contains("'./e2e'") || content.contains("\"./e2e\""))
        && content.contains("baseURL")
        && has_base_url
        && content.contains("retain-on-failure")
        && !has_forbidden_e2e_directive(content);
    if ok {
        Ok(())
    } else {
        Err(format!(
            "generated {E2E_CONFIG_FILE} must be a Playwright defineConfig with testDir './e2e', use.baseURL = {base_url}, trace 'retain-on-failure' and no skip/only directive"
        ))
    }
}

/// Tolerant JSON extraction + strict validation of the generation format:
/// `{ "summary"?: "...", "files": [ { "path": "...", "content": "..." } ] }`.
/// Allowed paths depend on the target: `.cs`/`.csproj` for `dotnet`; `.ts` for
/// `angular_e2e` (`playwright.config.ts` / `e2e/<slug>.spec.ts`, checked later).
pub(crate) fn parse_generation_output(text: &str, target: TestGenerationTarget) -> Result<ParsedGeneration, String> {
    if text.len() > MAX_GENERATION_RESPONSE_BYTES {
        return Err("model response is too large to be a test generation proposal".to_string());
    }
    let trimmed = text.trim();
    let start = trimmed
        .find('{')
        .ok_or_else(|| "model response contains no JSON object".to_string())?;
    let end = trimmed
        .rfind('}')
        .ok_or_else(|| "model response contains no closing JSON brace".to_string())?;
    if end < start {
        return Err("model response JSON braces are malformed".to_string());
    }
    let value: Value = serde_json::from_str(&trimmed[start..=end])
        .map_err(|e| format!("model response is not valid JSON: {e}"))?;
    if !value.is_object() {
        return Err("model response must be a JSON object".to_string());
    }
    let summary = match value.get("summary") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                if t.chars().count() > MAX_GENERATED_SUMMARY_CHARS {
                    return Err(format!(
                        "summary is longer than {MAX_GENERATED_SUMMARY_CHARS} characters"
                    ));
                }
                Some(t.to_string())
            }
        }
        Some(_) => return Err("summary must be a string".to_string()),
    };
    let files_value = value
        .get("files")
        .and_then(|f| f.as_array())
        .ok_or_else(|| "generation proposal has no files array".to_string())?;
    if files_value.is_empty() || files_value.len() > MAX_GENERATED_FILES {
        return Err(format!(
            "generation proposal must contain 1..={MAX_GENERATED_FILES} files"
        ));
    }
    let mut files = Vec::with_capacity(files_value.len());
    let mut total_bytes = 0usize;
    for (idx, raw) in files_value.iter().enumerate() {
        let path_raw = raw
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("file {idx} has no path"))?;
        let path = normalize_rel_path(path_raw)
            .map_err(|e| format!("file {idx} path is not allowed: {}", e.message))?;
        let lower = path.to_ascii_lowercase();
        let extension_ok = match target {
            TestGenerationTarget::Dotnet => lower.ends_with(".cs") || lower.ends_with(".csproj"),
            TestGenerationTarget::AngularE2e => lower.ends_with(".ts"),
        };
        if !extension_ok {
            let expected = match target {
                TestGenerationTarget::Dotnet => ".cs or .csproj",
                TestGenerationTarget::AngularE2e => ".ts (e2e/<slug>.spec.ts or playwright.config.ts)",
            };
            return Err(format!(
                "file {path} must be a {expected} file (got a different extension)"
            ));
        }
        let content = raw
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("file {path} has no content"))?;
        if content.trim().is_empty() {
            return Err(format!("file {path} has empty content"));
        }
        if content.len() > MAX_GENERATED_FILE_BYTES {
            return Err(format!(
                "file {path} exceeds the {MAX_GENERATED_FILE_BYTES} byte limit"
            ));
        }
        if content.as_bytes().iter().take(1024).any(|b| *b == 0) {
            return Err(format!("file {path} is binary"));
        }
        total_bytes += content.len();
        if total_bytes > MAX_GENERATION_TOTAL_BYTES {
            return Err("generated files exceed the total size limit".to_string());
        }
        if files.iter().any(|f: &ParsedGeneratedFile| f.path == path) {
            return Err(format!("file {path} is listed more than once"));
        }
        files.push(ParsedGeneratedFile {
            path,
            content: content.to_string(),
        });
    }
    Ok(ParsedGeneration { summary, files })
}

pub(crate) struct BuiltGeneration {
    pub files: Vec<GeneratedTestFileRecord>,
    pub guard_result: String,
    pub test_expectation_changed: bool,
    pub expectation_files: Vec<String>,
}

pub(crate) enum BuildGenerationError {
    Bad(String),
    GuardBlocked {
        message: String,
        guard_result: String,
        files: Vec<String>,
    },
}

/// Validates the parsed files against the workspace: text-only `.cs`/`.csproj`
/// test files, new files added, existing test files only modified when the
/// guard allows it; computes hashes + unified diffs.
pub(crate) fn build_generation_files(
    root: &Path,
    files: &[ParsedGeneratedFile],
) -> Result<BuiltGeneration, BuildGenerationError> {
    let mut records: Vec<GeneratedTestFileRecord> = Vec::with_capacity(files.len());
    let mut patches: Vec<FilePatch> = Vec::new();
    let mut modify_indices: Vec<usize> = Vec::new();
    for file in files {
        let lower = file.path.to_ascii_lowercase();
        if lower.ends_with(".csproj") {
            if infer_dotnet_runner(&file.content).is_none() {
                return Err(BuildGenerationError::Bad(format!(
                    "generated project {} is not a .NET test project (no test SDK/framework reference)",
                    file.path
                )));
            }
        } else if !is_test_file(&file.path, &file.content) {
            return Err(BuildGenerationError::Bad(format!(
                "generated file {} is not a test file location",
                file.path
            )));
        }
        let existing = file_sha256(root, &file.path).map_err(|e| BuildGenerationError::Bad(e.message))?;
        let content_sha256 = ws_sha256_hex(file.content.as_bytes());
        match existing {
            Some(base_sha) => {
                let before = read_text(root, &file.path, MAX_GENERATED_FILE_BYTES as u64).map_err(|e| {
                    BuildGenerationError::Bad(format!(
                        "existing file {} cannot be modified: {}",
                        file.path, e.message
                    ))
                })?;
                if before == file.content {
                    return Err(BuildGenerationError::Bad(format!(
                        "generated file {} makes no change to the existing file",
                        file.path
                    )));
                }
                let diff = unified_diff(&file.path, &before, &file.content);
                if diff.unified.is_empty() {
                    return Err(BuildGenerationError::Bad(format!(
                        "generated file {} makes no change to the existing file",
                        file.path
                    )));
                }
                modify_indices.push(records.len());
                patches.push(FilePatch {
                    path: file.path.clone(),
                    before,
                    after: file.content.clone(),
                });
                records.push(GeneratedTestFileRecord {
                    path: file.path.clone(),
                    is_new: false,
                    change_type: "modify".to_string(),
                    content_sha256,
                    base_sha256: Some(base_sha),
                    diff: diff.unified,
                    content: file.content.clone(),
                    expectation_changed: false,
                });
            }
            None => {
                let diff = unified_diff(&file.path, "", &file.content);
                records.push(GeneratedTestFileRecord {
                    path: file.path.clone(),
                    is_new: true,
                    change_type: "add".to_string(),
                    content_sha256,
                    base_sha256: None,
                    diff: diff.unified,
                    content: file.content.clone(),
                    expectation_changed: false,
                });
            }
        }
    }
    let mut guard_result = "ok".to_string();
    let mut expectation_files: Vec<String> = Vec::new();
    if !patches.is_empty() {
        let guard = classify(&patches);
        match guard.result {
            GuardResult::Ok => {}
            GuardResult::ExpectationRequiresConfirm => {
                guard_result = "expectation_requires_confirm".to_string();
                for (patch_idx, decision) in guard.files.iter().enumerate() {
                    if decision.is_test_file && decision.expectation_touched {
                        if let Some(record_idx) = modify_indices.get(patch_idx) {
                            records[*record_idx].expectation_changed = true;
                            expectation_files.push(decision.path.clone());
                        }
                    }
                }
            }
            blocked => {
                let files: Vec<String> = guard
                    .files
                    .iter()
                    .filter(|f| f.blocked)
                    .map(|f| f.path.clone())
                    .collect();
                return Err(BuildGenerationError::GuardBlocked {
                    message: "The test guard blocked the generated changes (existing test removal, skip, disable or only directive).".to_string(),
                    guard_result: blocked.as_str().to_string(),
                    files,
                });
            }
        }
    }
    Ok(BuiltGeneration {
        files: records,
        guard_result,
        test_expectation_changed: !expectation_files.is_empty(),
        expectation_files,
    })
}

/// Validates the parsed `angular_e2e` files against the workspace (#17,
/// all-or-nothing): new `e2e/<slug>.spec.ts` files only, plus a new
/// `playwright.config.ts` only when the project has no Playwright config
/// (template: testDir './e2e', use.baseURL = selection base_url,
/// trace 'retain-on-failure'). Existing test/config files are never
/// overwritten, and skip/only/fixme directives are blocked by the guard.
pub(crate) fn build_e2e_generation_files(
    root: &Path,
    files: &[ParsedGeneratedFile],
    selection: &TestGenerateSelection,
) -> Result<BuiltGeneration, BuildGenerationError> {
    let base_url = selection
        .base_url
        .as_deref()
        .ok_or_else(|| BuildGenerationError::Bad("the selection has no base_url".to_string()))?;
    let existing_config = find_existing_playwright_config(root);
    let mut records: Vec<GeneratedTestFileRecord> = Vec::with_capacity(files.len());
    let mut patches: Vec<FilePatch> = Vec::with_capacity(files.len());
    let mut blocked_by_directive: Vec<String> = Vec::new();
    let mut has_config_file = false;
    let mut spec_count = 0usize;
    for file in files {
        if file.path == E2E_CONFIG_FILE {
            if let Some(existing) = &existing_config {
                let files = vec![file.path.clone()];
                return Err(BuildGenerationError::GuardBlocked {
                    message: format!(
                        "The workspace already has a Playwright config ({existing}); an existing config is never modified or overwritten."
                    ),
                    guard_result: "blocked_test_removal_or_skip".to_string(),
                    files,
                });
            }
            validate_e2e_config_content(&file.content, base_url)
                .map_err(BuildGenerationError::Bad)?;
            has_config_file = true;
        } else if is_valid_e2e_spec_path(&file.path) {
            let existing = file_sha256(root, &file.path).map_err(|e| BuildGenerationError::Bad(e.message))?;
            if existing.is_some() {
                return Err(BuildGenerationError::GuardBlocked {
                    message: format!(
                        "Generated file {} already exists; existing e2e test files are never overwritten or removed.",
                        file.path
                    ),
                    guard_result: "blocked_test_removal_or_skip".to_string(),
                    files: vec![file.path.clone()],
                });
            }
            if !file.content.contains("@playwright/test")
                || !(file.content.contains("test(") || file.content.contains("test ("))
            {
                return Err(BuildGenerationError::Bad(format!(
                    "generated e2e file {} must import '@playwright/test' and declare at least one test(...)",
                    file.path
                )));
            }
            spec_count += 1;
        } else {
            return Err(BuildGenerationError::Bad(format!(
                "generated file {} is not allowed for angular_e2e: only new e2e/<slug>.spec.ts files and, when the project has no config, {E2E_CONFIG_FILE}",
                file.path
            )));
        }
        if has_forbidden_e2e_directive(&file.content) {
            blocked_by_directive.push(file.path.clone());
        }
        let content_sha256 = ws_sha256_hex(file.content.as_bytes());
        let diff = unified_diff(&file.path, "", &file.content);
        patches.push(FilePatch {
            path: file.path.clone(),
            before: String::new(),
            after: file.content.clone(),
        });
        records.push(GeneratedTestFileRecord {
            path: file.path.clone(),
            is_new: true,
            change_type: "add".to_string(),
            content_sha256,
            base_sha256: None,
            diff: diff.unified,
            content: file.content.clone(),
            expectation_changed: false,
        });
    }
    if spec_count == 0 {
        return Err(BuildGenerationError::Bad(
            "generation proposal contains no e2e/<slug>.spec.ts test file".to_string(),
        ));
    }
    if existing_config.is_none() && !has_config_file {
        return Err(BuildGenerationError::Bad(format!(
            "{E2E_CONFIG_FILE} is required because the workspace has no Playwright config"
        )));
    }
    let mut blocked_files: Vec<String> = blocked_by_directive;
    if !patches.is_empty() {
        let guard = classify(&patches);
        if guard.result != GuardResult::Ok {
            for decision in &guard.files {
                if decision.blocked && !blocked_files.contains(&decision.path) {
                    blocked_files.push(decision.path.clone());
                }
            }
        }
    }
    if !blocked_files.is_empty() {
        blocked_files.sort();
        return Err(BuildGenerationError::GuardBlocked {
            message: "The test guard blocked the generated e2e files: skip/only/fixme directives are never allowed in generated tests."
                .to_string(),
            guard_result: "blocked_test_removal_or_skip".to_string(),
            files: blocked_files,
        });
    }
    records.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(BuiltGeneration {
        files: records,
        guard_result: "ok".to_string(),
        test_expectation_changed: false,
        expectation_files: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Completing a `generate_tests` AI call (called from `ai.decide`)
// ---------------------------------------------------------------------------

pub(crate) fn finish_generation_ai_call(
    engine: &Engine,
    call: &AiCallRow,
    response_text: &str,
    http_status: Option<i64>,
    response_sha256: &str,
    finished: &str,
) -> Result<Value, ApiError> {
    let fail = |code: ErrorCode, message: &str, details: Value| {
        fail_generation_call(engine, &call.id, code, message, http_status, Some(response_sha256), details)
    };
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).map_err(|_| {
        fail(
            ErrorCode::TestGenerationBadResponse,
            "The stored context manifest of this AI call is invalid.",
            json!({}),
        )
    })?;
    let Some(selection) = selection_from_manifest(&ctx) else {
        return Err(fail(
            ErrorCode::TestGenerationBadResponse,
            "The approved context does not contain a valid selection.",
            json!({}),
        ));
    };
    let (Some(session_id), Some(workspace_id)) = (call.session_id.clone(), call.workspace_id.clone()) else {
        return Err(fail(
            ErrorCode::TestGenerationBadResponse,
            "The AI call has no session/workspace.",
            json!({}),
        ));
    };
    let workspace = {
        let conn = engine.db.conn();
        workspaces::get(&conn, &workspace_id).map_err(map_store_error)?
    };
    let Some(workspace) = workspace else {
        return Err(fail(
            ErrorCode::TestGenerationBadResponse,
            "The workspace of this generation no longer exists.",
            json!({}),
        ));
    };
    let target = target_from_manifest(&ctx);
    let root = Path::new(&workspace.path);
    let parsed = match parse_generation_output(response_text, target) {
        Ok(p) => p,
        Err(message) => {
            return Err(fail(
                ErrorCode::TestGenerationBadResponse,
                &message,
                json!({ "reason": "invalid_generation_output" }),
            ))
        }
    };
    let built = match target {
        TestGenerationTarget::Dotnet => build_generation_files(root, &parsed.files),
        TestGenerationTarget::AngularE2e => build_e2e_generation_files(root, &parsed.files, &selection),
    };
    let built = match built {
        Ok(b) => b,
        Err(BuildGenerationError::GuardBlocked {
            message,
            guard_result,
            files,
        }) => {
            return Err(fail(
                ErrorCode::FixGuardBlocked,
                &message,
                json!({
                    "reason": "test_guard_blocked",
                    "guard_result": guard_result,
                    "files": files,
                }),
            ))
        }
        Err(BuildGenerationError::Bad(message)) => {
            return Err(fail(
                ErrorCode::TestGenerationBadResponse,
                &message,
                json!({ "reason": "invalid_generated_files" }),
            ))
        }
    };
    let files_json = serde_json::to_string(&built.files)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let selection_json = serde_json::to_string(&selection)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let expectation_json = serde_json::to_string(&built.expectation_files)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let generated_id = new_id();
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            generated_repo::insert(
                tx,
                &NewGeneratedTestRow {
                    id: &generated_id,
                    session_id: &session_id,
                    workspace_id: &workspace_id,
                    target: target.as_str(),
                    ai_call_id: Some(&call.id),
                    selection_json: &selection_json,
                    files_json: &files_json,
                    state: "proposed",
                    guard_result: &built.guard_result,
                    test_expectation_changed: built.test_expectation_changed,
                    expectation_change_files_json: &expectation_json,
                    created_at: finished,
                },
            )?;
            ai_repo::mark_succeeded(tx, &call.id, finished, http_status, Some(response_sha256))?;
            Ok(())
        })
        .map_err(map_write_error)?;
    }
    engine.emit(Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: Some(call.id.clone()),
        status: "succeeded".to_string(),
        fix_id: None,
    }));
    to_value(AiDecideResult {
        ai_call_id: call.id.clone(),
        status: "succeeded".to_string(),
        decision: AiCallDecision::Approve,
        fix_id: None,
        guard_result: Some(built.guard_result),
        summary: parsed.summary,
        generated_test_id: Some(generated_id),
    })
}

// ---------------------------------------------------------------------------
// Row → DTO + project resolution
// ---------------------------------------------------------------------------

pub(crate) fn parse_generated_files(raw: &str) -> Result<Vec<GeneratedTestFileRecord>, ApiError> {
    serde_json::from_str(raw)
        .map_err(|e| ApiError::internal(format!("generated_tests.files_json invalid: {e}")))
}

pub(crate) fn parse_expectation_files(row: &GeneratedTestRow) -> Result<Vec<String>, ApiError> {
    serde_json::from_str(&row.expectation_change_files_json).map_err(|e| {
        ApiError::internal(format!("generated_tests.expectation_change_files_json invalid: {e}"))
    })
}

fn generated_test_dto(row: &GeneratedTestRow) -> Result<GeneratedTest, ApiError> {
    let target: TestGenerationTarget = row
        .target
        .parse()
        .map_err(|e: String| ApiError::internal(format!("generated_tests.target: {e}")))?;
    let selection: TestGenerateSelection = serde_json::from_str(&row.selection_json)
        .map_err(|e| ApiError::internal(format!("generated_tests.selection_json invalid: {e}")))?;
    let records = parse_generated_files(&row.files_json)?;
    let files = records
        .into_iter()
        .map(|r| GeneratedTestFile {
            path: r.path,
            is_new: r.is_new,
            change_type: r.change_type,
            content_sha256: r.content_sha256,
            diff: r.diff,
            content: Some(r.content),
            expectation_changed: r.expectation_changed,
        })
        .collect();
    let expectation_change_files = parse_expectation_files(row)?;
    Ok(GeneratedTest {
        id: row.id.clone(),
        session_id: row.session_id.clone(),
        target,
        selection,
        files,
        state: row.state.clone(),
        approval_id: row.approval_id.clone(),
        snapshot_id: row.snapshot_id.clone(),
        ai_call_id: row.ai_call_id.clone(),
        run_id: row.run_id.clone(),
        test_expectation_changed: row.test_expectation_changed,
        expectation_change_files,
        created_at: row.created_at.clone(),
        written_at: row.written_at.clone(),
    })
}

pub(crate) fn prepare_write_result_from_row(
    row: &duyarga_store::rows::ApprovalRow,
) -> Result<TestGeneratePrepareWriteResult, ApiError> {
    let payload: TestWriteApprovalPayload = serde_json::from_str(&row.payload_json)
        .map_err(|e| ApiError::internal(format!("approvals.payload_json invalid: {e}")))?;
    Ok(TestGeneratePrepareWriteResult {
        approval_id: row.id.clone(),
        payload_hash: row.payload_hash.clone(),
        payload,
    })
}

pub(crate) enum ProjectResolveError {
    MissingSelected(String),
    NoTestProject,
}

/// Picks the workspace-relative `.csproj`/`.sln` the generated tests run with:
/// the selected project, else a generated `.csproj`, else the single test
/// project (or the solution) discovered on disk.
pub(crate) fn resolve_generation_test_project(
    root: &Path,
    selected: Option<&str>,
    records: &[GeneratedTestFileRecord],
) -> Result<String, ProjectResolveError> {
    if let Some(project) = selected {
        let exists = file_sha256(root, project).ok().flatten().is_some();
        let generated = records.iter().any(|r| r.path == project);
        if exists || generated {
            return Ok(project.to_string());
        }
        return Err(ProjectResolveError::MissingSelected(project.to_string()));
    }
    if let Some(record) = records
        .iter()
        .find(|r| r.path.to_ascii_lowercase().ends_with(".csproj"))
    {
        return Ok(record.path.clone());
    }
    let discovery = discover_dotnet(root);
    match discovery.test_projects.len() {
        0 => Err(ProjectResolveError::NoTestProject),
        1 => Ok(discovery.test_projects[0].rel_path.clone()),
        _ => Ok(discovery
            .solution
            .clone()
            .unwrap_or_else(|| discovery.test_projects[0].rel_path.clone())),
    }
}

fn framework_unsupported_generation(
    target: TestGenerationTarget,
    reason: &str,
    message: &str,
) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestFrameworkUnsupported,
        format!("{message} Supported frameworks: .NET/C# + Angular/TypeScript."),
        json!({
            "framework": target.as_str(),
            "target": target.as_str(),
            "reason": reason,
            "supported_frameworks": ["dotnet", "angular"],
            "supported_label": ".NET/C# + Angular/TypeScript",
        }),
    )
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

impl Engine {
    pub(crate) fn cmd_tests_generate_prepare(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsGeneratePrepareParams = parse_params(params)?;
        let target = p.target;
        let selection = match target {
            TestGenerationTarget::Dotnet => validate_selection(&p.selection)?,
            TestGenerationTarget::AngularE2e => validate_e2e_selection(&p.selection)?,
        };
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let workspace = self
            .active_workspace_row()?
            .ok_or_else(|| ApiError::new(ErrorCode::NoActiveWorkspace, "No active workspace is selected."))?;
        let root = Path::new(&workspace.path);
        duyarga_scan::walk::normalize_root(root).map_err(crate::mapping::map_scan_error)?;
        match target {
            TestGenerationTarget::Dotnet => {
                if let Some(project) = &selection.project {
                    let exists = file_sha256(root, project)
                        .map_err(|e| ApiError::internal(e.message))?
                        .is_some();
                    if !exists {
                        return Err(invalid_field(
                            "selection.project",
                            format!("selected project {project} does not exist in the workspace"),
                            "not_found",
                        ));
                    }
                }
                let discovery = discover_dotnet(root);
                if !has_dotnet_files(&discovery) {
                    return Err(framework_unsupported_generation(
                        target,
                        "not_detected",
                        "No .NET/C# project was found in this workspace.",
                    ));
                }
            }
            TestGenerationTarget::AngularE2e => {
                let discovery = discover_angular(root);
                if !discovery.has_angular_json {
                    return Err(framework_unsupported_generation(
                        target,
                        "not_angular",
                        "No angular.json (Angular/TypeScript project) was found in this workspace.",
                    ));
                }
            }
        }
        let connection = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        let Some(connection) = connection else {
            return Err(crate::ai_cmd::ai_key_missing(None));
        };
        let provider_ref = ProviderRef::parse(&connection.provider).map_err(map_ai_error)?;

        // Idempotency (§5.5): same client_request_id → same pending ai_call.
        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                ai_repo::call_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(existing) = existing {
                if existing.purpose == "generate_tests"
                    && existing.linked_entity_id.as_deref() == Some(workspace.id.as_str())
                {
                    if existing.status == "awaiting_approval" {
                        let ctx: StoredContext = serde_json::from_str(&existing.context_manifest_json)
                            .map_err(|e| ApiError::internal(e.to_string()))?;
                        if selection_from_manifest(&ctx).as_ref() != Some(&selection)
                            || target_from_manifest(&ctx) != target
                        {
                            return Err(ApiError::param(
                                "client_request_id",
                                "client_request_id was already used for a different selection",
                            ));
                        }
                        return to_value(generation_prepare_result(&existing)?);
                    }
                    return Err(ai_call_already_decided(&existing));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another AI call",
                ));
            }
        }

        let now = now_utc();
        let session_id = self.ensure_test_session(&workspace.id, &now)?;
        let instruction = match target {
            TestGenerationTarget::Dotnet => GENERATION_INSTRUCTION,
            TestGenerationTarget::AngularE2e => E2E_GENERATION_INSTRUCTION,
        };
        let mut items = vec![build_item(
            "instruction",
            "Talimat",
            "system",
            instruction,
        )];
        items.extend(build_selection_items(target, &selection)?);
        let rules = self.rules_snapshot();
        match target {
            TestGenerationTarget::Dotnet => {
                items.extend(build_project_context_items(root, &selection, &rules)?);
            }
            TestGenerationTarget::AngularE2e => {
                items.extend(build_e2e_project_context_items(root, &selection, &rules)?);
            }
        }
        let ctx = StoredContext {
            schema: CONTEXT_SCHEMA.to_string(),
            provider: connection.provider.clone(),
            model: connection.model.clone(),
            request_kind: "generate_tests".to_string(),
            items,
            not_sent: vec![
                "projenin geri kalanı".to_string(),
                "seçilmeyen dosyalar".to_string(),
                "seçilmeyen uç noktalar, modüller ve akışlar".to_string(),
                "kaynak kod dosyaları (test/proje dosyaları dışında)".to_string(),
            ],
        };
        let (manifest_json, hash, bytes) = manifest_json_and_hash(&ctx)?;
        match provider_ref {
            ProviderRef::Byok(provider) => {
                let _ = build_provider_request(
                    provider,
                    &connection.model,
                    connection.base_url.as_deref(),
                    "manifest-only",
                    &ctx,
                    &hash,
                )
                .map_err(map_ai_error)?;
            }
            ProviderRef::Local(endpoint) => {
                let rendered = render_context(&ctx).map_err(map_ai_error)?;
                local::build_local_request(endpoint.base_url, &connection.model, &rendered)
                    .map_err(map_ai_error)?;
            }
            ProviderRef::Cli(_) => {}
        }
        let call_id = new_id();
        {
            let conn = self.db.conn();
            ai_repo::insert_call(
                &conn,
                &duyarga_store::rows::NewAiCallRow {
                    id: &call_id,
                    session_id: Some(&session_id),
                    workspace_id: Some(&workspace.id),
                    provider: &connection.provider,
                    model: &connection.model,
                    base_url: connection.base_url.as_deref(),
                    purpose: "generate_tests",
                    linked_entity_type: Some("test_generation"),
                    linked_entity_id: Some(&workspace.id),
                    context_manifest_json: &manifest_json,
                    context_hash: &hash,
                    context_bytes: bytes as i64,
                    status: "awaiting_approval",
                    decided_at: None,
                    decided_by: None,
                    client_request_id: client_request_id.as_deref(),
                    created_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }
        let call = {
            let conn = self.db.conn();
            ai_repo::get_call(&conn, &call_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("ai_call vanished after insert"))?;
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: Some(call_id),
            status: "awaiting_approval".to_string(),
            fix_id: None,
        }));
        to_value(generation_prepare_result(&call)?)
    }

    pub(crate) fn cmd_tests_generate_prepare_write(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsGeneratePrepareWriteParams = parse_params(params)?;
        let gid = p.generated_test_id.trim();
        if gid.is_empty() {
            return Err(ApiError::param("generated_test_id", "generated_test_id must not be empty"));
        }
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let gt = {
            let conn = self.db.conn();
            generated_repo::get(&conn, gid).map_err(map_store_error)?
        }
        .ok_or_else(|| generated_test_not_found(gid))?;

        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(row) = existing {
                if row.subject_type == "generated_test" && row.subject_id == gt.id {
                    if row.status == "pending" {
                        return to_value(prepare_write_result_from_row(&row)?);
                    }
                    return Err(approval_already_decided(&row));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another approval",
                ));
            }
        }
        if let Some(pending) = {
            let conn = self.db.conn();
            approvals::pending_for_subject(&conn, "generated_test", &gt.id).map_err(map_store_error)?
        } {
            return to_value(prepare_write_result_from_row(&pending)?);
        }
        if gt.state != "proposed" {
            let latest = {
                let conn = self.db.conn();
                approvals::latest_for_subject(&conn, "generated_test", &gt.id).map_err(map_store_error)?
            };
            if let Some(row) = latest {
                return Err(approval_already_decided(&row));
            }
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The generated test proposal is no longer proposed.",
                json!({ "generated_test_id": gt.id, "state": gt.state, "reason": "not_proposed" }),
            ));
        }
        let workspace = {
            let conn = self.db.conn();
            workspaces::get(&conn, &gt.workspace_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("workspace of the generated test is missing"))?;
        let root = Path::new(&workspace.path);
        let records = parse_generated_files(&gt.files_json)?;
        let selection: TestGenerateSelection = serde_json::from_str(&gt.selection_json)
            .map_err(|e| ApiError::internal(format!("generated_tests.selection_json invalid: {e}")))?;
        let expectation_files = parse_expectation_files(&gt)?;

        // Re-verify the target files on disk (no overwrite of changed files).
        let mut changed: Vec<String> = Vec::new();
        for record in &records {
            if ws_sha256_hex(record.content.as_bytes()) != record.content_sha256 {
                return Err(ApiError::internal(format!(
                    "generated_tests.files_json content hash mismatch for {}",
                    record.path
                )));
            }
            let current = file_sha256(root, &record.path).map_err(|e| ApiError::internal(e.message))?;
            match record.change_type.as_str() {
                "modify" => {
                    if current.as_deref() != record.base_sha256.as_deref() {
                        changed.push(record.path.clone());
                    }
                }
                "add" => {
                    if current.is_some() {
                        changed.push(record.path.clone());
                    }
                }
                _ => {
                    return Err(ApiError::internal(format!(
                        "generated_tests.files_json has an unknown change_type for {}",
                        record.path
                    )))
                }
            }
        }
        if !changed.is_empty() {
            return Err(ApiError::with_details(
                ErrorCode::TargetFileChanged,
                "Target files changed after the proposal; nothing will be overwritten.",
                json!({
                    "generated_test_id": gt.id,
                    "files": changed,
                    "reason": "file_hash_changed",
                    "retryable": true,
                }),
            ));
        }
        let target: TestGenerationTarget = gt
            .target
            .parse()
            .map_err(|e: String| ApiError::internal(format!("generated_tests.target: {e}")))?;
        let test_project = match target {
            TestGenerationTarget::Dotnet => {
                match resolve_generation_test_project(root, selection.project.as_deref(), &records) {
                    Ok(project) => project,
                    Err(ProjectResolveError::MissingSelected(project)) => {
                        return Err(ApiError::with_details(
                            ErrorCode::TargetFileChanged,
                            format!("Selected test project {project} no longer exists."),
                            json!({ "generated_test_id": gt.id, "files": [project], "reason": "project_missing", "retryable": true }),
                        ))
                    }
                    Err(ProjectResolveError::NoTestProject) => {
                        return Err(framework_unsupported_generation(
                            TestGenerationTarget::Dotnet,
                            "no_test_projects",
                            "No runnable .NET/C# test project exists and the proposal adds none.",
                        ))
                    }
                }
            }
            TestGenerationTarget::AngularE2e => {
                // The Playwright config the run will use: an existing project
                // config, else the generated `playwright.config.ts`.
                find_existing_playwright_config(root)
                    .unwrap_or_else(|| {
                        records
                            .iter()
                            .find(|r| r.path == E2E_CONFIG_FILE)
                            .map(|r| r.path.clone())
                            .unwrap_or_else(|| E2E_CONFIG_FILE.to_string())
                    })
            }
        };
        let files: Vec<TestWriteFile> = records
            .iter()
            .map(|r| TestWriteFile {
                path: r.path.clone(),
                change_type: r.change_type.clone(),
                is_new: r.is_new,
                content_sha256: r.content_sha256.clone(),
                content: r.content.clone(),
                diff: r.diff.clone(),
            })
            .collect();
        let new_count = files.iter().filter(|f| f.is_new).count();
        let modify_count = files.len() - new_count;
        let requires: Vec<String> = if gt.test_expectation_changed {
            vec!["test_expectation_change".to_string()]
        } else {
            Vec::new()
        };
        let mut statements = vec![
            format!("{new_count} yeni dosya yazılacak; {modify_count} mevcut dosya değiştirilecek."),
        ];
        match target {
            TestGenerationTarget::Dotnet => {
                statements.push(
                    "Onaylarsan testler projedeki mevcut .NET test kurulumunda çalıştırılacak.".to_string(),
                );
            }
            TestGenerationTarget::AngularE2e => {
                let base_url = selection.base_url.as_deref().unwrap_or("");
                statements.push(format!(
                    "Onaylarsan testler Playwright (Chromium) ile {base_url} adresine karşı çalıştırılacak."
                ));
                if records.iter().any(|r| r.path == E2E_CONFIG_FILE && r.is_new) {
                    statements.push(format!(
                        "{E2E_CONFIG_FILE} yeni dosya olarak yazılacak (testDir './e2e', use.baseURL {base_url}, trace 'retain-on-failure')."
                    ));
                }
            }
        }
        if gt.test_expectation_changed {
            statements.push(format!(
                "Test beklentisi değişikliği: {}. Onaylarsan bu değişiklik raporda ayrı bir kalem olarak gösterilir.",
                expectation_files.join(", ")
            ));
        }
        let payload = TestWriteApprovalPayload {
            kind: "test_write".to_string(),
            generated_test_id: gt.id.clone(),
            target,
            session_id: gt.session_id.clone(),
            test_env_url: match target {
                TestGenerationTarget::Dotnet => selection.test_env_url.clone(),
                TestGenerationTarget::AngularE2e => selection.base_url.clone(),
            },
            test_project,
            files,
            run_after_approval: true,
            test_expectation_changed: gt.test_expectation_changed,
            expectation_change_files: expectation_files,
            requires_confirmations: requires,
            statements,
            reversibility: "Geri alınabilir: yazmadan önce geri dönüş noktası (snapshot) oluşturulur.".to_string(),
        };
        let payload_value = serde_json::to_value(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_hash = hash_canonical(&payload_value).map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_json = serde_json::to_string(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let approval_id = new_id();
        let now = now_utc();
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                approvals::insert(
                    tx,
                    &NewApprovalRow {
                        id: &approval_id,
                        session_id: Some(&gt.session_id),
                        kind: "test_write",
                        subject_type: "generated_test",
                        subject_id: &gt.id,
                        payload_json: &payload_json,
                        payload_hash: &payload_hash,
                        confirmations_json: None,
                        client_request_id: client_request_id.as_deref(),
                        requested_at: &now,
                    },
                )?;
                generated_repo::set_approval(tx, &gt.id, &approval_id)?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        to_value(TestGeneratePrepareWriteResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_tests_generate_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsGenerateGetParams = parse_params(params)?;
        let gid = p.generated_test_id.trim();
        if gid.is_empty() {
            return Err(ApiError::param("generated_test_id", "generated_test_id must not be empty"));
        }
        let row = {
            let conn = self.db.conn();
            generated_repo::get(&conn, gid).map_err(map_store_error)?
        }
        .ok_or_else(|| generated_test_not_found(gid))?;
        to_value(generated_test_dto(&row)?)
    }
}

// ---------------------------------------------------------------------------
// Approving / rejecting / invalidating a `test_write` approval
// (called from `approvals.decide`)
// ---------------------------------------------------------------------------

pub(crate) fn invalidate_test_write(
    engine: &Engine,
    approval_id: &str,
    generated_test_id: &str,
    now: &str,
    reason: &str,
    mark_generated_failed: bool,
) {
    let mut conn = engine.db.conn();
    let _ = immediate_transaction(&mut conn, |tx| {
        approvals::invalidate(tx, approval_id, now, reason)?;
        if mark_generated_failed {
            generated_repo::mark_failed(tx, generated_test_id)?;
        }
        Ok(())
    });
}

fn fail_test_write(
    engine: &Engine,
    approval_id: &str,
    generated_test_id: &str,
    now: &str,
    reason: &str,
    message: &str,
) -> ApiError {
    {
        let mut conn = engine.db.conn();
        let result_json = json!({ "generated_test_id": generated_test_id, "error": reason }).to_string();
        let _ = immediate_transaction(&mut conn, |tx| {
            approvals::mark_failed(tx, approval_id, now, reason, &result_json)?;
            generated_repo::mark_failed(tx, generated_test_id)?;
            Ok(())
        });
    }
    ApiError::with_details(
        ErrorCode::FixApplyFailed,
        message,
        json!({ "approval_id": approval_id, "generated_test_id": generated_test_id, "reason": reason }),
    )
}

pub(crate) struct TestWriteOutcome {
    pub generated_test_id: String,
    pub test_run_id: Option<String>,
}

/// Executes an approved `test_write`: re-verifies the target files, snapshots
/// them, writes the generated content atomically, marks the proposal
/// `approved_written` and starts the `generated_tests` run (async). A run that
/// cannot be started (e.g. another run is active) leaves the proposal
/// `approved_written` and is recorded in the approval result.
pub(crate) fn approve_test_write(
    engine: &Engine,
    approval: &duyarga_store::rows::ApprovalRow,
    payload_value: &Value,
    merged: &ApprovalConfirmations,
    now: &str,
) -> Result<TestWriteOutcome, ApiError> {
    let payload: TestWriteApprovalPayload = serde_json::from_value(payload_value.clone())
        .map_err(|e| ApiError::internal(format!("test_write payload invalid: {e}")))?;
    let gt = {
        let conn = engine.db.conn();
        generated_repo::get(&conn, &approval.subject_id).map_err(map_store_error)?
    };
    let Some(gt) = gt else {
        invalidate_test_write(engine, &approval.id, &approval.subject_id, now, "generated_test_missing", false);
        return Err(ApiError::with_details(
            ErrorCode::ApprovalContextChanged,
            "The generated test proposal of this approval no longer exists.",
            json!({ "approval_id": approval.id, "generated_test_id": approval.subject_id, "reason": "generated_test_missing", "retryable": false }),
        ));
    };
    if gt.state != "proposed" {
        invalidate_test_write(engine, &approval.id, &gt.id, now, "not_proposed", false);
        return Err(ApiError::with_details(
            ErrorCode::ApprovalContextChanged,
            "The generated test proposal is no longer proposed; the approval was invalidated.",
            json!({ "approval_id": approval.id, "generated_test_id": gt.id, "state": gt.state, "reason": "not_proposed", "retryable": false }),
        ));
    }
    let workspace = {
        let conn = engine.db.conn();
        workspaces::get(&conn, &gt.workspace_id).map_err(map_store_error)?
    }
    .ok_or_else(|| ApiError::internal("workspace of the generated test is missing"))?;
    let root = Path::new(&workspace.path);
    let records = parse_generated_files(&gt.files_json)?;

    // Integrity: the approval payload must match the stored proposal bytes.
    if payload.generated_test_id != gt.id || payload.files.len() != records.len() {
        invalidate_test_write(engine, &approval.id, &gt.id, now, "context_changed", true);
        return Err(ApiError::with_details(
            ErrorCode::ApprovalContextChanged,
            "The approval payload no longer matches the generated test proposal.",
            json!({ "approval_id": approval.id, "generated_test_id": gt.id, "reason": "payload_mismatch", "retryable": true }),
        ));
    }
    for (file, record) in payload.files.iter().zip(records.iter()) {
        if file.path != record.path
            || file.content_sha256 != record.content_sha256
            || ws_sha256_hex(file.content.as_bytes()) != file.content_sha256
        {
            invalidate_test_write(engine, &approval.id, &gt.id, now, "context_changed", true);
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The approval payload no longer matches the generated test proposal.",
                json!({ "approval_id": approval.id, "generated_test_id": gt.id, "reason": "payload_mismatch", "retryable": true }),
            ));
        }
    }

    // Re-verify target files on disk at decide time.
    let mut changed: Vec<String> = Vec::new();
    for record in &records {
        let current = file_sha256(root, &record.path).map_err(|e| ApiError::internal(e.message))?;
        match record.change_type.as_str() {
            "modify" => {
                if current.as_deref() != record.base_sha256.as_deref() {
                    changed.push(record.path.clone());
                }
            }
            "add" => {
                if current.is_some() {
                    changed.push(record.path.clone());
                }
            }
            _ => {}
        }
    }
    if !changed.is_empty() {
        invalidate_test_write(engine, &approval.id, &gt.id, now, "context_changed", true);
        return Err(ApiError::with_details(
            ErrorCode::TargetFileChanged,
            "Target files changed before the write was approved; the approval was invalidated.",
            json!({
                "approval_id": approval.id,
                "generated_test_id": gt.id,
                "reason": "file_hash_changed",
                "files": changed,
                "retryable": true,
            }),
        ));
    }

    // Expectation changes require the explicit confirmation flag.
    if gt.test_expectation_changed && merged.test_expectation_change != Some(true) {
        return Err(ApiError::with_details(
            ErrorCode::ApprovalConfirmationRequired,
            "This proposal changes test expectations; confirm with test_expectation_change=true.",
            json!({
                "approval_id": approval.id,
                "generated_test_id": gt.id,
                "required": ["test_expectation_change"],
            }),
        ));
    }

    // Consume the single-use approval (pending → approved).
    let confirmations_json = approval_confirmations_json(merged);
    let approved = {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            approvals::mark_approved(tx, &approval.id, now, LOCAL_USER, confirmations_json.as_deref())
        })
        .map_err(map_write_error)?
    };
    if !approved {
        let current = {
            let conn = engine.db.conn();
            approvals::get(&conn, &approval.id).map_err(map_store_error)?
        }
        .ok_or_else(|| crate::engine::approval_not_found(&approval.id))?;
        return Err(approval_already_decided(&current));
    }

    // Snapshot → atomic write → record snapshot + approved_written.
    let snapshot_id = new_id();
    let snapshot_dir = engine.data_dir.join("snapshots").join(&snapshot_id);
    let paths: Vec<String> = payload.files.iter().map(|f| f.path.clone()).collect();
    let taken = match take_snapshot(&snapshot_dir, root, &paths) {
        Ok(t) => t,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&snapshot_dir);
            return Err(fail_test_write(
                engine,
                &approval.id,
                &gt.id,
                &now_utc(),
                "snapshot_failed",
                &format!("Creating the rollback snapshot failed: {}", e.message),
            ));
        }
    };
    let writes: Vec<(String, Vec<u8>)> = payload
        .files
        .iter()
        .map(|f| (f.path.clone(), f.content.as_bytes().to_vec()))
        .collect();
    let written = match apply_writes(root, &writes) {
        Ok(w) => w,
        Err(e) => {
            let _ = restore_snapshot(&snapshot_dir, root, &taken.manifest);
            let _ = std::fs::remove_dir_all(&snapshot_dir);
            return Err(fail_test_write(
                engine,
                &approval.id,
                &gt.id,
                &now_utc(),
                "write_failed",
                &format!("Writing the approved generated tests failed (snapshot restored): {}", e.message),
            ));
        }
    };
    let after_hashes: HashMap<String, String> = written.into_iter().collect();
    let mut manifest: Vec<ManifestEntry> = taken.manifest.clone();
    for entry in &mut manifest {
        entry.sha256_after = after_hashes.get(&entry.path).cloned();
    }
    let manifest_json = serde_json::to_string(&manifest).map_err(|e| ApiError::internal(e.to_string()))?;
    {
        let mut conn = engine.db.conn();
        let persisted: Result<(), StoreError> = immediate_transaction(&mut conn, |tx| {
            snapshots::insert(
                tx,
                &NewSnapshotRow {
                    id: &snapshot_id,
                    session_id: &gt.session_id,
                    workspace_id: &gt.workspace_id,
                    purpose: "test_write",
                    ref_id: &gt.id,
                    dir_path: &format!("snapshots/{snapshot_id}"),
                    manifest_json: &manifest_json,
                    file_count: taken.file_count,
                    bytes: taken.bytes,
                    created_at: now,
                },
            )?;
            let changed = generated_repo::mark_approved_written(tx, &gt.id, &approval.id, &snapshot_id, now)?;
            if !changed {
                return Err(StoreError::invalid("generated test is no longer proposed"));
            }
            Ok(())
        });
        if let Err(e) = persisted {
            let _ = restore_snapshot(&snapshot_dir, root, &manifest);
            let _ = std::fs::remove_dir_all(&snapshot_dir);
            return Err(fail_test_write(
                engine,
                &approval.id,
                &gt.id,
                &now_utc(),
                "apply_record_failed",
                &format!("Recording the approved generated tests failed (snapshot restored): {}", e.message),
            ));
        }
    }

    // Automatically run the generated tests (async like tests.run, trigger
    // `generated_tests`, results `is_generated=1`). A start failure (another
    // run active, missing target) is recorded; the proposal stays written.
    let mut test_run_id: Option<String> = None;
    let mut run_start_error: Option<String> = None;
    let run_framework = if payload.target == TestGenerationTarget::AngularE2e {
        TestFramework::AngularE2e
    } else {
        TestFramework::Dotnet
    };
    let run_target = if payload.target == TestGenerationTarget::AngularE2e {
        None
    } else {
        Some(payload.test_project.clone())
    };
    match engine.start_test_run_internal(StartRunSpec {
        workspace: workspace.clone(),
        framework: run_framework,
        explicit_target: run_target,
        filter: None,
        filter_exact: false,
        trigger: "generated_tests",
        is_generated: true,
        session_id: Some(gt.session_id.clone()),
    }) {
        Ok(row) => {
            {
                let conn = engine.db.conn();
                let _ = generated_repo::set_run(&conn, &gt.id, &row.id);
            }
            test_run_id = Some(row.id);
        }
        Err(err) => {
            run_start_error = Some(err.code_str().to_string());
        }
    }
    let executed_at = now_utc();
    let result_json = json!({
        "generated_test_id": gt.id,
        "snapshot_id": snapshot_id,
        "test_run_id": test_run_id,
        "test_project": payload.test_project,
        "files_written": payload.files.len(),
        "test_expectation_changed": gt.test_expectation_changed,
        "run_start_error": run_start_error,
    })
    .to_string();
    let executed = {
        let conn = engine.db.conn();
        approvals::mark_executed(&conn, &approval.id, &executed_at, &result_json).map_err(map_write_error)?
    };
    if !executed {
        return Err(ApiError::internal("approval could not be marked executed"));
    }
    Ok(TestWriteOutcome {
        generated_test_id: gt.id,
        test_run_id,
    })
}
