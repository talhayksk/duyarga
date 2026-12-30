/**
 * Test kit for the D module screens (S5a): an in-memory BE-shaped Transport
 * fake covering `d.*`, `consents.*` and `approvals.*`, plus deterministic
 * fixtures. S5b replaces the runtime MockTransport; this helper stays test-only
 * (not matched by the vitest include pattern).
 */
import type { ReactElement } from 'react';
import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type {
  Approval,
  ApprovalsDecideParams,
  ApprovalsDecideResult,
  Consent,
  ConsentGrantParams,
  DApp,
  DEvent,
  DEventItem,
  DExtensionMatch,
  DExtensionStatus,
  DMonitoringPeriod,
  DPrepareActivateParams,
  DPrepareActivateResult,
  DResolveStopChoiceParams,
  DResolveStopChoiceResult,
  DStatus,
  DStopResult,
  EventListener,
  IpcRequest,
  Transport,
} from '../../ipc/contract';

export const D_NOW = '2026-12-30T08:20:00Z';
export const D_LATER = '2026-12-30T08:25:00Z';
export const D_PERIOD_ID = 'period-1';

export type InstallOutcome =
  | 'ok'
  | 'elevation_denied'
  | 'permission_required'
  | 'install_failed'
  | 'unsupported_kernel';

export function makeExtensionStatuses(): DExtensionStatus[] {
  return [
    { browser: 'chrome', state: 'not_installed' },
    { browser: 'edge', state: 'not_installed' },
    { browser: 'firefox', state: 'not_installed' },
  ];
}

export function makeStatus(partial: Partial<DStatus> = {}): DStatus {
  return {
    state: 'disabled',
    platform: 'windows',
    supported: true,
    service_installed: false,
    service_running: false,
    lost_events: 0,
    retention_days: 30,
    retention_max_events: 1_000_000,
    extension: makeExtensionStatuses(),
    ...partial,
  };
}

export function makeEnabledStatus(partial: Partial<DStatus> = {}): DStatus {
  const period: DMonitoringPeriod = {
    id: D_PERIOD_ID,
    started_at: D_NOW,
    records_action: 'pending',
    event_count: 0,
  };
  return makeStatus({
    state: 'enabled',
    service_installed: true,
    service_running: true,
    service_version: '0.1.0',
    enabled_at: D_NOW,
    started_at: D_NOW,
    active_period: period,
    consent_id: 'consent-d_activation-1',
    ...partial,
  });
}

export function makePeriod(partial: Partial<DMonitoringPeriod> = {}): DMonitoringPeriod {
  return {
    id: D_PERIOD_ID,
    started_at: D_NOW,
    ended_at: D_LATER,
    stop_reason: 'user_stop',
    records_action: 'pending',
    event_count: 1284,
    ...partial,
  };
}

export interface EventArgs {
  uuid?: string;
  id?: number;
  ts?: string;
  appName?: string;
  appPath?: string;
  signer?: string;
  bundleId?: string;
  pid?: number;
  host?: string;
  hostSource?: DEvent['dest']['host_source'];
  sni?: string;
  ip?: string;
  port?: number;
  protocol?: DEvent['dest']['protocol'];
  bytes?: number;
  quality?: DEvent['bytes_quality'];
  backend?: DEvent['capture_backend'];
  periodId?: string;
  extensionMatch?: DExtensionMatch;
}

export function makeEventItem(args: EventArgs = {}): DEventItem {
  const app: DApp = {
    name: args.appName ?? 'Google Chrome',
    ...(args.appPath !== undefined ? { path: args.appPath } : { path: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe' }),
    ...(args.signer !== undefined ? { signer: args.signer } : { signer: 'Google LLC' }),
    ...(args.bundleId !== undefined ? { bundle_id: args.bundleId } : {}),
  };
  const event: DEvent = {
    event_uuid: args.uuid ?? 'evt-1',
    ts_utc: args.ts ?? '2026-12-30T08:19:58Z',
    app,
    ...(args.pid !== undefined ? { pid: args.pid } : { pid: 4242 }),
    dest: {
      ...(args.host !== undefined ? { host: args.host } : { host: 'storage.googleapis.com' }),
      host_source: args.hostSource ?? 'sni',
      ...(args.sni !== undefined ? { sni: args.sni } : { sni: 'storage.googleapis.com' }),
      ...(args.ip !== undefined ? { ip: args.ip } : { ip: '142.250.1.1' }),
      ...(args.port !== undefined ? { port: args.port } : { port: 443 }),
      protocol: args.protocol ?? 'tcp',
    },
    direction: 'outbound',
    bytes_out: args.bytes ?? 2_516_582,
    bytes_quality: args.quality ?? 'exact',
    capture_backend: args.backend ?? 'win_etw_kernel_network',
    content_visibility: 'not_visible',
    agent_version: '0.1.0',
  };
  return {
    id: args.id ?? 1,
    period_id: args.periodId ?? D_PERIOD_ID,
    event,
    ...(args.extensionMatch ? { extension_match: args.extensionMatch } : {}),
  };
}

export function makeExtensionMatch(partial: Partial<DExtensionMatch> = {}): DExtensionMatch {
  return {
    event_id: 'ext-evt-1',
    browser: 'chrome',
    extension_version: '1.0.0',
    site_host: 'forms.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text'],
    files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    observed_at: '2026-12-30T08:19:57Z',
    ...partial,
  };
}

export interface DFakeState {
  status: DStatus;
  events: DEventItem[];
  extensionItems: DExtensionMatch[];
  consents: Consent[];
  approvals: Map<string, Approval>;
  installOutcome: InstallOutcome;
  appVersion: string;
  /** Test-only: caps the d.events.list page size to exercise next_cursor paging. */
  pageSizeOverride: number | null;
}

export interface DFake {
  transport: Transport;
  state: DFakeState;
  calls: Array<{ method: string; params: Record<string, unknown> }>;
  emit(event: string, payload: unknown): void;
  failNext(method: string, error: { code: string; message?: string; details?: unknown }): void;
  hold(method: string): () => void;
  callsOf(method: string): Array<Record<string, unknown>>;
}

export interface DFakeOptions {
  status?: Partial<DStatus>;
  events?: DEventItem[];
  extensionItems?: DExtensionMatch[];
  installOutcome?: InstallOutcome;
  pageSizeOverride?: number;
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function errorEnvelope(
  code: string,
  message: string,
  details?: unknown,
): { code: string; message: string; details?: unknown } {
  return { code, message, ...(details !== undefined ? { details } : {}) };
}

export function createDFake(options: DFakeOptions = {}): DFake {
  const listeners = new Set<EventListener>();
  const failures = new Map<string, Array<{ code: string; message?: string; details?: unknown }>>();
  const gates = new Map<string, Array<Promise<void>>>();
  const calls: Array<{ method: string; params: Record<string, unknown> }> = [];
  let approvalCounter = 0;

  const state: DFakeState = {
    status: makeStatus(options.status),
    events: options.events ?? [],
    extensionItems: options.extensionItems ?? [],
    consents: [],
    approvals: new Map(),
    installOutcome: options.installOutcome ?? 'ok',
    appVersion: '0.1.0',
    pageSizeOverride: options.pageSizeOverride ?? null,
  };

  function emit(event: string, payload: unknown): void {
    for (const listener of listeners) listener(event, payload);
  }

  async function waitGate(method: string): Promise<void> {
    const queue = gates.get(method);
    if (!queue || queue.length === 0) return;
    const gate = queue.shift();
    if (gate) await gate;
  }

  function periodCount(periodId: string): number {
    return state.events.filter((item) => (item.period_id ?? D_PERIOD_ID) === periodId).length;
  }

  function installEvents(outcome: InstallOutcome): void {
    const step = (name: string, status: string, errorCode?: string) =>
      emit('evt.d.install_progress', {
        step: name,
        status,
        ...(errorCode ? { error_code: errorCode } : {}),
      });
    switch (outcome) {
      case 'ok':
        step('elevation', 'ok');
        step('register', 'ok');
        step('start', 'ok');
        step('verify', 'ok');
        break;
      case 'elevation_denied':
        step('elevation', 'denied', 'D_ELEVATION_DENIED');
        break;
      case 'permission_required':
        step('elevation', 'ok');
        step('register', 'denied', 'D_PERMISSION_REQUIRED');
        break;
      case 'install_failed':
        step('elevation', 'ok');
        step('register', 'ok');
        step('start', 'failed', 'D_INSTALL_FAILED');
        break;
      case 'unsupported_kernel':
        step('elevation', 'ok');
        step('register', 'failed', 'UNSUPPORTED_KERNEL');
        break;
    }
  }

  function failInstall(code: string): DStatus {
    state.status.state = 'disabled';
    state.status.service_running = false;
    state.status.last_error_code = code;
    state.status.last_error_message = code;
    emit('evt.d.status', {
      state: 'disabled',
      lost_events: state.status.lost_events,
      ...(state.status.last_event_at ? { last_event_at: state.status.last_event_at } : {}),
    });
    return clone(state.status);
  }

  function handle(method: string, params: Record<string, unknown>): unknown {
    switch (method) {
      case 'd.status':
        return clone(state.status);

      case 'd.prepareActivate': {
        const p = params as unknown as DPrepareActivateParams;
        const ids = p.consent_ids;
        const granted = ids
          .map((id) => state.consents.find((c) => c.id === id && c.granted && c.revoked_at === null))
          .filter((c): c is Consent => c !== undefined);
        const activation = granted.find((c) => c.kind === 'd_activation');
        const statement = granted.find((c) => c.kind === 'd_institution_statement');
        if (ids.length !== 2 || ids[0] === ids[1] || !activation || !statement) {
          throw errorEnvelope(
            'CONSENT_REQUIRED',
            'The two D activation consents are required.',
            { consent_kind: 'd_activation' },
          );
        }
        if (state.status.state === 'enabled') {
          throw errorEnvelope('D_ALREADY_ENABLED', 'Module D is already enabled.');
        }
        approvalCounter += 1;
        const approvalId = `approval-d-${approvalCounter}`;
        const approval: Approval = {
          approval_id: approvalId,
          session_id: null,
          kind: 'd_activate',
          subject_type: 'd_service',
          subject_id: 'activate',
          status: 'pending',
          payload: {
            consent_ids: [activation.id, statement.id],
            platform: state.status.platform,
            app_version: state.appVersion,
          },
          payload_hash: 'payload-hash',
          confirmations: null,
          client_request_id: p.client_request_id ?? null,
          requested_at: D_NOW,
          decided_at: null,
          decided_by: null,
          executed_at: null,
          invalidated_reason: null,
          result: null,
        };
        state.approvals.set(approvalId, approval);
        const result: DPrepareActivateResult = { approval_id: approvalId, approval };
        return clone(result);
      }

      case 'approvals.cancel': {
        const approvalId = String(params.approval_id ?? '');
        const approval = state.approvals.get(approvalId);
        if (!approval) throw errorEnvelope('APPROVAL_NOT_FOUND', 'Approval not found.');
        if (approval.status === 'pending') approval.status = 'cancelled';
        return { approval: clone(approval) };
      }

      case 'approvals.decide': {
        const p = params as unknown as ApprovalsDecideParams;
        const approval = state.approvals.get(p.approval_id);
        if (!approval) throw errorEnvelope('APPROVAL_NOT_FOUND', 'Approval not found.');
        if (approval.status !== 'pending') {
          throw errorEnvelope('APPROVAL_ALREADY_DECIDED', 'Approval already decided.');
        }
        approval.decided_at = D_NOW;
        if (p.decision === 'reject') {
          approval.status = 'rejected';
          installEvents('elevation_denied');
          const rejectedStatus = failInstall('D_ELEVATION_DENIED');
          return { approval: clone(approval), d_status: rejectedStatus };
        }
        approval.status = 'approved';
        state.status.state = 'enabling';
        const outcome = state.installOutcome;
        installEvents(outcome);
        if (outcome === 'ok') {
          state.status.state = 'enabled';
          state.status.enabled_at = D_NOW;
          state.status.started_at = D_NOW;
          state.status.stopped_at = undefined;
          state.status.service_installed = true;
          state.status.service_running = true;
          state.status.service_version = state.appVersion;
          state.status.last_error_code = undefined;
          state.status.last_error_message = undefined;
          state.status.active_period = {
            id: D_PERIOD_ID,
            started_at: D_NOW,
            records_action: 'pending',
            event_count: periodCount(D_PERIOD_ID),
          };
          state.status.consent_id = 'consent-d_activation-1';
          emit('evt.d.status', {
            state: 'enabled',
            lost_events: state.status.lost_events,
            ...(state.status.last_event_at ? { last_event_at: state.status.last_event_at } : {}),
          });
          approval.status = 'executed';
          const result: ApprovalsDecideResult = {
            approval: clone(approval),
            d_status: clone(state.status),
          };
          return result;
        }
        const code =
          outcome === 'elevation_denied'
            ? 'D_ELEVATION_DENIED'
            : outcome === 'permission_required'
              ? 'D_PERMISSION_REQUIRED'
              : outcome === 'unsupported_kernel'
                ? 'UNSUPPORTED_KERNEL'
                : 'D_INSTALL_FAILED';
        const failedStatus = failInstall(code);
        return { approval: clone(approval), d_status: failedStatus };
      }

      case 'd.stop': {
        if (state.status.state !== 'enabled') {
          throw errorEnvelope('D_NOT_ACTIVATED', 'Module D is not enabled.');
        }
        const active = state.status.active_period;
        const periodId = active?.id ?? D_PERIOD_ID;
        const count = periodCount(periodId);
        const period: DMonitoringPeriod = {
          id: periodId,
          started_at: active?.started_at ?? D_NOW,
          ended_at: D_LATER,
          stop_reason: 'user_stop',
          records_action: 'pending',
          event_count: count,
        };
        state.status.state = 'disabled';
        state.status.active_period = undefined;
        state.status.pending_stop_period = period;
        state.status.stopped_at = D_LATER;
        state.status.service_running = false;
        emit('evt.d.status', {
          state: 'disabled',
          lost_events: state.status.lost_events,
          ...(state.status.last_event_at ? { last_event_at: state.status.last_event_at } : {}),
        });
        const result: DStopResult = {
          state: 'disabled',
          period_id: periodId,
          event_count: count,
          records_action: 'pending',
        };
        return result;
      }

      case 'd.resolveStopChoice': {
        const p = params as unknown as DResolveStopChoiceParams;
        const pending = state.status.pending_stop_period;
        if (!pending || pending.id !== p.period_id || pending.records_action !== 'pending') {
          throw errorEnvelope('D_STOP_NOT_PENDING', 'The period is not awaiting a decision.', {
            period_id: p.period_id,
          });
        }
        let deletedEvents = 0;
        if (p.action === 'delete') {
          const before = state.events.length;
          state.events = state.events.filter(
            (item) => (item.period_id ?? D_PERIOD_ID) !== p.period_id,
          );
          deletedEvents = before - state.events.length;
        }
        state.status.pending_stop_period = undefined;
        const result: DResolveStopChoiceResult = {
          period_id: p.period_id,
          records_action: p.action === 'delete' ? 'deleted' : 'kept',
          deleted_events: deletedEvents,
          deleted_extension_events: 0,
        };
        return result;
      }

      case 'd.events.list': {
        const p = params as unknown as {
          filter?: Record<string, string>;
          cursor?: string;
          limit?: number;
        };
        const filter = p.filter ?? {};
        const requested = Math.min(200, Math.max(1, Math.trunc(p.limit ?? 50)));
        const limit = state.pageSizeOverride !== null ? Math.min(requested, state.pageSizeOverride) : requested;
        let rows = state.events.filter((item) => {
          const event = item.event;
          if (filter.app_name !== undefined && event.app.name !== filter.app_name) return false;
          if (filter.dest_host !== undefined && event.dest.host !== filter.dest_host) return false;
          if (filter.dest_ip !== undefined && event.dest.ip !== filter.dest_ip) return false;
          if (filter.from_utc !== undefined && event.ts_utc < filter.from_utc) return false;
          if (filter.to_utc !== undefined && event.ts_utc > filter.to_utc) return false;
          if (filter.period_id !== undefined && item.period_id !== filter.period_id) return false;
          return true;
        });
        rows = [...rows].sort((a, b) => {
          if (a.event.ts_utc === b.event.ts_utc) return b.id - a.id;
          return a.event.ts_utc < b.event.ts_utc ? 1 : -1;
        });
        const offset = p.cursor ? Number.parseInt(p.cursor.replace(/^cur-/, ''), 10) || 0 : 0;
        const page = rows.slice(offset, offset + limit);
        const nextCursor = offset + limit < rows.length ? `cur-${offset + limit}` : null;
        const extensionItems = state.extensionItems.filter((match) => {
          if (filter.dest_host !== undefined) return match.site_host === filter.dest_host;
          return true;
        });
        return {
          items: clone(page),
          extension_items: clone(extensionItems),
          next_cursor: nextCursor,
        };
      }

      case 'd.events.get': {
        const uuid = String(params.event_uuid ?? '');
        const found = state.events.find((item) => item.event.event_uuid === uuid);
        if (!found) throw errorEnvelope('NOT_FOUND', 'Event not found.', { event_uuid: uuid });
        return clone(found);
      }

      case 'd.events.delete': {
        const uuids = new Set((params.event_uuids as string[] | undefined) ?? []);
        const before = state.events.length;
        state.events = state.events.filter((item) => !uuids.has(item.event.event_uuid));
        return { deleted_events: before - state.events.length, deleted_extension_events: 0 };
      }

      case 'd.events.deleteAll': {
        const deleted = state.events.length;
        state.events = [];
        state.extensionItems = [];
        return { deleted_events: deleted, deleted_extension_events: 0 };
      }

      case 'd.extension.status':
        return {
          items: clone(state.status.extension),
          d_enabled: state.status.state === 'enabled',
        };

      case 'd.extension.setEnabled': {
        const browser = params.browser as DExtensionStatus['browser'];
        const enabled = Boolean(params.enabled);
        const consentId = typeof params.consent_id === 'string' ? params.consent_id : undefined;
        let item = state.status.extension.find((entry) => entry.browser === browser);
        if (enabled) {
          const consent = state.consents.find(
            (c) =>
              c.id === consentId &&
              c.kind === 'extension_activation' &&
              c.granted &&
              c.revoked_at === null,
          );
          if (!consentId || !consent) {
            throw errorEnvelope('CONSENT_REQUIRED', 'Extension activation consent required.', {
              consent_kind: 'extension_activation',
            });
          }
          if (state.status.state !== 'enabled') {
            throw errorEnvelope('D_NOT_ACTIVATED', 'Module D is not enabled.');
          }
          if (!item || item.state === 'not_installed') {
            throw errorEnvelope('D_EXTENSION_NOT_AVAILABLE', 'Extension is not installed.', {
              browser,
            });
          }
          item = { ...item, state: 'enabled', disabled_at: undefined };
        } else {
          if (!item) {
            item = { browser, state: 'installed_disabled' };
          } else {
            item = { ...item, state: 'installed_disabled', disabled_at: D_NOW };
          }
        }
        state.status.extension = state.status.extension.map((entry) =>
          entry.browser === browser ? (item as DExtensionStatus) : entry,
        );
        emit('evt.d.extension_status', { browser, state: (item as DExtensionStatus).state });
        return clone(item);
      }

      case 'consents.grant': {
        const p = params as unknown as ConsentGrantParams;
        const consent: Consent = {
          id: `consent-${p.kind}-${state.consents.length + 1}`,
          kind: p.kind,
          text_id: p.text_id,
          text_version: p.text_version,
          text_sha256: p.text_sha256,
          subject_label: p.subject_label,
          granted: true,
          granted_at: D_NOW,
          revoked_at: null,
        };
        state.consents.push(consent);
        return clone(consent);
      }

      case 'consents.list':
        return { items: clone(state.consents) };

      default:
        throw errorEnvelope('UNKNOWN_METHOD', `Unknown method ${method}`);
    }
  }

  const transport: Transport = {
    async call(request: IpcRequest): Promise<unknown> {
      const method = request.method;
      const params = (request.params ?? {}) as Record<string, unknown>;
      calls.push({ method, params });
      await waitGate(method);
      const queue = failures.get(method);
      const failure = queue?.shift();
      if (failure) {
        return {
          id: request.id,
          error: {
            code: failure.code,
            message: failure.message ?? failure.code,
            ...(failure.details !== undefined ? { details: failure.details } : {}),
          },
        };
      }
      try {
        const result = handle(method, clone(params));
        return { id: request.id, result };
      } catch (error) {
        if (error && typeof error === 'object' && 'code' in error) {
          return { id: request.id, error };
        }
        return {
          id: request.id,
          error: {
            code: 'INTERNAL_ERROR',
            message: error instanceof Error ? error.message : 'fake transport failure',
          },
        };
      }
    },
    subscribe(listener: EventListener): () => void {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };

  return {
    transport,
    state,
    calls,
    emit,
    failNext(method, error) {
      const list = failures.get(method) ?? [];
      list.push(error);
      failures.set(method, list);
    },
    hold(method) {
      let release!: () => void;
      const promise = new Promise<void>((resolve) => {
        release = resolve;
      });
      const list = gates.get(method) ?? [];
      list.push(promise);
      gates.set(method, list);
      return release;
    },
    callsOf(method) {
      return calls.filter((call) => call.method === method).map((call) => call.params);
    },
  };
}

export function renderD(ui: ReactElement) {
  const user = userEvent.setup();
  const view = render(ui);
  return { user, ...view };
}
