/**
 * #33 — E-07 "Sistemde bulunanlar": discovery states, grouping, accessible
 * names and the per-endpoint model select (UX addendum Ek-1..Ek-4, Ek-8,
 * Ek-9, Ek-10).
 */
import { describe, expect, it } from 'vitest';
import { act, screen, within } from '@testing-library/react';
import { renderApp, createMock, seedReady } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { MOCK_LOCAL_LMSTUDIO, MOCK_LOCAL_OLLAMA } from '../../ipc/mock/fixtures';
import {
  AI_DISCOVER_CLI_META,
  AI_DISCOVER_GROUP_CLI,
  AI_DISCOVER_GROUP_LOCAL,
  AI_DISCOVER_HEADING,
  AI_DISCOVER_INTRO,
  AI_DISCOVER_LOCAL_NOTE,
  AI_DISCOVER_NONE_BYOK,
  AI_DISCOVER_RESCAN,
  AI_DISCOVER_SCANNING,
  AI_DISCOVER_SECTION_NOTE,
} from '../../domain/decisions';

async function openAi(mock?: MockTransport) {
  const m = mock ?? createMock();
  if (!mock) await seedReady(m);
  const rendered = renderApp(m, '/settings/ai');
  await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
  return { mock: m, ...rendered };
}

describe('#33 E-07 "Sistemde bulunanlar" discovery', () => {
  it('starts discovery on open: scanning status (role=status), aria-busy section, disabled [Yeniden tara]; BYOK form stays usable', async () => {
    const mock = createMock();
    await seedReady(mock);
    const release = mock.hold('ai.discover');
    renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });

    const region = screen.getByRole('region', { name: AI_DISCOVER_HEADING });
    expect(region).toHaveAttribute('aria-busy', 'true');
    const scanning = within(region).getByRole('status');
    expect(scanning).toHaveTextContent(AI_DISCOVER_SCANNING);
    expect(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN })).toBeDisabled();
    // Fixed section copy is present in every state (UX Ek-2).
    expect(
      within(region).getByRole('heading', { level: 2, name: AI_DISCOVER_HEADING }),
    ).toBeInTheDocument();
    expect(within(region).getByText(AI_DISCOVER_INTRO)).toBeInTheDocument();
    expect(within(region).getByText(AI_DISCOVER_SECTION_NOTE)).toBeInTheDocument();
    // The BYOK form is not blocked by the scan.
    expect(await screen.findByLabelText('API anahtarı')).toBeEnabled();
    expect(screen.getByLabelText('Sağlayıcı')).toBeEnabled();
    expect(within(region).queryByRole('list')).not.toBeInTheDocument();

    await act(async () => {
      release();
    });

    const cliList = await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
    expect(cliList).toBeInTheDocument();
    expect(region).not.toHaveAttribute('aria-busy');
    expect(within(region).getByRole('status')).toHaveTextContent(
      'Tarama bitti: 2 komut satırı aracı, 1 yerel model bulundu.',
    );
    expect(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN })).toBeEnabled();
  });

  it('lists only found CLI agents and reachable local endpoints with group headings, accessible names and fixed copy', async () => {
    const { mock } = await openAi();
    const region = screen.getByRole('region', { name: AI_DISCOVER_HEADING });
    const cliList = await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
    const localList = within(region).getByRole('list', { name: AI_DISCOVER_GROUP_LOCAL });

    expect(
      within(region).getByRole('heading', { level: 3, name: AI_DISCOVER_GROUP_CLI }),
    ).toBeInTheDocument();
    expect(
      within(region).getByRole('heading', { level: 3, name: AI_DISCOVER_GROUP_LOCAL }),
    ).toBeInTheDocument();

    const cliItems = within(cliList).getAllByRole('listitem');
    expect(cliItems).toHaveLength(2);
    expect(cliItems[0]).toHaveTextContent('opencode');
    expect(cliItems[0]).toHaveTextContent(AI_DISCOVER_CLI_META);
    expect(cliItems[1]).toHaveTextContent('claude');
    expect(cliItems[1]).toHaveTextContent(AI_DISCOVER_CLI_META);
    // Allowlisted agents that are not installed are never listed as "yok" rows.
    expect(region.textContent).not.toContain('codex');
    expect(region.textContent).not.toContain('gemini');
    const opencodeButton = within(cliList).getByRole('button', { name: 'Bağlan: opencode CLI' });
    expect(opencodeButton).toHaveTextContent('Bağlan');
    expect(within(cliList).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeInTheDocument();

    const localItems = within(localList).getAllByRole('listitem');
    expect(localItems).toHaveLength(1);
    const ollama = localItems[0]!;
    expect(ollama).toHaveTextContent('Ollama');
    expect(ollama).toHaveTextContent('http://127.0.0.1:11434/v1');
    expect(ollama).toHaveTextContent(AI_DISCOVER_LOCAL_NOTE);

    const modelSelect = within(ollama).getByRole('combobox', { name: 'Model: Ollama' });
    expect(modelSelect).toHaveValue('llama3.2');
    expect(within(modelSelect).getAllByRole('option').map((option) => option.textContent)).toEqual([
      'llama3.2',
      'qwen2.5-coder:7b',
      'deepseek-r1:8b',
    ]);
    expect(within(ollama).getByLabelText('Model')).toBe(modelSelect);
    expect(
      within(ollama).getByRole('button', { name: 'Bağlan: Ollama (llama3.2)' }),
    ).toBeInTheDocument();

    // Exactly one [Yeniden tara], in the section header.
    expect(within(region).getAllByRole('button', { name: AI_DISCOVER_RESCAN })).toHaveLength(1);
    expect(mock.getState().aiKey).toBeNull();
  });

  it('updates the local connect button accessible name when another model is selected', async () => {
    const { user } = await openAi();
    const region = screen.getByRole('region', { name: AI_DISCOVER_HEADING });
    const localList = await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_LOCAL });
    const ollama = within(localList).getAllByRole('listitem')[0]!;
    await user.selectOptions(
      within(ollama).getByRole('combobox', { name: 'Model: Ollama' }),
      'qwen2.5-coder:7b',
    );
    expect(
      within(ollama).getByRole('button', { name: 'Bağlan: Ollama (qwen2.5-coder:7b)' }),
    ).toBeInTheDocument();
    expect(
      within(ollama).queryByRole('button', { name: 'Bağlan: Ollama (llama3.2)' }),
    ).not.toBeInTheDocument();
  });

  it('shows the none-found copy, BYOK note and single [Yeniden tara] when nothing is found', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setDiscoveryConfig({
      cliFound: { opencode: false, claude: false, codex: false, gemini: false },
      localEndpoints: [],
    });
    renderApp(mock, '/settings/ai');
    const region = await screen.findByRole('region', { name: AI_DISCOVER_HEADING });

    expect(
      await within(region).findByText(
        /Bu cihazda kurulu bir AI aracı veya yanıt veren bir yerel model bulunamadı\./,
      ),
    ).toBeInTheDocument();
    const text = region.textContent ?? '';
    expect(text).toContain('Duyarga şu komut satırı araçlarına bakar: opencode, claude, codex, gemini.');
    expect(text).toContain('Yerel modeller için Ollama, LM Studio, llama.cpp ve vLLM gibi sunucuların');
    expect(text).toContain("Bir aracı yeni kurduysanız veya yerel sunucuyu başlattıysanız Yeniden tara'yı kullanın.");
    expect(within(region).getByText(AI_DISCOVER_NONE_BYOK)).toBeInTheDocument();
    expect(within(region).queryByRole('list')).not.toBeInTheDocument();
    expect(within(region).getAllByRole('button', { name: AI_DISCOVER_RESCAN })).toHaveLength(1);
    expect(within(region).getByRole('status')).toHaveTextContent(
      'Tarama bitti: kurulu AI aracı veya yerel model bulunamadı.',
    );
    expect(within(region).getByText(AI_DISCOVER_SECTION_NOTE)).toBeInTheDocument();
  });

  it('re-scans on [Yeniden tara]: partial results list only found rows and announce the summary', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setDiscoveryConfig({
      cliFound: { opencode: false, claude: false, codex: false, gemini: false },
      localEndpoints: [],
    });
    const { user } = renderApp(mock, '/settings/ai');
    const region = await screen.findByRole('region', { name: AI_DISCOVER_HEADING });
    await within(region).findByText(/Bu cihazda kurulu bir AI aracı/);

    // A new agent becomes available on PATH; [Yeniden tara] picks it up.
    mock.setDiscoveryConfig({ cliFound: { claude: true } });
    const release = mock.hold('ai.discover');
    await user.click(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN }));

    expect(await within(region).findByRole('status')).toHaveTextContent(AI_DISCOVER_SCANNING);
    expect(region).toHaveAttribute('aria-busy', 'true');
    expect(within(region).queryByText(/Bu cihazda kurulu bir AI aracı/)).not.toBeInTheDocument();

    await act(async () => {
      release();
    });

    const cliList = await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
    const items = within(cliList).getAllByRole('listitem');
    expect(items).toHaveLength(1);
    expect(items[0]).toHaveTextContent('claude');
    expect(items[0]).not.toHaveTextContent('opencode');
    expect(within(cliList).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeInTheDocument();
    expect(
      within(region).queryByRole('heading', { level: 3, name: AI_DISCOVER_GROUP_LOCAL }),
    ).not.toBeInTheDocument();
    expect(within(region).queryByText(/Bu cihazda kurulu bir AI aracı/)).not.toBeInTheDocument();
    expect(within(region).getByRole('status')).toHaveTextContent(
      'Tarama bitti: 1 komut satırı aracı bulundu.',
    );
    // The active connection is untouched by scanning.
    expect(mock.getState().aiKey).toBeNull();
  });

  it('renders multiple reachable local endpoints as separate rows with per-endpoint models', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setDiscoveryConfig({ localEndpoints: [MOCK_LOCAL_OLLAMA, MOCK_LOCAL_LMSTUDIO] });
    const { user } = renderApp(mock, '/settings/ai');
    const region = await screen.findByRole('region', { name: AI_DISCOVER_HEADING });
    const localList = await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_LOCAL });
    const items = within(localList).getAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent('Ollama');
    expect(items[1]).toHaveTextContent('LM Studio');
    expect(items[1]).toHaveTextContent('http://127.0.0.1:1234/v1');
    const lmStudio = items[1]!;
    expect(within(lmStudio).getByRole('combobox', { name: 'Model: LM Studio' })).toHaveValue(
      'local-model',
    );
    expect(
      within(lmStudio).getByRole('button', { name: 'Bağlan: LM Studio (local-model)' }),
    ).toBeInTheDocument();
    await user.selectOptions(
      within(items[0]!).getByRole('combobox', { name: 'Model: Ollama' }),
      'deepseek-r1:8b',
    );
    expect(
      within(items[0]!).getByRole('button', { name: 'Bağlan: Ollama (deepseek-r1:8b)' }),
    ).toBeInTheDocument();
    expect(within(region).getByRole('status')).toHaveTextContent(
      'Tarama bitti: 2 komut satırı aracı, 2 yerel model bulundu.',
    );
  });
});
