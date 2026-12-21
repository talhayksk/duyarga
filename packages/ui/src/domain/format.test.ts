import { describe, expect, it } from 'vitest';
import { formatDate, formatDateTime, formatDuration, formatEpssPercent, formatPercent } from './format';

describe('Turkish date, duration and number formatting (UX §8.1)', () => {
  it('formats UTC timestamps as Turkish local date and 24h time (Europe/Istanbul)', () => {
    expect(formatDateTime('2026-12-21T11:05:00.000Z')).toBe('21.12.2026 14:05');
    expect(formatDate('2026-12-21T11:05:00.000Z')).toBe('21.12.2026');
    expect(formatDate('2026-12-21T22:30:00.000Z')).toBe('22.12.2026');
    expect(formatDateTime('2026-01-05T06:07:00.000Z')).toBe('05.01.2026 09:07');
  });

  it('formats durations as "1 dk 12 sn", "12 sn", "2 sa 3 dk"', () => {
    expect(formatDuration(72_000)).toBe('1 dk 12 sn');
    expect(formatDuration(12_400)).toBe('12 sn');
    expect(formatDuration(7_380_000)).toBe('2 sa 3 dk');
    expect(formatDuration(0)).toBe('0 sn');
    expect(formatDuration(null)).toBe('—');
  });

  it('formats percent and EPSS probability with Turkish decimal comma', () => {
    expect(formatPercent(0.0043)).toBe('%0,43');
    expect(formatPercent(0.5)).toBe('%50,00');
    expect(formatEpssPercent(0.0043, 0.62)).toBe('%0,43 (yüzdelik 0,62)');
  });
});
