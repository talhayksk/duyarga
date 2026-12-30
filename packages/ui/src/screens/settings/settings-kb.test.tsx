import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import {
  createMock,
  renderApp,
  seedReady,
  setOffline,
  TEST_NOW_DISPLAY,
} from '../../test/renderApp';
import { EVENTS } from '../../ipc/contract';
import {
  KB_OFFLINE_UPDATE_MESSAGE,
  KB_RULEPACK_VERIFY_NOTE,
  KB_SINGLE_DIRECTION_NOTE,
  KB_UPDATING_MESSAGE,
  kbBundledSeedMessage,
  kbErrorHeadline,
  kbLastGoodLine,
} from '../../ipc/adapters';
import {
  KB_SOURCE_LABEL,
  KB_SNAPSHOT_VERSION,
  KB_UPDATED_SOURCE_LABEL,
  KB_UPDATED_VERSION,
} from '../../ipc/mock/fixtures';

const SEED_VERSION_LINE = `Bilgi tabanı ${KB_SNAPSHOT_VERSION} • 21.12.2026 • Kaynak: ${KB_SOURCE_LABEL}`;
const UPDATED_VERSION_LINE = `Bilgi tabanı ${KB_UPDATED_VERSION} • 22.12.2026 • Kaynak: ${KB_UPDATED_SOURCE_LABEL}`;
const SEED_FACTS = { version: KB_SNAPSHOT_VERSION, date: '21.12.2026', source: KB_SOURCE_LABEL };
const UPDATED_FACTS = {
  version: KB_UPDATED_VERSION,
  date: '22.12.2026',
  source: KB_UPDATED_SOURCE_LABEL,
};

/** #38 UX-21: E-08 shows version facts once in a definition list. */
function expectKbFacts(card: HTMLElement, facts: { version: string; date: string; source: string }) {
  expect(within(card).getAllByText('Bilgi tabanı sürümü')).toHaveLength(1);
  expect(within(card).getByText('Bilgi tabanı sürümü')).toBeInTheDocument();
  expect(within(card).getByText(facts.version)).toBeInTheDocument();
  expect(within(card).getByText('Bilgi tabanı tarihi')).toBeInTheDocument();
  expect(within(card).getByText(facts.date)).toBeInTheDocument();
  expect(within(card).getByText('Kaynağı')).toBeInTheDocument();
  expect(within(card).getByText(facts.source)).toBeInTheDocument();
}
const KB_NETWORK_MESSAGE =
  'Bilgi tabanı güncellenemedi (kaynak sunucuya ulaşılamadı). Son başarılı sürüm kullanılmaya devam ediyor.';
const SIGNATURE_MESSAGE =
  'Kural paketi doğrulanamadı (imza uyuşmuyor); reddedildi. Son başarılı sürüm korunuyor.';

async function openKbSettings() {
  const mock = createMock();
  await seedReady(mock);
  const rendered = renderApp(mock, '/settings/kb');
  await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' });
  return { mock, ...rendered };
}

async function clickUpdateAndSettle(
  user: ReturnType<typeof renderApp>['user'],
  mock: ReturnType<typeof createMock>,
) {
  await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
  expect(await screen.findByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
  await act(async () => {
    mock.advanceKbUpdate();
  });
}

describe('settings area navigation (Gizlilik · Bilgi tabanı)', () => {
  it('shows settings section tabs, keeps the current one marked and switches between E-06 and E-08', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/settings');
    // `/settings` redirects to Gizlilik (E-06).
    expect(await screen.findByRole('heading', { level: 2, name: 'Gizlilik' })).toBeInTheDocument();

    const nav = screen.getByRole('navigation', { name: 'Ayarlar bölümleri' });
    expect(within(nav).getByRole('link', { name: 'Gizlilik' })).toHaveAttribute('aria-current', 'page');
    expect(within(nav).getByRole('link', { name: 'Bilgi tabanı' })).not.toHaveAttribute('aria-current');

    expect(within(nav).getByRole('link', { name: 'AI' })).toBeInTheDocument();
    for (const label of ['Genel ve veriler']) {
      const disabled = within(nav).getByText(label).closest('[aria-disabled="true"]');
      expect(disabled, label).not.toBeNull();
      expect(disabled!.textContent).toContain('yakında');
      expect(within(nav).queryByRole('link', { name: label })).not.toBeInTheDocument();
    }

    await user.click(within(nav).getByRole('link', { name: 'Bilgi tabanı' }));
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' }),
    ).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Bilgi tabanı' })).toHaveAttribute(
      'aria-current',
      'page',
    );

    await user.click(within(nav).getByRole('link', { name: 'Gizlilik' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Gizlilik' })).toBeInTheDocument();
    // The sidebar "Ayarlar" link stays active across the settings area.
    expect(screen.getByRole('link', { name: 'Ayarlar' })).toHaveAttribute('aria-current', 'page');
  });
});

describe('E-08 Bilgi tabanı ve kural paketleri — fresh bundled-seed state', () => {
  it('renders version, source, last successful update, rule packs, toggle, actions, history and notes', async () => {
    const { mock } = await openKbSettings();

    const card = screen
      .getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' })
      .closest('section')!;
    // B-31 bundled-seed state
    expect(within(card).getByText(kbBundledSeedMessage(KB_SNAPSHOT_VERSION))).toBeInTheDocument();
    expectKbFacts(card, SEED_FACTS);
    const packs = within(card).getByRole('list', { name: 'Kural paketleri' });
    expect(within(packs).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      '.NET 2026.12.2 (14 kural)',
      'Angular 2026.12.2 (5 kural)',
    ]);
    expect(within(card).getByText('Son başarılı güncelleme')).toBeInTheDocument();
    expect(within(card).getByText('21.12.2026 18:00 (gömülü başlangıç)')).toBeInTheDocument();

    // Accessible auto-update toggle (default on) with an explicit description.
    const toggle = screen.getByLabelText('Otomatik güncelleme');
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAttribute('aria-describedby', 'auto-update-kb-desc');
    expect(screen.getByText(/Açıkken bilgi tabanı ve kural paketleri günde bir otomatik güncellenir/)).toBeInTheDocument();

    expect(screen.getByRole('button', { name: 'Şimdi güncelle' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Denetle' })).toBeEnabled();

    expect(
      await screen.findByText('Henüz güncelleme kaydı yok.'),
    ).toBeInTheDocument();
    expect(screen.getByText(KB_SINGLE_DIRECTION_NOTE)).toBeInTheDocument();
    expect(screen.getByText(KB_RULEPACK_VERIFY_NOTE)).toBeInTheDocument();
    expect(screen.getByText('Kayıtlar: 2 danışma kaydı, 0 CISA KEV, 1 EPSS kaydı.')).toBeInTheDocument();

    // Top status bar mirrors the active KB version; no error banner on a healthy state.
    expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_SNAPSHOT_VERSION}`);
    expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument();

    // No update request was sent by just opening the screen.
    expect(mock.getState().kbUpdating).toBe(false);
    expect(mock.getState().kbHistory).toHaveLength(0);
  });
});

describe('E-08 auto-update toggle (settings.get / settings.set)', () => {
  it('persists auto_update_kb via settings.set, announces the change and survives a relaunch', async () => {
    const { mock, user, unmount } = await openKbSettings();
    const toggle = screen.getByLabelText('Otomatik güncelleme');

    await user.click(toggle);
    await waitFor(() => expect(screen.getByLabelText('Otomatik güncelleme')).not.toBeChecked());
    expect(mock.getState().settings.auto_update_kb).toBe(false);
    expect(screen.getByText('Otomatik güncelleme kapalı.')).toHaveAttribute('role', 'status');
    unmount();

    // Relaunch against the same backend state: the toggle stays off.
    renderApp(mock, '/settings/kb');
    await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' });
    await waitFor(() => expect(screen.getByLabelText('Otomatik güncelleme')).not.toBeChecked());
  });

  it('turns auto-update back on and announces it', async () => {
    const mock = createMock();
    await seedReady(mock);
    await mock.call({ id: 's1', method: 'settings.set', params: { key: 'auto_update_kb', value: false } });
    const { user } = renderApp(mock, '/settings/kb');
    await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' });
    await waitFor(() => expect(screen.getByLabelText('Otomatik güncelleme')).not.toBeChecked());

    await user.click(screen.getByLabelText('Otomatik güncelleme'));
    await waitFor(() => expect(screen.getByLabelText('Otomatik güncelleme')).toBeChecked());
    expect(mock.getState().settings.auto_update_kb).toBe(true);
    expect(screen.getByText('Otomatik güncelleme açık.')).toHaveAttribute('role', 'status');
  });

  it('keeps the previous value and explains the failure when settings.set fails', async () => {
    const { mock, user } = await openKbSettings();
    mock.failNext('settings.set', { code: 'DB_WRITE_FAILED', message: 'disk full' });

    await user.click(screen.getByLabelText('Otomatik güncelleme'));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Ayar kaydedilemedi.');
    expect(alert).toHaveTextContent(
      'Kayıt yazılamadı (disk dolu veya klasör izni yok). Diskte yer açıp yeniden deneyin.',
    );
    expect(alert.textContent).not.toContain('disk full');
    expect(screen.getByLabelText('Otomatik güncelleme')).toBeChecked();
    expect(mock.getState().settings.auto_update_kb).toBe(true);
  });
});

describe('E-08 [Şimdi güncelle] (kb.updateNow)', () => {
  it('shows the staged updating state, then success with the new version, rule packs, history and notice', async () => {
    const { mock, user } = await openKbSettings();
    const card = () =>
      screen.getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' }).closest('section')!;

    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));

    // Updating: fixed copy in the card, button disabled and relabelled, backend update in flight.
    expect(await screen.findByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Güncelleniyor…' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Denetle' })).toBeDisabled();
    expect(mock.getState().kbUpdating).toBe(true);
    expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı güncelleniyor…');

    await act(async () => {
      mock.advanceKbUpdate();
    });

    expect(await screen.findByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`)).toHaveAttribute(
      'role',
      'status',
    );
    await waitFor(() => expect(within(card()).getByText('Güncel')).toBeInTheDocument());
    expectKbFacts(card(), UPDATED_FACTS);
    const packs = within(card()).getByRole('list', { name: 'Kural paketleri' });
    expect(within(packs).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      '.NET 2026.12.3 (15 kural)',
      'Angular 2026.12.3 (6 kural)',
    ]);
    expect(within(card()).getByText('Son başarılı güncelleme')).toBeInTheDocument();
    expect(within(card()).getByText(`${TEST_NOW_DISPLAY} (indirilen anlık görüntü)`)).toBeInTheDocument();

    // History lists the KB and rule-pack rows (newest first) with time, kind, from → to and status.
    const history = await screen.findByRole('list', { name: 'Güncelleme geçmişi' });
    expect(within(history).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      `${TEST_NOW_DISPLAY} • Bilgi tabanı • 2026.12.21 → 2026.12.22 • başarılı`,
      `${TEST_NOW_DISPLAY} • Kural paketi • .NET 2026.12.2, Angular 2026.12.2 → .NET 2026.12.3, Angular 2026.12.3 • başarılı`,
    ]);
    expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_UPDATED_VERSION}`);
    expect(mock.getState().kb.active_version).toBe(KB_UPDATED_VERSION);
    expect(mock.getState().kb.state).toBe('up_to_date');
    expect(mock.getState().kb.last_error_code).toBeNull();
    expect(mock.getState().kbHistory).toHaveLength(2);
    expect(mock.getState().kbHistory[0]).toMatchObject({
      kind: 'kb',
      status: 'succeeded',
      from_version: '2026.12.21',
      to_version: '2026.12.22',
      error_code: null,
    });
    expect(mock.getState().kbHistory[1]).toMatchObject({
      kind: 'rule_pack',
      status: 'succeeded',
      from_version: 'angular_ts=2026.12.2,dotnet_csharp=2026.12.2',
      to_version: 'angular_ts=2026.12.3,dotnet_csharp=2026.12.3',
    });

    // A second update when already current records no_update rows with the "güncel" notice.
    await clickUpdateAndSettle(user, mock);
    expect(
      await screen.findByText(`Bilgi tabanı güncel: ${KB_UPDATED_VERSION}`),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(within(history).getAllByRole('listitem')).toHaveLength(4),
    );
    expect(within(history).getAllByRole('listitem').slice(0, 2).map((li) => li.textContent)).toEqual([
      `${TEST_NOW_DISPLAY} • Bilgi tabanı • 2026.12.22 → — • güncelleme yok`,
      `${TEST_NOW_DISPLAY} • Kural paketi • .NET 2026.12.3, Angular 2026.12.3 → — • güncelleme yok`,
    ]);
    expect(mock.getState().kbHistory[0]).toMatchObject({
      kind: 'kb',
      status: 'no_update',
      to_version: null,
    });
  });

  it('on KB_NETWORK keeps the last good version, shows the fixed error, records the failed run and recovers on retry', async () => {
    const { mock, user } = await openKbSettings();
    mock.queueKbUpdateFailure({
      code: 'KB_NETWORK',
      message: 'kb download failed: network unreachable',
    });

    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
    expect(await screen.findByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
    await act(async () => {
      mock.advanceKbUpdate();
    });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(KB_NETWORK_MESSAGE);
    expect(alert).toHaveTextContent(kbLastGoodLine('2026.12.21'));
    expect(alert.textContent).not.toContain('network unreachable');

    // The last good snapshot is kept (version, rule packs, scans keep working).
    const card = screen
      .getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' })
      .closest('section')!;
    expect(within(card).getByText(kbErrorHeadline('2026.12.21'))).toBeInTheDocument();
    expect(within(card).getByText(KB_NETWORK_MESSAGE)).toBeInTheDocument();
    expectKbFacts(card, SEED_FACTS);
    expect(mock.getState().kb.active_version).toBe('2026.12.21');
    expect(screen.queryByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`)).not.toBeInTheDocument();

    // Failed kb + rule-pack runs in history; runtime state persisted as error.
    const history = await screen.findByRole('list', { name: 'Güncelleme geçmişi' });
    await waitFor(() => expect(within(history).getAllByRole('listitem')).toHaveLength(2));
    expect(within(history).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      `${TEST_NOW_DISPLAY} • Bilgi tabanı • 2026.12.21 → — • başarısız`,
      `${TEST_NOW_DISPLAY} • Kural paketi • .NET 2026.12.2, Angular 2026.12.2 → — • başarısız`,
    ]);
    expect(mock.getState().kbHistory[0]).toMatchObject({
      kind: 'kb',
      status: 'failed',
      error_code: 'KB_NETWORK',
      to_version: null,
    });
    expect(mock.getState().kb.state).toBe('error');
    expect(mock.getState().kb.last_error_code).toBe('KB_NETWORK');
    expect(screen.getByTestId('kb-status')).toHaveTextContent(kbErrorHeadline('2026.12.21'));

    // [Yeniden dene] retries the update and recovers.
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
    await act(async () => {
      mock.advanceKbUpdate();
    });
    expect(
      await screen.findByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`),
    ).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
    expect(
      await within(card).findByText(UPDATED_FACTS.version),
    ).toBeInTheDocument();
    expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_UPDATED_VERSION}`);
    await waitFor(() => expect(within(history).getAllByRole('listitem')).toHaveLength(4));
    expect(within(history).getAllByRole('listitem')[0]?.textContent).toBe(
      `${TEST_NOW_DISPLAY} • Bilgi tabanı • 2026.12.21 → 2026.12.22 • başarılı`,
    );
  });

  it('rejects an unsigned rule pack with the fixed signature copy and keeps the last good version', async () => {
    const { mock, user } = await openKbSettings();
    mock.queueKbUpdateFailure({
      code: 'RULE_PACK_BAD_SIGNATURE',
      message: 'rule pack signature mismatch: ed25519 verify failed',
    });

    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
    await screen.findByText(KB_UPDATING_MESSAGE);
    await act(async () => {
      mock.advanceKbUpdate();
    });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(SIGNATURE_MESSAGE);
    expect(alert).toHaveTextContent(kbLastGoodLine('2026.12.21'));
    expect(alert.textContent).not.toContain('ed25519');

    const card = screen
      .getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' })
      .closest('section')!;
    expect(within(card).getByText(kbErrorHeadline('2026.12.21'))).toBeInTheDocument();
    expect(within(card).getByText(SIGNATURE_MESSAGE)).toBeInTheDocument();
    expect(mock.getState().kb.active_version).toBe('2026.12.21');
    expect(mock.getState().kb.rule_packs.map((p) => p.version)).toEqual(['2026.12.2', '2026.12.2']);
    expect(screen.getByTestId('kb-status')).toHaveTextContent(kbErrorHeadline('2026.12.21'));
  });

  it('when offline, shows the offline notice, disables both actions with the visible reason and sends no request', async () => {
    setOffline(true);
    const { mock, user } = await openKbSettings();

    const notice = screen.getByText(KB_OFFLINE_UPDATE_MESSAGE);
    expect(notice).toHaveAttribute('role', 'status');
    expect(notice).toHaveAttribute('id', 'kb-offline-reason');

    const updateBtn = screen.getByRole('button', { name: 'Şimdi güncelle' });
    const checkBtn = screen.getByRole('button', { name: 'Denetle' });
    expect(updateBtn).toBeDisabled();
    expect(updateBtn).toHaveAttribute('aria-describedby', 'kb-offline-reason');
    expect(checkBtn).toBeDisabled();
    expect(checkBtn).toHaveAttribute('aria-describedby', 'kb-offline-reason');

    const card = screen
      .getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' })
      .closest('section')!;
    expect(
      within(card).getByText('Çevrimdışı: son kayıtlı bilgi tabanı (2026.12.21) kullanılacak.'),
    ).toBeInTheDocument();

    // Disabled buttons cannot trigger an update.
    await user.click(updateBtn);
    expect(mock.getState().kbUpdating).toBe(false);
    expect(mock.getState().kbHistory).toHaveLength(0);
  });

  it('maps an OFFLINE update error to the offline notice without an error detail', async () => {
    const { mock, user } = await openKbSettings();
    mock.queueKbUpdateFailure({ code: 'OFFLINE', message: 'network is unreachable' });

    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
    await screen.findByText(KB_UPDATING_MESSAGE);
    await act(async () => {
      mock.advanceKbUpdate();
    });

    const notice = await screen.findByText(KB_OFFLINE_UPDATE_MESSAGE);
    expect(notice).toHaveAttribute('role', 'status');
    expect(screen.queryByText('network is unreachable')).not.toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    const card = screen
      .getByRole('heading', { level: 2, name: 'Bilgi tabanı durumu' })
      .closest('section')!;
    expect(
      within(card).getByText('Çevrimdışı: son kayıtlı bilgi tabanı (2026.12.21) kullanılacak.'),
    ).toBeInTheDocument();
    expect(mock.getState().kb.active_version).toBe('2026.12.21');
    expect(mock.getState().kb.state).toBe('offline');
    expect(mock.getState().kbHistory[0]).toMatchObject({
      kind: 'kb',
      status: 'offline',
      error_code: 'OFFLINE',
    });
  });
});

describe('E-08 [Denetle] (kb.checkNow)', () => {
  it('reports an available update, then "güncel" once the update is applied', async () => {
    const { mock, user } = await openKbSettings();

    await user.click(screen.getByRole('button', { name: 'Denetle' }));
    expect(await screen.findByText(`Güncelleme var: ${KB_UPDATED_VERSION}`)).toHaveAttribute(
      'role',
      'status',
    );

    await clickUpdateAndSettle(user, mock);
    await screen.findByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`);

    await user.click(screen.getByRole('button', { name: 'Denetle' }));
    expect(
      await screen.findByText(`Bilgi tabanı güncel: ${KB_UPDATED_VERSION}`),
    ).toHaveAttribute('role', 'status');
  });

  it('shows the mapped error when the check fails (English diagnostic hidden)', async () => {
    const { mock, user } = await openKbSettings();
    mock.failNext('kb.checkNow', { code: 'KB_NETWORK', message: 'dns lookup failed' });

    await user.click(screen.getByRole('button', { name: 'Denetle' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(KB_NETWORK_MESSAGE);
    expect(alert.textContent).not.toContain('dns lookup failed');
  });
});

describe('B-12 global KB error banner + top status bar', () => {
  it('appears on every shell screen after a failure, does not steal focus, is closable while the status bar keeps the summary, and disappears after recovery', async () => {
    const { mock, user } = await openKbSettings();
    mock.queueKbUpdateFailure({ code: 'KB_NETWORK', message: 'offline' });
    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
    await screen.findByText(KB_UPDATING_MESSAGE);
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await screen.findByRole('alert');

    // Navigate to the dashboard: the banner is global (shell layout).
    await user.click(screen.getByRole('link', { name: 'Panel' }));
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const banner = screen.getByTestId('kb-banner');
    expect(banner).toHaveAttribute('role', 'status');
    expect(banner).toHaveTextContent(kbErrorHeadline('2026.12.21'));
    expect(within(banner).getByRole('button', { name: 'Bilgi tabanına git' })).toBeInTheDocument();
    expect(within(banner).getByRole('button', { name: 'Yeniden dene' })).toBeInTheDocument();
    expect(within(banner).getByRole('button', { name: 'Kapat' })).toBeInTheDocument();
    // The status banner is polite and never grabs focus.
    expect(banner.contains(document.activeElement)).toBe(false);
    expect(screen.getByTestId('kb-status')).toHaveTextContent(kbErrorHeadline('2026.12.21'));

    // Closable: banner disappears, the status bar keeps the summary.
    await user.click(within(banner).getByRole('button', { name: 'Kapat' }));
    expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument();
    expect(screen.getByTestId('kb-status')).toHaveTextContent(kbErrorHeadline('2026.12.21'));

    // E-08 still shows the persistent error box; retry recovers.
    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    await screen.findByRole('heading', { level: 2, name: 'Gizlilik' });
    await user.click(screen.getByRole('link', { name: 'Bilgi tabanı' }));
    await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' });
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(KB_NETWORK_MESSAGE);
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByText(KB_UPDATING_MESSAGE);
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await screen.findByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`);

    // Recovery: no banner and a healthy status bar on other screens.
    await user.click(screen.getByRole('link', { name: 'Panel' }));
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_UPDATED_VERSION}`),
    );
  });

  it('opens E-08 from the banner action and retries the update from the banner', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const panelLink = screen.getByRole('link', { name: 'Panel' });
    panelLink.focus();
    expect(panelLink).toHaveFocus();

    // Failure arrives as a core event (`evt.kb.updated`) while the user is on the dashboard.
    await act(async () => {
      mock.emit(EVENTS.kbUpdated, {
        state: 'error',
        active_version: '2026.12.21',
        error_code: 'RULE_PACK_BAD_SIGNATURE',
      });
    });
    const banner = await screen.findByTestId('kb-banner');
    expect(banner).toHaveTextContent(kbErrorHeadline('2026.12.21'));
    expect(screen.getByTestId('kb-status')).toHaveTextContent(kbErrorHeadline('2026.12.21'));
    // Showing the banner does not move focus away from the user's current element.
    expect(panelLink).toHaveFocus();
    expect(banner.contains(document.activeElement)).toBe(false);

    // Retry from the banner runs kb.updateNow; the mock update then succeeds.
    await user.click(within(banner).getByRole('button', { name: 'Yeniden dene' }));
    await waitFor(() => expect(mock.getState().kbUpdating).toBe(true));
    expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı güncelleniyor…');
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await waitFor(() => expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument());
    await waitFor(() =>
      expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_UPDATED_VERSION}`),
    );

    // A new failure shows the banner again; "Bilgi tabanına git" opens E-08.
    await act(async () => {
      mock.emit(EVENTS.kbUpdated, {
        state: 'error',
        active_version: KB_UPDATED_VERSION,
        error_code: 'KB_NETWORK',
      });
    });
    const again = await screen.findByTestId('kb-banner');
    await user.click(within(again).getByRole('button', { name: 'Bilgi tabanına git' }));
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' }),
    ).toBeInTheDocument();
  });

  it('evt.kb.updated invalidates the KB queries and refreshes the status bar without any UI action', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_SNAPSHOT_VERSION}`);

    // Start the update on the backend side (as the scheduler would) and finish it.
    let pending: Promise<unknown> = Promise.resolve();
    await act(async () => {
      pending = mock.call({ id: 'ext-kb', method: 'kb.updateNow', params: {} });
    });
    await waitFor(() =>
      expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı güncelleniyor…'),
    );
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await pending;
    await waitFor(() =>
      expect(screen.getByTestId('kb-status')).toHaveTextContent(`Bilgi tabanı ${KB_UPDATED_VERSION}`),
    );
    expect(mock.getState().kb.active_version).toBe(KB_UPDATED_VERSION);
    expect(mock.getState().kb.origin).toBe('downloaded');
    expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument();
  });
});

describe('E-14 KB status card states (B-31)', () => {
  it('reflects bundled, updating, error and recovered states from events, and links to E-08', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });

    const card = () =>
      screen.getByRole('heading', { level: 2, name: 'Bilgi tabanı' }).closest('section')!;

    expect(within(card()).getByText(kbBundledSeedMessage('2026.12.21'))).toBeInTheDocument();
    // E-14 keeps the shared B-31 card content (unchanged by the E-08 layout rötuş).
    expect(within(card()).getByText(SEED_VERSION_LINE)).toBeInTheDocument();

    // updating
    await act(async () => {
      mock.emit(EVENTS.kbUpdated, { state: 'updating', active_version: '2026.12.21' });
    });
    expect(within(card()).getByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
    expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı güncelleniyor…');

    // error (last good version still shown)
    await act(async () => {
      mock.emit(EVENTS.kbUpdated, {
        state: 'error',
        active_version: '2026.12.21',
        error_code: 'KB_NETWORK',
      });
    });
    expect(within(card()).getByText(kbErrorHeadline('2026.12.21'))).toBeInTheDocument();
    expect(within(card()).getByText(KB_NETWORK_MESSAGE)).toBeInTheDocument();
    expect(within(card()).getByText(SEED_VERSION_LINE)).toBeInTheDocument();
    expect(screen.getByTestId('kb-banner')).toHaveTextContent(kbErrorHeadline('2026.12.21'));

    // recovery via up_to_date event -> idle state; bundled seed remains the origin
    await act(async () => {
      mock.emit(EVENTS.kbUpdated, { state: 'up_to_date', active_version: '2026.12.21' });
    });
    expect(screen.queryByTestId('kb-banner')).not.toBeInTheDocument();
    expect(within(card()).getByText(kbBundledSeedMessage('2026.12.21'))).toBeInTheDocument();

    await user.click(within(card()).getByRole('button', { name: 'Bilgi tabanını yönet' }));
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural paketleri' }),
    ).toBeInTheDocument();
  });

  it('shows the updated snapshot on E-14 and E-16; older scans keep the versions they ran with', async () => {
    const mock = createMock();
    await seedReady(mock);
    // Scan 1 with the bundled seed KB.
    const older = mock.seedCompletedScan();
    expect(older.kb_snapshot_version).toBe('2026.12.21');
    expect(older.rule_pack_versions).toEqual({ angular_ts: '2026.12.2', dotnet_csharp: '2026.12.2' });

    // Update through the real command + staged completion.
    let pending: Promise<unknown> = Promise.resolve();
    await act(async () => {
      pending = mock.call({ id: 'kb-up', method: 'kb.updateNow', params: {} });
    });
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await pending;
    // Scan 2 runs with the new KB + rule pack snapshot.
    const newer = mock.seedCompletedScan();
    expect(newer.kb_snapshot_version).toBe(KB_UPDATED_VERSION);
    expect(newer.rule_pack_versions).toEqual({ angular_ts: '2026.12.3', dotnet_csharp: '2026.12.3' });
    // The earlier scan record is untouched.
    expect(mock.getState().scans.find((s) => s.scan_id === older.scan_id)?.kb_snapshot_version).toBe(
      '2026.12.21',
    );

    renderApp(mock, '/security');
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    const card = screen.getByRole('heading', { level: 2, name: 'Bilgi tabanı' }).closest('section')!;
    expect(await within(card).findByText('Güncel')).toBeInTheDocument();
    expect(within(card).getByText(UPDATED_VERSION_LINE)).toBeInTheDocument();
  });
});
