/**
 * E-41 / E-45 / E-46 - DScreen states: disabled, enabling/unsupported, enabled
 * explorer (live alerts, filters, pagination <= 200, extension rows, detail
 * drawer, selection + delete with confirmations), error state and event
 * invalidations.
 */
import { describe, expect, it } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { DScreen } from './DScreen';
import { dErrorMessage } from './dApi';
import {
  D_DISABLED_HEADLINE,
  D_DISABLED_LAST_ERROR_TITLE,
  D_DISABLED_NOT_SEES,
  D_DISABLED_OPEN_ACTIVATION,
  D_DISABLED_OWNER_NOTE,
  D_DISABLED_SEES,
  D_DELETE_ALL,
  D_DELETE_ALL_CONFIRM,
  D_DELETE_CONFIRM_BUTTON,
  D_DELETE_CONFIRM_TITLE,
  D_DELETE_ERROR_TITLE,
  D_DELETE_SELECTED,
  D_DETAIL_CONTENT_NOTE,
  D_DETAIL_DELETE,
  D_DETAIL_NO_INTERCEPT_NOTE,
  D_DETAIL_TITLE,
  D_INSTALL_GUIDE_LINUX,
  D_EVENTS_EMPTY,
  D_EVENTS_EMPTY_NOTE,
  D_EVENTS_FILTER_EMPTY,
  D_EVENTS_LOAD_MORE,
  D_FILTER_APPLY,
  D_FILTER_CLEAR,
  D_LIVE_ALERT_LABEL,
  D_PAUSE_STREAM,
  D_RESUME_STREAM,
  D_RETAINED_EMPTY,
  D_RETRY,
  D_SELECT_ALL,
  D_STREAM_PAUSED,
  D_STATUS_ERROR_TITLE,
  D_TABLE_LABEL,
  dDeleteSelectedConfirm,
  dDeletedMessage,
  dEventsDroppedWarning,
  dLiveAlertBatch,
  dRetentionLine,
  dSelectEventLabel,
  dSelectedCount,
  formatBytesWithExact,
} from './dCopy';
import {
  createDFake,
  makeEnabledStatus,
  makeEventItem,
  makeExtensionMatch,
  makeStatus,
  renderD,
} from './dTestKit';

function tbodyRows(): HTMLElement[] {
  const table = screen.getByRole('table', { name: D_TABLE_LABEL });
  return within(table)
    .getAllByRole('row')
    .filter((row) => row.closest('thead') === null);
}

describe('E-41 disabled state', () => {
  it('explains that monitoring is off and opens the activation information', async () => {
    const fake = createDFake();
    const { user } = renderD(<DScreen transport={fake.transport} />);

    expect(
      await screen.findByRole('heading', { level: 1, name: 'İzleme' }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole('heading', { level: 2, name: D_DISABLED_HEADLINE }),
    ).toBeInTheDocument();
    expect(screen.getByText(D_DISABLED_SEES)).toBeInTheDocument();
    expect(screen.getByText(D_DISABLED_NOT_SEES)).toBeInTheDocument();
    expect(screen.getByText(D_DISABLED_OWNER_NOTE)).toBeInTheDocument();
    expect(screen.getByText(D_RETAINED_EMPTY)).toBeInTheDocument();
    expect(fake.callsOf('d.events.list')).toHaveLength(1);

    await user.click(screen.getByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }));
    expect(
      await screen.findByRole('heading', {
        level: 2,
        name: 'Arka plan servisi hakkında bilmeniz gerekenler',
      }),
    ).toBeInTheDocument();
  });

  it('unsupported kernel: shows the Linux guide and disables activation with a reason', async () => {
    const fake = createDFake({
      status: makeStatus({ supported: false, unsupported_reason_code: 'UNSUPPORTED_KERNEL' }),
    });
    renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('heading', { level: 2, name: D_DISABLED_HEADLINE });
    const button = screen.getByRole('button', { name: D_DISABLED_OPEN_ACTIVATION });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(/Bu sistemde D izleme etkinleştirilemez\./);
    expect(screen.getByText(D_INSTALL_GUIDE_LINUX)).toBeInTheDocument();
    expect(screen.getAllByText(/çekirdek 5\.8 veya üzeri ve BTF/).length).toBeGreaterThanOrEqual(1);
  });

  it('shows the previous activation failure with its guide', async () => {
    const fake = createDFake({
      status: makeStatus({ last_error_code: 'D_ELEVATION_DENIED' }),
    });
    renderD(<DScreen transport={fake.transport} />);
    expect(
      await screen.findByText(D_DISABLED_LAST_ERROR_TITLE),
    ).toBeInTheDocument();
    expect(screen.getByText(dErrorMessage('D_ELEVATION_DENIED'))).toBeInTheDocument();
    expect(
      screen.getByText(
        'Bu işlem için yönetici haklarına sahip değilsiniz. Yöneticinizden Duyarga D servisini etkinleştirmesini isteyin.',
      ),
    ).toBeInTheDocument();
  });

  it('status read failure shows a retryable error', async () => {
    const fake = createDFake();
    fake.failNext('d.status', { code: 'DB_ERROR', message: 'db' });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(D_STATUS_ERROR_TITLE);
    await user.click(screen.getByRole('button', { name: D_RETRY }));
    expect(
      await screen.findByRole('heading', { level: 2, name: D_DISABLED_HEADLINE }),
    ).toBeInTheDocument();
  });
});

describe('E-45 enabled explorer', () => {
  it('shows the live bar, retention line and the empty state when no events exist', async () => {
    const fake = createDFake({ status: makeEnabledStatus() });
    renderD(<DScreen transport={fake.transport} />);
    expect(await screen.findByText('İzleme etkin')).toBeInTheDocument();
    expect(screen.getByText('İzleme etkin').closest('p')).toHaveTextContent('İzleme etkin - 0 olay');
    expect(await screen.findByText(D_EVENTS_EMPTY)).toBeInTheDocument();
    expect(screen.getByText(D_EVENTS_EMPTY_NOTE)).toBeInTheDocument();
    expect(screen.getByText(dRetentionLine(30, 1_000_000))).toBeInTheDocument();
    expect(fake.callsOf('d.events.list')[0]).toEqual({ filter: {}, limit: 200 });
  });

  it('renders the event table, extension matches and independent extension rows', async () => {
    const match = makeExtensionMatch({
      site_host: 'storage.googleapis.com',
      field_types: ['email', 'text'],
      files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    });
    const events = [
      makeEventItem({
        uuid: 'evt-1',
        id: 1,
        ts: '2026-12-30T08:19:58Z',
        appName: 'Google Chrome',
        host: 'storage.googleapis.com',
        bytes: 2_516_582,
        extensionMatch: match,
      }),
      makeEventItem({
        uuid: 'evt-2',
        id: 2,
        ts: '2026-12-30T08:19:50Z',
        appName: 'DBeaver 24.0.2',
        host: 'db.anadolulojistik.com.tr',
        ip: '10.20.0.5',
        bytes: 497_664,
        extensionMatch: undefined,
      }),
    ];
    const independent = makeExtensionMatch({
      event_id: 'ext-independent',
      site_host: 'forms.example.com',
      browser: 'firefox',
      kind: 'xhr_submit',
      field_types: ['email', 'password', 'text'],
      observed_at: '2026-12-30T08:18:00Z',
    });
    const fake = createDFake({
      status: makeEnabledStatus({
        active_period: {
          id: 'period-1',
          started_at: '2026-12-30T08:20:00Z',
          records_action: 'pending',
          event_count: 2,
        },
      }),
      events,
      extensionItems: [independent],
    });
    renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });

    const headers = screen.getAllByRole('columnheader').map((cell) => cell.textContent);
    expect(headers).toEqual(['', 'Zaman', 'Uygulama', 'Hedef', 'Bayt', 'Yön', 'İçerik']);

    const rows = tbodyRows();
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveAttribute('data-event-uuid', 'evt-1');
    expect(rows[0]).toHaveTextContent('11:19:58');
    expect(rows[0]).toHaveTextContent('Google Chrome');
    expect(rows[0]).toHaveTextContent('storage.googleapis.com');
    expect(rows[0]).toHaveTextContent('2,4 MB');
    expect(rows[0]).toHaveTextContent('giden');
    expect(rows[0]).toHaveTextContent('İçerik görünmüyor');
    expect(rows[0]).toHaveTextContent('Web gönderimi (tarayıcı eklentisi)');
    expect(rows[0]).toHaveTextContent('e-posta, metin');
    expect(rows[0]).toHaveTextContent('teklif-2026.pdf (application/pdf)');

    expect(rows[1]).toHaveTextContent('DBeaver 24.0.2');
    expect(rows[1]).toHaveTextContent('486 KB');
    expect(rows[1]).not.toHaveTextContent('Web gönderimi (tarayıcı eklentisi)');

    // Independent extension rows (unmatched submissions).
    expect(
      screen.getByRole('heading', { level: 3, name: 'Web gönderimi (tarayıcı eklentisi)' }),
    ).toBeInTheDocument();
    expect(screen.getByText(/forms\.example\.com/)).toBeInTheDocument();
    expect(screen.getByText(/Firefox/)).toBeInTheDocument();
    expect(screen.getByText(/XHR gönderimi/)).toBeInTheDocument();
    expect(screen.getByText(/e-posta, parola, metin/)).toBeInTheDocument();
    expect(screen.getByText('İzleme etkin')).toBeInTheDocument();
  });

  it('filters by app / time range / custom date, shows the filter-empty state and clears filters', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [
        makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z', appName: 'Google Chrome' }),
        makeEventItem({ uuid: 'evt-2', id: 2, ts: '2026-12-30T08:19:50Z', appName: 'DBeaver', host: 'db.example.com' }),
        makeEventItem({ uuid: 'evt-3', id: 3, ts: '2026-12-30T08:19:40Z', appName: 'Google Chrome', host: 'other.example.com' }),
      ],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });
    expect(tbodyRows()).toHaveLength(3);

    await user.type(screen.getByLabelText('Uygulama'), 'DBeaver');
    await user.click(screen.getByRole('button', { name: D_FILTER_APPLY }));
    await waitFor(() => expect(tbodyRows()).toHaveLength(1));
    expect(fake.callsOf('d.events.list').at(-1)?.filter).toEqual({ app_name: 'DBeaver' });
    expect(tbodyRows()[0]).toHaveTextContent('DBeaver');

    // Time range preset adds from_utc.
    await user.selectOptions(screen.getByLabelText('Zaman aralığı'), '15m');
    await user.click(screen.getByRole('button', { name: D_FILTER_APPLY }));
    await waitFor(() => {
      const filter = fake.callsOf('d.events.list').at(-1)?.filter as Record<string, string>;
      expect(filter.app_name).toBe('DBeaver');
      expect(filter.from_utc).toMatch(/Z$/);
    });

    // Custom range with a valid local datetime value.
    await user.selectOptions(screen.getByLabelText('Zaman aralığı'), 'custom');
    const fromInput = screen.getByLabelText('Başlangıç');
    fireEvent.change(fromInput, { target: { value: '2026-12-30T08:00' } });
    await user.click(screen.getByRole('button', { name: D_FILTER_APPLY }));
    await waitFor(() => {
      const filter = fake.callsOf('d.events.list').at(-1)?.filter as Record<string, string>;
      expect(filter.from_utc).toMatch(/Z$/);
      expect(filter.to_utc).toBeUndefined();
    });

    // Filter with no matches.
    await user.clear(screen.getByLabelText('Uygulama'));
    await user.type(screen.getByLabelText('Hedef alan adı'), 'nope.invalid');
    await user.clear(screen.getByLabelText('Başlangıç'));
    await user.selectOptions(screen.getByLabelText('Zaman aralığı'), 'all');
    await user.click(screen.getByRole('button', { name: D_FILTER_APPLY }));
    expect(await screen.findByText(D_EVENTS_FILTER_EMPTY)).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: D_TABLE_LABEL })).not.toBeInTheDocument();

    // Clear resets the filter and restores all rows.
    await user.click(screen.getAllByRole('button', { name: D_FILTER_CLEAR })[0]!);
    await waitFor(() => expect(tbodyRows()).toHaveLength(3));
    expect(fake.callsOf('d.events.list').at(-1)?.filter).toEqual({});
    expect(screen.getByLabelText('Uygulama')).toHaveValue('');
  });

  it('sends dest_ip and period_id together (AND filters)', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [
        makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z', ip: '142.250.1.1' }),
        makeEventItem({
          uuid: 'evt-2',
          id: 2,
          ts: '2026-12-30T08:19:50Z',
          appName: 'DBeaver',
          host: 'db.example.com',
          ip: '10.0.0.9',
          periodId: 'period-1',
        }),
      ],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });

    await user.type(screen.getByLabelText('Hedef IP'), '10.0.0.9');
    await user.type(screen.getByLabelText('Dönem (period_id)'), 'period-1');
    await user.click(screen.getByRole('button', { name: D_FILTER_APPLY }));

    await waitFor(() => expect(tbodyRows()).toHaveLength(1));
    expect(fake.callsOf('d.events.list').at(-1)?.filter).toEqual({
      dest_ip: '10.0.0.9',
      period_id: 'period-1',
    });
    expect(tbodyRows()[0]).toHaveTextContent('DBeaver');
  });

  it('paginates with next_cursor and merges pages without duplicates', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [
        makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z' }),
        makeEventItem({ uuid: 'evt-2', id: 2, ts: '2026-12-30T08:19:50Z' }),
        makeEventItem({ uuid: 'evt-3', id: 3, ts: '2026-12-30T08:19:40Z' }),
      ],
      pageSizeOverride: 2,
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });
    expect(tbodyRows()).toHaveLength(2);

    await user.click(screen.getByRole('button', { name: D_EVENTS_LOAD_MORE }));
    await waitFor(() => expect(tbodyRows()).toHaveLength(3));
    expect(fake.callsOf('d.events.list').at(-1)).toEqual({
      filter: {},
      cursor: 'cur-2',
      limit: 200,
    });
    expect(screen.queryByRole('button', { name: D_EVENTS_LOAD_MORE })).not.toBeInTheDocument();
  });

  it('deletes selected events after confirmation, reports errors and deletes all', async () => {
    const fake = createDFake({
      status: makeEnabledStatus({
        active_period: {
          id: 'period-1',
          started_at: '2026-12-30T08:20:00Z',
          records_action: 'pending',
          event_count: 2,
        },
      }),
      events: [
        makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z', appName: 'Google Chrome' }),
        makeEventItem({ uuid: 'evt-2', id: 2, ts: '2026-12-30T08:19:50Z', appName: 'DBeaver', host: 'db.example.com' }),
      ],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });

    const selectAll = screen.getByLabelText(D_SELECT_ALL) as HTMLInputElement;
    expect(selectAll.checked).toBe(false);
    expect(selectAll.indeterminate).toBe(false);

    await user.click(
      screen.getByLabelText(dSelectEventLabel('Google Chrome', 'storage.googleapis.com')),
    );
    expect(screen.getByText(dSelectedCount(1))).toBeInTheDocument();
    expect(selectAll.checked).toBe(false);
    expect(selectAll.indeterminate).toBe(true);

    // Selected delete: cancel first, then confirm with a simulated failure.
    await user.click(screen.getByRole('button', { name: D_DELETE_SELECTED }));
    let dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { level: 2, name: D_DELETE_CONFIRM_TITLE })).toBeInTheDocument();
    expect(within(dialog).getByText(dDeleteSelectedConfirm(1))).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(fake.callsOf('d.events.delete')).toHaveLength(0);

    fake.failNext('d.events.delete', { code: 'DB_ERROR', message: 'db' });
    await user.click(screen.getByRole('button', { name: D_DELETE_SELECTED }));
    dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: D_DELETE_CONFIRM_BUTTON }));
    const alert = await within(dialog).findByRole('alert');
    expect(alert).toHaveTextContent(D_DELETE_ERROR_TITLE);
    expect(fake.state.events).toHaveLength(2);

    // Retry succeeds.
    await user.click(within(dialog).getByRole('button', { name: D_DELETE_CONFIRM_BUTTON }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText(dDeletedMessage(1))).toBeInTheDocument();
    expect(fake.state.events.map((item) => item.event.event_uuid)).toEqual(['evt-2']);
    await waitFor(() => expect(tbodyRows()).toHaveLength(1));

    // Select all (one remaining row) and delete everything.
    await user.click(screen.getByLabelText(D_SELECT_ALL));
    expect(screen.getByText(dSelectedCount(1))).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: D_DELETE_ALL }));
    dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(D_DELETE_ALL_CONFIRM)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: D_DELETE_CONFIRM_BUTTON }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(fake.callsOf('d.events.deleteAll')).toHaveLength(1);
    expect(await screen.findByText(D_EVENTS_EMPTY)).toBeInTheDocument();
  });

  it('opens E-46 detail via d.events.get, highlights not-visible content and deletes the record', async () => {
    const match = makeExtensionMatch({
      site_host: 'storage.googleapis.com',
      field_types: ['email', 'text'],
      files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    });
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [
        makeEventItem({
          uuid: 'evt-1',
          id: 1,
          ts: '2026-12-30T08:19:58Z',
          appPath: 'C:\\Program Files\\Google\\Chrome\\chrome.exe',
          signer: 'Google LLC',
          pid: 4242,
          host: 'storage.googleapis.com',
          sni: 'storage.googleapis.com',
          ip: '142.250.1.1',
          port: 443,
          protocol: 'tcp',
          bytes: 2_516_582,
          extensionMatch: match,
        }),
      ],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });

    await user.click(screen.getByRole('button', { name: '11:19:58' }));
    const drawer = await screen.findByRole('dialog');
    expect(within(drawer).getByRole('heading', { level: 2, name: D_DETAIL_TITLE })).toBeInTheDocument();
    await waitFor(() => expect(fake.callsOf('d.events.get')).toHaveLength(1));
    expect(fake.callsOf('d.events.get')[0]).toEqual({ event_uuid: 'evt-1' });

    expect(within(drawer).getByText('Google Chrome')).toBeInTheDocument();
    expect(within(drawer).getByText('C:\\Program Files\\Google\\Chrome\\chrome.exe')).toBeInTheDocument();
    expect(within(drawer).getByText('Google LLC')).toBeInTheDocument();
    expect(within(drawer).getByText('4242')).toBeInTheDocument();
    expect(within(drawer).getAllByText('SNI').length).toBeGreaterThanOrEqual(1);
    expect(within(drawer).getByText('142.250.1.1')).toBeInTheDocument();
    expect(within(drawer).getByText('443')).toBeInTheDocument();
    expect(within(drawer).getByText('TCP')).toBeInTheDocument();
    expect(within(drawer).getByText(formatBytesWithExact(2_516_582, 'exact'))).toBeInTheDocument();
    expect(within(drawer).getByText('kesin')).toBeInTheDocument();
    expect(within(drawer).getByText('Windows ETW (çekirdek ağ)')).toBeInTheDocument();
    expect(within(drawer).getByText(D_DETAIL_CONTENT_NOTE)).toBeInTheDocument();
    expect(within(drawer).getByText(D_DETAIL_NO_INTERCEPT_NOTE)).toBeInTheDocument();
    expect(
      within(drawer).getByRole('heading', {
        level: 3,
        name: 'Web gönderimi (tarayıcı eklentisi)',
      }),
    ).toBeInTheDocument();
    expect(within(drawer).getByText('e-posta, metin')).toBeInTheDocument();
    expect(within(drawer).getByText('teklif-2026.pdf (application/pdf)')).toBeInTheDocument();
    expect(within(drawer).getByText('Sayfa içeriği ve alan değerleri kaydedilmedi.')).toBeInTheDocument();

    // Delete this record from the drawer -> confirmation -> delete single.
    await user.click(within(drawer).getByRole('button', { name: D_DETAIL_DELETE }));
    const confirm = await screen.findByRole('dialog');
    expect(within(confirm).getByText(dDeleteSelectedConfirm(1))).toBeInTheDocument();
    await user.click(within(confirm).getByRole('button', { name: D_DELETE_CONFIRM_BUTTON }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(fake.callsOf('d.events.delete')[0]).toEqual({ event_uuids: ['evt-1'] });
    expect(fake.state.events).toHaveLength(0);
    expect(await screen.findByText(D_EVENTS_EMPTY)).toBeInTheDocument();

  });

  it('streams evt.d.events batches into the live alert and list, warns on dropped and caps at 200', async () => {
    const fake = createDFake({
      status: makeEnabledStatus({
        active_period: {
          id: 'period-1',
          started_at: '2026-12-30T08:20:00Z',
          records_action: 'pending',
          event_count: 1,
        },
      }),
      events: [makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z' })],
    });
    renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });
    const alertCard = screen.getByTestId('d-live-alert');

    // Single live event: live alert card + new row at the top + count grows.
    const live = makeEventItem({
      uuid: 'live-1',
      id: 10,
      ts: '2026-12-30T08:20:05Z',
      appName: 'curl',
      host: 'api.example.com',
      bytes: 2048,
    });
    fake.emit('evt.d.events', { events: [live], dropped: 0 });
    await waitFor(() => {
      expect(alertCard).toHaveTextContent(D_LIVE_ALERT_LABEL);
      expect(alertCard).toHaveTextContent('curl → api.example.com');
      expect(alertCard).toHaveTextContent('2 KB (2.048 bayt)');
      expect(alertCard).toHaveTextContent('giden');
    });
    expect(tbodyRows()).toHaveLength(2);
    expect(tbodyRows()[0]).toHaveAttribute('data-event-uuid', 'live-1');
    expect(screen.getByText('İzleme etkin').closest('p')).toHaveTextContent('İzleme etkin - 2 olay');

    // Batch of two: batched announcement sentence.
    fake.emit('evt.d.events', {
      events: [
        makeEventItem({ uuid: 'live-2', id: 11, ts: '2026-12-30T08:20:06Z', appName: 'curl' }),
        makeEventItem({ uuid: 'live-3', id: 12, ts: '2026-12-30T08:20:06Z', appName: 'curl' }),
      ],
      dropped: 0,
    });
    await waitFor(() => {
      expect(alertCard).toHaveTextContent(dLiveAlertBatch(2));
    });
    expect(tbodyRows()).toHaveLength(4);

    // Dropped events produce a warning (role=alert).
    fake.emit('evt.d.events', { events: [], dropped: 3 });
    expect(await screen.findByText(dEventsDroppedWarning(3))).toBeInTheDocument();

    // A 200-event batch fills the list to the 200 page limit.
    const batch = Array.from({ length: 200 }, (_, index) =>
      makeEventItem({
        uuid: `bulk-${index}`,
        id: 100 + index,
        ts: '2026-12-30T08:20:10Z',
        appName: 'bulk-app',
      }),
    );
    fake.emit('evt.d.events', { events: batch, dropped: 0 });
    await waitFor(() => expect(tbodyRows()).toHaveLength(200));
    expect(tbodyRows()[0]).toHaveAttribute('data-event-uuid', 'bulk-0');
    // Filtering keeps only matching live events in the visible list.
  });

  it('pause keeps recording but buffers the visual stream; resume flushes the buffer', async () => {
    const fake = createDFake({
      status: makeEnabledStatus(),
      events: [makeEventItem({ uuid: 'evt-1', id: 1, ts: '2026-12-30T08:19:58Z' })],
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('table', { name: D_TABLE_LABEL });
    const alertCard = screen.getByTestId('d-live-alert');

    await user.click(screen.getByRole('button', { name: D_PAUSE_STREAM }));
    expect(screen.getByRole('button', { name: D_RESUME_STREAM })).toBeInTheDocument();

    fake.emit('evt.d.events', {
      events: [makeEventItem({ uuid: 'live-9', id: 9, ts: '2026-12-30T08:20:30Z', appName: 'curl' })],
      dropped: 0,
    });
    await waitFor(() => {
      expect(alertCard).toHaveTextContent(D_STREAM_PAUSED);
      expect(alertCard).toHaveTextContent('1 yeni olay birikti');
    });
    // Visual list unchanged while paused.
    expect(tbodyRows()).toHaveLength(1);

    await user.click(screen.getByRole('button', { name: D_RESUME_STREAM }));
    await waitFor(() => {
      expect(tbodyRows()).toHaveLength(2);
      expect(alertCard).toHaveTextContent('curl');
    });
    expect(tbodyRows()[0]).toHaveAttribute('data-event-uuid', 'live-9');
  });

  it('refetches d.status on evt.d.status invalidation', async () => {
    const fake = createDFake();
    renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('heading', { level: 2, name: D_DISABLED_HEADLINE });
    const before = fake.callsOf('d.status').length;

    fake.state.status.state = 'enabled';
    fake.state.status.service_running = true;
    fake.state.status.active_period = {
      id: 'period-1',
      started_at: '2026-12-30T08:20:00Z',
      records_action: 'pending',
      event_count: 0,
    };
    fake.emit('evt.d.status', { state: 'enabled', lost_events: 0 });

    await waitFor(() => expect(fake.callsOf('d.status').length).toBeGreaterThan(before));
    expect(await screen.findByText('İzleme etkin')).toBeInTheDocument();
    expect(await screen.findByText(D_EVENTS_EMPTY)).toBeInTheDocument();
  });

  it('error state shows the stream-lost line, the last event time and a retry', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'error',
        last_error_code: 'D_SERVICE_UNAVAILABLE',
        last_event_at: '2026-12-30T08:30:02Z',
        service_installed: true,
      }),
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Olay akışı kesildi: servis yanıt vermiyor. Son olay: 11:30:02.',
    );
    expect(alert).toHaveTextContent(dErrorMessage('D_SERVICE_UNAVAILABLE'));
    const before = fake.callsOf('d.status').length;
    await user.click(screen.getByRole('button', { name: D_RETRY }));
    await waitFor(() => expect(fake.callsOf('d.status').length).toBeGreaterThan(before));
  });

  it('error state with D_PERMISSION_REQUIRED shows the macOS system extension guide', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'error',
        last_error_code: 'D_PERMISSION_REQUIRED',
        platform: 'macos',
      }),
    });
    renderD(<DScreen transport={fake.transport} />);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(dErrorMessage('D_PERMISSION_REQUIRED'));
    expect(alert).toHaveTextContent('Sistem Ayarları > Gizlilik ve Güvenlik');
  });

  it('switches to the extension tab (E-48) with D state propagated', async () => {
    const fake = createDFake({
      status: makeEnabledStatus({
        extension: [
          { browser: 'chrome', state: 'installed_disabled' },
          { browser: 'edge', state: 'not_installed' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByText('İzleme etkin');
    await user.click(screen.getByRole('tab', { name: 'Tarayıcı eklentisi' }));
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Tarayıcı eklentisi' }),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Etkinleştir' })).toBeEnabled();
    expect(screen.getByRole('heading', { level: 3, name: 'Chrome' })).toBeInTheDocument();
  });
});

