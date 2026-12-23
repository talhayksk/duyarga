//! Closed, non-destructive control catalog of authorized active testing
//! (v1.0, architecture A6). Four control classes, fixed rule ids `DUY-ACT-*`,
//! deterministic Turkish titles/explanations/fix guidance and reproduction
//! steps. No class ever sends a destructive payload, a POST/PUT/DELETE, a
//! credential, a login attempt or a payload that could store/execute script:
//!
//! | Class | Requests (all in scope, safe headers only) |
//! | --- | --- |
//! | `security_headers_config` | `GET` + `OPTIONS` on each target's `origin + path_prefix` |
//! | `tls_basics` | one TLS handshake + one `GET` (HSTS) per `https://` target (`http://` skipped) |
//! | `auth_required_probe` | one unauthenticated `GET` per protected path inside some target prefix |
//! | `input_reflection_probe` | one `GET <path>?<param>=duyarga-<12 hex>` per probe inside some target prefix |

use crate::client::ClientResponse;
use crate::tls::{days_until_expiry, is_legacy_tls_version, TlsInfo};
use crate::{MAX_EXCERPT_CHARS, TLS_EXPIRY_WARN_DAYS};
use duyarga_contract::finding::FixGuidance;
use duyarga_contract::vocab::{ActiveCheckClass, Confidence, Severity};
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// Rule ids (published, stable part of the contract)
// ---------------------------------------------------------------------------

pub const RULE_CSP_MISSING: &str = "DUY-ACT-001";
pub const RULE_HSTS_MISSING: &str = "DUY-ACT-002";
pub const RULE_XCTO_MISSING: &str = "DUY-ACT-003";
pub const RULE_FRAME_PROTECTION_MISSING: &str = "DUY-ACT-004";
pub const RULE_REFERRER_POLICY_MISSING: &str = "DUY-ACT-005";
pub const RULE_PERMISSIONS_POLICY_MISSING: &str = "DUY-ACT-006";
pub const RULE_COOKIE_FLAGS_MISSING: &str = "DUY-ACT-007";
pub const RULE_SERVER_VERSION_DISCLOSURE: &str = "DUY-ACT-008";
pub const RULE_OPTIONS_WRITE_METHODS: &str = "DUY-ACT-009";
pub const RULE_TLS_CERT_EXPIRING: &str = "DUY-ACT-010";
pub const RULE_TLS_CERT_INVALID: &str = "DUY-ACT-011";
pub const RULE_TLS_LEGACY_VERSION: &str = "DUY-ACT-012";
pub const RULE_AUTH_BYPASS: &str = "DUY-ACT-020";
pub const RULE_REFLECTED_INPUT_UNESCAPED: &str = "DUY-ACT-021";

pub const ALL_RULE_IDS: &[&str] = &[
    RULE_CSP_MISSING,
    RULE_HSTS_MISSING,
    RULE_XCTO_MISSING,
    RULE_FRAME_PROTECTION_MISSING,
    RULE_REFERRER_POLICY_MISSING,
    RULE_PERMISSIONS_POLICY_MISSING,
    RULE_COOKIE_FLAGS_MISSING,
    RULE_SERVER_VERSION_DISCLOSURE,
    RULE_OPTIONS_WRITE_METHODS,
    RULE_TLS_CERT_EXPIRING,
    RULE_TLS_CERT_INVALID,
    RULE_TLS_LEGACY_VERSION,
    RULE_AUTH_BYPASS,
    RULE_REFLECTED_INPUT_UNESCAPED,
];

/// One finding produced by the catalog before persistence. `excerpt` is raw
/// (≤512 chars) and is masked by `core` (`RuleEngine::redact`) before it is
/// stored anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct FindingCandidate {
    pub check_class: ActiveCheckClass,
    pub rule_id: String,
    pub title: String,
    pub description: String,
    pub why: String,
    pub fix_guidance: FixGuidance,
    pub cwe_id: String,
    pub cwe_title: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub url: String,
    pub host: String,
    /// `seq` of the `active_test_requests` row that proves this finding.
    pub request_seq: u32,
    /// `GET` | `HEAD` | `OPTIONS` | `TLS`.
    pub evidence_method: String,
    pub reproduction_steps: Vec<String>,
    pub excerpt: Option<String>,
    /// Deterministic discriminator (cookie name, parameter, header list, ...).
    pub discriminator: String,
}

struct RuleSpec {
    id: &'static str,
    cwe_id: &'static str,
    cwe_title: &'static str,
    severity: Severity,
    confidence: Confidence,
    description: &'static str,
    why: &'static str,
    fix_summary: &'static str,
    fix_steps: &'static [&'static str],
}

fn spec(rule_id: &str) -> RuleSpec {
    match rule_id {
        RULE_CSP_MISSING => RuleSpec {
            id: RULE_CSP_MISSING,
            cwe_id: "CWE-693",
            cwe_title: "Protection Mechanism Failure",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "Hedef yanıtında Content-Security-Policy başlığı yok; tarayıcı tarafında içerik kaynağı sınırlaması uygulanmıyor.",
            why: "CSP olmadan tarayıcı her kaynaktan betik çalıştırabilir; bir XSS açığı bulunduğunda etkisi büyür.",
            fix_summary: "Her yanıtta sıkı bir Content-Security-Policy başlığı gönderin.",
            fix_steps: &[
                "Varsayılan olarak yalnız kendi kaynağınıza izin veren bir politika tanımlayın (default-src 'self').",
                "Satır içi betikleri kaldırın veya nonce/hash kullanın; gerekli dış kaynakları açıkça listeleyin.",
            ],
        },
        RULE_HSTS_MISSING => RuleSpec {
            id: RULE_HSTS_MISSING,
            cwe_id: "CWE-319",
            cwe_title: "Cleartext Transmission of Sensitive Information",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "HTTPS yanıtında Strict-Transport-Security başlığı yok; tarayıcı ilk isteği şifresiz yapabilir.",
            why: "HSTS olmadan kullanıcı adres çubuğuna http yazarak veya araya giren saldırganla şifresiz bağlantıya düşebilir.",
            fix_summary: "HTTPS yanıtlarında Strict-Transport-Security başlığı gönderin.",
            fix_steps: &[
                "Strict-Transport-Security: max-age=31536000; includeSubDomains başlığını ekleyin.",
                "Tüm alt alan adlarının HTTPS sunduğundan emin olduktan sonra includeSubDomains kullanın.",
            ],
        },
        RULE_XCTO_MISSING => RuleSpec {
            id: RULE_XCTO_MISSING,
            cwe_id: "CWE-693",
            cwe_title: "Protection Mechanism Failure",
            severity: Severity::Low,
            confidence: Confidence::High,
            description: "X-Content-Type-Options başlığı yok veya nosniff değil; tarayıcı içeriği farklı türde yorumlayabilir.",
            why: "MIME türü koklaması, yüklenen bir dosyanın betik olarak çalıştırılmasına yol açabilir.",
            fix_summary: "X-Content-Type-Options: nosniff başlığı ekleyin.",
            fix_steps: &["Tüm yanıtlara X-Content-Type-Options: nosniff başlığını ekleyin."],
        },
        RULE_FRAME_PROTECTION_MISSING => RuleSpec {
            id: RULE_FRAME_PROTECTION_MISSING,
            cwe_id: "CWE-1021",
            cwe_title: "Improper Restriction of Rendered UI Layers or Frames",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "Yanıt ne X-Frame-Options başlığıyla ne de CSP frame-ancestors yönergesiyle çerçevelemeye karşı korunuyor.",
            why: "Sayfa başka bir sitede çerçeveye alınarak kullanıcı tıklamaları yönlendirilebilir (clickjacking).",
            fix_summary: "X-Frame-Options: DENY veya CSP frame-ancestors 'none' ekleyin.",
            fix_steps: &[
                "Content-Security-Policy başlığına frame-ancestors 'none' (veya güvenilen kaynaklar) ekleyin.",
                "Eski tarayıcılar için X-Frame-Options: DENY veya SAMEORIGIN başlığını da gönderin.",
            ],
        },
        RULE_REFERRER_POLICY_MISSING => RuleSpec {
            id: RULE_REFERRER_POLICY_MISSING,
            cwe_id: "CWE-311",
            cwe_title: "Missing Encryption of Sensitive Data",
            severity: Severity::Low,
            confidence: Confidence::High,
            description: "Referrer-Policy başlığı yok; tam adresler dış kaynaklara referrer olarak sızabilir.",
            why: "Adreslerdeki sorgu parametreleri veya yol bilgileri üçüncü taraflara aktarılabilir.",
            fix_summary: "Referrer-Policy: strict-origin-when-cross-origin (veya daha sıkı) ekleyin.",
            fix_steps: &["Tüm yanıtlara Referrer-Policy: strict-origin-when-cross-origin başlığını ekleyin."],
        },
        RULE_PERMISSIONS_POLICY_MISSING => RuleSpec {
            id: RULE_PERMISSIONS_POLICY_MISSING,
            cwe_id: "CWE-311",
            cwe_title: "Missing Encryption of Sensitive Data",
            severity: Severity::Low,
            confidence: Confidence::High,
            description: "Permissions-Policy başlığı yok; tarayıcı güçlü API'leri (kamera, konum, mikrofoni ...) açıkça kısıtlanmıyor.",
            why: "Kısıtlanmayan tarayıcı API'leri, enjekte edilen içerik tarafından istenebilir.",
            fix_summary: "Kullanılmayan tarayıcı özelliklerini Permissions-Policy ile kapatın.",
            fix_steps: &["Örn. Permissions-Policy: camera=(), microphone=(), geolocation=() başlığını ekleyin."],
        },
        RULE_COOKIE_FLAGS_MISSING => RuleSpec {
            id: RULE_COOKIE_FLAGS_MISSING,
            cwe_id: "CWE-614",
            cwe_title: "Sensitive Cookie in HTTPS Session Without 'Secure' Attribute",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "Set-Cookie başlığındaki çerez güvenlik bayraklarından en az biri eksik (Secure / HttpOnly / SameSite).",
            why: "Eksik bayraklar çerez hırsızlığına (betik erişimi) veya istek sahteciliğine (CSRF) yol açabilir.",
            fix_summary: "Çerezleri Secure; HttpOnly; SameSite=Lax (veya Strict) bayraklarıyla ayarlayın.",
            fix_steps: &[
                "Oturum çerezlerine HttpOnly ve SameSite bayraklarını ekleyin.",
                "HTTPS üzerinden ayarlanan çerezlere Secure bayrağını ekleyin.",
            ],
        },
        RULE_SERVER_VERSION_DISCLOSURE => RuleSpec {
            id: RULE_SERVER_VERSION_DISCLOSURE,
            cwe_id: "CWE-200",
            cwe_title: "Exposure of Sensitive Information to an Unauthorized Actor",
            severity: Severity::Low,
            confidence: Confidence::Medium,
            description: "Yanıt başlıkları sunucu yazılımı/sürümü hakkında bilgi veriyor (Server / X-Powered-By).",
            why: "Sürüm bilgisi, bilinen açıkları hedeflemeyi kolaylaştırır.",
            fix_summary: "Server ve X-Powered-By başlıklarından sürüm bilgisini kaldırın.",
            fix_steps: &[
                "X-Powered-By başlığını kaldırın.",
                "Server başlığında yalnız ürün adını bırakın veya başlığı sunucu yapılandırmasında gizleyin.",
            ],
        },
        RULE_OPTIONS_WRITE_METHODS => RuleSpec {
            id: RULE_OPTIONS_WRITE_METHODS,
            cwe_id: "CWE-650",
            cwe_title: "Trusting HTTP Permission Methods on the Server Side",
            severity: Severity::Low,
            confidence: Confidence::Medium,
            description: "OPTIONS yanıtındaki Allow başlığı yazma yöntemlerini listeliyor.",
            why: "İzin verilen yöntemlerin açıklanması saldırganın deneyeceği yüzeyi daraltmasına yardım eder.",
            fix_summary: "Yazma yöntemlerini yalnız gerekli uçlarda sunun; gereksiz yöntemleri kapatın.",
            fix_steps: &[
                "Kök ve genel uçlarda yalnız GET/HEAD/OPTIONS sunun.",
                "Yazma yöntemlerini gerektiren uçlarda yöntem denetimini açıkça uygulayın.",
            ],
        },
        RULE_TLS_CERT_EXPIRING => RuleSpec {
            id: RULE_TLS_CERT_EXPIRING,
            cwe_id: "CWE-295",
            cwe_title: "Improper Certificate Validation",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "TLS sertifikasının geçerlilik süresi 7 gün içinde bitiyor.",
            why: "Süresi dolan sertifika bağlantı hatalarına ve kullanıcıların sertifika uyarılarını yok saymasına yol açar.",
            fix_summary: "Sertifikayı süresi dolmadan yenileyin ve otomatik yenilemeyi doğrulayın.",
            fix_steps: &[
                "Sertifika yenileme sürecini (ACME/otomatik yenileme) çalıştırın.",
                "Yenileme sonrası zincirin ve kalan sürenin güncellendiğini doğrulayın.",
            ],
        },
        RULE_TLS_CERT_INVALID => RuleSpec {
            id: RULE_TLS_CERT_INVALID,
            cwe_id: "CWE-295",
            cwe_title: "Improper Certificate Validation",
            severity: Severity::High,
            confidence: Confidence::High,
            description: "TLS sertifikası geçersiz, süresi dolmuş veya sunucu adıyla eşleşmiyor; el sıkışma doğrulanamadı.",
            why: "Doğrulanamayan sertifika, bağlantının araya giren bir sunucuya yapılmasına izin verir.",
            fix_summary: "Geçerli, güvenilen bir sertifika zinciri kurun (süre, alan adı ve kök uyumlu).",
            fix_steps: &[
                "Sertifikanın süresini, alan adı kapsamını (SAN) ve ara sertifikaları kontrol edin.",
                "Zinciri güvenilen bir kök otoriteye bağlayacak şekilde sunucuyu yapılandırın.",
            ],
        },
        RULE_TLS_LEGACY_VERSION => RuleSpec {
            id: RULE_TLS_LEGACY_VERSION,
            cwe_id: "CWE-326",
            cwe_title: "Inadequate Encryption Strength",
            severity: Severity::Medium,
            confidence: Confidence::High,
            description: "Hedef TLS 1.2'den eski bir protokol sürümü kullanıyor veya öneriyor.",
            why: "TLS 1.0/1.1 bilinen kriptografik zayıflıklar içerir ve modern denetimlerde kabul edilmez.",
            fix_summary: "Sunucuda yalnız TLS 1.2 ve TLS 1.3'ü etkinleştirin.",
            fix_steps: &[
                "Sunucu yapılandırmasında TLS 1.0 ve 1.1'i kapatın.",
                "TLS 1.2+ ve güncel şifre takımlarını etkinleştirip istemci uyumluluğunu doğrulayın.",
            ],
        },
        RULE_AUTH_BYPASS => RuleSpec {
            id: RULE_AUTH_BYPASS,
            cwe_id: "CWE-306",
            cwe_title: "Missing Authentication for Critical Function",
            severity: Severity::High,
            confidence: Confidence::High,
            description: "Korumalı olarak işaretlenen yol kimlik bilgisi olmadan 2xx yanıtı ve içerik döndürdü.",
            why: "Kimlik doğrulaması olmadan erişilebilen uçlar veri sızıntısına ve yetkisiz işlemlere yol açar.",
            fix_summary: "Yolu kimlik doğrulama ara yazılımının arkasına alın ve yetkisiz istekleri 401/403 ile reddedin.",
            fix_steps: &[
                "İlgili uçta oturum/anahtar doğrulaması zorunlu kılın.",
                "Kimlik doğrulaması olmayan isteklerin 401 veya 403 döndüğünü doğrulayın.",
            ],
        },
        RULE_REFLECTED_INPUT_UNESCAPED => RuleSpec {
            id: RULE_REFLECTED_INPUT_UNESCAPED,
            cwe_id: "CWE-79",
            cwe_title: "Improper Neutralization of Input During Web Page Generation ('Cross-site Scripting')",
            severity: Severity::Medium,
            confidence: Confidence::Medium,
            description: "GET parametresine konan zararsız işaretçi HTML yanıtında kaçışsız olarak aynen yansıtıldı.",
            why: "Kaçış yapılmadan yansıtılan girdi, tarayıcıda betik çalıştırmaya (XSS) dönüştürülebilir.",
            fix_summary: "Yansıtılan her girdiyi bağlama uygun (HTML/özellik/JS) kaçışlayın veya hiç yansıtmayın.",
            fix_steps: &[
                "Girdiyi HTML gövdesinde kaçışlayarak yazdırın (ör. HTML-encode).",
                "Yanıt başlığına uygun Content-Security-Policy ekleyin.",
            ],
        },
        _ => RuleSpec {
            id: "",
            cwe_id: "",
            cwe_title: "",
            severity: Severity::Unknown,
            confidence: Confidence::Low,
            description: "",
            why: "",
            fix_summary: "",
            fix_steps: &[],
        },
    }
}

/// Dedupe key: `(rule_id, url#discriminator)` — the same rule can fire once
/// per URL (and once per cookie/param), and a shared rule (HSTS) is emitted
/// only once even when two control classes check it.
pub type SeenFindings = HashSet<(String, String)>;

#[allow(clippy::too_many_arguments)]
fn push_candidate(
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
    rule_id: &str,
    check_class: ActiveCheckClass,
    url: &str,
    host: &str,
    request_seq: u32,
    evidence_method: &str,
    title: String,
    discriminator: &str,
    reproduction_steps: Vec<String>,
    excerpt: Option<String>,
) {
    let key = (rule_id.to_string(), format!("{url}#{discriminator}"));
    if !seen.insert(key) {
        return;
    }
    let s = spec(rule_id);
    out.push(FindingCandidate {
        check_class,
        rule_id: s.id.to_string(),
        title,
        description: s.description.to_string(),
        why: s.why.to_string(),
        fix_guidance: FixGuidance {
            summary: s.fix_summary.to_string(),
            steps: s.fix_steps.iter().map(|s| s.to_string()).collect(),
            safe_example: None,
        },
        cwe_id: s.cwe_id.to_string(),
        cwe_title: s.cwe_title.to_string(),
        severity: s.severity,
        confidence: s.confidence,
        url: url.to_string(),
        host: host.to_string(),
        request_seq,
        evidence_method: evidence_method.to_string(),
        reproduction_steps,
        excerpt,
        discriminator: if discriminator.is_empty() {
            "-".to_string()
        } else {
            discriminator.to_string()
        },
    });
}

// ---------------------------------------------------------------------------
// Header helpers
// ---------------------------------------------------------------------------

pub fn header_first<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let want = name.to_ascii_lowercase();
    headers.iter().find(|(k, _)| *k == want).map(|(_, v)| v.as_str())
}

pub fn header_all<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    let want = name.to_ascii_lowercase();
    headers
        .iter()
        .filter(|(k, _)| *k == want)
        .map(|(_, v)| v.as_str())
        .collect()
}

fn non_empty(value: Option<&str>) -> bool {
    value.map(|v| !v.trim().is_empty()).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// security_headers_config (#11)
// ---------------------------------------------------------------------------

/// Analyzes the `GET` response headers of one target base URL. `https` selects
/// whether HSTS and the `Secure` cookie flag are required.
#[allow(clippy::too_many_arguments)]
pub fn analyze_security_headers(
    url: &str,
    host: &str,
    is_https: bool,
    request_seq: u32,
    evidence_method: &str,
    headers: &[(String, String)],
    excerpt: Option<&str>,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    let class = ActiveCheckClass::SecurityHeadersConfig;
    let csp = header_first(headers, "content-security-policy");
    let csp_lower = csp.unwrap_or("").to_ascii_lowercase();
    let csp_present = non_empty(csp);
    let xfo = header_first(headers, "x-frame-options").unwrap_or("").trim().to_ascii_uppercase();
    let xfo_valid = xfo == "DENY" || xfo == "SAMEORIGIN";
    let frame_ancestors = csp_lower.contains("frame-ancestors");

    if !csp_present {
        push_candidate(
            seen,
            out,
            RULE_CSP_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Eksik güvenlik başlığı: Content-Security-Policy yok".to_string(),
            "csp",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıt başlıklarında Content-Security-Policy bulunmadığını gözleyin.".to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    if is_https && !non_empty(header_first(headers, "strict-transport-security")) {
        push_candidate(
            seen,
            out,
            RULE_HSTS_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Eksik güvenlik başlığı: Strict-Transport-Security yok".to_string(),
            "hsts",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıt başlıklarında Strict-Transport-Security bulunmadığını gözleyin.".to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    let xcto = header_first(headers, "x-content-type-options").unwrap_or("").trim().to_ascii_lowercase();
    if xcto != "nosniff" {
        push_candidate(
            seen,
            out,
            RULE_XCTO_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Eksik güvenlik başlığı: X-Content-Type-Options nosniff değil".to_string(),
            "xcto",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. X-Content-Type-Options başlığının bulunmadığını veya nosniff olmadığını gözleyin.".to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    if !xfo_valid && !frame_ancestors {
        push_candidate(
            seen,
            out,
            RULE_FRAME_PROTECTION_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Tıklama hırsızlığına karşı koruma yok (X-Frame-Options / frame-ancestors)".to_string(),
            "frame",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıtta X-Frame-Options (DENY/SAMEORIGIN) ve CSP frame-ancestors bulunmadığını gözleyin."
                    .to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    if !non_empty(header_first(headers, "referrer-policy")) {
        push_candidate(
            seen,
            out,
            RULE_REFERRER_POLICY_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Eksik güvenlik başlığı: Referrer-Policy yok".to_string(),
            "referrer",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıt başlıklarında Referrer-Policy bulunmadığını gözleyin.".to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    if !non_empty(header_first(headers, "permissions-policy")) {
        push_candidate(
            seen,
            out,
            RULE_PERMISSIONS_POLICY_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            "Eksik güvenlik başlığı: Permissions-Policy yok".to_string(),
            "permissions",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıt başlıklarında Permissions-Policy bulunmadığını gözleyin.".to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
    for cookie in header_all(headers, "set-cookie") {
        let (name, missing) = cookie_missing_flags(cookie, is_https);
        if missing.is_empty() {
            continue;
        }
        let missing_text = missing.join(", ");
        let disc = format!("cookie:{name}");
        push_candidate(
            seen,
            out,
            RULE_COOKIE_FLAGS_MISSING,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            format!("Çerez bayrakları eksik: {name}"),
            &disc,
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                format!(
                    "2. Set-Cookie başlığındaki '{name}' çerezinde şu bayrakların eksik olduğunu gözleyin: {missing_text}."
                ),
            ],
            excerpt.map(str::to_string),
        );
    }
    // Version disclosure (Server with a digit / X-Powered-By present).
    let mut disclosures: Vec<String> = Vec::new();
    if let Some(server) = header_first(headers, "server") {
        let v = server.trim();
        if v.chars().any(|c| c.is_ascii_digit()) {
            disclosures.push(format!("Server: {}", truncate_chars(v, 80)));
        }
    }
    if let Some(xpb) = header_first(headers, "x-powered-by") {
        if !xpb.trim().is_empty() {
            disclosures.push(format!("X-Powered-By: {}", truncate_chars(xpb.trim(), 80)));
        }
    }
    if !disclosures.is_empty() {
        let joined = disclosures.join(" · ");
        push_candidate(
            seen,
            out,
            RULE_SERVER_VERSION_DISCLOSURE,
            class,
            url,
            host,
            request_seq,
            evidence_method,
            format!("Sürüm bilgisi açıklanıyor: {joined}"),
            "version",
            vec![
                format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
                "2. Yanıt başlıklarındaki Server / X-Powered-By değerlerinin sürüm bilgisi içerdiğini gözleyin."
                    .to_string(),
            ],
            excerpt.map(str::to_string),
        );
    }
}

/// Returns the cookie name and the list of missing flags (`Secure`, `HttpOnly`, `SameSite`).
/// Only the name and attribute names are read; the cookie value is never kept.
pub fn cookie_missing_flags(set_cookie: &str, is_https: bool) -> (String, Vec<&'static str>) {
    let mut parts = set_cookie.split(';');
    let first = parts.next().unwrap_or("");
    let raw_name = first.split('=').next().unwrap_or("").trim();
    let name: String = raw_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .take(64)
        .collect();
    let name = if name.is_empty() { "(adsız)".to_string() } else { name };
    let mut secure = false;
    let mut httponly = false;
    let mut samesite = false;
    for attr in parts {
        let a = attr.trim().to_ascii_lowercase();
        if a == "secure" {
            secure = true;
        } else if a == "httponly" {
            httponly = true;
        } else if a == "samesite" || a.starts_with("samesite=") {
            samesite = true;
        }
    }
    let mut missing = Vec::new();
    if is_https && !secure {
        missing.push("Secure");
    }
    if !httponly {
        missing.push("HttpOnly");
    }
    if !samesite {
        missing.push("SameSite");
    }
    (name, missing)
}

/// Analyzes the `OPTIONS` response's `Allow` header.
pub fn analyze_options_allow(
    url: &str,
    host: &str,
    request_seq: u32,
    evidence_method: &str,
    headers: &[(String, String)],
    excerpt: Option<&str>,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    let Some(allow) = header_first(headers, "allow") else {
        return;
    };
    let methods: Vec<String> = allow
        .split(',')
        .map(|m| m.trim().to_ascii_uppercase())
        .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_alphabetic() || c == '-'))
        .collect();
    let write_methods: Vec<String> = methods
        .iter()
        .filter(|m| !matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS"))
        .cloned()
        .collect();
    if write_methods.is_empty() {
        return;
    }
    let list = write_methods.join(", ");
    push_candidate(
        seen,
        out,
        RULE_OPTIONS_WRITE_METHODS,
        ActiveCheckClass::SecurityHeadersConfig,
        url,
        host,
        request_seq,
        evidence_method,
        format!("Sunucu yazma yöntemlerini açıklıyor (Allow: {list})"),
        "allow",
        vec![
            format!("1. {url} adresine kimlik bilgisi olmadan OPTIONS isteği gönderin."),
            format!("2. Allow başlığının şu yazma yöntemlerini listelediğini gözleyin: {list}."),
        ],
        excerpt.map(str::to_string),
    );
}

/// HSTS check shared by `security_headers_config` and `tls_basics`: fires once
/// per URL because both classes use the same rule id and dedupe key.
#[allow(clippy::too_many_arguments)]
pub fn analyze_hsts_only(
    check_class: ActiveCheckClass,
    url: &str,
    host: &str,
    request_seq: u32,
    evidence_method: &str,
    headers: &[(String, String)],
    excerpt: Option<&str>,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    if non_empty(header_first(headers, "strict-transport-security")) {
        return;
    }
    push_candidate(
        seen,
        out,
        RULE_HSTS_MISSING,
        check_class,
        url,
        host,
        request_seq,
        evidence_method,
        "Eksik güvenlik başlığı: Strict-Transport-Security yok".to_string(),
        "hsts",
        vec![
            format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
            "2. Yanıt başlıklarında Strict-Transport-Security bulunmadığını gözleyin.".to_string(),
        ],
        excerpt.map(str::to_string),
    );
}

// ---------------------------------------------------------------------------
// tls_basics (#12)
// ---------------------------------------------------------------------------

/// Analyzes a successful TLS handshake (`TlsProber::probe`).
#[allow(clippy::too_many_arguments)]
pub fn analyze_tls_info(
    origin: &str,
    host: &str,
    request_seq: u32,
    info: &TlsInfo,
    now_unix: i64,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    let class = ActiveCheckClass::TlsBasics;
    if is_legacy_tls_version(&info.protocol_version) {
        push_candidate(
            seen,
            out,
            RULE_TLS_LEGACY_VERSION,
            class,
            origin,
            host,
            request_seq,
            "TLS",
            format!("Eski TLS sürümü: {}", info.protocol_version),
            "tls-version",
            vec![
                format!("1. {host} adresine TLS el sıkışması yapın (yalnız el sıkışma; HTTP isteği yok)."),
                format!("2. Sunucunun {} sürümünü seçtiğini gözleyin.", info.protocol_version),
            ],
            Some(format!("TLS sürümü: {}", info.protocol_version)),
        );
    }
    if let Some(not_after) = info.certificate_not_after_unix {
        let days = days_until_expiry(not_after, now_unix);
        let date = format_unix_date(not_after);
        if days < 0 {
            push_candidate(
                seen,
                out,
                RULE_TLS_CERT_INVALID,
                class,
                origin,
                host,
                request_seq,
                "TLS",
                "TLS sertifikasının süresi dolmuş".to_string(),
                "tls-expired",
                vec![
                    format!("1. {host} adresine TLS el sıkışması yapın (yalnız el sıkışma; HTTP isteği yok)."),
                    format!("2. Sertifikanın bitiş tarihinin ({date}) geçmişte olduğunu gözleyin."),
                ],
                Some(format!("Sertifika bitişi: {date}")),
            );
        } else if days < TLS_EXPIRY_WARN_DAYS {
            push_candidate(
                seen,
                out,
                RULE_TLS_CERT_EXPIRING,
                class,
                origin,
                host,
                request_seq,
                "TLS",
                format!("TLS sertifikası 7 gün içinde bitiyor ({date}, {days} gün kaldı)"),
                "tls-expiring",
                vec![
                    format!("1. {host} adresine TLS el sıkışması yapın (yalnız el sıkışma; HTTP isteği yok)."),
                    format!("2. Sertifikanın bitiş tarihine ({date}) bakın: {days} gün kaldı."),
                ],
                Some(format!("Sertifika bitişi: {date} ({days} gün kaldı)")),
            );
        }
    }
}

/// Analyses a failed TLS handshake that is a finding (invalid/expired cert or
/// legacy-only protocol). Network/timeout failures are run failures instead.
pub fn analyze_tls_failure(
    origin: &str,
    host: &str,
    request_seq: u32,
    kind: crate::tls::TlsErrorKind,
    detail: &str,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    use crate::tls::TlsErrorKind;
    match kind {
        TlsErrorKind::CertificateInvalid => push_candidate(
            seen,
            out,
            RULE_TLS_CERT_INVALID,
            ActiveCheckClass::TlsBasics,
            origin,
            host,
            request_seq,
            "TLS",
            "TLS sertifikası geçersiz veya süresi dolmuş".to_string(),
            "tls-invalid",
            vec![
                format!("1. {host} adresine TLS el sıkışması yapın (yalnız el sıkışma; HTTP isteği yok)."),
                "2. Sertifika doğrulamasının başarısız olduğunu (süre dolmuş, geçersiz veya alan adı uyuşmuyor) gözleyin."
                    .to_string(),
            ],
            Some(format!("TLS el sıkışma hatası: {}", truncate_chars(detail, 200))),
        ),
        TlsErrorKind::LegacyProtocol => push_candidate(
            seen,
            out,
            RULE_TLS_LEGACY_VERSION,
            ActiveCheckClass::TlsBasics,
            origin,
            host,
            request_seq,
            "TLS",
            "Eski TLS sürümü: TLS 1.2 altı (el sıkışma başarısız)".to_string(),
            "tls-legacy",
            vec![
                format!("1. {host} adresine TLS 1.2+ ile el sıkışma deneyin (yalnız el sıkışma; HTTP isteği yok)."),
                "2. Sunucunun TLS 1.2 veya üstü bir sürüm öneremediğini gözleyin.".to_string(),
            ],
            Some(format!("TLS el sıkışma hatası: {}", truncate_chars(detail, 200))),
        ),
        TlsErrorKind::Network | TlsErrorKind::Timeout => {}
    }
}

fn format_unix_date(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| unix.to_string())
}

// ---------------------------------------------------------------------------
// auth_required_probe (#12)
// ---------------------------------------------------------------------------

/// A 2xx response with a non-empty body to an unauthenticated `GET` is a finding.
pub fn analyze_auth_probe(
    url: &str,
    host: &str,
    path: &str,
    request_seq: u32,
    evidence_method: &str,
    response: &ClientResponse,
    excerpt: Option<&str>,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    if !(200..300).contains(&response.status) {
        return;
    }
    let body = response.body_text();
    if body.trim().is_empty() {
        return;
    }
    push_candidate(
        seen,
        out,
        RULE_AUTH_BYPASS,
        ActiveCheckClass::AuthRequiredProbe,
        url,
        host,
        request_seq,
        evidence_method,
        format!("Kimlik doğrulaması olmadan erişilebilir: {path}"),
        &format!("auth:{path}"),
        vec![
            format!("1. {url} adresine kimlik bilgisi olmadan GET gönderin."),
            format!("2. Yanıtın {} döndüğünü ve gövde içerdiğini gözleyin.", response.status),
        ],
        excerpt.map(str::to_string),
    );
}

// ---------------------------------------------------------------------------
// input_reflection_probe (#12)
// ---------------------------------------------------------------------------

/// True when the response is an HTML 2xx page containing `marker`.
pub fn reflection_reflected(response: &ClientResponse, marker: &str) -> bool {
    if !(200..300).contains(&response.status) {
        return false;
    }
    let content_type = response.header("content-type").unwrap_or("").to_ascii_lowercase();
    if !content_type.contains("text/html") {
        return false;
    }
    response.body_text().contains(marker)
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_reflection(
    url: &str,
    host: &str,
    param: &str,
    request_seq: u32,
    evidence_method: &str,
    response: &ClientResponse,
    marker: &str,
    seen: &mut SeenFindings,
    out: &mut Vec<FindingCandidate>,
) {
    if !reflection_reflected(response, marker) {
        return;
    }
    let body = response.body_text();
    let excerpt = excerpt_around(&body, marker, MAX_EXCERPT_CHARS);
    push_candidate(
        seen,
        out,
        RULE_REFLECTED_INPUT_UNESCAPED,
        ActiveCheckClass::InputReflectionProbe,
        url,
        host,
        request_seq,
        evidence_method,
        format!("Yansıtılan girdi kaçışsız: {param} parametresi"),
        &format!("reflect:{param}"),
        vec![
            format!("1. {url} adresine GET gönderin (yalnız zararsız işaretçi: {marker})."),
            "2. text/html yanıt gövdesinde işaretçinin kaçışsız olarak aynen göründüğünü gözleyin.".to_string(),
        ],
        if excerpt.is_empty() {
            Some(format!("İşaretçi: {marker}"))
        } else {
            Some(excerpt)
        },
    );
}

/// Deterministic benign marker for one reflection probe (`duyarga-<12 hex>`):
/// alphanumeric only, never a script/event handler/HTML payload.
pub fn reflection_marker(run_id: &str, probe_index: usize, seq: u32) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(run_id.as_bytes());
    hasher.update(b":");
    hasher.update(probe_index.to_string().as_bytes());
    hasher.update(b":");
    hasher.update(seq.to_string().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    format!("duyarga-{}", &hex[..12])
}

// ---------------------------------------------------------------------------
// Excerpt helpers
// ---------------------------------------------------------------------------

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

/// Normalizes whitespace and keeps at most `max_chars` characters.
pub fn excerpt_first(body: &str, max_chars: usize) -> String {
    let collapsed: String = body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_chars(&collapsed, max_chars)
}

/// Excerpt centered on `needle` (≤`max_chars` characters), whitespace collapsed.
pub fn excerpt_around(body: &str, needle: &str, max_chars: usize) -> String {
    let Some(idx) = body.find(needle) else {
        return excerpt_first(body, max_chars);
    };
    let chars_before = body[..idx].chars().count();
    let half = max_chars / 2;
    let start_char = chars_before.saturating_sub(half);
    let start_byte = body
        .char_indices()
        .nth(start_char)
        .map(|(i, _)| i)
        .unwrap_or(idx);
    let tail = &body[start_byte..];
    let collapsed: String = tail.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max_chars)
}
