/**
 * E-12 evidence report — "Paket güncellemeleri" section (#19/#20): package,
 * old → new, type, build/test results, verified/unverified/reverted; update
 * fix (root cause, separate expectation-change item, rerun outcome, revert).
 */
import { describe, expect, it } from 'vitest';
import { screen, within } from '@testing-library/react';
import { REPORT_SCREEN_TITLE } from '../domain/report';
import type { MockTransport } from '../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../test/renderApp';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}-${Math.random()}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function seedUpdates(): Promise<MockTransport> {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  await call(mock, 'packages.inventory.refresh', {});

  // update-1: verified major update (Newtonsoft.Json).
  const first = await call(mock, 'packages.prepareUpdate', {
    inventory_id: 'inv-1',
    items: [{ inventory_item_id: 'inv-item-dotnet-newtonsoft', to_version: '13.0.3' }],
  });
  await call(mock, 'approvals.decide', {
    approval_id: first.approval_id,
    decision: 'approve',
    confirmations: { major_ack: true },
  });
  mock.advancePackageUpdateAll();

  // update-2: skipped tests → unverified, then reverted.
  mock.queuePackageUpdateOutcome('unverified_skipped');
  const second = await call(mock, 'packages.prepareUpdate', {
    inventory_id: 'inv-1',
    items: [{ inventory_item_id: 'inv-item-dotnet-sqlclient', to_version: '5.1.6' }],
  });
  await call(mock, 'approvals.decide', {
    approval_id: second.approval_id,
    decision: 'approve',
  });
  mock.advancePackageUpdateAll();
  await call(mock, 'packages.update.revert', { update_id: second.payload.update_id });

  // update-3: build failure → AI fix with expectation change, still failing, then fixed reverted.
  mock.queuePackageUpdateOutcome('unverified_build');
  const third = await call(mock, 'packages.prepareUpdate', {
    inventory_id: 'inv-1',
    items: [{ inventory_item_id: 'inv-item-dotnet-system-text-json', to_version: '8.0.5' }],
  });
  await call(mock, 'approvals.decide', {
    approval_id: third.approval_id,
    decision: 'approve',
  });
  mock.advancePackageUpdateAll();
  mock.setNextPackageFixGuard('expectation');
  mock.queuePackageFixOutcome('still_open');
  const ai = await call(mock, 'packages.fix.prepareAi', {
    update_id: third.payload.update_id,
  });
  const decided = await call(mock, 'ai.decide', {
    ai_call_id: ai.ai_call_id,
    decision: 'approve',
  });
  const apply = await call(mock, 'fix.prepareApply', { fix_id: decided.fix_id });
  await call(mock, 'approvals.decide', {
    approval_id: apply.approval_id,
    decision: 'approve',
    confirmations: { test_expectation_change: true },
  });
  mock.advancePackageUpdateAll();
  await call(mock, 'fix.revert', { fix_id: decided.fix_id });
  return mock;
}

describe('#19/#20 E-12 report "Paket güncellemeleri" section', () => {
  it('lists verified, reverted and unverified updates, the update fix with root cause, a separate expectation-change item and the revert items', async () => {
    const mock = await seedUpdates();
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });

    const sectionHeading = await screen.findByRole('heading', {
      level: 2,
      name: 'Paket güncellemeleri',
    });
    const toc = screen.getByRole('navigation', { name: 'İçindekiler' });
    expect(within(toc).getByRole('button', { name: /^Paket güncellemeleri/ })).toBeInTheDocument();
    const section = sectionHeading.closest('section')!;

    // update-1: verified (build ok, counters, diff body).
    const verifiedHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Paket güncellemesi: update-1 — Doğrulandı',
    });
    const verifiedArticle = verifiedHeading.closest('article')!;
    expect(verifiedArticle).toHaveTextContent('Newtonsoft.Json 12.0.3 → 13.0.3 (major)');
    expect(verifiedArticle).toHaveTextContent('src/Siparis.Api/Siparis.Api.csproj');
    expect(verifiedArticle).toHaveTextContent('Geçti 38 · Kaldı 0 · Atlandı 0');
    expect(verifiedArticle).toHaveTextContent(
      'Doğrulandı — derleme başarılı; 38 test geçti, 0 kaldı, 0 atlandı.',
    );
    expect(verifiedArticle).toHaveTextContent(
      '+ <PackageReference Include="Newtonsoft.Json" Version="13.0.3" />',
    );
    expect(verifiedArticle).toHaveTextContent(
      '- <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />',
    );

    // update-2: skipped tests → unverified, then reverted.
    const revertedHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Paket güncellemesi: update-2 — Geri alındı',
    });
    const revertedArticle = revertedHeading.closest('article')!;
    expect(revertedArticle).toHaveTextContent(
      'Geri alındı — dosyalar ve paketler güncelleme öncesi durumuna döndü.',
    );
    expect(revertedArticle).toHaveTextContent('Geri alma');
    const revertItem = within(section)
      .getByRole('heading', { level: 3, name: 'Geri alma — update-2' })
      .closest('article')!;
    expect(revertItem).toHaveTextContent('Dosyalar ve paketler güncelleme öncesi durumuna döndürüldü.');

    // update-3: unverified after the fix was reverted.
    const unverifiedHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Paket güncellemesi: update-3 — Güncelleme doğrulanmadı',
    });
    const unverifiedArticle = unverifiedHeading.closest('article')!;
    expect(unverifiedArticle).toHaveTextContent('System.Text.Json 8.0.0 → 8.0.5 (patch)');
    expect(unverifiedArticle).toHaveTextContent('Derleme');
    expect(unverifiedArticle).not.toHaveTextContent('Doğrulandı —');
    expect(unverifiedArticle.textContent ?? '').not.toMatch(/\bDoğrulandı\b/);

    // Update fix: root cause + rerun outcome + expectation flag + revert item.
    const fixHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Güncelleme düzeltmesi: update-fix-1 — geri alındı',
    });
    const fixArticle = fixHeading.closest('article')!;
    expect(fixArticle).toHaveTextContent('AI güncelleme düzeltmesi');
    expect(fixArticle).toHaveTextContent('Kök neden');
    expect(fixArticle).toHaveTextContent(
      'Newtonsoft.Json 13.x, JObject.ToObject<T>() uzantı metodunu kaldırdı.',
    );
    expect(fixArticle).toHaveTextContent('Test beklentisi değişikliği');
    expect(fixArticle).toHaveTextContent('var');
    expect(fixArticle).toHaveTextContent('Yeniden koşu sonucu');
    expect(fixArticle).toHaveTextContent('hâlâ başarısız');
    expect(fixArticle).toHaveTextContent('Geri alma');

    const expectationHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Test beklentisi değişikliği: tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
    });
    const expectationArticle = expectationHeading.closest('article')!;
    expect(expectationArticle).toHaveTextContent('Güncelleme düzeltmesi');
    expect(expectationArticle).toHaveTextContent('kullanıcı onayıyla uygulandı (geri alındı)');

    const revertFixHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Geri alma — update-fix-1',
    });
    expect(revertFixHeading.closest('article')!).toHaveTextContent(
      'Dosyalar önceki haline döndürüldü; güncelleme duruyor.',
    );
  });

  it('keeps the "Paket güncellemeleri" section omitted when the session has no package update', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
    await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' });
    expect(
      screen.queryByRole('heading', { level: 2, name: 'Paket güncellemeleri' }),
    ).not.toBeInTheDocument();

    const preview = await call(mock, 'reports.preview', {
      session_id: '0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21',
    });
    expect(preview.content.summary.omitted_sections).toContain('package_updates');
    expect(preview.content.summary.included_sections).not.toContain('package_updates');
  });
});
