/**
 * E-15 scan progress derivation: six fixed steps, percent and the polite
 * step-change announcement. Percent changes are never announced; step changes are.
 * BE emits `evt.scan.progress {scan_id, step, current, total}` with
 * current = step number (1..6) and total = 6 (crates/scan pipeline TOTAL_STEPS).
 */
import type { ScanProgressEvent, ScanStatus } from '../ipc/contract';

export const SCAN_STEPS = [
  { key: 'detect', title: 'Proje tanınıyor' },
  { key: 'dotnet_rules', title: '.NET/C# kod kuralları' },
  { key: 'angular_rules', title: 'Angular/TypeScript kod kuralları' },
  { key: 'secrets', title: 'Gömülü sırlar' },
  { key: 'dependencies', title: 'Bağımlılıklar (NuGet, npm)' },
  { key: 'report', title: 'Rapor hazırlanıyor' },
] as const;

export type ScanStepKey = (typeof SCAN_STEPS)[number]['key'];

export type StepStatus = 'done' | 'active' | 'pending';
export const STEP_STATUS_LABELS: Record<StepStatus, string> = {
  done: 'tamamlandı',
  active: 'sürüyor',
  pending: 'bekliyor',
};

/** "starting" is the UI-side state while the scan.start request is in flight and no scan id exists yet. */
export type ScanRunStatus = ScanStatus | 'starting';

export interface ScanStepState {
  key: ScanStepKey;
  title: string;
  status: StepStatus;
  statusLabel: string;
}

export interface ScanProgressInput {
  step: string | null;
  current: number;
  total: number;
  status: ScanRunStatus;
}

export interface ScanProgressView {
  percent: number;
  current: number;
  total: number;
  activeIndex: number | null;
  steps: ScanStepState[];
  /** Polite live-region text; changes only when the step changes or the scan ends. */
  announcement: string;
}

export const SCAN_TOTAL_STEPS = SCAN_STEPS.length;

export function scanStepTitle(key: string): string {
  return SCAN_STEPS.find((s) => s.key === key)?.title ?? key;
}

export function isScanStepKey(value: string): value is ScanStepKey {
  return SCAN_STEPS.some((s) => s.key === value);
}

export function deriveScanProgress(input: ScanProgressInput): ScanProgressView {
  const total = input.total > 0 ? input.total : 0;
  const current = Math.max(0, total > 0 ? Math.min(input.current, total) : input.current);
  const completed = input.status === 'completed';
  const activeIndex = input.step ? SCAN_STEPS.findIndex((s) => s.key === input.step) : -1;
  const active = activeIndex >= 0 ? activeIndex : null;

  let percent = total > 0 ? Math.round((current / total) * 100) : 0;
  percent = Math.max(0, Math.min(100, percent));
  if (completed) percent = 100;

  const steps: ScanStepState[] = SCAN_STEPS.map((s, index) => {
    let status: StepStatus;
    if (completed) status = 'done';
    else if (active !== null && index < active) status = 'done';
    else if (active !== null && index === active) status = 'active';
    else status = 'pending';
    return { key: s.key, title: s.title, status, statusLabel: STEP_STATUS_LABELS[status] };
  });

  let announcement: string;
  if (completed) {
    announcement = 'Tarama tamamlandı.';
  } else if (active !== null) {
    const step = SCAN_STEPS[active]!;
    announcement = `Adım ${active + 1}/${SCAN_STEPS.length}: ${step.title} — sürüyor`;
  } else {
    announcement = 'Tarama hazırlanıyor…';
  }

  return { percent, current, total, activeIndex: completed ? null : active, steps, announcement };
}

/** Maps a core `evt.scan.progress` payload to the slice kept in the app store. */
export function progressEventToState(payload: ScanProgressEvent): {
  step: ScanStepKey | null;
  current: number;
  total: number;
} {
  return {
    step: isScanStepKey(payload.step) ? payload.step : null,
    current: payload.current,
    total: payload.total,
  };
}
