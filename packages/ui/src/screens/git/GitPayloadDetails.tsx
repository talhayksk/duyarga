/**
 * Shared approval-payload details for git approvals: E-36 commit, E-37 push,
 * E-38 PR and the E-40 auto-plan step approval dialog. Renders exactly what is
 * inside the hashed approval payload plus the fixed "Yapılmayacaklar" line.
 */
import type { ReactNode } from 'react';
import type { GitApprovalPayloadView } from '../../ipc/adapters';
import {
  GIT_PR_EVIDENCE_NOTE,
  GIT_STATEMENTS_LINE,
  gitChangeCounts,
  gitDiffSummaryLine,
  gitFileStatusLabel,
  gitPrEvidenceSummary,
  gitRemoteSelector,
  gitShortSha,
} from '../../domain/git';
import styles from '../screens.module.css';

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.gitParamRow}>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

export function GitStatements({ statements }: { statements: readonly string[] }) {
  const extra = statements.filter((line) => line.trim() !== '' && line !== GIT_STATEMENTS_LINE);
  return (
    <div className={styles.stackSm}>
      {extra.length > 0 ? (
        <ul className={styles.pkgApprovalList} data-testid="git-payload-statements">
          {extra.map((line) => (
            <li key={line} className={styles.small}>
              {line}
            </li>
          ))}
        </ul>
      ) : null}
      <p className={styles.small} data-testid="git-statements-line">
        {GIT_STATEMENTS_LINE}
      </p>
    </div>
  );
}

export function GitPayloadDetails({ payload }: { payload: GitApprovalPayloadView }) {
  if (payload.kind === 'git_branch_create') {
    const branch = payload.branch;
    return (
      <div className={styles.stackSm} data-testid="git-payload-branch">
        <dl className={styles.gitParamList}>
          <Row label="Yeni dal">
            <code className={styles.inlineCode}>{branch.name}</code>
          </Row>
          <Row label="Kaynak dal">
            <code className={styles.inlineCode}>{branch.fromBranch}</code>
          </Row>
          <Row label="Uzak depo">{gitRemoteSelector(branch.remote)}</Row>
        </dl>
        <GitStatements statements={branch.statements} />
      </div>
    );
  }
  if (payload.kind === 'git_commit') {
    const commit = payload.commit;
    const diffLine = gitDiffSummaryLine(
      commit.diffSummary
        ? {
            files_changed: commit.diffSummary.filesChanged,
            added: commit.diffSummary.added,
            removed: commit.diffSummary.removed,
          }
        : null,
    );
    const changeByPath = new Map(commit.changes.map((change) => [change.path, change]));
    return (
      <div className={styles.stackSm} data-testid="git-payload-commit">
        <dl className={styles.gitParamList}>
          <Row label={`Dosyalar (${commit.files.length})`}>
            <ul className={styles.gitFileList} aria-label="Commit dosyaları">
              {commit.files.map((path) => {
                const change = changeByPath.get(path);
                const counts = change ? gitChangeCounts(change) : null;
                return (
                  <li key={path} className={styles.gitFileRow}>
                    <code className={styles.inlineCode}>{path}</code>
                    {change ? (
                      <span className={styles.small}>{gitFileStatusLabel(change.status)}</span>
                    ) : null}
                    {counts ? <span className={styles.small}>{counts}</span> : null}
                  </li>
                );
              })}
            </ul>
          </Row>
          <Row label="Dal">
            <code className={styles.inlineCode}>{commit.branch}</code>
          </Row>
          <Row label="Mesaj">
            <span className={styles.gitMessage}>{commit.message}</span>
          </Row>
          <Row label="Uzak depo">{gitRemoteSelector(commit.remote)}</Row>
          {diffLine ? <Row label="Diff özeti">{diffLine}</Row> : null}
        </dl>
        <GitStatements statements={commit.statements} />
      </div>
    );
  }
  if (payload.kind === 'git_push') {
    const push = payload.push;
    return (
      <div className={styles.stackSm} data-testid="git-payload-push">
        <dl className={styles.gitParamList}>
          <Row label="Dal">
            <code className={styles.inlineCode}>{push.branch}</code>
          </Row>
          <Row label="Uzak depo">{gitRemoteSelector(push.remote)}</Row>
          <Row label="Gönderilecek commit">
            <code className={styles.inlineCode}>{gitShortSha(push.commitSha)}</code>
            {push.commitSubject ? <span className={styles.gitMessage}> — {push.commitSubject}</span> : null}
          </Row>
        </dl>
        <p className={styles.small}>Geri alınamaz: push uzak depoya yazar; uzak depo ve yerel dal yalnız onayla değişir.</p>
        <GitStatements statements={push.statements} />
      </div>
    );
  }
  const pr = payload.pr;
  return (
    <div className={styles.stackSm} data-testid="git-payload-pr">
      <dl className={styles.gitParamList}>
        <Row label="Başlık">{pr.title}</Row>
        {pr.body.trim() !== '' ? (
          <Row label="Açıklama">
            <span className={styles.gitMessage}>{pr.body}</span>
          </Row>
        ) : null}
        <Row label="Kaynak dal → hedef dal">
          <code className={styles.inlineCode}>{pr.head}</code> → <code className={styles.inlineCode}>{pr.base}</code>
        </Row>
        <Row label="Uzak depo">{gitRemoteSelector(pr.remote)}</Row>
        <Row label={`Dosyalar (${pr.files.length})`}>
          <ul className={styles.gitFileList} aria-label="PR dosyaları">
            {pr.files.map((path) => (
              <li key={path} className={styles.gitFileRow}>
                <code className={styles.inlineCode}>{path}</code>
              </li>
            ))}
          </ul>
        </Row>
        <Row label="Commit">
          <code className={styles.inlineCode}>{gitShortSha(pr.commitSha)}</code>
        </Row>
        <Row label="Kanıt raporu">
          {pr.includeEvidence ? (
            <>
              {gitPrEvidenceSummary(pr.evidenceSummary)} {GIT_PR_EVIDENCE_NOTE}
            </>
          ) : (
            'Eklenmeyecek.'
          )}
        </Row>
      </dl>
      <GitStatements statements={pr.statements} />
    </div>
  );
}
