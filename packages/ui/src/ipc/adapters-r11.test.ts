import { describe, expect, it } from 'vitest';
import {
  gitAuthErrorMessage,
  gitErrorMessage,
  gitPrExistsInfo,
  toAutoPlanPrepareView,
  toGitApprovalPayloadView,
  toGitDecisionView,
  toGitPrepareView,
  toGitPrsView,
  toGitPrView,
} from './adapters';
import { userMessageForError } from './errors';
import {
  AUTO_PLAN_STEP_STATE_LABELS,
  AUTO_PLAN_STEP_KIND_LABELS,
  CI_POLL_INITIAL_MS,
  CI_POLL_LATE_AFTER_MS,
  CI_POLL_LATE_MS,
  CI_POLL_MID_AFTER_MS,
  CI_POLL_MID_MS,
  GITHUB_DEVICE_APP_NOT_CONFIGURED,
  GITHUB_PAT_INVALID,
  autoPlanStepAccessibleLabel,
  autoPlanStepActionLabel,
  autoPlanStepParamLines,
  autoPlanStepStateLabel,
  ciFailedStepLine,
  ciPollIntervalMs,
  ciStatusAnnouncement,
  ciStatusLabel,
  ciUnknownErrorLine,
  gitChangeCounts,
  gitCommitResultMessage,
  gitConnectedLine,
  gitFileStatusLabel,
  gitOtherRemoteMessage,
  gitPrEvidenceSummary,
  gitPrExistsMessage,
  gitProtectedBranchMessage,
  gitRemoteDisplay,
  gitRemoteSelector,
  gitShortSha,
  validateBranchName,
  validateCommitMessage,
} from '../domain/git';

describe('round 11 error copy (#21/#22/#23)', () => {
  const expected: Record<string, string> = {
    GITHUB_NOT_CONNECTED: 'GitHub bağlı değil. Commit, push ve PR için GitHub bağlantısı gerekir.',
    GITHUB_AUTH_FAILED:
      'GitHub kimlik doğrulaması başarısız (belirteç süresi dolmuş). Commit ve push yapılmadı; çalışma alanınız değişmedi.',
    GITHUB_APP_NOT_CONFIGURED: GITHUB_DEVICE_APP_NOT_CONFIGURED,
    GITHUB_API_ERROR:
      'GitHub API isteği başarısız oldu. İnternet bağlantınızı kontrol edip yeniden deneyin.',
    GITHUB_PROTECTED_BRANCH:
      'Hedef dal korumalı; doğrudan push yapılmaz — yeni dal oluşturup PR açın.',
    GITHUB_PR_EXISTS: 'Bu dal için zaten açık bir PR var.',
    NOT_A_GIT_REPO: 'Bu klasör bir git deposu değil.',
    GIT_BRANCH_INVALID:
      'Dal adı geçersiz. Yalnız harf, rakam, nokta, alt çizgi, tire ve / kullanın (en fazla 100 karakter, ".." yok).',
    GIT_COMMIT_FAILED: 'Commit oluşturulamadı (git hatası veya hook reddi). Çalışma alanı değişmedi.',
    GIT_PUSH_FAILED:
      'Push tamamlanamadı (uzak depoda yeni commit’ler olabilir veya ağ hatası). Uzak depo ve yerel dal değişmedi.',
    GIT_NOTHING_TO_COMMIT: 'Commit edilecek değişiklik yok.',
    GIT_ACTION_FAILED: 'Git işlemi tamamlanamadı. Çalışma alanınız değişmedi; yeniden deneyin.',
    AUTO_SELECT_DISABLED: '"Otomatik seçim" modu kapalı; plan hazırlanmaz. Önce modu açın.',
    AUTO_PLAN_NOT_FOUND: 'Plan bulunamadı; yeniden plan hazırlayın.',
    AUTO_PLAN_INVALID_STATE:
      'Plan bu adımda bu işlemi kabul etmiyor; ekranı yenileyip yeniden deneyin.',
  };

  it('maps all 15 new codes to dedicated Turkish copy', () => {
    const fallback = 'Beklenmeyen bir hata oluştu. Yeniden deneyin.';
    for (const [code, copy] of Object.entries(expected)) {
      const message = userMessageForError({ code, message: 'english diagnostic' });
      expect(message, code).toBe(copy);
      expect(message, code).not.toBe(fallback);
      expect(message, code).not.toContain('english diagnostic');
    }
  });

  it('keeps honest family fallbacks for unknown git/GitHub/plan codes', () => {
    expect(userMessageForError({ code: 'GIT_SOMETHING_NEW' })).toBe(
      'Git işlemi tamamlanamadı; ekranı yenileyip yeniden deneyin.',
    );
    expect(userMessageForError({ code: 'GITHUB_SOMETHING_NEW' })).toBe(
      'GitHub işlemi tamamlanamadı; bağlantıyı kontrol edip yeniden deneyin.',
    );
    expect(userMessageForError({ code: 'AUTO_PLAN_SOMETHING_NEW' })).toBe(
      'Plan işlemi tamamlanamadı; ekranı yenileyip yeniden deneyin.',
    );
  });

  it('maps context-aware git errors (output summary, PAT invalid, PR-exists details)', () => {
    expect(
      gitErrorMessage({ code: 'GIT_COMMIT_FAILED', details: { output_summary: 'hook reddetti' } }),
    ).toBe('Commit oluşturulamadı: hook reddetti');
    expect(
      gitErrorMessage({ code: 'GIT_PUSH_FAILED', details: { output: 'non-fast-forward' } }),
    ).toBe('Push tamamlanamadı: non-fast-forward');
    expect(gitErrorMessage({ code: 'GIT_PUSH_FAILED' })).toBe(expected.GIT_PUSH_FAILED);
    expect(gitAuthErrorMessage({ code: 'GITHUB_AUTH_FAILED' }, 'pat')).toBe(GITHUB_PAT_INVALID);
    expect(gitAuthErrorMessage({ code: 'GITHUB_AUTH_FAILED' }, 'device')).toBe(
      expected.GITHUB_AUTH_FAILED,
    );
    expect(gitAuthErrorMessage({ code: 'GITHUB_APP_NOT_CONFIGURED' }, 'device')).toBe(
      GITHUB_DEVICE_APP_NOT_CONFIGURED,
    );
    expect(
      gitPrExistsInfo({
        code: 'GITHUB_PR_EXISTS',
        details: { pr_id: 'pr-existing', pr_number: 42, pr_url: 'https://github.com/o/r/pull/42' },
      }),
    ).toEqual({ prId: 'pr-existing', prNumber: 42, prUrl: 'https://github.com/o/r/pull/42' });
    expect(gitPrExistsInfo({ code: 'GITHUB_PR_EXISTS' })).toEqual({
      prId: null,
      prNumber: null,
      prUrl: null,
    });
  });
});

describe('round 11 adapters (git approval payloads, decisions, PR/CI views)', () => {
  const remote = {
    name: 'origin',
    url_sanitized: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
    kind: 'github' as const,
    owner: 'anadolulojistik',
    repo: 'siparis-yonetimi',
    host: 'github.com',
  };
  const statements = ['Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.'];

  it('parses the four git_* approval payload kinds (and infers the kind when missing)', () => {
    const branch = toGitApprovalPayloadView({
      kind: 'git_branch_create',
      workspace_name: 'SiparisYonetimi',
      name: 'duzeltme/yeni',
      from_branch: 'main',
      remote,
      statements,
    });
    expect(branch).toEqual({
      kind: 'git_branch_create',
      branch: {
        name: 'duzeltme/yeni',
        fromBranch: 'main',
        remote,
        statements,
        workspaceName: 'SiparisYonetimi',
      },
    });

    const commit = toGitApprovalPayloadView({
      workspace_name: 'SiparisYonetimi',
      files: ['src/a.cs'],
      changes: [{ path: 'src/a.cs', status: 'modified', added: 2, removed: 1 }],
      branch: 'duzeltme/yeni',
      message: 'fix: a',
      remote,
      diff_summary: { files_changed: 1, added: 2, removed: 1 },
      statements,
    });
    expect(commit?.kind).toBe('git_commit');
    if (commit?.kind === 'git_commit') {
      expect(commit.commit.files).toEqual(['src/a.cs']);
      expect(commit.commit.diffSummary).toEqual({ filesChanged: 1, added: 2, removed: 1 });
      expect(commit.commit.changes[0]?.status).toBe('modified');
    }

    const push = toGitApprovalPayloadView({
      kind: 'git_push',
      workspace_name: 'SiparisYonetimi',
      branch: 'duzeltme/yeni',
      remote,
      commit_sha: 'a3f9c21',
      commit_subject: 'fix: a',
      statements,
    });
    expect(push?.kind).toBe('git_push');
    if (push?.kind === 'git_push') {
      expect(push.push.commitSha).toBe('a3f9c21');
      expect(push.push.commitSubject).toBe('fix: a');
    }

    const pr = toGitApprovalPayloadView({
      kind: 'git_pr_create',
      workspace_name: 'SiparisYonetimi',
      title: 'fix: a',
      body: 'gövde',
      head: 'duzeltme/yeni',
      base: 'main',
      remote,
      files: ['src/a.cs'],
      commit_sha: 'a3f9c21',
      include_evidence: true,
      evidence_summary: '6 bulgu',
      statements,
    });
    expect(pr?.kind).toBe('git_pr_create');
    if (pr?.kind === 'git_pr_create') {
      expect(pr.pr.includeEvidence).toBe(true);
      expect(pr.pr.evidenceSummary).toBe('6 bulgu');
      expect(pr.pr.body).toBe('gövde');
    }

    expect(toGitApprovalPayloadView({ kind: 'git_commit' })).toBeNull();
    expect(toGitApprovalPayloadView(null)).toBeNull();
  });

  it('parses git.prepare* and autoPlan.prepareStep results', () => {
    const prepared = toGitPrepareView({
      approval_id: 'approval-1',
      payload_hash: 'abc',
      payload: {
        kind: 'git_push',
        branch: 'b',
        remote,
        commit_sha: 'a3f9c21',
        commit_subject: 's',
        statements,
      },
    });
    expect(prepared?.approvalId).toBe('approval-1');
    expect(prepared?.payloadHash).toBe('abc');
    expect(prepared?.payload?.kind).toBe('git_push');
    expect(toGitPrepareView({})).toBeNull();

    const step = toAutoPlanPrepareView({
      approval_id: 'approval-2',
      step_id: 'plan-step-2',
      plan_id: 'plan-1',
      kind: 'commit',
      payload_hash: 'def',
      payload: {
        kind: 'git_commit',
        files: ['a'],
        changes: [],
        branch: 'b',
        message: 'm',
        remote,
        diff_summary: { files_changed: 1, added: 0, removed: 0 },
        statements,
      },
    });
    expect(step).toMatchObject({
      approvalId: 'approval-2',
      stepId: 'plan-step-2',
      planId: 'plan-1',
      stepKind: 'commit',
      payloadHash: 'def',
    });
    expect(step?.payload?.kind).toBe('git_commit');
    expect(toAutoPlanPrepareView({ approval_id: 'x' })).toBeNull();
  });

  it('reads git decision results from outer fields and approval.result', () => {
    const decision = toGitDecisionView({
      approval: {
        approval_id: 'approval-3',
        status: 'executed',
        result: {
          id: 'git-action-1',
          output_summary: 'PR açıldı: #42',
          commit_sha: 'a3f9c21',
        },
      },
      git_action_id: 'git-action-1',
      pr_id: 'pr-1',
      pr_number: 42,
      pr_url: 'https://github.com/o/r/pull/42',
      commit_sha: 'a3f9c21',
    });
    expect(decision).toEqual({
      approvalId: 'approval-3',
      status: 'executed',
      gitActionId: 'git-action-1',
      commitSha: 'a3f9c21',
      prId: 'pr-1',
      prNumber: 42,
      prUrl: 'https://github.com/o/r/pull/42',
      planId: null,
      stepId: null,
      outputSummary: 'PR açıldı: #42',
      errorCode: null,
    });
    const stepDecision = toGitDecisionView({
      approval: { approval_id: 'a', status: 'rejected' },
      plan_id: 'plan-1',
      step_id: 'plan-step-2',
    });
    expect(stepDecision?.planId).toBe('plan-1');
    expect(stepDecision?.stepId).toBe('plan-step-2');
    expect(stepDecision?.status).toBe('rejected');
    expect(toGitDecisionView(null)).toBeNull();
  });

  it('converts PR records to views and keeps the last known CI status on unknown', () => {
    const raw = {
      id: 'pr-1',
      workspace_id: 'ws-1',
      session_id: 's-1',
      number: 42,
      url: 'https://github.com/o/r/pull/42',
      title: 't',
      head_branch: 'h',
      base_branch: 'main',
      state: 'open',
      last_ci_status: 'failed',
      last_ci_checked_at: '2026-12-21T11:05:00.000Z',
      last_ci_summary: {
        overall: 'failed',
        failed_step_name: 'Testleri çalıştır (.NET)',
        failed_step_url: 'https://github.com/o/r/actions/runs/1/job/2',
        failed_step_summary: '1 test kaldı',
        checks: [
          { name: 'Derleme (.NET)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (.NET)', status: 'completed', conclusion: 'failure', url: 'u' },
        ],
      },
    };
    const view = toGitPrView(raw)!;
    expect(view.ciStatus).toBe('failed');
    expect(view.ciError).toBeNull();
    expect(view.ciFailedStepName).toBe('Testleri çalıştır (.NET)');
    expect(view.ciFailedStepSummary).toBe('1 test kaldı');
    expect(view.ciSummary?.checks).toHaveLength(2);

    const unknown = toGitPrView({
      ...raw,
      last_ci_status: 'pending',
      last_ci_summary: { overall: 'unknown', checks: [], error: 'Bağlantı kurulamadı' },
    })!;
    expect(unknown.ciStatus).toBe('pending');
    expect(unknown.ciError).toBe('Bağlantı kurulamadı');

    expect(toGitPrsView({ prs: [raw] })).toHaveLength(1);
    expect(toGitPrsView({ prs: [] })).toEqual([]);
    expect(toGitPrsView(null)).toEqual([]);
    expect(toGitPrView({ id: 'x' })).toBeNull();
  });
});

describe('round 11 domain helpers', () => {
  it('validates branch names and commit messages', () => {
    expect(validateBranchName('duzeltme/CWE-502-order-import')).toBeNull();
    expect(validateBranchName('')).toBe('Dal adı boş olamaz.');
    expect(validateBranchName('a'.repeat(101))).toBe('Dal adı en fazla 100 karakter olabilir.');
    for (const bad of ['bad..name', 'with space', 'a//b', '/lead', 'trail/', '.dot', 'x.lock', 'a~b', 'a^b']) {
      expect(validateBranchName(bad), bad).toContain('Dal adı geçersiz');
    }
    expect(validateCommitMessage('fix: kısa')).toBeNull();
    expect(validateCommitMessage('  ')).toBe('Commit mesajı boş olamaz.');
    expect(validateCommitMessage('x'.repeat(73))).toContain('Commit mesajı çok uzun');
    expect(validateCommitMessage('ok\n' + 'y'.repeat(73))).toBeNull();
    expect(validateCommitMessage('ok\n' + 'y'.repeat(2001))).toContain('Commit mesajı çok uzun');
  });

  it('computes the CI polling cadence (15 s → 30 s after 2 min → 60 s after 5 min)', () => {
    expect(ciPollIntervalMs(0)).toBe(CI_POLL_INITIAL_MS);
    expect(ciPollIntervalMs(CI_POLL_MID_AFTER_MS - 1)).toBe(CI_POLL_INITIAL_MS);
    expect(ciPollIntervalMs(CI_POLL_MID_AFTER_MS)).toBe(CI_POLL_MID_MS);
    expect(ciPollIntervalMs(CI_POLL_LATE_AFTER_MS - 1)).toBe(CI_POLL_MID_MS);
    expect(ciPollIntervalMs(CI_POLL_LATE_AFTER_MS)).toBe(CI_POLL_LATE_MS);
  });

  it('formats CI status, failure line, unknown error line and announcements', () => {
    expect(ciStatusLabel('pending')).toBe('Çalışıyor');
    expect(ciStatusLabel('passed')).toBe('Geçti');
    expect(ciStatusLabel('failed')).toBe('Kaldı');
    expect(ciStatusAnnouncement('passed')).toBe('CI geçti');
    expect(ciStatusAnnouncement('failed')).toBe('CI kaldı');
    expect(
      ciFailedStepLine({
        overall: 'failed',
        failed_step_name: 'Testleri çalıştır (.NET)',
        failed_step_summary: '1 test kaldı',
        checks: [],
      }),
    ).toBe('Başarısız adım: Testleri çalıştır (.NET) — 1 test kaldı');
    expect(ciFailedStepLine({ overall: 'passed', checks: [] })).toBeNull();
    expect(ciUnknownErrorLine('Bağlantı kurulamadı (ağ hatası).')).toBe(
      'CI durumu alınamadı: Bağlantı kurulamadı (ağ hatası); son bilinen durum korunuyor.',
    );
    expect(ciUnknownErrorLine(null)).toBe(
      'CI durumu alınamadı: bilinmeyen hata; son bilinen durum korunuyor.',
    );
  });

  it('formats remote, change, approval and auto-plan labels', () => {
    const remote = {
      name: 'origin',
      url_sanitized: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
      kind: 'github' as const,
      owner: 'anadolulojistik',
      repo: 'siparis-yonetimi',
      host: 'github.com',
    };
    expect(gitRemoteDisplay(remote)).toBe('github.com/anadolulojistik/siparis-yonetimi');
    expect(gitRemoteSelector(remote)).toBe('origin (github.com/anadolulojistik/siparis-yonetimi)');
    expect(
      gitOtherRemoteMessage({
        name: 'origin',
        url_sanitized: 'https://gitlab.com/anadolulojistik/siparis-yonetimi.git',
        kind: 'other',
      }),
    ).toBe(
      'Uzak depo GitHub değil: gitlab.com/anadolulojistik/siparis-yonetimi. v1.0 yalnız GitHub destekler; commit, push ve PR kullanılamaz.',
    );
    expect(gitConnectedLine('elif-kaya')).toBe('Bağlı: elif-kaya');
    expect(gitConnectedLine(null)).toBe('Bağlı: GitHub hesabı');
    expect(gitFileStatusLabel('modified')).toBe('değişti');
    expect(gitFileStatusLabel('added')).toBe('yeni');
    expect(gitFileStatusLabel('deleted')).toBe('silindi');
    expect(gitFileStatusLabel('renamed')).toBe('yeniden adlandırıldı');
    expect(gitChangeCounts({ added: 12, removed: 4 })).toBe('+12 −4');
    expect(gitChangeCounts({})).toBeNull();
    expect(gitShortSha('a3f9c21b7d2e14')).toBe('a3f9c21');
    expect(gitShortSha(null)).toBe('—');
    expect(gitCommitResultMessage('a3f9c21b7d2e14', 'duzeltme/x')).toBe(
      'Commit oluşturuldu: a3f9c21 (duzeltme/x)',
    );
    expect(gitProtectedBranchMessage('main')).toBe(
      'main korumalı dal; doğrudan push yapılmaz — yeni dal oluşturup PR açın.',
    );
    expect(gitPrExistsMessage(42)).toBe('Bu dal için açık PR var: #42.');
    expect(gitPrExistsMessage(null)).toBe('Bu dal için zaten açık bir PR var.');
    expect(gitPrEvidenceSummary('6 bulgu')).toBe('İçerik özeti: 6 bulgu.');
    expect(gitPrEvidenceSummary('6 bulgu.')).toBe('İçerik özeti: 6 bulgu.');
    expect(gitPrEvidenceSummary(null)).toContain('İçerik özeti:');
    expect(Object.keys(AUTO_PLAN_STEP_KIND_LABELS)).toEqual([
      'branch_create',
      'commit',
      'push',
      'pr_create',
      'ci_watch',
    ]);
    expect(Object.keys(AUTO_PLAN_STEP_STATE_LABELS)).toHaveLength(8);
  });

  it('summarises auto-plan steps with readable labels and accessible names', () => {
    const step = {
      id: 's2',
      ord: 2,
      kind: 'commit' as const,
      params: {
        branch: 'duzeltme/x',
        files: ['a.cs', 'b.json'],
        message: 'fix: a',
      },
      params_edited: true,
      state: 'awaiting_approval' as const,
    };
    expect(autoPlanStepAccessibleLabel(step, 5)).toBe('Adım 2/5: Commit - onay bekliyor');
    expect(autoPlanStepActionLabel(step, 'onayla')).toBe('2. Commit adımını onayla');
    expect(autoPlanStepParamLines(step)).toEqual([
      { label: 'Dal', value: 'duzeltme/x' },
      { label: 'Dosyalar (2)', value: 'a.cs, b.json' },
      { label: 'Mesaj', value: 'fix: a' },
    ]);
    const ciStep = {
      id: 's5',
      ord: 5,
      kind: 'ci_watch' as const,
      params: {},
      params_edited: false,
      state: 'awaiting_approval' as const,
    };
    expect(autoPlanStepStateLabel(ciStep)).toBe('PR bekliyor');
    expect(autoPlanStepStateLabel({ kind: 'commit', state: 'failed' })).toBe('Başarısız');
    expect(autoPlanStepStateLabel({ kind: 'commit', state: 'stopped' })).toBe('Durduruldu');
    const skipped = {
      id: 's1',
      ord: 1,
      kind: 'branch_create' as const,
      params: { reason: 'zaten özellik dalındasınız' },
      params_edited: false,
      state: 'skipped' as const,
    };
    expect(autoPlanStepParamLines(skipped)).toEqual([
      { label: 'Neden', value: 'zaten özellik dalındasınız' },
    ]);
  });
});
