import { describe, expect, it } from 'vitest';
import {
  APP_VERSION,
  DEFAULT_SETTINGS,
  FIRST_SCAN_ID,
  FIRST_SESSION_ID,
  KB_SNAPSHOT_VERSION,
  KB_SOURCE_LABEL,
  MOCK_PATHS,
  SAMPLE_FINDING_DETAILS,
  appInfo,
  folderSpecFor,
  kbStatus,
  toFindingListItem,
} from './fixtures';

describe('mock fixtures sanity (BE-shaped)', () => {
  it('provides six finding details matching the UX worked example (1 critical, 2 high, 2 medium, 1 low)', () => {
    expect(SAMPLE_FINDING_DETAILS).toHaveLength(6);
    expect(SAMPLE_FINDING_DETAILS.map((f) => f.severity).sort()).toEqual([
      'critical',
      'high',
      'high',
      'low',
      'medium',
      'medium',
    ]);
    expect(SAMPLE_FINDING_DETAILS.every((f) => f.status === 'open')).toBe(true);
    expect(FIRST_SCAN_ID).toBeTruthy();
    expect(FIRST_SESSION_ID).toBeTruthy();
  });

  it('strips detail-only fields from list items like BE FindingListItem', () => {
    const detail = SAMPLE_FINDING_DETAILS[0]!;
    const item = toFindingListItem(detail);
    expect(item.finding_id).toBe(detail.finding_id);
    expect(item).not.toHaveProperty('why');
    expect(item).not.toHaveProperty('fingerprint');
    expect(item).not.toHaveProperty('created_at');
    expect((item as Record<string, unknown>).location).toEqual(detail.location);
  });

  it('catalogues the sample folders and mirrors BE seed metadata', () => {
    expect(MOCK_PATHS.siparis).toContain('SiparisYonetimi');
    expect(folderSpecFor(MOCK_PATHS.siparis)?.kind).toBe('dotnet_angular');
    expect(folderSpecFor(MOCK_PATHS.siparis)?.findingSet).toBe('default');
    expect(folderSpecFor(MOCK_PATHS.cleanApi)?.findingSet).toBe('none');
    expect(folderSpecFor(MOCK_PATHS.pythonOnly)?.kind).toBe('unsupported');
    expect(folderSpecFor(MOCK_PATHS.notProject)?.notes.map((n) => n.code)).toEqual(['NOT_A_PROJECT_ROOT']);
    expect(folderSpecFor(MOCK_PATHS.unreadable)).toBeNull();

    const kb = kbStatus();
    expect(kb.active_version).toBe(KB_SNAPSHOT_VERSION);
    expect(kb.active_version).toBe('2026.12.21');
    expect(kb.source_label).toBe(KB_SOURCE_LABEL);
    expect(kb.rule_packs.map((p) => `${p.pack_id}@${p.version}`)).toEqual([
      'angular_ts@2026.12.2',
      'dotnet_csharp@2026.12.2',
    ]);
    expect(kb.rule_packs.map((p) => p.rule_count)).toEqual([5, 14]);
    expect(kb.counts).toEqual({ advisories: 2, kev: 0, epss: 1 });
    expect(appInfo().app_version).toBe(APP_VERSION);
    expect(appInfo().app_version).toBe('0.1.0');
    expect(DEFAULT_SETTINGS.telemetry_enabled).toBe(false);
    expect(DEFAULT_SETTINGS.update_channel).toBe('stable');
  });
});
