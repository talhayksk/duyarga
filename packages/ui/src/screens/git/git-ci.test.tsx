/**
 * E-39 PR result and CI status (#22): pending → passed, failed (failed step
 * name + summary + link + expandable check list), unknown keeps the last known
 * status + error line, transport failure keeps the last known status, manual
 * refresh, PR list tab, CI polling schedule (15 s → 30 s after 2 min → 60 s
 * after 5 min, stops on terminal) with fake timers.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import { App } from '../../app/App';
import type { EventListener, IpcRequest, Transport } from '../../ipc/contract';
import {
  CI_POLL_INITIAL_MS,
  CI_POLL_LATE_MS,
  CI_POLL_MID_MS,
  PR_LIST_HEADING,
  PR_NOT_FOUND,
  ciUnknownErrorLine,
} from '../../domain/git';
import { MOCK_GIT_FILES } from '../../ipc/mock/fixtures';
import { createMock, renderApp, seedReady, setRoute, TEST_NOW } from '../../test/renderApp';

type Mock = ReturnType<typeof createMock>;

async function ask<T = any>(mock: Mock, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

/** Creates a PR through the real approval flow (commit → push → PR) with CI pending. */
async function seedPr(mock: Mock): Promise<{ prId: string; wsId: string }> {
  const ws = mock.getState().workspaces[0]!.id;
  mock.connectGitHub();
  const commit = await ask(mock, 'git.prepareCommit', {
    files: [...MOCK_GIT_FILES],
    message: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
  });
  await ask(mock, 'approvals.decide', { approval_id: commit.approval_id, decision: 'approve' });
  const push = await ask(mock, 'git.preparePush', {});
  await ask(mock, 'approvals.decide', { approval_id: push.approval_id, decision: 'approve' });
  const pr = await ask(mock, 'git.preparePr', {
    title: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
    body: 'Onaylı güvenlik düzeltmesi.',
    include_evidence: true,
  });
  const decided = await ask(mock, 'approvals.decide', { approval_id: pr.approval_id, decision: 'approve' });
  return { prId: decided.pr_id, wsId: ws };
}

class RecordingTransport implements Transport {
  readonly requests: Array<{ method: string; params: Record<string, unknown> }> = [];
  constructor(private readonly inner: Transport) {}
  call(request: IpcRequest): Promise<unknown> {
    this.requests.push({ method: request.method, params: request.params });
    return this.inner.call(request);
  }
  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
  count(method: string): number {
    return this.requests.filter((request) => request.method === method).length;
  }
}

afterEach(() => {
  vi.useRealTimers();
  window.sessionStorage.clear();
});

describe('E-39 PR result and CI status', () => {
  it('shows the PR link, pending CI and updates to passed on [Durumu yenile]', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { prId } = await seedPr(mock);
    const { user } = renderApp(mock, `/git/prs/${prId}`);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'PR #42' }),
    ).toBeInTheDocument();
    expect(screen.getByText('PR sonucu ve CI')).toBeInTheDocument();
    expect(screen.getByText('fix(guvenlik): Siparis JSON ice aktarma (CWE-502)')).toBeInTheDocument();
    expect(await screen.findByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor');
    // 11:05Z → 14:05:00 Europe/Istanbul
    expect(screen.getByTestId('ci-last-checked')).toHaveTextContent('Son güncelleme: 14:05:00');
    const openLink = screen.getByTestId('pr-open-github');
    expect(openLink).toHaveAttribute('href', 'https://github.com/anadolulojistik/siparis-yonetimi/pull/42');
    expect(openLink).toHaveAttribute('target', '_blank');

    await user.click(screen.getByRole('button', { name: 'Durumu yenile' }));
    await waitFor(() => expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Geçti'));
    expect(screen.getByTestId('ci-passed-line')).toHaveTextContent('CI geçti — 4/4 adım');
    expect(await screen.findByTestId('ci-announcer')).toHaveTextContent('CI geçti');
    expect(screen.queryByRole('button', { name: 'Başarısız adım özeti' })).not.toBeInTheDocument();
    expect(TEST_NOW).toBeTruthy();
  });

  it('shows the failed step name, summary and link, and expands the check list', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { prId } = await seedPr(mock);
    mock.queueCiOutcome('failed');
    const { user } = renderApp(mock, `/git/prs/${prId}`);
    await screen.findByRole('heading', { level: 1, name: 'PR #42' });
    await user.click(await screen.findByRole('button', { name: 'Durumu yenile' }));

    await waitFor(() => expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Kaldı'));
    expect(screen.getByTestId('ci-failed-line')).toHaveTextContent(
      'Başarısız adım: Testleri çalıştır (.NET) — 1 test kaldı: Import_Json_Dosyasi_Siparis_Uretir',
    );
    expect(screen.getByTestId('ci-failed-link')).toHaveAttribute(
      'href',
      'https://github.com/anadolulojistik/siparis-yonetimi/actions/runs/1042/job/67890',
    );
    const toggle = screen.getByRole('button', { name: 'Başarısız adım özeti' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const checks = within(screen.getByTestId('ci-checks')).getAllByRole('listitem');
    expect(checks).toHaveLength(4);
    expect(checks[1]).toHaveTextContent('Testleri çalıştır (.NET)');
    expect(checks[1]).toHaveTextContent('başarısız');
    expect(checks[0]).toHaveTextContent('başarılı');
    expect(await screen.findByTestId('ci-announcer')).toHaveTextContent('CI kaldı');
  });

  it('keeps the last known status and shows the error line when CI is unknown or the refresh fails', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { prId } = await seedPr(mock);
    const { user } = renderApp(mock, `/git/prs/${prId}`);
    await screen.findByRole('heading', { level: 1, name: 'PR #42' });
    await waitFor(() => expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor'));

    // Backend returns last_ci_summary.overall = 'unknown' but keeps last_ci_status.
    mock.queueCiOutcome('unknown');
    await user.click(screen.getByRole('button', { name: 'Durumu yenile' }));
    const line = await screen.findByTestId('ci-error-line');
    expect(line).toHaveTextContent(
      ciUnknownErrorLine('Bağlantı kurulamadı (ağ hatası)'),
    );
    expect(line).toHaveTextContent('son bilinen durum korunuyor.');
    expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor');

    // A transport-level failure also keeps the last known status.
    mock.failNext('git.pr.refreshCi', { code: 'OFFLINE', message: 'offline' });
    await user.click(screen.getByRole('button', { name: 'Durumu yenile' }));
    await waitFor(() =>
      expect(screen.getByTestId('ci-error-line')).toHaveTextContent(
        'CI durumu alınamadı: Çevrimdışısınız. Tarama, mevcut testleri çalıştırma ve rapor son kayıtlı bilgiyle çalışır; AI, aktif test, git/CI ve eklenti internet gerektirir; son bilinen durum korunuyor.',
      ),
    );
    expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor');
  });

  it('lists PRs on /git?tab=prs and opens the deep link', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { prId } = await seedPr(mock);
    const { user } = renderApp(mock, '/git?tab=prs');
    const list = await screen.findByRole('list', { name: PR_LIST_HEADING });
    const row = within(list).getByTestId(`git-pr-row-${prId}`);
    expect(row).toHaveTextContent('#42');
    expect(row).toHaveTextContent('fix(guvenlik): Siparis JSON ice aktarma (CWE-502)');
    expect(row).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(row).toHaveTextContent('main');
    expect(within(row).getByTestId(`git-pr-ci-${prId}`)).toHaveTextContent('Çalışıyor');
    await user.click(within(row).getByRole('button', { name: 'PR’ı aç' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'PR #42' })).toBeInTheDocument();
  });

  it('shows a not-found state for an unknown PR id with a way back', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/git/prs/nope');
    expect(await screen.findByText(PR_NOT_FOUND)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Git/CI’ya dön' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Git/CI' })).toBeInTheDocument();
  });

  it('polls CI at 15 s → 30 s (after 2 min) → 60 s (after 5 min) and stops on a terminal status', async () => {
    vi.useFakeTimers();
    const mock = createMock();
    await seedReady(mock);
    const { prId } = await seedPr(mock);
    // 14 pending polls then passed: ticks at 15..120 s, 150..300 s, then 360 s.
    for (let i = 0; i < 14; i += 1) mock.queueCiOutcome('pending');
    mock.queueCiOutcome('passed');
    const recording = new RecordingTransport(mock);
    setRoute(`/git/prs/${prId}`);
    render(<App transport={recording} />);

    const flush = async (ms: number) => {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    };
    // Let the shell + PR queries settle (1 ms steps keep the fake clock moving minimally).
    let guard = 0;
    while (screen.queryByTestId('ci-status-chip') === null && guard < 200) {
      await flush(1);
      guard += 1;
    }
    expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor');
    const polls = () => recording.count('git.pr.refreshCi');

    // The first poll is scheduled 15 s after the PR view sets up its watch (t = 0).
    await flush(CI_POLL_INITIAL_MS - 1);
    expect(polls()).toBe(0);
    await flush(1);
    expect(polls()).toBe(1); // 15 s

    await flush(CI_POLL_INITIAL_MS);
    expect(polls()).toBe(2); // 30 s

    // Advance to 120 s (8 polls in total), still on the 15 s cadence.
    await flush(CI_POLL_INITIAL_MS * 6);
    expect(polls()).toBe(8);
    // After 2 minutes the interval becomes 30 s: no poll at 135 s, poll at 150 s.
    await flush(CI_POLL_MID_MS - 1);
    expect(polls()).toBe(8);
    await flush(1);
    expect(polls()).toBe(9);

    // Polls at 180, 210, 240, 270, 300 (5 more) → 14 total at 5 minutes.
    await flush(CI_POLL_MID_MS * 5);
    expect(polls()).toBe(14);
    // After 5 minutes the interval becomes 60 s: no poll at +30 s, poll at +60 s (passed).
    await flush(CI_POLL_MID_MS);
    expect(polls()).toBe(14);
    await flush(CI_POLL_LATE_MS - CI_POLL_MID_MS);
    expect(polls()).toBe(15);
    expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Geçti');

    // Terminal status: polling stops (no further refresh calls).
    await flush(CI_POLL_LATE_MS * 3);
    expect(polls()).toBe(15);
  });
});
