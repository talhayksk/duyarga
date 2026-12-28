/**
 * Turkish date/time, duration and number formatting (UX §8.1).
 * Timestamps are ISO-8601 UTC from the core; display uses Europe/Istanbul (UTC+3,
 * no DST since 2016) so rendering is deterministic regardless of the machine TZ.
 */

const TIME_ZONE = 'Europe/Istanbul';

function zonedParts(iso: string, withTime: boolean): Record<string, string> {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return {};
  const formatter = new Intl.DateTimeFormat('tr-TR', {
    timeZone: TIME_ZONE,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    ...(withTime ? { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' as const } : {}),
  });
  const out: Record<string, string> = {};
  for (const part of formatter.formatToParts(date)) {
    if (part.type !== 'literal') out[part.type] = part.value;
  }
  return out;
}

/** 21.12.2026 */
export function formatDate(iso: string): string {
  const p = zonedParts(iso, false);
  if (!p.year) return '—';
  return `${p.day}.${p.month}.${p.year}`;
}

/** 21.12.2026 14:05 */
export function formatDateTime(iso: string): string {
  const p = zonedParts(iso, true);
  if (!p.year) return '—';
  return `${p.day}.${p.month}.${p.year} ${p.hour}:${p.minute}`;
}

/** 2026-12-21T11:32:05Z -> "14:32:05" (Europe/Istanbul, seconds included for CI freshness). */
export function formatClock(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '—';
  const formatter = new Intl.DateTimeFormat('tr-TR', {
    timeZone: TIME_ZONE,
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  });
  const p: Record<string, string> = {};
  for (const part of formatter.formatToParts(date)) {
    if (part.type !== 'literal') p[part.type] = part.value;
  }
  if (!p.hour) return '—';
  return `${p.hour}:${p.minute}:${p.second}`;
}

/** 72000 -> "1 dk 12 sn", 12400 -> "12 sn", 7380000 -> "2 sa 3 dk" */
export function formatDuration(ms: number | null): string {
  if (ms === null) return '—';
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) return minutes > 0 ? `${hours} sa ${minutes} dk` : `${hours} sa`;
  if (minutes > 0) return `${minutes} dk ${seconds} sn`;
  return `${seconds} sn`;
}

/** Turkish fixed-point number with decimal comma: fixedTr(0.62, 2) -> "0,62" */
export function fixedTr(value: number, digits: number): string {
  return value.toFixed(digits).replace('.', ',');
}

/** Probability in [0,1] -> "%0,43" (EPSS is a probability, not a 0-100 score). */
export function formatPercent(probability: number): string {
  return `%${fixedTr(probability * 100, 2)}`;
}

/** "%0,43 (yüzdelik 0,62)" */
export function formatEpssPercent(epss: number, percentile: number): string {
  return `${formatPercent(epss)} (yüzdelik ${fixedTr(percentile, 2)})`;
}
