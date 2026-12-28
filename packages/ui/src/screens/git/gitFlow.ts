/**
 * Small shared helpers for the Git/CI approval flows (#21/#22/#23).
 */
import type { QueryClient } from '@tanstack/react-query';
import type { IpcClient } from '../../ipc/client';
import type { GitRemote } from '../../ipc/contract';
import {
  errorCode,
  gitErrorMessage,
  gitFailureOutput,
  toGitDecisionView,
  type GitPrView,
} from '../../ipc/adapters';

/** Invalidates every query touched by a git action or an auto-plan step. */
export async function invalidateGitQueries(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['git-status'] }),
    queryClient.invalidateQueries({ queryKey: ['git-auth'] }),
    queryClient.invalidateQueries({ queryKey: ['git-prs'] }),
    queryClient.invalidateQueries({ queryKey: ['auto-plan'] }),
    queryClient.invalidateQueries({ queryKey: ['report-preview'] }),
  ]);
}

/**
 * Error copy for a failed commit/push decision. BE attaches the bounded git
 * output to the failed approval (`approval.result.output_summary`) rather than
 * to the error envelope, so the summary is read back from `approvals.get` when
 * the error details do not carry it.
 */
export async function gitFailureMessageWithOutput(
  client: IpcClient,
  approvalId: string | null,
  error: unknown,
): Promise<string> {
  const code = errorCode(error);
  if ((code === 'GIT_COMMIT_FAILED' || code === 'GIT_PUSH_FAILED') && approvalId) {
    if (gitFailureOutput(error) === null) {
      try {
        const approval = await client.request('approvals.get', { approval_id: approvalId });
        const view = toGitDecisionView({ approval });
        if (view?.outputSummary) {
          return code === 'GIT_COMMIT_FAILED'
            ? `Commit oluşturulamadı: ${view.outputSummary}`
            : `Push tamamlanamadı: ${view.outputSummary}`;
        }
      } catch {
        /* fall through to the mapped error copy */
      }
    }
  }
  return gitErrorMessage(error);
}

/** Cancels a prepared (still pending) approval; a settled approval is ignored. */
export async function cancelPreparedApproval(
  client: IpcClient,
  approvalId: string | null,
): Promise<void> {
  if (approvalId === null || approvalId === '') return;
  try {
    await client.request('approvals.cancel', { approval_id: approvalId });
  } catch {
    /* the approval was already decided or invalidated: closing the dialog is enough */
  }
}

/** Client-side GitHub owner/repo guess used when the PR record lacks a remote. */
export function gitRemoteForHead(remote: GitRemote): string {
  if (remote.kind === 'github' && remote.owner && remote.repo) {
    return `${remote.owner}/${remote.repo}`;
  }
  return '';
}

/** Finds the existing open PR of a head branch from `git.prs.list` (GITHUB_PR_EXISTS fallback). */
export async function findOpenPrForBranch(
  client: IpcClient,
  workspaceId: string,
  head: string,
): Promise<GitPrView | null> {
  try {
    const result = await client.request('git.prs.list', { workspace_id: workspaceId });
    const list = Array.isArray(result?.prs) ? result.prs : [];
    for (const raw of list) {
      const pr = raw as {
        id?: unknown;
        number?: unknown;
        url?: unknown;
        head_branch?: unknown;
        state?: unknown;
      };
      if (
        typeof pr.head_branch === 'string' &&
        pr.head_branch === head &&
        pr.state === 'open' &&
        typeof pr.id === 'string' &&
        typeof pr.number === 'number' &&
        typeof pr.url === 'string'
      ) {
        return {
          id: pr.id,
          workspaceId,
          sessionId: '',
          number: pr.number,
          url: pr.url,
          title: '',
          headBranch: pr.head_branch,
          baseBranch: '',
          state: 'open',
          ciStatus: 'unknown',
          ciCheckedAt: null,
          ciSummary: null,
          ciError: null,
          ciFailedStepName: null,
          ciFailedStepUrl: null,
          ciFailedStepSummary: null,
        };
      }
    }
  } catch {
    /* fall through: the dialog shows the plain PR-exists message */
  }
  return null;
}
