# Usage guide

Duyarga 0.1.0 — one desktop app with four modules: **A** security review, **B** tests, **C** Git/CI and **D** egress monitoring. This guide covers the workflows as built on **2026-12-30**.

The application UI is in Turkish. Turkish labels are quoted in parentheses next to the English description. Every module has its screens wired (A–D, updates, uninstall data choice); where a control is still a deliberate placeholder, the guide says so and describes the behavior that exists under the IPC contract.

## Contents

- [First run](#first-run)
- [Module A — Security](#module-a--security)
  - [Passive scan and summary](#passive-scan-and-summary)
  - [Findings, decisions and detail](#findings-decisions-and-detail)
  - [AI connection and AI-assisted fixes](#ai-connection-and-ai-assisted-fixes)
  - [Own proposals without AI](#own-proposals-without-ai)
  - [Evidence report](#evidence-report)
  - [Knowledge-base and rule-pack updates](#knowledge-base-and-rule-pack-updates)
  - [Authorized active testing](#authorized-active-testing)
  - [Package inventory, updates and post-update fixes](#package-inventory-updates-and-post-update-fixes)
- [Module B — Tests](#module-b--tests)
- [Module C — Git and CI](#module-c--git-and-ci)
- [Module D — Egress monitoring](#module-d--egress-monitoring)
- [Application updates](#application-updates)
- [Settings](#settings)
- [Where data lives](#where-data-lives)
- [Troubleshooting](#troubleshooting)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Current limitations](#current-limitations)

## First run

1. **Privacy consent (E-01).** The first launch shows "Verileriniz cihazınızda kalır" with four blocks: what stays on your device, when data leaves it, telemetry (off by default), and how to re-read the statement later.
   - "Kabul ediyorum ve başla" records the consent (statement `privacy.v1`, version `1.0`, SHA-256 of the text, subject label "yerel kullanıcı", UTC timestamp; the step shows "Kabul ediliyor…") and continues.
   - "Kabul etmiyorum, çık" closes the application and records nothing. Nothing is processed before consent; the consent is stored once and not asked again on later launches.
   - If the consent cannot be saved, the screen shows the error with "Yeniden dene".
2. **Workspace folder (E-02).** A three-step indicator ("Adım N/3") shows progress.
   - "Klasör seç" opens the OS folder picker; if the picker fails, a labelled path field ("Klasör yolu") is shown as a fallback (the browser preview always uses the field).
   - An unreadable folder is reported on the same screen. A folder without project files is flagged as not looking like a project root and can still be chosen with "Yine de seç".
   - When a workspace is already active and you opened this screen with "Değiştir", "Vazgeç, panele dön" returns to the dashboard in every state.
3. **Project detection (E-03).** Duyarga inspects the folder read-only and shows the detected type (.NET/C#, Angular/TypeScript, both, or unsupported), file counts and build signals, unsupported files ("desteklenmiyor"), notes (for example an EOL target framework), and module cards for A (Güvenlik), B (Testler), C (Git/CI) and D (İzleme).
   - Supported projects: "Panele git" continues; "Başka klasör seç" goes back to folder selection.
   - Unsupported projects (for example Python only): there is no "Taramayı başlat" on the dashboard; the primary action is "Başka klasör seç".
4. **Dashboard (E-05, "Panel").** Module cards are links to their screens. Card B shows the last test run summary when available; card D shows the real `d.status` summary — "Kapalı" (note "Ayarlar'dan etkinleştirilir"), "Etkin - N olay" ("Kayıtlar İzleme ekranında."), "Etkinleştiriliyor…", "Durduruluyor…" or "Hata" — and links to `/monitoring`. The sidebar has Panel, Güvenlik, Testler, Git/CI, İzleme, Kanıt raporu and Ayarlar (all links). Below 1200 px the sidebar becomes a 64 px icon rail; below 768 px it becomes a drawer ("Menüyü aç"). While monitoring is enabled, the top bar shows the indicator "İzleme etkin - N olay" with a [Durdur] button (`runtime.stopAll`). The Panel also hosts the update banner (E-10, see [Application updates](#application-updates)).

## Module A — Security

### Passive scan and summary

1. On the dashboard or the Security screen ("Güvenlik"), press "Taramayı başlat". A passive scan needs no AI key and no internet connection; it only reads files in the selected workspace and never runs your project's code.
2. The running screen shows six steps ("Proje tanınıyor", ".NET/C# kod kuralları", "Angular/TypeScript kod kuralları", "Gömülü sırlar", "Bağımlılıklar (NuGet, npm)", "Rapor hazırlanıyor") with progress. "İptal et" cancels the scan; a cancelled scan saves no partial findings.
3. **Summary ("Tarama özeti").** Shows completion status, files scanned, duration, findings by severity and class ("Kod zafiyeti", "Gömülü sır", "Zafiyetli bağımlılık"), scan scope (files found/scanned/skipped, "Taranmayan dosyalar"), and the versions used (knowledge base and rule packs). With no findings it says "Bulgu bulunamadı — N dosya tarandı. Desteklenmeyen N dosya taranmadı." (never "clean" or "secure"). "İnteraktif raporu aç" opens the finding report.
4. Running a scan again in the same session appends new findings; there is no cross-scan de-duplication of new matches, so the report may show repeated findings with new ids. Prefer one session per review pass.

The Security screen ("Güvenlik") has tabs: findings / active testing ("Aktif test") / package versions ("Sürüm ve paketler").

### Findings, decisions and detail

- **Grouping.** Findings are grouped into families by default (for example "Güvenlik başlıkları" or a single CWE family, dependency package families, one active check class). A group header shows the family name, a `N bulgu` badge, the highest severity, a severity breakdown, and a status summary when not all findings are open. With more than 12 findings only the highest group and single-finding groups start open; "Tümünü aç" / "Tümünü kapat" toggle all; "Gruptakileri seç" selects the whole group (indeterminate when partial).
- **Filters and search.** Status chips ("Açık", "Dokunulmadı (kullanıcı kararı)", "Risk kabul edildi", "Düzeltildi (doğrulanmadı)", "Doğrulandı"), "Bulgu ara" (title, description, CWE/CVE/GHSA, Turkish text), severity, class, file/package filters, "Filtreleri temizle". Below 1200 px filters collapse behind "Filtreler (N)". While a filter is active, matching groups open and "Filtre etkin: n / m bulgu" is shown.
- **Sort.** "Gruplar: Önem (yüksekten düşüğe)" (default), "Gruplar: bulgu sayısı (çoktan aza)", "Gruplar: aile adı (A-Z)", "Gruplamadan: dosya (A-Z)", "Gruplamadan: Önem (düşükten yükseğe)".
- **Cards and drawer (E-18).** A card shows severity and status, the title (opens the detail drawer), CWE, location, description and "Deterministik öneri var" when fix guidance exists. The drawer opens with focus on its heading and sections in order: "Ne", "Nerede" (masked snippet; secret values hidden), "Neden", "Kanıtlı?", "Nasıl düzeltilir", "Karar", "Karar geçmişi"; "Gruptaki diğer bulgular" jumps within the family. `Esc` returns to the card.
- **Decisions.** Per finding or for a bulk selection:
  - **"Çöz"** — apply an approved fix (AI-assisted when an AI connection is active, or via your own proposal; see below). The finding stays open until a re-scan no longer produces it.
  - **"Öyle kalsın / Dokunma"** — no file changes; status becomes `untouched_user_decision` ("Dokunulmadı (kullanıcı kararı)"). It is never shown or counted as fixed or verified.
  - **"Kendi önerimi uygula"** — you supply the change; see [Own proposals](#own-proposals-without-ai).
  - **"Risk kabul edildi olarak işaretle"** — no file change; status becomes `risk_accepted`. Not "closed".
  - Every decision is recorded with who (local user), when, finding, option and the user's own text when present; "Karar geçmişi" lists them. The five status labels are fixed product-wide.
- **Status transitions.** After an approved fix: re-scan no longer produces the finding → `verified` ("Doğrulandı"); still produced → stays `open` with a "hâlâ açık" note; change applied but verification could not complete (for example the scan was cancelled) → `fixed_unverified` ("Düzeltildi (doğrulanmadı)"). "Geri al" restores the file byte-for-byte and returns the finding to `open`.

### AI connection and AI-assisted fixes

AI is optional. Everything except AI explanations, AI fix proposals and AI test generation works without it.

- **Settings → AI (E-07).**
  - **BYOK:** choose a provider (OpenAI, Anthropic, Gemini, Azure OpenAI, or an OpenAI-compatible endpoint with base URL), paste an API key, pick a model. The key is stored in the OS credential store; the UI only shows a masked hint.
  - **Local CLI agents ("Sistemde bulunanlar"):** "Yeniden tara" looks for `opencode`, `claude`, `codex` and `gemini` on `PATH`; "Bağlan" connects to the agent's own session — no key is requested or stored. You can also open an AI connection by sending the model name or picking a discovered local endpoint on ports `127.0.0.1:11434` (ollama), `:1234` (LM Studio), `:8080` (llama.cpp) or `:8000` (vLLM) ("Bağlan").
  - Only one connection is active. Switching or "Bağlantıyı kes" clears the previous one; switching away from BYOK removes the key from the credential store.
  - If a CLI or local endpoint is not found or fails you get a specific error (`AI_CLI_NOT_FOUND`, `AI_CLI_FAILED`, `AI_LOCAL_UNAVAILABLE`, `AI_MODEL_NOT_FOUND`).
- **Context approval (E-13) for every AI call.** Before anything is sent you see exactly what will be sent (the AI context dialog with "Önizlemeyi göster" / "Önizlemeyi gizle"). Approved bodies are byte-identical to the manifest shown; secrets in files and prompts are masked before the manifest is hashed, stored or sent. Rejecting sends nothing and stores nothing. A call can be decided once.
- **Fix flow.** "Çöz" with AI connected → the AI proposes edits → the diff dialog (E-20) shows each file's change; guard rules block suggestions that delete files, disable tests/skips or weaken checks (`FIX_GUARD_BLOCKED`); changes that alter test expectations show a separate warning and require a dedicated confirmation checkbox. "Onayla" applies through the write gate with a snapshot, then re-scans. The outcome dialog (E-21) shows "Doğrulandı", "Hâlâ açık" or "Doğrulanamadı", the diff summary and "Geri al". If the workspace changed since the proposal, approval fails with `APPROVAL_CONTEXT_CHANGED` and you can request a new proposal.
- **AI is not required for detection, scans or running tests.** Passive security rules, secret masking, active tests, running existing tests and package updates work with no AI connection.

### Own proposals without AI

"Kendi önerimi uygula" works without an AI connection:

1. E-19 lets you describe the change in a free-text instruction (optional, up to 4000 characters) and edit the full file in a diff-like editor (files up to 256 KiB; larger files or unsupported file types are rejected with `FIX_FILE_TOO_LARGE` / `FIX_UNSUPPORTED_FILE`). With an AI connection you can also turn the instruction into a proposal first ("Diff'e çevir") and then edit it.
2. The diff goes through the same approval dialog, the same guard checks and the same snapshot/apply/re-scan/revert path as AI fixes. The instruction text, proposal and decision are recorded in the history and the report.

### Evidence report

The "Kanıt raporu" screen (E-12) builds one report per session from stored records; nothing is sent anywhere.

- Sections: summary, knowledge-base/rule versions, findings and decisions (grouped by family), approvals and changes, re-scans, active tests (grouped by check class), test results (including generated test files and test fixes), package updates, Git/CI actions, and a D events summary (included when D data exists). Empty sections are omitted.
- "Rapor önizlemesi" shows the report; the table of contents counts records, tables and groups.
- Export writes **HTML** or **Markdown** to a location you choose (Tauri save dialog, with a path fallback). If the target exists you are asked before overwriting (`REPORT_TARGET_EXISTS` otherwise). **PDF is not offered** — the format is listed as unsupported with a reason (`REPORT_FORMAT_UNSUPPORTED`), no fake PDF is produced.
- Secrets are masked in every format; the report is deterministic for the same data.

### Knowledge-base and rule-pack updates

- **Settings → Bilgi tabanı (E-08)** shows the active knowledge-base version, build date, source, rule packs (version, rule count, signature status), the last successful update and the history (`kb.history`).
- **[Denetle]** (`kb.checkNow`) checks for newer data without applying it; **[Şimdi güncelle]** (`kb.updateNow`) downloads and activates it. Updates are one-way HTTPS GETs to OSV, CISA KEV and FIRST EPSS (allowlisted hosts, no redirects). The current snapshot stays active if anything fails, and the error is shown in a banner ("Bilgi tabanına git", "Yeniden dene", "Kapat") with a status-bar summary.
- Automatic updates run on a schedule when `auto_update_kb` / `auto_update_rules` are on (10-minute initial delay, then every 24 hours) and only after privacy consent. There is no offline queue: a failed update retries at the next schedule or on demand.
- Rule packs are delivered over a signed channel (`duyarga.rulechannel/v1`, Ed25519). In this build the channel URL is a placeholder, so a real update attempt returns `RULE_PACK_NETWORK`; the bundled seed remains active. Downloads are not cancelled midway (`kb.cancel` does not exist); controls are disabled while an update runs.

### Authorized active testing

Active testing sends real HTTP requests, so it is locked behind a written authorization record:

1. **Authorization (E-22).** Enter the target origin(s) and path scope(s), confirm ownership and accept the statement ("duyarga-active-terms-v1"). `authorization.save` stores one authorization per workspace; any scope change requires a new confirmation. Requests are confined to the given origins and path prefixes — redirects are followed manually only inside scope, and a target outside scope is never requested (`ACTIVE_OUT_OF_SCOPE`).
2. **Prepare a run (E-23).** Choose check classes and limits:
   - `security_headers_config` — header configuration checks (rules `DUY-ACT-001`..`009`)
   - `tls_basics` — TLS handshake basics (`DUY-ACT-010`..`012`; skipped for plain HTTP)
   - `auth_required_probe` — checks that the listed protected paths reject unauthenticated access (`DUY-ACT-020`, CWE-306; requires `protected_paths`)
   - `input_reflection_probe` — benign marker reflection on user-supplied GET probes (`DUY-ACT-021`, CWE-79; requires `reflection_probes`; marker is `duyarga-<12 hex>`)
   
   Limits: request budget 1..=1000 (default 200; each request, redirect hop and TLS probe consumes one) and rate 1..=20 req/s (default 5). The approval screen shows scope, classes and limits; approval starts the run (`active_run`).
3. **During a run (E-24).** Live progress, requests sent, findings so far and a stop action. "Durdur" (or `runtime.stopAll`) cancels; a request already in flight ends with a 10 s timeout. Only `GET`/`HEAD`/`OPTIONS` requests without a body and without credential headers are sent; each request's evidence (status, headers of interest, masked values) is stored.
4. **Result (E-25).** Findings grouped by check class, the run record (scope, authorization, budget used, stop reason), per-finding evidence and "Kanıtı gör". Active findings join the normal finding report as origin `active` and the same decision flow. The report includes an "Aktif test" section with the authorization record, evidence and run table.
5. **When connectivity is missing** the run is refused (`OFFLINE` with active connectivity requirement); when the budget runs out the run stops with `budget_exhausted` (`ACTIVE_BUDGET_EXHAUSTED`). A second concurrent run is not locked out at the database level — avoid starting two runs at once.

### Package inventory, updates and post-update fixes

On the Security screen, the "Sürüm ve paketler" tab works per session.

1. **Inventory (E-26).** "Envanteri çıkar" reads `.csproj`/`Directory.Packages.props`/`packages.lock.json`/`global.json` and `package.json`/`package-lock.json`, plus the installed .NET SDK list (`dotnet --list-sdks`). Read-only and AI-free; online it may ask the official registries (`api.nuget.org`, `registry.npmjs.org`) for latest versions (one-way GET, no auth); offline it falls back to fixed versions recorded in the knowledge base, and shows "bilinmiyor" when neither is available. The SDK box reports `ok` or a missing/mismatch warning; **Duyarga never installs or updates machine-level SDKs or runtimes** ("Duyarga makine düzeyinde SDK/runtime kurmaz veya güncellemez."). Filter with "Tümü / Açığı olanlar / Eski paketler"; open a row for advisories, CVSS, fixed versions and source file.
2. **Update approval (E-27).** Select recommended suggestions and "Seçilenleri güncelle" → a diff-style plan of packages (old → new, patch/minor/major) and files to change → approval. Major updates show a breaking-risk block with a required acknowledgement (`confirmations.major_ack`; missing → `APPROVAL_CONFIRMATION_REQUIRED`). If the inventory changed meanwhile the approval is invalidated (`APPROVAL_CONTEXT_CHANGED`); refresh and retry.
3. **Execution and result (E-28).** After approval the update runs in the background: snapshot → edit version files → restore (`dotnet restore` / `npm ci` or lock-only) → build → run the affected test suites. Five live steps are shown. Outcome:
   - **"Doğrulandı"** — build succeeded, no failed tests and **no skipped tests**; or "yalnız derleme" when the project has no tests (noted explicitly).
   - **"Güncelleme doğrulanmadı"** — build or tests failed, or a test was skipped ("Atlanan testler geçti sayılmaz"); with error details and deterministic guidance. It is never labelled verified.
   - **"Geri dön (güncelleme öncesine)"** — no approval needed; if you edited the files since, it refuses with `UPDATE_REVERT_CONFLICT`. Reverting also returns linked dependency findings to `open`.
   - There is no cancel during an update (`runtime.stopAll` does not stop it) and no concurrent update lock; an app restart during execution marks it failed (`APP_RESTARTED`).
4. **Post-update AI fix (E-29).** For an unverified update with an AI connection: "AI ile hatayı çöz" sends the update summary, a bounded failure excerpt and up to 3 file windows after context approval, shows a root-cause diff with the same guards, applies on approval and reruns build/tests: "Düzeltildi ve doğrulandı", "Hâlâ başarısız" or "Yeniden çalıştırma tamamlanamadı". "Düzeltmeyi geri al" reverts only the fix; "Güncellemeyi geri al" reverts the whole update.

## Module B — Tests

The "Testler" screen (E-30) has `.NET` and `Angular` tabs (deep-linkable via `?framework=`); Angular has a "Tür:" segmented filter with "Birim" / "E2E" (deep-linkable via `?framework=angular&kind=e2e`).

- **Requirements.** `dotnet` on `PATH` for .NET tests (`DOTNET_SDK_NOT_FOUND` otherwise); Node 22 on `PATH` and installed project `node_modules` for Angular unit tests (`NODE_NOT_FOUND`, `NPM_DEPS_MISSING`); the runner sidecar file (`RUNNER_MISSING` if not found; see README for its location); Playwright in the project or vendored for e2e (`PLAYWRIGHT_UNAVAILABLE`, `NO_E2E_CONFIG`, `NO_E2E_TESTS`). Karma projects get `KARMA_UNSUPPORTED`; Angular test builders other than the Vitest-based unit-test builder get `UNSUPPORTED_RUNNER`.
- **Run existing tests without AI.** "Testleri çalıştır" starts a run (one at a time; a second gives `TEST_RUN_ALREADY_RUNNING`). While running you see "Testler çalışıyor: N/M" with a progress bar and "İptal" (no approval needed); the top bar also shows a running indicator with "Durdur". Cancelling keeps already completed results; there is no partial result streaming — results are stored when the run ends. If the app is closed mid-run, the run is marked `crashed` at next start (`APP_RESTARTED`).
- **Results.** Summary "Geçti N · Kaldı N · Atlandı N" with the fixed note "Atlanan testler geçti sayılmaz"; groups by failed test class, `Geçti (N)` and `Atlandı (N)` groups; order failed → skipped → passed (or group order); filters "Tümü / Kaldı / Atlanan"; "Son çalıştırmalar" selects history (`tests.history`). Build failures, missing runner, unsupported frameworks and crashed runs are shown honestly with "Yeniden dene".
- **Test detail (E-33).** Clicking a row opens the deep-linked detail (or `Başarısız test ayrıntısı` for failed tests): status, duration, failure message, location (`file:line`), collapsible stack-trace summary, and for Angular/e2e the numbered "Kalan adımlar", bounded output excerpt, and — for e2e failures — the failure screenshot (`tests.screenshot`, shown inline with alt text and a path fallback; > 5 MiB → `TEST_SCREENSHOT_TOO_LARGE`).
- **AI test generation (E-31 / E-32).**
  - .NET: "Test üret" with an AI connection opens a form for API endpoints (method + path + optional description) and/or modules, plus a **required** test environment base URL (absolute http/https) when endpoints are listed.
  - Angular e2e: "Başlangıç adresi (URL)" and 1–20 user flows ("Akış ekle"; each with "Akış adı" and "Adımlar (serbest metin)"), and requires `angular.json`.
  - The AI context dialog (E-13) shows what is sent; on approval the proposal is validated (≤ 10 files, ≤ 128 KiB each; `.cs`/`.csproj` or `e2e/*.spec.ts` and an optional new `playwright.config.ts`; paths inside the workspace; no binary, key or `.git` files; all-or-nothing). E-32 shows every new/changed file with the diff; "Onayla, yaz ve çalıştır" writes through the write gate and starts a run tagged "Üretilen test" (failure to start is reported). "Vazgeç" writes nothing. If a target file changed after preparation you get `TARGET_FILE_CHANGED`. Guard rules block deleting or disabling tests (`.skip`, `test.only`, removals) unless it is an explicitly confirmed test-expectation change. There is no separate revert command for generated test files: the snapshot stays recorded, you revert manually or with Git.
  - Playwright missing: files can still be approved and written, and the run ends with `PLAYWRIGHT_UNAVAILABLE`.
- **AI fix of a failed .NET test (E-33 → E-34).** Available for failed .NET test results only (`FIX_NOT_APPLICABLE` otherwise). "Kök nedeni açıkla ve düzeltme öner" sends the failure context (message, location, short stack trace, ≤ 120-line source window) after context approval. E-34 shows the root cause and the diff; "Onayla ve düzelt" applies it and reruns **only that test**:
  - passed → "Düzeltildi ve doğrulandı" (`verified`);
  - failed → "Hâlâ başarısız" (`still_open`);
  - skipped → "Atlanan test doğrulanmış sayılmaz";
  - rerun could not start/finish → "Yeniden çalıştırma tamamlanamadı".
  
  "Geri al" restores the file byte-for-byte. A test-expectation change requires the separate checkbox. Guard blocks show a fixed message with only "Vazgeç".
- **Angular e2e runs.** "E2E testlerini çalıştır" runs the project's Playwright tests with `--reporter=json`; the runner maps results, extracts remaining steps and saves screenshots for failed tests. Real Playwright/Chromium output is not yet verified in a live environment; runner tests use stub CLIs.

## Module C — Git and CI

The "Git/CI" screen (E-35) handles repository status, GitHub connection, approved Git actions, pull requests and CI, and the auto-select plan.

- **Repository and remote.** The workspace must be a Git repository (`NOT_A_GIT_REPO` otherwise). Only `https://github.com/...` and `git@github.com:...` remotes are supported in v1.0; other hosts show a fixed "only GitHub" notice with commit/push disabled. No remote shows its own state. Credentials in remote URLs are stripped before display.
- **Connect GitHub.**
  - **Device flow** needs `DUYARGA_GITHUB_CLIENT_ID` in the environment; without it the dialog shows `GITHUB_APP_NOT_CONFIGURED` and points to the PAT field.
  - **Personal Access Token:** paste a token (password field; it is not kept in DOM/state after saving). It is validated with `GET /user` and stored only in the OS credential store.
  - "Bağlantıyı kes" removes the stored tokens. Token refresh is not implemented; re-connect when a token expires.
- **Approved actions (E-36 / E-37 / E-38).** Each action is prepared first and then approved on a dialog showing exactly what will happen:
  - **Branch** — "Yeni dal oluştur": the branch name is validated; "Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok."; the default branch and protected branches are blocked (`GITHUB_PROTECTED_BRANCH`).
  - **Commit** — only the files you select are added (never `-A`); the commit message is editable before approval; repository hooks run (no `--no-verify`). Nothing to commit → `GIT_NOTHING_TO_COMMIT`.
  - **Push** — the current branch is pushed by explicit refspec; force, delete and tags are not possible.
  - **Pull request** — title/body approval; an option "PR'a eklenecek kanıt raporu" attaches the evidence report summary to the PR body (no file is added to the repository). An open PR for the branch gives `GITHUB_PR_EXISTS` with the existing number.
  
  If you cancel, no Git command runs. If the branch, HEAD, selected files or remote changed after preparation, the approval is invalidated (`APPROVAL_CONTEXT_CHANGED`). Git failures show the masked output summary (`GIT_COMMIT_FAILED`, `GIT_PUSH_FAILED`).
- **Pull request and CI (E-39).** A PR shows link, title, head → base and CI state: "Çalışıyor", "Geçti" or "Kaldı", with the failing check name and link and an expandable check list. When CI cannot be fetched, the last known state is kept with an error line. Polling runs in the UI (15 s, then 30 s after 2 minutes, then 60 s after 5 minutes; pauses when the tab is hidden); "Durumu yenile" refreshes (`git.pr.refreshCi`). CI polling state is stored per poll (last 100 per PR).
- **Auto-select plan (E-40).** The "Otomatik seçim" switch (`auto_select_enabled`, off by default) is required (`AUTO_SELECT_DISABLED` otherwise). The plan is deterministic and AI-free; its disclaimer is fixed: "Bu mod yalnızca sonraki adım planını hazırlar; onayın olmadan hiçbir adım çalışmaz. Zamanlanmış veya tetikleyicili otomatik çalıştırma yoktur."
  - Five steps: branch create → commit → push → PR create → CI watch. If the working tree is clean the plan completes with nothing to do; on a feature branch the branch-create step is skipped. Branch names use `duzeltme/<rule>-<slug>`; the suggested commit message uses the verified fix when available.
  - Each step waits for its own approval ("Onayla", "Düzenle", "Reddet"). Editing re-prepares the step. Approving executes it and moves to the next step; a failure or blocked step stops the plan and marks the remaining steps "Durduruldu".
  - "Yeniden dene" (only in a stopped plan, for a failed step) re-prepares it; "Planı kapat" closes it; "Tümünü reddet" rejects the plan. Rejecting one step closes the plan. Generating a new plan supersedes the previous active one. `ci_watch` starts automatically after the PR and completes when CI finishes (polled by the UI every 15 s).
- **Report.** Every Git action, PR and plan step appears in the "Git/CI eylemleri" section of the evidence report.

## Module D — Egress monitoring

Module D reports which local application sent how many bytes to which destination, plus web form submission metadata when the browser extension is installed. It is **disabled by default**.

- **The screen (E-41–E-48, `/monitoring`).** "İzleme" in the sidebar opens the D screen (`h1` "İzleme") with two tabs: "Olay gezgini" and "Tarayıcı eklentisi".
  - **Closed (E-41):** the headline "İzleme kapalı - bu cihazda dışarı veri çıkışı izlenmiyor. Arka planda servis çalışmıyor, olay kaydedilmiyor", the "Ne görür / ne görmez" block ("Görür: hangi uygulamanın, hangi hedefe (alan adı / SNI / DNS), ne zaman, kaç bayt ve giden yönde…" / "Görmez: TLS içeriği. Trafik çözülmez, araya girilmez; içerik görünmez."), the owner note "Bu modülü yalnız cihazın sahibi veya yetkilisi etkinleştirmelidir." and [Etkinleştirme bilgilendirmesini aç]. Retained records stay readable below ("Kayıtlı olaylar (salt görüntüleme)" — "Korunan olay kaydı yok." when empty). If the platform cannot capture, the reason is shown instead of the activation button.
  - **Activation (E-42 / E-43):** the information dialog "Arka plan servisi hakkında bilmeniz gerekenler" lists six blocks (a service runs in the background; what it watches; what it does not see — "Trafik çözmez, araya girmez"; what it stores locally; what it never sends; how to stop — "6. Nasıl durdurulur: Her ekranda üst çubuktaki [Durdur] düğmesi (veya Ctrl+Shift+X) izlemeyi tek işlemle durdurur…") with [Okudum, devam et]. The "Etkinleştirme onayları" step collects the two separate consents (`d_activation`: "Bilgilendirmeyi okudum; arka plan servisinin çalışmasını ve olay kaydını onaylıyorum." and `d_institution_statement`: "Bu cihaz kuruma aittir ve çalışanlar bilgilendirilmiştir.", recorded with who/when) and offers [Etkinleştir] ("Devam etmek için iki onayı da işaretleyin.") → the approval dialog "Etkinleştirme onayı" ("Arka plan servisi kurulsun ve izleme başlatılsın mı?"; [Onayla ve etkinleştir]).
  - **Install progress (E-44):** "Servis kuruluyor" with four live steps — "Yönetici izni", "Servis kaydı", "Servis başlatma", "Doğrulama" (`elevation`, `register`, `start`, `verify`) — from `evt.d.install_progress`. On failure the screen names the cause: `D_ELEVATION_DENIED` ("Yönetici izni vermediniz; servis kurulmadı, izleme kapalı."), `D_PERMISSION_REQUIRED` (allow the system extension on macOS, or provide pkexec/sudo on Linux), `UNSUPPORTED_KERNEL`, `D_INSTALL_FAILED`, `D_ALREADY_ENABLED`, `D_SERVICE_UNAVAILABLE`. No poll/percentage indicator is shown.
  - **Enabled (E-45):** the "İzleme etkin" live alert card ("Yeni veri çıkışı", "Son 5 saniyede N olay"; "Uyarı akışını duraklat" pauses only announcements and the visual stream — "Canlı duyurular duraklatıldı; kayıt sürüyor." — recording continues), filters ("Uygulama", "Hedef alan adı", "Hedef IP", "Zaman aralığı": Tümü / Son 15 dk / Son 1 saat / Son 24 saat / Özel, "Dönem (period_id)"; [Filtrele], [Filtreleri temizle]), the event table ("Zaman", "Uygulama", "Hedef", "Bayt", "Yön", "İçerik": "İçerik görünmüyor"), rows "Web gönderimi (tarayıcı eklentisi)" with "Sayfa içeriği ve alan değerleri kaydedilmedi.", [Daha fazla yükle], selection + [Sil] and [Tümünü sil], the retention line ("Saklama: en fazla N gün veya N olay kaydı; sınır aşılınca en eski kayıtlar silinir.") and [Durdur]. Live events arrive through `evt.d.events` (batches ≤ 200; dropped events are counted in a visible warning "Bazı canlı olaylar atlandı (N olay)…"). An empty list says "İzleme etkin. Henüz veri çıkışı olayı yok…".
  - **Detail (E-46):** selecting an event opens the "Olay ayrıntısı" drawer: application (name, path, signer/bundle id, PID), destination (host, host source, SNI, IP, port, protocol), time, direction, bytes and byte quality (kesin / yaklaşık / bilinmiyor), capture backend, content visibility ("İçerik görünmüyor", "İçerik görünmüyor - TLS içeriği varsayılan olarak görünmez.", "Araya girme yok - Duyarga trafiği çözmez, engellemez, bağlantıyı kesmez."), matching browser-extension items ("Web gönderimi (tarayıcı eklentisi)") and [Bu kaydı sil].
  - **Stop (E-47):** [Durdur] asks "İzlemeyi durdur": "İzleme durdurulsun mu? Arka planda izleme süreci kalmayacak ve yeni olay kaydedilmeyecek. Saklanan kayıtların ne olacağı durdurmadan sonra sorulur." and stops the service (`d.stop`); the service is not uninstalled. The top bar [Durdur] and `Ctrl+Shift+X` call `runtime.stopAll` instead, which also stops running scans/active runs/tests and leaves the same pending keep/delete choice.
  - **Keep or delete (E-48):** after a stop with a pending period a banner waits ("Saklanan N olay kaydı için kayıt kararı bekleniyor.", [Kayıt kararını ver]) and the "Kayıt kararı" step asks "Saklanan N olay kaydı ne yapılsın?" with "Koru" ("Kayıtlar görüntülenebilir kalır; yeni olay eklenmez.") or "Sil" ("Kayıtlar bu cihazdan kalıcı olarak silinir.", with the "Silme onayı" confirmation "… kalıcı olarak silinecek. Bu işlem geri alınamaz."); [Seçimi uygula] or [Sonra sor] (`d.resolveStopChoice`). Outcome "Kayıtlar korundu (N olay)." / "Kayıtlar silindi (N olay)."; the choice is final (`D_STOP_NOT_PENDING` if there is nothing pending). Deleting removes that period's transport and extension events; the browser spool/config files are only removed by [Tümünü sil] (`d.events.deleteAll`, see below).
  - **Browser extension tab:** "Tarayıcı eklentisi" lists Chrome, Edge and Firefox with their state ("Kurulu değil" / "Devre dışı" / "Etkin"), version, connected/last-seen/disabled times and per-browser controls ([Eklentiyi kur] shows install steps per browser, [Etkinleştir] opens the consent dialog "Eklenti etkinleştirilsin mi?", [Devre dışı bırak], [Yeniden denetle]); Safari is not supported ("Safari v1.0'da desteklenmiyor (sonraki sürüm)."). While D is off the panel says "D izlemesi kapalıyken eklenti etkinleştirilemez." The collection gate and native-messaging details are below.
- **What it records.** For each outbound connection/flow: timestamp (UTC), application name, PID, signer (Windows Authenticode publisher name), destination IP and port, protocol, destination hostname when known by DNS query/response (Windows), driver-provided hostname (macOS) or DNS inference (Linux), outbound bytes, host source and byte quality (`exact` / `approximate` / `unavailable`). **Never** recorded: payloads, URLs, TLS contents, page content or field values. Content visibility is stored as `not_visible`. Filters drop loopback/unspecified destinations, Duyarga's own processes (`duyarga`, `duyarga-runner`, `duyarga-nm-host`, `duyarga-d-service`), and zero-byte connects.
- **Enablement (two consents).** Activation needs two separate consent records (`d_activation` and `d_institution_statement`, the institutional statement) collected in the activation flow, then an explicit approval. On approval Duyarga installs/starts the platform service with the usual elevation prompt:
  - Windows: service `duyarga-d-service` (single UAC prompt; user-mode ETW, no kernel driver). The elevated installer copies the binary to the protected path `%ProgramFiles%\Duyarga\duyarga-d-service.exe`, verifies that the copy (and its directory) is writable only by Administrators/SYSTEM/TrustedInstaller, registers the service from that copy, and calls only absolute `%SystemRoot%\System32` tools (`sc.exe`, `powershell.exe`; uninstall script via `-EncodedCommand`, no temporary `.ps1`). If the ACL check fails the install fails closed (`D_INSTALL_FAILED`). The service's own `uninstall` (`duyarga-d-service.exe uninstall`, run from the protected copy) removes the protected binary and directory best-effort; the NSIS uninstall hook only removes the service registration (`sc.exe delete`) and does not delete the protected copy — that file can remain under `%ProgramFiles%\Duyarga` after an app uninstall (known gap; not verified on a clean machine).
  - macOS: launchd daemon `app.duyarga.d-service` plus the Network Extension content filter; the system prompts for the extension approval (`D_PERMISSION_REQUIRED` until approved).
  - Linux: systemd unit `duyarga-d-service.service` (root; requires kernel >= 5.8 with BTF — `UNSUPPORTED_KERNEL` otherwise; pkexec/sudo prompt, `D_PERMISSION_REQUIRED` if no elevation tool exists).
  
  Errors during install are reported per step (`elevation` / `register` / `start` / `verify`): `D_ELEVATION_DENIED` (you cancelled the prompt), `D_INSTALL_FAILED`, `D_ALREADY_ENABLED`, `D_SERVICE_UNAVAILABLE`.
- **Local IPC hardening.** The `d_ipc` token (`{data_dir}/d_ipc_token`, 64 hex) is rotated on every app open and every service start; it is written atomically with `create_new`/`O_NOFOLLOW`, `0600` on Unix, and symlinks are rejected. Before sending the token, each client checks that the pipe server's executable image is the expected one (the protected `%ProgramFiles%\Duyarga\duyarga-d-service.exe` in release; the core's `duyarga.exe` for the native-messaging host); an unexpected server gets no token. The listener takes the first pipe instance (`FILE_FLAG_FIRST_PIPE_INSTANCE`), allows 9 pipe instances at most, at most 8 concurrent connections, a 5 s authentication timeout and 8 KiB before authentication. The pipe SDDL still includes Authenticated Users (`AU`); the token, server-image check and limits are the compensating controls. Unix sockets rely on file permissions (0600). The macOS Network Extension socket is `0600`, accepts at most 4 clients, and the reader enforces a 256 KiB line cap and a 5 s read timeout.
- **Monitoring period.** Enabling opens a period; events accumulate under it. Stopping (`d.stop` from the screen's own [Durdur] dialog, or the top-bar [Durdur] / `Ctrl+Shift+X` via `runtime.stopAll`) asks the service to flush the queue and close the period (`stop_reason = user_stop`) and stops capture; the service is not uninstalled. You then choose for the recorded events: **keep** or **delete** (`d.resolveStopChoice`; deleting removes the period's transport and extension events). `D_STOP_NOT_PENDING` if there is no pending stop choice; `D_NOT_ACTIVATED` when D is not enabled. An app update stops an enabled D service cleanly only after the package is downloaded and verified, and keeps records (`stop_reason = upgrade`); if the download or signature fails, D stays enabled with its period open. After a successful update D resumes its prior enabled state.
- **Event explorer.** Queries (`d.events.list`) filter by application, destination host, destination IP, time range and period (AND-combined; `ts_utc` descending, cursor-paginated up to 200 per page). `d.events.get` returns one event with read-time extension matching (`extension_items`, matched within ±5 s on browser + site host, up to 200 items; matching is an indication, not proof). Selected events can be deleted (`d.events.delete`) or all events cleared with "Tümünü sil" (`d.events.deleteAll`; besides the DB rows this also deletes `extension-spool.ndjson` and `extension-config.json`); deleting is idempotent. Events are also summarized in the evidence report's "D olayları" section.
- **Retention.** Default 30 days / 1,000,000 events ("Gün" / "Olay" limits; ranges 1–3650 days and 1–100,000,000 events). The service enforces retention hourly and at startup; changes are pushed to a running service. Events lost to queue overflow are counted in `lost_events` and shown, not hidden.
- **Browser extension.** Chrome, Edge (MV3) and Firefox (MV2), fixed identities `ocjmidhlcjendanhhifhfbfebmoldoin` (Chromium) and `duyarga@duyarga.app` (Firefox), native host `com.duyarga.bridge`.
  - Installation: build with `node packages/extension/scripts/build.mjs` (or use the `dist/` output) and load unpacked — Chrome/Edge: `chrome://extensions` / `edge://extensions` → Developer mode → "Load unpacked" → `dist/chrome`; Firefox: `about:debugging#/runtime/this-firefox` → "Load Temporary Add-on…" → `dist/firefox/manifest.json`. The native host manifest is written when D is enabled (Windows HKCU keys under Chrome/Edge/Mozilla NativeMessagingHosts; macOS/Linux standard per-user directories); without it the extension stays disconnected.
  - Permissions: `nativeMessaging`, `storage` only. No network access, no remote code.
  - What is collected on form submit: site host (form action host or page host), ordered field **types** (`password`, `email`, `tel`, `number`, `search`, `files`, `text`), file **name and MIME type** (max 20 files; `name` ≤ 255, `mime` ≤ 100 chars). Never values, file contents, cookies, storage or page HTML. `kind` is always `form_submit` (no `xhr_submit`, no iframes, `HTMLFormElement.submit()` not captured).
  - Popup: connection state, whether collection is active, and a summary of the last submission (site, kind, time, field types, file count) — no file names, no values. One click disables/enables the extension; disabling disconnects immediately and collection stops. Collection requires D enabled **and** the browser extension enabled in the app (`collect` gate, fail-closed; if the app is closed the extension uses the last known config, default off).
  - When Duyarga is closed, submissions go to a local spool (`extension-spool.ndjson`, ≤ 10,000 lines) and are ingested on the next app start if D and the extension are still enabled (the app opens its `app_ipc` listener and ingests the spool on every start; re-ingest is idempotent). [Tümünü sil] (`d.events.deleteAll`) also deletes the spool and `extension-config.json`.
- **Limits.** Destinations and byte counts, not content; no TLS interception or blocking; macOS hostname only for by-name flows, bytes approximate; Linux DNS mapping is best-effort (same PID querying two names can mis-map); Windows captures only while the service runs with elevation. No `xhr_submit`, no iframe forms. Pausing the live stream does not pause recording; deleting events is permanent (no undo). Events retained are capped by the retention limits; events lost to queue overflow or dropped pushes are counted and shown, not hidden.
- **Platform support.** Windows (ETW) is the verified target; Linux eBPF and macOS NE are implemented but not yet run on their platforms; the Linux eBPF object is not compiled or packaged yet, so Linux capture is not usable from the packages in this build.

## Application updates

The core flow is `appUpdate.check` → `appUpdate.prepareInstall` → `appUpdate.install`; the Tauri updater bridge verifies the package signature with minisign (`requireSignedVersion: true`: the `.sig` trusted-comment version must equal the manifest version) and the core only accepts a strictly newer SemVer version (a downgrade, equal or invalid version is not offered).

- **Where updates appear.** The "Panel" shows the E-10 banner when an update is available. Settings → "Gizlilik" → "Uygulama güncellemeleri" shows "Sürüm 0.1.0 • kanal: kararlı" (or "beta kanal"), a status line — "Henüz denetlenmedi.", "Duyarga güncel (0.1.0, kararlı kanal). Son denetim: …", "Güncelleme denetlenemedi: çevrimdışısınız.", the available version or an error — and the manual [Güncellemeyi denetle] button ("Denetleniyor…" while running). That screen never checks automatically; the Panel runs one automatic `appUpdate.check` per session after the first scan. The app also checks hourly in the background while running. The note "Güncellemeler kullanıcı onayı olmadan indirilmez veya kurulmaz." is always shown.
- **Available banner (E-10).** "Duyarga X hazır (kararlı kanal). Şu anki sürüm: Y." with [İndir ve kur] and [Daha sonra] (which hides this version for the session; the Settings card still offers it). If D is enabled, a note says "D etkin - güncelleme sırasında izleme geçici olarak durur; güncelleme sonrası D yeniden etkin ve çalışır durumda olur."
- **Approval.** [İndir ve kur] calls `prepareInstall` (nothing is downloaded yet; it creates a single-use confirmation token valid for 10 minutes) and opens the dialog "Güncelleme kurulsun mu?" ("Güncelleme onayı") showing the new version, channel, current version, the D note and "Onaylamadan önce hiçbir şey indirilmez veya kurulmaz. Kurulum başladıktan sonra iptal edilemez." with [Vazgeç] / [Onayla ve kur]. Only [Onayla ve kur] calls `install({confirm_token})`. Cancelling leaves the banner; the next [İndir ve kur] issues a new token (the old one becomes invalid) and a stale `downloading` state is normalised back to `idle` on the next `check()` once the token is missing or expired.
- **Install order.** `install` first downloads the package and verifies the minisign signature and signed version; only then, if D is enabled, it stops the D service (closing the period with `stop_reason = upgrade`, records kept) and then installs and restarts the app (the shell restarts it). "İndiriliyor…" then "Kuruluyor… Uygulama yeniden başlatılacak." cannot be cancelled. A network or signature failure (`APP_UPDATE_SIGNATURE`: "Güncelleme paketi doğrulanamadı (imza); kabul edilmedi…") keeps the current version running and leaves D enabled with its period open; a failure to stop D aborts before installing. On the next start an interrupted install is reset and D resumes its prior enabled state.
- **Errors.** Network, signature, not-available and generic failures show the Turkish message for `APP_UPDATE_NETWORK` / `APP_UPDATE_SIGNATURE` / `APP_UPDATE_NOT_AVAILABLE` / `APP_UPDATE_FAILED` with the current version, plus [Yeniden denetle]. With the placeholder `APP_UPDATE_PUBKEY` no key is configured and no `latest.json` is published, so [Güncellemeyi denetle] fails closed without a network request: it shows "Güncelleme artık kullanılamıyor (yeni sürüm bilgisi güncel değil veya onay süresi doldu). Mevcut sürüm (0.1.0) çalışmaya devam ediyor." (the message does not distinguish a missing channel configuration; a real key fixes this). The update dialog shows no release-notes link (`AppUpdateCheckResult` has no `notes` field in this contract).
- **Uninstall data choice (E-11).** Settings → "Gizlilik" → "Kaldırma": "Kaldırma projelerinizdeki dosyalara dokunmaz. D etkinse arka plan servisi durdurulup kaldırılır." Then "Yerel veriler (bulgular, raporlar, olay kayıtları) ne olsun?" with "Sakla (varsayılan)" or "Sil"; choosing "Sil" shows the "Geri alınamaz" warning ("Verileri sil seçilirse yerel bulgular, raporlar ve olay kayıtları kaldırmada kalıcı olarak silinir. Bu işlem geri alınamaz."). [Kaldır] does not uninstall the app (there is no `app.uninstall` command): it shows the guidance text telling you to uninstall through the OS (Settings > Apps > Duyarga or `uninstall.exe` in the install folder) and, for the chosen option, whether to tick the uninstaller's "Uygulama verilerini sil" box; [Vazgeç] returns to the choice with "Sakla" selected. Nothing is deleted and the app is not closed.
- **Actual uninstall.** On Windows the NSIS uninstaller's own page offers "Uygulama verilerini sil" (unchecked by default; silent uninstall and `/UPDATE` never delete data); its hooks stop `duyarga.exe` and remove the D service through the system `sc.exe` (`query`/`stop`/`delete duyarga-d-service`, with one elevation prompt for `sc delete` only when needed and interactive); the uninstaller does not re-run the user-directory service binary elevated. On macOS the uninstall script keeps data by default; on Linux data is removed only with `DUYARGA_PURGE_DATA=1`. Credential-store entries (AI keys, GitHub tokens) are not removed by uninstalling. See [Where data lives](#where-data-lives).

## Settings

"Güvenlik" → "Ayarlar" (settings) has tabs; the heading order is "Ayarlar" (h1) → tabs → screen title (h2).

### Gizlilik

The screen heading is "Gizlilik" (`h2` after the tabs; page `h1` is "Ayarlar") and it contains these cards in order:

- **"Onay kaydı"** — "Kabul eden: yerel kullanıcı • date/time" and "Bilgilendirme metni: privacy.v1 (sürüm 1.0)".
- **"Telemetri"** — "Kullanım verisi/telemetri: Kapalı (varsayılan)" and "Telemetri varsayılan olarak kapalıdır ve açık onayınız olmadan açılmaz." No usage data is sent in this version.
- **"Uygulama güncellemeleri"** — "Sürüm 0.1.0 • kanal: kararlı", the status line, [Güncellemeyi denetle] and the shared update banner; see [Application updates](#application-updates).
- **"Kaldırma"** — the E-11 uninstall data choice ("Sakla (varsayılan)" / "Sil", [Kaldır] / [Vazgeç]); see [Application updates](#application-updates).
- **"Verileriniz cihazınızda kalır"** — the full privacy notice text. The screen makes no automatic request (the update check runs only on [Güncellemeyi denetle]).

### Bilgi tabanı

See [Knowledge-base and rule-pack updates](#knowledge-base-and-rule-pack-updates). Setting `auto_update_kb` (default on); `auto_update_rules` (default on) is available through the settings API.

### AI

See [AI connection and AI-assisted fixes](#ai-connection-and-ai-assisted-fixes). "Sistemde bulunanlar" lists CLI agents and local endpoints with "Yeniden tara" and "Bağlan".

### Genel ve veriler

The tab is visibly disabled and marked "yakında" in this build (the only Settings placeholder); retention and system-notification settings below can already be read and changed through `settings.get` / `settings.set` / `settings.setMany`.

### Settings keys (IPC)

| Key | Default | Range / values |
| --- | --- | --- |
| `auto_update_kb` | `true` | boolean |
| `auto_update_rules` | `true` | boolean |
| `system_notifications_enabled` | `false` | boolean |
| `telemetry_enabled` | `false` | boolean (no sender exists; kept off) |
| `active_test_default_budget` | `200` | integer |
| `active_test_default_rate` | `5` | integer |
| `active_test_max_budget` | `1000` | integer |
| `active_test_max_rate` | `20` | integer |
| `d_retention_days` | `30` | 1..=3650 |
| `d_retention_max_events` | `1000000` | 1..=100,000,000 |
| `update_channel` | `"stable"` | `stable` \| `beta` |
| `auto_select_enabled` | `false` | boolean |

Unknown keys return `SETTING_UNKNOWN`; `internal.*` keys are never returned or settable.

## Where data lives

The app-data directory is chosen by the OS/Tauri:

| OS | Data directory | Install location |
| --- | --- | --- |
| Windows | `%APPDATA%\app.duyarga.desktop` | `%LOCALAPPDATA%\Duyarga` (per-user NSIS) |
| macOS | `~/Library/Application Support/app.duyarga.desktop` | `/Applications/Duyarga.app` |
| Linux | `~/.local/share/app.duyarga.desktop` | `/usr/bin/duyarga` (+ helpers) |

Contents inside the data directory:

| Path | Content |
| --- | --- |
| `duyarga.db` (+ `-wal` / `-shm`) | workspaces, sessions, scans, findings, decisions, AI calls, fixes, approvals, snapshots metadata, reports metadata, authorizations, active test runs, test runs/results, generated tests, package inventories/updates, Git actions/PR/CI/auto-plan, D state/periods/events/extension installations, app update state, KB snapshots/rule packs/update runs, consents, settings |
| `kb/snapshots/<version>/kb.db` | materialized knowledge-base snapshot (read-only); `kb/active.json` points to the active one |
| `snapshots/<snapshot_id>/…` | pre-change file copies for byte-exact revert (raw copies, by design) |
| `runs/<run_id>/…` | test runner temporary files, TRX, logs and `shots/*.png` |
| `backups/duyarga-pre-<from>-<time>.db` | pre-migration backups (two newest kept) |
| `d_ipc_token` | 64-hex local IPC token shared by the D service, the core and `duyarga-nm-host`; rotated on every app open and every service start, written atomically (`create_new`, `O_NOFOLLOW`, `0600` on Unix, symlinks rejected) |
| `extension-spool.ndjson` | browser submissions queued while the core was closed (≤ 10,000 lines, ≤ 8 KiB per line); ingested on the next app start; deleted by [Tümünü sil] (`d.events.deleteAll`) |
| `extension-config.json` | last `config` per browser for offline extension handshake (two booleans only); deleted by [Tümünü sil] |
| `nm-manifests/{chrome,edge,firefox}/com.duyarga.bridge.json` | native-messaging host manifests (Windows also registers HKCU default values pointing to them) |

On Windows the installed app lives in `%LOCALAPPDATA%\Duyarga`; when D is enabled the service runs from a separate protected copy at `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (Administrators/SYSTEM/TrustedInstaller only, ACL verified at install). On Unix the app sets the data directory to `0700` and `duyarga.db` to `0600` (WAL/SHM files are protected by the directory). On macOS/Linux the local IPC sockets are `d_ipc.sock` and `app_ipc.sock` inside the data directory (0600). On macOS the Network Extension socket is under `~/Library/Group Containers/group.app.duyarga.desktop/duyarga-ne.sock` (0600, at most 4 clients, 256 KiB line cap, 5 s read timeout). On Linux D's systemd unit targets a root data directory passed at install time.

Credential store entries (Windows Credential Manager / Keychain / Secret Service) hold AI keys (service `app.duyarga.desktop`, account `ai:<provider>`) and GitHub tokens (`duyarga.github.token` / `duyarga.github.refresh`); uninstalling does not delete them.

Resetting: close Duyarga and delete the data directory to start fresh (consents, decisions, approvals and history are lost). The Windows uninstaller only deletes data when "Uygulama verilerini sil" is checked; on Linux `apt purge` deletes data only with `DUYARGA_PURGE_DATA=1`; on macOS `--delete-data` is required.

## Troubleshooting

| Code / message | What it means and what to do |
| --- | --- |
| `CONSENT_REQUIRED` | The privacy consent is missing (or was revoked). Accept the privacy statement on first run. All workspace, scan, finding, AI, report, approval, test, package, Git, D and app-update commands require it. |
| `INVALID_PARAMS` | A parameter is missing, malformed, unknown or out of range; see `details.field`. |
| `UNKNOWN_METHOD` | This build has no such command (105 exist; see [docs/ipc-contract.md](ipc-contract.md)). |
| `OFFLINE` | The action needs network access and connectivity is unavailable. |
| `KB_NETWORK`, `KB_HTTP_STATUS`, `KB_BAD_FORMAT` | Knowledge-base update failed (network, HTTP status, invalid data). The previous snapshot stays active; retry later or keep the bundled seed. |
| `RULE_PACK_NETWORK`, `RULE_PACK_BAD_SIGNATURE` | Rule channel failed; in this build the channel URL is a placeholder, so network attempts fail. |
| `GITHUB_APP_NOT_CONFIGURED` | Device flow needs `DUYARGA_GITHUB_CLIENT_ID`; use a Personal Access Token instead. |
| `GITHUB_NOT_CONNECTED`, `GITHUB_AUTH_FAILED` | Connect GitHub or re-connect (token expired/revoked). |
| `GITHUB_PROTECTED_BRANCH` | The target is the default or a protected branch. Create a new branch instead. |
| `GITHUB_PR_EXISTS` | A pull request for this branch already exists (the message includes its number). |
| `NOT_A_GIT_REPO` | The workspace is not a Git repository (or the repository has no remote for remote actions). |
| `GIT_NOTHING_TO_COMMIT`, `GIT_COMMIT_FAILED`, `GIT_PUSH_FAILED` | Nothing selected to commit; commit or push failed (output summary shown). |
| `UNSUPPORTED_KERNEL` | D cannot capture on this machine: Windows build too old / ETW unavailable, Linux kernel < 5.8 or no BTF, or not macOS. |
| `D_PERMISSION_REQUIRED` | D needs a permission: approve the macOS Network Extension, or provide pkexec/sudo on Linux, or fix elevation availability. |
| `D_ELEVATION_DENIED` | The elevation prompt for service installation was cancelled or refused. Nothing was installed. |
| `D_INSTALL_FAILED`, `D_SERVICE_UNAVAILABLE` | Service installation/start failed or the service is unreachable. Check the install step and error details; retry. On Windows the install also fails closed when the protected `%ProgramFiles%\Duyarga` copy cannot be created or fails the admin-only ACL check (for example a Group Policy that makes Program Files user-writable). |
| `D_NOT_ACTIVATED`, `D_ALREADY_ENABLED`, `D_STOP_NOT_PENDING` | D is not enabled; D is already enabled; there is no pending stop decision to resolve. |
| `D_EXTENSION_NOT_AVAILABLE` | No extension installation entry exists for that browser. |
| `AI_KEY_MISSING` | No AI connection is available for an AI action (key removed, CLI missing or local endpoint down). Connect in Settings → AI. |
| `AI_CLI_NOT_FOUND`, `AI_CLI_FAILED`, `AI_LOCAL_UNAVAILABLE`, `AI_MODEL_NOT_FOUND` | Local AI discovery/connection problem; re-run "Yeniden tara" or pick a listed model. |
| `FIX_GUARD_BLOCKED` | The proposed change would delete a file, disable/skip tests or weaken a check. It cannot be approved; request another proposal. |
| `APPROVAL_CONTEXT_CHANGED` | Something changed after preparation (file, branch, HEAD, inventory). The approval is invalidated; prepare again. |
| `APPROVAL_CONFIRMATION_REQUIRED` | A required confirmation is missing (major package update, test-expectation change). Tick the checkbox on the dialog. |
| `TARGET_FILE_CHANGED` | A generated test target changed before approval. Reject and request a new proposal. |
| `FIX_FILE_TOO_LARGE`, `FIX_UNSUPPORTED_FILE`, `FIX_NO_FILE_LOCATION` | Own-proposal editor limits: file > 256 KiB, unsupported file type, or the finding has no editable file. |
| `FIX_REVERT_CONFLICT` | "Geri al" refused because the file was modified after the fix. Revert manually. |
| `UPDATE_REVERT_CONFLICT`, `UPDATE_INVALID_STATE`, `UPDATE_FIX_NOT_APPLICABLE` | Update cannot be reverted (files edited since), the update is in an unexpected state, or post-update AI fix only applies to unverified updates. |
| `REPORT_TARGET_EXISTS`, `REPORT_TARGET_INVALID`, `REPORT_WRITE_FAILED`, `REPORT_FORMAT_UNSUPPORTED` | Choose a new path or confirm overwrite; invalid path; write failed; PDF is not supported. |
| `DOTNET_SDK_NOT_FOUND`, `NODE_NOT_FOUND`, `NPM_DEPS_MISSING`, `RUNNER_MISSING` | B test prerequisites missing: install .NET SDK / Node 22 / project `node_modules`; runner sidecar file not found where expected. |
| `KARMA_UNSUPPORTED`, `UNSUPPORTED_RUNNER`, `TEST_FRAMEWORK_UNSUPPORTED` | The framework/runner is not supported (Karma, non-Vitest Angular builders, unknown project). |
| `PLAYWRIGHT_UNAVAILABLE`, `TEST_SCREENSHOT_NOT_FOUND`, `TEST_SCREENSHOT_TOO_LARGE` | Playwright not installed (good for file writes, fails at run); screenshot missing or above 5 MiB. |
| `TEST_RUN_ALREADY_RUNNING`, `TEST_RUN_NOT_FOUND` | A test run is already active (one at a time); unknown run id. |
| `AUTO_SELECT_DISABLED`, `AUTO_PLAN_NOT_FOUND`, `AUTO_PLAN_INVALID_STATE` | Enable "Otomatik seçim" first; unknown plan; the plan is not in a state for that action (for example retry outside a stopped plan). |
| `AUTHORIZATION_REQUIRED`, `AUTHORIZATION_SCOPE_MISMATCH`, `ACTIVE_OUT_OF_SCOPE` | Active tests need a current authorization for the same scope; a target fell outside scope (run stopped, no request sent). |
| `ACTIVE_BUDGET_EXHAUSTED`, `ACTIVE_STOPPED` | Request budget used up; the run was stopped. |
| `ACTIVE_NETWORK`, `ACTIVE_RUN_NOT_FOUND` | Network error during an active run; unknown run id. |
| `APP_UPDATE_NETWORK`, `APP_UPDATE_SIGNATURE`, `APP_UPDATE_NOT_AVAILABLE`, `APP_UPDATE_FAILED` | Update check/download/install failed or no update is available; a rejected signature keeps the current version running and leaves D enabled. `APP_UPDATE_NOT_AVAILABLE` from [Güncellemeyi denetle] with the placeholder `APP_UPDATE_PUBKEY` means no update channel is configured yet (fail-closed, no network request). |
| `DB_ERROR`, `DB_WRITE_FAILED`, `SCHEMA_MIGRATION_FAILED`, `SCHEMA_TOO_NEW` | Database problem; a migration failure or a database from a newer build should not be ignored — keep the backup under `backups/` and report it. |

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+X` (Windows/Linux) / `Cmd+Shift+X` (macOS) | Stop all running work in one action (`runtime.stopAll`): cancel running scans, active test runs, test runs and stop an enabled D service. No confirmation; also works while a dialog is open. |
| `Esc` | Close the top-most dialog or drawer (focus returns to where it came from). |

## Current limitations

- **Platforms.** Only Windows 11 x64 is built and verified. macOS and Linux packaging, the macOS Network Extension and Linux eBPF have not been run; the Linux eBPF object is not built; Node 22 is not bundled.
- **Rules and knowledge.** 11 code rules (6 .NET, 5 Angular) and 8 secret rules; the seed knowledge base has 2 advisories, 1 EPSS score and no KEV data; the rule channel is a placeholder with a development key; CVSS v4 is not computed; the KB snapshot is not signed.
- **D and updates — limits and open items.** The D screens are wired, but the real platform paths are unverified on this machine: ETW capture, the elevated Windows service install (UAC, Program Files copy/ACL, `sc create`/`sc start`, SYSTEM pipe identity), macOS NE and Linux eBPF. The D pipe SDDL still includes Authenticated Users (`AU`); the token rotation, server-image check, `FILE_FLAG_FIRST_PIPE_INSTANCE` and connection limits are the compensating controls. Updates: `AppUpdateCheckResult` has no `notes` field (no release-notes link); `APP_UPDATE_PUBKEY` is a placeholder and no `latest.json` is published, so the real check/install path is unverified; the Panel's automatic check runs only after the first scan; no progress percentage and no cancel during download/install; `duyarga-d-service uninstall` has no `--keep-data` flag (keep-by-default lives in the packaging scripts); E-11 does not uninstall itself; the `dist-release` installer is stale relative to the current tree. The consent statement text/version binding (S-04/S3-12) and CSP hardening (S-07/S3-14) remain open security items; `release.yml` actions are pinned to full commit SHAs (2026-12-30).
- **Reports.** HTML and Markdown only (PDF unsupported). Family groups exist for findings/decisions and active tests; package, Git and D sections are flat. Group anchors are unique per section (`grup-<section>-<key>`).
- **AI.** No AI provider, OS keyring or CLI agent was exercised against a live service in automated tests; context approval sends only masked content, and AI never decides approvals. AI fix is available for .NET tests only (not Angular).
- **Active testing.** Non-destructive checks only (GET/HEAD/OPTIONS, no payloads); default budget 200 requests; an in-flight request can take up to 10 s to finish after stop; a repeated run in the same session may duplicate findings; there is no cross-run lock; AI explanation/fix is unavailable for active findings.
- **Packages.** No cancel during an update; no concurrent update lock; snapshots are not pruned; npm transitive lock entries cannot be edited directly; `Directory.Build.props` / `PackageVersionOverride` / `packages.config` are out of scope.
- **Git.** `github.com` remotes only; one-way actions (no force, delete, tags, merge, rebase); token refresh not implemented; CI polling runs in the UI; auto-select makes deterministic plans only.
- **Tests.** Results are stored at the end of a run (no partial streaming); Angular filter is applied to results rather than passed to `ng`; screenshot is shown in the detail view only (no zoom modal); the sidecar needs Node on `PATH`.
- **Extension.** `form_submit` only; no iframes; no icon files in v1; not yet loaded in a real browser in testing; store packaging (zip/XPI, AMO, CWS) not done.
- **UI language.** Turkish only.
