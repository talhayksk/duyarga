/**
 * Module C — Git/CI domain copy, labels and pure helpers (#21/#22/#23).
 *
 * UX F7, G10 state table and §8.5 fixed copy live here so screens and tests
 * share one source. No I/O, no React; the wire types come from the generated
 * contract (`src/generated`, BE-owned).
 */
import type {
  AutoPlan,
  AutoPlanStep,
  AutoPlanStepKind,
  AutoPlanStepState,
  CiStatus,
  CiSummary,
  GitChange,
  GitChangeStatus,
  GitRemote,
} from '../ipc/contract';
import { formatDate, formatDateTime } from './format';

/* ------------------------------------------------------------------ */
/* E-35 changes screen                                                 */
/* ------------------------------------------------------------------ */

export const GIT_SCREEN_TITLE = 'Git/CI';
export const GIT_TAB_CHANGES = 'Değişiklikler';
export const GIT_TAB_PRS = 'PR ve CI';
export const GIT_TABS_LABEL = 'Git/CI sekmeleri';

export const GIT_LOADING = 'Git durumu okunuyor…';
export const GIT_REFRESH = 'Yenile';
export const GIT_RETRY = 'Yeniden dene';

export const GIT_NOT_A_REPO = 'Bu klasör bir git deposu değil.';
export const GIT_NOT_A_REPO_DETAIL =
  'Git/CI ekranı için çalışma klasörünün bir git deposu olması gerekir; commit, push ve PR kullanılamaz.';

/** Fixed v1.0 scope line for non-GitHub remotes (GitLab/Bitbucket/Azure DevOps out of scope). */
export const GIT_ONLY_GITHUB =
  'v1.0 yalnız GitHub destekler (GitLab/Bitbucket/Azure DevOps kapsam dışı).';

/** "Uzak depo GitHub değil: gitlab.com/owner/repo. v1.0 yalnız GitHub destekler; commit, push ve PR kullanılamaz." */
export function gitOtherRemoteMessage(remote: GitRemote): string {
  return `Uzak depo GitHub değil: ${gitRemoteDisplay(remote)}. v1.0 yalnız GitHub destekler; commit, push ve PR kullanılamaz.`;
}

export const GIT_NO_REMOTE =
  'Uzak depo tanımlı değil; commit, push ve PR için GitHub uzak deposu gerekir.';

export const GIT_NOT_CONNECTED =
  'GitHub bağlı değil. Commit ve push için GitHub bağlantısı gerekir.';
export const GIT_NOT_CONNECTED_NOTE = 'GitHub bağlantısı olmadan commit/push yapılamaz.';
export const GIT_CONNECT = 'GitHub bağla';
export const GIT_SIGN_OUT = 'Bağlantıyı kes';

/** "Bağlı: elif-kaya" */
export function gitConnectedLine(login: string | null | undefined): string {
  return `Bağlı: ${login && login.trim() !== '' ? login : 'GitHub hesabı'}`;
}

export const GIT_OFFLINE_NOTE =
  'Çevrimdışısınız; commit, push ve PR için internet bağlantısı gerekir. Çalışma alanınız değişmedi.';

/** Active workspace with a GitHub remote; shown in the connection card. */
export function gitGithubRepoLabel(remote: GitRemote): string {
  if (remote.owner && remote.repo) return `${remote.owner}/${remote.repo}`;
  return gitRemoteDisplay(remote);
}

/** Short remote label: `github.com/owner/repo` (or sanitized URL without scheme/.git). */
export function gitRemoteDisplay(remote: GitRemote): string {
  const host = remote.host ?? (remote.kind === 'github' ? 'github.com' : null);
  if (host && remote.owner && remote.repo) return `${host}/${remote.owner}/${remote.repo}`;
  if (remote.url_sanitized && remote.url_sanitized.trim() !== '') {
    return remote.url_sanitized.replace(/^https?:\/\//, '').replace(/\.git$/, '');
  }
  if (host) return host;
  if (remote.name) return remote.name;
  return '—';
}

/** "origin (github.com/owner/repo)" */
export function gitRemoteSelector(remote: GitRemote): string {
  const name = remote.name ?? 'origin';
  const display = gitRemoteDisplay(remote);
  return display === '—' ? name : `${name} (${display})`;
}

export function gitShortSha(sha: string | null | undefined): string {
  if (!sha) return '—';
  return sha.length > 7 ? sha.slice(0, 7) : sha;
}

/** GitHub commit URL for a repository and commit sha (used for links in the report/dialog). */
export function gitCommitUrl(remote: GitRemote, sha: string | null | undefined): string | null {
  if (!sha) return null;
  if (remote.kind === 'github' && remote.owner && remote.repo) {
    return `https://${remote.host ?? 'github.com'}/${remote.owner}/${remote.repo}/commit/${sha}`;
  }
  return null;
}

/* ------------------------------------------------------------------ */
/* B-29 changed file rows                                              */
/* ------------------------------------------------------------------ */

export const GIT_FILE_STATUS_LABELS: Record<GitChangeStatus, string> = {
  modified: 'değişti',
  added: 'yeni',
  deleted: 'silindi',
  renamed: 'yeniden adlandırıldı',
  untracked: 'yeni',
};

export function gitFileStatusLabel(status: GitChangeStatus): string {
  return GIT_FILE_STATUS_LABELS[status] ?? status;
}

/** "+N −M" (unicode minus, as in the UX copy); omitted when both counts are unknown. */
export function gitChangeCounts(change: Pick<GitChange, 'added' | 'removed'>): string | null {
  if (change.added === undefined && change.removed === undefined) return null;
  return `+${change.added ?? 0} −${change.removed ?? 0}`;
}

export function gitDiffSummaryLine(
  summary: { files_changed: number; added: number; removed: number } | null | undefined,
): string | null {
  if (!summary) return null;
  return `${summary.files_changed} dosya değişti (+${summary.added} −${summary.removed})`;
}

export const GIT_CHANGES_HEADING = 'Değişen dosyalar';
export const GIT_DIFF_SUMMARY_HEADING = 'Diff özeti';
export const GIT_BRANCH_LABEL = 'Geçerli dal';
export const GIT_PROTECTED_BRANCH_MARKER = 'korumalı dal';
export const GIT_EMPTY_CHANGES_HEADLINE = 'Değişiklik yok — commit edilecek bir şey yok.';
export const GIT_EMPTY_CHANGES_DETAIL =
  'Çalışma alanında değişiklik yok. Güvenlik düzeltmesi veya güncelleme uyguladıktan sonra değişiklikler burada listelenir.';

export const GIT_COMMIT_MESSAGE_LABEL = 'Commit mesajı';
export const GIT_COMMIT_MESSAGE_HINT =
  'İlk satır en fazla 72 karakter, toplam en fazla 2000 karakter. Ürün önerisini düzenleyebilirsiniz.';
export const GIT_COMMIT_MESSAGE_REQUIRED = 'Commit mesajı boş olamaz.';
export const GIT_COMMIT_MESSAGE_TOO_LONG =
  'Commit mesajı çok uzun: ilk satır en fazla 72, toplam en fazla 2000 karakter olabilir.';
export const GIT_GO_COMMIT = 'Commit onayına geç';
export const GIT_NEW_BRANCH = 'Yeni dal oluştur';

/** Client-side validation for the commit message (non-empty; first line ≤ 72; total ≤ 2000). */
export function validateCommitMessage(message: string): string | null {
  const trimmed = message.trim();
  if (trimmed === '') return GIT_COMMIT_MESSAGE_REQUIRED;
  const firstLine = trimmed.split(/\r?\n/)[0] ?? '';
  if (firstLine.length > 72 || trimmed.length > 2000) return GIT_COMMIT_MESSAGE_TOO_LONG;
  return null;
}

/* ------------------------------------------------------------------ */
/* Branch name validation                                              */
/* ------------------------------------------------------------------ */

export const GIT_BRANCH_NAME_LABEL = 'Dal adı';
export const GIT_BRANCH_NAME_REQUIRED = 'Dal adı boş olamaz.';
export const GIT_BRANCH_NAME_INVALID =
  'Dal adı geçersiz: yalnız harf, rakam, nokta, alt çizgi, tire ve / kullanın; ".." olamaz.';
export const GIT_BRANCH_NAME_TOO_LONG = 'Dal adı en fazla 100 karakter olabilir.';
export const GIT_NEW_BRANCH_TITLE = 'Yeni dal oluşturulsun mu?';
export const GIT_NEW_BRANCH_INTRO =
  'Yeni dal yerel olarak oluşturulur ve geçerli dal olur; uzak depoya gönderilmez. Push ve PR ayrı onay ister.';
export const GIT_NEW_BRANCH_APPROVE = 'Onayla ve dal oluştur';
export const GIT_NEW_BRANCH_BUSY = 'Dal oluşturuluyor…';
export const GIT_BRANCH_CREATED_PREFIX = 'Dal oluşturuldu:';

/** Safe branch-name rule (architecture §6.5): `^[A-Za-z0-9._/-]+$`, no `..`. */
export function validateBranchName(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed === '') return GIT_BRANCH_NAME_REQUIRED;
  if (trimmed.length > 100) return GIT_BRANCH_NAME_TOO_LONG;
  if (
    !/^[A-Za-z0-9._/-]+$/.test(trimmed) ||
    trimmed.includes('..') ||
    trimmed.includes('//') ||
    trimmed.startsWith('/') ||
    trimmed.endsWith('/') ||
    trimmed.startsWith('.') ||
    trimmed.endsWith('.') ||
    trimmed.endsWith('.lock')
  ) {
    return GIT_BRANCH_NAME_INVALID;
  }
  return null;
}

/* ------------------------------------------------------------------ */
/* E-36 commit / E-37 push / E-38 PR approval copy                     */
/* ------------------------------------------------------------------ */

export const GIT_CANCEL = 'Vazgeç';
export const GIT_CLOSE = 'Kapat';

/** Fixed "Yapılmayacaklar" line required on every git approval screen. */
export const GIT_STATEMENTS_LINE =
  'Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.';

export const GIT_COMMIT_DIALOG_TITLE = 'Bu commit oluşturulsun mu?';
export const GIT_COMMIT_DIALOG_EYEBROW = 'Commit onayı · E-36';
export const GIT_COMMIT_DIALOG_INTRO =
  'Onaylarsan yalnızca aşağıdaki dosyalar commit’lenir; onaylanmayan hiçbir git işlemi yapılmaz.';
export const GIT_COMMIT_FILES_HEADING = 'Dosyalar';
export const GIT_COMMIT_BRANCH_LABEL = 'Dal';
export const GIT_COMMIT_MESSAGE_FIELD = 'Mesaj';
export const GIT_COMMIT_REMOTE_LABEL = 'Uzak depo';
export const GIT_COMMIT_APPROVE = "Onayla ve commit'le";
export const GIT_COMMIT_BUSY = "Commit'leniyor…";
export const GIT_COMMIT_RESULT_PREFIX = 'Commit oluşturuldu:';
export const GIT_GO_PUSH = 'Push onayına geç';

/** "Commit oluşturuldu: `a3f9c21` (`duzeltme/...`)" — plain text (UI wraps code parts). */
export function gitCommitResultMessage(sha: string, branch: string): string {
  return `${GIT_COMMIT_RESULT_PREFIX} ${gitShortSha(sha)} (${branch})`;
}

export const GIT_PUSH_DIALOG_TITLE = 'Bu dal uzak depoya gönderilsin mi?';
export const GIT_PUSH_DIALOG_EYEBROW = 'Push onayı · E-37';
export const GIT_PUSH_DIALOG_INTRO =
  'Onaylarsan dal ve commit’ler uzak depoya gönderilir. Bu işlem geri alınamaz; uzak depoya yazma yapar.';
export const GIT_PUSH_BRANCH_LABEL = 'Dal';
export const GIT_PUSH_REMOTE_LABEL = 'Uzak depo';
export const GIT_PUSH_COMMIT_LABEL = 'Gönderilecek commit';
export const GIT_PUSH_APPROVE = "Onayla ve push'la";
export const GIT_PUSH_BUSY = "Push'lanıyor…";
export const GIT_PUSH_RESULT_PREFIX = 'Push tamamlandı:';
export const GIT_GO_PR = 'PR onayına geç';

/** "`main` korumalı dal; doğrudan push yapılmaz — yeni dal oluşturup PR açın." */
export function gitProtectedBranchMessage(branch: string): string {
  return `${branch} korumalı dal; doğrudan push yapılmaz — yeni dal oluşturup PR açın.`;
}

export function gitPushResultMessage(branch: string, remote: GitRemote): string {
  return `${GIT_PUSH_RESULT_PREFIX} ${branch} → ${gitRemoteSelector(remote)}`;
}

export const GIT_PR_DIALOG_TITLE = 'Bu PR açılsın mı?';
export const GIT_PR_DIALOG_EYEBROW = 'PR onayı · E-38';
export const GIT_PR_DIALOG_INTRO =
  'Onaylarsan PR GitHub’da açılır; onaylanmayan hiçbir git işlemi yapılmaz.';
export const GIT_PR_TITLE_LABEL = 'PR başlığı';
export const GIT_PR_TITLE_REQUIRED = 'PR başlığı boş olamaz.';
export const GIT_PR_BODY_LABEL = 'Açıklama';
export const GIT_PR_BODY_HINT = 'İsteğe bağlı; PR gövdesine eklenir.';
export const GIT_PR_BRANCHES_LABEL = 'Kaynak dal → hedef dal';
export const GIT_PR_REMOTE_LABEL = 'Uzak depo';
export const GIT_PR_FILES_LABEL = 'Dosyalar';
export const GIT_PR_EVIDENCE_LABEL = "PR'a eklenecek kanıt raporu";
export const GIT_PR_EVIDENCE_NOTE =
  'Rapor gövdeye metin olarak eklenir; depoya dosya eklenmez.';
export function gitPrEvidenceSummary(summary: string | null | undefined): string {
  const raw = summary && summary.trim() !== '' ? summary.trim() : 'Kanıt raporu özeti oturumdan alınır.';
  const text = /[.!?]$/.test(raw) ? raw : `${raw}.`;
  return `İçerik özeti: ${text}`;
}
export const GIT_PR_APPROVE = 'Onayla ve PR aç';
export const GIT_PR_BUSY = 'PR açılıyor…';
export const GIT_PR_EXISTS_TITLE = 'Bu dal için açık PR var';

/** "Bu dal için açık PR var: #42." */
export function gitPrExistsMessage(number: number | null): string {
  return number !== null
    ? `Bu dal için açık PR var: #${number}.`
    : 'Bu dal için zaten açık bir PR var.';
}
export const GIT_PR_OPEN_EXISTING = 'PR’ı aç';

export const GIT_APPROVAL_PREPARING = 'Onay içeriği hazırlanıyor…';
export const GIT_APPROVAL_VERIFYING = 'Onay kaydı doğrulanıyor…';
export const GIT_ALL_FILES_LABEL = 'Tüm değişiklikler';

/* ------------------------------------------------------------------ */
/* GitHub connection dialog (E-35 auth)                                */
/* ------------------------------------------------------------------ */

export const GITHUB_DIALOG_TITLE = 'GitHub bağlantısı';
export const GITHUB_DIALOG_EYEBROW = 'GitHub bağla';
export const GITHUB_DIALOG_INTRO =
  'Commit, push ve PR için GitHub bağlantısı gerekir. İki yöntemden birini seçin.';
export const GITHUB_METHOD_DEVICE = 'GitHub App (cihaz kodu)';
export const GITHUB_METHOD_PAT = 'Kişisel erişim belirteci (PAT)';

export const GITHUB_DEVICE_START = 'GitHub ile bağlan';
export const GITHUB_DEVICE_STARTING = 'Kod isteniyor…';
export const GITHUB_DEVICE_CODE_LABEL = 'Cihaz kodu';
export const GITHUB_DEVICE_CODE_HINT = 'Kodu kopyalayıp GitHub doğrulama sayfasına girin.';
export const GITHUB_DEVICE_OPEN = 'Doğrulama sayfasını aç';
export const GITHUB_DEVICE_PENDING = 'Onay bekleniyor…';
export const GITHUB_DEVICE_SLOW = 'GitHub istek aralığını artırmanızı istedi; bekleme süresi uzatıldı.';
export const GITHUB_DEVICE_EXPIRED =
  'Kodun süresi doldu. Yeni kod isteyip yeniden deneyin.';
export const GITHUB_DEVICE_DENIED = 'İzin reddedildi. Yeniden deneyebilirsiniz.';
export const GITHUB_DEVICE_ERROR = 'GitHub bağlantısı tamamlanamadı. Yeniden deneyin.';
export const GITHUB_DEVICE_APP_NOT_CONFIGURED =
  'GitHub App yapılandırılmamış; kişisel erişim belirteci (PAT) ile bağlanabilirsiniz.';
export const GITHUB_DEVICE_CANCEL = 'İptal';
export const GITHUB_DEVICE_RETRY = 'Yeni kod iste';

/** "Kalan süre: 14:32" (mm:ss). */
export function githubDeviceRemainingLabel(seconds: number): string {
  const safe = Math.max(0, Math.floor(seconds));
  const mm = String(Math.floor(safe / 60)).padStart(2, '0');
  const ss = String(safe % 60).padStart(2, '0');
  return `Kalan süre: ${mm}:${ss}`;
}

export const GITHUB_PAT_LABEL = 'Kişisel erişim belirteci (PAT)';
export const GITHUB_PAT_HINT = 'Fine-grained PAT; belirteç yazarken görünmez.';
export const GITHUB_PAT_CONNECT = 'Bağlan';
export const GITHUB_PAT_CONNECTING = 'Doğrulanıyor…';
export const GITHUB_PAT_REQUIRED = 'Belirteci girin.';
export const GITHUB_PAT_INVALID =
  'Belirteç doğrulanamadı. Geçerli bir fine-grained PAT girdiğinizden emin olun.';
export const GITHUB_PAT_PERMISSIONS =
  'Gerekli fine-grained PAT izinleri: Contents (read/write), Pull requests (read/write), Checks (read), Actions (read), Metadata (read).';
export const GITHUB_PAT_NEVER_SHOWN =
  'Belirteç hiçbir yerde gösterilmez veya kaydedilmez; yalnız işletim sisteminin kimlik bilgisi kasasına yazılır.';

export const GITHUB_SIGN_OUT_TITLE = 'GitHub bağlantısı kesilsin mi?';
export const GITHUB_SIGN_OUT_BODY =
  'Bağlantı kesilirse commit, push ve PR yapılamaz; saklanan belirteç bu cihazdan silinir.';

/* ------------------------------------------------------------------ */
/* E-39 PR result + CI watching                                        */
/* ------------------------------------------------------------------ */

export const PR_RESULT_TITLE_PREFIX = 'PR';
export const PR_LIST_HEADING = 'Pull request’ler';
export const PR_LIST_EMPTY = 'Henüz PR açılmadı.';
export const PR_LIST_EMPTY_DETAIL =
  'Bir dalı push’ladıktan sonra PR onayıyla GitHub’da pull request açabilirsiniz.';
export const PR_NOT_FOUND = 'PR kaydı bulunamadı.';
export const PR_BACK_TO_GIT = 'Git/CI’ya dön';
export const PR_OPEN_GITHUB = "GitHub'da aç";
export const PR_OPEN_RECORD = 'PR’ı aç';
export const PR_LOADING = 'PR yükleniyor…';
export const PR_REFRESH_CI = 'Durumu yenile';
export const PR_REFRESHING_CI = 'Durum yenileniyor…';
export const PR_NEW_PR = 'Yeni PR';
export const PR_FAILED_STEP_BUTTON = 'Başarısız adım özeti';
export const PR_CHECKS_HEADING = 'CI adımları';
export const PR_LAST_CHECKED_PREFIX = 'Son güncelleme:';

export const CI_STATUS_LABELS: Record<CiStatus, string> = {
  pending: 'Çalışıyor',
  passed: 'Geçti',
  failed: 'Kaldı',
  unknown: 'Bilinmiyor',
};

export function ciStatusLabel(status: CiStatus | string): string {
  return CI_STATUS_LABELS[status as CiStatus] ?? status;
}

export function isCiTerminal(status: CiStatus | string): boolean {
  return status === 'passed' || status === 'failed';
}

/** Polite live-region wording when the CI status changes (UX G10). */
export function ciStatusAnnouncement(status: CiStatus): string {
  if (status === 'passed') return 'CI geçti';
  if (status === 'failed') return 'CI kaldı';
  if (status === 'pending') return 'CI çalışıyor';
  return 'CI durumu bilinmiyor';
}

/** "Başarısız adım: Testleri çalıştır (.NET) — 1 test kaldı" */
export function ciFailedStepLine(summary: CiSummary | null | undefined): string | null {
  if (!summary || summary.overall !== 'failed' || !summary.failed_step_name) return null;
  const detail = summary.failed_step_summary?.trim();
  return detail
    ? `Başarısız adım: ${summary.failed_step_name} — ${detail}`
    : `Başarısız adım: ${summary.failed_step_name}`;
}

/** "CI durumu alınamadı: <neden>; son bilinen durum korunuyor." */
export function ciUnknownErrorLine(error: string | null | undefined): string {
  const raw = error && error.trim() !== '' ? error.trim() : 'bilinmeyen hata';
  const reason = raw.replace(/[.]+$/, '');
  return `CI durumu alınamadı: ${reason}; son bilinen durum korunuyor.`;
}

/* CI polling schedule (architecture §6.5): 15 s while visible; 30 s after 2 min; 60 s after 5 min. */
export const CI_POLL_INITIAL_MS = 15_000;
export const CI_POLL_MID_MS = 30_000;
export const CI_POLL_LATE_MS = 60_000;
export const CI_POLL_MID_AFTER_MS = 2 * 60_000;
export const CI_POLL_LATE_AFTER_MS = 5 * 60_000;

export function ciPollIntervalMs(elapsedMs: number): number {
  if (elapsedMs >= CI_POLL_LATE_AFTER_MS) return CI_POLL_LATE_MS;
  if (elapsedMs >= CI_POLL_MID_AFTER_MS) return CI_POLL_MID_MS;
  return CI_POLL_INITIAL_MS;
}

export function ciCheckConclusionLabel(conclusion: string | null | undefined): string {
  if (!conclusion) return 'sürüyor';
  if (conclusion === 'success') return 'başarılı';
  if (conclusion === 'skipped' || conclusion === 'neutral') return 'atlandı sayılmaz, başarılı sayılır';
  if (conclusion === 'failure') return 'başarısız';
  return conclusion;
}

export const PR_STATE_EYEBROW = 'PR sonucu ve CI';

/* ------------------------------------------------------------------ */
/* E-40 "Otomatik seçim" plan                                          */
/* ------------------------------------------------------------------ */

export const AUTO_SELECT_LABEL = 'Otomatik seçim';
export const AUTO_SELECT_SWITCH_DESCRIPTION =
  'Yalnızca sonraki adım planını hazırlar; onaysız hiçbir adım çalışmaz. Zamanlanmış veya tetikleyicili otomatik çalıştırma yoktur.';
export const AUTO_PLAN_DISCLAIMER =
  'Bu mod yalnızca sonraki adım planını hazırlar; onayın olmadan hiçbir adım çalışmaz. Zamanlanmış veya tetikleyicili otomatik çalıştırma yoktur.';
export const AUTO_PLAN_HEADING = 'Sonraki adım planı — öneri';
export const AUTO_PLAN_INTRO =
  'Adımları düzenleyebilir, tek tek onaylayabilir veya tümünü reddedebilirsiniz.';
export const AUTO_PLAN_GENERATE = 'Planı hazırla';
export const AUTO_PLAN_REGENERATE = 'Planı yeniden hazırla';
export const AUTO_PLAN_GENERATING = 'Plan hazırlanıyor…';
export const AUTO_PLAN_LOADING = 'Plan yükleniyor…';
export const AUTO_PLAN_REJECT_ALL = 'Tümünü reddet';
export const AUTO_PLAN_CLOSE = 'Planı kapat';
export const AUTO_PLAN_RETRY = 'Yeniden dene';
export const AUTO_PLAN_EDIT = 'Düzenle';
export const AUTO_PLAN_APPROVE = 'Onayla';
export const AUTO_PLAN_REJECT = 'Reddet';
export const AUTO_PLAN_NO_CHANGES = 'Hazırlanacak değişiklik yok.';
export const AUTO_PLAN_REJECTED_STATUS = 'Plan reddedildi; hiçbir adım çalıştırılmadı.';
export const AUTO_PLAN_STEP_REJECTED_STATUS =
  'Adım reddedildi; sonraki adımlar durduruldu. Plan kapatıldı.';
export const AUTO_PLAN_REJECTED_HINT =
  'Yeniden hazırlamak isterseniz "Planı hazırla" düğmesine basın.';
export const AUTO_PLAN_CLOSED_STATUS = 'Plan kapatıldı.';
export const AUTO_PLAN_COMPLETED_STATUS = 'Plan tamamlandı.';
export const AUTO_PLAN_REJECT_TITLE = 'Plan reddedilsin mi?';
export const AUTO_PLAN_REJECT_BODY =
  'Hiçbir adım çalıştırılmaz. Reddedilen plan siz yeniden hazırlamak istemedikçe görünmez.';
export const AUTO_PLAN_CONFIRM_APPROVE = 'Onayla ve çalıştır';
export const AUTO_PLAN_APPROVE_TITLE = 'Adım onayı';
export const AUTO_PLAN_APPROVAL_PREPARING = 'Onay içeriği hazırlanıyor…';
export const AUTO_PLAN_EDIT_TITLE = 'Adımı düzenle';
export const AUTO_PLAN_EDIT_SAVE = 'Kaydet';
export const AUTO_PLAN_EDIT_SAVING = 'Kaydediliyor…';
export const AUTO_PLAN_EDIT_FILES_LABEL = 'Commit edilecek dosyalar';
export const AUTO_PLAN_EDIT_FILES_REQUIRED = 'En az bir dosya seçin.';
export const AUTO_PLAN_EDIT_MESSAGE_LABEL = 'Commit mesajı';
export const AUTO_PLAN_EDIT_BRANCH_LABEL = 'Dal adı';
export const AUTO_PLAN_EDIT_REMOTE_LABEL = 'Uzak depo';
export const AUTO_PLAN_EDIT_REMOTE_REQUIRED = 'Uzak depo adı boş olamaz.';
export const AUTO_PLAN_EDIT_TITLE_LABEL = 'PR başlığı';
export const AUTO_PLAN_EDIT_BODY_LABEL = 'PR açıklaması';
export const AUTO_PLAN_EDIT_EVIDENCE_LABEL = "PR'a eklenecek kanıt raporu";
export const AUTO_PLAN_SKIPPED_REASON_PREFIX = 'Neden:';

export const AUTO_PLAN_STEP_KIND_LABELS: Record<AutoPlanStepKind, string> = {
  branch_create: 'Dal oluştur',
  commit: 'Commit',
  push: 'Push',
  pr_create: 'PR',
  ci_watch: 'CI durumunu izle',
};

export const AUTO_PLAN_STEP_STATE_LABELS: Record<AutoPlanStepState, string> = {
  awaiting_approval: 'Onay bekliyor',
  approved: 'Onaylandı',
  running: 'Çalışıyor',
  succeeded: 'Tamamlandı',
  failed: 'Başarısız',
  stopped: 'Durduruldu',
  rejected: 'Reddedildi',
  skipped: 'Atlandı',
};

/** Order of the five fixed steps (B-18 stepper). */
export const AUTO_PLAN_STEP_ORDER: readonly AutoPlanStepKind[] = [
  'branch_create',
  'commit',
  'push',
  'pr_create',
  'ci_watch',
];

export function autoPlanStepKindLabel(kind: AutoPlanStepKind): string {
  return AUTO_PLAN_STEP_KIND_LABELS[kind] ?? kind;
}

/** ci_watch needs no approval: it waits for the PR, then auto-starts. */
export function autoPlanStepStateLabel(step: Pick<AutoPlanStep, 'kind' | 'state'>): string {
  if (step.kind === 'ci_watch' && step.state === 'awaiting_approval') return 'PR bekliyor';
  return AUTO_PLAN_STEP_STATE_LABELS[step.state] ?? step.state;
}

/** Screen-reader label: "Adım 2/5: Commit - onay bekliyor". */
export function autoPlanStepAccessibleLabel(step: AutoPlanStep, total = 5): string {
  return `Adım ${step.ord}/${total}: ${autoPlanStepKindLabel(step.kind)} - ${autoPlanStepStateLabel(step).toLocaleLowerCase('tr-TR')}`;
}

/** "2. Commit adımını onayla" (UX G10 step button naming). */
export function autoPlanStepActionLabel(step: AutoPlanStep, action: string): string {
  return `${step.ord}. ${autoPlanStepKindLabel(step.kind)} adımını ${action}`;
}

export interface AutoPlanParamLine {
  label: string;
  value: string;
}

/** Human summary of a step's editable params, one label/value pair per line. */
export function autoPlanStepParamLines(step: AutoPlanStep): AutoPlanParamLine[] {
  const p = step.params;
  const lines: AutoPlanParamLine[] = [];
  if (step.kind === 'branch_create') {
    if (p.branch) lines.push({ label: 'Yeni dal', value: p.branch });
  } else if (step.kind === 'commit') {
    if (p.branch) lines.push({ label: 'Dal', value: p.branch });
    if (p.files && p.files.length > 0) {
      lines.push({ label: `Dosyalar (${p.files.length})`, value: p.files.join(', ') });
    }
    if (p.message) lines.push({ label: 'Mesaj', value: p.message });
  } else if (step.kind === 'push') {
    if (p.branch) lines.push({ label: 'Dal', value: p.branch });
    if (p.remote) lines.push({ label: 'Uzak depo', value: p.remote });
  } else if (step.kind === 'pr_create') {
    if (p.title) lines.push({ label: 'Başlık', value: p.title });
    if (p.branch) lines.push({ label: 'Kaynak dal', value: p.branch });
    if (p.base) lines.push({ label: 'Hedef dal', value: p.base });
    lines.push({
      label: 'Kanıt raporu',
      value: p.include_evidence === false ? 'eklenmeyecek' : 'eklenecek',
    });
    if (p.body) lines.push({ label: 'Açıklama', value: p.body });
  } else if (step.kind === 'ci_watch') {
    lines.push({ label: 'İzleme', value: p.pr_id ? 'PR açıldı; CI durumu izleniyor' : 'PR oluşturulunca CI durumu izlenir' });
  }
  if (step.state === 'skipped' && p.reason) {
    lines.push({ label: AUTO_PLAN_SKIPPED_REASON_PREFIX.replace(/:$/, ''), value: autoPlanSkipReasonLabel(p.reason) });
  }
  return lines;
}

/** Maps BE machine skip reasons (`AutoPlanStepParams.reason`) to Turkish copy. */
export function autoPlanSkipReasonLabel(reason: string): string {
  const labels: Record<string, string> = {
    already_on_feature_branch: 'Zaten özellik dalındasınız.',
    working_tree_clean: 'Çalışma ağacı temiz — yapılacak değişiklik yok.',
  };
  return labels[reason] ?? reason;
}

/** True while an earlier non-skipped step of the plan has not succeeded yet. */
export function autoPlanStepBlockedByEarlier(plan: Pick<AutoPlan, 'steps'>, step: AutoPlanStep): boolean {
  return plan.steps.some(
    (item) => item.ord < step.ord && item.state !== 'succeeded' && item.state !== 'skipped',
  );
}

/** "2. adım başarısız oldu; sonraki adımlar durduruldu." */
export function autoPlanFailedLine(step: Pick<AutoPlanStep, 'ord'>): string {
  return `${step.ord}. adım başarısız oldu; sonraki adımlar durduruldu.`;
}

export function autoPlanStepIsEditable(step: Pick<AutoPlanStep, 'kind' | 'state'>): boolean {
  return step.state === 'awaiting_approval' && step.kind !== 'ci_watch';
}

export function autoPlanStepNeedsApproval(step: Pick<AutoPlanStep, 'kind' | 'state'>): boolean {
  return step.kind !== 'ci_watch' && step.state === 'awaiting_approval';
}

/**
 * Plans that stay hidden: fully rejected plans and plans closed by the user.
 * A plan closed because a single step was rejected (`close_reason =
 * "step_rejected"`, BE behaviour) stays visible so the rejected step and the
 * stopped later steps remain on screen.
 */
export function autoPlanIsHidden(plan: Pick<AutoPlan, 'state' | 'close_reason'>): boolean {
  if (plan.state === 'rejected') return true;
  return plan.state === 'closed' && plan.close_reason !== 'step_rejected';
}

/** A single step was rejected: BE closes the plan with `close_reason = step_rejected`. */
export function autoPlanStepRejectedClosed(plan: Pick<AutoPlan, 'state' | 'close_reason'>): boolean {
  return plan.state === 'closed' && plan.close_reason === 'step_rejected';
}

export function autoPlanIsCompleted(plan: Pick<AutoPlan, 'state'>): boolean {
  return plan.state === 'completed';
}

/** True when the plan has any step waiting for the user's approval. */
export function autoPlanHasPendingSteps(plan: Pick<AutoPlan, 'steps'>): boolean {
  return plan.steps.some((step) => step.state === 'awaiting_approval');
}

export function autoPlanHasFailedStep(plan: Pick<AutoPlan, 'steps'>): boolean {
  return plan.steps.some((step) => step.state === 'failed');
}

/** BE allows close / rejectAll only while the plan is proposed, in progress or stopped on failure. */
export function autoPlanIsActiveState(plan: Pick<AutoPlan, 'state'>): boolean {
  return plan.state === 'proposed' || plan.state === 'in_progress' || plan.state === 'stopped_failed';
}

export function autoPlanCanClose(plan: Pick<AutoPlan, 'state'>): boolean {
  return autoPlanIsActiveState(plan);
}

export function autoPlanCanRejectAll(plan: Pick<AutoPlan, 'state'>): boolean {
  return autoPlanIsActiveState(plan);
}

/** The ci_watch step that is running (or about to start) for a PR id. */
export function autoPlanWatchPrId(plan: AutoPlan): string | null {
  const step = plan.steps.find((item) => item.kind === 'ci_watch');
  if (!step) return null;
  if (step.state !== 'running' && step.state !== 'awaiting_approval' && step.state !== 'approved') {
    return null;
  }
  return step.params.pr_id ?? null;
}

/** Plan step approval dialog titles (reuse the E-36/E-37/E-38 titles). */
export function autoPlanApprovalTitle(kind: AutoPlanStepKind): string {
  switch (kind) {
    case 'branch_create':
      return GIT_NEW_BRANCH_TITLE;
    case 'commit':
      return GIT_COMMIT_DIALOG_TITLE;
    case 'push':
      return GIT_PUSH_DIALOG_TITLE;
    case 'pr_create':
      return GIT_PR_DIALOG_TITLE;
    default:
      return AUTO_PLAN_APPROVE_TITLE;
  }
}

/** CI-watch result summary line (plan step result summaries). */
export function autoPlanCiResultSummary(pr: {
  last_ci_status: CiStatus;
  last_ci_summary?: CiSummary;
}): string {
  if (pr.last_ci_status === 'passed') {
    const total = pr.last_ci_summary?.checks.length ?? 0;
    return total > 0 ? `CI geçti — ${total}/${total} adım` : 'CI geçti';
  }
  if (pr.last_ci_status === 'failed') {
    const failed = ciFailedStepLine(pr.last_ci_summary);
    return failed ? `CI kaldı — ${failed}` : 'CI kaldı';
  }
  return `CI ${ciStatusLabel(pr.last_ci_status)}`;
}

/* ------------------------------------------------------------------ */
/* E-12 report section labels                                          */
/* ------------------------------------------------------------------ */

export const GIT_REPORT_SECTION_TITLE = 'Git/CI eylemleri';
/** Report labels mirror crates/report `git_ci_section` (lowercase result words, "PR oluşturma"). */
export const GIT_ACTION_KIND_LABELS: Record<string, string> = {
  branch_create: 'Dal oluşturma',
  commit: 'Commit',
  push: 'Push',
  pr_create: 'PR oluşturma',
};
export const GIT_ACTION_STATUS_LABELS: Record<string, string> = {
  succeeded: 'başarılı',
  failed: 'başarısız',
  blocked: 'engellendi',
  cancelled: 'iptal edildi',
};
export const AUTO_PLAN_STATE_LABELS: Record<string, string> = {
  proposed: 'Öneri',
  in_progress: 'Sürüyor',
  completed: 'Tamamlandı',
  stopped_failed: 'Durduruldu (adım başarısız)',
  rejected: 'Reddedildi',
  closed: 'Kapatıldı',
};

export function gitActionKindLabel(kind: string): string {
  return GIT_ACTION_KIND_LABELS[kind] ?? kind;
}

export function gitActionStatusLabel(status: string): string {
  return GIT_ACTION_STATUS_LABELS[status] ?? status;
}

export function autoPlanStateLabel(state: string): string {
  return AUTO_PLAN_STATE_LABELS[state] ?? state;
}

/* Report-only labels matching `crates/report/src/model.rs` (git_ci_section). */
const REPORT_CI_STATUS_LABELS: Record<string, string> = {
  pending: 'Çalışıyor',
  passed: 'geçti',
  failed: 'kaldı',
  unknown: 'bilinmiyor',
};
const REPORT_PR_STATE_LABELS: Record<string, string> = {
  open: 'açık',
  closed: 'kapalı',
  merged: 'birleştirildi',
};
const REPORT_AUTO_PLAN_STATE_LABELS: Record<string, string> = {
  proposed: 'öneri',
  in_progress: 'sürüyor',
  completed: 'tamamlandı',
  stopped_failed: 'adım başarısız olduğu için durdu',
  rejected: 'reddedildi',
  closed: 'kapatıldı',
};
const REPORT_STEP_KIND_LABELS: Record<string, string> = {
  branch_create: 'Dal oluştur',
  commit: 'Commit',
  push: 'Push',
  pr_create: 'PR oluştur',
  ci_watch: 'CI izle',
};
const REPORT_STEP_STATE_LABELS: Record<string, string> = {
  awaiting_approval: 'onay bekliyor',
  approved: 'onaylandı',
  running: 'sürüyor',
  succeeded: 'başarılı',
  failed: 'başarısız',
  stopped: 'durdu',
  rejected: 'reddedildi',
  skipped: 'atlandı',
};

export function reportCiStatusLabel(status: string): string {
  return REPORT_CI_STATUS_LABELS[status] ?? status;
}

export function reportPrStateLabel(state: string): string {
  return REPORT_PR_STATE_LABELS[state] ?? state;
}

export function reportAutoPlanStateLabel(state: string): string {
  return REPORT_AUTO_PLAN_STATE_LABELS[state] ?? state;
}

export function reportAutoPlanStepKindLabel(kind: string): string {
  return REPORT_STEP_KIND_LABELS[kind] ?? kind;
}

export function reportAutoPlanStepStateLabel(state: string): string {
  return REPORT_STEP_STATE_LABELS[state] ?? state;
}

/** BE `git_pr_ref_text`: "#42 <url>" | "#42" | "-". */
export function reportGitPrRef(number: number | null | undefined, url: string | null | undefined): string {
  if (number !== null && number !== undefined) return url ? `#${number} ${url}` : `#${number}`;
  return '-';
}

/** Date/time helper for dialog result lines ("21.12.2026 14:05"). */
export function gitWhen(iso: string | null | undefined): string {
  return iso ? formatDateTime(iso) : '—';
}

/** PR record link text: "#42". */
export function prNumberLabel(number: number): string {
  return `#${number}`;
}

export function gitPrLinkLine(url: string): string {
  return url.replace(/^https?:\/\//, '').replace(/^github\.com\//, 'github.com/');
}

/** Local date shown in the plan footer, e.g. "21.12.2026". */
export function gitPlanDate(iso: string): string {
  return formatDate(iso);
}
