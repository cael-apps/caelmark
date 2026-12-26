use crate::markdown::{
    render_markdown_with_options, sanitize_svg_paint_attr, RenderOptions, MAX_MARKDOWN_FILE_BYTES,
};
use crate::protocol::{find_git_root, is_unc_path_str, MDFILE_ORIGIN};
use crate::storage::{normalize_line_endings_lf, read_markdown_file_detailed, strip_bom};
use crate::util::{
    canonical_local_path, canonical_local_regular_file, scrub_child_env, split_srcset_candidates,
    LocalFileError,
};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_MYERS_D: usize = 1_500;
const MAX_OUTPUT_LINES: usize = 2_000;
const MAX_PROSE_BLOCKS: usize = 2_000;
const MAX_WORD_TOKENS: usize = 2_000;
const MAX_WORD_MYERS_D: usize = 400;
const MAX_GIT_STDERR_BYTES: usize = 64 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(5);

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProseDiffResult {
    pub html: String,
    pub added_words: usize,
    pub removed_words: usize,
    pub changed_blocks: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitHeadError {
    NotInRepo,
    Untracked,
    GitUnavailable,
    Timeout,
    TooLarge,
    UnsafePath,
    CommandFailed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Remove(usize),
    Add(usize),
}

/// Generic bounded Myers shortest-edit-script diff storing only active diagonals `[-d..=d]`.
fn myers_edit_ops<T: Eq>(old_mid: &[T], new_mid: &[T], max_d_limit: usize) -> Option<Vec<EditOp>> {
    let n = old_mid.len();
    let m = new_mid.len();
    if n == 0 && m == 0 {
        return Some(Vec::new());
    }
    if n == 0 {
        return Some((0..m).map(EditOp::Add).collect());
    }
    if m == 0 {
        return Some((0..n).map(EditOp::Remove).collect());
    }

    let max_d = (n + m).min(max_d_limit);
    let offset = max_d as isize;
    let mut v = vec![0i32; 2 * max_d + 1];
    let mut trace: Vec<Vec<i32>> = Vec::new();

    let mut found_d = None;
    'outer: for d in 0..=max_d {
        let d_isize = d as isize;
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

    let mut rev_ops = Vec::new();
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
            rev_ops.push(EditOp::Equal(x as usize, y as usize));
        }

        if x == prev_x {
            y -= 1;
            rev_ops.push(EditOp::Add(y as usize));
        } else {
            x -= 1;
            rev_ops.push(EditOp::Remove(x as usize));
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev_ops.push(EditOp::Equal(x as usize, y as usize));
    }

    rev_ops.reverse();
    Some(rev_ops)
}

fn diff_slices_bounded<T: Eq>(old: &[T], new: &[T], max_d: usize) -> Vec<EditOp> {
    let mut prefix = 0usize;
    let min_len = old.len().min(new.len());
    while prefix < min_len && old[prefix] == new[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];

    let mut ops = Vec::with_capacity(old.len().max(new.len()));
    for i in 0..prefix {
        ops.push(EditOp::Equal(i, i));
    }

    match myers_edit_ops(old_mid, new_mid, max_d) {
        Some(mid_ops) => {
            for op in mid_ops {
                ops.push(match op {
                    EditOp::Equal(i, j) => EditOp::Equal(prefix + i, prefix + j),
                    EditOp::Remove(i) => EditOp::Remove(prefix + i),
                    EditOp::Add(j) => EditOp::Add(prefix + j),
                });
            }
        }
        None => {
            for i in 0..old_mid.len() {
                ops.push(EditOp::Remove(prefix + i));
            }
            for j in 0..new_mid.len() {
                ops.push(EditOp::Add(prefix + j));
            }
        }
    }

    let old_suf_start = old.len() - suffix;
    let new_suf_start = new.len() - suffix;
    for k in 0..suffix {
        ops.push(EditOp::Equal(old_suf_start + k, new_suf_start + k));
    }

    ops
}

fn is_void_html_tag(tag_lower: &str) -> bool {
    matches!(
        tag_lower,
        "hr" | "br"
            | "img"
            | "input"
            | "source"
            | "col"
            | "meta"
            | "link"
            | "area"
            | "base"
            | "embed"
            | "param"
            | "track"
            | "wbr"
    )
}

/// Scans past an HTML comment starting at `bytes[start..]` (`<!--`).
/// Returns the byte offset immediately after `-->`, or `bytes.len()`.
fn skip_html_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 4;
    while i + 2 < bytes.len() {
        if bytes[i] == b'-' && bytes[i + 1] == b'-' && bytes[i + 2] == b'>' {
            return i + 3;
        }
        i += 1;
    }
    bytes.len()
}

/// Scans past an HTML tag starting at `bytes[start..]` (`<`), respecting quoted attributes.
/// Returns `(end_offset, self_closing)`.
fn scan_html_tag(bytes: &[u8], start: usize) -> (usize, bool) {
    let mut i = start + 1;
    let mut quote: Option<u8> = None;
    let mut self_closing = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                self_closing = false;
            }
            b'/' => {
                self_closing = true;
            }
            b'>' => {
                return (i + 1, self_closing);
            }
            c if c.is_ascii_whitespace() => {}
            _ => {
                self_closing = false;
            }
        }
        i += 1;
    }
    (bytes.len(), false)
}

/// Reads an ASCII HTML tag name starting at `bytes[start..]` and returns `(name_slice, end)`.
fn read_tag_name(bytes: &[u8], start: usize) -> (&[u8], usize) {
    let mut end = start;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b':' || b == b'_' {
            end += 1;
        } else {
            break;
        }
    }
    (&bytes[start..end], end)
}

/// Splits sanitized HTML into top-level block slices using a bounded O(N) tag-depth scanner.
/// Returns `(blocks, truncated)`.
fn split_top_level_blocks(html: &str, max_blocks: usize) -> (Vec<&str>, bool) {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }

        let block_start = i;
        if bytes[i] == b'<' {
            // HTML comment at top level: skip cleanly.
            if bytes[i..].starts_with(b"<!--") {
                i = skip_html_comment(bytes, i);
                continue;
            }
            // Doctype / declaration / processing instruction.
            if i + 1 < len && (bytes[i + 1] == b'!' || bytes[i + 1] == b'?') {
                let (end, _) = scan_html_tag(bytes, i);
                i = end;
                if blocks.len() >= max_blocks {
                    return (blocks, true);
                }
                blocks.push(&html[block_start..i]);
                continue;
            }
            // Stray closing tag at depth 0.
            if i + 1 < len && bytes[i + 1] == b'/' {
                let (end, _) = scan_html_tag(bytes, i);
                i = end;
                if blocks.len() >= max_blocks {
                    return (blocks, true);
                }
                blocks.push(&html[block_start..i]);
                continue;
            }
            // Opening tag.
            if i + 1 < len && bytes[i + 1].is_ascii_alphabetic() {
                let (name_bytes, _) = read_tag_name(bytes, i + 1);
                let tag_lower = std::str::from_utf8(name_bytes)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let (tag_end, self_closing) = scan_html_tag(bytes, i);
                i = tag_end;

                if self_closing || is_void_html_tag(&tag_lower) {
                    if blocks.len() >= max_blocks {
                        return (blocks, true);
                    }
                    blocks.push(&html[block_start..i]);
                    continue;
                }

                let mut depth = 1usize;
                while i < len && depth > 0 {
                    let Some(rel_lt) = bytes[i..].iter().position(|&b| b == b'<') else {
                        i = len;
                        break;
                    };
                    let lt = i + rel_lt;
                    if bytes[lt..].starts_with(b"<!--") {
                        i = skip_html_comment(bytes, lt);
                        continue;
                    }
                    if lt + 1 < len && (bytes[lt + 1] == b'!' || bytes[lt + 1] == b'?') {
                        let (end, _) = scan_html_tag(bytes, lt);
                        i = end;
                        continue;
                    }
                    if lt + 1 < len && bytes[lt + 1] == b'/' {
                        let (end, _) = scan_html_tag(bytes, lt);
                        depth = depth.saturating_sub(1);
                        i = end;
                        continue;
                    }
                    if lt + 1 < len && bytes[lt + 1].is_ascii_alphabetic() {
                        let (inner_name_bytes, _) = read_tag_name(bytes, lt + 1);
                        let inner_lower = std::str::from_utf8(inner_name_bytes)
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let (end, inner_self_closing) = scan_html_tag(bytes, lt);
                        if !inner_self_closing && !is_void_html_tag(&inner_lower) {
                            depth += 1;
                        }
                        i = end;
                        continue;
                    }
                    i = lt + 1;
                }

                if blocks.len() >= max_blocks {
                    return (blocks, true);
                }
                blocks.push(&html[block_start..i]);
                continue;
            }
        }

        // Bare top-level text node until next `<`.
        let next_lt = bytes[i..]
            .iter()
            .position(|&b| b == b'<')
            .map_or(len, |rel| i + rel);
        let slice = html[block_start..next_lt].trim();
        i = next_lt;
        if !slice.is_empty() {
            if blocks.len() >= max_blocks {
                return (blocks, true);
            }
            blocks.push(slice);
        }
    }

    (blocks, false)
}

/// Parses a single top-level block into `(tag_lower, open_tag, inner_html, close_tag)`
/// if it is a single balanced element.
fn parse_outer_element(block: &str) -> Option<(String, &str, &str, &str)> {
    let bytes = block.as_bytes();
    if bytes.len() < 4 || bytes[0] != b'<' || !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let (name_bytes, _) = read_tag_name(bytes, 1);
    let tag_lower = std::str::from_utf8(name_bytes).ok()?.to_ascii_lowercase();
    let (open_end, self_closing) = scan_html_tag(bytes, 0);
    if self_closing || is_void_html_tag(&tag_lower) {
        return None;
    }

    let trimmed = block.trim_end();
    let close_prefix = format!("</{tag_lower}");
    let close_pos = trimmed.len().checked_sub(close_prefix.len() + 1)?;
    // Verify the closing tag matches the opening tag case-insensitively and spans to the end.
    let tail_lt = trimmed.rfind('<')?;
    if tail_lt < open_end || tail_lt > close_pos + 16 {
        return None;
    }
    let tail = &trimmed[tail_lt..];
    if !tail.starts_with("</") || !tail.ends_with('>') {
        return None;
    }
    let inner_close = tail[2..tail.len() - 1].trim();
    if !inner_close.eq_ignore_ascii_case(&tag_lower) {
        return None;
    }

    Some((
        tag_lower,
        &block[..open_end],
        &trimmed[open_end..tail_lt],
        tail,
    ))
}

fn is_prose_tag(tag_lower: &str) -> bool {
    matches!(
        tag_lower,
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote"
    )
}

fn has_non_text_embedded_media(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("<img") || lower.contains("<svg") || lower.contains("data-math-style")
}

/// Decodes common HTML entities in O(N) time without regex.
fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'&' {
            let max_scan = (i + 12).min(bytes.len());
            if let Some(semi_rel) = bytes[i + 1..max_scan].iter().position(|&b| b == b';') {
                let entity = &input[i + 1..i + 1 + semi_rel];
                let decoded = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    e if e.starts_with("#x") || e.starts_with("#X") => {
                        u32::from_str_radix(&e[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += semi_rel + 2;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Extracts plain decoded text from an HTML snippet, stripping tags and skipping comments.
fn extract_plain_text(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut raw_text = String::with_capacity(html.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if bytes[i..].starts_with(b"<!--") {
                i = skip_html_comment(bytes, i);
                continue;
            }
            if i + 1 < bytes.len()
                && (bytes[i + 1].is_ascii_alphabetic()
                    || bytes[i + 1] == b'/'
                    || bytes[i + 1] == b'!'
                    || bytes[i + 1] == b'?')
            {
                let (end, _) = scan_html_tag(bytes, i);
                // Insert a word boundary space on block/line-break tags so adjacent cells/items don't merge.
                let tag_slice = &html[i..end];
                if is_boundary_tag(tag_slice) && !raw_text.ends_with(' ') && !raw_text.is_empty() {
                    raw_text.push(' ');
                }
                i = end;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap();
        raw_text.push(ch);
        i += ch.len_utf8();
    }
    decode_html_entities(&raw_text)
}

fn is_boundary_tag(tag_slice: &str) -> bool {
    let bytes = tag_slice.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'<' {
        return false;
    }
    let name_start = if bytes[1] == b'/' { 2 } else { 1 };
    let (name_bytes, _) = read_tag_name(bytes, name_start);
    let lower = std::str::from_utf8(name_bytes)
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "br" | "p"
            | "div"
            | "li"
            | "tr"
            | "td"
            | "th"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "blockquote"
            | "dt"
            | "dd"
    )
}

fn count_plain_words(html: &str) -> usize {
    extract_plain_text(html).split_whitespace().count()
}

fn push_html_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// Tokenizes decoded text into UTF-8-safe word, whitespace, and punctuation tokens.
fn tokenize_words(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let end = if ch.is_whitespace() {
            let mut e = start + ch.len_utf8();
            while let Some(&(next_i, next_c)) = chars.peek() {
                if next_c.is_whitespace() {
                    chars.next();
                    e = next_i + next_c.len_utf8();
                } else {
                    break;
                }
            }
            e
        } else if ch.is_alphanumeric() {
            let mut e = start + ch.len_utf8();
            while let Some(&(next_i, next_c)) = chars.peek() {
                if next_c.is_alphanumeric() {
                    chars.next();
                    e = next_i + next_c.len_utf8();
                } else {
                    break;
                }
            }
            e
        } else {
            start + ch.len_utf8()
        };
        tokens.push(&text[start..end]);
    }
    tokens
}

fn is_word_token(tok: &str) -> bool {
    tok.chars().any(char::is_alphanumeric)
}

struct WordDiffOutput {
    html: String,
    added_words: usize,
    removed_words: usize,
}

/// Attempts a word-level inline diff between two matched prose blocks.
/// Returns `None` if formatting-only, media-bearing, or above `MAX_WORD_TOKENS`.
fn try_inline_prose_diff(old_inner: &str, new_inner: &str) -> Option<WordDiffOutput> {
    if has_non_text_embedded_media(old_inner) || has_non_text_embedded_media(new_inner) {
        return None;
    }
    let old_text = extract_plain_text(old_inner);
    let new_text = extract_plain_text(new_inner);
    let old_tokens = tokenize_words(&old_text);
    let new_tokens = tokenize_words(&new_text);

    if old_tokens.len() > MAX_WORD_TOKENS || new_tokens.len() > MAX_WORD_TOKENS {
        return None;
    }
    // Formatting-only change (identical plain text, different HTML): let block wrappers show it.
    if old_tokens == new_tokens {
        return None;
    }

    let ops = diff_slices_bounded(&old_tokens, &new_tokens, MAX_WORD_MYERS_D);
    let mut html = String::with_capacity(old_inner.len().max(new_inner.len()) + 64);
    let mut added_words = 0usize;
    let mut removed_words = 0usize;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RunKind {
        None,
        Equal,
        Remove,
        Add,
    }
    let mut open_run = RunKind::None;
    let close_run = |kind: RunKind, out: &mut String| match kind {
        RunKind::Remove => out.push_str("</del>"),
        RunKind::Add => out.push_str("</ins>"),
        RunKind::None | RunKind::Equal => {}
    };

    for op in ops {
        match op {
            EditOp::Equal(i, _) => {
                if open_run != RunKind::Equal {
                    close_run(open_run, &mut html);
                    open_run = RunKind::Equal;
                }
                push_html_escaped(&mut html, old_tokens[i]);
            }
            EditOp::Remove(i) => {
                if open_run != RunKind::Remove {
                    close_run(open_run, &mut html);
                    html.push_str("<del class=\"prose-del\">");
                    open_run = RunKind::Remove;
                }
                let tok = old_tokens[i];
                if is_word_token(tok) {
                    removed_words += 1;
                }
                push_html_escaped(&mut html, tok);
            }
            EditOp::Add(j) => {
                if open_run != RunKind::Add {
                    close_run(open_run, &mut html);
                    html.push_str("<ins class=\"prose-ins\">");
                    open_run = RunKind::Add;
                }
                let tok = new_tokens[j];
                if is_word_token(tok) {
                    added_words += 1;
                }
                push_html_escaped(&mut html, tok);
            }
        }
    }
    close_run(open_run, &mut html);

    Some(WordDiffOutput {
        html,
        added_words,
        removed_words,
    })
}

fn push_wrapped_block(out: &mut String, block: &str, is_add: bool) {
    if is_add {
        out.push_str(
            "<div class=\"prose-diff-block prose-diff-add\"><span class=\"prose-diff-badge\" aria-hidden=\"true\">+</span>",
        );
    } else {
        out.push_str(
            "<div class=\"prose-diff-block prose-diff-rem\"><span class=\"prose-diff-badge\" aria-hidden=\"true\">\u{2212}</span>",
        );
    }
    out.push_str(block);
    out.push_str("</div>");
}

fn is_allowed_prose_diff_class(tok: &str) -> bool {
    if tok.is_empty()
        || !tok
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return false;
    }
    matches!(
        tok,
        "prose-ins"
            | "prose-del"
            | "prose-diff-block"
            | "prose-diff-add"
            | "prose-diff-rem"
            | "prose-diff-badge"
            | "markdown-alert"
            | "markdown-alert-title"
            | "markdown-alert-note"
            | "markdown-alert-tip"
            | "markdown-alert-important"
            | "markdown-alert-warning"
            | "markdown-alert-caution"
            | "mermaid"
            | "task-list-item"
            | "task-list-item-checkbox"
            | "footnotes"
            | "footnote-definition"
            | "footnote-ref"
            | "footnote-backref"
            | "anchor"
            | "math"
            | "math-inline"
            | "math-display"
            | "alert-icon"
    ) || tok.starts_with("sy-")
        || tok.starts_with("language-")
        || tok.starts_with("footnote-")
}

fn filter_prose_diff_classes(value: &str) -> Option<String> {
    let kept: Vec<&str> = value
        .split_ascii_whitespace()
        .filter(|tok| is_allowed_prose_diff_class(tok))
        .collect();
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(" "))
    }
}

fn is_safe_diff_media_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_unc_path_str(trimmed) || trimmed.starts_with('\\') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return true;
    }
    let origin_lower = MDFILE_ORIGIN.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix(&origin_lower) {
        return rest.starts_with("/rel/") || rest.starts_with("/root/") || rest.starts_with("/up/");
    }
    false
}

fn is_srcset_descriptor(token: &str) -> bool {
    let t = token.trim();
    if let Some(num) = t.strip_suffix(['w', 'W']) {
        return !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit());
    }
    if let Some(num) = t.strip_suffix(['x', 'X']) {
        let mut dots = 0u8;
        let valid = !num.is_empty()
            && num.bytes().all(|b| {
                if b == b'.' {
                    dots += 1;
                    dots <= 1
                } else {
                    b.is_ascii_digit()
                }
            });
        return valid && !num.starts_with('.') && !num.ends_with('.');
    }
    false
}

fn filter_diff_srcset(raw: &str) -> Option<String> {
    let mut out = Vec::new();
    for entry in split_srcset_candidates(raw) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (url, desc) = match trimmed.rsplit_once(char::is_whitespace) {
            Some((head, tail)) if is_srcset_descriptor(tail) => (head.trim(), Some(tail.trim())),
            _ => (trimmed, None),
        };
        if !is_safe_diff_media_url(url) {
            continue;
        }
        match desc {
            Some(d) => out.push(format!("{url} {d}")),
            None => out.push(url.to_string()),
        }
    }
    (!out.is_empty()).then(|| out.join(", "))
}

fn sanitize_prose_diff_html(raw_html: &str) -> String {
    let mut builder = ammonia::Builder::default();

    let extra_tags = [
        "details",
        "summary",
        "table",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "colgroup",
        "col",
        "img",
        "picture",
        "source",
        "figure",
        "figcaption",
        "kbd",
        "sub",
        "sup",
        "mark",
        "del",
        "ins",
        "abbr",
        "input",
        "section",
        "div",
        "span",
        "hr",
        "br",
        "dl",
        "dt",
        "dd",
        "svg",
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
        "desc",
    ];
    builder.add_tags(extra_tags);

    let generic_attrs = [
        "class",
        "id",
        "dir",
        "lang",
        "title",
        "aria-hidden",
        "aria-label",
        "data-lang",
        "data-footnote-ref",
        "data-footnote-backref",
        "style",
    ];
    builder.add_generic_attributes(generic_attrs);

    builder.add_tag_attributes("div", ["align", "data-math-style"]);
    builder.add_tag_attributes("span", ["data-math-style"]);
    builder.add_tag_attributes("code", ["data-math-style"]);
    builder.add_tag_attributes("p", ["align"]);
    builder.add_tag_attributes("h1", ["align"]);
    builder.add_tag_attributes("h2", ["align"]);
    builder.add_tag_attributes("h3", ["align"]);
    builder.add_tag_attributes("h4", ["align"]);
    builder.add_tag_attributes("details", ["open"]);
    builder.add_tag_attributes("ol", ["start", "reversed", "type"]);
    builder.add_tag_attributes("li", ["value"]);
    builder.add_tag_attributes("th", ["align", "valign", "colspan", "rowspan", "scope"]);
    builder.add_tag_attributes("td", ["align", "valign", "colspan", "rowspan"]);
    builder.add_tag_attributes(
        "img",
        ["src", "alt", "title", "width", "height", "align", "loading"],
    );
    builder.add_tag_attributes("source", ["srcset", "media", "type"]);
    builder.add_tag_attributes("input", ["type", "disabled", "checked", "data-task-line"]);
    builder.add_tag_attributes(
        "svg",
        [
            "viewBox",
            "xmlns",
            "width",
            "height",
            "fill",
            "stroke",
            "aria-hidden",
        ],
    );
    for svg_child in [
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
    ] {
        builder.add_tag_attributes(
            svg_child,
            [
                "d",
                "cx",
                "cy",
                "r",
                "rx",
                "ry",
                "x",
                "y",
                "x1",
                "y1",
                "x2",
                "y2",
                "points",
                "fill",
                "stroke",
                "stroke-width",
                "stroke-linecap",
                "stroke-linejoin",
                "transform",
                "opacity",
                "fill-rule",
                "clip-rule",
                "offset",
                "stop-color",
                "stop-opacity",
                "gradientUnits",
            ],
        );
    }

    let safe_styles: HashSet<&str> = [
        "color",
        "background-color",
        "text-align",
        "vertical-align",
        "font-weight",
        "font-style",
        "text-decoration",
        "width",
        "max-width",
        "height",
        "margin",
        "padding",
        "border",
        "display",
    ]
    .into_iter()
    .collect();
    builder.filter_style_properties(safe_styles);

    let mut schemes = HashSet::new();
    schemes.insert("http");
    schemes.insert("https");
    schemes.insert("mailto");
    #[cfg(not(target_os = "windows"))]
    schemes.insert("mdfile");
    builder.url_schemes(schemes);
    builder.url_relative(ammonia::UrlRelative::PassThrough);
    builder.link_rel(Some("noopener noreferrer"));

    builder.attribute_filter(|element, attribute, value| match (element, attribute) {
        ("img", "src") => is_safe_diff_media_url(value).then_some(Cow::Borrowed(value)),
        ("source", "srcset") => filter_diff_srcset(value).map(Cow::Owned),
        ("input", "type") => value
            .eq_ignore_ascii_case("checkbox")
            .then_some(Cow::Borrowed("checkbox")),
        ("input", "disabled") => Some(Cow::Borrowed("")),
        ("input", "data-task-line") => {
            (!value.is_empty() && value.len() <= 8 && value.bytes().all(|b| b.is_ascii_digit()))
                .then_some(Cow::Borrowed(value))
        }
        (_, "data-math-style") => {
            (value == "inline" || value == "display").then_some(Cow::Borrowed(value))
        }
        (_, "class") => filter_prose_diff_classes(value).map(Cow::Owned),
        (_, "href" | "cite") => {
            let trimmed = value.trim();
            let compact: String = trimmed
                .chars()
                .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
                .collect::<String>()
                .to_ascii_lowercase();
            let mdfile_origin_lower = MDFILE_ORIGIN.to_ascii_lowercase();
            let mdapp_origin_lower = crate::protocol::MDAPP_ORIGIN.to_ascii_lowercase();
            if is_unc_path_str(trimmed)
                || is_unc_path_str(&compact)
                || compact.starts_with("mdfile:")
                || compact.starts_with("mdapp:")
                || compact.starts_with("http://mdfile.localhost")
                || compact.starts_with("https://mdfile.localhost")
                || compact.starts_with("http://mdapp.localhost")
                || compact.starts_with("https://mdapp.localhost")
                || compact.starts_with(&mdfile_origin_lower)
                || compact.starts_with(&mdapp_origin_lower)
            {
                None
            } else {
                Some(Cow::Borrowed(value))
            }
        }
        (_, "style") => {
            let lower = value.to_ascii_lowercase();
            let compact: String = lower
                .chars()
                .filter(|c| !c.is_ascii_whitespace() && *c != '\\')
                .collect();
            if compact.contains("url(")
                || compact.contains("image(")
                || compact.contains("image-set(")
                || compact.contains("src(")
                || compact.contains("expression(")
                || compact.contains("/*")
            {
                None
            } else {
                Some(Cow::Borrowed(value))
            }
        }
        (_, "fill" | "stroke") => sanitize_svg_paint_attr(value, true),
        (_, "id") => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.starts_with("user-content-") {
                Some(Cow::Borrowed(trimmed))
            } else {
                Some(Cow::Owned(format!("user-content-{trimmed}")))
            }
        }
        _ => Some(Cow::Borrowed(value)),
    });

    builder.clean(raw_html).to_string()
}

/// Computes a sanitized, Markdown-aware rendered prose diff between `old_md` and `new_md`.
pub fn compute_prose_diff(old_md: &str, new_md: &str, enable_wikilinks: bool) -> ProseDiffResult {
    let opts = RenderOptions {
        sourcepos: false,
        enable_wikilinks,
    };
    let old_doc = render_markdown_with_options(old_md, opts);
    let new_doc = render_markdown_with_options(new_md, opts);

    let (old_blocks, old_trunc) = split_top_level_blocks(&old_doc.html_body, MAX_PROSE_BLOCKS);
    let (new_blocks, new_trunc) = split_top_level_blocks(&new_doc.html_body, MAX_PROSE_BLOCKS);
    let truncated = old_trunc || new_trunc;

    let ops = diff_slices_bounded(&old_blocks, &new_blocks, MAX_MYERS_D);

    let mut html_out = String::with_capacity(old_doc.html_body.len().max(new_doc.html_body.len()));
    let mut added_words = 0usize;
    let mut removed_words = 0usize;
    let mut changed_blocks = 0usize;

    let mut idx = 0usize;
    while idx < ops.len() {
        match ops[idx] {
            EditOp::Equal(i, _) => {
                html_out.push_str(old_blocks[i]);
                html_out.push('\n');
                idx += 1;
            }
            EditOp::Remove(_) | EditOp::Add(_) => {
                let mut rems = Vec::new();
                let mut adds = Vec::new();
                while idx < ops.len() {
                    match ops[idx] {
                        EditOp::Remove(i) => {
                            rems.push(old_blocks[i]);
                            idx += 1;
                        }
                        EditOp::Add(j) => {
                            adds.push(new_blocks[j]);
                            idx += 1;
                        }
                        EditOp::Equal(_, _) => break,
                    }
                }

                let pairs = rems.len().min(adds.len());
                for p in 0..pairs {
                    let old_blk = rems[p];
                    let new_blk = adds[p];
                    let inline_rendered = match (
                        parse_outer_element(old_blk),
                        parse_outer_element(new_blk),
                    ) {
                        (
                            Some((old_tag, _, old_inner, _)),
                            Some((new_tag, new_open, new_inner, new_close)),
                        ) if old_tag == new_tag && is_prose_tag(&old_tag) => {
                            let is_single_p_bq = if old_tag == "blockquote" {
                                matches!(
                                    (parse_outer_element(old_inner.trim()), parse_outer_element(new_inner.trim())),
                                    (Some((ot, _, _, _)), Some((nt, _, _, _))) if ot == "p" && nt == "p"
                                )
                            } else {
                                false
                            };
                            if is_single_p_bq {
                                let (_, _, oi, _) = parse_outer_element(old_inner.trim()).unwrap();
                                let (_, po, ni, pc) =
                                    parse_outer_element(new_inner.trim()).unwrap();
                                try_inline_prose_diff(oi, ni).map(|wd| {
                                    (
                                        format!("{new_open}{po}{}{pc}{new_close}", wd.html),
                                        wd.added_words,
                                        wd.removed_words,
                                    )
                                })
                            } else {
                                try_inline_prose_diff(old_inner, new_inner).map(|wd| {
                                    (
                                        format!("{new_open}{}{new_close}", wd.html),
                                        wd.added_words,
                                        wd.removed_words,
                                    )
                                })
                            }
                        }
                        _ => None,
                    };

                    if let Some((merged, add_w, rem_w)) = inline_rendered {
                        html_out.push_str(&merged);
                        html_out.push('\n');
                        added_words += add_w;
                        removed_words += rem_w;
                        changed_blocks += 1;
                    } else {
                        push_wrapped_block(&mut html_out, old_blk, false);
                        html_out.push('\n');
                        push_wrapped_block(&mut html_out, new_blk, true);
                        html_out.push('\n');
                        removed_words += count_plain_words(old_blk);
                        added_words += count_plain_words(new_blk);
                        changed_blocks += 2;
                    }
                }

                for &old_blk in &rems[pairs..] {
                    push_wrapped_block(&mut html_out, old_blk, false);
                    html_out.push('\n');
                    removed_words += count_plain_words(old_blk);
                    changed_blocks += 1;
                }
                for &new_blk in &adds[pairs..] {
                    push_wrapped_block(&mut html_out, new_blk, true);
                    html_out.push('\n');
                    added_words += count_plain_words(new_blk);
                    changed_blocks += 1;
                }
            }
        }
    }

    let html = sanitize_prose_diff_html(&html_out);
    ProseDiffResult {
        html,
        added_words,
        removed_words,
        changed_blocks,
        truncated,
    }
}

fn spawn_capped_reader<R: Read + Send + 'static>(
    mut reader: R,
    cap: usize,
    overflow_flag: Option<Arc<AtomicBool>>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Some(ref flag) = overflow_flag {
                        if out.len().saturating_add(n) > cap {
                            flag.store(true, Ordering::Release);
                            break;
                        }
                        out.extend_from_slice(&buf[..n]);
                    } else if out.len() < cap {
                        let keep = n.min(cap - out.len());
                        out.extend_from_slice(&buf[..keep]);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        out
    })
}

/// Reads the Git `HEAD` version of `file_path` safely without invoking a shell,
/// enforcing path validation, a 5-second wall-clock timeout, and `MAX_MARKDOWN_FILE_BYTES`.
pub fn read_git_head_for_file(file_path: &Path) -> Result<String, GitHeadError> {
    let clean_path = canonical_local_regular_file(file_path).map_err(|e| match e {
        LocalFileError::UncBlocked(_) | LocalFileError::SymlinkBlocked(_) => {
            GitHeadError::UnsafePath
        }
        LocalFileError::NotFound(_) => GitHeadError::CommandFailed("File not found.".to_string()),
        LocalFileError::NotAFile(_) => {
            GitHeadError::CommandFailed("Path is not a regular file.".to_string())
        }
        LocalFileError::Io(msg) => GitHeadError::CommandFailed(msg),
    })?;

    let git_root = find_git_root(&clean_path).ok_or(GitHeadError::NotInRepo)?;
    let clean_root = canonical_local_path(&git_root).map_err(|_| GitHeadError::UnsafePath)?;

    let rel = clean_path
        .strip_prefix(&clean_root)
        .map_err(|_| GitHeadError::UnsafePath)?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(s) => {
                let s_str = s.to_str().ok_or(GitHeadError::UnsafePath)?;
                if s_str.contains('\0') {
                    return Err(GitHeadError::UnsafePath);
                }
                parts.push(s_str);
            }
            Component::CurDir => {}
            _ => return Err(GitHeadError::UnsafePath),
        }
    }
    if parts.is_empty() {
        return Err(GitHeadError::UnsafePath);
    }
    let rel_unix = parts.join("/");
    let spec = format!("HEAD:{rel_unix}");

    let mut cmd = Command::new("git");
    cmd.current_dir(&clean_root)
        .args(["--no-pager", "show", "--no-textconv", &spec])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scrub_child_env(&mut cmd);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GitHeadError::GitUnavailable
        } else {
            GitHeadError::CommandFailed(e.to_string())
        }
    })?;

    let stdout_overflow = Arc::new(AtomicBool::new(false));
    let stdout_handle = child.stdout.take().map(|out| {
        spawn_capped_reader(
            out,
            MAX_MARKDOWN_FILE_BYTES as usize,
            Some(Arc::clone(&stdout_overflow)),
        )
    });
    let stderr_handle = child
        .stderr
        .take()
        .map(|err| spawn_capped_reader(err, MAX_GIT_STDERR_BYTES, None));

    let start = Instant::now();
    let status = loop {
        if stdout_overflow.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = stdout_handle {
                let _ = h.join();
            }
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            return Err(GitHeadError::TooLarge);
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= GIT_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return Err(GitHeadError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(GitHeadError::CommandFailed(e.to_string()));
            }
        }
    };

    let stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if stdout_overflow.load(Ordering::Acquire)
        || stdout_bytes.len() as u64 > MAX_MARKDOWN_FILE_BYTES
    {
        return Err(GitHeadError::TooLarge);
    }

    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let stderr_lower = stderr.to_ascii_lowercase();
        if stderr_lower.contains("does not exist in 'head'")
            || stderr_lower.contains("exists on disk, but not in")
            || stderr_lower.contains("path '")
            || stderr_lower.contains("invalid object name 'head'")
        {
            return Err(GitHeadError::Untracked);
        }
        if stderr_lower.contains("not a git repository") {
            return Err(GitHeadError::NotInRepo);
        }
        let msg = crate::util::strip_bidi_controls(stderr.trim());
        return Err(GitHeadError::CommandFailed(if msg.is_empty() {
            format!("git show exited with status {status}")
        } else {
            msg
        }));
    }

    let text = match String::from_utf8(stdout_bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    Ok(normalize_line_endings_lf(strip_bom(&text)))
}

/// Safely loads a local Markdown file for comparison, enforcing Markdown extension,
/// symlink/UNC rejection, size cap, lossy UTF-8 handling, BOM stripping, and LF normalization.
pub fn read_diff_file(path: &Path) -> Result<String, String> {
    let clean = canonical_local_regular_file(path).map_err(|e| match e {
        LocalFileError::UncBlocked(_) => "UNC and raw device paths are blocked.".to_string(),
        LocalFileError::SymlinkBlocked(_) => {
            "Refusing to follow symbolic link or reparse point.".to_string()
        }
        LocalFileError::NotFound(_) => "File not found.".to_string(),
        LocalFileError::NotAFile(_) => "Path is not a regular file.".to_string(),
        LocalFileError::Io(msg) => msg,
    })?;
    if !crate::protocol::is_markdown_path(&clean) {
        return Err("Only Markdown files can be compared.".to_string());
    }
    let loaded =
        read_markdown_file_detailed(&clean, MAX_MARKDOWN_FILE_BYTES).map_err(|e| e.to_string())?;
    Ok(normalize_line_endings_lf(&loaded.text))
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

    #[test]
    fn test_prose_diff_word_level_paragraphs_headings_and_blockquotes() {
        let old_md = "# Hello World\n\nThe quick brown fox jumps.\n\n> Old quoted wisdom\n";
        let new_md = "# Hello Rust\n\nThe fast brown fox leaps.\n\n> New quoted wisdom\n";

        let res = compute_prose_diff(old_md, new_md, false);
        assert!(!res.truncated);
        assert_eq!(res.changed_blocks, 3, "html:\n{}", res.html);
        assert_eq!(res.added_words, 4, "html:\n{}", res.html);
        assert_eq!(res.removed_words, 4, "html:\n{}", res.html);
        assert!(res.html.contains("<del class=\"prose-del\">World</del>"));
        assert!(res.html.contains("<ins class=\"prose-ins\">Rust</ins>"));
        assert!(res.html.contains("<del class=\"prose-del\">quick</del>"));
        assert!(res.html.contains("<ins class=\"prose-ins\">fast</ins>"));
        assert!(res.html.contains("<del class=\"prose-del\">jumps</del>"));
        assert!(res.html.contains("<ins class=\"prose-ins\">leaps</ins>"));
        assert!(res.html.contains("<blockquote><p><del class=\"prose-del\">Old</del><ins class=\"prose-ins\">New</ins> quoted wisdom</p></blockquote>"));
        // Heading ids should be prefixed once with `user-content-`.
        assert!(res.html.contains("id=\"user-content-hello-rust\""));
        assert!(!res.html.contains("user-content-user-content-"));
    }

    #[test]
    fn test_prose_diff_added_removed_blocks_have_accessible_badges() {
        let old_md = "Intro.\n\n- old item one\n- old item two\n\n```rust\nlet x = 1;\n```\n";
        let new_md = "Intro.\n\n| A | B |\n| - | - |\n| 1 | 2 |\n";

        let res = compute_prose_diff(old_md, new_md, false);
        assert!(!res.truncated);
        assert!(res.html.contains("prose-diff-block prose-diff-rem"));
        assert!(res.html.contains("prose-diff-block prose-diff-add"));
        assert!(res
            .html
            .contains("<span class=\"prose-diff-badge\" aria-hidden=\"true\">\u{2212}</span>"));
        assert!(res
            .html
            .contains("<span class=\"prose-diff-badge\" aria-hidden=\"true\">+</span>"));
        assert!(res.added_words > 0);
        assert!(res.removed_words > 0);
        assert!(res.changed_blocks >= 2);
    }

    #[test]
    fn test_prose_diff_identical_has_zero_changes() {
        let md = "# Title\n\nSome text with **bold** and `code`.\n";
        let res = compute_prose_diff(md, md, false);
        assert!(!res.truncated);
        assert_eq!(res.added_words, 0);
        assert_eq!(res.removed_words, 0);
        assert_eq!(res.changed_blocks, 0);
        assert!(!res.html.contains("prose-ins"));
        assert!(!res.html.contains("prose-del"));
        assert!(!res.html.contains("prose-diff-block"));
    }

    #[test]
    fn test_prose_diff_xss_neutralization_and_sanitizer_hardening() {
        let old_md = "Safe paragraph.";
        let new_md = concat!(
            "<script>alert(1)</script>\n\n",
            "<img src=\"x\" onerror=\"alert(2)\">\n\n",
            "[bad](javascript:alert(3))\n\n",
            "<p id=\"sec\" style=\"background:url(https://evil.test/x.png);color:red\">Styled</p>\n\n",
            "[unc](//evil.test/share/file.md)\n\n",
            "<p>Safe updated.</p>\n"
        );
        let res = compute_prose_diff(old_md, new_md, false);
        assert!(!res.html.contains("<script"));
        assert!(!res.html.contains("onerror"));
        assert!(!res.html.contains("javascript:"));
        assert!(!res.html.contains("url("));
        assert!(!res.html.contains("//evil.test/share/file.md"));
        assert!(res.html.contains("id=\"user-content-sec\""));

        // Also test the prose-diff sanitizer directly with hostile raw HTML payloads.
        let hostile = concat!(
            "<script>evil()</script>",
            "<style>body{background:url(http://evil.test/x)}</style>",
            "<a href=\"md\tfile://localhost/rel/secret.png\">obf1</a>",
            "<a href=\"ht\ttp://mdfile.localhost/rel/secret.png\">obf2</a>",
            "<a href=\"http://mdapp.localhost/doc\">obf3</a>",
            "<img src=\"javascript:alert(1)\" onerror=\"boom()\">",
            "<img src=\"data:image/svg+xml,<svg onload=alert(1)>\">",
            "<img src=\"http://evil.test/tracker.png\">",
            "<a href=\"mdfile://localhost/rel/secret.png\">bad</a>",
            "<a href=\"//evil.test/share/a.md\">unc</a>",
            "<div class=\"prose-diff-block evil-class\" style=\"background:u\\rl(x)\" id=\"t\">ok</div>",
            "<h2 id=\"user-content-keep\">Keep</h2>",
            "<img src=\"",
        );
        let full_hostile = format!("{hostile}{MDFILE_ORIGIN}/rel/local.png\">");
        let clean = sanitize_prose_diff_html(&full_hostile);
        assert!(!clean.contains("<script"));
        assert!(!clean.contains("<style"));
        assert!(!clean.contains("onerror"));
        assert!(!clean.contains("javascript:"));
        assert!(!clean.contains("data:image"));
        assert!(!clean.contains("evil.test/tracker.png"));
        assert!(!clean.contains("href=\"mdfile:"));
        assert!(!clean.contains("mdfile.localhost/rel/secret.png"));
        assert!(!clean.contains("mdapp.localhost/doc"));
        assert!(!clean.contains("href=\"//evil.test"));
        assert!(!clean.contains("evil-class"));
        assert!(clean.contains("class=\"prose-diff-block\""));
        assert!(!clean.contains("u\\rl"));
        assert!(clean.contains("id=\"user-content-t\""));
        assert!(clean.contains("id=\"user-content-keep\""));
        assert!(clean.contains(&format!("src=\"{MDFILE_ORIGIN}/rel/local.png\"")));
    }

    #[test]
    fn test_prose_diff_multibyte_utf8_and_entities() {
        let old_md = "Café résumé 日本語 🚀 `<alpha>` & beta";
        let new_md = "Café naïve 中国語 🎉 `<alpha>` & gamma";
        let res = compute_prose_diff(old_md, new_md, false);
        assert!(!res.truncated);
        assert!(res.html.contains("Café"));
        assert!(res.html.contains("résumé"));
        assert!(res.html.contains("naïve"));
        assert!(res.html.contains("日本語"));
        assert!(res.html.contains("中国語"));
        assert!(res.html.contains("🚀"));
        assert!(res.html.contains("🎉"));
        assert!(res.html.contains("&amp;"));
        assert!(res.html.contains("&lt;alpha&gt;"));
    }

    #[test]
    fn test_prose_diff_truncates_above_max_blocks() {
        let old_md = (0..2_050)
            .map(|i| format!("Paragraph {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let new_md = (0..2_050)
            .map(|i| {
                if i == 0 {
                    "Paragraph zero edited".to_string()
                } else {
                    format!("Paragraph {i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        let res = compute_prose_diff(&old_md, &new_md, false);
        assert!(res.truncated);
        assert!(
            res.html
                .contains("<ins class=\"prose-ins\">zero edited</ins>"),
            "html:\n{}",
            res.html
        );
    }

    #[test]
    fn test_block_scanner_handles_void_elements_comments_and_quoted_gt() {
        let html = "<!-- <div class=\"fake\"> --><p title=\"a > b\">hi <br> there</p>\n<hr>\n<div><span>ok</span></div>";
        let (blocks, trunc) = split_top_level_blocks(html, 50);
        assert!(!trunc);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0], "<p title=\"a > b\">hi <br> there</p>");
        assert_eq!(blocks[1], "<hr>");
        assert_eq!(blocks[2], "<div><span>ok</span></div>");
    }

    #[test]
    fn test_read_git_head_for_file_scenarios() {
        let dir = tempfile::TempDir::new().unwrap();
        let non_repo_file = dir.path().join("outside.md");
        std::fs::write(&non_repo_file, "# outside").unwrap();
        assert_eq!(
            read_git_head_for_file(&non_repo_file),
            Err(GitHeadError::NotInRepo)
        );
        assert_eq!(
            read_git_head_for_file(Path::new(r"\\server\share\doc.md")),
            Err(GitHeadError::UnsafePath)
        );

        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("sub")).unwrap();

        let git_ok = |args: &[&str]| {
            let status = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            match status {
                Ok(s) => s.success(),
                Err(_) => false,
            }
        };

        if !git_ok(&["init"]) {
            // git is unavailable in this environment; verify error mapping and return.
            return;
        }
        assert!(git_ok(&["config", "user.name", "Test"]));
        assert!(git_ok(&["config", "user.email", "test@example.com"]));

        let tracked = repo.join("sub").join("note.md");
        std::fs::write(&tracked, "\u{FEFF}# Original\r\nLine two\r\n").unwrap();
        let dash_file = repo.join("-leading-dash.md");
        std::fs::write(&dash_file, "dash original\n").unwrap();

        assert!(git_ok(&["add", "."]));
        assert!(git_ok(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "initial"
        ]));

        // Modify working tree after commit.
        std::fs::write(&tracked, "# Modified\nLine two\nLine three\n").unwrap();
        let head = read_git_head_for_file(&tracked).expect("tracked file should return HEAD");
        assert_eq!(head, "# Original\nLine two\n");

        let dash_head =
            read_git_head_for_file(&dash_file).expect("leading-dash file should return HEAD");
        assert_eq!(dash_head, "dash original\n");

        // Untracked file in repo.
        let untracked = repo.join("new.md");
        std::fs::write(&untracked, "# untracked").unwrap();
        assert_eq!(
            read_git_head_for_file(&untracked),
            Err(GitHeadError::Untracked)
        );

        #[cfg(unix)]
        {
            let link = repo.join("link.md");
            std::os::unix::fs::symlink(&tracked, &link).unwrap();
            assert_eq!(read_git_head_for_file(&link), Err(GitHeadError::UnsafePath));
        }
    }

    #[test]
    fn test_read_diff_file_validation() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("doc.md");
        std::fs::write(&file, "\u{FEFF}hello\r\nworld\r\n").unwrap();
        assert_eq!(read_diff_file(&file).unwrap(), "hello\nworld\n");

        let missing = dir.path().join("missing.md");
        assert!(read_diff_file(&missing).is_err());

        assert!(read_diff_file(Path::new(r"\\server\share\doc.md")).is_err());

        #[cfg(unix)]
        {
            let link = dir.path().join("link.md");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(read_diff_file(&link).is_err());
        }
    }
}
