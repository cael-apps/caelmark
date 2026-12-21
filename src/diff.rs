use serde::Serialize;

const MAX_MYERS_D: usize = 1_500;
const MAX_OUTPUT_LINES: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Context,
    Add,
    Remove,
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffSummary {
    pub added: usize,
    pub removed: usize,
    pub truncated: bool,
    pub lines: Vec<DiffLine>,
}

fn split_lines(input: &str) -> Vec<&str> {
    if input.is_empty() {
        return Vec::new();
    }
    input
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

type RawDiffOp<'a> = (DiffKind, Option<usize>, Option<usize>, &'a str);

/// Myers O((N+M)*D) shortest-edit-script diff storing only active diagonals `[-d..=d]`
/// at each step so scattered edits in large files use O(D^2) memory instead of O(N*M).
fn myers_diff<'a>(
    old_mid: &[&'a str],
    new_mid: &[&'a str],
    prefix: usize,
) -> Option<Vec<RawDiffOp<'a>>> {
    let n = old_mid.len();
    let m = new_mid.len();
    let max_d = (n + m).min(MAX_MYERS_D);
    let offset = max_d as isize;
    let mut v = vec![0i32; 2 * max_d + 1];
    let mut trace: Vec<Vec<i32>> = Vec::new();

    let mut found_d = None;
    'outer: for d in 0..=max_d {
        let d_isize = d as isize;
        // Save active diagonal slice `[-d..=d]` before advancing step `d`.
        let slice_start = (offset - d_isize) as usize;
        let slice_end = (offset + d_isize) as usize;
        trace.push(v[slice_start..=slice_end].to_vec());

        let mut k = -d_isize;
        while k <= d_isize {
            let idx = (k + offset) as usize;
            let mut x = if k == -d_isize || (k != d_isize && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k as i32;
            while (x as usize) < n && (y as usize) < m && old_mid[x as usize] == new_mid[y as usize]
            {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if (x as usize) >= n && (y as usize) >= m {
                found_d = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }

    let final_d = found_d?;

    // Backtrack from `(n, m)` to `(0, 0)`.
    let mut rev_ops: Vec<RawDiffOp<'a>> = Vec::new();
    let mut x = n as i32;
    let mut y = m as i32;

    for d in (1..=final_d).rev() {
        let d_isize = d as isize;
        let prev_v = &trace[d];
        let k = (x - y) as isize;
        let get_prev = |diag: isize| -> i32 { prev_v[(diag + d_isize) as usize] };

        let prev_k = if k == -d_isize || (k != d_isize && get_prev(k - 1) < get_prev(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = get_prev(prev_k);
        let prev_y = prev_x - prev_k as i32;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev_ops.push((
                DiffKind::Context,
                Some(prefix + x as usize + 1),
                Some(prefix + y as usize + 1),
                old_mid[x as usize],
            ));
        }

        if x == prev_x {
            y -= 1;
            rev_ops.push((
                DiffKind::Add,
                None,
                Some(prefix + y as usize + 1),
                new_mid[y as usize],
            ));
        } else {
            x -= 1;
            rev_ops.push((
                DiffKind::Remove,
                Some(prefix + x as usize + 1),
                None,
                old_mid[x as usize],
            ));
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev_ops.push((
            DiffKind::Context,
            Some(prefix + x as usize + 1),
            Some(prefix + y as usize + 1),
            old_mid[x as usize],
        ));
    }

    rev_ops.reverse();
    Some(rev_ops)
}

/// Computes a bounded line-by-line unified diff with `context_lines` around changes.
pub fn compute_line_diff(old_text: &str, new_text: &str, context_lines: usize) -> DiffSummary {
    let old_lines = split_lines(old_text);
    let new_lines = split_lines(new_text);

    // Trim identical prefix and suffix to keep the diff minimal.
    let mut prefix = 0usize;
    let min_len = old_lines.len().min(new_lines.len());
    while prefix < min_len && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix < (old_lines.len() - prefix)
        && suffix < (new_lines.len() - prefix)
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];

    if old_mid.is_empty() && new_mid.is_empty() {
        return DiffSummary {
            added: 0,
            removed: 0,
            truncated: false,
            lines: Vec::new(),
        };
    }

    let n = old_mid.len();
    let m = new_mid.len();

    let mid_ops = if n > 0 && m > 0 {
        myers_diff(old_mid, new_mid, prefix)
    } else {
        let mut ops = Vec::with_capacity(n + m);
        for (i, line) in old_mid.iter().enumerate() {
            ops.push((DiffKind::Remove, Some(prefix + i + 1), None, *line));
        }
        for (j, line) in new_mid.iter().enumerate() {
            ops.push((DiffKind::Add, None, Some(prefix + j + 1), *line));
        }
        Some(ops)
    };

    if mid_ops.is_none() {
        // Edit distance exceeded MAX_MYERS_D: show a balanced preview of BOTH removals and additions.
        let half = (MAX_OUTPUT_LINES / 2).saturating_sub(2);
        let mut lines = Vec::new();
        for (i, line) in old_mid.iter().take(half).enumerate() {
            lines.push(DiffLine {
                kind: DiffKind::Remove,
                old_line: Some(prefix + i + 1),
                new_line: None,
                text: (*line).to_string(),
            });
        }
        if old_mid.len() > half {
            lines.push(DiffLine {
                kind: DiffKind::Separator,
                old_line: None,
                new_line: None,
                text: format!("… {} more removed lines omitted …", old_mid.len() - half),
            });
        }
        for (j, line) in new_mid.iter().take(half).enumerate() {
            lines.push(DiffLine {
                kind: DiffKind::Add,
                old_line: None,
                new_line: Some(prefix + j + 1),
                text: (*line).to_string(),
            });
        }
        if new_mid.len() > half {
            lines.push(DiffLine {
                kind: DiffKind::Separator,
                old_line: None,
                new_line: None,
                text: format!("… {} more added lines omitted …", new_mid.len() - half),
            });
        }
        return DiffSummary {
            added: m,
            removed: n,
            truncated: old_mid.len() > half || new_mid.len() > half,
            lines,
        };
    }

    let mut raw_ops: Vec<RawDiffOp<'_>> = Vec::new();
    let keep_prefix_start = prefix.saturating_sub(context_lines);
    for (idx, line) in old_lines
        .iter()
        .enumerate()
        .take(prefix)
        .skip(keep_prefix_start)
    {
        raw_ops.push((DiffKind::Context, Some(idx + 1), Some(idx + 1), line));
    }

    raw_ops.extend(mid_ops.unwrap_or_default());

    let old_suf_start = old_lines.len() - suffix;
    let new_suf_start = new_lines.len() - suffix;
    for k in 0..suffix.min(context_lines) {
        raw_ops.push((
            DiffKind::Context,
            Some(old_suf_start + k + 1),
            Some(new_suf_start + k + 1),
            old_lines[old_suf_start + k],
        ));
    }

    let mut added = 0usize;
    let mut removed = 0usize;
    let mut keep = vec![false; raw_ops.len()];
    for (idx, (kind, _, _, _)) in raw_ops.iter().enumerate() {
        if matches!(kind, DiffKind::Add | DiffKind::Remove) {
            if *kind == DiffKind::Add {
                added += 1;
            } else {
                removed += 1;
            }
            let start = idx.saturating_sub(context_lines);
            let end = (idx + context_lines + 1).min(raw_ops.len());
            for slot in &mut keep[start..end] {
                *slot = true;
            }
        }
    }

    let mut lines = Vec::new();
    let mut truncated = false;
    let mut prev_kept = true;
    for (idx, (kind, old_ln, new_ln, text)) in raw_ops.into_iter().enumerate() {
        if !keep[idx] {
            prev_kept = false;
            continue;
        }
        if !prev_kept && !lines.is_empty() {
            if lines.len() >= MAX_OUTPUT_LINES {
                truncated = true;
                break;
            }
            lines.push(DiffLine {
                kind: DiffKind::Separator,
                old_line: None,
                new_line: None,
                text: "…".to_string(),
            });
        }
        if lines.len() >= MAX_OUTPUT_LINES {
            truncated = true;
            break;
        }
        lines.push(DiffLine {
            kind,
            old_line: old_ln,
            new_line: new_ln,
            text: text.to_string(),
        });
        prev_kept = true;
    }

    DiffSummary {
        added,
        removed,
        truncated,
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diff_identical_returns_empty() {
        let d = compute_line_diff("a\nb\nc\n", "a\r\nb\r\nc\r\n", 3);
        assert_eq!(d.added, 0);
        assert_eq!(d.removed, 0);
        assert!(d.lines.is_empty());
        assert!(!d.truncated);
    }

    #[test]
    fn test_diff_detects_adds_removes_and_hunk_separator() {
        let old_doc = (1..=20)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut new_vec: Vec<String> = (1..=20).map(|i| format!("line {i}")).collect();
        new_vec[1] = "line 2 edited".to_string();
        new_vec[18] = "line 19 edited".to_string();
        new_vec.push("line 21 added".to_string());
        let new_doc = new_vec.join("\n");

        let d = compute_line_diff(&old_doc, &new_doc, 2);
        assert_eq!(d.added, 3);
        assert_eq!(d.removed, 2);
        assert!(!d.truncated);
        assert!(d.lines.iter().any(|l| l.kind == DiffKind::Separator));
        assert!(d
            .lines
            .iter()
            .any(|l| l.kind == DiffKind::Add && l.text == "line 21 added"));
    }

    #[test]
    fn test_myers_diff_handles_top_and_bottom_edits_in_large_file() {
        let old_vec: Vec<String> = (1..=2500).map(|i| format!("row {i}")).collect();
        let mut new_vec = old_vec.clone();
        new_vec[1] = "row 2 modified".to_string();
        new_vec[2498] = "row 2499 modified".to_string();

        let d = compute_line_diff(&old_vec.join("\n"), &new_vec.join("\n"), 2);
        assert_eq!(d.added, 2);
        assert_eq!(d.removed, 2);
        assert!(!d.truncated);
        assert!(d.lines.iter().any(|l| l.kind == DiffKind::Separator));
        assert!(d
            .lines
            .iter()
            .any(|l| l.kind == DiffKind::Add && l.text == "row 2499 modified"));
    }

    #[test]
    fn test_diff_extreme_rewrite_fallback_shows_both_removals_and_additions() {
        let old_doc = (1..=2000)
            .map(|i| format!("old-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new_doc = (1..=2000)
            .map(|i| format!("new-{i}"))
            .collect::<Vec<_>>()
            .join("\n");

        let d = compute_line_diff(&old_doc, &new_doc, 2);
        assert_eq!(d.added, 2000);
        assert_eq!(d.removed, 2000);
        assert!(d.truncated);
        assert!(d.lines.iter().any(|l| l.kind == DiffKind::Remove));
        assert!(d.lines.iter().any(|l| l.kind == DiffKind::Add));
    }
}
