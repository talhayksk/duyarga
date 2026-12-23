/**
 * #33 — E-07 "Sistemde bulunanlar" section (UX addendum Ek-1..Ek-10).
 *
 * Opened inside the AI settings tab, below the BYOK area. On mount it calls
 * `ai.discover` (fresh scan on every open); [Yeniden tara] re-scans without
 * touching the active connection. Only found allowlisted CLI agents and
 * reachable local endpoints with a non-empty model list are listed.
 * [Bağlan] connects with `ai.connectCli({agent_id})` or
 * `ai.connectLocal({base_url, model})`; when another connection is active a
 * short switch confirmation opens first. Errors are `role="alert"` boxes with
 * the fixed Ek-5 copy; recovery is the section's single [Yeniden tara].
 * Success hands the new status to the page (cache + focus connected heading +
 * live announcement "Bağlandı: …").
 */
import { Fragment, useEffect, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useIpc } from '../../app/ipcContext';
import {
  aiConnectErrorMessage,
  errorMessage,
  toAiDiscoveryView,
  toAiKeyStatusView,
  type AiKeyStatusView,
  type CliAgentView,
  type LocalEndpointView,
} from '../../ipc/adapters';
import {
  AI_DISCOVER_CLI_CONNECTED_META,
  AI_DISCOVER_CLI_META,
  AI_DISCOVER_CONNECT,
  AI_DISCOVER_CONNECTED_CHIP,
  AI_DISCOVER_CONNECTING,
  AI_DISCOVER_GROUP_CLI,
  AI_DISCOVER_GROUP_LOCAL,
  AI_DISCOVER_HEADING,
  AI_DISCOVER_INTRO,
  AI_DISCOVER_LOCAL_NOTE,
  AI_DISCOVER_MODEL_LABEL,
  AI_DISCOVER_NONE_BYOK,
  AI_DISCOVER_NONE_LEAD,
  AI_DISCOVER_NONE_MID,
  AI_DISCOVER_RESCAN,
  AI_DISCOVER_SCANNING,
  AI_DISCOVER_SECTION_NOTE,
  AI_SWITCH_TITLE,
  aiSwitchBody,
  cliAgentFromLabel,
  cliConnectAriaLabel,
  connectingStatusText,
  discoverySummary,
  localConnectAriaLabel,
  localModelAriaLabel,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

type ConnectTarget =
  | { kind: 'cli'; agent: CliAgentView }
  | { kind: 'local'; endpoint: LocalEndpointView; model: string };

/** Accessible name of the row [Bağlan] button (also used to restore focus after errors). */
function connectButtonLabel(target: ConnectTarget): string {
  return target.kind === 'cli'
    ? cliConnectAriaLabel(target.agent.displayName)
    : localConnectAriaLabel(target.endpoint.displayName, target.model);
}

/** "Bağlanıyor… CLI: opencode" / "Bağlanıyor… Yerel model — Ollama (llama3.2)" target part. */
function connectingTargetLabel(target: ConnectTarget): string {
  return target.kind === 'cli'
    ? `CLI: ${target.agent.displayName}`
    : `Yerel model — ${target.endpoint.displayName} (${target.model})`;
}

/** Switch-confirmation label of the next connection (UX Ek-5). */
function switchTargetLabel(target: ConnectTarget): string {
  return target.kind === 'cli'
    ? `CLI: ${target.agent.displayName} (kendi oturumu)`
    : `Yerel model — ${target.endpoint.displayName}`;
}

function ConnectedChip() {
  return (
    <span className={styles.connectedChip}>
      <svg aria-hidden="true" focusable="false" width="16" height="16" viewBox="0 0 16 16">
        <path
          d="M3 8.5l3.2 3.2L13 4.9"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      {AI_DISCOVER_CONNECTED_CHIP}
    </span>
  );
}

export interface AiDiscoverySectionProps {
  /** Current single active connection (from `ai.keyStatus`), undefined while loading. */
  keyStatus: AiKeyStatusView | undefined;
  /** Called after a successful connect with the new `ai.keyStatus` view. */
  onConnected: (status: AiKeyStatusView) => void;
}

export function AiDiscoverySection({ keyStatus, onConnected }: AiDiscoverySectionProps) {
  const { client } = useIpc();
  const sectionRef = useRef<HTMLElement>(null);
  const attemptLabelRef = useRef<string | null>(null);

  const [selectedModels, setSelectedModels] = useState<Record<string, string>>({});
  const [connecting, setConnecting] = useState<ConnectTarget | null>(null);
  const [connectError, setConnectError] = useState<string | null>(null);
  const [pendingSwitch, setPendingSwitch] = useState<ConnectTarget | null>(null);
  const [scanSummary, setScanSummary] = useState<string | null>(null);

  const discoverQuery = useQuery({
    queryKey: ['ai-discover'],
    queryFn: async () => toAiDiscoveryView(await client.request('ai.discover', {})),
    staleTime: 0,
    gcTime: 0,
    refetchOnWindowFocus: false,
  });

  const scanning = discoverQuery.isPending || discoverQuery.isFetching;
  const busy = connecting !== null;
  const view = discoverQuery.data;
  const dataUpdatedAt = discoverQuery.dataUpdatedAt;

  // A successful scan announces the result in one sentence and clears any
  // previous connect error (UX Ek-5 / Ek-8).
  useEffect(() => {
    if (dataUpdatedAt === 0 || !view) return;
    setScanSummary(discoverySummary(view.cliAgents.length, view.localEndpoints.length));
    setConnectError(null);
  }, [dataUpdatedAt, view]);

  // After a connect error focus stays on the clicked [Bağlan] button (re-enabled).
  useEffect(() => {
    if (connectError === null || connecting !== null) return;
    const label = attemptLabelRef.current;
    if (!label) return;
    const buttons = sectionRef.current?.querySelectorAll('button') ?? [];
    for (const button of buttons) {
      if (button.getAttribute('aria-label') === label) {
        button.focus();
        break;
      }
    }
  }, [connectError, connecting]);

  const activeCliAgent =
    keyStatus?.connected && keyStatus.connectionKind === 'cli'
      ? cliAgentFromLabel(keyStatus.providerLabel)
      : null;
  const activeLocalBaseUrl =
    keyStatus?.connected && keyStatus.connectionKind === 'local' ? keyStatus.baseUrl : null;

  function modelFor(endpoint: LocalEndpointView): string {
    const chosen = selectedModels[endpoint.id];
    return chosen && endpoint.models.includes(chosen) ? chosen : endpoint.models[0]!;
  }

  function handleRescan() {
    if (scanning || busy) return;
    setScanSummary(null);
    void discoverQuery.refetch();
  }

  function handleConnectClick(target: ConnectTarget) {
    if (scanning || busy) return;
    // Another connection is active → short switch confirmation first (UX Ek-5).
    if (keyStatus?.connected) {
      setPendingSwitch(target);
      return;
    }
    void runConnect(target);
  }

  async function runConnect(target: ConnectTarget) {
    setPendingSwitch(null);
    setConnectError(null);
    setScanSummary(null);
    attemptLabelRef.current = connectButtonLabel(target);
    setConnecting(target);
    try {
      const raw =
        target.kind === 'cli'
          ? await client.request('ai.connectCli', { agent_id: target.agent.id })
          : await client.request('ai.connectLocal', {
              base_url: target.endpoint.baseUrl,
              model: target.model,
            });
      const status = toAiKeyStatusView(raw);
      setConnecting(null);
      onConnected(status);
    } catch (error) {
      setConnecting(null);
      setConnectError(
        aiConnectErrorMessage(error, {
          agent: target.kind === 'cli' ? target.agent.displayName : null,
          displayName: target.kind === 'local' ? target.endpoint.displayName : null,
          baseUrl: target.kind === 'local' ? target.endpoint.baseUrl : null,
          model: target.kind === 'local' ? target.model : null,
        }),
      );
    }
  }

  const hasResults = view !== undefined && (view.cliAgents.length > 0 || view.localEndpoints.length > 0);
  const alertText =
    connectError ?? (discoverQuery.isError ? errorMessage(discoverQuery.error) : null);

  return (
    <section
      ref={sectionRef}
      className={`${styles.card} ${styles.discoverSection}`}
      aria-labelledby="ai-discover-title"
      aria-busy={scanning || undefined}
    >
      <div className={styles.discoverHead}>
        <h2 id="ai-discover-title" className={styles.cardTitle}>
          {AI_DISCOVER_HEADING}
        </h2>
        <Button
          variant="secondary"
          className={styles.discoverButton}
          onClick={handleRescan}
          disabled={scanning || busy}
        >
          {AI_DISCOVER_RESCAN}
        </Button>
      </div>

      <p>{AI_DISCOVER_INTRO}</p>

      {alertText ? <ErrorBox message={alertText} /> : null}

      {scanning ? (
        <p role="status" className={styles.noticeStatus}>
          {AI_DISCOVER_SCANNING}
        </p>
      ) : connecting !== null ? (
        <p role="status" className="sr-only">
          {connectingStatusText(connectingTargetLabel(connecting))}
        </p>
      ) : scanSummary !== null ? (
        <p role="status" className="sr-only">
          {scanSummary}
        </p>
      ) : null}

      {!scanning && view !== undefined && hasResults ? (
        <div className={styles.discoverGroups}>
          {view.cliAgents.length > 0 ? (
            <div className={styles.discoverGroup}>
              <h3 id="ai-discover-cli-title" className={styles.groupTitle}>
                {AI_DISCOVER_GROUP_CLI}
              </h3>
              <ul className={styles.discoverList} aria-labelledby="ai-discover-cli-title">
                {view.cliAgents.map((agent) => {
                  const isConnected = activeCliAgent === agent.id;
                  const isConnecting =
                    connecting?.kind === 'cli' && connecting.agent.id === agent.id;
                  return (
                    <li
                      key={agent.id}
                      className={styles.discoverRow}
                      aria-busy={isConnecting || undefined}
                    >
                      <div className={styles.discoverInfo}>
                        <p className={styles.discoverName}>{agent.displayName}</p>
                        <p className={`${styles.muted} ${styles.small}`}>
                          {isConnected ? AI_DISCOVER_CLI_CONNECTED_META : AI_DISCOVER_CLI_META}
                        </p>
                      </div>
                      {isConnected ? (
                        <ConnectedChip />
                      ) : (
                        <Button
                          variant="secondary"
                          className={styles.discoverButton}
                          disabled={busy || scanning}
                          aria-label={cliConnectAriaLabel(agent.displayName)}
                          onClick={() => handleConnectClick({ kind: 'cli', agent })}
                        >
                          {isConnecting ? AI_DISCOVER_CONNECTING : AI_DISCOVER_CONNECT}
                        </Button>
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : null}

          {view.localEndpoints.length > 0 ? (
            <div className={styles.discoverGroup}>
              <h3 id="ai-discover-local-title" className={styles.groupTitle}>
                {AI_DISCOVER_GROUP_LOCAL}
              </h3>
              <ul className={styles.discoverList} aria-labelledby="ai-discover-local-title">
                {view.localEndpoints.map((endpoint) => {
                  const model = modelFor(endpoint);
                  const isConnected = activeLocalBaseUrl === endpoint.baseUrl;
                  const isConnecting =
                    connecting?.kind === 'local' &&
                    connecting.endpoint.baseUrl === endpoint.baseUrl;
                  const modelId = `ai-discover-model-${endpoint.id}`;
                  return (
                    <li
                      key={endpoint.baseUrl}
                      className={styles.discoverRow}
                      aria-busy={isConnecting || undefined}
                    >
                      <div className={styles.discoverInfo}>
                        <p className={styles.discoverName}>{endpoint.displayName}</p>
                        <p className={styles.discoverAddress}>{endpoint.baseUrl}</p>
                        {isConnected ? (
                          <p className={`${styles.muted} ${styles.small}`}>
                            {`${AI_DISCOVER_MODEL_LABEL}: ${keyStatus?.model ?? model}`}
                          </p>
                        ) : null}
                      </div>
                      {isConnected ? (
                        <ConnectedChip />
                      ) : (
                        <div className={styles.discoverControls}>
                          <div className={`${comp.field} ${styles.discoverModelField}`}>
                            <label htmlFor={modelId} className={comp.fieldLabel}>
                              {AI_DISCOVER_MODEL_LABEL}
                            </label>
                            <select
                              id={modelId}
                              className={comp.select}
                              value={model}
                              onChange={(event) => {
                                const next = event.target.value;
                                setSelectedModels((prev) => ({ ...prev, [endpoint.id]: next }));
                              }}
                              disabled={busy || scanning}
                              aria-label={localModelAriaLabel(endpoint.displayName)}
                            >
                              {endpoint.models.map((item) => (
                                <option key={item} value={item}>
                                  {item}
                                </option>
                              ))}
                            </select>
                          </div>
                          <Button
                            variant="secondary"
                            className={styles.discoverButton}
                            disabled={busy || scanning}
                            aria-label={localConnectAriaLabel(endpoint.displayName, model)}
                            onClick={() =>
                              handleConnectClick({ kind: 'local', endpoint, model })
                            }
                          >
                            {isConnecting ? AI_DISCOVER_CONNECTING : AI_DISCOVER_CONNECT}
                          </Button>
                        </div>
                      )}
                      <p className={styles.discoverRowNote}>{AI_DISCOVER_LOCAL_NOTE}</p>
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : null}
        </div>
      ) : null}

      {!scanning && view !== undefined && !hasResults && alertText === null ? (
        <div className={styles.stackSm}>
          <p>
            {AI_DISCOVER_NONE_LEAD}{' '}
            {(['opencode', 'claude', 'codex', 'gemini'] as const).map((name, index) => (
              <Fragment key={name}>
                {index > 0 ? ', ' : null}
                <code className={styles.inlineCode}>{name}</code>
              </Fragment>
            ))}
            {`. ${AI_DISCOVER_NONE_MID}`}
          </p>
          <p className={styles.muted}>{AI_DISCOVER_NONE_BYOK}</p>
        </div>
      ) : null}

      <p className={styles.discoverFooterNote}>{AI_DISCOVER_SECTION_NOTE}</p>

      {pendingSwitch !== null ? (
        <ModalDialog
          title={AI_SWITCH_TITLE}
          eyebrow="AI bağlantısı"
          onClose={() => setPendingSwitch(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setPendingSwitch(null)}>
                Vazgeç
              </Button>
              <Button variant="primary" onClick={() => void runConnect(pendingSwitch)}>
                {AI_DISCOVER_CONNECT}
              </Button>
            </>
          }
        >
          <p>
            {aiSwitchBody(
              keyStatus?.providerLabel ?? 'AI bağlantısı',
              switchTargetLabel(pendingSwitch),
            )}
          </p>
          {pendingSwitch.kind === 'local' ? (
            <p>{`${AI_DISCOVER_MODEL_LABEL}: ${pendingSwitch.model}`}</p>
          ) : null}
        </ModalDialog>
      ) : null}
    </section>
  );
}
