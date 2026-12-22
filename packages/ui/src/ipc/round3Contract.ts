/**
 * UI-side aliases for round 3 (#06 / #07 / #08). The wire types themselves are
 * the generated ts-rs output in `src/generated/*.ts` (BE-owned, re-exported by
 * `src/ipc/contract.ts`); only narrow string-literal aliases used by the view
 * models live here (the generated DTOs keep these fields as plain strings).
 */
export type RescanOutcome = 'verified' | 'still_open' | 'unverified';
export type FixState = 'proposed' | 'rejected' | 'invalidated' | 'applied' | 'failed' | 'reverted';
export type DiffLineKind = 'context' | 'add' | 'del';
