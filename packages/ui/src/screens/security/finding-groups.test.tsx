/**
 * #34-FE E-17 / E-18 grouped finding report (threshold 12, open/close,
 * aria-expanded/controls, filter summary, group selection, family context,
 * E-18 order + heading focus) and #38 UX-09/UX-30 rötuşları.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import type { ActiveCheckClass, ActiveRunPrepareParams, Authorization } from '../../ipc/contract';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import { GROUPS_COLLAPSE_ALL, GROUPS_EXPAND_ALL, GROUPS_HINT } from '../../domain/findings';
import { DECISION_HINTS } from '../../domain/decisions';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

async function openGroupedReport() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true, findingSet: 'many' });
  const rendered = renderApp(mock, '/security/report');
  expect(
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
  ).toBeInTheDocument();
  await screen.findByRole('button', { name: 'Güvenli olmayan deserialization (BinaryFormatter)' });
  return { mock, ...rendered };
}

function xssToggle() {
  return screen.getByRole('button', { name: /^XSS \(CWE-79\), 11 bulgu, en yüksek Orta/ });
}

function overpostToggle() {
  return screen.getByRole('button', { name: /^Aşırı bağlama \(overposting\) \(CWE-915\), 3 bulgu/ });
}

describe('#34-FE E-17 grouped findings (> 12 findings)', () => {
  it('opens only the first group and single-finding groups by default; toggles with aria-expanded/controls', async () => {
    const { user } = await openGroupedReport();

    // 18 findings, 6 families; XSS (11) and overposting (3) are collapsible and closed by default.
    const xss = xssToggle();
    expect(xss).toHaveAttribute('aria-expanded', 'false');
    const contentId = xss.getAttribute('aria-controls')!;
    expect(document.getElementById(contentId)).toBeInTheDocument();
    expect(screen.queryByRole('article', { name: /DOM XSS \(bypassSecurityTrustHtml\) #1/ })).not.toBeInTheDocument();

    // Single-finding family (first group, critical CWE-502) is visible without a toggle.
    const staticHeading = screen.getByRole('heading', { level: 2, name: /Güvenli olmayan deserialization/ });
    expect(within(staticHeading).queryByRole('button')).not.toBeInTheDocument();
    expect(
      screen.getByRole('article', { name: 'Güvenli olmayan deserialization (BinaryFormatter)' }),
    ).toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3' })).toBeInTheDocument();

    // Expand: content appears, accessible name says "açık".
    await user.click(xss);
    expect(xss).toHaveAttribute('aria-expanded', 'true');
    expect(xss).toHaveAccessibleName('XSS (CWE-79), 11 bulgu, en yüksek Orta, açık');
    expect(
      await screen.findByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #1' }),
    ).toBeInTheDocument();
    // Collapse: content leaves the DOM again.
    await user.click(xss);
    expect(xss).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #1' })).not.toBeInTheDocument();
  });

  it('expands/collapses everything with [Tümünü aç] / [Tümünü kapat] and shows the one-line hint', async () => {
    const { user } = await openGroupedReport();
    expect(screen.getByText(GROUPS_HINT)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: GROUPS_EXPAND_ALL }));
    expect(xssToggle()).toHaveAttribute('aria-expanded', 'true');
    expect(overpostToggle()).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #10' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: GROUPS_COLLAPSE_ALL }));
    expect(xssToggle()).toHaveAttribute('aria-expanded', 'false');
    expect(overpostToggle()).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('article', { name: /DOM XSS/ })).not.toBeInTheDocument();
  });

  it('shows "Filtre etkin: n / m bulgu", opens matched groups and hides non-matching groups', async () => {
    const { user } = await openGroupedReport();
    const search = screen.getByLabelText('Bulgu ara');
    await user.type(search, 'lodash');
    expect(search).toHaveValue('lodash');
    expect(screen.queryByText('Filtreye uyan bulgu yok.')).not.toBeInTheDocument();
    expect(await screen.findByTestId('filter-summary')).toHaveTextContent('Filtre etkin: 1 / 18 bulgu');
    expect(screen.queryByRole('heading', { name: /XSS \(CWE-79\)/ })).not.toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'Zafiyetli bağımlılık: lodash 4.17.20' })).toBeInTheDocument();

    // A search matching the large group opens it even though total > 12.
    await user.clear(search);
    await user.type(search, 'bypassSecurityTrustHtml');
    await waitFor(() =>
      expect(screen.getByTestId('filter-summary')).toHaveTextContent('Filtre etkin: 11 / 18 bulgu'),
    );
    expect(xssToggle()).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #1' })).toBeInTheDocument();

    // Clearing the filter restores the default open/close rule.
    await user.click(screen.getAllByRole('button', { name: 'Filtreleri temizle' })[0]!);
    await waitFor(() => expect(screen.queryByTestId('filter-summary')).not.toBeInTheDocument());
    expect(xssToggle()).toHaveAttribute('aria-expanded', 'false');
  });

  it('selects a whole group with "Gruptakileri seç" and supports the indeterminate state', async () => {
    const { user } = await openGroupedReport();
    await user.click(xssToggle());
    const groupCheckbox = screen.getByRole('checkbox', { name: /^Gruptakileri seç: XSS \(CWE-79\)/ }) as HTMLInputElement;
    expect(groupCheckbox.indeterminate).toBe(false);

    // One card selected -> group checkbox indeterminate.
    const firstCardCheckbox = within(
      screen.getByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #1' }),
    ).getByRole('checkbox');
    await user.click(firstCardCheckbox);
    await waitFor(() => expect(groupCheckbox.indeterminate).toBe(true));
    expect(screen.getByTestId('bulk-bar')).toHaveTextContent('1 seçildi');

    await user.click(groupCheckbox);
    await waitFor(() => expect(screen.getByTestId('bulk-bar')).toHaveTextContent('11 seçildi'));
    expect(groupCheckbox.indeterminate).toBe(false);
    await user.click(groupCheckbox);
    await waitFor(() => expect(screen.queryByTestId('bulk-bar')).not.toBeInTheDocument());

    // Single-finding families never render a group checkbox, only the card checkbox.
    const critical = screen.getByRole('article', { name: 'Güvenli olmayan deserialization (BinaryFormatter)' });
    expect(within(critical).getAllByRole('checkbox')).toHaveLength(1);
    expect(within(critical).getByRole('checkbox')).toHaveAccessibleName(/^Seç: /);
  });

  it('shows the E-18 family context and "Gruptaki diğer bulgular" opens and focuses the group', async () => {
    const { user } = await openGroupedReport();
    await user.click(xssToggle());
    await user.click(await screen.findByRole('button', { name: 'DOM XSS (bypassSecurityTrustHtml) #2' }));
    const dialog = await screen.findByRole('dialog', { name: 'DOM XSS (bypassSecurityTrustHtml) #2' });

    expect(within(dialog).getByTestId('family-context')).toHaveTextContent(
      'Aile: XSS (CWE-79) • 11 bulgu • En yüksek: Orta',
    );
    // UX-10: heading focus and section order (decision block after the content).
    const heading = within(dialog).getByRole('heading', { level: 2, name: 'DOM XSS (bypassSecurityTrustHtml) #2' });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(within(dialog).getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
      'Ne',
      'Nerede',
      'Neden',
      'Kanıtlı?',
      'Nasıl düzeltilir',
      'Karar',
      'Karar geçmişi',
    ]);

    await user.click(within(dialog).getByRole('button', { name: 'Gruptaki diğer bulgular' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const xss = xssToggle();
    expect(xss).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() => expect(xss).toHaveFocus());
  });

  it('UX-09: moves the card checkbox next to the badges and keeps the explanation as accessible description', async () => {
    const { user } = await openGroupedReport();
    await user.click(xssToggle());
    const card = await screen.findByRole('article', { name: 'DOM XSS (bypassSecurityTrustHtml) #1' });
    const header = within(card).getByTestId('finding-card-header');
    expect(within(header).getByRole('checkbox', { name: /^Seç: / })).toBeInTheDocument();
    expect(within(header).getByText('açık')).toBeInTheDocument();
    // The four-line decision explanation is no longer visible per card but stays as aria-describedby.
    const solve = within(card).getByRole('button', { name: 'Çöz' });
    expect(solve).toHaveAttribute('aria-describedby');
    expect(solve).toHaveAccessibleDescription(`Çöz: ${DECISION_HINTS.solve}`);
    const hintList = within(card).getByRole('list', { name: 'Karar seçenekleri açıklamaları' });
    expect(hintList).toHaveClass('sr-only');
  });

  it('UX-30: below 1200 px the filter bar collapses behind [Filtreler (N)] with aria-expanded/controls', async () => {
    const original = window.matchMedia;
    const listeners: Array<() => void> = [];
    window.matchMedia = ((query: string) => ({
      matches: query === '(max-width: 1199px)',
      media: query,
      onchange: null,
      addEventListener: (_type: string, listener: () => void) => {
        listeners.push(listener);
      },
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    })) as unknown as typeof window.matchMedia;
    try {
      const mock = createMock();
      await seedReady(mock, { completedScan: true });
      const { user } = renderApp(mock, '/security/report');
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
      await screen.findByRole('button', { name: 'Güvenli olmayan deserialization (BinaryFormatter)' });

      const toggle = screen.getByRole('button', { name: 'Filtreler (0)' });
      expect(toggle).toHaveAttribute('aria-expanded', 'false');
      expect(toggle).toHaveAttribute('aria-controls', 'finding-filters');
      expect(document.getElementById('finding-filters')).toHaveAttribute('hidden');
      expect(screen.queryByRole('searchbox', { name: 'Bulgu ara' })).not.toBeInTheDocument();

      await user.click(toggle);
      expect(toggle).toHaveAttribute('aria-expanded', 'true');
      expect(document.getElementById('finding-filters')).not.toHaveAttribute('hidden');
      const search = screen.getByRole('searchbox', { name: 'Bulgu ara' });
      await user.type(search, 'aws');
      await waitFor(() =>
        expect(screen.getByRole('button', { name: 'Filtreler (1)' })).toBeInTheDocument(),
      );
    } finally {
      window.matchMedia = original;
    }
  });
});

/** Minimal E-25 active run setup (two control classes -> two single-finding groups). */
async function startActiveRun(mock: ReturnType<typeof createMock>, classes: ActiveCheckClass[]) {
  await seedReady(mock);
  const saved = await mock.call({
    id: 'auth-save',
    method: 'authorization.save',
    params: {
      targets: [{ origin: 'https://staging.siparis.anadolulojistik.com.tr', path_prefix: '/' }],
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    } as unknown as Record<string, unknown>,
  });
  if ('error' in saved) throw new Error(saved.error.code);
  const authorization = saved.result as Authorization;
  const params: ActiveRunPrepareParams = {
    authorization_id: authorization.id,
    check_classes: classes,
    budget_requests: 200,
    rate_limit_per_sec: 5,
  };
  const prepared = await mock.call({
    id: 'run-prepare',
    method: 'run.prepare',
    params: params as unknown as Record<string, unknown>,
  });
  if ('error' in prepared) throw new Error(prepared.error.code);
  const approvalId = (prepared.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'approve',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error(decided.error.code);
  mock.advanceActiveRunAll();
  return (decided.result as { active_run_id: string }).active_run_id;
}

describe('#34-FE E-25 active result groups (control-class labels)', () => {
  it('groups active findings under ACTIVE_CHECK_CLASSES labels with count + highest severity', async () => {
    const mock = createMock();
    const runId = await startActiveRun(mock, ['security_headers_config', 'tls_basics']);
    renderApp(mock, `/security/active/result/${runId}`);
    expect(await screen.findByRole('heading', { level: 1, name: 'Aktif test sonucu' })).toBeInTheDocument();

    expect(
      await screen.findByRole('heading', { level: 2, name: /Güvenlik başlıkları ve yapılandırma/ }),
    ).toHaveTextContent('1 bulgu');
    expect(screen.getByRole('heading', { level: 2, name: /TLS temelleri/ })).toHaveTextContent('1 bulgu');
    // Single-finding groups have no toggle; the cards stay visible.
    expect(screen.queryByRole('button', { name: /TLS temelleri, 1 bulgu/ })).not.toBeInTheDocument();
    expect(
      await screen.findByRole('article', { name: 'Eksik güvenlik başlığı: Content-Security-Policy yok' }),
    ).toBeInTheDocument();
    // UX-11: the header line carries the date exactly once.
    const meta = screen.getByText(/^Aktif test • /);
    expect(meta.textContent!.split('21.12.2026').length - 1).toBe(1);
  });
});
