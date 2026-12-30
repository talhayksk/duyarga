/**
 * E-48 - browser extension panel (Chrome, Edge, Firefox; UX F8 / G12 / K9).
 *
 * Always shows the three browsers with their `DExtensionStatus`:
 * `not_installed | installed_disabled | enabled`, version and connection
 * timestamps. Supported browsers are Chrome, Edge and Firefox; Safari is not
 * supported in v1.0 (next release).
 *
 * - `not_installed`: guided installation steps (no install command in the
 *   contract; the browser asks for its own permission on the last step).
 * - `installed_disabled`: `[Etkinleştir]` opens the activation confirmation,
 *   records the `extension_activation` consent (`consent_id`) and calls
 *   `d.extension.setEnabled({browser, enabled:true, consent_id})`.
 * - `enabled`: `[Devre dışı bırak]` disables in one action (no consent).
 * - While D is disabled the controls are off and the panel explains why.
 *
 * Only field types and file name/MIME metadata are ever added; page content
 * and field values are never recorded. `evt.d.extension_status` refreshes the
 * panel; `D_NOT_ACTIVATED` / `D_EXTENSION_NOT_AVAILABLE` map to Turkish copy.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import type { DBrowser, DExtensionStatus, Transport } from '../../ipc/contract';
import { PRIVACY_SUBJECT_LABEL } from '../../ipc/adapters';
import { createDApi, dErrorMessage, onDExtensionStatus } from './dApi';
import {
  D_BROWSER_LABELS,
  D_BROWSER_ORDER,
  D_EXT_ACTIVATION_BODY,
  D_EXT_ACTIVATION_BUSY,
  D_EXT_ACTIVATION_CANCEL,
  D_EXT_ACTIVATION_ENABLE,
  D_EXT_ACTIVATION_ERROR_TITLE,
  D_EXT_ACTIVATION_EYEBROW,
  D_EXT_ACTIVATION_TEXT_ID,
  D_EXT_ACTIVATION_TEXT_SHA256,
  D_EXT_ACTIVATION_TEXT_VERSION,
  D_EXT_ACTIVATION_TITLE,
  D_EXT_CHECKING,
  D_EXT_DESC,
  D_EXT_DISABLED_BY_D,
  D_EXT_DISABLED_MESSAGE,
  D_EXT_DISABLE,
  D_EXT_DISABLE_WHY,
  D_EXT_ENABLE,
  D_EXT_HEADING,
  D_EXT_INSTALL,
  D_EXT_INSTALL_GUIDE_COMMON,
  D_EXT_INSTALL_GUIDE_TITLE,
  D_EXT_INSTALL_NOTE,
  D_EXT_INTRO,
  D_EXT_LOAD_ERROR_TITLE,
  D_EXT_META,
  D_EXT_NOTE_TYPES,
  D_EXT_RECHECK,
  D_EXT_SAFARI,
  D_EXT_STATE_LABELS,
  D_EXT_SUPPORTED,
  D_EXT_TOGGLE_ERROR_TITLE,
  D_RETRY,
  dExtensionInstallSteps,
} from './dCopy';
import { Button } from '../../components/Button';
import { Callout, ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { formatDateTime } from '../../domain/format';
import styles from './d.module.css';

export interface DExtensionPanelProps {
  transport: Transport;
  /** D monitoring enabled (status.state === 'enabled'). */
  dEnabled: boolean;
}

function normalizeItems(items: DExtensionStatus[]): DExtensionStatus[] {
  return D_BROWSER_ORDER.map((browser) => {
    const found = items.find((item) => item.browser === browser);
    return found ?? { browser, state: 'not_installed' };
  });
}

export function DExtensionPanel({ transport, dEnabled }: DExtensionPanelProps) {
  const api = useMemo(() => createDApi(transport), [transport]);
  const [items, setItems] = useState<DExtensionStatus[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busyBrowser, setBusyBrowser] = useState<DBrowser | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [guideBrowser, setGuideBrowser] = useState<DBrowser | null>(null);
  const [dialogBrowser, setDialogBrowser] = useState<DBrowser | null>(null);
  const [dialogBusy, setDialogBusy] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);

  const refresh = useCallback(
    async (showSpinner: boolean) => {
      if (showSpinner) setLoading(true);
      try {
        const result = await api.extension.status();
        setItems(normalizeItems(result.items));
        setLoadError(null);
      } catch (caught) {
        setLoadError(dErrorMessage(caught));
      } finally {
        if (showSpinner) setLoading(false);
      }
    },
    [api],
  );

  useEffect(() => {
    void refresh(true);
  }, [refresh]);

  // Live extension state changes: update the row immediately and refetch the
  // full status (version/timestamps) from the core.
  useEffect(
    () =>
      onDExtensionStatus(transport, (event) => {
        setItems((prev) =>
          prev
            ? prev.map((item) =>
                item.browser === event.browser ? { ...item, state: event.state } : item,
              )
            : prev,
        );
        void refresh(false);
      }),
    [transport, refresh],
  );

  function updateItem(updated: DExtensionStatus) {
    setItems((prev) => {
      const base = prev ?? normalizeItems([]);
      return base.map((item) => (item.browser === updated.browser ? updated : item));
    });
  }

  async function handleDisable(browser: DBrowser) {
    if (busyBrowser !== null) return;
    setBusyBrowser(browser);
    setActionError(null);
    setNotice(null);
    try {
      const updated = await api.extension.setEnabled({ browser, enabled: false });
      updateItem(updated);
      setNotice(D_EXT_DISABLED_MESSAGE);
    } catch (caught) {
      setActionError(dErrorMessage(caught));
    } finally {
      setBusyBrowser(null);
    }
  }

  async function handleEnableConfirm() {
    if (dialogBrowser === null || dialogBusy) return;
    const browser = dialogBrowser;
    setDialogBusy(true);
    setDialogError(null);
    setActionError(null);
    setNotice(null);
    try {
      const consent = await api.consents.grant({
        kind: 'extension_activation',
        text_id: D_EXT_ACTIVATION_TEXT_ID,
        text_version: D_EXT_ACTIVATION_TEXT_VERSION,
        text_sha256: D_EXT_ACTIVATION_TEXT_SHA256,
        subject_label: PRIVACY_SUBJECT_LABEL,
      });
      const updated = await api.extension.setEnabled({
        browser,
        enabled: true,
        consent_id: consent.id,
      });
      updateItem(updated);
      setDialogBrowser(null);
    } catch (caught) {
      setDialogError(dErrorMessage(caught));
    } finally {
      setDialogBusy(false);
    }
  }

  const disableWhyId = 'd-extension-disabled-why';

  return (
    <section className={styles.dPanel} aria-labelledby="d-extension-heading">
      <h2 id="d-extension-heading" className={styles.dHeading}>
        {D_EXT_HEADING}
      </h2>
      <p>{D_EXT_INTRO}</p>
      <p className={styles.dHint}>
        {D_EXT_SUPPORTED} {D_EXT_SAFARI}
      </p>

      {!dEnabled ? (
        <div id={disableWhyId}>
          <Callout tone="warning" label={D_EXT_DISABLE_WHY}>
            <p>{D_EXT_DISABLED_BY_D}</p>
          </Callout>
        </div>
      ) : null}

      {notice ? (
        <p role="status" className={styles.dNotice}>
          {notice}
        </p>
      ) : null}
      {actionError ? <ErrorBox title={D_EXT_TOGGLE_ERROR_TITLE} message={actionError} /> : null}

      {loading && items === null ? (
        <p role="status" className={styles.dStatusLine}>
          {D_EXT_CHECKING}
        </p>
      ) : null}

      {loadError ? (
        <ErrorBox
          title={D_EXT_LOAD_ERROR_TITLE}
          message={loadError}
          actionLabel={D_RETRY}
          onAction={() => void refresh(true)}
        />
      ) : null}

      {items ? (
        <ul className={styles.dExtensionList}>
          {items.map((item) => {
            const browser = item.browser;
            const state = item.state;
            const label = D_BROWSER_LABELS[browser];
            const guideOpen = guideBrowser === browser;
            return (
              <li
                key={browser}
                className={styles.dExtensionCard}
                data-browser={browser}
                data-state={state}
              >
                <div className={styles.dExtensionHeader}>
                  <h3 className={styles.dSubHeading}>{label}</h3>
                  <span className={styles.dStateBadge} data-state={state}>
                    {D_EXT_STATE_LABELS[state]}
                  </span>
                </div>
                <p>{D_EXT_DESC[state]}</p>

                {item.extension_version ||
                item.connected_at ||
                item.last_seen_at ||
                item.disabled_at ? (
                  <dl className={styles.dMetaList}>
                    {item.extension_version ? (
                      <div className={styles.dMetaRow}>
                        <dt>{D_EXT_META.version}</dt>
                        <dd>{item.extension_version}</dd>
                      </div>
                    ) : null}
                    {item.connected_at ? (
                      <div className={styles.dMetaRow}>
                        <dt>{D_EXT_META.connectedAt}</dt>
                        <dd>{formatDateTime(item.connected_at)}</dd>
                      </div>
                    ) : null}
                    {item.last_seen_at ? (
                      <div className={styles.dMetaRow}>
                        <dt>{D_EXT_META.lastSeenAt}</dt>
                        <dd>{formatDateTime(item.last_seen_at)}</dd>
                      </div>
                    ) : null}
                    {item.disabled_at ? (
                      <div className={styles.dMetaRow}>
                        <dt>{D_EXT_META.disabledAt}</dt>
                        <dd>{formatDateTime(item.disabled_at)}</dd>
                      </div>
                    ) : null}
                  </dl>
                ) : null}

                <div className={styles.dBtnRow}>
                  {state === 'not_installed' ? (
                    <Button
                      variant="secondary"
                      aria-expanded={guideOpen}
                      aria-controls={`d-ext-guide-${browser}`}
                      onClick={() => setGuideBrowser(guideOpen ? null : browser)}
                    >
                      {D_EXT_INSTALL}
                    </Button>
                  ) : null}
                  {state === 'installed_disabled' ? (
                    <Button
                      variant="primary"
                      disabled={!dEnabled || busyBrowser !== null}
                      aria-describedby={!dEnabled ? disableWhyId : undefined}
                      onClick={() => {
                        setDialogError(null);
                        setDialogBrowser(browser);
                      }}
                    >
                      {D_EXT_ENABLE}
                    </Button>
                  ) : null}
                  {state === 'enabled' ? (
                    <Button
                      variant="secondary"
                      disabled={!dEnabled || busyBrowser !== null}
                      aria-describedby={!dEnabled ? disableWhyId : undefined}
                      onClick={() => void handleDisable(browser)}
                    >
                      {D_EXT_DISABLE}
                    </Button>
                  ) : null}
                </div>

                {state === 'not_installed' ? (
                  <section
                    id={`d-ext-guide-${browser}`}
                    hidden={!guideOpen}
                    aria-labelledby={`d-ext-guide-title-${browser}`}
                    className={styles.dGuideCard}
                  >
                    <h4 id={`d-ext-guide-title-${browser}`} className={styles.dSubHeading}>
                      {D_EXT_INSTALL_GUIDE_TITLE} - {label}
                    </h4>
                    <ol className={styles.dNumberedList}>
                      {dExtensionInstallSteps(browser).map((step) => (
                        <li key={step}>{step}</li>
                      ))}
                    </ol>
                    <p className={styles.dHint}>{D_EXT_INSTALL_GUIDE_COMMON}</p>
                    <p className={styles.dHint}>{D_EXT_INSTALL_NOTE}</p>
                  </section>
                ) : null}
              </li>
            );
          })}
        </ul>
      ) : null}

      <div className={styles.dBtnRow}>
        <Button
          variant="secondary"
          onClick={() => void refresh(true)}
          disabled={loading}
        >
          {D_EXT_RECHECK}
        </Button>
      </div>

      <p className={styles.dHint}>{D_EXT_NOTE_TYPES}</p>

      {dialogBrowser !== null ? (
        <ModalDialog
          title={D_EXT_ACTIVATION_TITLE}
          eyebrow={D_EXT_ACTIVATION_EYEBROW}
          onClose={() => {
            if (!dialogBusy) setDialogBrowser(null);
          }}
          dismissable={!dialogBusy}
          footer={
            <>
              <Button
                variant="secondary"
                onClick={() => setDialogBrowser(null)}
                disabled={dialogBusy}
              >
                {D_EXT_ACTIVATION_CANCEL}
              </Button>
              <Button
                variant="primary"
                onClick={() => void handleEnableConfirm()}
                disabled={dialogBusy}
              >
                {dialogBusy ? D_EXT_ACTIVATION_BUSY : D_EXT_ACTIVATION_ENABLE}
              </Button>
            </>
          }
        >
          <div className={styles.dStackSm}>
            <p>
              {D_BROWSER_LABELS[dialogBrowser]} - {D_EXT_ACTIVATION_BODY}
            </p>
            {dialogError ? (
              <ErrorBox title={D_EXT_ACTIVATION_ERROR_TITLE} message={dialogError} />
            ) : null}
          </div>
        </ModalDialog>
      ) : null}
    </section>
  );
}
