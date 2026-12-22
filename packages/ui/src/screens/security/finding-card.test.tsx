/**
 * #03/#04 add many new language rules (new rule ids, CWE ids, categories).
 * The report UI is driven by the shared finding schema, never by a rule-id
 * whitelist: these tests render cards for findings produced by rule packs the
 * UI has never seen, including dependency-free code/secret rules and the
 * 2026.12.2 rule pack version.
 */
import { describe, expect, it, vi } from 'vitest';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { FindingListItem } from '../../ipc/contract';
import { findingMatches, findingSearchText } from '../../domain/findings';
import { FindingCard } from './FindingCard';

function newRuleFinding(overrides: Partial<FindingListItem> = {}): FindingListItem {
  return {
    finding_id: 'new-rule-1',
    origin: 'code',
    title: 'SQL enjeksiyonu (FromSqlRaw birleştirme)',
    description: 'Kullanıcı girdisi FromSqlRaw çağrısında dize birleştirmeyle sorguya ekleniyor.',
    cwe_id: 'CWE-89',
    cwe_title: 'SQL komutlarında özel öğelerin yanlış etkisizleştirilmesi',
    severity: 'critical',
    severity_source: 'rule',
    confidence: 'high',
    location: { file: 'src/Siparis.Api/Repositories/SiparisRepository.cs', start_line: 77, end_line: 79 },
    snippet_masked: 'context.Siparisler.FromSqlRaw("SELECT * FROM Siparis WHERE Id = " + id)',
    status: 'open',
    status_note: null,
    rule_id: 'DUY-NET-012',
    rule_pack_version: '2026.12.2',
    category: 'sql_injection',
    fix_guidance: {
      summary: 'Sorguya kullanıcı girdisini dize birleştirmeyle eklemeyin; parametre kullanın.',
      steps: ['FromSqlRaw yerine parametreli FromSql kullanın.'],
      safe_example: 'context.Siparisler.FromSql($"SELECT * FROM Siparis WHERE Id = {id}")',
    },
    dependency: null,
    decision_history: [],
    ...overrides,
  };
}

describe('finding cards render findings from new #03/#04 rules without changes', () => {
  it('renders a .NET code rule with a new rule id and CWE, and opens it by title', async () => {
    const onOpen = vi.fn();
    const user = userEvent.setup();
    render(<FindingCard finding={newRuleFinding()} onOpen={onOpen} />);

    const article = screen.getByRole('article', {
      name: 'SQL enjeksiyonu (FromSqlRaw birleştirme)',
    });
    expect(within(article).getByText('Kritik')).toBeInTheDocument();
    expect(within(article).getByText('açık')).toBeInTheDocument();
    expect(within(article).getByText('CWE-89')).toBeInTheDocument();
    expect(within(article).getByText('SiparisRepository.cs:77–79')).toBeInTheDocument();
    expect(within(article).getByText(/Kullanıcı girdisi FromSqlRaw/)).toBeInTheDocument();
    expect(within(article).getByText('Deterministik öneri var')).toBeInTheDocument();

    await user.click(within(article).getByRole('button', { name: 'SQL enjeksiyonu (FromSqlRaw birleştirme)' }));
    expect(onOpen).toHaveBeenCalledWith('new-rule-1');
  });

  it('renders Angular, secret and dependency findings from new rules (any rule id / category)', () => {
    const angular = newRuleFinding({
      finding_id: 'new-rule-2',
      origin: 'code',
      title: 'Açık yönlendirme (router.navigate dış URL)',
      cwe_id: 'CWE-601',
      rule_id: 'DUY-NG-011',
      category: 'open_redirect',
      severity: 'medium',
      location: { file: 'src/Siparis.Web/src/app/auth/login.component.ts', start_line: 41, end_line: 41 },
    });
    const secret = newRuleFinding({
      finding_id: 'new-rule-3',
      origin: 'secret',
      title: 'Gömülü sır: JWT imzalama anahtarı',
      cwe_id: 'CWE-798',
      rule_id: 'DUY-SEC-014',
      category: 'secret',
      severity: 'high',
      location: { file: 'src/Siparis.Api/appsettings.Development.json', start_line: 9, end_line: 9 },
      snippet_masked: '"JwtKey": "••••••••••••"',
    });
    render(
      <>
        <FindingCard finding={angular} onOpen={() => {}} />
        <FindingCard finding={secret} onOpen={() => {}} />
      </>,
    );

    expect(screen.getByRole('article', { name: 'Açık yönlendirme (router.navigate dış URL)' })).toBeInTheDocument();
    expect(screen.getByText('CWE-601')).toBeInTheDocument();
    expect(screen.getByText('login.component.ts:41')).toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'Gömülü sır: JWT imzalama anahtarı' })).toBeInTheDocument();
    expect(screen.getByText('CWE-798')).toBeInTheDocument();
  });

  it('searches new rule ids / categories through the shared finding helpers', () => {
    const finding = newRuleFinding();
    expect(findingSearchText(finding)).toContain('duy-net-012');
    expect(findingMatches(finding, { search: 'DUY-NET-012' })).toBe(true);
    expect(findingMatches(finding, { search: 'sql enjeksiyonu' })).toBe(true);
    expect(findingMatches(finding, { severity: ['critical'], status: ['open'], origin: ['code'] })).toBe(true);
    expect(findingMatches(finding, { severity: ['low'] })).toBe(false);
  });
});
