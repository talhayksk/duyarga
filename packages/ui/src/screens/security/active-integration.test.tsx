/**
 * #11/#12 integration: active findings in E-17/E-18 (origin tag, evidence,
 * decisions without AI / with AI) and the E-12 "Aktif test" report section.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import type {
  ActiveCheckClass,
  Authorization,
} from '../../ipc/contract';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import {
  DECISION_LABELS,
  FIX_ERROR_TITLE,
  GUIDANCE_PANEL_TITLE,
  LEAVE_EXPLANATION,
  RISK_ACCEPT_EXPLANATION,
  RISK_ACCEPT_TITLE,
} from '../../domain/decisions';
import {
  ACTIVE_EVIDENCE_MASK_NOTE,
  ACTIVE_EVIDENCE_SECTION_TITLE,
  ACTIVE_EVIDENCE_STEPS_LABEL,
} from '../../domain/activeTest';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';
const ACTIVE_TITLE = 'Eksik güvenlik başlığı: Content-Security-Policy yok';
const PASSIVE_TITLE = 'Güvenli olmayan deserialization (BinaryFormatter)';

async function completeActiveRun(
  mock: ReturnType<typeof createMock>,
  checkClasses: ActiveCheckClass[] = ['security_headers_config'],
) {
  const saved = await mock.call({
    id: 'auth-admin',
    method: 'authorization.save',
    params: {
      targets: [{ origin: TARGET, path_prefix: '/' }],
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    },
  });
  if ('error' in saved) throw new Error(saved.error.code);
  const authorization = saved.result as Authorization;
  const prepared = await mock.call({
    id: 'prepare',
    method: 'run.prepare',
    params: {
      authorization_id: authorization.id,
      check_classes: checkClasses,
      budget_requests: 200,
      rate_limit_per_sec: 5,
    },
  });
  if ('error' in prepared) throw new Error(prepared.error.code);
  const approvalId = (prepared.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'decide',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error(decided.error.code);
  const runId = (decided.result as { active_run_id: string }).active_run_id;
  mock.advanceActiveRunAll();
  const detail = await mock.call({ id: 'get', method: 'run.get', params: { run_id: runId } });
  if ('error' in detail) throw new Error(detail.error.code);
  const findingId = (detail.result as { findings: Array<{ finding_id: string }> }).findings[0]!
    .finding_id;
  return { runId, findingId };
}

async function setup() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  const { runId, findingId } = await completeActiveRun(mock);
  return { mock, runId, findingId };
}

describe('E-17 active findings in the interactive report', () => {
  it('shows the "Aktif test" origin tag on active cards only and keeps passive cards unchanged', async () => {
    const { mock } = await setup();
    renderApp(mock, '/security/report');

    const activeArticle = await screen.findByRole('article', { name: ACTIVE_TITLE });
    expect(within(activeArticle).getByTestId('finding-origin-active')).toHaveTextContent('Aktif test');
    expect(within(activeArticle).getByText(`${TARGET}/`)).toBeInTheDocument();
    // Passive findings keep their existing card without an origin tag.
    const passiveArticle = await screen.findByRole('article', { name: PASSIVE_TITLE });
    expect(within(passiveArticle).queryByTestId('finding-origin-active')).not.toBeInTheDocument();

    // The class filter includes the active origin; session counts include the active finding (6 + 1).
    const originSelect = screen.getByLabelText('Sınıf');
    expect(within(originSelect).getByRole('option', { name: 'Aktif test' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: /Açık 7/ })).toBeInTheDocument();
  });

  it('E-18 drawer shows active evidence (request/response summary + numbered repro steps + mask note)', async () => {
    const { mock } = await setup();
    const { user } = renderApp(mock, '/security/report');
    const card = await screen.findByRole('article', { name: ACTIVE_TITLE });
    await user.click(within(card).getByRole('button', { name: ACTIVE_TITLE }));

    const drawer = await screen.findByRole('dialog', { name: ACTIVE_TITLE });
    expect(drawer).toHaveTextContent('Aktif test • CWE-693');
    expect(within(drawer).getByText(`${TARGET}/`)).toBeInTheDocument();
    expect(within(drawer).getByText(`${ACTIVE_EVIDENCE_SECTION_TITLE}: istek/yanıt özeti ve yeniden üretim adımları.`)).toBeInTheDocument();
    expect(within(drawer).getByText('İstek özeti')).toBeInTheDocument();
    expect(within(drawer).getByText(/GET \/ HTTP\/1\.1/)).toBeInTheDocument();
    expect(within(drawer).getByText('Yanıt özeti')).toBeInTheDocument();
    expect(within(drawer).getAllByText(/Content-Security-Policy/).length).toBeGreaterThanOrEqual(1);
    expect(within(drawer).getByText(ACTIVE_EVIDENCE_STEPS_LABEL)).toBeInTheDocument();
    const steps = within(drawer).getAllByRole('listitem').filter((li) => /^[12]\. /.test(li.textContent ?? ''));
    expect(steps.length).toBeGreaterThanOrEqual(2);
    expect(within(drawer).getByText(ACTIVE_EVIDENCE_MASK_NOTE)).toBeInTheDocument();
    // "Kanıtlı?" now reflects active evidence instead of the passive note.
    expect(within(drawer).queryByText(/Pasif tarama bulgusudur; kural eşleşmesi/)).not.toBeInTheDocument();

    // Closing returns focus to the card title trigger.
    await user.click(within(drawer).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('passive findings keep the passive evidence note in E-18', async () => {
    const { mock } = await setup();
    const { user } = renderApp(mock, '/security/report');
    const card = await screen.findByRole('article', { name: PASSIVE_TITLE });
    await user.click(within(card).getByRole('button', { name: PASSIVE_TITLE }));
    const drawer = await screen.findByRole('dialog', { name: PASSIVE_TITLE });
    expect(within(drawer).getByText(/Pasif tarama bulgusudur; kural eşleşmesi/)).toBeInTheDocument();
    expect(within(drawer).queryByText(/Aktif test kanıtı/)).not.toBeInTheDocument();
  });

  it('decisions work on active findings: leave, clear, risk accepted (with confirmation)', async () => {
    const { mock, findingId } = await setup();
    const { user } = renderApp(mock, '/security/report');
    const card = await screen.findByRole('article', { name: ACTIVE_TITLE });
    await user.click(within(card).getByRole('button', { name: ACTIVE_TITLE }));
    let drawer = await screen.findByRole('dialog', { name: ACTIVE_TITLE });

    await user.click(within(drawer).getByRole('button', { name: DECISION_LABELS.leave }));
    await waitFor(() => expect(mock.getFindingStatus(findingId)).toBe('untouched_user_decision'));
    expect(await within(drawer).findByText(LEAVE_EXPLANATION)).toHaveAttribute('role', 'status');

    // Undo from the drawer.
    await user.click(await within(drawer).findByRole('button', { name: DECISION_LABELS.undo }));
    await waitFor(() => expect(mock.getFindingStatus(findingId)).toBe('open'));

    // Risk accepted requires the small confirmation dialog.
    drawer = await screen.findByRole('dialog', { name: ACTIVE_TITLE });
    await user.click(
      await within(drawer).findByRole('button', { name: DECISION_LABELS.acceptRisk }),
    );
    const riskDialog = await screen.findByRole('dialog', { name: RISK_ACCEPT_TITLE });
    await user.click(within(riskDialog).getByRole('button', { name: 'İşaretle' }));
    await waitFor(() => expect(mock.getFindingStatus(findingId)).toBe('risk_accepted'));
    expect(
      await within(await screen.findByRole('dialog', { name: ACTIVE_TITLE })).findByText(
        RISK_ACCEPT_EXPLANATION,
      ),
    ).toBeInTheDocument();

    // Clear the decision → back to open in the same status dictionary.
    await user.click(
      await within(screen.getByRole('dialog', { name: ACTIVE_TITLE })).findByRole('button', {
        name: DECISION_LABELS.undo,
      }),
    );
    await waitFor(() => expect(mock.getFindingStatus(findingId)).toBe('open'));
    expect(mock.getState().activeRuns[0]!.findings_count).toBe(1);
  });

  it('"Çöz" without AI shows the deterministic guidance panel for an active finding and touches no file', async () => {
    const { mock } = await setup();
    const { user } = renderApp(mock, '/security/report');
    const card = await screen.findByRole('article', { name: ACTIVE_TITLE });
    expect(screen.getByText(/AI anahtarı bağlı değil/)).toBeInTheDocument();
    await user.click(within(card).getByRole('button', { name: DECISION_LABELS.solve }));

    const panel = await within(card).findByTestId(/^guidance-panel-/);
    expect(panel).toHaveAttribute('aria-label', 'Deterministik düzeltme yönlendirmesi');
    expect(within(panel).getByText(GUIDANCE_PANEL_TITLE)).toBeInTheDocument();
    expect(
      within(panel).getByText('Yanıtlara sıkı bir Content-Security-Policy başlığı ekleyin.'),
    ).toBeInTheDocument();
    expect(within(panel).getAllByRole('listitem').length).toBeGreaterThanOrEqual(2);
    expect(within(panel).getByRole('button', { name: DECISION_LABELS.applyOwn })).toBeInTheDocument();
    expect(mock.getState().fixes).toEqual([]);
    expect(mock.getState().aiCalls).toEqual([]);
  });

  it('"Çöz" with an AI connection maps the missing file location to FIX_NO_FILE_LOCATION', async () => {
    const { mock } = await setup();
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const { user } = renderApp(mock, '/security/report');
    const card = await screen.findByRole('article', { name: ACTIVE_TITLE });
    await user.click(within(card).getByRole('button', { name: DECISION_LABELS.solve }));

    const dialog = await screen.findByRole('dialog', { name: FIX_ERROR_TITLE });
    expect(dialog).toHaveTextContent(
      'Bu bulgu bir dosya konumuna bağlı değil; düzenlenecek dosya yok.',
    );
    expect(mock.getState().aiCalls).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('E-12 evidence report — active-test section', () => {
  it('renders the "Aktif test" section with authorization record and evidence rework steps', async () => {
    const { mock } = await setup();
    expect(mock.getState().activeRuns[0]!.session_id).toBe(mock.getState().scans[0]!.session_id);
    renderApp(mock, '/reports');

    expect(await screen.findByRole('heading', { level: 1, name: 'Kanıt raporu' })).toBeInTheDocument();
    // Table of contents lists the section.
    const toc = await screen.findByRole('navigation', { name: 'İçindekiler' });
    expect(within(toc).getByRole('button', { name: /^Aktif test/ })).toBeInTheDocument();

    const section = (await screen.findByRole('heading', { level: 2, name: 'Aktif test' })).closest(
      'section',
    )!;
    expect(within(section).getByRole('heading', { level: 3, name: /^Aktif test: / })).toBeInTheDocument();
    expect(within(section).getByText('Yazılı yetki onayı')).toBeInTheDocument();
    expect(within(section).getByText('yerel kullanıcı • 21.12.2026 14:05')).toBeInTheDocument();
    expect(within(section).getByText('Kapsam')).toBeInTheDocument();
    expect(within(section).getByText(`${TARGET} (/)`)).toBeInTheDocument();
    expect(within(section).getAllByText('Kontrol sınıfları').length).toBeGreaterThanOrEqual(1);
    expect(within(section).getByText('Bütçe kullanımı')).toBeInTheDocument();
    expect(within(section).getAllByText('1/200').length).toBeGreaterThanOrEqual(1);
    expect(within(section).getAllByText('Durdurma durumu').length).toBeGreaterThanOrEqual(1);
    expect(within(section).getAllByText('Tamamlandı').length).toBeGreaterThanOrEqual(1);

    // #34: evidence items moved into control-class groups (group heading + h4 items).
    expect(
      within(section).getByRole('heading', { level: 3, name: 'Güvenlik başlıkları ve yapılandırma — 1 bulgu' }),
    ).toBeInTheDocument();
    expect(within(section).getByRole('heading', { level: 4, name: `Kanıt: ${ACTIVE_TITLE}` })).toBeInTheDocument();
    expect(within(section).getByText('İstek özeti')).toBeInTheDocument();
    expect(within(section).getByText(/GET \/ HTTP\/1\.1/)).toBeInTheDocument();
    expect(within(section).getByText('Yanıt özeti')).toBeInTheDocument();
    expect(within(section).getByText('Yeniden üretim adımları')).toBeInTheDocument();
    expect(within(section).getByText(/1\. .*adresine kimlik bilgisi olmadan GET gönderin\./)).toBeInTheDocument();

    // The active finding is also part of the decisions section (same report, same decision flow).
    const decisions = screen.getByRole('heading', { level: 2, name: 'Bulgular ve kararlar' }).closest('section')!;
    expect(within(decisions).getAllByText(ACTIVE_TITLE).length).toBeGreaterThanOrEqual(1);
  });
});
