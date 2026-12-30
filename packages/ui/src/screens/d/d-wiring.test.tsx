/**
 * S5b — D module wiring into the real app shell: /monitoring route, "İzleme"
 * nav link, Panel D card and top-bar D indicator against the BE-shaped
 * MockTransport (the same state machine the S5a tests cover with dTestKit).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';
import { D_SAMPLE_PERIOD_ID } from '../../ipc/mock/fixtures';
import {
  D_ACTIVATION_READ,
  D_ACTIVATION_SUBMIT,
  D_APPROVAL_SUBMIT,
  D_APPROVAL_TITLE,
  D_CONSENT_DEVICE,
  D_CONSENT_SERVICE,
  D_DISABLED_OPEN_ACTIVATION,
  D_ENABLED_LABEL,
  D_PENDING_STOP_DECIDE,
  D_TABLE_LABEL,
} from './dCopy';

describe('S5b D module wiring', () => {
  it('"İzleme" is a live nav link to /monitoring; the route renders DScreen (E-41 disabled + retained records)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    renderApp(mock, '/monitoring');

    expect(await screen.findByRole('heading', { level: 1, name: 'İzleme' })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const link = within(nav).getByRole('link', { name: 'İzleme' });
    expect(link).toHaveAttribute('href', '#/monitoring');
    expect(link).toHaveAttribute('aria-current', 'page');
    expect(link.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    // E-41 closed state from the real mock transport.
    expect(
      await screen.findByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }),
    ).toBeInTheDocument();
    // Retained sample events are listed read-only while D is disabled.
    expect(await screen.findByRole('table', { name: D_TABLE_LABEL })).toBeInTheDocument();
    expect(screen.getByText(/storage\.googleapis\.com/)).toBeInTheDocument();
    expect(mock.getState().d.state).toBe('disabled');
  });

  it('activating D through the real UI enables the mock service, the top-bar indicator, the Panel card and the live stream', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/monitoring');

    await screen.findByRole('heading', { level: 1, name: 'İzleme' });
    await user.click(await screen.findByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_READ }));
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    const dialog = await screen.findByRole('dialog', { name: D_APPROVAL_TITLE });
    await user.click(within(dialog).getByRole('button', { name: D_APPROVAL_SUBMIT }));

    expect(await screen.findByText(D_ENABLED_LABEL)).toBeInTheDocument();
    expect(mock.getState().d.state).toBe('enabled');
    expect(mock.getState().d.active_period?.id).toBe(D_SAMPLE_PERIOD_ID);

    // evt.d.status invalidates the shell: the top-bar indicator reads d.status and shows the count.
    const indicator = await screen.findByTestId('d-indicator');
    await waitFor(() => expect(indicator).toHaveTextContent('İzleme etkin - 3 olay'));

    // Live evt.d.events batch reaches the E-45 alert card.
    mock.emitDEvents(
      [
        {
          id: 900,
          period_id: D_SAMPLE_PERIOD_ID,
          event: {
            event_uuid: 'live-wiring-1',
            ts_utc: '2026-12-21T11:04:40.000Z',
            app: { name: 'Google Chrome', path: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe' },
            dest: {
              host: 'upload.example.com',
              host_source: 'sni',
              sni: 'upload.example.com',
              ip: '203.0.113.9',
              port: 443,
              protocol: 'tcp',
            },
            direction: 'outbound',
            bytes_out: 4096,
            bytes_quality: 'exact',
            capture_backend: 'win_etw_kernel_network',
            content_visibility: 'not_visible',
            agent_version: '0.1.0',
          },
        },
      ],
      0,
    );
    expect(await screen.findByTestId('d-live-alert')).toHaveTextContent('upload.example.com');
    await waitFor(() =>
      expect(screen.getByText(D_ENABLED_LABEL).closest('p')).toHaveTextContent(
        'İzleme etkin - 4 olay',
      ),
    );

    // Panel D card reads the real d.status summary and links to /monitoring.
    await user.click(screen.getByRole('link', { name: 'Panel' }));
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const modules = screen.getByRole('list', { name: 'Modül durumu' });
    const dCard = within(modules).getAllByRole('listitem')[3]!;
    await waitFor(() => expect(within(dCard).getByText('Etkin - 4 olay')).toBeInTheDocument());
    expect(within(dCard).getByRole('link')).toHaveAttribute('href', '#/monitoring');
    expect(within(dCard).getByText('Kayıtlar İzleme ekranında.')).toBeInTheDocument();

    // The single top-bar [Durdur] stops D through runtime.stopAll (D6) and
    // leaves the period pending the keep/delete decision (E-47).
    const topIndicator = await screen.findByTestId('d-indicator');
    await user.click(within(topIndicator).getByRole('button', { name: 'Durdur' }));
    await waitFor(() => expect(mock.getState().d.state).toBe('disabled'));
    expect(mock.getState().d.pending_stop_period?.id).toBe(D_SAMPLE_PERIOD_ID);
    await waitFor(() => expect(screen.queryByTestId('d-indicator')).not.toBeInTheDocument());

    // Returning to /monitoring shows the pending keep/delete decision banner.
    await user.click(screen.getByRole('link', { name: 'İzleme' }));
    await screen.findByRole('heading', { level: 1, name: 'İzleme' });
    expect(await screen.findByRole('button', { name: D_PENDING_STOP_DECIDE })).toBeInTheDocument();
  });

  it('D enabled at boot: the Panel card and top-bar indicator use d.status without a prior activation', async () => {
    const mock = createMock({
      d: {
        status: {
          state: 'enabled',
          service_installed: true,
          service_running: true,
          active_period: {
            id: D_SAMPLE_PERIOD_ID,
            started_at: '2026-12-21T10:05:00.000Z',
            records_action: 'pending',
            event_count: 3,
          },
        },
      },
    });
    await seedReady(mock);
    renderApp(mock, '/');

    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const modules = screen.getByRole('list', { name: 'Modül durumu' });
    const dCard = within(modules).getAllByRole('listitem')[3]!;
    await waitFor(() => expect(within(dCard).getByText('Etkin - 3 olay')).toBeInTheDocument());
    const indicator = await screen.findByTestId('d-indicator');
    await waitFor(() => expect(indicator).toHaveTextContent('İzleme etkin - 3 olay'));
  });
});
