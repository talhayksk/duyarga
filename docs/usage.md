# Usage guide

Duyarga 0.1.0 — onboarding and passive security scan for .NET/C# and Angular/TypeScript projects.

The application UI is in Turkish. Turkish labels are quoted in parentheses next to the English description.

## First run

1. **Privacy consent (E-01).** The first launch shows a single screen titled "Verileriniz cihazınızda kalır" with four blocks: what stays on your device, when data leaves it, telemetry (off by default), and how to re-read the statement later.
   - "Kabul ediyorum ve başla" records the consent (statement `privacy.v1`, version `1.0`, a SHA-256 of the text, subject label "yerel kullanıcı", UTC timestamp) and continues.
   - "Kabul etmiyorum, çık" closes the application and records nothing. No data is processed before consent is granted; the consent is stored once and is not asked again on later launches.
   - If the consent cannot be saved, the screen shows the error and offers "Yeniden dene".
2. **Workspace folder (E-02).** After consent, choose the project root.
   - In the desktop app, "Klasör seç" opens the OS folder picker. If the picker fails, a labelled path field ("Klasör yolu") is shown as a fallback; in the browser preview the path field is always used.
   - A folder that cannot be read is reported on the same screen; choose another folder. A folder without project files is flagged as not looking like a project root and can still be chosen with "Yine de seç".
3. **Project detection (E-03).** Duyarga inspects the folder read-only and shows:
   - the detected project type (.NET/C#, Angular/TypeScript, both, or unsupported) with file counts and build signals;
   - unsupported files (for example Python files, shown as "desteklenmiyor");
   - detection notes (for example an EOL .NET target framework or an unsupported Angular major);
   - module cards for A (security), B (tests), C (Git/CI) and D (egress monitoring). In this version only module A is usable; the other cards show their planned/unavailable state.

   "Panele git" opens the dashboard; "Başka klasör seç" goes back to folder selection.

## Running a passive scan

1. On the dashboard or the Security screen, press "Taramayı başlat". A scan needs no AI key and no internet connection; it only reads files in the selected workspace and never runs your project's code.
2. The running screen shows six steps ("Proje tanınıyor", ".NET/C# kod kuralları", "Angular/TypeScript kod kuralları", "Gömülü sırlar", "Bağımlılıklar (NuGet, npm)", "Rapor hazırlanıyor") with progress.
3. To stop a scan, press "İptal et" on the progress screen, or the top-bar "Durdur" button (shortcut `Ctrl+Shift+X`, or `Cmd+Shift+X` on macOS), which cancels all running work. A cancelled scan saves no partial findings.

The scan runs in the same session; running it again appends new findings (no de-duplication yet, see [Current limitations](#current-limitations)).

## Reading the summary

The scan summary ("Tarama özeti") shows:

- the headline: completion status, files scanned, duration, and total findings with a per-severity breakdown (Kritik, Yüksek, Orta, Düşük, …);
- findings per class: "Kod zafiyeti" (code), "Gömülü sır" (secret), "Zafiyetli bağımlılık" (dependency);
- the severity distribution;
- the scan scope: files found/scanned/skipped and unsupported files ("Taranmayan dosyalar" when files were skipped);
- the versions used: "Bilgi tabanı 2026.12.21 (…)" and "Kural paketi .NET 2026.12.1, Angular 2026.12.1".

With no findings the summary shows "Bulgu bulunamadı — N dosya tarandı. Desteklenmeyen N dosya taranmadı." (it never says "clean" or "secure"). Press "İnteraktif raporu aç" to move to the finding report.

## Reading the finding report (read-only)

The report is read-only in this version: a banner states that finding decisions ("Çöz", "Dokunma", …) are not active yet.

- **Status counters.** The five status chips — "Açık", "Dokunulmadı (kullanıcı kararı)", "Risk kabul edildi", "Düzeltildi (doğrulanmadı)", "Doğrulandı" — show counts for the session and toggle a status filter when clicked. Every finding starts as "Açık" (`open`).
- **Search.** "Bulgu ara" searches title, description, CWE/CVE/GHSA identifiers and Turkish text, case-insensitively.
- **Filters.** "Önem" (severity), "Sınıf" (class: code / secret / dependency), "Dosya" (file or package). "Filtreleri temizle" resets the filters and the search.
- **Sort.** "Sırala" offers "Önem (yüksekten düşüğe)" (default), "Önem (düşükten yükseğe)" and "Dosya (A–Z)". Findings are grouped under severity headings (Kritik first) by default. Search and alternate sorts are applied in the UI over the findings loaded for the session.
- **Cards.** Each card shows severity and status badges, the title (a button that opens the detail drawer), CWE, location, short description and "Deterministik öneri var" when fix guidance exists. Dependency findings also show package and version, advisory identifier (CVE/GHSA), KEV/EPSS values or "bilinmiyor" when unknown, and the suggested fixed version.
- **Detail drawer (E-18).** Opening a card shows: "Ne" (description, CWE), "Nerede" (file and line, or package identity, plus a masked code snippet — secret values are hidden), "Neden", "Kanıtlı?" (a passive finding with no exploit evidence; for dependencies the advisory, KEV/EPSS status and fixed versions), "Nasıl düzeltilir" (deterministic guidance steps and, when present, a safe example) and "Karar geçmişi" ("Henüz karar yok." in this version). Press `Esc` or the close button to return to the report; focus returns to the card.

## Settings → Privacy

"Gizlilik" shows the consent record ("Kabul eden: yerel kullanıcı • date/time", "Bilgilendirme metni: privacy.v1 (sürüm 1.0)"), the full statement text again, and the telemetry setting: "Kullanım verisi/telemetri: Kapalı (varsayılan)". Telemetry is off by default and nothing in this version sends usage data.

## Where data lives

On Windows, everything is stored under `%APPDATA%\app.duyarga.desktop`:

| Path | Content |
| --- | --- |
| `duyarga.db` (plus `-wal` / `-shm`) | workspaces, sessions, scans, findings, consents, settings, knowledge-base and rule-pack records |
| `kb\seed\2026.12.21\kb.db` | materialised copy of the embedded seed knowledge base (read-only) |
| `backups\duyarga-pre-<from>-<time>.db` | pre-migration backups of `duyarga.db` (the two newest are kept) |

The application makes no network requests in this version. To start over from a clean state, close Duyarga and delete the `%APPDATA%\app.duyarga.desktop` folder; the next launch shows the privacy consent screen again.

## Current limitations

- **Pattern-based detections.** Code findings come from 7 tree-sitter/pattern rules for C# and TypeScript (for example `DUY-NET-001` CWE-502, `DUY-NET-003` CWE-79, `DUY-NG-001` CWE-79, `DUY-NG-004` CWE-95); more rules arrive with tickets #03/#04. Detections are indications, not proof of exploitability.
- **Secrets.** 8 secret rules (AWS key, private key, connection string, JWT, GitHub, Google, Azure, Stripe). Values are masked before storage or display; files over 256 KB are skipped for secret scanning and counted in the summary. Secret scanning can produce false positives in test fixtures.
- **Small seed knowledge base.** 2 advisories (NuGet `Newtonsoft.Json`, npm `lodash`), 1 EPSS score, no CISA KEV data (`kev` is `null` and shown as "bilinmiyor"). Knowledge-base and rule-pack updates are not implemented yet (#05).
- **Read-only findings.** Every finding starts as "Açık". Decisions ("Çöz", "Öyle kalsın / Dokunma", "Kendi önerimi uygula", "Risk kabul edildi olarak işaretle"), fixes, re-scans and decision history are not implemented yet (#06–#10).
- **No de-duplication.** Running a scan again in the same session adds the findings again with new IDs (#08).
- **No AI, no active testing, no report export.** AI, authorized active testing, tests, Git/CI, egress monitoring, the browser extension, packaging, the updater and evidence report export are not built yet. See the [README roadmap](../README.md#roadmap).
- **Platforms.** Only Windows 10/11 x64 is verified; macOS and Linux builds have not been tested.
- **Very fast scans.** Sample projects finish in milliseconds; the running screen may only be visible on larger projects.
- **UI language.** The interface is Turkish only in this version.
