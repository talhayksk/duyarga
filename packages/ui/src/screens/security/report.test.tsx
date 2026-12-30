import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

async function renderReport(mockOverrides?: (mock: ReturnType<typeof createMock>) => void) {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mockOverrides?.(mock);
  const rendered = renderApp(mock, '/security/report');
  expect(
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
  ).toBeInTheDocument();
  return { mock, ...rendered };
}

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const SECRET = 'Gömülü sır: AWS erişim anahtarı';
const NEWTONSOFT = 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3';
const LODASH = 'Zafiyetli bağımlılık: lodash 4.17.20';

describe('E-17 interactive finding report (read-only)', () => {
  it('lists status chips with counts, findings grouped by vulnerability family, and read-only cards without decision buttons', async () => {
    await renderReport();
    await screen.findByRole('button', { name: CRITICAL });

    // Status counter chips: full fixed dictionary labels (capitalised) with counts.
    const chips = [
      ['Açık 6', false],
      ['Dokunulmadı (kullanıcı kararı) 0', false],
      ['Risk kabul edildi 0', false],
      ['Düzeltildi (doğrulanmadı) 0', false],
      ['Doğrulandı 0', false],
    ] as const;
    for (const [name, pressed] of chips) {
      const chip = screen.getByRole('button', { name });
      expect(chip).toHaveAttribute('aria-pressed', String(pressed));
    }

    // #34: grouped by vulnerability family, highest severity -> count -> title (tr-TR).
    const groupHeadings = screen
      .getAllByRole('heading', { level: 2 })
      .map((h) => h.textContent);
    expect(groupHeadings).toEqual([
      'Güvenli olmayan deserialization (CWE-502) 1 bulguKritik',
      'Bağımlılık açığı — Newtonsoft.Json 12.0.3 (NuGet) 1 bulguYüksek',
      'Gömülü sırlar (CWE-798) 1 bulguYüksek',
      'Aşırı bağlama (overposting) (CWE-915) 1 bulguOrta',
      'XSS (CWE-79) 1 bulguOrta',
      'Bağımlılık açığı — lodash 4.17.20 (npm) 1 bulguDüşük',
    ]);
    // Single-finding families have no expand/collapse toggle.
    expect(screen.queryByRole('button', { name: /bulgu, en yüksek/ })).not.toBeInTheDocument();

    const articles = screen.getAllByRole('article');
    expect(articles.map((a) => a.getAttribute('aria-labelledby'))).toHaveLength(6);

    // Critical card content
    const critical = screen.getByRole('article', { name: CRITICAL });
    expect(within(critical).getByText('Kritik')).toBeInTheDocument();
    expect(within(critical).getByText('açık')).toBeInTheDocument();
    expect(within(critical).getByRole('button', { name: CRITICAL })).toHaveAttribute(
      'aria-haspopup',
      'dialog',
    );
    expect(within(critical).getByText('CWE-502')).toBeInTheDocument();
    expect(within(critical).getByText('OrderImportService.cs:48')).toBeInTheDocument();
    expect(within(critical).getByText(/Kullanıcıdan gelen dosya akışı BinaryFormatter/)).toBeInTheDocument();
    expect(within(critical).getByText('Deterministik öneri var')).toBeInTheDocument();

    // Dependency cards include package + version, advisory id, KEV/EPSS or "bilinmiyor", suggested version.
    const newtonsoft = screen.getByRole('article', { name: NEWTONSOFT });
    expect(within(newtonsoft).getByText('Yüksek')).toBeInTheDocument();
    expect(within(newtonsoft).getByText('Newtonsoft.Json 12.0.3 (NuGet)')).toBeInTheDocument();
    expect(within(newtonsoft).getByText('CVE-2024-21907')).toBeInTheDocument();
    expect(within(newtonsoft).getByText('önerilen 13.0.3 (major)')).toBeInTheDocument();
    expect(within(newtonsoft).getByText('CISA KEV: Hayır')).toBeInTheDocument();
    expect(within(newtonsoft).getByText('EPSS: %0,43 (yüzdelik 0,62)')).toBeInTheDocument();

    const lodash = screen.getByRole('article', { name: LODASH });
    expect(within(lodash).getByText('GHSA-35jh-r3h4-6jhm')).toBeInTheDocument();
    expect(within(lodash).getByText('CISA KEV: bilinmiyor')).toBeInTheDocument();
    expect(within(lodash).getByText('EPSS: bilinmiyor')).toBeInTheDocument();
    expect(within(lodash).getByText('önerilen 4.17.21')).toBeInTheDocument();

    // Secret card keeps its CWE and location.
    const secret = screen.getByRole('article', { name: SECRET });
    expect(within(secret).getByText('CWE-798')).toBeInTheDocument();
    expect(within(secret).getByText('appsettings.json:17')).toBeInTheDocument();

    // #06/#09: every card carries the B-07 decision actions; "Kendi önerimi
    // uygula" opens E-19.
    for (const label of [
      'Çöz',
      'Öyle kalsın / Dokunma',
      'Kendi önerimi uygula',
      'Risk kabul edildi olarak işaretle',
    ]) {
      expect(within(critical).getByRole('button', { name: new RegExp(label) }), label).toBeInTheDocument();
    }
    expect(within(critical).getByRole('button', { name: 'Kendi önerimi uygula' })).toBeEnabled();
    expect(within(critical).queryByRole('button', { name: 'Kararı geri al' })).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "AI anahtarı bağlı değil. Tespit, tarama, mevcut testleri çalıştırma ve envanter AI olmadan çalışır.",
      ),
    ).toBeInTheDocument();
  });

  it('labels every search and filter control visibly', async () => {
    await renderReport();
    await screen.findByRole('button', { name: CRITICAL });
    expect(screen.getByLabelText('Bulgu ara')).toBeInTheDocument();
    expect(screen.getByLabelText('Önem')).toBeInTheDocument();
    expect(screen.getByLabelText('Sınıf')).toBeInTheDocument();
    expect(screen.getByLabelText('Dosya')).toBeInTheDocument();
    expect(screen.getByLabelText('Sırala')).toBeInTheDocument();
  });

  it('filters by severity, origin/class and file', async () => {
    const { user } = await renderReport();
    await screen.findByRole('button', { name: CRITICAL });

    await user.selectOptions(screen.getByLabelText('Önem'), 'critical');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: CRITICAL })).toBeInTheDocument();
    // Counts stay session-wide.
    expect(screen.getByRole('button', { name: 'Açık 6' })).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('Önem'), '');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(6));

    await user.selectOptions(screen.getByLabelText('Sınıf'), 'secret');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: SECRET })).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('Sınıf'), '');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(6));

    await screen.findByRole('option', { name: 'appsettings.json' });
    await user.selectOptions(screen.getByLabelText('Dosya'), 'src/Siparis.Api/appsettings.json');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: SECRET })).toBeInTheDocument();
  });

  it('searches title, advisory id and Turkish text case-insensitively; shows the filter-empty state with clear', async () => {
    const { user } = await renderReport();
    await screen.findByRole('button', { name: CRITICAL });

    const search = screen.getByLabelText('Bulgu ara');
    await user.type(search, 'aws');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: SECRET })).toBeInTheDocument();

    await user.clear(search);
    await user.type(search, 'CVE-2024-21907');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: NEWTONSOFT })).toBeInTheDocument();

    await user.clear(search);
    await user.type(search, 'hiçbir şeyle eşleşmez');
    expect(await screen.findByText('Filtreye uyan bulgu yok.')).toBeInTheDocument();
    expect(screen.queryAllByRole('article')).toHaveLength(0);

    const clearButtons = screen.getAllByRole('button', { name: 'Filtreleri temizle' });
    expect(clearButtons.length).toBeGreaterThan(0);
    await user.click(clearButtons[0]!);
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(6));
    expect(screen.getByLabelText('Bulgu ara')).toHaveValue('');
  });

  it('uses status counter chips as a filter and clears it with [Filtreleri temizle]', async () => {
    const { user } = await renderReport();
    await screen.findByRole('button', { name: CRITICAL });

    const chip = screen.getByRole('button', { name: 'Açık 6' });
    await user.click(chip);
    expect(chip).toHaveAttribute('aria-pressed', 'true');
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(6));

    // Narrow the status filter to "doğrulandı" only (0 findings in this session).
    await user.click(chip);
    await waitFor(() => expect(chip).toHaveAttribute('aria-pressed', 'false'));
    const verifiedChip = screen.getByRole('button', { name: 'Doğrulandı 0' });
    await user.click(verifiedChip);
    expect(verifiedChip).toHaveAttribute('aria-pressed', 'true');
    expect(await screen.findByText('Filtreye uyan bulgu yok.')).toBeInTheDocument();

    await user.click(screen.getAllByRole('button', { name: 'Filtreleri temizle' })[0]!);
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(6));
    expect(screen.getByRole('button', { name: 'Açık 6' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: 'Doğrulandı 0' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
  });

  it('can sort by file path A–Z', async () => {
    const { user } = await renderReport();
    await screen.findByRole('button', { name: CRITICAL });

    await user.selectOptions(screen.getByLabelText('Sırala'), 'file:asc');
    expect(await screen.findByRole('heading', { name: 'Dosyaya göre sıralı (6)' })).toBeInTheDocument();

    const names = screen.getAllByRole('article').map((a) => {
      const heading = within(a).getByRole('heading', { level: 3 });
      return within(heading).getByRole('button').textContent ?? '';
    });
    // Order follows file/package values: Newtonsoft.Json, lodash, then src/... paths.
    expect(names[0]).toBe('Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3');
    expect(names[1]).toBe('Zafiyetli bağımlılık: lodash 4.17.20');
    expect(names[2]).toBe('Aşırı veri bağlama (overposting): [Bind] tüm alanlar');
    expect(names[3]).toBe('Güvenli olmayan deserialization (BinaryFormatter)');
    expect(names[4]).toBe('Gömülü sır: AWS erişim anahtarı');
    expect(names[5]).toBe('DOM XSS (bypassSecurityTrustHtml)');
  });

  it('shows "Tarama oturumu yüklenemedi." with retry on failure (never the English diagnostic)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.failNext('findings.list', {
      code: 'SESSION_NOT_FOUND',
      message: 'No session with id 0193b7c4',
    });
    const { user } = renderApp(mock, '/security/report');

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Tarama oturumu yüklenemedi.');
    expect(alert.textContent).not.toContain('No session with id');

    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByRole('article', { name: CRITICAL })).toBeInTheDocument();
    expect(screen.getAllByRole('article')).toHaveLength(6);
  });
});

describe('E-18 finding detail drawer (read-only)', () => {
  it('opens on card selection with Ne/Nerede/Neden/Kanıtlı?/Nasıl düzeltilir/Karar geçmişi, masked snippet, fix guidance, no decision buttons, Esc closes and restores focus', async () => {
    const { user } = await renderReport();
    const trigger = await screen.findByRole('button', { name: CRITICAL });
    trigger.focus();
    await user.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: CRITICAL });
    expect(within(dialog).getAllByRole('heading').map((h) => h.textContent)).toEqual(
      expect.arrayContaining([
        'Ne',
        'Nerede',
        'Neden',
        'Kanıtlı?',
        'Nasıl düzeltilir',
        'Karar geçmişi',
      ]),
    );

    // Ne + Neden
    expect(within(dialog).getByText(/Kullanıcıdan gelen dosya akışı BinaryFormatter/)).toBeInTheDocument();
    expect(within(dialog).getByText('CWE-502: Güvenilmeyen verinin deserialization\'ı')).toBeInTheDocument();
    expect(within(dialog).getByText(/BinaryFormatter \(CWE-502/)).toBeInTheDocument();

    // Nerede: full path + masked code snippet
    expect(
      within(dialog).getByText('src/Siparis.Api/Services/OrderImportService.cs:48'),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText('var obj = new BinaryFormatter().Deserialize(stream);'),
    ).toBeInTheDocument();

    // Kanıtlı? (passive scan finding: no exploit evidence)
    expect(within(dialog).getByText(/Pasif tarama bulgusudur; kural eşleşmesi/)).toBeInTheDocument();

    // Nasıl düzeltilir: summary, ordered steps, safe example
    expect(
      within(dialog).getByText('BinaryFormatter yerine tür listesiyle sınırlı bir serileştirici kullanın.'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText('BinaryFormatter kullanımını kaldırın.')).toBeInTheDocument();
    expect(
      within(dialog).getByText('System.Text.Json + içe aktarılan tür listesi kullanın.'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/JsonSerializerOptions/)).toBeInTheDocument();

    // Karar geçmişi is empty before any decision; #06 decision actions exist.
    expect(within(dialog).getByText('Henüz karar yok.')).toBeInTheDocument();
    for (const label of [
      'Çöz',
      'Öyle kalsın / Dokunma',
      'Kendi önerimi uygula',
      'Risk kabul edildi olarak işaretle',
    ]) {
      expect(within(dialog).getByRole('button', { name: new RegExp(label) }), label).toBeInTheDocument();
    }

    // Focus stays inside the dialog while tabbing.
    for (let i = 0; i < 8; i += 1) await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);

    // Esc closes and focus returns to the card's trigger button.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('shows the masked secret snippet and never a full key value', async () => {
    const { user } = await renderReport();
    await user.click(await screen.findByRole('button', { name: SECRET }));

    const dialog = await screen.findByRole('dialog', { name: SECRET });
    expect(within(dialog).getByText('"AccessKey": "AKIA••••••••7Q2M"')).toBeInTheDocument();
    expect(within(dialog).getByText('src/Siparis.Api/appsettings.json:17')).toBeInTheDocument();
    expect(within(dialog).getByText(/Kod kesiti maskeli gösterilir/)).toBeInTheDocument();
    expect(within(dialog).getByText('CWE-798: Kodda sabit kodlanmış kimlik bilgileri')).toBeInTheDocument();
    expect(within(dialog).getByText(/AWS hesabında anahtarı iptal edip yenisini oluşturun/)).toBeInTheDocument();
  });

  it('shows dependency exploit intelligence with "bilinmiyor" when unknown', async () => {
    const { user } = await renderReport();
    await user.click(await screen.findByRole('button', { name: LODASH }));

    const dialog = await screen.findByRole('dialog', { name: LODASH });
    expect(within(dialog).getByText('lodash 4.17.20 (npm)')).toBeInTheDocument();
    expect(within(dialog).getByText('GHSA-35jh-r3h4-6jhm')).toBeInTheDocument();
    expect(within(dialog).getByText('CISA KEV: bilinmiyor')).toBeInTheDocument();
    expect(within(dialog).getByText('EPSS: bilinmiyor')).toBeInTheDocument();
    expect(within(dialog).getByText('Düzeltilmiş sürümler: 4.17.21')).toBeInTheDocument();
    expect(within(dialog).getByText('Önerilen sürüm: 4.17.21')).toBeInTheDocument();
  });
});
