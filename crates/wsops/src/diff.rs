//! Deterministic line-based unified diff (no external diff crate).
//!
//! Common prefix/suffix lines are trimmed first; the remaining middle is
//! diffed with an LCS table when small enough, otherwise represented as a
//! full replacement of the middle. Hunks carry three context lines.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDiff {
    /// Unified diff text (`--- a/<path>`, `+++ b/<path>`, `@@ … @@` hunks) or empty.
    pub unified: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

const LCS_CELL_LIMIT: usize = 400_000;
const CONTEXT_LINES: usize = 3;

fn split_lines(s: &str) -> Vec<&str> {
    s.lines().collect()
}

fn lcs_pairs(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let n = a.len();
    let m = b.len();
    if n == 0 || m == 0 {
        return Some(Vec::new());
    }
    if n.saturating_mul(m) > LCS_CELL_LIMIT {
        return None;
    }
    let cols = m + 1;
    let mut dp = vec![0u32; (n + 1) * cols];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * cols + j] = if a[i] == b[j] {
                dp[(i + 1) * cols + j + 1] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(pairs)
}

fn compute_ops(before: &[&str], after: &[&str]) -> Vec<Op> {
    let mut prefix = 0;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len() - prefix
        && suffix < after.len() - prefix
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut ops: Vec<Op> = Vec::new();
    for i in 0..prefix {
        ops.push(Op::Equal(i, i));
    }
    let a_mid: Vec<&str> = before[prefix..before.len() - suffix].to_vec();
    let b_mid: Vec<&str> = after[prefix..after.len() - suffix].to_vec();
    match lcs_pairs(&a_mid, &b_mid) {
        Some(pairs) => {
            let mut ai = 0;
            let mut bi = 0;
            for (pa, pb) in pairs {
                while ai < pa {
                    ops.push(Op::Delete(prefix + ai));
                    ai += 1;
                }
                while bi < pb {
                    ops.push(Op::Insert(prefix + bi));
                    bi += 1;
                }
                ops.push(Op::Equal(prefix + ai, prefix + bi));
                ai += 1;
                bi += 1;
            }
            while ai < a_mid.len() {
                ops.push(Op::Delete(prefix + ai));
                ai += 1;
            }
            while bi < b_mid.len() {
                ops.push(Op::Insert(prefix + bi));
                bi += 1;
            }
        }
        None => {
            for (ai, _) in a_mid.iter().enumerate() {
                ops.push(Op::Delete(prefix + ai));
            }
            for (bi, _) in b_mid.iter().enumerate() {
                ops.push(Op::Insert(prefix + bi));
            }
        }
    }
    let old_tail = before.len() - suffix;
    let new_tail = after.len() - suffix;
    for k in 0..suffix {
        ops.push(Op::Equal(old_tail + k, new_tail + k));
    }
    ops
}

/// Removed and added lines between two texts (used by the guard and counts).
pub fn changed_lines(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let a = split_lines(before);
    let b = split_lines(after);
    let ops = compute_ops(&a, &b);
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for op in ops {
        match op {
            Op::Delete(i) => removed.push(a[i].to_string()),
            Op::Insert(j) => added.push(b[j].to_string()),
            Op::Equal(_, _) => {}
        }
    }
    (removed, added)
}

/// Unified diff between two texts. Deterministic for the same inputs.
pub fn unified_diff(path: &str, before: &str, after: &str) -> LineDiff {
    let a = split_lines(before);
    let b = split_lines(after);
    let ops = compute_ops(&a, &b);
    let added = ops.iter().filter(|o| matches!(o, Op::Insert(_))).count() as u32;
    let removed = ops.iter().filter(|o| matches!(o, Op::Delete(_))).count() as u32;
    if added == 0 && removed == 0 {
        return LineDiff {
            unified: String::new(),
            added: 0,
            removed: 0,
        };
    }

    // Ranges [start, end] (op indices) covering each change plus context.
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if matches!(op, Op::Delete(_) | Op::Insert(_)) {
            let start = i.saturating_sub(CONTEXT_LINES);
            let end = (i + CONTEXT_LINES).min(ops.len() - 1);
            match ranges.last_mut() {
                Some(last) if start <= last.1 + 1 => {
                    if end > last.1 {
                        last.1 = end;
                    }
                }
                _ => ranges.push((start, end)),
            }
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "--- a/{path}");
    let _ = writeln!(out, "+++ b/{path}");
    let mut old_line = 1usize;
    let mut new_line = 1usize;
    let mut cursor = 0usize;
    for (start, end) in ranges {
        // Advance counters and skip ops before the hunk.
        while cursor < start {
            match ops[cursor] {
                Op::Equal(_, _) => {
                    old_line += 1;
                    new_line += 1;
                }
                Op::Delete(_) => old_line += 1,
                Op::Insert(_) => new_line += 1,
            }
            cursor += 1;
        }
        let old_start = old_line;
        let new_start = new_line;
        let mut body = String::new();
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        while cursor <= end {
            match ops[cursor] {
                Op::Equal(i, _) => {
                    let _ = writeln!(body, " {}", a[i]);
                    old_count += 1;
                    new_count += 1;
                    old_line += 1;
                    new_line += 1;
                }
                Op::Delete(i) => {
                    let _ = writeln!(body, "-{}", a[i]);
                    old_count += 1;
                    old_line += 1;
                }
                Op::Insert(j) => {
                    let _ = writeln!(body, "+{}", b[j]);
                    new_count += 1;
                    new_line += 1;
                }
            }
            cursor += 1;
        }
        let old_hdr = if old_count == 0 {
            old_start.saturating_sub(1)
        } else {
            old_start
        };
        let new_hdr = if new_count == 0 {
            new_start.saturating_sub(1)
        } else {
            new_start
        };
        let _ = writeln!(out, "@@ -{old_hdr},{old_count} +{new_hdr},{new_count} @@");
        out.push_str(&body);
    }
    LineDiff {
        unified: out,
        added,
        removed,
    }
}
