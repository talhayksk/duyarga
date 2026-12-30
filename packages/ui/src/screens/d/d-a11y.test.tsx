/**
 * D module accessibility checks (WCAG 2.1 AA patterns, UX §6): heading
 * hierarchy, focus on screen/drawer/dialog headings, aria-live live alert
 * region, labelled filters and checkboxes, text-only status badges and table
 * semantics.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { DScreen } from './DScreen';
import { DActivation } from './DActivation';
import { DInstallProgress, emptyInstallSteps } from './DInstallProgress';
import { DExtensionPanel } from './DExtensionPanel';
import {
  D_ACTIVATION_CONSENTS_HEADING,
  D_ACTIVATION_SUBMIT,
  D_APPROVAL_TITLE,
  D_CONSENT_DEVICE,
  D_CONSENT_SERVICE,
  D_EXT_HEADING,
  D_EXT_STATE_LABELS,
  D_TABLE_LABEL,
  dSelectEventLabel,
} from './dCopy';
import {
  createDFake,
  makeEnabledStatus,
  makeEventItem,
  makeExtensionMatch,
  makeStatus,
  renderD,
} from './dTestKit';

describe('D module accessibility', () => {
  it('focuses the E-41/E-45 screen heading and keeps one h1', async () => {
    const fake = createDFake({ status: makeEnabledStatus() });
    renderD(<DScreen transport={fake.transport} />);
    const h1 = await screen.findByRole('heading', { level: 1, name: 'İzleme' });
    await waitFor(() => expect(h1).toHaveFocus());
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    // The alert region exists from the start as role=status (polite).
    const region = screen.getByTestId('d-live-alert');
    expect(region).toHaveAttribute('role', 'status');
    expect(region).toHaveAttribute('aria-live', 'polite');
  });

  it('labels every filter field and row checkbox, and exposes table semantics', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [makeEventItem({ uuid: 'evt-1', id: 1 })],
    });
    renderD(<DScreen transport={fake.transport} />);
    const table = await screen.findByRole('table', { name: D_TABLE_LABEL });
    expect(within(table).getAllByRole('columnheader')).toHaveLength(7);
    expect(
      within(table).getByLabelText(dSelectEventLabel('Google Chrome', 'storage.googleapis.com')),
    ).toBeInTheDocument();

    expect(screen.getByLabelText('Uygulama')).toBeInTheDocument();
    expect(screen.getByLabelText('Hedef alan adı')).toBeInTheDocument();
    expect(screen.getByLabelText('Hedef IP')).toBeInTheDocument();
    expect(screen.getByLabelText('Zaman aralığı')).toBeInTheDocument();
    expect(screen.getByLabelText('Dönem (period_id)')).toBeInTheDocument();
    // Meaning is carried by text, not colour alone.
    expect(within(table).getByText('İçerik görünmüyor')).toBeInTheDocument();
    expect(within(table).getByText('giden')).toBeInTheDocument();
  });

  it('moves focus to the E-46 drawer heading and restores focus on close', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z' })],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });

    const trigger = screen.getByRole('button', { name: '11:19:58' });
    await user.click(trigger);
    const drawer = await screen.findByRole('dialog');
    const heading = within(drawer).getByRole('heading', { level: 2, name: 'Olay ayrıntısı' });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(drawer).toHaveAttribute('aria-modal', 'true');
    // Sections inside the drawer use h3.
    expect(within(drawer).getAllByRole('heading', { level: 3 }).length).toBeGreaterThanOrEqual(3);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('approval dialog: heading receives focus, aria-modal is set, Esc cancels', async () => {
    const fake = createDFake();
    const onDecided = vi.fn();
    const { user } = renderD(
      <DActivation
        transport={fake.transport}
        platform="windows"
        initialStage="consents"
        onStartDeciding={() => undefined}
        onDecided={onDecided}
        onCancel={() => undefined}
        onRefresh={() => undefined}
      />,
    );
    // Checkboxes keep the full sentence as their label and are not pre-checked.
    const device = screen.getByLabelText(D_CONSENT_DEVICE);
    const service = screen.getByLabelText(D_CONSENT_SERVICE);
    expect(device).not.toBeChecked();
    expect(service).not.toBeChecked();
    await user.click(device);
    await user.click(service);
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));

    const dialog = await screen.findByRole('dialog');
    const heading = within(dialog).getByRole('heading', { level: 2, name: D_APPROVAL_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    // The primary approval button does not receive initial focus.
    expect(within(dialog).getByRole('button', { name: 'Onayla ve etkinleştir' })).not.toHaveFocus();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(
      await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING }),
    ).toBeInTheDocument();
    expect(fake.callsOf('approvals.cancel')).toHaveLength(1);
    expect(onDecided).not.toHaveBeenCalled();
  });

  it('install step statuses and extension states are readable as text', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={{
          ...emptyInstallSteps(),
          elevation: { status: 'denied', errorCode: 'D_ELEVATION_DENIED' },
          register: { status: 'failed' },
        }}
        busy={false}
        errorCode="D_ELEVATION_DENIED"
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    const items = within(screen.getByRole('list', { name: 'Kurulum adımları' })).getAllByRole(
      'listitem',
    );
    expect(items[0]).toHaveTextContent('Reddedildi');
    expect(items[1]).toHaveTextContent('Başarısız');
    expect(items[2]).toHaveTextContent('Bekleniyor');
  });

  it('extension panel uses heading levels and text state badges', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'enabled',
        extension: [
          { browser: 'chrome', state: 'enabled' },
          { browser: 'edge', state: 'installed_disabled' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
      extensionItems: [makeExtensionMatch()],
    });
    renderD(<DExtensionPanel transport={fake.transport} dEnabled />);
    expect(
      await screen.findByRole('heading', { level: 2, name: D_EXT_HEADING }),
    ).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: 'Chrome' })).toBeInTheDocument();
    expect(screen.getAllByText(D_EXT_STATE_LABELS.enabled).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(D_EXT_STATE_LABELS.installed_disabled)).toBeInTheDocument();
    expect(screen.getByText(D_EXT_STATE_LABELS.not_installed)).toBeInTheDocument();
  });
});
