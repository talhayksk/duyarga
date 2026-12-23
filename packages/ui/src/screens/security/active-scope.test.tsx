/**
 * E-14 active tab + E-22 scope and written authorization (UX F4, #11).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import type { Authorization } from '../../ipc/contract';
import {
  activeAuthorizationSavedMessage,
  ACTIVE_SCOPE_CONFIRM_OWNERSHIP,
  ACTIVE_SCOPE_CONFIRM_TERMS,
  ACTIVE_SCOPE_EMPTY_TARGETS_ERROR,
  ACTIVE_SCOPE_HTTP_WARNING,
  ACTIVE_SCOPE_INVALID_ORIGIN_ERROR,
  ACTIVE_SCOPE_INVALID_PREFIX_ERROR,
  ACTIVE_SCOPE_OWNERSHIP_ERROR,
  ACTIVE_SCOPE_REQUIRED_NOTE,
  ACTIVE_SCOPE_TARGETS_NOTE,
  ACTIVE_TAB_INTRO,
} from '../../domain/activeTest';
import { createMock, renderApp, seedReady, setRoute, TEST_NOW, TEST_NOW_DISPLAY } from '../../test/renderApp';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';

async function seedAuthorization(
  mock: ReturnType<typeof createMock>,
  targets = [{ origin: TARGET, path_prefix: '/' }],
): Promise<Authorization> {
  const res = await mock.call({
    id: 'seed-auth',
    method: 'authorization.save',
    params: {
      targets,
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    },
  });
  if ('error' in res) throw new Error(res.error.code);
  return res.result as Authorization;
}

describe('E-14 Güvenlik — Yetkili aktif test sekmesi (E-22)', () => {
  it('deep link ?tab=active shows the intro, the required note and the empty scope form', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/security?tab=active');

    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
    expect(await screen.findByText(ACTIVE_TAB_INTRO)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_SCOPE_TARGETS_NOTE)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_SCOPE_REQUIRED_NOTE)).toBeInTheDocument();
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' }),
    ).toBeInTheDocument();
    // The active tab is selected; the passive tab content is not mounted.
    expect(screen.getByRole('tab', { name: 'Yetkili aktif test' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(screen.queryByText('Bu proje için henüz tarama yapılmadı.')).not.toBeInTheDocument();
    // Written authorization statement + version and both confirmation checkboxes exist.
    expect(screen.getByRole('heading', { level: 3, name: 'Yazılı yetki beyanı' })).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_STATEMENT_VERSION)).toBeInTheDocument();
    expect(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP)).toBeInTheDocument();
    expect(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS)).toBeInTheDocument();
    // No authorization saved yet.
    expect(mock.getState().authorization).toBeNull();
  });

  it('switches tabs via the tab list and keeps the tab in the URL', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(screen.getByRole('tab', { name: 'Yetkili aktif test' }));
    expect(await screen.findByText(ACTIVE_TAB_INTRO)).toBeInTheDocument();
    expect(window.location.hash).toContain('tab=active');
    await user.click(screen.getByRole('tab', { name: 'Pasif tarama' }));
    expect(
      await screen.findByText(/Bu proje için henüz tarama yapılmadı\. Pasif tarama kodu inceler/),
    ).toBeInTheDocument();
    expect(window.location.hash).not.toContain('tab=active');
  });

  it('validates empty targets, invalid origin/prefix and the two required confirmations with alerts and aria-describedby', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });

    // Empty target list (the row has no origin).
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const emptyAlert = await screen.findByText(ACTIVE_SCOPE_EMPTY_TARGETS_ERROR);
    expect(emptyAlert).toHaveAttribute('role', 'alert');
    expect(mock.getState().authorization).toBeNull();

    // Invalid origin.
    const originInput = screen.getByLabelText('Hedef adresi (origin) 1');
    await user.type(originInput, 'not-a-url');
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const invalidAlert = await screen.findByText(ACTIVE_SCOPE_INVALID_ORIGIN_ERROR);
    expect(invalidAlert).toHaveAttribute('role', 'alert');
    expect(originInput).toHaveAttribute('aria-invalid', 'true');
    expect(originInput).toHaveAttribute('aria-describedby', invalidAlert.id);

    // Invalid prefix.
    await user.clear(originInput);
    await user.type(originInput, TARGET);
    const prefixInput = screen.getByLabelText('Yol öneki 1');
    await user.clear(prefixInput);
    await user.type(prefixInput, 'api');
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const prefixAlert = await screen.findByText(ACTIVE_SCOPE_INVALID_PREFIX_ERROR);
    expect(prefixAlert).toHaveAttribute('role', 'alert');
    expect(prefixInput).toHaveAttribute('aria-invalid', 'true');

    // Valid target but confirmations unticked.
    await user.clear(prefixInput);
    await user.type(prefixInput, '/');
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const ownershipAlert = await screen.findByText(ACTIVE_SCOPE_OWNERSHIP_ERROR);
    expect(ownershipAlert).toHaveAttribute('role', 'alert');
    expect(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP)).toHaveAttribute(
      'aria-describedby',
      ownershipAlert.id,
    );
    const termsCheckbox = screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS);
    expect(termsCheckbox).toHaveAttribute('aria-invalid', 'true');
    expect(mock.getState().authorization).toBeNull();
  });

  it('shows the "şifresiz" warning for an http:// target and removes it when switched to https', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });
    const originInput = screen.getByLabelText('Hedef adresi (origin) 1');
    await user.type(originInput, 'http://staging.example.com');
    expect(await screen.findByText(ACTIVE_SCOPE_HTTP_WARNING)).toBeInTheDocument();
    expect(originInput).toHaveAttribute('aria-describedby', expect.stringContaining('-http'));
    await user.clear(originInput);
    await user.type(originInput, 'https://staging.example.com');
    await waitFor(() => expect(screen.queryByText(ACTIVE_SCOPE_HTTP_WARNING)).not.toBeInTheDocument());
  });

  it('adds and removes target rows', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });
    await user.click(screen.getByRole('button', { name: 'Hedef ekle' }));
    expect(screen.getByLabelText('Hedef adresi (origin) 2')).toBeInTheDocument();
    expect(screen.getByLabelText('Yol öneki 2')).toHaveValue('/');
    await user.type(screen.getByLabelText('Hedef adresi (origin) 1'), TARGET);
    await user.click(screen.getByRole('button', { name: 'Kaldır: hedef 2' }));
    expect(screen.getAllByLabelText(/Hedef adresi \(origin\)/)).toHaveLength(1);
    expect(screen.getByLabelText('Hedef adresi (origin) 1')).toHaveValue(TARGET);
  });

  it('saves the authorization, shows the who/when/count confirmation and continues to E-23', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });

    await user.type(screen.getByLabelText('Hedef adresi (origin) 1'), '  https://Staging.Siparis.AnadoluLojistik.com.tr  ');
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP));
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS));
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));

    expect(await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' })).toBeInTheDocument();
    expect(
      await screen.findByText(
        activeAuthorizationSavedMessage('yerel kullanıcı', TEST_NOW.toISOString(), 1),
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(`Yetki kaydedildi: yerel kullanıcı • ${TEST_NOW_DISPLAY} • 1 hedef`),
    ).toBeInTheDocument();
    const saved = mock.getState().authorization!;
    expect(saved.targets).toEqual([{ origin: TARGET, path_prefix: '/' }]);
    expect(saved.statement_version).toBe(ACTIVE_STATEMENT_VERSION);
    expect(saved.accepted_by).toBe('yerel kullanıcı');
    expect(saved.accepted_at).toBe(TEST_NOW.toISOString());
    // The E-23 targets section inherits the saved scope.
    expect(within(screen.getByRole('region', { name: 'Hedefler' })).getByText(TARGET)).toBeInTheDocument();
  });

  it('maps authorization.save errors: INVALID_PARAMS field to the checkbox and OFFLINE to the fixed dictionary copy', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });
    await user.type(screen.getByLabelText('Hedef adresi (origin) 1'), TARGET);
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP));
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS));

    mock.failNext('authorization.save', {
      code: 'INVALID_PARAMS',
      message: 'confirm_ownership must be true',
      details: { field: 'confirm_ownership' },
    });
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const ownershipAlert = await screen.findByText(ACTIVE_SCOPE_OWNERSHIP_ERROR);
    expect(ownershipAlert).toHaveAttribute('role', 'alert');
    expect(screen.queryByText('confirm_ownership must be true')).not.toBeInTheDocument();

    mock.failNext('authorization.save', { code: 'OFFLINE', message: 'network offline' });
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));
    const offlineAlert = await screen.findByRole('alert');
    expect(offlineAlert).toHaveTextContent('Çevrimdışısınız');
    expect(offlineAlert).not.toHaveTextContent('network offline');
    expect(mock.getState().authorization).toBeNull();
  });

  it('shows the saved authorization summary, allows editing the scope with a fresh confirmation and starts a new run', async () => {
    const mock = createMock();
    await seedReady(mock);
    const first = await seedAuthorization(mock);
    const { user } = renderApp(mock, '/security?tab=active');

    expect(await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' })).toBeInTheDocument();
    expect(screen.getByText(`yerel kullanıcı • ${TEST_NOW_DISPLAY} • 1 hedef`)).toBeInTheDocument();
    expect(screen.getByText(TARGET)).toBeInTheDocument();
    expect(screen.getByText('Henüz aktif test çalıştırması yok.')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Kapsamı düzenle' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' })).toBeInTheDocument();
    const originInput = screen.getByLabelText('Hedef adresi (origin) 1');
    expect(originInput).toHaveValue(TARGET);
    // Editing requires the confirmations again (scope change -> renewed written authorization).
    expect(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP)).not.toBeChecked();
    expect(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS)).not.toBeChecked();
    await user.clear(screen.getByLabelText('Yol öneki 1'));
    await user.type(screen.getByLabelText('Yol öneki 1'), '/api');
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP));
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS));
    await user.click(screen.getByRole('button', { name: 'Kaydet ve devam et' }));

    expect(await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' })).toBeInTheDocument();
    const updated = mock.getState().authorization!;
    expect(updated.id).not.toBe(first.id);
    expect(updated.targets).toEqual([{ origin: TARGET, path_prefix: '/api' }]);
    expect(updated.scope_hash).not.toBe(first.scope_hash);
  });

  it('starts a new run from the summary and exposes the inherited passive-scan shortcut (D state)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    await seedAuthorization(mock);
    const { user } = renderApp(mock, '/security?tab=active');

    await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' });
    expect(await screen.findByText(/Son pasif tarama:/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Yeni çalıştırma' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' })).toBeInTheDocument();

    // Back to the active tab then switch to passive via the quick link.
    setRoute('/security?tab=active');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await user.click(await screen.findByRole('button', { name: 'Pasif taramaya dön' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Son tarama' })).toBeInTheDocument();
    expect(window.location.hash).not.toContain('tab=active');
  });

  it('shows a retryable error when authorization.get fails, then recovers', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.failNext('authorization.get', { code: 'DB_ERROR', message: 'database is locked' });
    const { user } = renderApp(mock, '/security?tab=active');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Yerel veritabanı okunamadı veya yazılamadı');
    expect(alert).not.toHaveTextContent('database is locked');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' })).toBeInTheDocument();
  });
});
