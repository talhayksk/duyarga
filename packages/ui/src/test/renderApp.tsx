import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from '../app/App';
import { MockTransport, type MockTransportOptions } from '../ipc/mock/MockTransport';
import { MOCK_PATHS } from '../ipc/mock/fixtures';
import { PRIVACY_SUBJECT_LABEL } from '../ipc/adapters';
import {
  PRIVACY_TEXT_ID,
  PRIVACY_TEXT_SHA256,
  PRIVACY_TEXT_VERSION,
} from '../domain/privacyText';
import type { NativeBridge } from '../ipc/native';
import type { Transport } from '../ipc/contract';

/** 2026-12-21T11:05Z displays as 21.12.2026 14:05 in Europe/Istanbul. */
export const TEST_NOW = new Date('2026-12-21T11:05:00.000Z');
export const TEST_NOW_DISPLAY = '21.12.2026 14:05';
/** KB seed built_at (2026-12-21T15:00Z) displays as 21.12.2026. */
export const KB_DATE_DISPLAY = '21.12.2026';

export function createMock(options: MockTransportOptions = {}): MockTransport {
  return new MockTransport({
    now: () => TEST_NOW,
    latencyMs: 0,
    autoTick: false,
    ...options,
  });
}

/** Simulates OS connectivity for the UI-side offline notes (navigator.onLine + events). */
export function setOffline(offline: boolean): void {
  if (offline) {
    Object.defineProperty(window.navigator, 'onLine', { configurable: true, get: () => false });
    window.dispatchEvent(new Event('offline'));
  } else {
    delete (window.navigator as { onLine?: boolean }).onLine;
    window.dispatchEvent(new Event('online'));
  }
}

export async function grantConsent(mock: MockTransport): Promise<void> {
  const response = await mock.call({
    id: 'seed-consent',
    method: 'consents.grant',
    params: {
      kind: 'privacy_onboarding',
      text_id: PRIVACY_TEXT_ID,
      text_version: PRIVACY_TEXT_VERSION,
      text_sha256: PRIVACY_TEXT_SHA256,
      subject_label: PRIVACY_SUBJECT_LABEL,
    },
  });
  if ('error' in response) throw new Error(`seed consent failed: ${response.error.code}`);
}

export async function chooseWorkspace(
  mock: MockTransport,
  path: string = MOCK_PATHS.siparis,
): Promise<void> {
  const response = await mock.call({
    id: 'seed-workspace',
    method: 'workspace.choose',
    params: { path },
  });
  if ('error' in response) throw new Error(`seed workspace failed: ${response.error.code}`);
}

/** Seeds a consent and an active workspace quickly (bypassing the UI). */
export async function seedReady(
  mock: MockTransport,
  args: {
    workspacePath?: string;
    completedScan?: boolean;
    findingSet?: 'default' | 'none' | 'many';
  } = {},
): Promise<void> {
  await grantConsent(mock);
  const workspacePath = args.workspacePath ?? MOCK_PATHS.siparis;
  await chooseWorkspace(mock, workspacePath);
  if (args.completedScan) {
    mock.seedCompletedScan({ workspacePath, findingSet: args.findingSet });
  }
}

export function setRoute(route: string): void {
  window.location.hash = `#${route}`;
}

export interface RenderAppOptions {
  /** Override the native bridge (e.g. fake Tauri dialog / window close). */
  native?: NativeBridge;
}

export function renderApp(mock: Transport, route = '/', options: RenderAppOptions = {}) {
  setRoute(route);
  const user = userEvent.setup();
  const view = render(<App transport={mock} native={options.native} />);
  return { user, ...view };
}
