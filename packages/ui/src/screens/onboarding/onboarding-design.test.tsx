/**
 * Design-round P1 onboarding + dashboard behaviours (#36): step indicator
 * (UX-16), E-01 busy label, E-02 cancel in every state + announcements/focus
 * (UX-03/UX-25), E-03 simplified loading (UX-26) + unsupported primary action
 * (UX-07), E-05 unsupported variant + real test summary card (UX-07/UX-08).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { formatDateTime } from '../../domain/format';
import { UNSUPPORTED_PROJECT_MESSAGE, UNSUPPORTED_SCAN_MESSAGE } from '../../domain/modules';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import { createMock, grantConsent, renderApp, seedReady } from '../../test/renderApp';

const CANCEL = 'Vazgeç, panele dön';

function stepperItem(label: string): HTMLElement {
  const list = screen.getByRole('list', { name: 'Kurulum adımları' });
  const item = within(list).getByText(label).closest('li');
  if (!item) throw new Error(`step ${label} not found`);
  return item;
}

async function openPathInput(user: ReturnType<typeof renderApp>['user']) {
  await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
  return screen.getByLabelText('Klasör yolu');
}

describe('onboarding step indicator (UX-16)', () => {
  it('marks the current step with aria-current="step" across E-01 -> E-02 -> E-03', async () => {
    const mock = createMock();
    const { user } = renderApp(mock);
    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });

    expect(stepperItem('Gizlilik onayı')).toHaveAttribute('aria-current', 'step');
    expect(stepperItem('Çalışma klasörü')).not.toHaveAttribute('aria-current');
    expect(stepperItem('Proje tanıma')).not.toHaveAttribute('aria-current');

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });

    expect(stepperItem('Çalışma klasörü')).toHaveAttribute('aria-current', 'step');
    expect(stepperItem('Gizlilik onayı')).not.toHaveAttribute('aria-current');
    // Completed steps are marked with a text check glyph, not colour alone.
    expect(stepperItem('Gizlilik onayı').textContent).toContain('✓');
    expect(stepperItem('Gizlilik onayı').className).toContain('stepperDone');
    expect(stepperItem('Çalışma klasörü').className).toContain('stepperCurrent');

    const input = await openPathInput(user);
    await user.type(input, MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await user.click(await screen.findByRole('button', { name: 'Devam et' }));
    await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' });

    expect(stepperItem('Proje tanıma')).toHaveAttribute('aria-current', 'step');
    expect(stepperItem('Çalışma klasörü')).not.toHaveAttribute('aria-current');
    expect(
      screen.getByText('Adım 3/3 - Proje tanıma'),
    ).toBeInTheDocument();
  });
});

describe('E-01 busy feedback', () => {
  it('changes the accept label to "Kabul ediliyor…" and disables the buttons while saving', async () => {
    const mock = createMock();
    const release = mock.hold('consents.grant');
    const { user } = renderApp(mock);
    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    const busy = await screen.findByRole('button', { name: 'Kabul ediliyor…' });
    expect(busy).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Kabul etmiyorum, çık' })).toBeDisabled();

    release();
    await waitFor(() =>
      expect(
        screen.getByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
      ).toBeInTheDocument(),
    );
  });
});

describe('E-02 cancel path with an active workspace (UX-03) and announcements (UX-25)', () => {
  async function renderChangeWorkspace() {
    const mock = createMock();
    await seedReady(mock);
    const view = renderApp(mock, '/onboarding/workspace');
    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });
    return { mock, ...view };
  }

  it('empty state keeps [Vazgeç, panele dön] and returns to the dashboard without changing data', async () => {
    const { mock, user } = await renderChangeWorkspace();
    const before = mock.getState();
    const cancel = screen.getByRole('button', { name: CANCEL });
    await user.click(cancel);
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    const after = mock.getState();
    expect(after.workspaces).toEqual(before.workspaces);
    expect(after.activeWorkspaceId).toBe(before.activeWorkspaceId);
  });

  it('picker (path input) state keeps the cancel action', async () => {
    const { user } = await renderChangeWorkspace();
    const input = await openPathInput(user);
    expect(input).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: CANCEL }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
  });

  it('inspecting state shows the live status and the cancel action', async () => {
    const { mock, user } = await renderChangeWorkspace();
    const release = mock.hold('workspace.detect');
    const input = await openPathInput(user);
    await user.type(input, MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    expect(await screen.findByText('Klasör inceleniyor: SiparisYonetimi…')).toHaveAttribute(
      'role',
      'status',
    );
    const cancel = screen.getByRole('button', { name: CANCEL });
    await user.click(cancel);
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    release();
  });

  it('selected result is announced (role=status), receives focus and keeps the cancel action', async () => {
    const { user } = await renderChangeWorkspace();
    const input = await openPathInput(user);
    await user.type(input, MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const heading = await screen.findByRole('heading', { level: 2, name: 'Seçilen klasör' });
    await waitFor(() => expect(heading).toHaveFocus());
    const result = heading.closest('section');
    expect(result).toHaveAttribute('role', 'status');
    expect(within(result!).getByRole('button', { name: CANCEL })).toBeInTheDocument();
    expect(within(result!).getByRole('button', { name: 'Devam et' })).toBeInTheDocument();
    expect(within(result!).getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();

    await user.click(within(result!).getByRole('button', { name: CANCEL }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
  });

  it('not-a-project-root alert receives focus and keeps the cancel action', async () => {
    const { user } = await renderChangeWorkspace();
    const input = await openPathInput(user);
    await user.type(input, MOCK_PATHS.notProject);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const alert = await screen.findByRole('alert');
    await waitFor(() => expect(alert).toHaveFocus());
    expect(within(alert).getByRole('button', { name: 'Yine de seç' })).toBeInTheDocument();
    expect(within(alert).getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();
    await user.click(within(alert).getByRole('button', { name: CANCEL }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
  });

  it('unreadable-folder alert receives focus and keeps the cancel action', async () => {
    const { user } = await renderChangeWorkspace();
    const input = await openPathInput(user);
    await user.type(input, MOCK_PATHS.unreadable);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const alert = await screen.findByRole('alert');
    await waitFor(() => expect(alert).toHaveFocus());
    expect(alert).toHaveTextContent('Klasör okunamadı');
    await user.click(within(alert).getByRole('button', { name: CANCEL }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
  });

  it('first-run onboarding (no active workspace) never offers the cancel action', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock, '/onboarding/workspace');
    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });
    expect(screen.queryByRole('button', { name: CANCEL })).not.toBeInTheDocument();

    const input = await openPathInput(user);
    expect(screen.queryByRole('button', { name: CANCEL })).not.toBeInTheDocument();

    await user.type(input, MOCK_PATHS.unreadable);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await screen.findByRole('alert');
    expect(screen.queryByRole('button', { name: CANCEL })).not.toBeInTheDocument();
  });
});

describe('E-03 unsupported project primary action (UX-07)', () => {
  it('offers [Başka klasör seç] as the primary action and keeps [Panele git] secondary', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly });
    const { user } = renderApp(mock, '/onboarding/detect');
    await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' });

    expect(await screen.findByText(UNSUPPORTED_PROJECT_MESSAGE)).toBeInTheDocument();
    const choose = screen.getByRole('button', { name: 'Başka klasör seç' });
    const dashboard = screen.getByRole('button', { name: 'Panele git' });
    expect(choose.className).toContain('btnPrimary');
    expect(dashboard.className).not.toContain('btnPrimary');
    // Primary action comes first in DOM / Tab order.
    expect(
      choose.compareDocumentPosition(dashboard) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    await user.click(choose);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
  });

  it('keeps [Panele git] as the primary action for a supported project', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/onboarding/detect');
    await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' });
    await screen.findByText('Algılanan proje: .NET/C# + Angular/TypeScript');
    expect(screen.getByRole('button', { name: 'Panele git' }).className).toContain('btnPrimary');
    expect(screen.getByRole('button', { name: 'Başka klasör seç' }).className).not.toContain(
      'btnPrimary',
    );
  });
});

describe('E-05 dashboard variants and real module status (UX-07 / UX-08)', () => {
  it('unsupported workspace: no scan CTA, shows the E-14 message and [Başka klasör seç]', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly });
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    expect(screen.getByText(UNSUPPORTED_SCAN_MESSAGE)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Taramayı başlat' })).not.toBeInTheDocument();
    const choose = screen.getByRole('button', { name: 'Başka klasör seç' });
    expect(choose.className).toContain('btnPrimary');
    await user.click(choose);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
  });

  it('module cards are links to their screens; D (İzleme) links to /monitoring and is "Kapalı" by default', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const modules = screen.getByRole('list', { name: 'Modül durumu' });

    expect(within(modules).getByRole('link', { name: /Güvenlik/ })).toHaveAttribute(
      'href',
      '#/security',
    );
    expect(within(modules).getByRole('link', { name: /Testler/ })).toHaveAttribute(
      'href',
      '#/tests',
    );
    expect(within(modules).getByRole('link', { name: /Git\/CI/ })).toHaveAttribute(
      'href',
      '#/git',
    );
    expect(within(modules).getByRole('link', { name: /Bilgi tabanı/ })).toHaveAttribute(
      'href',
      '#/settings/kb',
    );
    expect(within(modules).getByRole('link', { name: /İzleme/ })).toHaveAttribute(
      'href',
      '#/monitoring',
    );
    const items = within(modules).getAllByRole('listitem');
    // S5b: D (İzleme) is wired — the card links to /monitoring and reads d.status.
    expect(within(items[3]!).getByRole('link')).toHaveAttribute('href', '#/monitoring');
    expect(within(items[3]!).getByText('İzleme')).toBeInTheDocument();
    expect(within(items[3]!).getByText('Kapalı')).toBeInTheDocument();
    expect(within(items[3]!).getByText("Ayarlar'dan etkinleştirilir")).toBeInTheDocument();
    expect(within(items[3]!).queryByText('yakında')).not.toBeInTheDocument();
  });

  it('B (Testler) card shows the last tests.history run summary instead of a static placeholder', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    await mock.call({ id: 'discover', method: 'tests.discover', params: { framework: 'dotnet' } });
    const started = await mock.call({
      id: 'run',
      method: 'tests.run',
      params: { framework: 'dotnet' },
    });
    if ('error' in started) throw new Error('tests.run failed');
    mock.advanceTestRunAll();
    const last = mock.getState().testRuns.at(-1);
    expect(last).toBeDefined();

    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const modules = screen.getByRole('list', { name: 'Modül durumu' });
    const when = formatDateTime(last!.finished_at ?? last!.started_at);
    const expected = `Son çalıştırma: ${last!.totals_failed} kaldı, ${last!.totals_skipped} atlandı - ${when}`;
    expect(await within(modules).findByText(expected)).toBeInTheDocument();
  });

  it('B card failure is visible with an ErrorBox and retry', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.failNext('tests.history', { code: 'DB_ERROR', message: 'database is locked' });
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Son çalışma bilgisi yüklenemedi.');
    expect(alert.textContent).not.toContain('database is locked');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await waitFor(() =>
      expect(screen.queryByText('Son çalışma bilgisi yüklenemedi.')).not.toBeInTheDocument(),
    );
  });
});
