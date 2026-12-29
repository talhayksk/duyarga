/**
 * E-02 — Çalışma klasörü seçimi.
 * States: empty, inspecting ("Klasör inceleniyor: <ad>…"), unreadable error,
 * "not a project root" warning (from BE `workspace.detect` kind:'unsupported' +
 * NOT_A_PROJECT_ROOT note, with [Yine de seç]), selected (path + detected
 * signals + [Devam et]).
 *
 * When an active workspace already exists (opened via "Değiştir") every state
 * offers [Vazgeç, panele dön] (UX-03): the screen is full-screen onboarding
 * without the shell, so this is the only way back. Result/alert states are
 * announced (role="status" / role="alert") and receive focus.
 *
 * Folder picking: inside Tauri the "Klasör seç" action opens the OS folder
 * dialog (plugin-dialog `open({ directory: true })`) and inspects the picked
 * path; in the browser preview/tests the labelled "Klasör yolu" input is used.
 */
import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import type { WorkspaceDetection } from '../../ipc/contract';
import { errorMessage, toDetectionView, type ShellData } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { NOT_A_PROJECT_ROOT_MESSAGE } from '../../domain/modules';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { OnboardingLayout } from './OnboardingLayout';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

function folderBasename(path: string): string {
  const normalized = path.trim().replace(/\\/g, '/').replace(/\/+$/, '');
  const idx = normalized.lastIndexOf('/');
  return idx >= 0 ? normalized.slice(idx + 1) : normalized;
}

type ScreenError = { message: string; path: string };
type NotRootState = { path: string };

export function WorkspaceSelectScreen({ shell }: { shell: ShellData }) {
  const { client, native } = useIpc();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const setPendingDetection = useAppStore((s) => s.setPendingDetection);

  const [pickerOpen, setPickerOpen] = useState(false);
  const [pathInput, setPathInput] = useState('');
  const [inspectingPath, setInspectingPath] = useState<string | null>(null);
  const [result, setResult] = useState<WorkspaceDetection | null>(null);
  const [notRoot, setNotRoot] = useState<NotRootState | null>(null);
  const [error, setError] = useState<ScreenError | null>(null);
  const [choosing, setChoosing] = useState(false);

  const resultHeadingRef = useRef<HTMLHeadingElement>(null);
  const alertRef = useRef<HTMLDivElement>(null);

  const hasActiveWorkspace = shell.activeWorkspace !== null;
  const view = result ? toDetectionView(result) : null;
  const outcome = inspectingPath === null ? (view ? 'result' : notRoot || error ? 'error' : null) : null;

  // Move focus to the outcome heading / alert so screen readers announce it.
  useEffect(() => {
    if (outcome === 'result') resultHeadingRef.current?.focus();
    else if (outcome === 'error') alertRef.current?.focus();
  }, [outcome, view, notRoot, error]);

  async function inspect(rawPath: string) {
    const path = rawPath.trim();
    if (!path) return;
    setPickerOpen(false);
    setResult(null);
    setNotRoot(null);
    setError(null);
    setInspectingPath(path);
    try {
      const detection = await client.request('workspace.detect', { path });
      const nextView = toDetectionView(detection);
      if (nextView.notAProjectRoot) setNotRoot({ path });
      else setResult(detection);
    } catch (e) {
      setError({ message: errorMessage(e), path });
    } finally {
      setInspectingPath(null);
    }
  }

  async function choose(path: string) {
    setChoosing(true);
    setError(null);
    setResult(null);
    setNotRoot(null);
    try {
      const chosen = await client.request('workspace.choose', { path });
      setPendingDetection(chosen.detection);
      await queryClient.refetchQueries({ queryKey: ['shell'] });
      navigate('/onboarding/detect');
    } catch (e) {
      setError({ message: errorMessage(e), path });
    } finally {
      setChoosing(false);
    }
  }

  function openPicker() {
    setError(null);
    setResult(null);
    setNotRoot(null);
    setPickerOpen(true);
  }

  async function handleSelectFolder() {
    if (native.available) {
      try {
        const picked = await native.openDirectory();
        if (picked) {
          setPathInput(picked);
          void inspect(picked);
        }
        return;
      } catch {
        // Native dialog failed: fall back to the labelled path input.
      }
    }
    openPicker();
  }

  function cancelToDashboard() {
    navigate('/');
  }

  const cancelAction = hasActiveWorkspace ? (
    <Button variant="secondary" onClick={cancelToDashboard} disabled={choosing}>
      Vazgeç, panele dön
    </Button>
  ) : null;

  return (
    <OnboardingLayout step={2}>
      <ScreenTitle>Çalışma klasörü seçimi</ScreenTitle>

      {inspectingPath !== null ? (
        <section className={styles.card} aria-live="polite">
          <p role="status" className={styles.lead}>
            Klasör inceleniyor: {folderBasename(inspectingPath)}…
          </p>
          <p className={styles.muted}>
            Klasör okunabilirliği ve proje kökü denetleniyor. Bu adım çevrimdışı çalışır.
          </p>
          {hasActiveWorkspace ? <div className={styles.consentActions}>{cancelAction}</div> : null}
        </section>
      ) : view ? (
        <section
          className={styles.card}
          aria-labelledby="selected-folder-title"
          role="status"
        >
          <h2
            id="selected-folder-title"
            className={styles.cardTitle}
            tabIndex={-1}
            ref={resultHeadingRef}
          >
            Seçilen klasör
          </h2>
          <p>
            <code className={styles.inlineCode}>{view.path}</code>
          </p>
          <p>
            {view.signals.length > 0
              ? view.signals.join(', ')
              : 'Klasörde listelenecek proje dosyası bulunamadı.'}
          </p>
          <p className={styles.muted}>Algılanan proje: {view.projectTypeLabel}</p>
          <div className={styles.consentActions}>
            <Button variant="primary" onClick={() => void choose(view.path)} disabled={choosing}>
              Devam et
            </Button>
            <Button variant="secondary" onClick={() => void handleSelectFolder()} disabled={choosing}>
              Başka klasör seç
            </Button>
            {cancelAction}
          </div>
        </section>
      ) : notRoot ? (
        <ErrorBox
          focusRef={alertRef}
          message={NOT_A_PROJECT_ROOT_MESSAGE}
          actionLabel="Başka klasör seç"
          onAction={() => void handleSelectFolder()}
        >
          <div className={styles.consentActions}>
            <Button
              variant="secondary"
              onClick={() => void choose(notRoot.path)}
              disabled={choosing}
            >
              Yine de seç
            </Button>
            {cancelAction}
          </div>
        </ErrorBox>
      ) : error ? (
        <ErrorBox
          focusRef={alertRef}
          message={error.message}
          actionLabel="Başka klasör seç"
          onAction={() => void handleSelectFolder()}
        >
          {hasActiveWorkspace ? <div className={styles.consentActions}>{cancelAction}</div> : null}
        </ErrorBox>
      ) : pickerOpen ? (
        <form
          className={styles.card}
          onSubmit={(event) => {
            event.preventDefault();
            void inspect(pathInput);
          }}
          noValidate
        >
          <h2 className={styles.cardTitle}>Klasör seç</h2>
          <div className={comp.field}>
            <label htmlFor="workspace-path" className={comp.fieldLabel}>
              Klasör yolu
            </label>
            <input
              id="workspace-path"
              className={comp.input}
              type="text"
              value={pathInput}
              onChange={(event) => setPathInput(event.target.value)}
              aria-describedby="workspace-path-hint"
              placeholder="C:\Projeler\SiparisYonetimi"
              autoComplete="off"
              spellCheck={false}
            />
            <p id="workspace-path-hint" className={comp.fieldHint}>
              Örnek: C:\Projeler\SiparisYonetimi
            </p>
          </div>
          <div className={styles.consentActions}>
            <Button type="submit" variant="primary" disabled={pathInput.trim().length === 0}>
              Klasör seç
            </Button>
            {cancelAction}
          </div>
        </form>
      ) : (
        <EmptyState
          actions={
            <>
              <Button variant="primary" onClick={() => void handleSelectFolder()}>
                Klasör seç
              </Button>
              {cancelAction}
            </>
          }
        >
          <p className={styles.lead}>
            Henüz çalışma klasörü seçilmedi. Üzerinde çalışacağınız .NET veya Angular projesinin
            klasörünü seçin.
          </p>
        </EmptyState>
      )}
    </OnboardingLayout>
  );
}
