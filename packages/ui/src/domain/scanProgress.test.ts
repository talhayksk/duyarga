import { describe, expect, it } from 'vitest';
import {
  SCAN_STEPS,
  deriveScanProgress,
  scanStepTitle,
} from './scanProgress';

describe('scan progress derivation (E-15)', () => {
  it('lists the six fixed steps in order with exact Turkish titles', () => {
    expect(SCAN_STEPS.map((s) => s.title)).toEqual([
      'Proje tanınıyor',
      '.NET/C# kod kuralları',
      'Angular/TypeScript kod kuralları',
      'Gömülü sırlar',
      'Bağımlılıklar (NuGet, npm)',
      'Rapor hazırlanıyor',
    ]);
    expect(scanStepTitle('secrets')).toBe('Gömülü sırlar');
  });

  it('derives percent, step states and the polite announcement while running', () => {
    const p = deriveScanProgress({ step: 'angular_rules', current: 12, total: 24, status: 'running' });
    expect(p.percent).toBe(50);
    expect(p.activeIndex).toBe(2);
    expect(p.steps.map((s) => s.status)).toEqual(['done', 'done', 'active', 'pending', 'pending', 'pending']);
    expect(p.steps.map((s) => s.statusLabel)).toEqual([
      'tamamlandı',
      'tamamlandı',
      'sürüyor',
      'bekliyor',
      'bekliyor',
      'bekliyor',
    ]);
    expect(p.announcement).toBe('Adım 3/6: Angular/TypeScript kod kuralları — sürüyor');
  });

  it('clamps percent and keeps the announcement identical within the same step (no % announcements)', () => {
    const a = deriveScanProgress({ step: 'secrets', current: 16, total: 24, status: 'running' });
    const b = deriveScanProgress({ step: 'secrets', current: 19, total: 24, status: 'running' });
    expect(a.percent).toBe(67);
    expect(b.percent).toBe(79);
    expect(a.announcement).toBe(b.announcement);
    expect(deriveScanProgress({ step: 'detect', current: 99, total: 24, status: 'running' }).percent).toBe(100);
    expect(deriveScanProgress({ step: 'detect', current: -3, total: 24, status: 'running' }).percent).toBe(0);
    expect(deriveScanProgress({ step: 'detect', current: 1, total: 0, status: 'running' }).percent).toBe(0);
  });

  it('marks every step done and announces completion when the scan completed', () => {
    const p = deriveScanProgress({ step: 'report', current: 24, total: 24, status: 'completed' });
    expect(p.percent).toBe(100);
    expect(p.activeIndex).toBeNull();
    expect(p.steps.every((s) => s.status === 'done')).toBe(true);
    expect(p.announcement).toBe('Tarama tamamlandı.');
  });

  it('treats a null step as not-yet-started', () => {
    const p = deriveScanProgress({ step: null, current: 0, total: 24, status: 'running' });
    expect(p.activeIndex).toBeNull();
    expect(p.percent).toBe(0);
    expect(p.steps.every((s) => s.status === 'pending')).toBe(true);
    expect(p.announcement).toBe('Tarama hazırlanıyor…');
  });
});
