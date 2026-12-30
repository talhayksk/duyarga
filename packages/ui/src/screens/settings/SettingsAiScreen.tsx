/**
 * E-07 — Ayarlar → AI anahtarı (BYOK, #07) + #33 "Sistemde bulunanlar".
 *
 * Provider select (`ai.providers.list`), API key (password field + show/hide),
 * model and base URL for Azure OpenAI / OpenAI-compatible endpoints. [Bağlan ve
 * doğrula] calls `ai.keySet` (loading "Anahtar doğrulanıyor…"); success shows
 * only the masked status ("Bağlı: … • Anahtar: ••••••••7kQ2 • Son kullanım: —")
 * and [Bağlantıyı kes] (confirmation → `ai.keyRemove`). Error states: 401,
 * offline and timeout copy; the key is never saved on failure and never shown
 * in clear after saving.
 *
 * #33: the connected card is the single connection card for all kinds (BYOK
 * unchanged, CLI "Bağlı: CLI: opencode (kendi oturumu) • Anahtar: gerekmez",
 * local with address + model); disconnect confirmation copy depends on the
 * kind. The "Sistemde bulunanlar" section lives below and runs discovery on
 * open. A successful discovery connect focuses the card heading and announces
 * "Bağlandı: …"; a disconnect focuses the page heading.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useIpc } from '../../app/ipcContext';
import { useOffline } from '../../app/useOffline';
import type { AiProvider } from '../../ipc/contract';
import type { ShellData } from '../../ipc/adapters';
import {
  aiKeySetErrorMessage,
  aiProviderLabel,
  errorMessage,
  toAiKeyStatusView,
  toAiProvidersView,
  type AiKeyStatusView,
  type AiProviderView,
} from '../../ipc/adapters';
import {
  AI_BASE_URL_REQUIRED_ERROR,
  AI_DISCONNECT_TITLE,
  AI_DISCONNECTED_NOTICE,
  AI_KEY_REQUIRED_ERROR,
  AI_KEY_VERIFYING,
  AI_MODEL_REQUIRED_ERROR,
  AI_OFFLINE_NOTE,
  AI_SETTINGS_EMPTY_COPY,
  LOCAL_CARD_NOTE,
  aiDisconnectBody,
  cliAgentFromLabel,
  cliCardNote,
  connectedAnnouncement,
  localServerName,
} from '../../domain/decisions';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import { AiDiscoverySection } from './AiDiscoverySection';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

interface FieldErrors {
  apiKey?: string;
  model?: string;
  baseUrl?: string;
}

export function SettingsAiScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const offline = useOffline();
  const setAnnouncement = useAppStore((s) => s.setAnnouncement);

  const providersQuery = useQuery({
    queryKey: ['ai-providers'],
    queryFn: async () => toAiProvidersView(await client.request('ai.providers.list', {})),
  });
  const keyStatusQuery = useQuery({
    queryKey: ['ai-key-status'],
    queryFn: async () => toAiKeyStatusView(await client.request('ai.keyStatus', {})),
  });

  const providers = useMemo<AiProviderView[]>(
    () => providersQuery.data ?? [],
    [providersQuery.data],
  );
  const keyStatus = keyStatusQuery.data;

  const [providerId, setProviderId] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [model, setModel] = useState('');
  const [baseUrl, setBaseUrl] = useState('');
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({});
  const [busy, setBusy] = useState(false);
  const [connectError, setConnectError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [disconnectOpen, setDisconnectOpen] = useState(false);
  const [disconnectBusy, setDisconnectBusy] = useState(false);
  const [disconnectError, setDisconnectError] = useState<string | null>(null);
  const connectedTitleRef = useRef<HTMLParagraphElement>(null);
  const pendingConnectFocusRef = useRef(false);
  const pendingTitleFocusRef = useRef(false);

  // Default to the first provider once the list arrives (and keep the model in sync).
  useEffect(() => {
    if (providers.length === 0 || providerId !== '') return;
    const first = providers[0]!;
    setProviderId(first.id);
    if (model === '') setModel(first.defaultModel);
  }, [providers, providerId, model]);

  const selected = providers.find((provider) => provider.id === providerId) ?? null;
  const connected = keyStatus?.connected === true;
  const connectionKind = keyStatus?.connectionKind ?? null;
  const isByok = connected && (connectionKind === null || connectionKind === 'byok');
  const cliAgent = cliAgentFromLabel(keyStatus?.providerLabel);

  // #33: after a successful discovery connect focus moves to the connected
  // card heading (type label); after a disconnect focus moves to the page h1.
  useEffect(() => {
    if (!pendingConnectFocusRef.current || !connected || !connectedTitleRef.current) return;
    pendingConnectFocusRef.current = false;
    connectedTitleRef.current.focus();
  }, [connected, keyStatus]);

  useEffect(() => {
    if (!pendingTitleFocusRef.current || connected || keyStatusQuery.isPending) return;
    pendingTitleFocusRef.current = false;
    document.getElementById('ai-screen-title')?.focus();
  }, [connected, keyStatusQuery.isPending]);

  function handleProviderChange(nextId: string) {
    const previous = selected;
    const next = providers.find((provider) => provider.id === nextId) ?? null;
    setProviderId(nextId);
    setFieldErrors({});
    if (next && (model.trim() === '' || model === previous?.defaultModel)) {
      setModel(next.defaultModel);
    }
  }

  function validate(): FieldErrors {
    const errors: FieldErrors = {};
    if (apiKey.trim() === '') errors.apiKey = AI_KEY_REQUIRED_ERROR;
    if (model.trim() === '') errors.model = AI_MODEL_REQUIRED_ERROR;
    if (selected?.requiresBaseUrl && baseUrl.trim() === '') {
      errors.baseUrl = AI_BASE_URL_REQUIRED_ERROR;
    }
    return errors;
  }

  async function handleConnect() {
    if (busy || !selected) return;
    setConnectError(null);
    setNotice(null);
    const errors = validate();
    setFieldErrors(errors);
    if (Object.keys(errors).length > 0) return;
    setBusy(true);
    try {
      const raw = await client.request('ai.keySet', {
        provider: selected.id as AiProvider,
        api_key: apiKey.trim(),
        model: model.trim(),
        ...(selected.requiresBaseUrl ? { base_url: baseUrl.trim() } : {}),
      });
      const status = toAiKeyStatusView(raw);
      queryClient.setQueryData(['ai-key-status'], status);
      setApiKey('');
      setShowKey(false);
      setBaseUrl('');
      setAnnouncement(`AI bağlantısı doğrulandı: ${status.providerLabel ?? selected.label}.`);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['ai-key-status'] }),
        queryClient.invalidateQueries({ queryKey: ['shell'] }),
      ]);
    } catch (error) {
      setConnectError(aiKeySetErrorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function handleDisconnect() {
    if (disconnectBusy) return;
    setDisconnectBusy(true);
    setDisconnectError(null);
    try {
      await client.request('ai.keyRemove', {});
      queryClient.setQueryData<AiKeyStatusView>(['ai-key-status'], toAiKeyStatusView({ connected: false }));
      setDisconnectOpen(false);
      pendingTitleFocusRef.current = true;
      setNotice(AI_DISCONNECTED_NOTICE);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['ai-key-status'] }),
        queryClient.invalidateQueries({ queryKey: ['shell'] }),
      ]);
    } catch (error) {
      setDisconnectError(errorMessage(error));
    } finally {
      setDisconnectBusy(false);
    }
  }

  /** #33: a discovery connect succeeded — update the shared status, announce and focus the card. */
  function handleDiscoveryConnected(status: AiKeyStatusView) {
    pendingConnectFocusRef.current = true;
    setNotice(connectedAnnouncement(status.providerLabel ?? 'AI bağlantısı'));
    queryClient.setQueryData<AiKeyStatusView>(['ai-key-status'], status);
    void Promise.all([
      queryClient.invalidateQueries({ queryKey: ['ai-key-status'] }),
      queryClient.invalidateQueries({ queryKey: ['shell'] }),
    ]);
  }

  const keyStatusLine =
    keyStatus?.line ||
    (shell.ai.connected
      ? `Bağlı: ${aiProviderLabel(shell.ai.provider)} • Anahtar: •••••••• • Son kullanım: —`
      : '');

  return (
    <div className={styles.page}>
      <ScreenTitle id="ai-screen-title" level={2}>
        AI anahtarı
      </ScreenTitle>

      {notice ? (
        <p role="status" className={styles.noticeStatus}>
          {notice}
        </p>
      ) : null}

      {keyStatusQuery.isPending ? (
        <p role="status">Anahtar durumu yükleniyor…</p>
      ) : keyStatusQuery.isError ? (
        <ErrorBox
          message={errorMessage(keyStatusQuery.error)}
          actionLabel="Yeniden dene"
          onAction={() => void keyStatusQuery.refetch()}
        />
      ) : connected ? (
        <section className={styles.card} aria-labelledby="ai-connected-title">
          <h2 id="ai-connected-title" className={styles.cardTitle}>
            AI bağlantısı
          </h2>
          <p
            ref={connectedTitleRef}
            tabIndex={-1}
            className={styles.guidanceTitle}
            data-testid="ai-key-status"
          >
            {isByok ? keyStatusLine : (keyStatus?.titleLine ?? '')}
          </p>
          {isByok ? (
            <>
              {keyStatus?.model ? <p className={styles.muted}>Model: {keyStatus.model}</p> : null}
              <p className={styles.muted}>
                Anahtar yalnızca işletim sisteminin kimlik bilgisi kasasında saklanır; arayüzde,
                raporlarda ve kayıtlarda açık metin olarak görünmez.
              </p>
            </>
          ) : (
            <>
              {keyStatus?.details.map((detail) => (
                <p key={detail} className={styles.muted}>
                  {detail}
                </p>
              ))}
              <p className={styles.muted}>
                {connectionKind === 'cli' ? cliCardNote(cliAgent ?? 'CLI') : LOCAL_CARD_NOTE}
              </p>
            </>
          )}
          <div className={styles.consentActions}>
            <Button
              variant="secondary"
              onClick={() => {
                setDisconnectError(null);
                setDisconnectOpen(true);
              }}
            >
              Bağlantıyı kes
            </Button>
          </div>
        </section>
      ) : (
        <>
          <section className={styles.card} aria-labelledby="ai-empty-title">
            <h2 id="ai-empty-title" className={styles.cardTitle}>
              AI anahtarı bağlı değil
            </h2>
            <p>{AI_SETTINGS_EMPTY_COPY}</p>
          </section>

          {providersQuery.isError ? (
            <ErrorBox
              message={errorMessage(providersQuery.error)}
              actionLabel="Yeniden dene"
              onAction={() => void providersQuery.refetch()}
            />
          ) : null}

          <section className={styles.card} aria-labelledby="ai-connect-title">
            <h2 id="ai-connect-title" className={styles.cardTitle}>
              Anahtar bağla
            </h2>
            {offline ? (
              <p role="status" id="ai-offline-reason" className={styles.noticeStatus}>
                {AI_OFFLINE_NOTE}
              </p>
            ) : null}
            <form
              className={styles.stack}
              onSubmit={(event) => {
                event.preventDefault();
                void handleConnect();
              }}
              noValidate
            >
              <div className={styles.formGrid}>
                <div className={comp.field}>
                  <label htmlFor="ai-provider" className={comp.fieldLabel}>
                    Sağlayıcı
                  </label>
                  <select
                    id="ai-provider"
                    className={comp.select}
                    value={providerId}
                    onChange={(event) => handleProviderChange(event.target.value)}
                    disabled={busy || providers.length === 0}
                  >
                    {providers.map((provider) => (
                      <option key={provider.id} value={provider.id}>
                        {provider.label}
                      </option>
                    ))}
                  </select>
                </div>

                <div className={comp.field}>
                  <label htmlFor="ai-model" className={comp.fieldLabel}>
                    Model
                  </label>
                  <input
                    id="ai-model"
                    type="text"
                    className={comp.input}
                    value={model}
                    onChange={(event) => {
                      setModel(event.target.value);
                      setFieldErrors((prev) => ({ ...prev, model: undefined }));
                    }}
                    disabled={busy}
                    aria-invalid={fieldErrors.model ? true : undefined}
                    aria-describedby={fieldErrors.model ? 'ai-model-error' : undefined}
                    autoComplete="off"
                  />
                  {fieldErrors.model ? (
                    <p id="ai-model-error" className={styles.fieldError}>
                      {fieldErrors.model}
                    </p>
                  ) : null}
                </div>
              </div>

              {selected?.requiresBaseUrl ? (
                <div className={comp.field}>
                  <label htmlFor="ai-base-url" className={comp.fieldLabel}>
                    Temel adres (base URL)
                  </label>
                  <input
                    id="ai-base-url"
                    type="url"
                    className={comp.input}
                    value={baseUrl}
                    onChange={(event) => {
                      setBaseUrl(event.target.value);
                      setFieldErrors((prev) => ({ ...prev, baseUrl: undefined }));
                    }}
                    disabled={busy}
                    placeholder="https://ornek.openai.azure.com"
                    aria-invalid={fieldErrors.baseUrl ? true : undefined}
                    aria-describedby={fieldErrors.baseUrl ? 'ai-base-url-error' : undefined}
                    autoComplete="off"
                  />
                  {fieldErrors.baseUrl ? (
                    <p id="ai-base-url-error" className={styles.fieldError}>
                      {fieldErrors.baseUrl}
                    </p>
                  ) : null}
                </div>
              ) : null}

              <div className={styles.keyRow}>
                <div className={comp.field}>
                  <label htmlFor="ai-api-key" className={comp.fieldLabel}>
                    API anahtarı
                  </label>
                  <input
                    id="ai-api-key"
                    type={showKey ? 'text' : 'password'}
                    className={comp.input}
                    value={apiKey}
                    onChange={(event) => {
                      setApiKey(event.target.value);
                      setFieldErrors((prev) => ({ ...prev, apiKey: undefined }));
                    }}
                    disabled={busy}
                    autoComplete="off"
                    spellCheck={false}
                    aria-invalid={fieldErrors.apiKey ? true : undefined}
                    aria-describedby={
                      fieldErrors.apiKey ? 'ai-api-key-error ai-api-key-hint' : 'ai-api-key-hint'
                    }
                  />
                </div>
                <Button
                  variant="secondary"
                  onClick={() => setShowKey((prev) => !prev)}
                  disabled={busy}
                  aria-label={showKey ? 'Anahtarı gizle' : 'Anahtarı göster'}
                  aria-pressed={showKey}
                >
                  {showKey ? 'Gizle' : 'Göster'}
                </Button>
              </div>
              <p id="ai-api-key-hint" className={comp.fieldHint}>
                Anahtar yalnızca sağlayıcıda doğrulandıktan sonra işletim sisteminin kimlik
                bilgisi kasasına yazılır; arayüzde açık metin olarak gösterilmez.
              </p>
              {fieldErrors.apiKey ? (
                <p id="ai-api-key-error" className={styles.fieldError}>
                  {fieldErrors.apiKey}
                </p>
              ) : null}

              {connectError ? <ErrorBox message={connectError} /> : null}

              <div className={styles.consentActions}>
                <Button
                  type="submit"
                  variant="primary"
                  disabled={busy || providers.length === 0}
                  aria-describedby={offline ? 'ai-offline-reason' : undefined}
                >
                  {busy ? 'Doğrulanıyor…' : 'Bağlan ve doğrula'}
                </Button>
              </div>
              {busy ? (
                <p role="status" className={styles.noticeStatus}>
                  {AI_KEY_VERIFYING}
                </p>
              ) : null}
            </form>
          </section>
        </>
      )}

      <AiDiscoverySection keyStatus={keyStatus} onConnected={handleDiscoveryConnected} />

      {disconnectOpen ? (
        <ModalDialog
          title={AI_DISCONNECT_TITLE}
          eyebrow="AI bağlantısı"
          onClose={() => {
            if (!disconnectBusy) setDisconnectOpen(false);
          }}
          dismissable={!disconnectBusy}
          footer={
            <>
              <Button
                variant="secondary"
                onClick={() => setDisconnectOpen(false)}
                disabled={disconnectBusy}
              >
                Vazgeç
              </Button>
              <Button
                variant="primary"
                onClick={() => void handleDisconnect()}
                disabled={disconnectBusy}
              >
                {disconnectBusy ? 'Kesiliyor…' : 'Bağlantıyı kes'}
              </Button>
            </>
          }
        >
          <p>
            {aiDisconnectBody(connectionKind, {
              agent: cliAgent,
              serverName: localServerName(keyStatus?.providerLabel),
            })}
          </p>
          {disconnectError ? <ErrorBox message={disconnectError} /> : null}
        </ModalDialog>
      ) : null}
    </div>
  );
}
