/**
 * E-47 - stop confirmation and the stored-records decision (keep / delete with
 * second confirmation, "Sonra sor" banner, D_NOT_ACTIVATED, D_SERVICE_UNAVAILABLE,
 * D_STOP_NOT_PENDING).
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { DStopDialog } from './DStopDialog';
import { DScreen } from './DScreen';
import { createDFake, makeEnabledStatus, makeEventItem, makePeriod, renderD } from './dTestKit';
import { dErrorMessage } from './dApi';
import {
  D_PENDING_STOP_DECIDE,
  D_STOP_APPLY,
  D_STOP_BUTTON,
  D_STOP_CHOICE_TITLE,
  D_STOP_CONFIRM_BODY,
  D_STOP_DELETE_CONFIRM_TITLE,
  D_STOP_KEEP_DESC,
  D_STOP_LATER,
  D_STOP_TITLE,
  D_STOPPED_HEADLINE,
  dStopChoiceQuestion,
  dStopDeleteConfirm,
} from './dCopy';

function renderStop(
  fake: ReturnType<typeof createDFake>,
  props: Partial<Parameters<typeof DStopDialog>[0]> = {},
) {
  const onStatusChanged = vi.fn();
  const onResolved = vi.fn();
  const onClose = vi.fn();
  const onStopped = vi.fn();
  const view = renderD(
    <DStopDialog
      transport={fake.transport}
      initialMode="confirm-stop"
      onStatusChanged={onStatusChanged}
      onResolved={onResolved}
      onClose={onClose}
      onStopped={onStopped}
      {...props}
    />,
  );
  return { ...view, onStatusChanged, onResolved, onClose, onStopped };
}

describe('E-47 DStopDialog', () => {
  it('asks for confirmation, stops, then offers keep (default) and resolves keep', async () => {
    const events = [makeEventItem({ uuid: 'evt-1' }), makeEventItem({ uuid: 'evt-2' })];
    const fake = createDFake({ status: makeEnabledStatus(), events });
    const { user, onStatusChanged, onResolved, onClose, onStopped } = renderStop(fake);

    expect(screen.getByRole('heading', { level: 2, name: D_STOP_TITLE })).toBeInTheDocument();
    expect(screen.getByText(D_STOP_CONFIRM_BODY)).toBeInTheDocument();
    expect(fake.callsOf('d.stop')).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: D_STOP_BUTTON }));

    expect(
      await screen.findByRole('heading', { level: 2, name: D_STOP_CHOICE_TITLE }),
    ).toBeInTheDocument();
    expect(screen.getByText(D_STOPPED_HEADLINE)).toBeInTheDocument();
    expect(screen.getByText(dStopChoiceQuestion(2))).toBeInTheDocument();
    const keepRadio = screen.getByRole('radio', { name: new RegExp(D_STOP_KEEP_DESC) });
    expect(keepRadio).toBeChecked();
    expect(fake.callsOf('d.stop')).toHaveLength(1);
    expect(onStopped).toHaveBeenCalledWith(
      expect.objectContaining({ period_id: 'period-1', event_count: 2, records_action: 'pending' }),
    );
    expect(onStatusChanged).toHaveBeenCalled();
    expect(fake.state.status.pending_stop_period?.id).toBe('period-1');

    await user.click(screen.getByRole('button', { name: D_STOP_APPLY }));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(fake.callsOf('d.resolveStopChoice')[0]).toEqual({
      period_id: 'period-1',
      action: 'keep',
    });
    expect(onResolved).toHaveBeenCalledWith(
      expect.objectContaining({ records_action: 'kept', deleted_events: 0 }),
    );
    // Keep never deletes events.
    expect(fake.state.events).toHaveLength(2);
    expect(fake.state.status.pending_stop_period).toBeUndefined();
  });

  it('requires the second confirmation for delete; [Vazgeç] returns to keep', async () => {
    const events = [makeEventItem({ uuid: 'evt-1' }), makeEventItem({ uuid: 'evt-2' })];
    const pending = makePeriod({ event_count: 2 });
    const fake = createDFake({
      status: makeEnabledStatus({ pending_stop_period: pending }),
      events,
    });
    const { user, onResolved, onClose } = renderStop(fake, {
      initialMode: 'records-choice',
      pendingPeriod: pending,
    });

    // No d.stop call in records-choice mode.
    expect(fake.callsOf('d.stop')).toHaveLength(0);
    await user.click(screen.getByRole('radio', { name: /kalıcı olarak silinir/ }));
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent(D_STOP_DELETE_CONFIRM_TITLE);
    expect(alert).toHaveTextContent(dStopDeleteConfirm(2));
    expect(fake.callsOf('d.resolveStopChoice')).toHaveLength(0);

    // Back out of the delete confirmation.
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: new RegExp(D_STOP_KEEP_DESC) })).toBeChecked();

    // Confirm delete for real.
    await user.click(screen.getByRole('radio', { name: /kalıcı olarak silinir/ }));
    await user.click(screen.getByRole('button', { name: 'Sil' }));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(fake.callsOf('d.resolveStopChoice')[0]).toEqual({
      period_id: 'period-1',
      action: 'delete',
    });
    expect(onResolved).toHaveBeenCalledWith(
      expect.objectContaining({ records_action: 'deleted', deleted_events: 2 }),
    );
    expect(fake.state.events).toHaveLength(0);
  });

  it('[Sonra sor] closes the dialog without a decision', async () => {
    const fake = createDFake({
      status: makeEnabledStatus({ pending_stop_period: makePeriod({ event_count: 3 }) }),
    });
    const { user, onClose } = renderStop(fake, {
      initialMode: 'records-choice',
      pendingPeriod: makePeriod({ event_count: 3 }),
    });
    await user.click(screen.getByRole('button', { name: D_STOP_LATER }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(fake.callsOf('d.resolveStopChoice')).toHaveLength(0);
    expect(fake.state.status.pending_stop_period?.records_action).toBe('pending');
  });

  it('D_NOT_ACTIVATED: shows the message, disables [Durdur] and offers [Durumu yenile]', async () => {
    const fake = createDFake({ status: makeEnabledStatus({ state: 'disabled' }) });
    const { user, onStatusChanged, onClose } = renderStop(fake);
    await user.click(screen.getByRole('button', { name: D_STOP_BUTTON }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(dErrorMessage('D_NOT_ACTIVATED'));
    expect(screen.getByRole('button', { name: D_STOP_BUTTON })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Durumu yenile' }));
    expect(onStatusChanged).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
  });

  it('D_SERVICE_UNAVAILABLE keeps the dialog open with the message and allows retry', async () => {
    const fake = createDFake({ status: makeEnabledStatus() });
    fake.failNext('d.stop', { code: 'D_SERVICE_UNAVAILABLE', message: 'no answer' });
    const { user } = renderStop(fake);
    await user.click(screen.getByRole('button', { name: D_STOP_BUTTON }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(dErrorMessage('D_SERVICE_UNAVAILABLE'));
    // The dialog stays open; retry stops successfully.
    await user.click(screen.getByRole('button', { name: D_STOP_BUTTON }));
    expect(
      await screen.findByRole('heading', { level: 2, name: D_STOP_CHOICE_TITLE }),
    ).toBeInTheDocument();
  });

  it('D_STOP_NOT_PENDING shows the honest decision error without closing', async () => {
    const pending = makePeriod({ event_count: 1 });
    const fake = createDFake({
      status: makeEnabledStatus({ pending_stop_period: pending }),
    });
    fake.failNext('d.resolveStopChoice', { code: 'D_STOP_NOT_PENDING', message: 'not pending' });
    const { user, onClose } = renderStop(fake, {
      initialMode: 'records-choice',
      pendingPeriod: pending,
    });
    await user.click(screen.getByRole('button', { name: D_STOP_APPLY }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(dErrorMessage('D_STOP_NOT_PENDING'));
    expect(onClose).not.toHaveBeenCalled();
    // [Sonra sor] still closes it.
    await user.click(screen.getByRole('button', { name: D_STOP_LATER }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('E-47 stop flow in DScreen', () => {
  it('stops via the live bar, keeps the pending banner after [Sonra sor], then deletes from the banner', async () => {
    const events = [
      makeEventItem({ uuid: 'evt-1', id: 1 }),
      makeEventItem({ uuid: 'evt-2', id: 2, appName: 'DBeaver', host: 'db.example.com' }),
    ];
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
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByText('İzleme etkin');

    const dialog = () => screen.getByRole('dialog');
    await user.click(screen.getByRole('button', { name: D_STOP_BUTTON }));
    await within(dialog()).findByRole('heading', { level: 2, name: D_STOP_TITLE });
    await user.click(within(dialog()).getByRole('button', { name: D_STOP_BUTTON }));
    await within(dialog()).findByRole('heading', { level: 2, name: D_STOP_CHOICE_TITLE });
    await user.click(within(dialog()).getByRole('button', { name: D_STOP_LATER }));

    // Disabled E-41 + pending decision banner.
    expect(await screen.findByRole('button', { name: D_PENDING_STOP_DECIDE })).toBeInTheDocument();
    expect(screen.getByText(/Saklanan 2 olay kaydı için kayıt kararı bekleniyor/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: D_PENDING_STOP_DECIDE }));
    const reopened = await screen.findByRole('dialog');
    await within(reopened).findByRole('heading', { level: 2, name: D_STOP_CHOICE_TITLE });
    await user.click(within(reopened).getByRole('radio', { name: /kalıcı olarak silinir/ }));
    expect(within(reopened).getByRole('alert')).toHaveTextContent(dStopDeleteConfirm(2));
    await user.click(within(reopened).getByRole('button', { name: 'Sil' }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(await screen.findByText('Kayıtlar silindi (2 olay).')).toBeInTheDocument();
    expect(fake.state.events).toHaveLength(0);
    expect(fake.state.status.pending_stop_period).toBeUndefined();
    // The retained explorer is now empty in the disabled state.
    expect(await screen.findByText('Korunan olay kaydı yok.')).toBeInTheDocument();
  });
});
