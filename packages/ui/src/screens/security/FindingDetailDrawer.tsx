/**
 * E-18 — Bulgu ayrıntısı (read-only drawer for #02).
 * Fetches the BE `FindingDetail` (findings.get) and renders: Ne / Nerede
 * (masked snippet) / Neden / Kanıtlı? / Nasıl düzeltilir (deterministic
 * fix_guidance steps + safe example) / Karar geçmişi ("Henüz karar yok." until
 * #06). No decision buttons in this pass.
 */
import type { FindingDetail } from '../../ipc/contract';
import { errorMessage } from '../../ipc/adapters';
import { useFindingDetail } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  FINDING_STATUS_LABELS,
  ORIGIN_LABELS,
  formatDependencyAdvisory,
  formatDependencyExploit,
  formatFindingLocation,
  formatSuggestedVersion,
} from '../../domain/labels';
import { SeverityBadge, StatusBadge } from '../../components/Badges';
import { Drawer } from '../../components/Drawer';
import { ErrorBox } from '../../components/Feedback';
import styles from '../screens.module.css';

export function FindingDetailDrawer({
  findingId,
  onClose,
}: {
  findingId: string;
  onClose: () => void;
}) {
  const detail = useFindingDetail(findingId);
  const title = detail.data?.title ?? 'Bulgu ayrıntısı';

  return (
    <Drawer title={title} eyebrow="Bulgu ayrıntısı" onClose={onClose}>
      {detail.isPending ? (
        <p role="status">Bulgu yükleniyor…</p>
      ) : detail.isError ? (
        <ErrorBox
          message={errorMessage(detail.error)}
          actionLabel="Yeniden dene"
          onAction={() => void detail.refetch()}
        />
      ) : (
        <FindingDetailContent finding={detail.data} />
      )}
    </Drawer>
  );
}

function FindingDetailContent({ finding }: { finding: FindingDetail }) {
  const dep = finding.dependency;
  const exploit = dep ? formatDependencyExploit(dep) : null;

  return (
    <>
      <div className={styles.stackSm}>
        <div className={styles.detailBadges}>
          <SeverityBadge severity={finding.severity} />
          <StatusBadge status={finding.status} />
        </div>
        <p className={styles.detailOrigin}>
          {ORIGIN_LABELS[finding.origin]}
          {finding.cwe_id ? (
            <>
              {' • '}
              <code className={styles.inlineCode}>{finding.cwe_id}</code>
            </>
          ) : null}
          {finding.rule_id ? ` • Kural: ${finding.rule_id}` : ''}
          {finding.rule_pack_version ? ` (kural paketi ${finding.rule_pack_version})` : ''}
        </p>
      </div>

      <section className={styles.detailSection} aria-labelledby="detail-ne">
        <h3 id="detail-ne" className={styles.detailHeading}>
          Ne
        </h3>
        <p>{finding.description}</p>
        {finding.cwe_id && finding.cwe_title ? (
          <p className={styles.muted}>
            {finding.cwe_id}: {finding.cwe_title}
          </p>
        ) : null}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-nerede">
        <h3 id="detail-nerede" className={styles.detailHeading}>
          Nerede
        </h3>
        <p>
          <code className={styles.inlineCode}>{formatFindingLocation(finding.location, 'full')}</code>
        </p>
        {finding.snippet_masked ? (
          <>
            <pre className={styles.codeBlock} aria-label="Kod kesiti (maskeli)">
              <code>{finding.snippet_masked}</code>
            </pre>
            <p className={styles.muted}>Kod kesiti maskeli gösterilir; sır değerleri gizlenir.</p>
          </>
        ) : null}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-neden">
        <h3 id="detail-neden" className={styles.detailHeading}>
          Neden
        </h3>
        <p>{finding.why ?? 'Bu bulgu için ek açıklama yok.'}</p>
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-kanit">
        <h3 id="detail-kanit" className={styles.detailHeading}>
          Kanıtlı?
        </h3>
        {dep && exploit ? (
          <>
            <p>
              Pasif tarama bulgusudur; sömürü kanıtı (aktif test) yoktur. Bilinen açık:{' '}
              <code className={styles.inlineCode}>{formatDependencyAdvisory(dep)}</code>
            </p>
            <ul className={styles.numberList}>
              <li>{exploit.kev}</li>
              <li>{exploit.epss}</li>
              {dep.fixed_versions.length > 0 ? (
                <li>Düzeltilmiş sürümler: {dep.fixed_versions.join(', ')}</li>
              ) : null}
            </ul>
          </>
        ) : (
          <p>
            Pasif tarama bulgusudur; kural eşleşmesi dosya ve satırla gösterilir. Sömürü kanıtı
            (aktif test) yoktur.
          </p>
        )}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-cozum">
        <h3 id="detail-cozum" className={styles.detailHeading}>
          Nasıl düzeltilir
        </h3>
        {finding.fix_guidance ? (
          <>
            <p>{finding.fix_guidance.summary}</p>
            {dep ? <p>Önerilen sürüm: {formatSuggestedVersion(dep)}</p> : null}
            <ol className={styles.numberList}>
              {finding.fix_guidance.steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
            {finding.fix_guidance.safe_example ? (
              <>
                <p className={styles.detailSubLabel}>Güvenli örnek</p>
                <pre className={styles.codeBlock} aria-label="Güvenli örnek">
                  <code>{finding.fix_guidance.safe_example}</code>
                </pre>
              </>
            ) : null}
          </>
        ) : (
          <p>Bu bulgu için deterministik öneri yok.</p>
        )}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-gecmis">
        <h3 id="detail-gecmis" className={styles.detailHeading}>
          Karar geçmişi
        </h3>
        {finding.decision_history.length === 0 ? (
          <p className={styles.muted}>Henüz karar yok.</p>
        ) : (
          <ul className={styles.decisionList}>
            {finding.decision_history.map((decision) => (
              <li key={decision.id}>
                {formatDateTime(decision.decided_at)} • {decision.decided_by} •{' '}
                {FINDING_STATUS_LABELS[decision.status_after]}
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
