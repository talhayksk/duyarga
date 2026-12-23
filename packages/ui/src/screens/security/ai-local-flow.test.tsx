/**
 * #33 — E-13 per-call context approval under CLI / local connections and the
 * existing fix flow (prepareAi → E-13 → E-13 wait → E-20 diff → apply →
 * rescan verified → revert) under a CLI connection (UX addendum Ek-7,
 * architecture §12).
 */
import { describe, expect, it } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { MOCK_LOCAL_OLLAMA } from '../../ipc/mock/fixtures';
import {
  CONTEXT_APPROVE,
  CONTEXT_DENIED_TOAST,
  CONTEXT_DENY,
  CONTEXT_DIALOG_TITLE,
  CONTEXT_WAITING,
  E21_BACK_TO_REPORT,
  E21_REVERT,
  E21_REVERTED_MESSAGE,
  FIX_APPROVE,
  FIX_APPROVAL_TITLE,
  OWN_PROPOSAL_LABEL,
  OWN_PROPOSAL_SUBMIT_AI,
  OWN_PROPOSAL_TITLE,
  cliContextNote,
  e21VerifiedMessage,
} from '../../domain/decisions';

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const CLI_DESTINATION =
  "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)";
const LOCAL_DESTINATION = 'Yerel model — Ollama (veri cihazdan çıkmaz)';

type User = ReturnType<typeof renderApp>['user'];

async function connectKind(kind: 'cli' | 'local') {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  if (kind === 'cli') mock.connectAi({ kind: 'cli', agentId: 'opencode' });
  else mock.connectAi({ kind: 'local', endpoint: MOCK_LOCAL_OLLAMA, model: 'llama3.2' });
  const rendered = renderApp(mock, '/security/report');
  await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
  await screen.findByRole('article', { name: CRITICAL });
  return { mock, ...rendered };
}

async function startSolve(user: User): Promise<HTMLElement> {
  await user.click(
    within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Çöz' }),
  );
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function advanceRescanToResult(mock: MockTransport): Promise<void> {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      mock.advanceRescan();
    });
  }
}

describe('#33 E-13 destination labels per connection kind', () => {
  it('CLI: shows the CLI destination + note linked via aria-describedby, no "remember"; [Vazgeç] denies and sends nothing', async () => {
    const { mock, user } = await connectKind('cli');
    const dialog = await startSolve(user);

    await waitFor(() =>
      expect(
        within(dialog).getByRole('heading', { level: 2, name: CONTEXT_DIALOG_TITLE }),
      ).toHaveFocus(),
    );
    const body = within(dialog).getByText(
      `Aşağıdaki içerik ${CLI_DESTINATION} üzerinden gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`,
    );
    expect(body).toHaveAttribute('id', 'context-destination');
    const expectedNote =
      "Bu çağrı opencode CLI'si ile yapılır; yalnız onayladığınız içerik opencode'a verilir, opencode kendi yapılandırdığınız sağlayıcıyı kullanır.";
    expect(cliContextNote('opencode')).toBe(expectedNote);
    const note = within(dialog).getByText(expectedNote);
    expect(note).toHaveAttribute('id', 'context-cli-note');
    expect(dialog).toHaveAttribute('aria-describedby', 'context-destination context-cli-note');

    // Unchanged E-13 structure: sent / not-sent lists, no remember option.
    expect(within(dialog).getByRole('list', { name: 'Gönderilecek' })).toBeInTheDocument();
    expect(within(dialog).getByRole('list', { name: 'Gönderilmeyecek' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('checkbox')).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/hatırla/i)).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: CONTEXT_DENY }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
  });

  it('local: shows "Yerel model — Ollama (veri cihazdan çıkmaz)" as the destination with no CLI note; approve opens E-20', async () => {
    const { mock, user } = await connectKind('local');
    const dialog = await startSolve(user);

    expect(
      within(dialog).getByText(
        `Aşağıdaki içerik ${LOCAL_DESTINATION} sunucusuna gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`,
      ),
    ).toBeInTheDocument();
    expect(dialog).toHaveAttribute('aria-describedby', 'context-destination');
    expect(within(dialog).queryByText(/CLI'si ile yapılır/)).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('checkbox')).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: CONTEXT_APPROVE }));
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(within(approval).getByTestId('diff-viewer')).toBeInTheDocument();
    expect(mock.getState().aiCalls[0]!.status).toBe('succeeded');
  });
});

describe('#33 fix flow under a CLI connection', () => {
  it('E-13 waiting keeps the CLI destination + note; approve → E-20 diff → apply → rescan verified → revert restores the file', async () => {
    const { mock, user } = await connectKind('cli');
    expect(mock.getState().aiKey).toMatchObject({ kind: 'cli', provider: 'cli:opencode' });

    const dialog = await startSolve(user);
    const release = mock.hold('ai.decide');
    await user.click(within(dialog).getByRole('button', { name: CONTEXT_APPROVE }));

    // Waiting state: live status + the same destination and note stay visible.
    expect(await screen.findByText(CONTEXT_WAITING)).toHaveAttribute('role', 'status');
    const waitingDialog = screen.getByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(
      within(waitingDialog).getByText(
        `Aşağıdaki içerik ${CLI_DESTINATION} üzerinden gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`,
      ),
    ).toBeInTheDocument();
    expect(within(waitingDialog).getByText(cliContextNote('opencode'))).toBeInTheDocument();

    await act(async () => {
      release();
    });

    // E-20 diff approval with the canned proposal.
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await waitFor(() =>
      expect(
        within(approval).getByRole('heading', { level: 2, name: FIX_APPROVAL_TITLE }),
      ).toHaveFocus(),
    );
    const diff = within(approval).getByTestId('diff-viewer');
    expect([...diff.querySelectorAll('tr[data-kind="add"]')].map((row) => row.textContent).join('\n')).toContain(
      'JsonSerializerOptions',
    );
    expect([...diff.querySelectorAll('tr[data-kind="del"]')].map((row) => row.textContent).join('\n')).toContain(
      'BinaryFormatter',
    );
    expect(mock.getState().fixes[0]!.state).toBe('proposed');
    expect(mock.getState().aiCalls[0]!.status).toBe('succeeded');

    // Apply → in-app rescan → verified.
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await waitFor(() =>
      expect(screen.getByText(/Yeniden taranıyor \(1\/6\)/)).toBeInTheDocument(),
    );
    await advanceRescanToResult(mock);

    const resultHeading = await screen.findByRole('heading', {
      level: 3,
      name: e21VerifiedMessage(TEST_NOW_DISPLAY),
    });
    await waitFor(() => expect(resultHeading).toHaveFocus());
    expect(mock.getState().fixes[0]!.rescan_outcome).toBe('verified');
    expect(mock.getState().fixes[0]!.state).toBe('applied');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('verified');
    // The CLI connection is still the active one and recorded as used.
    expect(mock.getState().aiKey).toMatchObject({ kind: 'cli', provider: 'cli:opencode' });
    expect(mock.getState().aiKey!.lastUsedAt).not.toBeNull();

    // Single-action revert: fix reverted, finding back to açık.
    await user.click(screen.getByRole('button', { name: E21_REVERT }));
    await waitFor(() => expect(screen.getByText(E21_REVERTED_MESSAGE)).toBeInTheDocument());
    expect(mock.getState().fixes[0]!.state).toBe('reverted');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    await user.click(screen.getByRole('button', { name: E21_BACK_TO_REPORT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByRole('article', { name: CRITICAL })).toBeInTheDocument();
  });

  it('CLI own-proposal path: the instruction goes through E-13 with the CLI destination and opens E-20', async () => {
    const { mock, user } = await connectKind('cli');
    await user.click(
      within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', {
        name: 'Kendi önerimi uygula',
      }),
    );
    const own = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    fireEvent.change(within(own).getByLabelText(OWN_PROPOSAL_LABEL), {
      target: { value: 'BinaryFormatter yerine System.Text.Json kullan.' },
    });
    await user.click(within(own).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI }));

    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(
      within(context).getByText(
        `Aşağıdaki içerik ${CLI_DESTINATION} üzerinden gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`,
      ),
    ).toBeInTheDocument();
    expect(within(context).getByText(cliContextNote('opencode'))).toBeInTheDocument();

    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(within(approval).getByTestId('diff-viewer')).toBeInTheDocument();
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('succeeded');
  });

  it('maps the new round-5 call error codes inside E-13 (failed calls change no file)', async () => {
    const cases: Array<{
      kind: 'cli' | 'local';
      code: string;
      expected: string;
    }> = [
      {
        kind: 'cli',
        code: 'AI_CLI_NOT_FOUND',
        expected: 'Seçilen CLI ajanı bulunamadı. Kurulu olduğundan emin olup yeniden tarayın.',
      },
      {
        kind: 'cli',
        code: 'AI_CLI_FAILED',
        expected:
          'CLI ajanı isteği tamamlayamadı. Oturumunuzun açık olduğunu kontrol edip yeniden deneyin.',
      },
      {
        kind: 'local',
        code: 'AI_LOCAL_UNAVAILABLE',
        expected: 'Yerel model sunucusuna ulaşılamadı. Sunucunun çalıştığını kontrol edin.',
      },
      {
        kind: 'local',
        code: 'AI_MODEL_NOT_FOUND',
        expected: 'Seçilen model yerel sunucuda bulunamadı.',
      },
    ];

    for (const { kind, code, expected } of cases) {
      const { mock, user, unmount } = await connectKind(kind);
      mock.queueAiCallFailure(code);
      const dialog = await startSolve(user);
      await user.click(within(dialog).getByRole('button', { name: CONTEXT_APPROVE }));

      const errorDialog = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
      const alert = await within(errorDialog).findByRole('alert');
      expect(alert).toHaveTextContent(expected);
      expect(alert.textContent).not.toContain(code);
      expect(mock.getState().aiCalls[0]!.status).toBe('failed');
      expect(mock.getState().fixes).toHaveLength(0);
      expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
      await user.click(within(errorDialog).getByRole('button', { name: 'Kapat' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      unmount();
    }
  });
});
