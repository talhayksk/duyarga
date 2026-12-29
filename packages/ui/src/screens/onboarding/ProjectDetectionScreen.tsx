/**
 * E-03 — Proje tanıma ve modül uygunluğu.
 * Shows the BE detection: project type(s), file counts, unsupported files,
 * detection notes and the A/B/C/D module cards derived from `modules`.
 * Detection is read-only. The primary action is [Panele git] for a supported
 * project and [Başka klasör seç] for an unsupported one (UX-07).
 */
import { useQuery } from '@tanstack/react-query';
import { Navigate, useNavigate } from 'react-router-dom';
import type { WorkspaceDetection } from '../../ipc/contract';
import { errorMessage, toDetectionView, type ShellData } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { UNSUPPORTED_PROJECT_MESSAGE } from '../../domain/modules';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { Callout, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import { OnboardingLayout } from './OnboardingLayout';
import styles from '../screens.module.css';

export function ProjectDetectionScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const pending = useAppStore((s) => s.pendingDetection);
  const setPendingDetection = useAppStore((s) => s.setPendingDetection);
  const activePath = shell.activeWorkspace?.path ?? null;

  const fallback = useQuery({
    queryKey: ['workspace-detect', activePath],
    queryFn: () => client.request('workspace.detect', { path: activePath ?? '' }),
    enabled: pending === null && activePath !== null,
    retry: false,
  });

  function goChooseFolder() {
    setPendingDetection(null);
    navigate('/onboarding/workspace');
  }

  function goDashboard() {
    setPendingDetection(null);
    navigate('/');
  }

  if (pending === null && activePath === null) {
    return <Navigate to="/onboarding/workspace" replace />;
  }

  if (pending === null && fallback.isPending) {
    return (
      <OnboardingLayout step={3}>
        <ScreenTitle>Proje tanıma ve modül uygunluğu</ScreenTitle>
        <section className={styles.card}>
          <p role="status" className={styles.lead}>
            Proje türü belirleniyor…
          </p>
          <p className={styles.muted}>
            Dosyalar ve proje bileşenleri okunuyor. Bu adım çevrimdışı çalışır.
          </p>
          <div className={styles.loadingBar} aria-hidden="true">
            <span className={styles.loadingBarFill} />
          </div>
        </section>
      </OnboardingLayout>
    );
  }

  if (pending === null && fallback.isError) {
    return (
      <OnboardingLayout step={3}>
        <ScreenTitle>Proje tanıma ve modül uygunluğu</ScreenTitle>
        <ErrorBox message={errorMessage(fallback.error)} />
        <div className={styles.consentActions}>
          <Button variant="primary" onClick={goChooseFolder}>
            Başka klasör seç
          </Button>
          <Button variant="secondary" onClick={goDashboard}>
            Panele git
          </Button>
        </div>
      </OnboardingLayout>
    );
  }

  const detection: WorkspaceDetection = pending ?? fallback.data!;
  const view = toDetectionView(detection);

  return (
    <OnboardingLayout step={3}>
      <ScreenTitle>Proje tanıma ve modül uygunluğu</ScreenTitle>

      {!view.supported ? (
        <Callout tone="warning" label="Desteklenmeyen proje">
          <p>{UNSUPPORTED_PROJECT_MESSAGE}</p>
        </Callout>
      ) : null}

      <section
        className={styles.card}
        aria-labelledby="detected-project-title"
        role="status"
      >
        <h2 id="detected-project-title" className={styles.cardTitle}>
          Algılanan proje: {view.projectTypeLabel}
        </h2>
        <p className={styles.muted}>
          Klasör: <code className={styles.inlineCode}>{view.path}</code>
        </p>
        {view.languageLines.length > 0 ? (
          <ul className={styles.languageList}>
            {view.languageLines.map((language) => (
              <li key={language.language}>
                <strong>{language.label}</strong>
                <span>{language.text}</span>
              </li>
            ))}
          </ul>
        ) : null}
        {view.unsupportedLines.length > 0 ? (
          <p>Desteklenmeyen: {view.unsupportedLines.join('; ')}</p>
        ) : null}
        {view.warnings.map((warning) => (
          <Callout key={warning} tone="warning">
            <p>{warning}</p>
          </Callout>
        ))}
      </section>

      <section className={styles.stack} aria-labelledby="module-cards-title">
        <h2 id="module-cards-title" className={styles.sectionTitle}>
          Modüller
        </h2>
        <ul className={styles.moduleList} aria-label="Modül uygunluğu">
          {view.modules.map((card) => (
            <li
              key={card.id}
              className={cx(styles.moduleCard, !card.available && styles.moduleCardDisabled)}
              data-available={card.available ? 'true' : 'false'}
            >
              <div className={styles.moduleHeader}>
                <span className={styles.moduleTag} aria-hidden="true">
                  {card.id}
                </span>
                <h3 className={styles.moduleName}>{card.name}</h3>
              </div>
              <p className={styles.moduleStatus}>{card.status}</p>
              {card.detail ? <p className={styles.moduleReason}>{card.detail}</p> : null}
              {card.reason ? <p className={styles.moduleReason}>{card.reason}</p> : null}
            </li>
          ))}
        </ul>
      </section>

      <div className={styles.consentActions}>
        {view.supported ? (
          <>
            <Button variant="primary" onClick={goDashboard}>
              Panele git
            </Button>
            <Button variant="secondary" onClick={goChooseFolder}>
              Başka klasör seç
            </Button>
          </>
        ) : (
          <>
            <Button variant="primary" onClick={goChooseFolder}>
              Başka klasör seç
            </Button>
            <Button variant="secondary" onClick={goDashboard}>
              Panele git
            </Button>
          </>
        )}
      </div>
    </OnboardingLayout>
  );
}
