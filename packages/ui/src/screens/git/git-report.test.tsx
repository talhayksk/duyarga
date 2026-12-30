/**
 * E-12 evidence report — "Git/CI eylemleri" section (#21/#22/#23): mirrors
 * the BE section (`crates/report/src/model.rs` `git_ci_section`): git action
 * items + table, PR/CI items + table (failed step, link, checks) and auto-plan
 * items + step table. The section is omitted when the session has no git
 * action, PR record or auto plan.
 */
import { describe, expect, it } from 'vitest';
import { screen, within } from '@testing-library/react';
import { REPORT_SCREEN_TITLE } from '../../domain/report';
import { MOCK_GIT_FILES } from '../../ipc/mock/fixtures';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

async function ask<T = any>(mock: MockTransport, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

describe('#21/#22/#23 E-12 report "Git/CI eylemleri" section', () => {
  it('lists git action, PR/CI and auto-plan items with BE-matching titles, fields and tables', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectGitHub();
    await ask(mock, 'settings.set', { key: 'auto_select_enabled', value: true });
    // An auto-select plan prepared before the manual actions.
    await ask(mock, 'autoPlan.generate', {});

    const commit = await ask(mock, 'git.prepareCommit', {
      files: [...MOCK_GIT_FILES],
      message: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
    });
    await ask(mock, 'approvals.decide', { approval_id: commit.approval_id, decision: 'approve' });
    const push = await ask(mock, 'git.preparePush', {});
    await ask(mock, 'approvals.decide', { approval_id: push.approval_id, decision: 'approve' });
    const pr = await ask(mock, 'git.preparePr', {
      title: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
      body: '',
      include_evidence: true,
    });
    const decided = await ask(mock, 'approvals.decide', { approval_id: pr.approval_id, decision: 'approve' });
    mock.queueCiOutcome('failed');
    await ask(mock, 'git.pr.refreshCi', { pr_id: decided.pr_id });

    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });

    const sectionHeading = await screen.findByRole('heading', { level: 2, name: 'Git/CI eylemleri' });
    const toc = screen.getByRole('navigation', { name: 'İçindekiler' });
    expect(within(toc).getByRole('button', { name: /^Git\/CI eylemleri/ })).toBeInTheDocument();
    const section = sectionHeading.closest('section')!;

    // Three deterministic tables (actions, PR + CI, auto-plan steps).
    const tables = within(section).getAllByRole('table');
    expect(tables).toHaveLength(3);
    expect(tables[0]).toHaveTextContent('Çıktı özeti');
    expect(tables[0]).toHaveTextContent('Commit');
    expect(tables[0]).toHaveTextContent('a3f9c21');
    expect(tables[1]).toHaveTextContent('Son CI durumu');
    expect(tables[1]).toHaveTextContent('kaldı');
    expect(tables[1]).toHaveTextContent('Testleri çalıştır (.NET)');
    expect(tables[2]).toHaveTextContent('öneri (plan-1)');
    expect(tables[2]).toHaveTextContent('onay bekliyor');

    // Commit action item.
    const commitItem = within(section)
      .getByRole('heading', { level: 3, name: 'Git eylemi - Commit (başarılı)' })
      .closest('article')!;
    expect(commitItem).toHaveTextContent('Commit (commit)');
    expect(commitItem).toHaveTextContent('başarılı');
    expect(commitItem).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(commitItem).toHaveTextContent('src/Siparis.Api/Services/OrderImportService.cs');
    expect(commitItem).toHaveTextContent('a3f9c21');
    expect(commitItem).toHaveTextContent(
      "[duzeltme/CWE-502-order-import a3f9c21] fix(guvenlik): Siparis JSON ice aktarma (CWE-502)",
    );
    expect(commitItem).toHaveTextContent('2026-12-21T11:05:00.000Z');

    // Push action item.
    const pushItem = within(section)
      .getByRole('heading', { level: 3, name: 'Git eylemi - Push (başarılı)' })
      .closest('article')!;
    expect(pushItem).toHaveTextContent('Push');
    expect(pushItem).toHaveTextContent('origin');
    expect(pushItem).toHaveTextContent('a3f9c21');

    // PR action item + PR/CI item.
    const prActionItem = within(section)
      .getByRole('heading', { level: 3, name: 'Git eylemi - PR oluşturma (başarılı)' })
      .closest('article')!;
    expect(prActionItem).toHaveTextContent('PR oluşturma (pr_create)');
    expect(prActionItem).toHaveTextContent('#42 https://github.com/anadolulojistik/siparis-yonetimi/pull/42');

    const prItem = within(section)
      .getByRole('heading', {
        level: 3,
        name: 'Pull request #42 - fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
      })
      .closest('article')!;
    expect(prItem).toHaveTextContent('duzeltme/CWE-502-order-import -> main');
    expect(prItem).toHaveTextContent('açık');
    expect(prItem).toHaveTextContent('kaldı');
    expect(prItem).toHaveTextContent('Testleri çalıştır (.NET)');
    expect(prItem).toHaveTextContent(
      'https://github.com/anadolulojistik/siparis-yonetimi/actions/runs/1042/job/67890',
    );
    expect(prItem).toHaveTextContent('1 test kaldı: Import_Json_Dosyasi_Siparis_Uretir');
    expect(prItem).toHaveTextContent(
      'Derleme (.NET) (success), Testleri çalıştır (.NET) (failure), Derleme (Angular) (success), Testleri çalıştır (Angular) (success)',
    );

    // Auto-plan item (steps are in the third table).
    const planItem = within(section)
      .getByRole('heading', { level: 3, name: 'Otomatik seçim planı - öneri' })
      .closest('article')!;
    expect(planItem).toHaveTextContent('plan-1');
    expect(planItem).toHaveTextContent('öneri');
    expect(planItem).toHaveTextContent('base-0000000');
    expect(tables[2]).toHaveTextContent('Dal oluştur');
    expect(tables[2]).toHaveTextContent('atlandı');
    expect(tables[2]).toHaveTextContent('Commit');
    expect(tables[2]).toHaveTextContent('onay bekliyor');

    // Server content agrees with what is displayed.
    const preview = await ask(mock, 'reports.preview', {
      session_id: '0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21',
    });
    expect(preview.content.summary.included_sections).toContain('git_ci');
    expect(preview.content.summary.omitted_sections).not.toContain('git_ci');
    expect(preview.content.summary.omitted_sections).toContain('d_events');
    const gitSection = preview.content.sections.find((item: { key: string }) => item.key === 'git_ci');
    expect(gitSection.title).toBe('Git/CI eylemleri');
    expect(gitSection.tables).toHaveLength(3);
  });

  it('omits the "Git/CI eylemleri" section when the session has no git action, PR or plan', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
    await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' });
    expect(
      screen.queryByRole('heading', { level: 2, name: 'Git/CI eylemleri' }),
    ).not.toBeInTheDocument();

    const preview = await ask(mock, 'reports.preview', {
      session_id: '0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21',
    });
    expect(preview.content.summary.omitted_sections).toContain('git_ci');
    expect(preview.content.summary.included_sections).not.toContain('git_ci');
  });
});
