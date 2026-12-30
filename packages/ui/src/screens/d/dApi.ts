/**
 * D module (veri çıkışı izleme) typed IPC helper.
 *
 * S5a owns only new files under `screens/d/**`. The shared `ipc/contract.ts`
 * MethodMap does not list `d.*` yet (S5b adds the shared types + the mock
 * fixtures), so this module owns the typed D call table over an injected
 * `Transport`: every request goes through the same `{id, method, params}` /
 * `{id, result}` envelope parsing as `IpcClient`.
 *
 * Wire shapes come from the BE-owned `src/generated` barrel (read-only).
 */
import type {
  ApiError,
  Approval,
  ApprovalsCancelParams,
  ApprovalsCancelResult,
  ApprovalsDecideParams,
  ApprovalsDecideResult,
  Consent,
  ConsentGrantParams,
  ConsentsListResult,
  DDeleteAllResult,
  DDeleteEventsResult,
  DEventItem,
  DEventsDeleteParams,
  DEventsEvent,
  DEventsFilter,
  DEventsGetParams,
  DEventsListParams,
  DEventsListResult,
  DExtensionSetEnabledParams,
  DExtensionStatus,
  DExtensionStatusEvent,
  DExtensionStatusResult,
  DInstallProgressEvent,
  DPrepareActivateParams,
  DPrepareActivateResult,
  DResolveStopChoiceParams,
  DResolveStopChoiceResult,
  DStatus,
  DStatusEvent,
  DStopResult,
  EventListener,
  IpcErrorPayload,
  IpcRequest,
  Transport,
} from '../../ipc/contract';
import { EVENTS } from '../../ipc/contract';
import { IpcClientError } from '../../ipc/client';
import { userMessageForError } from '../../ipc/errors';

/** Core `d.*` command names (§13.2). */
export const D_METHODS = {
  status: 'd.status',
  prepareActivate: 'd.prepareActivate',
  stop: 'd.stop',
  resolveStopChoice: 'd.resolveStopChoice',
  eventsList: 'd.events.list',
  eventsGet: 'd.events.get',
  eventsDelete: 'd.events.delete',
  eventsDeleteAll: 'd.events.deleteAll',
  extensionStatus: 'd.extension.status',
  extensionSetEnabled: 'd.extension.setEnabled',
} as const;

export const D_CONSENT_GRANT_METHOD = 'consents.grant';
export const D_CONSENT_LIST_METHOD = 'consents.list';
export const D_APPROVAL_DECIDE_METHOD = 'approvals.decide';
export const D_APPROVAL_CANCEL_METHOD = 'approvals.cancel';

/** Core → UI event names for D (§13.2, from the generated EVENT_NAMES barrel). */
export const D_EVENTS = {
  status: EVENTS.dStatus,
  events: EVENTS.dEvents,
  installProgress: EVENTS.dInstallProgress,
  extensionStatus: EVENTS.dExtensionStatus,
} as const;

/** `d.events.list` page limit (architecture §13.2: 1..=200, default 50). */
export const D_EVENTS_PAGE_LIMIT = 200;

/** Clamps a page limit into the contract's 1..=200 range. */
export function clampEventsLimit(limit: number | undefined): number {
  if (limit === undefined || Number.isNaN(limit)) return D_EVENTS_PAGE_LIMIT;
  const truncated = Math.trunc(limit);
  if (truncated < 1) return 1;
  if (truncated > D_EVENTS_PAGE_LIMIT) return D_EVENTS_PAGE_LIMIT;
  return truncated;
}

/* ------------------------------------------------------------------ */
/* Error code → Turkish user message                                   */
/* ------------------------------------------------------------------ */

const D_ERROR_MESSAGES: Record<string, string> = {
  UNSUPPORTED_KERNEL:
    "Bu sistemde çekirdek düzeyi izleme desteklenmiyor (Linux'ta çekirdek 5.8 veya üzeri ve BTF gerekir). D izleme bu cihazda etkinleştirilemez.",
  D_NOT_ACTIVATED: 'İzleme etkin değil. Önce D modülünü etkinleştirin.',
  D_ALREADY_ENABLED: 'İzleme zaten etkin. Önce durdurun.',
  D_INSTALL_FAILED:
    'Etkinleştirme tamamlanamadı: servis kurulamadı veya başlatılamadı. Yeniden deneyin.',
  D_ELEVATION_DENIED: 'Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.',
  D_PERMISSION_REQUIRED:
    'Gerekli izin verilmedi (Sistem Uzantısı); servis kurulmadı, izleme kapalı.',
  D_SERVICE_UNAVAILABLE:
    'İzleme servisi yanıt vermiyor. Yeniden deneyin; sorun sürerse uygulamayı yönetici olarak yeniden başlatın.',
  D_EXTENSION_NOT_AVAILABLE:
    'Eklenti kurulu görünmüyor veya tarayıcıyla bağlantı kurulamadı. Tarayıcıda eklentinin kurulu olduğundan emin olup yeniden denetleyin.',
  D_STOP_NOT_PENDING: 'Kayıt kararı artık gerekli değil (seçim zaten uygulanmış olabilir).',
  CONSENT_REQUIRED:
    'Gizlilik onayı kaydı bulunamadı. Devam etmek için gizlilik bilgilendirmesini kabul edin.',
};

/** Static Turkish messages for the nine D error codes plus CONSENT_REQUIRED. */
export function dMessageForCode(code: string): string | null {
  return D_ERROR_MESSAGES[code] ?? null;
}

function toErrorLike(error: unknown): { code: string; details?: unknown } {
  if (typeof error === 'string') return { code: error };
  if (typeof error === 'object' && error !== null) {
    const record = error as { code?: unknown; details?: unknown };
    if (typeof record.code === 'string') return { code: record.code, details: record.details };
  }
  return { code: 'INTERNAL_ERROR' };
}

/** Error code of a thrown IPC error (or a code string), mirroring the shared adapters. */
export function dErrorCode(error: unknown): string {
  return toErrorLike(error).code;
}

/**
 * Turkish user message for any error raised by a D flow: the nine D codes and
 * CONSENT_REQUIRED use the D dictionary above; everything else falls back to
 * the shared `userMessageForError` dictionary.
 */
export function dErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  const mapped = D_ERROR_MESSAGES[like.code];
  if (mapped !== undefined) return mapped;
  return userMessageForError({ code: like.code, details: like.details });
}

/* ------------------------------------------------------------------ */
/* Typed envelope request over an injected Transport                   */
/* ------------------------------------------------------------------ */

export interface DMethodMap {
  [D_METHODS.status]: { params: Record<string, never>; result: DStatus };
  [D_METHODS.prepareActivate]: {
    params: DPrepareActivateParams;
    result: DPrepareActivateResult;
  };
  [D_METHODS.stop]: { params: Record<string, never>; result: DStopResult };
  [D_METHODS.resolveStopChoice]: {
    params: DResolveStopChoiceParams;
    result: DResolveStopChoiceResult;
  };
  [D_METHODS.eventsList]: { params: DEventsListParams; result: DEventsListResult };
  [D_METHODS.eventsGet]: { params: DEventsGetParams; result: DEventItem };
  [D_METHODS.eventsDelete]: { params: DEventsDeleteParams; result: DDeleteEventsResult };
  [D_METHODS.eventsDeleteAll]: { params: Record<string, never>; result: DDeleteAllResult };
  [D_METHODS.extensionStatus]: { params: Record<string, never>; result: DExtensionStatusResult };
  [D_METHODS.extensionSetEnabled]: {
    params: DExtensionSetEnabledParams;
    result: DExtensionStatus;
  };
  [D_CONSENT_GRANT_METHOD]: { params: ConsentGrantParams; result: Consent };
  [D_CONSENT_LIST_METHOD]: { params: Record<string, never>; result: ConsentsListResult };
  [D_APPROVAL_DECIDE_METHOD]: { params: ApprovalsDecideParams; result: ApprovalsDecideResult };
  [D_APPROVAL_CANCEL_METHOD]: { params: ApprovalsCancelParams; result: ApprovalsCancelResult };
}

export type DMethodName = keyof DMethodMap;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isErrorPayload(value: unknown): value is ApiError {
  return isRecord(value) && typeof value.code === 'string' && typeof value.message === 'string';
}

let requestCounter = 0;
function nextRequestId(): string {
  const cryptoApi = globalThis.crypto as Crypto | undefined;
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') return cryptoApi.randomUUID();
  requestCounter += 1;
  return `d-req-${Date.now().toString(16)}-${requestCounter}`;
}

/**
 * Sends one typed request through the injected transport and unwraps the
 * response envelope exactly like `IpcClient` (throws `IpcClientError`).
 */
export async function requestD<M extends DMethodName>(
  transport: Transport,
  method: M,
  params: DMethodMap[M]['params'],
): Promise<DMethodMap[M]['result']> {
  const request: IpcRequest = {
    id: nextRequestId(),
    method,
    params: params as Record<string, unknown>,
  };

  let raw: unknown;
  try {
    raw = await transport.call(request);
  } catch (thrown) {
    if (isErrorPayload(thrown)) throw new IpcClientError(thrown);
    throw new IpcClientError({
      code: 'INTERNAL_ERROR',
      message: thrown instanceof Error ? thrown.message : 'Transport failure',
    });
  }

  if (isRecord(raw)) {
    if (raw.error !== undefined && raw.error !== null) {
      if (isErrorPayload(raw.error)) throw new IpcClientError(raw.error);
      throw new IpcClientError({
        code: 'INTERNAL_ERROR',
        message: 'Malformed IPC error payload',
      } as IpcErrorPayload);
    }
    if ('result' in raw) {
      return raw.result as DMethodMap[M]['result'];
    }
  }
  throw new IpcClientError({
    code: 'INTERNAL_ERROR',
    message: 'Malformed IPC response envelope',
  } as IpcErrorPayload);
}

/* ------------------------------------------------------------------ */
/* Public API surface                                                  */
/* ------------------------------------------------------------------ */

export interface DEventsApi {
  list(params: { filter: DEventsFilter; cursor?: string; limit?: number }): Promise<DEventsListResult>;
  get(params: DEventsGetParams): Promise<DEventItem>;
  delete(params: DEventsDeleteParams): Promise<DDeleteEventsResult>;
  deleteAll(): Promise<DDeleteAllResult>;
}

export interface DExtensionApi {
  status(): Promise<DExtensionStatusResult>;
  setEnabled(params: DExtensionSetEnabledParams): Promise<DExtensionStatus>;
}

export interface DConsentsApi {
  list(): Promise<ConsentsListResult>;
  grant(params: ConsentGrantParams): Promise<Consent>;
}

export interface DApprovalsApi {
  decide(params: ApprovalsDecideParams): Promise<ApprovalsDecideResult>;
  cancel(params: ApprovalsCancelParams): Promise<ApprovalsCancelResult>;
}

export interface DApi {
  status(): Promise<DStatus>;
  prepareActivate(params: DPrepareActivateParams): Promise<DPrepareActivateResult>;
  stop(): Promise<DStopResult>;
  resolveStopChoice(params: DResolveStopChoiceParams): Promise<DResolveStopChoiceResult>;
  events: DEventsApi;
  extension: DExtensionApi;
  consents: DConsentsApi;
  approvals: DApprovalsApi;
}

/** Builds the typed D API over an injected transport (real Tauri or test fake). */
export function createDApi(transport: Transport): DApi {
  return {
    status: () => requestD(transport, D_METHODS.status, {}),
    prepareActivate: (params) => requestD(transport, D_METHODS.prepareActivate, params),
    stop: () => requestD(transport, D_METHODS.stop, {}),
    resolveStopChoice: (params) => requestD(transport, D_METHODS.resolveStopChoice, params),
    events: {
      list: (params) =>
        requestD(transport, D_METHODS.eventsList, {
          filter: params.filter,
          ...(params.cursor !== undefined ? { cursor: params.cursor } : {}),
          limit: clampEventsLimit(params.limit),
        }),
      get: (params) => requestD(transport, D_METHODS.eventsGet, params),
      delete: (params) => requestD(transport, D_METHODS.eventsDelete, params),
      deleteAll: () => requestD(transport, D_METHODS.eventsDeleteAll, {}),
    },
    extension: {
      status: () => requestD(transport, D_METHODS.extensionStatus, {}),
      setEnabled: (params) => requestD(transport, D_METHODS.extensionSetEnabled, params),
    },
    consents: {
      list: () => requestD(transport, D_CONSENT_LIST_METHOD, {}),
      grant: (params) => requestD(transport, D_CONSENT_GRANT_METHOD, params),
    },
    approvals: {
      decide: (params) => requestD(transport, D_APPROVAL_DECIDE_METHOD, params),
      cancel: (params) => requestD(transport, D_APPROVAL_CANCEL_METHOD, params),
    },
  };
}

/* ------------------------------------------------------------------ */
/* Event subscription helpers                                          */
/* ------------------------------------------------------------------ */

/** Subscribes to one core → UI event; returns the unsubscribe function. */
export function subscribeDEvent<T>(
  transport: Transport,
  event: string,
  handler: (payload: T) => void,
): () => void {
  const listener: EventListener = (name, payload) => {
    if (name === event) handler(payload as T);
  };
  return transport.subscribe(listener);
}

export function onDStatus(
  transport: Transport,
  handler: (event: DStatusEvent) => void,
): () => void {
  return subscribeDEvent<DStatusEvent>(transport, D_EVENTS.status, handler);
}

export function onDEvents(
  transport: Transport,
  handler: (event: DEventsEvent) => void,
): () => void {
  return subscribeDEvent<DEventsEvent>(transport, D_EVENTS.events, handler);
}

export function onDInstallProgress(
  transport: Transport,
  handler: (event: DInstallProgressEvent) => void,
): () => void {
  return subscribeDEvent<DInstallProgressEvent>(transport, D_EVENTS.installProgress, handler);
}

export function onDExtensionStatus(
  transport: Transport,
  handler: (event: DExtensionStatusEvent) => void,
): () => void {
  return subscribeDEvent<DExtensionStatusEvent>(transport, D_EVENTS.extensionStatus, handler);
}

export type { Approval };
