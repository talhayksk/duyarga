//! Evidence report content model (#10): one deterministic model built from the
//! read-only session snapshot (`store::repos::reports::load_session_report`).
//! Every string coming from session data passes through `mask::redact`; the
//! model never includes AI context content or any AI key (keys are not in the
//! database at all).

use crate::error::ReportError;
use crate::families::{
    active_check_class_label, classify_family, compare_groups, group_summary, Family, FamilyInput,
};
use crate::mask::redact;
use duyarga_contract::commands::{
    CiSummary, FixFileItem, ReportContent, ReportField, ReportGroup, ReportItem, ReportSection,
    ReportSeverityCounts, ReportSummary, ReportTable,
};
use duyarga_contract::finding::Location;
use duyarga_contract::vocab::{CiStatus, FindingStatus, ReportFormat, Severity};
use duyarga_store::repos::reports::SessionReportData;
use duyarga_store::rows::{
    ActiveEvidenceViewRow, ActiveRunRow, AiCallRow, ApprovalRow, AuthorizationRow, DecisionRow,
    AutoPlanRow, AutoPlanStepRow, FindingRow, FixRow, GeneratedTestFileRecord, GeneratedTestRow,
    GitActionRow, PrRecordRow, ScanRow, TestResultRow, TestRunRow, UpdateRow, UpdateRunRow,
};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SECTION_SUMMARY: &str = "summary";
pub const SECTION_KB_VERSIONS: &str = "kb_versions";
pub const SECTION_FINDINGS: &str = "findings_decisions";
pub const SECTION_APPROVALS: &str = "approvals_changes";
pub const SECTION_RESCANS: &str = "rescans";
pub const SECTION_ACTIVE_TEST: &str = "active_test";
pub const SECTION_TEST_RESULTS: &str = "test_results";
pub const SECTION_PACKAGE_UPDATES: &str = "package_updates";
pub const SECTION_GIT_CI: &str = "git_ci";

/// Sections whose data sources arrive with later modules (#21+); they are
/// omitted until the session actually has such records.
pub const FUTURE_SECTIONS: &[(&str, &str)] = &[
    ("d_events", "D olay özeti"),
];

pub const REPORT_DISCLAIMER: &str = "Bu rapor cihazınızda oluşturuldu; hiçbir yere otomatik gönderilmez. Sırlar maskelenmiştir; AI anahtarı raporda bulunmaz.";

fn clean(text: &str) -> String {
    redact(text)
}

fn opt_clean(value: Option<&str>, empty: &str) -> String {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => clean(v),
        None => empty.to_string(),
    }
}

fn field(label: &str, value: impl Into<String>) -> ReportField {
    ReportField {
        label: label.to_string(),
        value: value.into(),
    }
}

fn table(title: &str, columns: &[&str], rows: Vec<Vec<String>>) -> Option<ReportTable> {
    if rows.is_empty() {
        return None;
    }
    Some(ReportTable {
        title: title.to_string(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows,
    })
}

pub fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "Kritik",
        Severity::High => "Yüksek",
        Severity::Medium => "Orta",
        Severity::Low => "Düşük",
        Severity::Info => "Bilgi",
        Severity::Unknown => "Bilinmiyor",
    }
}

pub fn status_label(status: FindingStatus) -> &'static str {
    match status {
        FindingStatus::Open => "açık",
        FindingStatus::UntouchedUserDecision => "dokunulmadı (kullanıcı kararı)",
        FindingStatus::RiskAccepted => "risk kabul edildi",
        FindingStatus::FixedUnverified => "düzeltildi (doğrulanmadı)",
        FindingStatus::Verified => "doğrulandı",
    }
}

fn option_label(option: &str) -> &str {
    match option {
        "solve" => "Çöz",
        "leave" => "Öyle kalsın",
        "apply_own" => "Kendi önerimi uygula",
        "accept_risk" => "Risk kabul edildi",
        "clear_decision" => "Kararı geri al",
        other => other,
    }
}

fn outcome_label(outcome: Option<&str>) -> String {
    match outcome {
        None => "—".to_string(),
        Some("not_applicable") => "uygulanamaz".to_string(),
        Some("applied") => "uygulandı".to_string(),
        Some("verified") => "doğrulandı".to_string(),
        Some("still_open") => "hâlâ açık".to_string(),
        Some("unverified") => "doğrulanamadı".to_string(),
        Some("reverted") => "geri alındı".to_string(),
        Some(other) => clean(other),
    }
}

fn scan_kind_label(kind: &str) -> &str {
    match kind {
        "passive" => "pasif",
        "rescan" => "yeniden tarama",
        other => other,
    }
}

fn scan_status_label(status: &str) -> &str {
    match status {
        "running" => "sürüyor",
        "completed" => "tamamlandı",
        "cancelled" => "iptal edildi",
        "failed" => "başarısız",
        "interrupted" => "kesildi",
        other => other,
    }
}

fn fix_origin_label(origin: &str) -> &str {
    match origin {
        "ai_solve" => "AI çözüm önerisi",
        "ai_own_proposal" => "AI (kendi önerim)",
        "user_edited" => "Kullanıcı düzenlemesi",
        "ai_test_fix" => "AI test düzeltmesi",
        "ai_update_fix" => "AI güncelleme düzeltmesi",
        other => other,
    }
}

fn fix_state_label(state: &str) -> &str {
    match state {
        "proposed" => "önerildi",
        "rejected" => "reddedildi",
        "invalidated" => "geçersiz",
        "applied" => "uygulandı",
        "failed" => "başarısız",
        "reverted" => "geri alındı",
        other => other,
    }
}

fn rescan_outcome_label(outcome: &str) -> &str {
    match outcome {
        "verified" => "doğrulandı",
        "still_open" => "hâlâ açık",
        "unverified" => "doğrulanamadı",
        other => other,
    }
}

fn approval_status_label(status: &str) -> &str {
    match status {
        "pending" => "bekliyor",
        "approved" => "onaylandı",
        "rejected" => "reddedildi",
        "invalidated" => "geçersiz",
        "executed" => "uygulandı",
        "failed" => "başarısız",
        "cancelled" => "iptal edildi",
        other => other,
    }
}

/// Purpose label of one AI call; an `angular_e2e` generated-test call (#17)
/// is labelled separately while .NET generation keeps its `.NET` label. The
/// target is read from the manifest's `target_kind` item (old manifests
/// without one are `.NET`).
fn ai_purpose_label_for(call: &AiCallRow) -> String {
    if call.purpose == "generate_tests" {
        let target_kind = serde_json::from_str::<Value>(&call.context_manifest_json)
            .ok()
            .and_then(|manifest| {
                manifest
                    .get("items")?
                    .as_array()?
                    .iter()
                    .find(|item| item.get("key").and_then(|k| k.as_str()) == Some("target_kind"))
                    .and_then(|item| item.get("content").and_then(|c| c.as_str()))
                    .map(|content| content.trim().to_string())
            });
        if target_kind.as_deref() == Some("angular_e2e") {
            return "Test üretimi (Angular e2e)".to_string();
        }
    }
    ai_purpose_label(&call.purpose).to_string()
}

fn approval_kind_label(kind: &str) -> &str {
    match kind {
        "git_branch_create" => return "Yeni dal oluştur",
        "git_commit" => return "Commit",
        "git_push" => return "Push",
        "git_pr_create" => return "PR oluşturma",
        _ => {}
    }
    match kind {
        "fix_apply" => "Düzeltmeyi uygula",
        "test_fix_apply" => "Test düzeltmesini uygula",
        "test_generate_write" | "test_write" => "Test dosyası yazma",
        "package_update" => "Paket güncellemesi",
        "update_fix_apply" => "Güncelleme düzeltmesini uygula",
        "active_test_run" => "Aktif test çalıştırması",
        "commit" => "Commit",
        "push" => "Push",
        "pr_create" => "PR oluşturma",
        "auto_plan_step" => "Otomatik plan adımı",
        "d_activate" => "D etkinleştirme",
        "d_extension_activate" => "Eklenti etkinleştirme",
        other => other,
    }
}

fn ai_purpose_label(purpose: &str) -> &str {
    match purpose {
        "finding_fix" => "Çöz (diff önerisi)",
        "own_proposal_to_diff" => "Kendi önerimi uygula (diff'e çevirme)",
        "key_verify" => "Anahtar doğrulama",
        "test_generate" => "Test üretimi",
        "generate_tests" => "Test üretimi (.NET)",
        "test_fix" => "Test düzeltmesi",
        "update_fix" | "update_error_fix" => "Güncelleme hata düzeltmesi",
        other => other,
    }
}

fn ai_status_label(status: &str) -> &str {
    match status {
        "awaiting_approval" => "bağlam onayı bekliyor",
        "approved" => "onaylandı",
        "denied" => "reddedildi",
        "sent" => "gönderildi",
        "succeeded" => "tamamlandı",
        "failed" => "başarısız",
        "cancelled" => "iptal edildi",
        "timeout" => "zaman aşımı",
        other => other,
    }
}

fn update_kind_label(kind: &str) -> &str {
    match kind {
        "kb" => "bilgi tabanı",
        "rule_pack" => "kural paketi",
        "version_metadata" => "sürüm meta verisi",
        "app" => "uygulama",
        other => other,
    }
}

fn update_status_label(status: &str) -> &str {
    match status {
        "running" => "sürüyor",
        "succeeded" => "başarılı",
        "failed" => "başarısız",
        "no_update" => "güncelleme yok",
        "offline" => "çevrimdışı",
        other => other,
    }
}

fn rule_versions_text(raw: &str) -> String {
    match serde_json::from_str::<BTreeMap<String, String>>(raw) {
        Ok(map) if !map.is_empty() => map
            .iter()
            .map(|(pack, version)| format!("{pack} {version}"))
            .collect::<Vec<_>>()
            .join(", "),
        _ => "—".to_string(),
    }
}

fn location_text(row: &FindingRow) -> String {
    match serde_json::from_str::<Location>(&row.location_json) {
        Ok(Location::File {
            file,
            start_line,
            end_line,
            ..
        }) => {
            if start_line == end_line {
                format!("{}:{start_line}", clean(&file))
            } else {
                format!("{}:{start_line}-{end_line}", clean(&file))
            }
        }
        Ok(Location::Package {
            package,
            ecosystem,
            version,
        }) => format!("{}@{} ({})", clean(&package), clean(&version), clean(&ecosystem)),
        Ok(Location::Active { url, .. }) => clean(&url),
        Err(_) => opt_clean(row.file_path.as_deref(), "—"),
    }
}

fn parse_fix_files(raw: &str) -> Vec<FixFileItem> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn parse_fix_diff(raw: &str) -> (String, Option<String>) {
    let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let summary = value
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let own = value
        .get("own_proposal_text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    (summary, own)
}

/// `2026-12-22T14:18:05.123Z` -> `2026-12-22-1418`.
fn compact_timestamp(generated_at: &str) -> String {
    let bytes = generated_at.as_bytes();
    if bytes.len() >= 16 && bytes[10] == b'T' {
        let date = &generated_at[..10];
        let time: String = generated_at[11..].chars().take(5).collect();
        let time = time.replace(':', "");
        if time.len() == 4 {
            return format!("{date}-{time}");
        }
    }
    let sanitized: String = generated_at
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    sanitized.trim_matches('-').to_string()
}

/// Lowercase ASCII slug of the workspace name (Turkish letters transliterated).
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        let mapped: Option<char> = match ch {
            'ç' | 'Ç' => Some('c'),
            'ğ' | 'Ğ' => Some('g'),
            'ı' | 'İ' | 'i' | 'I' => Some('i'),
            'ö' | 'Ö' => Some('o'),
            'ş' | 'Ş' => Some('s'),
            'ü' | 'Ü' => Some('u'),
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        };
        if let Some(c) = mapped {
            out.push(c);
        }
    }
    if out.is_empty() {
        "oturum".to_string()
    } else {
        out
    }
}

/// Suggested file name stem: `duyarga-kanit-raporu-<tarih>-<saat>-<klasor>`.
pub fn suggested_file_stem(generated_at: &str, workspace_name: &str) -> String {
    format!(
        "duyarga-kanit-raporu-{}-{}",
        compact_timestamp(generated_at),
        slugify(workspace_name)
    )
}

fn findings_counts(findings: &[FindingRow]) -> BTreeMap<String, u32> {
    let mut by_status: BTreeMap<String, u32> = FindingStatus::ALL
        .iter()
        .map(|s| (s.as_str().to_string(), 0))
        .collect();
    for f in findings {
        *by_status.entry(f.status.as_str().to_string()).or_insert(0) += 1;
    }
    by_status
}

fn summary_section(data: &SessionReportData, generated_at: &str, counts: &BTreeMap<String, u32>) -> ReportSection {
    let session = &data.session;
    let scans_total = data.scans.len();
    let passive = data
        .scans
        .iter()
        .filter(|s| s.kind.as_str() == "passive")
        .count();
    let rescans = scans_total - passive;
    let applied = data.fixes.iter().filter(|f| f.applied_at.is_some()).count();
    let reverted = data.fixes.iter().filter(|f| f.state == "reverted").count();
    let verified = data
        .fixes
        .iter()
        .filter(|f| f.rescan_outcome.as_deref() == Some("verified"))
        .count();
    let status_distribution = FindingStatus::UI_ORDER
        .iter()
        .map(|s| format!("{}: {}", status_label(*s), counts.get(s.as_str()).copied().unwrap_or(0)))
        .collect::<Vec<_>>()
        .join(" · ");
    let session_status = match session.status.as_str() {
        "active" => "etkin",
        "completed" => "tamamlandı",
        "cancelled" => "iptal edildi",
        "interrupted" => "kesildi",
        other => other,
    };
    let session_item = ReportItem {
        title: "Oturum".to_string(),
        fields: vec![
            field("Oturum", clean(&session.title)),
            field("Çalışma klasörü", clean(&data.workspace.name)),
            field("Çalışma klasörü yolu", clean(&data.workspace.path)),
            field("Oturum kimliği", clean(&session.id)),
            field("Başlangıç", clean(&session.started_at)),
            field("Durum", session_status),
            field("Uygulama sürümü", clean(&session.app_version)),
            field("Rapor oluşturma zamanı", clean(generated_at)),
        ],
        body: None,
    };
    let counts_item = ReportItem {
        title: "Tarama ve bulgular".to_string(),
        fields: vec![
            field(
                "Tarama",
                format!("{scans_total} ({passive} pasif, {rescans} yeniden tarama)"),
            ),
            field("Bulgu toplamı", data.findings.len().to_string()),
            field("Durum dağılımı", status_distribution),
            field("Karar sayısı", data.decisions.len().to_string()),
            field("Uygulanan değişiklik", applied.to_string()),
            field("Geri alınan değişiklik", reverted.to_string()),
            field("Doğrulanan yeniden tarama", verified.to_string()),
        ],
        body: None,
    };
    let note_item = ReportItem {
        title: "Not".to_string(),
        fields: Vec::new(),
        body: Some(REPORT_DISCLAIMER.to_string()),
    };
    ReportSection {
        key: SECTION_SUMMARY.to_string(),
        title: "Özet".to_string(),
        items: vec![session_item, counts_item, note_item],
        tables: Vec::new(),
        groups: Vec::new(),
    }
}

fn kb_versions_section(data: &SessionReportData) -> Option<ReportSection> {
    if data.scans.is_empty() && data.session.kb_snapshot_version.is_none() {
        return None;
    }
    let mut tables = Vec::new();
    let scan_rows: Vec<Vec<String>> = data
        .scans
        .iter()
        .enumerate()
        .map(|(i, scan)| {
            vec![
                format!("Tarama {} ({})", i + 1, scan_kind_label(scan.kind.as_str())),
                scan_status_label(scan.status.as_str()).to_string(),
                clean(&scan.started_at),
                clean(&scan.kb_snapshot_version),
                rule_versions_text(&scan.rule_pack_versions_json),
            ]
        })
        .collect();
    if let Some(t) = table(
        "Tarama sürümleri",
        &["Tarama", "Durum", "Başlangıç", "Bilgi tabanı sürümü", "Kural paketi sürümleri"],
        scan_rows,
    ) {
        tables.push(t);
    }
    let session_versions = data
        .session
        .rule_pack_versions_json
        .as_deref()
        .map(rule_versions_text)
        .unwrap_or_else(|| "—".to_string());
    let session_item = ReportItem {
        title: "Oturum sürümleri".to_string(),
        fields: vec![
            field(
                "Bilgi tabanı sürümü",
                opt_clean(data.session.kb_snapshot_version.as_deref(), "—"),
            ),
            field("Kural paketleri", session_versions),
        ],
        body: None,
    };
    let mut runs: Vec<&UpdateRunRow> = data.update_runs.iter().collect();
    runs.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.id.cmp(&b.id)));
    let run_rows: Vec<Vec<String>> = runs
        .iter()
        .map(|r| {
            let error = match (&r.error_code, &r.error_message) {
                (Some(code), Some(msg)) => format!("{code}: {}", clean(msg)),
                (Some(code), None) => code.clone(),
                (None, Some(msg)) => clean(msg),
                (None, None) => "—".to_string(),
            };
            vec![
                update_kind_label(&r.kind).to_string(),
                match r.trigger.as_str() {
                    "auto" => "otomatik".to_string(),
                    "manual" => "elle".to_string(),
                    other => other.to_string(),
                },
                update_status_label(&r.status).to_string(),
                clean(&r.started_at),
                opt_clean(r.finished_at.as_deref(), "—"),
                opt_clean(r.from_version.as_deref(), "—"),
                opt_clean(r.to_version.as_deref(), "—"),
                opt_clean(r.source.as_deref(), "—"),
                error,
            ]
        })
        .collect();
    if let Some(t) = table(
        "Bilgi tabanı güncellemeleri",
        &["Tür", "Tetikleyici", "Durum", "Başlangıç", "Bitiş", "Önceki sürüm", "Yeni sürüm", "Kaynak", "Hata"],
        run_rows,
    ) {
        tables.push(t);
    }
    Some(ReportSection {
        key: SECTION_KB_VERSIONS.to_string(),
        title: "Bilgi tabanı ve kural sürümleri".to_string(),
        items: vec![session_item],
        tables,
        groups: Vec::new(),
    })
}

fn finding_location(row: &FindingRow) -> Option<Location> {
    if let Ok(location) = serde_json::from_str::<Location>(&row.location_json) {
        return Some(location);
    }
    let dependency: Value = row
        .dependency_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())?;
    let package = dependency.get("name")?.as_str()?.to_string();
    let ecosystem = dependency.get("ecosystem")?.as_str()?.to_string();
    let version = dependency.get("installed_version")?.as_str()?.to_string();
    Some(Location::Package {
        package,
        ecosystem,
        version,
    })
}

fn family_for_finding(row: &FindingRow, check_class: Option<&str>) -> Family {
    let location = finding_location(row);
    let input = FamilyInput {
        origin: row.origin,
        rule_id: row.rule_id.as_deref(),
        cwe_id: row.cwe_id.as_deref(),
        cwe_title: row.cwe_title.as_deref(),
        location: location.as_ref(),
        check_class,
    };
    classify_family(&input)
}

fn empty_severity_counts() -> ReportSeverityCounts {
    ReportSeverityCounts {
        critical: 0,
        high: 0,
        medium: 0,
        low: 0,
        info: 0,
        unknown: 0,
    }
}

fn bump_severity(counts: &mut ReportSeverityCounts, severity: Severity) {
    match severity {
        Severity::Critical => counts.critical += 1,
        Severity::High => counts.high += 1,
        Severity::Medium => counts.medium += 1,
        Severity::Low => counts.low += 1,
        Severity::Info => counts.info += 1,
        Severity::Unknown => counts.unknown += 1,
    }
}

fn highest_of(current: Option<Severity>, severity: Severity) -> Option<Severity> {
    match current {
        Some(existing) if existing.rank() >= severity.rank() => Some(existing),
        _ => Some(severity),
    }
}

fn empty_status_counts() -> BTreeMap<String, u32> {
    FindingStatus::ALL
        .iter()
        .map(|s| (s.as_str().to_string(), 0u32))
        .collect()
}

/// Group accumulator shared by the `findings_decisions` and `active_test`
/// sections (section count = group member count; group order is sorted later).
struct GroupBuild {
    key: String,
    title: String,
    items: Vec<ReportItem>,
    rows: Vec<Vec<String>>,
    row_count: u32,
    highest: Option<Severity>,
    severity_counts: ReportSeverityCounts,
    status_counts: BTreeMap<String, u32>,
}

impl GroupBuild {
    fn new(key: String, title: String) -> Self {
        Self {
            key,
            title,
            items: Vec::new(),
            rows: Vec::new(),
            row_count: 0,
            highest: None,
            severity_counts: empty_severity_counts(),
            status_counts: empty_status_counts(),
        }
    }

    fn add_finding(&mut self, severity: Severity, status: FindingStatus) {
        self.row_count += 1;
        self.highest = highest_of(self.highest, severity);
        bump_severity(&mut self.severity_counts, severity);
        *self.status_counts.entry(status.as_str().to_string()).or_insert(0) += 1;
    }

    fn finish(self) -> ReportGroup {
        ReportGroup {
            key: self.key,
            title: self.title,
            count: self.row_count,
            highest_severity: self.highest,
            severity_counts: self.severity_counts,
            status_counts: Some(self.status_counts),
            items: self.items,
            tables: Vec::new(),
        }
    }
}

const FINDING_GROUP_COLUMNS: &[&str] = &["Önem", "Durum", "Bulgu", "Konum", "Kural", "Kanıt (maskeli)"];

fn findings_section(data: &SessionReportData) -> Option<ReportSection> {
    if data.findings.is_empty() && data.decisions.is_empty() {
        return None;
    }
    let evidence_classes: BTreeMap<&str, &str> = data
        .active_evidence
        .iter()
        .map(|e| (e.finding_id.as_str(), e.check_class.as_str()))
        .collect();
    let titles: BTreeMap<&str, &str> = data
        .findings
        .iter()
        .map(|f| (f.id.as_str(), f.title.as_str()))
        .collect();
    let mut builds: Vec<GroupBuild> = Vec::new();
    let mut index_by_key: BTreeMap<String, usize> = BTreeMap::new();
    let mut family_titles: BTreeMap<String, String> = BTreeMap::new();
    for f in &data.findings {
        let check_class = evidence_classes.get(f.id.as_str()).copied();
        let family = family_for_finding(f, check_class);
        let title = clean(&family.title);
        family_titles.insert(f.id.clone(), title.clone());
        let index = match index_by_key.get(&family.key) {
            Some(existing) => *existing,
            None => {
                let next = builds.len();
                index_by_key.insert(family.key.clone(), next);
                builds.push(GroupBuild::new(family.key.clone(), title));
                next
            }
        };
        let build = &mut builds[index];
        build.add_finding(f.severity, f.status);
        let mut status = status_label(f.status).to_string();
        if let Some(note) = f.status_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            status.push_str(" — ");
            status.push_str(&clean(note));
        }
        build.rows.push(vec![
            severity_label(f.severity).to_string(),
            status,
            clean(&f.title),
            location_text(f),
            opt_clean(f.rule_id.as_deref(), "—"),
            opt_clean(f.snippet_masked.as_deref(), "—"),
        ]);
    }
    let mut groups: Vec<ReportGroup> = builds
        .into_iter()
        .map(|build| {
            let title = build.title.clone();
            let rows = build.rows.clone();
            let mut group = build.finish();
            group.tables = vec![ReportTable {
                title: format!("Bulgular — {title}"),
                columns: FINDING_GROUP_COLUMNS.iter().map(|c| c.to_string()).collect(),
                rows,
            }];
            group
        })
        .collect();
    groups.sort_by(compare_groups);

    let mut tables = Vec::new();
    let overview_rows: Vec<Vec<String>> = groups
        .iter()
        .map(|g| vec![clean(&g.title), g.count.to_string(), group_summary(g)])
        .collect();
    if let Some(t) = table("Bulgu aileleri özeti", &["Aile", "Bulgu", "Özet"], overview_rows) {
        tables.push(t);
    }
    let decision_rows = decision_table_rows(data, &titles, &family_titles);
    if let Some(t) = table(
        "Kararlar",
        &[
            "Zaman",
            "Kim",
            "Bulgu",
            "Aile",
            "Seçenek",
            "Kendi önerisi",
            "Sonuç",
            "Durum değişimi",
            "Not",
        ],
        decision_rows,
    ) {
        tables.push(t);
    }
    Some(ReportSection {
        key: SECTION_FINDINGS.to_string(),
        title: "Bulgular ve kararlar".to_string(),
        items: Vec::new(),
        tables,
        groups,
    })
}

fn decision_table_rows(
    data: &SessionReportData,
    titles: &BTreeMap<&str, &str>,
    family_titles: &BTreeMap<String, String>,
) -> Vec<Vec<String>> {
    data.decisions
        .iter()
        .map(|d: &DecisionRow| {
            let finding = match titles.get(d.finding_id.as_str()) {
                Some(title) => clean(title),
                None => clean(&d.finding_id),
            };
            let family = family_titles
                .get(&d.finding_id)
                .cloned()
                .unwrap_or_else(|| "—".to_string());
            vec![
                clean(&d.decided_at),
                clean(&d.decided_by),
                finding,
                family,
                option_label(&d.option).to_string(),
                opt_clean(d.own_proposal_text.as_deref(), "—"),
                outcome_label(d.outcome.as_deref()),
                format!(
                    "{} → {}",
                    status_label(d.status_before),
                    status_label(d.status_after)
                ),
                opt_clean(d.user_note.as_deref(), "—"),
            ]
        })
        .collect()
}

fn approvals_section(data: &SessionReportData) -> Option<ReportSection> {
    if data.fixes.is_empty() && data.approvals.is_empty() && data.ai_calls.is_empty() {
        return None;
    }
    let titles: BTreeMap<&str, &str> = data
        .findings
        .iter()
        .map(|f| (f.id.as_str(), f.title.as_str()))
        .collect();
    let approvals_by_id: BTreeMap<&str, &ApprovalRow> =
        data.approvals.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut items: Vec<ReportItem> = Vec::new();
    for fix in &data.fixes {
        let (summary, own_text) = parse_fix_diff(&fix.diff_json);
        let files = parse_fix_files(&fix.files_json);
        let finding_label = fix
            .finding_id
            .as_deref()
            .map(|id| match titles.get(id) {
                Some(title) => clean(title),
                None => clean(id),
            })
            .unwrap_or_else(|| "—".to_string());
        let files_text = if files.is_empty() {
            "—".to_string()
        } else {
            files
                .iter()
                .map(|f| {
                    format!(
                        "{} (+{} / -{}){}",
                        clean(&f.path),
                        f.added,
                        f.removed,
                        if f.is_test_file { " (test dosyası)" } else { "" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let approval_text = match &fix.approval_id {
            Some(id) => match approvals_by_id.get(id.as_str()) {
                Some(a) => format!("{} ({})", approval_status_label(&a.status), clean(id)),
                None => format!("— ({})", clean(id)),
            },
            None => "—".to_string(),
        };
        let mut fields = vec![
            field("Bulgu", finding_label),
            field("Kaynak", fix_origin_label(&fix.origin)),
            field("Durum", fix_state_label(&fix.state)),
            field("Özet", opt_clean(Some(summary.as_str()), "—")),
            field("Dosyalar", files_text),
            field("Guard", clean(&fix.guard_result)),
            field(
                "Test beklentisi değişikliği",
                if fix.test_expectation_changed { "var" } else { "yok" },
            ),
            field("Onay", approval_text),
            field("Geri dönüş noktası", opt_clean(fix.snapshot_id.as_deref(), "—")),
            field("Oluşturma", clean(&fix.created_at)),
            field("Uygulanma", opt_clean(fix.applied_at.as_deref(), "—")),
            field("Geri alma", opt_clean(fix.reverted_at.as_deref(), "—")),
        ];
        if let Some(reason) = fix.invalidated_reason.as_deref() {
            fields.push(field("Geçersizleşme nedeni", clean(reason)));
        }
        if let Some(text) = own_text.as_deref() {
            fields.push(field("Kendi öneri metni", clean(text)));
        }
        let body = if files.iter().any(|f| !f.diff.trim().is_empty()) {
            Some(
                files
                    .iter()
                    .filter(|f| !f.diff.trim().is_empty())
                    .map(|f| format!("Dosya: {}\n{}", clean(&f.path), clean(f.diff.trim_end())))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        } else {
            None
        };
        items.push(ReportItem {
            title: format!(
                "Düzeltme {} — {}",
                clean(&fix.id),
                fix_state_label(&fix.state)
            ),
            fields,
            body,
        });
    }
    let mut tables = Vec::new();
    let approval_rows: Vec<Vec<String>> = data
        .approvals
        .iter()
        .map(|a| {
            let result_text = match a.result_json.as_deref().and_then(|raw| serde_json::from_str::<Value>(raw).ok()) {
                Some(value) => {
                    let mut parts = Vec::new();
                    if let Some(outcome) = value.get("rescan_outcome").and_then(|v| v.as_str()) {
                        parts.push(format!("yeniden tarama: {}", rescan_outcome_label(outcome)));
                    }
                    if let Some(status) = value.get("finding_status").and_then(|v| v.as_str()) {
                        let label = status
                            .parse::<FindingStatus>()
                            .map(status_label)
                            .unwrap_or(status);
                        parts.push(format!("bulgu: {label}"));
                    }
                    if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
                        parts.push(format!("hata: {}", clean(err)));
                    }
                    if parts.is_empty() {
                        "—".to_string()
                    } else {
                        parts.join("; ")
                    }
                }
                None => "—".to_string(),
            };
            vec![
                clean(&a.id),
                approval_kind_label(&a.kind).to_string(),
                format!("{} ({})", clean(&a.subject_id), clean(&a.subject_type)),
                approval_status_label(&a.status).to_string(),
                clean(&a.requested_at),
                opt_clean(a.decided_at.as_deref(), "—"),
                opt_clean(a.decided_by.as_deref(), "—"),
                opt_clean(a.executed_at.as_deref(), "—"),
                opt_clean(a.invalidated_reason.as_deref(), "—"),
                result_text,
            ]
        })
        .collect();
    if let Some(t) = table(
        "Onaylar",
        &["Onay", "Tür", "Konu", "Durum", "İstenme", "Karar zamanı", "Karar veren", "Uygulanma", "Neden", "Sonuç"],
        approval_rows,
    ) {
        tables.push(t);
    }
    let ai_rows: Vec<Vec<String>> = data
        .ai_calls
        .iter()
        .map(|c: &AiCallRow| {
            vec![
                ai_purpose_label_for(c),
                clean(&c.provider),
                clean(&c.model),
                ai_status_label(&c.status).to_string(),
                opt_clean(c.decided_by.as_deref(), "—"),
                clean(&c.created_at),
                opt_clean(c.finished_at.as_deref(), "—"),
                opt_clean(c.error_code.as_deref(), "—"),
            ]
        })
        .collect();
    if let Some(t) = table(
        "AI çağrıları",
        &["Amaç", "Sağlayıcı", "Model", "Durum", "Karar veren", "Oluşturma", "Bitiş", "Hata kodu"],
        ai_rows,
    ) {
        tables.push(t);
    }
    Some(ReportSection {
        key: SECTION_APPROVALS.to_string(),
        title: "Onaylar ve değişiklikler".to_string(),
        items,
        tables,
        groups: Vec::new(),
    })
}

fn rescans_section(data: &SessionReportData) -> Option<ReportSection> {
    let has_rescan = data
        .fixes
        .iter()
        .any(|f| f.rescan_scan_id.is_some() || f.rescan_outcome.is_some())
        || data.scans.iter().any(|s| s.kind.as_str() == "rescan");
    if !has_rescan {
        return None;
    }
    let titles: BTreeMap<&str, &str> = data
        .findings
        .iter()
        .map(|f| (f.id.as_str(), f.title.as_str()))
        .collect();
    let finding_status: BTreeMap<&str, FindingStatus> =
        data.findings.iter().map(|f| (f.id.as_str(), f.status)).collect();
    let scan_label: BTreeMap<&str, String> = data
        .scans
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                s.id.as_str(),
                format!("Tarama {} ({})", i + 1, scan_kind_label(s.kind.as_str())),
            )
        })
        .collect();
    let scans_by_id: BTreeMap<&str, &ScanRow> = data.scans.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut referenced_scans: Vec<&str> = Vec::new();
    for fix in &data.fixes {
        if fix.rescan_scan_id.is_none() && fix.rescan_outcome.is_none() {
            continue;
        }
        let (summary, _) = parse_fix_diff(&fix.diff_json);
        let finding_label = fix
            .finding_id
            .as_deref()
            .map(|id| match titles.get(id) {
                Some(title) => clean(title),
                None => clean(id),
            })
            .unwrap_or_else(|| "—".to_string());
        let finding_state = fix
            .finding_id
            .as_deref()
            .and_then(|id| finding_status.get(id))
            .map(|s| status_label(*s).to_string())
            .unwrap_or_else(|| "—".to_string());
        let scan_text = match fix.rescan_scan_id.as_deref() {
            Some(id) => {
                referenced_scans.push(id);
                scan_label.get(id).cloned().unwrap_or_else(|| clean(id))
            }
            None => "—".to_string(),
        };
        let time = fix
            .rescan_scan_id
            .as_deref()
            .and_then(|id| scans_by_id.get(id))
            .and_then(|s| s.finished_at.as_deref())
            .map(clean)
            .unwrap_or_else(|| "—".to_string());
        rows.push(vec![
            finding_label,
            opt_clean(Some(summary.as_str()), &clean(&fix.id)),
            fix_origin_label(&fix.origin).to_string(),
            scan_text,
            fix.rescan_outcome
                .as_deref()
                .map(rescan_outcome_label)
                .unwrap_or("—")
                .to_string(),
            finding_state,
            time,
        ]);
    }
    for scan in &data.scans {
        if scan.kind.as_str() != "rescan" || referenced_scans.contains(&scan.id.as_str()) {
            continue;
        }
        rows.push(vec![
            "—".to_string(),
            "—".to_string(),
            "—".to_string(),
            scan_label.get(scan.id.as_str()).cloned().unwrap_or_else(|| clean(&scan.id)),
            "—".to_string(),
            "—".to_string(),
            opt_clean(scan.finished_at.as_deref(), "—"),
        ]);
    }
    let tables = table(
        "Yeniden tarama doğrulamaları",
        &["Bulgu", "Düzeltme", "Kaynak", "Yeniden tarama", "Doğrulama sonucu", "Güncel bulgu durumu", "Zaman"],
        rows,
    )
    .into_iter()
    .collect();
    Some(ReportSection {
        key: SECTION_RESCANS.to_string(),
        title: "Yeniden tarama doğrulamaları".to_string(),
        items: Vec::new(),
        tables,
        groups: Vec::new(),
    })
}

fn active_run_status_label(status: &str) -> &str {
    match status {
        "running" => "sürüyor",
        "completed" => "tamamlandı",
        "stopped" => "durduruldu",
        "stopped_out_of_scope" => "kapsam dışı hedefte durduruldu",
        "failed" => "başarısız",
        other => other,
    }
}

fn active_stop_reason_label(reason: &str) -> &str {
    match reason {
        "budget_exhausted" => "bütçe doldu",
        "stopped_by_user" => "kullanıcı durdurdu",
        "out_of_scope_redirect" => "kapsam dışına yönlendirme",
        "network_error" => "ağ hatası",
        "interrupted" => "kesildi (yeniden başlatma)",
        "spawn_failed" => "başlatılamadı",
        other => other,
    }
}

fn active_request_summary(raw: Option<&str>) -> String {
    let Some(raw) = raw else { return "—".to_string() };
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return "—".to_string() };
    let method = value.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let path = value.get("path").and_then(|v| v.as_str()).unwrap_or("");
    if method == "TLS" {
        return format!("TLS el sıkışma: {}", clean(path));
    }
    let accept = value
        .get("headers")
        .and_then(|h| h.get("accept"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ua = value
        .get("headers")
        .and_then(|h| h.get("user-agent"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut out = format!("{} {}", clean(method), clean(path));
    if !accept.is_empty() {
        out.push_str(&format!(" · Accept: {}", clean(accept)));
    }
    if !ua.is_empty() {
        out.push_str(&format!(" · User-Agent: {}", clean(ua)));
    }
    out
}

fn active_response_summary(raw: Option<&str>, fallback: &str) -> String {
    let Some(raw) = raw else { return clean(fallback) };
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return clean(fallback) };
    let mut parts: Vec<String> = Vec::new();
    if let Some(status) = value.get("status").and_then(|v| v.as_u64()) {
        parts.push(format!("HTTP {status}"));
    }
    if let Some(ct) = value.get("content_type").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        parts.push(format!("content-type: {}", clean(ct)));
    }
    if value.get("status").and_then(|v| v.as_u64()).is_some() {
        let len = value.get("length").and_then(|v| v.as_u64()).unwrap_or(0);
        parts.push(format!("{len} bayt"));
    }
    if let Some(note) = value.get("note").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        parts.push(clean(note));
    }
    if let Some(headers) = value.get("headers").and_then(|v| v.as_object()) {
        if !headers.is_empty() {
            let text = headers
                .iter()
                .map(|(k, v)| format!("{}: {}", clean(k), clean(v.as_str().unwrap_or(""))))
                .collect::<Vec<_>>()
                .join("; ");
            parts.push(format!("başlıklar: {text}"));
        }
    }
    if let Some(excerpt) = value.get("excerpt").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        parts.push(format!("özet: \"{}\"", clean(excerpt)));
    }
    if parts.is_empty() {
        clean(fallback)
    } else {
        parts.join(" · ")
    }
}

fn active_scope_text(targets_json: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Target {
        origin: String,
        path_prefix: String,
    }
    match serde_json::from_str::<Vec<Target>>(targets_json) {
        Ok(targets) if !targets.is_empty() => targets
            .iter()
            .map(|t| {
                if t.path_prefix == "/" {
                    clean(&t.origin)
                } else {
                    format!("{}{}", clean(&t.origin), clean(&t.path_prefix))
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => "—".to_string(),
    }
}

/// "Aktif test" section (#11/#12): present only when the session has active
/// test runs. Carries the written authorization record (who/when/scope), every
/// run with budget usage and stop state, and each active finding with its
/// evidence summary and reproduction steps. Everything passes through `clean`
/// (masking); excerpts were already masked before persistence.
fn active_test_section(data: &SessionReportData) -> Option<ReportSection> {
    if data.active_runs.is_empty() {
        return None;
    }
    // Section-level items: only the written authorization record; active
    // findings move into per-check-class family groups.
    let mut section_items: Vec<ReportItem> = Vec::new();
    if let Some(auth) = data.active_authorizations.first() {
        section_items.push(authorization_item(auth));
    }
    let evidence_by_finding: BTreeMap<&str, &ActiveEvidenceViewRow> = data
        .active_evidence
        .iter()
        .map(|e| (e.finding_id.as_str(), e))
        .collect();
    let mut builds: Vec<GroupBuild> = Vec::new();
    let mut index_by_key: BTreeMap<String, usize> = BTreeMap::new();
    for finding in &data.findings {
        let Some(ev) = evidence_by_finding.get(finding.id.as_str()) else {
            continue;
        };
        let family = family_for_finding(finding, Some(&ev.check_class));
        let title = clean(&family.title);
        let index = match index_by_key.get(&family.key) {
            Some(existing) => *existing,
            None => {
                let next = builds.len();
                index_by_key.insert(family.key.clone(), next);
                builds.push(GroupBuild::new(family.key.clone(), title));
                next
            }
        };
        let steps: Vec<String> = serde_json::from_str(&ev.reproduction_steps_json).unwrap_or_default();
        let steps_text = steps
            .iter()
            .map(|s| clean(s))
            .collect::<Vec<_>>()
            .join("\n");
        let item = ReportItem {
            title: format!("Aktif bulgu — {}", clean(&finding.title)),
            fields: vec![
                field("Kural", opt_clean(finding.rule_id.as_deref(), "—")),
                field("CWE", opt_clean(finding.cwe_id.as_deref(), "—")),
                field("Önem", severity_label(finding.severity)),
                field("Durum", status_label(finding.status)),
                field("Adres", opt_clean(ev.url.as_deref(), "—")),
                field("Kontrol sınıfı", active_check_class_label(&ev.check_class)),
                field("İstek", active_request_summary(ev.request_summary_json.as_deref())),
                field(
                    "Yanıt",
                    active_response_summary(ev.response_summary_json.as_deref(), &ev.summary),
                ),
            ],
            body: if steps_text.is_empty() {
                None
            } else {
                Some(format!("Yeniden üretim adımları:\n{steps_text}"))
            },
        };
        let build = &mut builds[index];
        build.add_finding(finding.severity, finding.status);
        build.items.push(item);
    }
    let mut groups: Vec<ReportGroup> = builds.into_iter().map(GroupBuild::finish).collect();
    groups.sort_by(compare_groups);
    let mut tables = Vec::new();
    let mut runs: Vec<&ActiveRunRow> = data.active_runs.iter().collect();
    runs.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.id.cmp(&b.id)));
    let run_rows: Vec<Vec<String>> = runs
        .iter()
        .map(|r| {
            let classes = serde_json::from_str::<Vec<String>>(&r.check_classes_json)
                .unwrap_or_default()
                .iter()
                .map(|c| active_check_class_label(c).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let status = match r.stop_reason.as_deref() {
                Some(reason) => format!(
                    "{} ({})",
                    active_run_status_label(&r.status),
                    active_stop_reason_label(reason)
                ),
                None => active_run_status_label(&r.status).to_string(),
            };
            vec![
                clean(&r.id),
                status,
                if classes.is_empty() { "—".to_string() } else { classes },
                format!("{} / {}", r.requests_sent, r.budget_requests),
                format!("{} istek/sn", r.rate_limit_per_sec),
                r.requests_sent.to_string(),
                r.findings_count.to_string(),
                clean(&r.started_at),
                opt_clean(r.finished_at.as_deref(), "—"),
            ]
        })
        .collect();
    if let Some(t) = table(
        "Aktif test çalıştırmaları",
        &[
            "Çalıştırma",
            "Durum",
            "Kontrol sınıfları",
            "Bütçe (kullanılan / toplam)",
            "Hız sınırı",
            "Gönderilen istek",
            "Bulgu",
            "Başlangıç",
            "Bitiş",
        ],
        run_rows,
    ) {
        tables.push(t);
    }
    Some(ReportSection {
        key: SECTION_ACTIVE_TEST.to_string(),
        title: "Aktif test".to_string(),
        items: section_items,
        tables,
        groups,
    })
}

fn authorization_item(auth: &AuthorizationRow) -> ReportItem {
    ReportItem {
        title: "Yazılı yetki onayı".to_string(),
        fields: vec![
            field("Onaylayan", clean(&auth.accepted_by)),
            field("Tarih", clean(&auth.accepted_at)),
            field("Şart metni sürümü", clean(&auth.statement_version)),
            field("Kapsam", active_scope_text(&auth.targets_json)),
            field("Kapsam özeti (scope_hash)", clean(&auth.scope_hash)),
        ],
        body: None,
    }
}

fn test_framework_label(framework: &str) -> &str {
    match framework {
        "dotnet" => ".NET/C#",
        "angular" => "Angular/TypeScript",
        "angular_e2e" => "Angular e2e (Playwright)",
        other => other,
    }
}

fn test_run_status_label(status: &str) -> &str {
    match status {
        "running" => "sürüyor",
        "completed" => "tamamlandı",
        "failed" => "başarısız",
        "cancelled" => "iptal edildi",
        "build_failed" => "derleme başarısız",
        "runner_missing" => "koşucu yok",
        "unsupported" => "desteklenmiyor",
        "crashed" => "koşucu kapandı",
        other => other,
    }
}

fn truncate_report_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn is_test_fix(fix: &FixRow) -> bool {
    fix.origin == "ai_test_fix" || (fix.finding_id.is_none() && fix.test_result_id.is_some())
}

fn test_generation_target_label(target: &str) -> &str {
    match target {
        "dotnet" => ".NET/C#",
        "angular_e2e" => "Angular e2e",
        other => other,
    }
}

fn test_rerun_outcome_label(outcome: Option<&str>) -> &'static str {
    match outcome {
        Some("passed") => "geçti",
        Some("failed") => "kaldı",
        Some("skipped") => "atlandı",
        _ => "—",
    }
}

fn test_fix_result_label(fix: &FixRow) -> String {
    if fix.state != "applied" && fix.state != "reverted" {
        return fix_state_label(&fix.state).to_string();
    }
    match fix.rescan_outcome.as_deref() {
        Some("verified") => "düzeltildi ve doğrulandı".to_string(),
        Some("still_open") => {
            if fix.rerun_outcome.as_deref() == Some("skipped") {
                "hâlâ başarısız (test atlandı; doğrulanmış sayılmaz)".to_string()
            } else {
                "hâlâ başarısız".to_string()
            }
        }
        Some("unverified") => "doğrulanamadı".to_string(),
        _ => "—".to_string(),
    }
}

fn generated_files_text(raw: &str) -> String {
    let Ok(files) = serde_json::from_str::<Vec<GeneratedTestFileRecord>>(raw) else {
        return "—".to_string();
    };
    if files.is_empty() {
        return "—".to_string();
    }
    files
        .iter()
        .map(|f| {
            if f.is_new {
                format!("{} (+{})", clean(&f.path), f.change_type)
            } else {
                format!("{} ({})", clean(&f.path), f.change_type)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn test_fix_files_text(raw: &str) -> String {
    let files = parse_fix_files(raw);
    if files.is_empty() {
        return "—".to_string();
    }
    files
        .iter()
        .map(|f| {
            format!(
                "{} (+{} / -{}){}",
                clean(&f.path),
                f.added,
                f.removed,
                if f.is_test_file { " (test dosyası)" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn test_fix_expectation_files(fix: &FixRow) -> Vec<String> {
    parse_fix_files(&fix.files_json)
        .into_iter()
        .filter(|f| f.is_test_file)
        .map(|f| clean(&f.path))
        .collect()
}

fn parse_fix_diff_meta(raw: &str) -> (String, Option<String>, Option<String>) {
    let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let summary = value
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let root = value
        .get("root_cause")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let test_name = value
        .get("test_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    (summary, root, test_name)
}

fn generated_test_expectation_files(row: &GeneratedTestRow) -> Vec<String> {
    if let Ok(files) = serde_json::from_str::<Vec<String>>(&row.expectation_change_files_json) {
        if !files.is_empty() {
            return files.into_iter().map(|f| clean(&f)).collect();
        }
    }
    serde_json::from_str::<Vec<GeneratedTestFileRecord>>(&row.files_json)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.expectation_changed)
        .map(|f| clean(&f.path))
        .collect()
}

/// "Test sonuçları" section (#13/#15 + #14/#16): present when the session has
/// test runs, written generated test files or test fixes. Lists every run
/// (framework, status, passed/failed/skipped/total, duration, finish time,
/// error), every failed test (name, message, file:line location), a note
/// listing skipped tests ("Atlanan testler geçti sayılmaz"), the generated
/// test files that were written with their run totals, and every test fix
/// (root cause, diff summary, rerun outcome "düzeltildi ve doğrulandı" /
/// "hâlâ başarısız", revert event). Expectation changes are reported as a
/// separate item ("Test beklentisi değişikliği: <dosya>"). All text passes
/// through `clean` (masking); ordering is deterministic.
fn test_results_section(data: &SessionReportData) -> Option<ReportSection> {
    let has_written_generated = data
        .generated_tests
        .iter()
        .any(|g| g.state == "approved_written");
    let has_test_fixes = data.fixes.iter().any(is_test_fix);
    if data.test_runs.is_empty() && !has_written_generated && !has_test_fixes {
        return None;
    }
    let mut items: Vec<ReportItem> = Vec::new();
    let mut tables: Vec<ReportTable> = Vec::new();
    let runs_by_id: BTreeMap<&str, &TestRunRow> =
        data.test_runs.iter().map(|r| (r.id.as_str(), r)).collect();
    let results_by_id: BTreeMap<&str, &TestResultRow> = data
        .test_results
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();
    let approvals_by_id: BTreeMap<&str, &ApprovalRow> =
        data.approvals.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut runs: Vec<&TestRunRow> = data.test_runs.iter().collect();
    runs.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.id.cmp(&b.id)));
    let run_rows: Vec<Vec<String>> = runs
        .iter()
        .map(|r| {
            let error = match (&r.error_code, &r.error_message) {
                (Some(code), Some(msg)) => format!("{code}: {}", truncate_report_text(&clean(msg), 400)),
                (Some(code), None) => code.clone(),
                (None, Some(msg)) => truncate_report_text(&clean(msg), 400),
                (None, None) => "—".to_string(),
            };
            vec![
                clean(&r.id),
                test_framework_label(&r.framework).to_string(),
                opt_clean(r.target.as_deref(), "—"),
                test_run_status_label(&r.status).to_string(),
                r.totals_passed.to_string(),
                r.totals_failed.to_string(),
                r.totals_skipped.to_string(),
                r.totals_total.to_string(),
                r.duration_ms
                    .map(|d| format!("{d} ms"))
                    .unwrap_or_else(|| "—".to_string()),
                clean(&r.started_at),
                opt_clean(r.finished_at.as_deref(), "—"),
                error,
            ]
        })
        .collect();
    if let Some(t) = table(
        "Test çalıştırmaları",
        &[
            "Çalıştırma",
            "Çerçeve",
            "Hedef",
            "Durum",
            "Geçti",
            "Kaldı",
            "Atlandı",
            "Toplam",
            "Süre",
            "Başlangıç",
            "Bitiş",
            "Hata",
        ],
        run_rows,
    ) {
        tables.push(t);
    }
    let failed_results: Vec<&TestResultRow> = data
        .test_results
        .iter()
        .filter(|r| r.status == "failed")
        .collect();
    let show_steps = failed_results
        .iter()
        .any(|r| r.remaining_steps_json.as_deref().is_some_and(|raw| !raw.trim().is_empty() && raw.trim() != "[]"));
    let show_shot = failed_results
        .iter()
        .any(|r| r.screenshot_path.as_deref().is_some_and(|s| !s.trim().is_empty()));
    let show_output = failed_results
        .iter()
        .any(|r| r.output_excerpt.as_deref().is_some_and(|s| !s.trim().is_empty()));
    let failed_rows: Vec<Vec<String>> = failed_results
        .iter()
        .map(|r| {
            let location = match (&r.location_file, r.location_line) {
                (Some(file), Some(line)) => format!("{}:{line}", clean(file)),
                (Some(file), None) => clean(file),
                _ => "—".to_string(),
            };
            let message = match r.failure_message.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                Some(message) => truncate_report_text(&clean(message), 400),
                None => "—".to_string(),
            };
            let mut row = vec![
                clean(&r.run_id),
                clean(&r.name),
                message,
                location,
            ];
            if show_steps {
                let steps = r
                    .remaining_steps_json
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
                    .map(|list| list.join(" → "))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "—".to_string());
                row.push(if steps == "—" {
                    steps
                } else {
                    truncate_report_text(&clean(&steps), 400)
                });
            }
            if show_shot {
                row.push(match r.screenshot_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(path) => truncate_report_text(&clean(path), 300),
                    None => "—".to_string(),
                });
            }
            if show_output {
                row.push(match r.output_excerpt.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(output) => truncate_report_text(&clean(output), 300),
                    None => "—".to_string(),
                });
            }
            row
        })
        .collect();
    let mut failed_headers: Vec<&str> = vec!["Çalıştırma", "Test", "Hata mesajı", "Konum"];
    if show_steps {
        failed_headers.push("Kalan adımlar");
    }
    if show_shot {
        failed_headers.push("Ekran görüntüsü");
    }
    if show_output {
        failed_headers.push("Çıktı");
    }
    if let Some(t) = table(
        "Başarısız testler",
        &failed_headers,
        failed_rows,
    ) {
        tables.push(t);
    }
    let skipped: Vec<&TestResultRow> = data.test_results.iter().filter(|r| r.status == "skipped").collect();
    if !skipped.is_empty() {
        let names = skipped
            .iter()
            .take(50)
            .map(|r| clean(&r.name))
            .collect::<Vec<_>>()
            .join("\n");
        let mut body = names;
        if skipped.len() > 50 {
            body.push_str(&format!("\n… ({} test daha)", skipped.len() - 50));
        }
        items.push(ReportItem {
            title: "Atlanan testler".to_string(),
            fields: vec![
                field("Atlanan test sayısı", skipped.len().to_string()),
                field("Not", "Atlanan testler geçti sayılmaz."),
            ],
            body: if body.is_empty() { None } else { Some(body) },
        });
    }

    // #14: generated test files that were written, with their auto-run totals.
    let written_generated: Vec<&GeneratedTestRow> = data
        .generated_tests
        .iter()
        .filter(|g| g.state == "approved_written")
        .collect();
    let generated_rows: Vec<Vec<String>> = written_generated
        .iter()
        .map(|g| {
            let expectation = if g.test_expectation_changed { "var" } else { "yok" };
            let run_text = g
                .run_id
                .as_deref()
                .and_then(|rid| runs_by_id.get(rid).copied())
                .map(|r| {
                    format!(
                        "{} (geçti {}, kaldı {}, atlandı {}, toplam {})",
                        test_run_status_label(&r.status),
                        r.totals_passed,
                        r.totals_failed,
                        r.totals_skipped,
                        r.totals_total
                    )
                })
                .unwrap_or_else(|| "—".to_string());
            vec![
                clean(&g.id),
                test_generation_target_label(&g.target).to_string(),
                generated_files_text(&g.files_json),
                opt_clean(g.run_id.as_deref(), "—"),
                run_text,
                expectation.to_string(),
                opt_clean(g.written_at.as_deref(), "—"),
            ]
        })
        .collect();
    if let Some(t) = table(
        "Üretilen test dosyaları",
        &[
            "Üretim",
            "Hedef",
            "Dosyalar",
            "Koşu",
            "Sonuç",
            "Beklenti değişikliği",
            "Yazılma",
        ],
        generated_rows,
    ) {
        tables.push(t);
    }

    // #16: test fixes (origin ai_test_fix) — root cause, diff summary, rerun
    // outcome, expectation change (separate item) and revert event.
    for fix in data.fixes.iter().filter(|f| is_test_fix(f)) {
        let (summary, diff_root, diff_test_name) = parse_fix_diff_meta(&fix.diff_json);
        let root_cause = fix.root_cause.clone().unwrap_or_else(|| diff_root.unwrap_or_default());
        let linked_result = fix
            .test_result_id
            .as_deref()
            .and_then(|id| results_by_id.get(id).copied());
        let test_label = diff_test_name
            .or_else(|| linked_result.map(|r| r.name.clone()))
            .or_else(|| linked_result.map(|r| r.test_key.clone()))
            .map(|name| clean(&name))
            .unwrap_or_else(|| "—".to_string());
        let result_text = test_fix_result_label(fix);
        let rerun_text = match (fix.rerun_run_id.as_deref(), fix.rerun_outcome.as_deref()) {
            (Some(run_id), Some(outcome)) => format!(
                "{} ({})",
                clean(run_id),
                test_rerun_outcome_label(Some(outcome))
            ),
            (Some(run_id), None) => clean(run_id),
            _ => "—".to_string(),
        };
        let approval_text = match &fix.approval_id {
            Some(id) => match approvals_by_id.get(id.as_str()) {
                Some(a) => format!("{} ({})", approval_status_label(&a.status), clean(id)),
                None => format!("— ({})", clean(id)),
            },
            None => "—".to_string(),
        };
        let mut fields = vec![
            field("Test", test_label.clone()),
            field("Kaynak", fix_origin_label(&fix.origin)),
            field("Durum", fix_state_label(&fix.state)),
            field("Sonuç", result_text.clone()),
            field("Kök neden", opt_clean(Some(root_cause.as_str()), "—")),
            field("Özet", opt_clean(Some(summary.as_str()), "—")),
            field("Dosyalar", test_fix_files_text(&fix.files_json)),
            field("Guard", clean(&fix.guard_result)),
            field(
                "Test beklentisi değişikliği",
                if fix.test_expectation_changed { "var" } else { "yok" },
            ),
            field("Yeniden çalıştırma", rerun_text),
            field(
                "Yeniden çalıştırma sonucu",
                test_rerun_outcome_label(fix.rerun_outcome.as_deref()),
            ),
        ];
        if let Some(note) = fix.rerun_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            fields.push(field("Not", clean(note)));
        }
        fields.extend([
            field("Onay", approval_text),
            field("Geri dönüş noktası", opt_clean(fix.snapshot_id.as_deref(), "—")),
            field("Oluşturma", clean(&fix.created_at)),
            field("Uygulanma", opt_clean(fix.applied_at.as_deref(), "—")),
            field("Geri alma", opt_clean(fix.reverted_at.as_deref(), "—")),
        ]);
        let files = parse_fix_files(&fix.files_json);
        let body = if files.iter().any(|f| !f.diff.trim().is_empty()) {
            Some(
                files
                    .iter()
                    .filter(|f| !f.diff.trim().is_empty())
                    .map(|f| format!("Dosya: {}\n{}", clean(&f.path), clean(f.diff.trim_end())))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        } else {
            None
        };
        items.push(ReportItem {
            title: format!("Test düzeltmesi {} — {}", clean(&fix.id), clean(&result_text)),
            fields,
            body,
        });
        // Separate item for a confirmed test expectation change of a test fix.
        if fix.test_expectation_changed && (fix.state == "applied" || fix.state == "reverted") {
            let expectation_files = test_fix_expectation_files(fix);
            let files_label = if expectation_files.is_empty() {
                "—".to_string()
            } else {
                expectation_files.join(", ")
            };
            items.push(ReportItem {
                title: format!("Test beklentisi değişikliği: {}", files_label),
                fields: vec![
                    field("Kaynak", "AI test düzeltmesi"),
                    field("Düzeltme", clean(&fix.id)),
                    field("Test", test_label.clone()),
                    field("Dosyalar", files_label),
                    field(
                        "Durum",
                        if fix.state == "reverted" {
                            "kullanıcı onayıyla uygulandı (geri alındı)"
                        } else {
                            "kullanıcı onayıyla uygulandı"
                        },
                    ),
                ],
                body: None,
            });
        }
        // Revert event kept for history.
        if fix.state == "reverted" {
            items.push(ReportItem {
                title: format!("Geri alma — {}", clean(&fix.id)),
                fields: vec![
                    field("Kaynak", "AI test düzeltmesi"),
                    field("Düzeltme", clean(&fix.id)),
                    field("Test", test_label.clone()),
                    field("Geri alma zamanı", opt_clean(fix.reverted_at.as_deref(), "—")),
                    field(
                        "Not",
                        "Dosyalar önceki haline döndürüldü; test beklentisi değişikliği kaydı korunur.",
                    ),
                ],
                body: None,
            });
        }
    }

    // #14: separate item for expectation changes of written generated tests.
    for g in &written_generated {
        if g.test_expectation_changed {
            let expectation_files = generated_test_expectation_files(g);
            let files_label = if expectation_files.is_empty() {
                "—".to_string()
            } else {
                expectation_files.join(", ")
            };
            items.push(ReportItem {
                title: format!("Test beklentisi değişikliği: {}", files_label),
                fields: vec![
                    field("Kaynak", "Üretilen testler"),
                    field("Üretim", clean(&g.id)),
                    field("Dosyalar", files_label),
                    field("Durum", "kullanıcı onayıyla uygulandı"),
                ],
                body: None,
            });
        }
    }

    Some(ReportSection {
        key: SECTION_TEST_RESULTS.to_string(),
        title: "Test sonuçları".to_string(),
        items,
        tables,
        groups: Vec::new(),
    })
}

fn package_update_state_label(state: &str) -> &'static str {
    match state {
        "verified" => "doğrulandı",
        "unverified" => "güncelleme doğrulanmadı",
        "reverted" => "geri alındı",
        "failed" => "başarısız",
        "cancelled" => "iptal edildi",
        "approved" | "running" | "applied" => "sürüyor",
        _ => "önerildi",
    }
}

fn update_type_label(kind: &str) -> &str {
    match kind {
        "patch" => "patch",
        "minor" => "minor",
        "major" => "major (kırılma riski)",
        other => other,
    }
}

fn update_fix_outcome_label(outcome: Option<&str>) -> &'static str {
    match outcome {
        Some("verified") => "düzeltildi ve doğrulandı",
        Some("still_open") => "hâlâ başarısız",
        Some("unverified") => "yeniden çalıştırılamadı",
        _ => "—",
    }
}

fn update_test_summary_text(update: &UpdateRow) -> String {
    let Some(raw) = update.test_summary_json.as_deref() else {
        return "—".to_string();
    };
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return "—".to_string();
    };
    let passed = value.get("passed").and_then(|v| v.as_u64()).unwrap_or(0);
    let failed = value.get("failed").and_then(|v| v.as_u64()).unwrap_or(0);
    let skipped = value.get("skipped").and_then(|v| v.as_u64()).unwrap_or(0);
    let total = value.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
    let mut text = format!("{passed} geçti, {failed} kaldı, {skipped} atlandı (toplam {total})");
    if skipped > 0 {
        text.push_str("; atlanan testler geçti sayılmaz");
    }
    if total == 0 && update.state == "verified" {
        text.push_str("; yalnız derleme");
    }
    text
}

fn package_updates_section(data: &SessionReportData) -> Option<ReportSection> {
    let updates: Vec<&UpdateRow> = data
        .updates
        .iter()
        .filter(|u| u.state != "proposed")
        .collect();
    let update_fixes: Vec<&FixRow> = data
        .fixes
        .iter()
        .filter(|f| f.origin == "ai_update_fix")
        .collect();
    if updates.is_empty() && update_fixes.is_empty() {
        return None;
    }
    let approvals_by_id: BTreeMap<&str, &ApprovalRow> =
        data.approvals.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut items: Vec<ReportItem> = Vec::new();
    let mut tables: Vec<ReportTable> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();

    for update in &updates {
        let state_text = package_update_state_label(&update.state);
        let build_text = match update.build_ok {
            Some(true) => "başarılı".to_string(),
            Some(false) => "başarısız".to_string(),
            None => "—".to_string(),
        };
        let test_text = update_test_summary_text(update);
        let items_json: Vec<Value> = serde_json::from_str(&update.items_json).unwrap_or_default();
        for item in &items_json {
            rows.push(vec![
                clean(item.get("package").and_then(|v| v.as_str()).unwrap_or("—")),
                clean(item.get("from_version").and_then(|v| v.as_str()).unwrap_or("—")),
                clean(item.get("to_version").and_then(|v| v.as_str()).unwrap_or("—")),
                update_type_label(item.get("update_type").and_then(|v| v.as_str()).unwrap_or("—"))
                    .to_string(),
                build_text.clone(),
                test_text.clone(),
                state_text.to_string(),
            ]);
        }
        let packages_text = items_json
            .iter()
            .map(|item| {
                format!(
                    "{} {} → {}",
                    clean(item.get("package").and_then(|v| v.as_str()).unwrap_or("—")),
                    clean(item.get("from_version").and_then(|v| v.as_str()).unwrap_or("—")),
                    clean(item.get("to_version").and_then(|v| v.as_str()).unwrap_or("—"))
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let approval_text = match &update.approval_id {
            Some(id) => match approvals_by_id.get(id.as_str()) {
                Some(a) => format!("{} ({})", approval_status_label(&a.status), clean(id)),
                None => format!("— ({})", clean(id)),
            },
            None => "—".to_string(),
        };
        let mut fields = vec![
            field("Paketler", if packages_text.is_empty() { "—".to_string() } else { packages_text }),
            field("Durum", state_text),
            field("Derleme", build_text),
            field("Testler", test_text),
            field("Onay", approval_text),
            field("Geri dönüş noktası", opt_clean(update.snapshot_id.as_deref(), "—")),
        ];
        if let Some(err) = update.error_code.as_deref() {
            fields.push(field("Hata kodu", clean(err)));
        }
        if let Some(msg) = update.error_message.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            fields.push(field("Hata", truncate_report_text(&clean(msg), 600)));
        }
        if let Some(guidance) = update.guidance.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            fields.push(field("Yönlendirme", clean(guidance)));
        }
        fields.extend([
            field("Oluşturma", clean(&update.created_at)),
            field("Başlangıç", opt_clean(update.started_at.as_deref(), "—")),
            field("Bitiş", opt_clean(update.finished_at.as_deref(), "—")),
            field("Geri alma", opt_clean(update.reverted_at.as_deref(), "—")),
        ]);
        let body = update
            .diff
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| clean(d));
        items.push(ReportItem {
            title: format!("Paket güncellemesi {} — {}", clean(&update.id), state_text),
            fields,
            body,
        });
        if update.state == "reverted" {
            items.push(ReportItem {
                title: format!("Geri alma — paket güncellemesi {}", clean(&update.id)),
                fields: vec![
                    field("Güncelleme", clean(&update.id)),
                    field("Geri alma zamanı", opt_clean(update.reverted_at.as_deref(), "—")),
                    field(
                        "Not",
                        "Dosyalar güncelleme öncesi haline döndürüldü; güncellemeye bağlı uygulanmış düzeltmeler de geri alındı.",
                    ),
                ],
                body: None,
            });
        }
    }
    if let Some(t) = table(
        "Paket güncellemeleri",
        &["Paket", "Eski sürüm", "Yeni sürüm", "Tür", "Derleme", "Testler", "Sonuç"],
        rows,
    ) {
        tables.push(t);
    }

    for fix in &update_fixes {
        let (summary, _own) = parse_fix_diff(&fix.diff_json);
        let files = parse_fix_files(&fix.files_json);
        let outcome_text = update_fix_outcome_label(fix.rescan_outcome.as_deref());
        let approval_text = match &fix.approval_id {
            Some(id) => match approvals_by_id.get(id.as_str()) {
                Some(a) => format!("{} ({})", approval_status_label(&a.status), clean(id)),
                None => format!("— ({})", clean(id)),
            },
            None => "—".to_string(),
        };
        let mut fields = vec![
            field("Güncelleme", opt_clean(fix.update_id.as_deref(), "—")),
            field("Kaynak", fix_origin_label(&fix.origin)),
            field("Durum", fix_state_label(&fix.state)),
            field("Sonuç", outcome_text),
            field("Kök neden", opt_clean(fix.root_cause.as_deref(), "—")),
            field("Özet", opt_clean(Some(summary.as_str()), "—")),
            field("Dosyalar", test_fix_files_text(&fix.files_json)),
            field("Guard", clean(&fix.guard_result)),
            field(
                "Test beklentisi değişikliği",
                if fix.test_expectation_changed { "var" } else { "yok" },
            ),
        ];
        if let Some(note) = fix.rerun_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            fields.push(field("Not", clean(note)));
        }
        fields.extend([
            field("Onay", approval_text),
            field("Geri dönüş noktası", opt_clean(fix.snapshot_id.as_deref(), "—")),
            field("Oluşturma", clean(&fix.created_at)),
            field("Uygulanma", opt_clean(fix.applied_at.as_deref(), "—")),
            field("Geri alma", opt_clean(fix.reverted_at.as_deref(), "—")),
        ]);
        let body = if files.iter().any(|f| !f.diff.trim().is_empty()) {
            Some(
                files
                    .iter()
                    .filter(|f| !f.diff.trim().is_empty())
                    .map(|f| format!("Dosya: {}\n{}", clean(&f.path), clean(f.diff.trim_end())))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        } else {
            None
        };
        items.push(ReportItem {
            title: format!(
                "Güncelleme düzeltmesi {} — {}",
                clean(&fix.id),
                outcome_text
            ),
            fields,
            body,
        });
        // Test expectation change stays a separate report item (explicit user consent).
        if fix.test_expectation_changed && (fix.state == "applied" || fix.state == "reverted") {
            let expectation_files = test_fix_expectation_files(fix);
            let files_label = if expectation_files.is_empty() {
                "—".to_string()
            } else {
                expectation_files.join(", ")
            };
            items.push(ReportItem {
                title: format!("Test beklentisi değişikliği: {}", files_label),
                fields: vec![
                    field("Kaynak", "AI güncelleme düzeltmesi"),
                    field("Düzeltme", clean(&fix.id)),
                    field("Güncelleme", opt_clean(fix.update_id.as_deref(), "—")),
                    field("Dosyalar", files_label),
                    field(
                        "Durum",
                        if fix.state == "reverted" {
                            "kullanıcı onayıyla uygulandı (geri alındı)"
                        } else {
                            "kullanıcı onayıyla uygulandı"
                        },
                    ),
                ],
                body: None,
            });
        }
        if fix.state == "reverted" {
            items.push(ReportItem {
                title: format!("Geri alma — güncelleme düzeltmesi {}", clean(&fix.id)),
                fields: vec![
                    field("Kaynak", "AI güncelleme düzeltmesi"),
                    field("Düzeltme", clean(&fix.id)),
                    field("Güncelleme", opt_clean(fix.update_id.as_deref(), "—")),
                    field("Geri alma zamanı", opt_clean(fix.reverted_at.as_deref(), "—")),
                    field(
                        "Not",
                        "Yalnız düzeltme geri alındı; dosyalar güncelleme sonrası haline döndü, paket güncellemesi korunur (doğrulanmadı olarak kalır).",
                    ),
                ],
                body: None,
            });
        }
    }

    Some(ReportSection {
        key: SECTION_PACKAGE_UPDATES.to_string(),
        title: "Paket güncellemeleri".to_string(),
        items,
        tables,
        groups: Vec::new(),
    })
}

/// Builds the single report content model for one session.
pub fn build_content(
    data: &SessionReportData,
    generated_at: &str,
) -> Result<ReportContent, ReportError> {
    let counts = findings_counts(&data.findings);
    let mut sections: Vec<ReportSection> = Vec::new();
    let mut included: Vec<String> = Vec::new();
    let mut omitted: Vec<String> = Vec::new();

    sections.push(summary_section(data, generated_at, &counts));
    included.push(SECTION_SUMMARY.to_string());

    let candidates: [(&str, Option<ReportSection>); 8] = [
        (SECTION_KB_VERSIONS, kb_versions_section(data)),
        (SECTION_FINDINGS, findings_section(data)),
        (SECTION_APPROVALS, approvals_section(data)),
        (SECTION_RESCANS, rescans_section(data)),
        (SECTION_ACTIVE_TEST, active_test_section(data)),
        (SECTION_TEST_RESULTS, test_results_section(data)),
        (SECTION_PACKAGE_UPDATES, package_updates_section(data)),
        (SECTION_GIT_CI, git_ci_section(data)),
    ];
    for (key, section) in candidates {
        match section {
            Some(section) => {
                included.push(key.to_string());
                sections.push(section);
            }
            None => omitted.push(key.to_string()),
        }
    }
    for (key, _) in FUTURE_SECTIONS {
        omitted.push((*key).to_string());
    }

    let summary = ReportSummary {
        findings_total: data.findings.len() as u32,
        findings_by_status: counts,
        decisions_total: data.decisions.len() as u32,
        applied_changes: data.fixes.iter().filter(|f| f.applied_at.is_some()).count() as u32,
        rescans_verified: data
            .fixes
            .iter()
            .filter(|f| f.rescan_outcome.as_deref() == Some("verified"))
            .count() as u32,
        rescans_still_open: data
            .fixes
            .iter()
            .filter(|f| f.rescan_outcome.as_deref() == Some("still_open"))
            .count() as u32,
        rescans_unverified: data
            .fixes
            .iter()
            .filter(|f| f.rescan_outcome.as_deref() == Some("unverified"))
            .count() as u32,
        included_sections: included,
        omitted_sections: omitted,
    };
    Ok(ReportContent {
        session_id: clean(&data.session.id),
        session_title: clean(&data.session.title),
        workspace_name: clean(&data.workspace.name),
        generated_at: clean(generated_at),
        suggested_file_name: suggested_file_stem(generated_at, &data.workspace.name),
        sections,
        summary,
    })
}

/// Formats available in this build: HTML and Markdown; PDF is not shipped.
pub fn format_statuses() -> Vec<duyarga_contract::commands::ReportFormatStatus> {
    use duyarga_contract::commands::ReportFormatStatus;
    vec![
        ReportFormatStatus {
            format: ReportFormat::Pdf,
            supported: false,
            reason_code: Some("pdf_not_supported_in_build".to_string()),
        },
        ReportFormatStatus {
            format: ReportFormat::Html,
            supported: true,
            reason_code: None,
        },
        ReportFormatStatus {
            format: ReportFormat::Markdown,
            supported: true,
            reason_code: None,
        },
    ]
}

// ---------------------------------------------------------------------------
// "Git/CI eylemleri" section (#21/#22/#23): git actions, PR/CI results and
// auto-plan steps. Present only when the session has at least one such record.
// ---------------------------------------------------------------------------

fn git_action_kind_label(kind: &str) -> &str {
    match kind {
        "branch_create" => "Dal oluşturma",
        "commit" => "Commit",
        "push" => "Push",
        "pr_create" => "PR oluşturma",
        other => other,
    }
}

fn git_action_status_label(status: &str) -> &str {
    match status {
        "succeeded" => "başarılı",
        "failed" => "başarısız",
        "blocked" => "engellendi",
        "cancelled" => "iptal edildi",
        other => other,
    }
}

fn ci_status_label(status: &str) -> &str {
    match status {
        "pending" => "çalışıyor",
        "passed" => "geçti",
        "failed" => "kaldı",
        "unknown" => "bilinmiyor",
        other => other,
    }
}

fn pr_state_label(state: &str) -> &str {
    match state {
        "open" => "açık",
        "closed" => "kapalı",
        "merged" => "birleştirildi",
        other => other,
    }
}

fn auto_plan_state_label(state: &str) -> &str {
    match state {
        "proposed" => "öneri",
        "in_progress" => "sürüyor",
        "completed" => "tamamlandı",
        "stopped_failed" => "adım başarısız olduğu için durdu",
        "rejected" => "reddedildi",
        "closed" => "kapatıldı",
        other => other,
    }
}

fn auto_plan_step_kind_label(kind: &str) -> &str {
    match kind {
        "branch_create" => "Dal oluştur",
        "commit" => "Commit",
        "push" => "Push",
        "pr_create" => "PR oluştur",
        "ci_watch" => "CI izle",
        other => other,
    }
}

fn auto_plan_step_state_label(state: &str) -> &str {
    match state {
        "awaiting_approval" => "onay bekliyor",
        "approved" => "onaylandı",
        "running" => "sürüyor",
        "succeeded" => "başarılı",
        "failed" => "başarısız",
        "stopped" => "durdu",
        "rejected" => "reddedildi",
        "skipped" => "atlandı",
        other => other,
    }
}

fn git_pr_ref_text(number: Option<i64>, url: Option<&str>) -> String {
    match (number, url) {
        (Some(n), Some(u)) => format!("#{n} {}", clean(u)),
        (Some(n), None) => format!("#{n}"),
        _ => "-".to_string(),
    }
}

fn git_ci_section(data: &SessionReportData) -> Option<ReportSection> {
    if data.git_actions.is_empty() && data.pr_records.is_empty() && data.auto_plans.is_empty() {
        return None;
    }
    let mut tables: Vec<ReportTable> = Vec::new();
    let mut items: Vec<ReportItem> = Vec::new();

    if !data.git_actions.is_empty() {
        let rows: Vec<Vec<String>> = data
            .git_actions
            .iter()
            .map(|a: &GitActionRow| {
                let error = match (a.error_code.as_deref(), a.error_message.as_deref()) {
                    (Some(code), Some(msg)) => format!("{code}: {}", clean(msg)),
                    (Some(code), None) => code.to_string(),
                    _ => "-".to_string(),
                };
                vec![
                    clean(git_action_kind_label(&a.kind)),
                    clean(git_action_status_label(&a.status)),
                    clean(a.branch.as_deref().unwrap_or("-")),
                    clean(a.remote.as_deref().unwrap_or("-")),
                    clean(a.commit_sha.as_deref().unwrap_or("-")),
                    git_pr_ref_text(a.pr_number, a.pr_url.as_deref()),
                    clean(a.output_summary.as_deref().unwrap_or("-")),
                    error,
                ]
            })
            .collect();
        if let Some(t) = table(
            "Git eylemleri",
            &["Eylem", "Sonuç", "Dal", "Uzak depo", "Commit", "PR", "Çıktı özeti", "Hata"],
            rows,
        ) {
            tables.push(t);
        }
        for a in &data.git_actions {
            let error = match (a.error_code.as_deref(), a.error_message.as_deref()) {
                (Some(code), Some(msg)) => format!("{code}: {}", clean(msg)),
                (Some(code), None) => code.to_string(),
                _ => "-".to_string(),
            };
            let remote = match (a.remote.as_deref(), a.remote_url.as_deref()) {
                (Some(name), Some(url)) => format!("{} ({})", clean(name), clean(url)),
                (Some(name), None) => clean(name),
                _ => "-".to_string(),
            };
            let files: Vec<String> = a
                .files_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
                .unwrap_or_default()
                .iter()
                .map(|f| clean(f))
                .collect();
            items.push(ReportItem {
                title: format!(
                    "Git eylemi - {} ({})",
                    clean(git_action_kind_label(&a.kind)),
                    clean(git_action_status_label(&a.status))
                ),
                fields: vec![
                    field(
                        "Eylem",
                        format!("{} ({})", clean(git_action_kind_label(&a.kind)), clean(&a.kind)),
                    ),
                    field("Sonuç", clean(git_action_status_label(&a.status))),
                    field("Dal", clean(a.branch.as_deref().unwrap_or("-"))),
                    field("Uzak depo", remote),
                    field(
                        "Dosyalar",
                        if files.is_empty() { "-".to_string() } else { files.join(", ") },
                    ),
                    field("Commit", clean(a.commit_sha.as_deref().unwrap_or("-"))),
                    field("PR", git_pr_ref_text(a.pr_number, a.pr_url.as_deref())),
                    field("Çıktı özeti", clean(a.output_summary.as_deref().unwrap_or("-"))),
                    field("Hata", error),
                    field("Başlangıç", clean(&a.started_at)),
                    field("Bitiş", clean(a.finished_at.as_deref().unwrap_or("-"))),
                ],
                body: None,
            });
        }
    }

    if !data.pr_records.is_empty() {
        let rows: Vec<Vec<String>> = data
            .pr_records
            .iter()
            .map(|p: &PrRecordRow| {
                let summary: Option<CiSummary> =
                    p.last_ci_summary_json.as_deref().and_then(|raw| serde_json::from_str(raw).ok());
                let failed_step = match summary.as_ref() {
                    Some(s) if s.overall == CiStatus::Failed => {
                        let name = s.failed_step_name.clone().unwrap_or_else(|| "-".to_string());
                        match (&s.failed_step_url, &s.failed_step_summary) {
                            (Some(url), Some(text)) => format!(
                                "{} ({}) - {}",
                                clean(&name),
                                clean(url),
                                clean(&truncate_report_text(text, 200))
                            ),
                            (Some(url), None) => format!("{} ({})", clean(&name), clean(url)),
                            (None, Some(text)) => {
                                format!("{} - {}", clean(&name), clean(&truncate_report_text(text, 200)))
                            }
                            (None, None) => clean(&name),
                        }
                    }
                    _ => "-".to_string(),
                };
                vec![
                    format!("#{}", p.number),
                    clean(&p.title),
                    format!("{} -> {}", clean(&p.head_branch), clean(&p.base_branch)),
                    clean(pr_state_label(&p.state)),
                    clean(ci_status_label(&p.last_ci_status)),
                    clean(p.last_ci_checked_at.as_deref().unwrap_or("-")),
                    failed_step,
                    clean(&p.url),
                ]
            })
            .collect();
        if let Some(t) = table(
            "Pull request ve CI",
            &[
                "PR",
                "Başlık",
                "Dallar",
                "Durum",
                "Son CI durumu",
                "Son kontrol",
                "Başarısız adım",
                "Bağlantı",
            ],
            rows,
        ) {
            tables.push(t);
        }
        for p in &data.pr_records {
            let summary: Option<CiSummary> =
                p.last_ci_summary_json.as_deref().and_then(|raw| serde_json::from_str(raw).ok());
            let mut fields = vec![
                field("PR", format!("#{} {}", p.number, clean(&p.title))),
                field("Bağlantı", clean(&p.url)),
                field(
                    "Dallar",
                    format!("{} -> {}", clean(&p.head_branch), clean(&p.base_branch)),
                ),
                field("Durum", clean(pr_state_label(&p.state))),
                field("Son CI durumu", clean(ci_status_label(&p.last_ci_status))),
                field("Son kontrol", clean(p.last_ci_checked_at.as_deref().unwrap_or("-"))),
            ];
            if let Some(s) = &summary {
                if let Some(name) = &s.failed_step_name {
                    fields.push(field("Başarısız adım", clean(name)));
                }
                if let Some(url) = &s.failed_step_url {
                    fields.push(field("Başarısız adım bağlantısı", clean(url)));
                }
                if let Some(text) = &s.failed_step_summary {
                    fields.push(field("Başarısız adım özeti", clean(&truncate_report_text(text, 500))));
                }
                if let Some(error) = &s.error {
                    fields.push(field("CI hatası", clean(&truncate_report_text(error, 300))));
                }
                if !s.checks.is_empty() {
                    let names: Vec<String> = s
                        .checks
                        .iter()
                        .map(|c| {
                            format!(
                                "{} ({})",
                                clean(&c.name),
                                clean(c.conclusion.as_deref().or(c.status.as_deref()).unwrap_or("?"))
                            )
                        })
                        .collect();
                    fields.push(field("Kontroller", names.join(", ")));
                }
            }
            items.push(ReportItem {
                title: format!("Pull request #{} - {}", p.number, clean(&p.title)),
                fields,
                body: None,
            });
        }
    }

    if !data.auto_plans.is_empty() {
        let plan_by_id: BTreeMap<&str, &AutoPlanRow> =
            data.auto_plans.iter().map(|p| (p.id.as_str(), p)).collect();
        let rows: Vec<Vec<String>> = data
            .auto_plan_steps
            .iter()
            .map(|s: &AutoPlanStepRow| {
                let plan_label = plan_by_id
                    .get(s.plan_id.as_str())
                    .map(|p| {
                        format!(
                            "{} ({})",
                            clean(auto_plan_state_label(&p.state)),
                            clean(&p.id)
                        )
                    })
                    .unwrap_or_else(|| clean(&s.plan_id));
                vec![
                    plan_label,
                    s.ord.to_string(),
                    clean(auto_plan_step_kind_label(&s.kind)),
                    clean(auto_plan_step_state_label(&s.state)),
                    clean(s.result_summary.as_deref().unwrap_or("-")),
                    clean(s.error_message.as_deref().unwrap_or("-")),
                ]
            })
            .collect();
        if let Some(t) = table(
            "Otomatik seçim planı adımları",
            &["Plan", "Sıra", "Adım", "Durum", "Sonuç", "Hata"],
            rows,
        ) {
            tables.push(t);
        }
        for p in &data.auto_plans {
            items.push(ReportItem {
                title: format!(
                    "Otomatik seçim planı - {}",
                    clean(auto_plan_state_label(&p.state))
                ),
                fields: vec![
                    field("Plan", clean(&p.id)),
                    field("Durum", clean(auto_plan_state_label(&p.state))),
                    field("Temel commit", clean(&p.base_head_sha)),
                    field(
                        "Kapatılma nedeni",
                        clean(p.close_reason.as_deref().unwrap_or("-")),
                    ),
                    field("Oluşturulma", clean(&p.created_at)),
                    field("Kapatılma", clean(p.closed_at.as_deref().unwrap_or("-"))),
                ],
                body: None,
            });
        }
    }

    Some(ReportSection {
        key: SECTION_GIT_CI.to_string(),
        title: "Git/CI eylemleri".to_string(),
        items,
        tables,
        groups: Vec::new(),
    })
}
