/**
 * E-35 GitHub connection dialog (#21; architecture §6.5):
 *  - GitHub App device flow: [GitHub ile bağlan] → user code (selectable /
 *    copyable) + verification link + remaining time; polls `git.auth.pollDeviceFlow`
 *    at the server `interval`, honours `slow_down` (+5 s backoff) and stops on
 *    authorized / expired / denied / error or cancel (unmount cleans the timer);
 *  - fine-grained PAT fallback: password field + [Bağlan]; the token is sent
 *    once to `git.auth.setPat`, never stored in state, never displayed;
 *  - connected state: "Bağlı: <login>" + [Bağlantıyı kes] with inline confirm.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { DeviceFlowStart } from '../../ipc/contract';
import { errorCode, gitAuthErrorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  GITHUB_DEVICE_APP_NOT_CONFIGURED,
  GITHUB_DEVICE_CANCEL,
  GITHUB_DEVICE_CODE_HINT,
  GITHUB_DEVICE_CODE_LABEL,
  GITHUB_DEVICE_DENIED,
  GITHUB_DEVICE_ERROR,
  GITHUB_DEVICE_EXPIRED,
  GITHUB_DEVICE_OPEN,
  GITHUB_DEVICE_PENDING,
  GITHUB_DEVICE_RETRY,
  GITHUB_DEVICE_SLOW,
  GITHUB_DEVICE_START,
  GITHUB_DEVICE_STARTING,
  GITHUB_DIALOG_EYEBROW,
  GITHUB_DIALOG_INTRO,
  GITHUB_DIALOG_TITLE,
  GITHUB_METHOD_DEVICE,
  GITHUB_METHOD_PAT,
  GITHUB_PAT_CONNECT,
  GITHUB_PAT_CONNECTING,
  GITHUB_PAT_HINT,
  GITHUB_PAT_LABEL,
  GITHUB_PAT_NEVER_SHOWN,
  GITHUB_PAT_PERMISSIONS,
  GITHUB_PAT_REQUIRED,
  GITHUB_SIGN_OUT_BODY,
  GITHUB_SIGN_OUT_TITLE,
  GIT_CANCEL,
  GIT_CLOSE,
  GIT_SIGN_OUT,
  githubDeviceRemainingLabel,
} from '../../domain/git';
import type { GitAuthStatus } from '../../ipc/contract';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';

type DeviceStatus =
  | 'idle'
  | 'waiting'
  | 'authorized'
  | 'expired'
  | 'denied'
  | 'error'
  | 'app_not_configured';

export interface GitHubConnectDialogProps {
  auth: GitAuthStatus;
  /** Open directly on the "Bağlantıyı kes" confirmation (E-35 card button). */
  startSignOut?: boolean;
  onClose: () => void;
}

export function GitHubConnectDialog({ auth, startSignOut = false, onClose }: GitHubConnectDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [method, setMethod] = useState<'device' | 'pat'>('device');

  const [deviceStatus, setDeviceStatus] = useState<DeviceStatus>('idle');
  const [flow, setFlow] = useState<DeviceFlowStart | null>(null);
  const [intervalSec, setIntervalSec] = useState(5);
  const [remaining, setRemaining] = useState(0);
  const [pollTick, setPollTick] = useState(0);
  const [slowDown, setSlowDown] = useState(false);
  const [deviceError, setDeviceError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [copied, setCopied] = useState(false);
  const [authorizedLogin, setAuthorizedLogin] = useState<string | null>(null);

  const [token, setToken] = useState('');
  const [patError, setPatError] = useState<string | null>(null);
  const [patBusy, setPatBusy] = useState(false);

  const [confirmingSignOut, setConfirmingSignOut] = useState(startSignOut);
  const [signOutBusy, setSignOutBusy] = useState(false);
  const [signOutError, setSignOutError] = useState<string | null>(null);

  const codeInputRef = useRef<HTMLInputElement>(null);

  const refreshAuth = useCallback(async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['git-auth'] }),
      queryClient.invalidateQueries({ queryKey: ['git-status'] }),
      queryClient.invalidateQueries({ queryKey: ['git-prs'] }),
      queryClient.invalidateQueries({ queryKey: ['report-preview'] }),
      queryClient.invalidateQueries({ queryKey: ['shell'] }),
    ]);
  }, [queryClient]);

  const startDeviceFlow = useCallback(async () => {
    setStarting(true);
    setDeviceError(null);
    setSlowDown(false);
    setCopied(false);
    try {
      const start = await client.request('git.auth.startDeviceFlow', {});
      setFlow(start);
      setIntervalSec(Math.max(1, start.interval));
      setRemaining(start.expires_in);
      setPollTick(0);
      setDeviceStatus('waiting');
    } catch (error) {
      if (errorCode(error) === 'GITHUB_APP_NOT_CONFIGURED') {
        setDeviceStatus('app_not_configured');
      } else {
        setDeviceStatus('error');
        setDeviceError(gitAuthErrorMessage(error, 'device'));
      }
    } finally {
      setStarting(false);
    }
  }, [client]);

  const cancelDeviceFlow = useCallback(() => {
    setDeviceStatus('idle');
    setFlow(null);
    setSlowDown(false);
    setDeviceError(null);
  }, []);

  // Polling loop: one poll per server interval; `pollTick` reschedules after a
  // pending / slow_down answer; any status change or unmount clears the timer.
  useEffect(() => {
    if (deviceStatus !== 'waiting' || flow === null) return;
    let cancelled = false;
    const delay = Math.max(1, intervalSec) * 1000;
    const timer = setTimeout(() => {
      void (async () => {
        try {
          const poll = await client.request('git.auth.pollDeviceFlow', {});
          if (cancelled) return;
          if (poll.state === 'pending') {
            setSlowDown(false);
            setPollTick((value) => value + 1);
          } else if (poll.state === 'slow_down') {
            setSlowDown(true);
            setIntervalSec((value) => value + 5);
            setPollTick((value) => value + 1);
          } else if (poll.state === 'authorized') {
            setDeviceStatus('authorized');
            setAuthorizedLogin(poll.login ?? null);
            setFlow(null);
            await refreshAuth();
          } else if (poll.state === 'expired') {
            setDeviceStatus('expired');
            setFlow(null);
          } else if (poll.state === 'denied') {
            setDeviceStatus('denied');
            setFlow(null);
          } else {
            setDeviceStatus('error');
            setDeviceError(
              poll.error_code === 'GITHUB_APP_NOT_CONFIGURED'
                ? GITHUB_DEVICE_APP_NOT_CONFIGURED
                : GITHUB_DEVICE_ERROR,
            );
            setFlow(null);
          }
        } catch (error) {
          if (cancelled) return;
          if (errorCode(error) === 'GITHUB_APP_NOT_CONFIGURED') {
            setDeviceStatus('app_not_configured');
          } else {
            setDeviceStatus('error');
            setDeviceError(gitAuthErrorMessage(error, 'device'));
          }
          setFlow(null);
        }
      })();
    }, delay);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [client, deviceStatus, flow, intervalSec, pollTick, refreshAuth]);

  // Remaining-time countdown while a device code is pending.
  useEffect(() => {
    if (deviceStatus !== 'waiting' || remaining <= 0) return;
    const id = setInterval(() => setRemaining((value) => Math.max(0, value - 1)), 1000);
    return () => clearInterval(id);
  }, [deviceStatus, remaining]);

  useEffect(() => {
    if (deviceStatus === 'waiting' && remaining === 0) {
      setDeviceStatus('expired');
      setFlow(null);
    }
  }, [deviceStatus, remaining]);

  async function copyCode(): Promise<void> {
    if (!flow) return;
    try {
      if (
        typeof navigator !== 'undefined' &&
        navigator.clipboard &&
        typeof navigator.clipboard.writeText === 'function'
      ) {
        await navigator.clipboard.writeText(flow.user_code);
      }
      setCopied(true);
    } catch {
      setCopied(false);
      codeInputRef.current?.focus();
      codeInputRef.current?.select();
    }
  }

  async function submitPat(): Promise<void> {
    if (patBusy) return;
    const value = token.trim();
    if (value === '') {
      setPatError(GITHUB_PAT_REQUIRED);
      return;
    }
    setPatBusy(true);
    setPatError(null);
    try {
      await client.request('git.auth.setPat', { token: value });
      // Never retain the secret in component state or the DOM after connecting.
      setToken('');
      setAuthorizedLogin(auth.login ?? null);
      await refreshAuth();
    } catch (error) {
      setPatError(gitAuthErrorMessage(error, 'pat'));
    } finally {
      setPatBusy(false);
    }
  }

  async function signOut(): Promise<void> {
    if (signOutBusy) return;
    setSignOutBusy(true);
    setSignOutError(null);
    try {
      await client.request('git.auth.signOut', {});
      setConfirmingSignOut(false);
      setDeviceStatus('idle');
      setFlow(null);
      await refreshAuth();
    } catch (error) {
      setSignOutError(gitAuthErrorMessage(error, 'device'));
    } finally {
      setSignOutBusy(false);
    }
  }

  const footer = (
    <Button variant="secondary" onClick={onClose}>
      {GIT_CLOSE}
    </Button>
  );

  if (auth.connected) {
    return (
      <ModalDialog
        title={GITHUB_DIALOG_TITLE}
        eyebrow={GITHUB_DIALOG_EYEBROW}
        onClose={onClose}
        footer={footer}
      >
        <div className={styles.stack} data-testid="github-connected-panel">
          <p className={styles.summaryHeadline} data-testid="github-connected-line">
            Bağlı: {auth.login ?? authorizedLogin ?? 'GitHub hesabı'}
          </p>
          <p className={styles.small}>
            Yöntem: {auth.method === 'pat' ? GITHUB_METHOD_PAT : GITHUB_METHOD_DEVICE}
          </p>
          {confirmingSignOut ? (
            <div className={styles.riskBlock} role="group" aria-labelledby="github-signout-heading">
              <p id="github-signout-heading" className={styles.riskBlockTitle}>
                {GITHUB_SIGN_OUT_TITLE}
              </p>
              <p>{GITHUB_SIGN_OUT_BODY}</p>
              {signOutError ? <ErrorBox message={signOutError} /> : null}
              <div className={styles.consentActions}>
                <Button
                  variant="secondary"
                  onClick={() => setConfirmingSignOut(false)}
                  disabled={signOutBusy}
                >
                  {GIT_CANCEL}
                </Button>
                <Button variant="danger" onClick={() => void signOut()} disabled={signOutBusy}>
                  {GIT_SIGN_OUT}
                </Button>
              </div>
            </div>
          ) : (
            <div className={styles.consentActions}>
              <Button variant="secondary" onClick={() => setConfirmingSignOut(true)}>
                {GIT_SIGN_OUT}
              </Button>
            </div>
          )}
        </div>
      </ModalDialog>
    );
  }

  if (deviceStatus === 'authorized') {
    return (
      <ModalDialog
        title={GITHUB_DIALOG_TITLE}
        eyebrow={GITHUB_DIALOG_EYEBROW}
        onClose={onClose}
        footer={footer}
      >
        <p role="status" className={styles.noticeStatus}>
          Bağlı: {authorizedLogin ?? auth.login ?? 'GitHub hesabı'}
        </p>
      </ModalDialog>
    );
  }

  return (
    <ModalDialog
      title={GITHUB_DIALOG_TITLE}
      eyebrow={GITHUB_DIALOG_EYEBROW}
      onClose={onClose}
      footer={footer}
    >
      <div className={styles.stack}>
        <p>{GITHUB_DIALOG_INTRO}</p>

        <div className={styles.chipRow} role="group" aria-label="Bağlantı yöntemi">
          <button
            type="button"
            className={cx(styles.chip, method === 'device' && styles.chipActive)}
            aria-pressed={method === 'device'}
            onClick={() => setMethod('device')}
          >
            {GITHUB_METHOD_DEVICE}
          </button>
          <button
            type="button"
            className={cx(styles.chip, method === 'pat' && styles.chipActive)}
            aria-pressed={method === 'pat'}
            onClick={() => setMethod('pat')}
          >
            {GITHUB_METHOD_PAT}
          </button>
        </div>

        {method === 'device' ? (
          <div className={styles.stackSm} data-testid="github-device-panel">
            {deviceStatus === 'idle' ? (
              <div className={styles.consentActions}>
                <Button variant="primary" onClick={() => void startDeviceFlow()} disabled={starting}>
                  {starting ? GITHUB_DEVICE_STARTING : GITHUB_DEVICE_START}
                </Button>
              </div>
            ) : null}

            {deviceStatus === 'waiting' && flow ? (
              <div className={styles.stackSm}>
                <div className={comp.field}>
                  <label htmlFor="github-device-code" className={comp.fieldLabel}>
                    {GITHUB_DEVICE_CODE_LABEL}
                  </label>
                  <div className={styles.gitDeviceCodeRow}>
                    <input
                      id="github-device-code"
                      ref={codeInputRef}
                      type="text"
                      readOnly
                      className={cx(comp.input, styles.gitDeviceCodeInput)}
                      value={flow.user_code}
                      aria-describedby="github-device-code-hint"
                      data-testid="github-device-code"
                      onFocus={(event) => event.currentTarget.select()}
                      onClick={(event) => event.currentTarget.select()}
                    />
                    <Button variant="secondary" small onClick={() => void copyCode()}>
                      {copied ? 'Kopyalandı' : 'Kopyala'}
                    </Button>
                  </div>
                  <p id="github-device-code-hint" className={comp.fieldHint}>
                    {GITHUB_DEVICE_CODE_HINT}
                  </p>
                </div>
                <p>
                  <a
                    href={flow.verification_uri}
                    target="_blank"
                    rel="noreferrer"
                    className={styles.gitExternalLink}
                    data-testid="github-device-link"
                  >
                    {GITHUB_DEVICE_OPEN}
                  </a>{' '}
                  <code className={styles.inlineCode}>{flow.verification_uri}</code>
                </p>
                <p className={styles.small} data-testid="github-device-remaining">
                  {githubDeviceRemainingLabel(remaining)}
                </p>
                <p role="status" className={styles.noticeStatus} data-testid="github-device-status">
                  {slowDown ? GITHUB_DEVICE_SLOW : GITHUB_DEVICE_PENDING}
                </p>
                <div className={styles.consentActions}>
                  <Button variant="secondary" onClick={cancelDeviceFlow}>
                    {GITHUB_DEVICE_CANCEL}
                  </Button>
                </div>
              </div>
            ) : null}

            {deviceStatus === 'app_not_configured' ? (
              <div className={styles.stackSm} data-testid="github-app-not-configured">
                <p role="status">{GITHUB_DEVICE_APP_NOT_CONFIGURED}</p>
                <div className={styles.consentActions}>
                  <Button variant="primary" onClick={() => setMethod('pat')}>
                    {GITHUB_METHOD_PAT}
                  </Button>
                  <Button variant="secondary" onClick={() => void startDeviceFlow()} disabled={starting}>
                    {GITHUB_DEVICE_RETRY}
                  </Button>
                </div>
              </div>
            ) : null}

            {deviceStatus === 'expired' ? (
              <div className={styles.stackSm} data-testid="github-device-expired">
                <p role="status">{GITHUB_DEVICE_EXPIRED}</p>
                <div className={styles.consentActions}>
                  <Button variant="primary" onClick={() => void startDeviceFlow()} disabled={starting}>
                    {GITHUB_DEVICE_RETRY}
                  </Button>
                </div>
              </div>
            ) : null}

            {deviceStatus === 'denied' ? (
              <div className={styles.stackSm} data-testid="github-device-denied">
                <p role="status">{GITHUB_DEVICE_DENIED}</p>
                <div className={styles.consentActions}>
                  <Button variant="primary" onClick={() => void startDeviceFlow()} disabled={starting}>
                    {GITHUB_DEVICE_RETRY}
                  </Button>
                </div>
              </div>
            ) : null}

            {deviceStatus === 'error' ? (
              <div className={styles.stackSm} data-testid="github-device-error">
                <ErrorBox message={deviceError ?? GITHUB_DEVICE_ERROR} />
                <div className={styles.consentActions}>
                  <Button variant="secondary" onClick={() => void startDeviceFlow()} disabled={starting}>
                    {GITHUB_DEVICE_RETRY}
                  </Button>
                </div>
              </div>
            ) : null}
          </div>
        ) : (
          <form
            className={styles.stackSm}
            data-testid="github-pat-panel"
            noValidate
            onSubmit={(event) => {
              event.preventDefault();
              void submitPat();
            }}
          >
            <div className={comp.field}>
              <label htmlFor="github-pat" className={comp.fieldLabel}>
                {GITHUB_PAT_LABEL}
              </label>
              <input
                id="github-pat"
                type="password"
                autoComplete="off"
                spellCheck={false}
                className={comp.input}
                value={token}
                disabled={patBusy}
                aria-invalid={patError ? true : undefined}
                aria-describedby={patError ? 'github-pat-error github-pat-hint' : 'github-pat-hint'}
                onChange={(event) => {
                  setToken(event.target.value);
                  if (patError) setPatError(null);
                }}
              />
              <p id="github-pat-hint" className={comp.fieldHint}>
                {GITHUB_PAT_HINT}
              </p>
              {patError ? (
                <p id="github-pat-error" role="alert" className={styles.fieldError}>
                  {patError}
                </p>
              ) : null}
            </div>
            <p className={styles.small}>{GITHUB_PAT_PERMISSIONS}</p>
            <p className={styles.small}>{GITHUB_PAT_NEVER_SHOWN}</p>
            <div className={styles.consentActions}>
              <Button variant="primary" type="submit" disabled={patBusy}>
                {patBusy ? GITHUB_PAT_CONNECTING : GITHUB_PAT_CONNECT}
              </Button>
            </div>
          </form>
        )}
      </div>
    </ModalDialog>
  );
}
