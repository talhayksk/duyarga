/**
 * E-27 package update approval + E-28 update result (#19, UX F5 / G8):
 *  - approval dialog: package table (old → new, type), changing dependency
 *    files, major risk block + mandatory acknowledgement
 *    (`confirmations: {major_ack: true}`), steps, reversibility note;
 *    [Vazgeç]/Esc cancels (`approvals.cancel`), APPROVAL_CONTEXT_CHANGED
 *    returns to E-26 with the fixed notice;
 *  - result screen (deep link): live steps + progress (events + 800 ms poll),
 *    verified / verified-build-only / unverified (build, test, skipped) /
 *    failed / cancelled / reverted variants, honest copy (skipped tests are
 *    never "doğrulandı"), diff + file hashes + counters, single [Geri dön]
 *    (`packages.update.revert`) and revert conflict copy.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import { App } from '../../app/App';
import type { EventListener, IpcRequest, Transport } from '../../ipc/contract';
import { MockTransport, type MockPackageUpdateOutcome } from '../../ipc/mock/MockTransport';
import { MOCK_WORKSPACE_FILES } from '../../ipc/mock/fixtures';
import {
  PKG_APPROVAL_TITLE,
  PKG_CONTEXT_CHANGED,
  PKG_REVERTED_MESSAGE,
  PKG_REVERT_CONFLICT,
  PKG_STEPS_LABEL,
} from '../../domain/packages';
import { REPORT_SCREEN_TITLE } from '../../domain/report';
import { createMock, renderApp, seedReady, setRoute } from '../../test/renderApp';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}-${Math.random()}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

const NEWTONSOFT = 'inv-item-dotnet-newtonsoft';

async function refreshInventory(mock: MockTransport): Promise<void> {
  await call(mock, 'packages.inventory.refresh', {});
}

async function prepareUpdate(
  mock: MockTransport,
  args: {
    outcome?: MockPackageUpdateOutcome;
    itemId?: string;
    toVersion?: string;
    approve?: boolean;
    confirmations?: Record<string, boolean>;
  } = {},
): Promise<{ approval_id: string; updateId: string }> {
  await refreshInventory(mock);
  if (args.outcome) mock.queuePackageUpdateOutcome(args.outcome);
  const prepared = await call(mock, 'packages.prepareUpdate', {
    inventory_id: 'inv-1',
    items: [
      {
        inventory_item_id: args.itemId ?? NEWTONSOFT,
        to_version: args.toVersion ?? '13.0.3',
      },
    ],
  });
  if (args.approve !== false) {
    const hasMajor = Boolean(prepared.payload?.has_major);
    const confirmations = args.confirmations ?? (hasMajor ? { major_ack: true } : undefined);
    await call(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
      ...(confirmations ? { confirmations } : {}),
    });
  }
  return { approval_id: prepared.approval_id, updateId: prepared.payload.update_id as string };
}

async function openApprovalDialog(user: ReturnType<typeof renderApp>['user']) {
  await user.click(await screen.findByRole('button', { name: 'Envanteri çıkar' }));
  await screen.findByRole('list', { name: 'Paketler: .NET' });
  await user.click(screen.getByRole('checkbox', { name: 'Newtonsoft.Json güncellemesini seç' }));
  await user.click(screen.getByRole('button', { name: 'Seçilenleri güncelle' }));
  return screen.findByRole('dialog', { name: PKG_APPROVAL_TITLE });
}

describe('E-27 package update approval', () => {
  it('requires the major acknowledgement, sends confirmations {major_ack:true} and starts E-28 live steps', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');

    const dialog = await openApprovalDialog(user);
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const dialogHeading = within(dialog).getByRole('heading', { name: PKG_APPROVAL_TITLE });
    await waitFor(() => expect(dialogHeading).toHaveFocus());
    const approve = within(dialog).getByRole('button', { name: 'Onayla ve güncelle' });
    expect(approve).not.toHaveFocus();
    expect(approve).toBeDisabled();

    await user.click(within(dialog).getByRole('checkbox', { name: 'Majör güncelleme riskini anladım' }));
    expect(approve).toBeEnabled();
    await user.click(approve);

    // Navigated to the deep-linkable E-28 result screen while the update runs.
    expect(await screen.findByRole('heading', { level: 1, name: 'Güncelleme sonucu' })).toBeInTheDocument();
    await waitFor(() => expect(window.location.hash).toContain('/security/packages/updates/update-1'));
    const heading = await screen.findByTestId('pkg-result-heading');
    expect(heading).toHaveTextContent('Güncelleme uygulanıyor…');
    expect(screen.getByTestId('pkg-running-line')).toHaveTextContent('Güncelleme uygulanıyor…');

    const stepsList = screen.getByRole('list', { name: PKG_STEPS_LABEL });
    const steps = within(stepsList).getAllByTestId('pkg-step');
    expect(steps).toHaveLength(5);
    expect(steps[0]).toHaveTextContent('Geri dönüş noktası — sürüyor');
    expect(steps[0]).toHaveAttribute('aria-current', 'step');
    expect(steps[1]).toHaveTextContent('Bağımlılık dosyaları — bekliyor');
    expect(steps[2]).toHaveTextContent('Geri yükleme — bekliyor');
    expect(steps[3]).toHaveTextContent('Derleme — bekliyor');
    expect(steps[4]).toHaveTextContent('Mevcut testler — bekliyor');
    const progress = screen.getByRole('progressbar', { name: 'Güncelleme ilerlemesi' });
    expect(progress).toHaveAttribute('aria-valuetext', '0/5 adım tamamlandı');

    // One live frame (evt.packages.updated invalidation).
    mock.advancePackageUpdate();
    await waitFor(() =>
      expect(screen.getByTestId('pkg-progress')).toHaveAttribute('aria-valuetext', '1/5 adım tamamlandı'),
    );
    expect(within(stepsList).getAllByTestId('pkg-step')[1]).toHaveTextContent(
      'Bağımlılık dosyaları — sürüyor',
    );

    mock.advancePackageUpdateAll();
    await waitFor(() =>
      expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Doğrulandı'),
    );
    expect(screen.getByTestId('pkg-result-message')).toHaveTextContent(
      'Doğrulandı — derleme başarılı; 38 test geçti, 0 kaldı, 0 atlandı.',
    );
    expect(screen.getByTestId('pkg-progress')).toHaveAttribute('aria-valuetext', '5/5 adım tamamlandı');
    expect(screen.getByTestId('pkg-test-summary')).toHaveTextContent('Geçti 38 · Kaldı 0 · Atlandı 0');
    expect(screen.queryByTestId('pkg-test-skipped-note')).toBeNull();
    expect(screen.getByRole('button', { name: 'Rapora dön' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Geri dön (güncelleme öncesine)' })).toBeInTheDocument();

    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('verified');
    expect(update.has_major).toBe(true);
  });

  it('[Vazgeç] cancels the pending approval and leaves files untouched', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await openApprovalDialog(user);

    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(window.location.hash).toContain('tab=packages');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('cancelled');
    const approval = await call(mock, 'approvals.get', { approval_id: 'approval-1' });
    expect(approval.status).toBe('cancelled');
    expect(mock.getMockFile('src/Siparis.Api/Services/OrderImportService.cs')).toBe(
      MOCK_WORKSPACE_FILES['src/Siparis.Api/Services/OrderImportService.cs'],
    );
  });

  it('Esc dismisses the approval dialog as [Vazgeç] (approval cancelled)', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await openApprovalDialog(user);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const approval = await call(mock, 'approvals.get', { approval_id: 'approval-1' });
    expect(approval.status).toBe('cancelled');
  });

  it('APPROVAL_CONTEXT_CHANGED closes E-27, refreshes the inventory and shows the fixed notice', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    const dialog = await openApprovalDialog(user);
    mock.queuePackageContextChange();

    await user.click(within(dialog).getByRole('checkbox', { name: 'Majör güncelleme riskini anladım' }));
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve güncelle' }));

    const notice = await screen.findByTestId('pkg-notice');
    expect(notice).toHaveAttribute('role', 'alert');
    expect(notice).toHaveTextContent(PKG_CONTEXT_CHANGED);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(window.location.hash).toContain('tab=packages');
    // Inventory refreshed after the context change.
    await screen.findByRole('tablist', { name: 'Paket ekosistemleri' });
    expect(screen.getByTestId('pkg-counts')).toHaveTextContent('4 paket · 1 açıklı · 4 güncellenebilir');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('cancelled');
  });

  it('a patch-only update shows no major risk block and approves without an acknowledgement', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: 'Envanteri çıkar' }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });
    await user.click(screen.getByRole('checkbox', { name: 'Microsoft.Data.SqlClient güncellemesini seç' }));
    await user.click(screen.getByRole('button', { name: 'Seçilenleri güncelle' }));

    const dialog = await screen.findByRole('dialog', { name: PKG_APPROVAL_TITLE });
    expect(within(dialog).queryByTestId('pkg-major-block')).toBeNull();
    expect(within(dialog).getByTestId('pkg-approval-packages')).toHaveTextContent(
      'Microsoft.Data.SqlClient 5.1.1 → 5.1.6 patch',
    );
    const approve = within(dialog).getByRole('button', { name: 'Onayla ve güncelle' });
    expect(approve).toBeEnabled();
    await user.click(approve);
    await waitFor(() => expect(window.location.hash).toContain('/security/packages/updates/update-1'));
    expect(await screen.findByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme uygulanıyor…');
  });
});

describe('E-28 package update result (deep link)', () => {
  it('verified: live result, steps, progress, diff (spoken words), files, packages and counters', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'verified' });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    await screen.findByRole('heading', { level: 1, name: 'Güncelleme sonucu' });
    const heading = await screen.findByTestId('pkg-result-heading');
    expect(heading).toHaveTextContent('Doğrulandı');
    await waitFor(() => expect(heading).toHaveFocus());
    expect(screen.getByTestId('pkg-result-message')).toHaveTextContent(
      'Doğrulandı — derleme başarılı; 38 test geçti, 0 kaldı, 0 atlandı.',
    );
    expect(screen.getByTestId('pkg-build-status')).toHaveTextContent('Derleme: Derleme başarılı');
    expect(screen.queryByTestId('pkg-unverified-banner')).toBeNull();

    const steps = within(screen.getByTestId('pkg-steps')).getAllByTestId('pkg-step');
    expect(steps.map((step) => step.getAttribute('data-status'))).toEqual([
      'done',
      'done',
      'done',
      'done',
      'done',
    ]);
    expect(steps[0]).toHaveTextContent('Geri dönüş noktası — tamamlandı');
    expect(steps[4]).toHaveTextContent('Mevcut testler — tamamlandı');
    expect(screen.getByTestId('pkg-progress')).toHaveAttribute('aria-valuenow', '5');
    expect(screen.getByTestId('pkg-progress')).toHaveAttribute('aria-valuetext', '5/5 adım tamamlandı');

    const items = screen.getByTestId('pkg-update-items');
    expect(items).toHaveTextContent('Newtonsoft.Json');
    expect(items).toHaveTextContent('12.0.3 → 13.0.3');
    expect(items).toHaveTextContent('major');

    const files = screen.getByTestId('pkg-files');
    expect(files).toHaveTextContent('src/Siparis.Api/Siparis.Api.csproj');
    expect(files).toHaveTextContent('önce:');
    expect(files).toHaveTextContent('sonra:');

    expect(screen.getByTestId('pkg-test-summary')).toHaveTextContent('Geçti 38 · Kaldı 0 · Atlandı 0');
    expect(screen.queryByTestId('pkg-test-skipped-note')).toBeNull();

    const diff = screen.getByTestId('pkg-diff');
    expect(within(diff).getByTestId('diff-viewer')).toBeInTheDocument();
    expect(within(diff).getAllByText('Eklendi:').length).toBeGreaterThan(0);
    expect(within(diff).getAllByText('Çıkarıldı:').length).toBeGreaterThan(0);
    expect(diff).toHaveTextContent('<PackageReference Include="Newtonsoft.Json" Version="13.0.3" />');
    expect(diff).toHaveTextContent('<PackageReference Include="Newtonsoft.Json" Version="12.0.3" />');
  });

  it('verified without tests: "Doğrulandı (yalnız derleme)" note', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'verified_no_tests' });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-result-message')).toHaveTextContent(
      'Doğrulandı (yalnız derleme) — bu projede test bulunamadı.',
    );
    expect(screen.getByTestId('pkg-test-summary')).toHaveTextContent('Geçti 0 · Kaldı 0 · Atlandı 0');
    expect(within(screen.getByTestId('pkg-steps')).getAllByTestId('pkg-step')[4]).toHaveTextContent(
      'Mevcut testler — atlandı',
    );
  });

  it('unverified (build): never says "Doğrulandı", shows reason, error details, guidance, [Geri dön] and AI invite when AI is not connected', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'unverified_build' });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    const banner = await screen.findByTestId('pkg-unverified-banner');
    expect(banner).toHaveAttribute('role', 'alert');
    expect(banner).toHaveTextContent('Güncelleme doğrulanmadı');
    expect(banner).toHaveTextContent('Derleme başarısız');
    expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme doğrulanmadı');
    expect(document.body.textContent ?? '').not.toMatch(/Doğrulandı/);

    expect(screen.getByTestId('pkg-build-status')).toHaveTextContent('Derleme: Derleme başarısız');
    const errorDetails = screen.getByTestId('pkg-error-details');
    expect(errorDetails.querySelector('summary')).toHaveTextContent('Hata ayrıntısı');
    expect(errorDetails).toHaveTextContent("OrderService.cs(41): 'JObject' türünde 'ToObject' üyesi bulunamadı.");
    expect(screen.getByTestId('pkg-guidance')).toHaveTextContent('Yönlendirme');
    expect(screen.getByTestId('pkg-guidance')).toHaveTextContent('Newtonsoft.Json 13.x');

    expect(screen.getByRole('button', { name: 'Geri dön (güncelleme öncesine)' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'AI ile hatayı çöz' })).toBeNull();
    const invite = screen.getByTestId('pkg-ai-invite');
    expect(within(invite).getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
  });

  it('unverified (failed tests): build succeeded, test counters shown, not verified', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'unverified_test' });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-unverified-message')).toHaveTextContent(
      'Derleme başarılı; testler: 36 geçti, 2 kaldı.',
    );
    expect(screen.getByTestId('pkg-build-status')).toHaveTextContent('Derleme: Derleme başarılı');
    expect(screen.getByTestId('pkg-test-summary')).toHaveTextContent('Geçti 36 · Kaldı 2 · Atlandı 0');
    expect(screen.queryByTestId('pkg-test-skipped-note')).toBeNull();
    expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme doğrulanmadı');
    expect(document.body.textContent ?? '').not.toMatch(/Doğrulandı/);
  });

  it('unverified (skipped tests): "Atlanan testler geçti sayılmaz" and never verified (K4)', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'unverified_skipped' });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    const banner = await screen.findByTestId('pkg-unverified-banner');
    expect(banner).toHaveTextContent('Güncelleme doğrulanmadı — atlanan testler geçti sayılmaz');
    expect(banner).toHaveTextContent('Atlanan testler geçti sayılmaz.');
    expect(screen.getByTestId('pkg-test-summary')).toHaveTextContent('Geçti 38 · Kaldı 0 · Atlandı 2');
    expect(screen.getByTestId('pkg-test-skipped-note')).toHaveTextContent('Atlanan testler geçti sayılmaz.');
    expect(document.body.textContent ?? '').not.toMatch(/Doğrulandı/);
  });

  it('failed: honest copy, snapshot-based [Geri dön] and [Yeniden dene] back to E-26', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'failed' });
    mock.advancePackageUpdateAll();
    const { user } = renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme tamamlanamadı');
    expect(screen.getByTestId('pkg-error-details')).toHaveTextContent(
      'Paketler geri yüklenemedi (paket kaynağına ulaşılamadı).',
    );
    expect(screen.getByRole('button', { name: 'Geri dön (güncelleme öncesine)' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    expect(window.location.hash).toContain('tab=packages');
  });

  it('cancelled: honest copy and a retry action', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'cancelled' });
    mock.advancePackageUpdateAll();
    const { user } = renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme iptal edildi');
    expect(screen.getByTestId('pkg-result-message')).toHaveTextContent(
      'Güncelleme iptal edildi; dosyalar ve paketler değişmedi.',
    );
    expect(screen.queryByRole('button', { name: 'Geri dön (güncelleme öncesine)' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
  });

  it('[Geri dön (güncelleme öncesine)] reverts without an approval dialog and shows the reverted state', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'unverified_build' });
    mock.advancePackageUpdateAll();
    const { user } = renderApp(mock, '/security/packages/updates/update-1');

    await user.click(await screen.findByRole('button', { name: 'Geri dön (güncelleme öncesine)' }));
    await waitFor(() =>
      expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Geri alındı'),
    );
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('pkg-result-message')).toHaveTextContent(PKG_REVERTED_MESSAGE);
    expect(screen.getByRole('button', { name: 'Envantere dön' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rapora dön' })).toBeInTheDocument();
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('reverted');
  });

  it('UPDATE_REVERT_CONFLICT shows "Geri alınamaz: dosya güncellemeden sonra değiştirilmiş." and keeps the state', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'unverified_build' });
    mock.advancePackageUpdateAll();
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    mock.queuePackageRevertConflict();

    await user.click(await screen.findByRole('button', { name: 'Geri dön (güncelleme öncesine)' }));
    const alert = await screen.findByTestId('pkg-revert-error');
    expect(alert).toHaveTextContent(PKG_REVERT_CONFLICT);
    expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme doğrulanmadı');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('unverified');
  });

  it('[Rapora dön] opens the evidence report (E-12)', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'verified' });
    mock.advancePackageUpdateAll();
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    await user.click(await screen.findByRole('button', { name: 'Rapora dön' }));
    expect(await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE })).toBeInTheDocument();
  });

  it('unknown update id shows UPDATE_NOT_FOUND and a way back to the inventory', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-404');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Güncelleme kaydı bulunamadı.');
    await user.click(within(alert).getByRole('button', { name: 'Envantere dön' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    expect(window.location.hash).toContain('tab=packages');
  });

  it('polls packages.update.get (~800 ms) while the update is running even without events', async () => {
    const mock = createMock();
    await seedReady(mock);
    await prepareUpdate(mock, { outcome: 'verified' });

    // Transport that drops core events so only the polling loop can refresh.
    const silent: Transport = {
      call: (request: IpcRequest) => mock.call(request),
      subscribe: (_listener: EventListener) => () => undefined,
    };
    setRoute('/security/packages/updates/update-1');
    render(<App transport={silent} />);

    expect(await screen.findByTestId('pkg-result-heading')).toHaveTextContent(
      'Güncelleme uygulanıyor…',
    );
    mock.advancePackageUpdateAll();
    await waitFor(
      () =>
        expect(screen.getByTestId('pkg-result-message')).toHaveTextContent(
          'Doğrulandı — derleme başarılı; 38 test geçti, 0 kaldı, 0 atlandı.',
        ),
      { timeout: 3000 },
    );
  });
});
