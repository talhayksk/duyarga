/**
 * QA integration tests for the Tauri wiring (#01 + #02), driven through the
 * real UI code paths: `createIpcBundle` runtime selection → `TauriTransport`
 * (`invoke('ipc', {request})` + `listen('duyarga://event')`), the real
 * `@tauri-apps/api/event` + `@tauri-apps/plugin-dialog` + `@tauri-apps/api/window`
 * wrappers, and the real native bridge (`open({directory:true})`,
 * `getCurrentWindow().close()`).
 *
 * Only the Tauri host itself is faked: `window.__TAURI_INTERNALS__` with
 * `invoke`, `transformCallback` and `metadata`, plus the event-plugin
 * internals. `invoke` routes `ipc` calls to a `MockTransport` (BE-shaped
 * payloads) and returns its `{id, result}` / `{id, error}` envelope object.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { IpcRequest } from './ipc/contract';
import { createMock, setRoute } from './test/renderApp';
import { MOCK_PATHS } from './ipc/mock/fixtures';
import { PRIVACY_SUBJECT_LABEL } from './ipc/adapters';
import { PRIVACY_TEXT_ID, PRIVACY_TEXT_SHA256 } from './domain/privacyText';

const PRIVACY_SHA = PRIVACY_TEXT_SHA256;

type CoreCallback = (event: { event: string; id: number; payload: unknown }) => void;

interface HostOptions {
  failListen?: boolean;
}

interface Host {
  invoke: ReturnType<typeof vi.fn>;
  requests: IpcRequest[];
  rawInvokeArgs: Array<{ cmd: string; args: Record<string, unknown> | undefined }>;
  listenCalls: Array<{ event: string; handlerId: number }>;
  state: {
    closed: boolean;
    closedLabel: string | null;
    unlistenCalls: number;
    dialogOptions: unknown[];
    dialogResult: string | string[] | null | Error;
  };
  emit: (name: string, payload: unknown) => void;
}

function installFakeTauri(mock: ReturnType<typeof createMock>, options: HostOptions = {}): Host {
  const callbacks = new Map<number, CoreCallback>();
  const listeners = new Map<number, { event: string; handlerId: number }>();
  let nextCallback = 1;
  let nextEventId = 1;
  let nextListenerId = 1;

  const host: Host = {
    invoke: vi.fn(),
    requests: [],
    rawInvokeArgs: [],
    listenCalls: [],
    state: { closed: false, closedLabel: null, unlistenCalls: 0, dialogOptions: [], dialogResult: null },
    emit(name, payload) {
      for (const listener of listeners.values()) {
        if (listener.event !== 'duyarga://event') continue;
        const callback = callbacks.get(listener.handlerId);
        callback?.({ event: listener.event, id: nextEventId++, payload: { name, payload } });
      }
    },
  };

  host.invoke = vi.fn(async (cmd: string, args: Record<string, unknown> = {}) => {
    host.rawInvokeArgs.push({ cmd, args });
    switch (cmd) {
      case 'ipc': {
        // The FE sends the request envelope as a JSON string under `request`.
        expect(typeof args.request).toBe('string');
        const request = JSON.parse(String(args.request)) as IpcRequest;
        host.requests.push(request);
        return mock.call(request);
      }
      case 'plugin:event|listen': {
        if (options.failListen) throw new Error('event plugin unavailable');
        const id = nextListenerId++;
        listeners.set(id, { event: String(args.event), handlerId: Number(args.handler) });
        host.listenCalls.push({ event: String(args.event), handlerId: Number(args.handler) });
        return id;
      }
      case 'plugin:event|unlisten': {
        host.state.unlistenCalls += 1;
        return null;
      }
      case 'plugin:dialog|open': {
        host.state.dialogOptions.push(args.options);
        const result = host.state.dialogResult;
        if (result instanceof Error) throw result;
        return result;
      }
      case 'plugin:window|close': {
        host.state.closed = true;
        host.state.closedLabel = String(args.label);
        return null;
      }
      default:
        throw new Error(`unexpected Tauri command: ${cmd}`);
    }
  });

  const internals = {
    invoke: host.invoke,
    transformCallback: (callback: CoreCallback) => {
      const id = nextCallback++;
      callbacks.set(id, callback);
      return id;
    },
    metadata: {
      currentWindow: { label: 'main' },
      currentWebview: { label: 'main', windowLabel: 'main' },
    },
  };
  (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = internals;
  (globalThis as { __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: () => {},
  };

  // Core events reach the WebView through Tauri's `duyarga://event` channel.
  mock.subscribe((name, payload) => host.emit(name, payload));
  return host;
}

function clearFakeTauri() {
  delete (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  delete (globalThis as { __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__;
}

async function waitForEventBridge(host: Host): Promise<void> {
  await waitFor(() => expect(host.listenCalls.length).toBeGreaterThanOrEqual(1));
  expect(host.listenCalls[0]!.event).toBe('duyarga://event');
}

afterEach(() => {
  clearFakeTauri();
});

describe('Tauri runtime wiring with a fake host (#01 + #02)', () => {
  it('selects TauriTransport, bootstraps and accepts consent through invoke(ipc) envelopes', async () => {
    setRoute('/');
    const mock = createMock();
    const host = installFakeTauri(mock);
    const user = userEvent.setup();
    render(<App />);

    // E-01 loads through app.bootstrap → invoke('ipc', { request: <json string> })
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' }),
    ).toBeInTheDocument();
    await waitForEventBridge(host);

    const bootstrap = host.requests[0]!;
    expect(bootstrap.method).toBe('app.bootstrap');
    expect(bootstrap.params).toEqual({});
    expect(Object.keys(bootstrap).sort()).toEqual(['id', 'method', 'params']);
    expect(typeof bootstrap.id).toBe('string');
    expect(bootstrap.id.length).toBeGreaterThan(0);
    // First invoke call attaches the event bridge (plugin:event|listen); the
    // application request itself goes through the `ipc` command as a JSON string.
    expect(host.rawInvokeArgs[0]!.cmd).toBe('plugin:event|listen');
    const firstIpc = host.rawInvokeArgs.find((call) => call.cmd === 'ipc')!;
    expect(typeof firstIpc.args?.request).toBe('string');

    // Nothing recorded before the user accepts.
    expect(mock.getState().consents).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();

    const grant = host.requests.find((r) => r.method === 'consents.grant');
    expect(grant).toBeDefined();
    expect(grant!.params).toEqual({
      kind: 'privacy_onboarding',
      text_id: PRIVACY_TEXT_ID,
      text_version: '1.0',
      text_sha256: PRIVACY_SHA,
      subject_label: PRIVACY_SUBJECT_LABEL,
    });
    expect(mock.getState().consents).toHaveLength(1);
    // request ids are unique per IPC call
    const ids = host.requests.map((r) => r.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('picks a folder via plugin-dialog, scans through the event bridge and finishes on the summary screen', async () => {
    setRoute('/');
    const mock = createMock();
    const host = installFakeTauri(mock);
    const user = userEvent.setup();
    render(<App />);

    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });
    await waitForEventBridge(host);
    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });

    // E-02: [Klasör seç] calls open({ directory: true }) through the real native bridge.
    host.state.dialogResult = MOCK_PATHS.siparis;
    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await screen.findByRole('heading', { level: 2, name: 'Seçilen klasör' });
    expect(host.state.dialogOptions).toEqual([{ directory: true }]);
    expect(screen.queryByLabelText('Klasör yolu')).not.toBeInTheDocument();
    expect(host.requests.some((r) => r.method === 'workspace.detect' && r.params.path === MOCK_PATHS.siparis)).toBe(true);

    // E-02 → E-03 → dashboard
    await user.click(screen.getByRole('button', { name: 'Devam et' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' }),
    ).toBeInTheDocument();
    expect(host.requests.some((r) => r.method === 'workspace.choose')).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Panele git' }));
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    // E-14 start → scan.start is in flight; running UI is driven by evt.* on duyarga://event.
    await user.click(await screen.findByRole('button', { name: 'Taramayı başlat' }));
    await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' });
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
    const start = host.requests.find((r) => r.method === 'scan.start');
    expect(start?.params).toEqual({ kind: 'passive' });

    // The step announcement is a live region fed only by `evt.scan.progress` events.
    const announcement = await screen.findByTestId('scan-step-announcement');
    expect(announcement).toHaveAttribute('role', 'status');
    await waitFor(() => expect(announcement.textContent).toMatch(/^Adım \d\/6: /));

    for (let i = 0; i < 6; i += 1) {
      await act(async () => {
        mock.advance();
      });
    }

    // Completion arrived via `evt.scan.updated` completed + findings.updated → E-16.
    expect(await screen.findByRole('heading', { level: 1, name: 'Tarama özeti' })).toBeInTheDocument();
    expect(screen.getByText(/Tarama tamamlandı/)).toHaveTextContent('Bulgu 6 (Kritik 1, Yüksek 2, Orta 2, Düşük 1)');
    expect(screen.queryByTestId('running-indicator')).not.toBeInTheDocument();
    // Summary was fetched through the IPC envelope too.
    expect(host.requests.some((r) => r.method === 'scan.summary')).toBe(true);
    expect(
      host.rawInvokeArgs.filter((call) => call.cmd === 'plugin:event|listen').length,
    ).toBeGreaterThanOrEqual(1);
  });

  it('reject closes the window through plugin:window|close and records no consent', async () => {
    setRoute('/');
    const mock = createMock();
    const host = installFakeTauri(mock);
    const user = userEvent.setup();
    render(<App />);

    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });
    await waitForEventBridge(host);
    await user.click(screen.getByRole('button', { name: 'Kabul etmiyorum, çık' }));

    await waitFor(() => expect(host.state.closed).toBe(true));
    expect(host.state.closedLabel).toBe('main');
    expect(mock.getState().consents).toHaveLength(0);
    expect(host.requests.some((r) => r.method === 'consents.grant')).toBe(false);
    // The local fallback exit screen is not rendered when the window actually closes.
    expect(screen.queryByRole('heading', { name: "Duyarga'dan çıkıldı" })).not.toBeInTheDocument();
  });

  it('a cancelled folder dialog stays on the empty state; a failing dialog falls back to the labelled path input', async () => {
    setRoute('/onboarding/workspace');
    const mock = createMock();
    await mock.call({
      id: 'seed-consent',
      method: 'consents.grant',
      params: {
        kind: 'privacy_onboarding',
        text_id: PRIVACY_TEXT_ID,
        text_version: '1.0',
        text_sha256: PRIVACY_SHA,
        subject_label: PRIVACY_SUBJECT_LABEL,
      },
    });
    const host = installFakeTauri(mock);
    const user = userEvent.setup();
    render(<App />);

    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });
    await waitForEventBridge(host);

    // Cancel (null): the empty state stays and no path field is revealed.
    host.state.dialogResult = null;
    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await waitFor(() => expect(host.state.dialogOptions.length).toBe(1));
    expect(
      screen.getByText(
        'Henüz çalışma klasörü seçilmedi. Üzerinde çalışacağınız .NET veya Angular projesinin klasörünü seçin.',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('Klasör yolu')).not.toBeInTheDocument();
    expect(host.requests.some((r) => r.method === 'workspace.detect')).toBe(false);

    // Error: the bridge falls back to the labelled "Klasör yolu" input, which still works.
    host.state.dialogResult = new Error('dialog failed');
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    const input = await screen.findByLabelText('Klasör yolu');
    expect(input).toBeInTheDocument();
    await user.type(input, MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await screen.findByRole('heading', { level: 2, name: 'Seçilen klasör' });
    expect(host.requests.some((r) => r.method === 'workspace.detect' && r.params.path === MOCK_PATHS.siparis)).toBe(true);
    const card = screen.getByRole('heading', { level: 2, name: 'Seçilen klasör' }).closest('section')!;
    expect(card).toHaveTextContent('C:/Projeler/SiparisYonetimi');
    expect(within(card).getByText(/Algılanan proje:/)).toBeInTheDocument();
  });

  it('an event bridge registration failure does not block IPC requests', async () => {
    setRoute('/');
    const mock = createMock();
    const host = installFakeTauri(mock, { failListen: true });
    const user = userEvent.setup();
    render(<App />);

    // The bridge registration was attempted and rejected; the bundle ignores it.
    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });
    await waitFor(() =>
      expect(host.invoke.mock.calls.some((call) => call[0] === 'plugin:event|listen')).toBe(true),
    );
    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
    expect(mock.getState().consents).toHaveLength(1);
    expect(host.listenCalls).toHaveLength(0);
  });
});
