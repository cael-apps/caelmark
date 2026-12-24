use crate::protocol::is_unc_path_str;
use crate::util;
use crate::workspace::{self, WorkspaceNode};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TOTAL_MATCHES: usize = 500;
const MAX_MATCHES_PER_FILE: usize = 10;
const MAX_BACKLINKS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineMatch {
    pub line: usize,
    pub col: usize,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileSearchMatches {
    pub path: String,
    pub rel_path: String,
    pub name: String,
    pub matches: Vec<LineMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspaceSearchResult {
    pub query: String,
    pub files: Vec<FileSearchMatches>,
    pub total_matches: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BacklinkHit {
    pub path: String,
    pub rel_path: String,
    pub name: String,
    pub line: usize,
    pub snippet: String,
}

fn collect_workspace_files(nodes: &[WorkspaceNode], out: &mut Vec<(PathBuf, String, String)>) {
    for node in nodes {
        match node {
            WorkspaceNode::File {
                name,
                path,
                rel_path,
            } => {
                out.push((PathBuf::from(path), rel_path.clone(), name.clone()));
            }
            WorkspaceNode::Dir { children, .. } => {
                collect_workspace_files(children, out);
            }
        }
    }
}

fn read_searchable_text(path: &Path) -> Option<String> {
    if is_unc_path_str(&path.to_string_lossy()) || util::symlink_targets_unc(path) {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if util::is_symlink_or_reparse_path(path, &meta) || !meta.file_type().is_file() {
        return None;
    }
    if meta.len() > MAX_SEARCH_FILE_BYTES {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len().min(65536) as usize);
    file.take(MAX_SEARCH_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_SEARCH_FILE_BYTES {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn make_snippet(line: &str, match_char_pos: usize) -> String {
    let trimmed = line.trim();
    if trimmed.chars().count() <= 140 {
        return trimmed.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let char_pos = match_char_pos.min(chars.len());
    let start = char_pos.saturating_sub(45);
    let end = (start + 130).min(chars.len());
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    snippet.extend(&chars[start..end]);
    if end < chars.len() {
        snippet.push('…');
    }
    snippet.trim().to_string()
}

fn find_match_char_pos(raw_line: &str, needle: &str, case_sensitive: bool) -> Option<usize> {
    if case_sensitive {
        return raw_line
            .find(needle)
            .map(|byte_idx| raw_line[..byte_idx].chars().count());
    }
    // Zero-allocation fast path for ASCII lines & needles.
    if raw_line.is_ascii() && needle.is_ascii() {
        let nb = needle.as_bytes();
        if nb.is_empty() || raw_line.len() < nb.len() {
            return None;
        }
        return raw_line
            .as_bytes()
            .windows(nb.len())
            .position(|w| w.eq_ignore_ascii_case(nb));
    }
    let lower_line = raw_line.to_lowercase();
    let byte_idx = lower_line.find(needle)?;
    Some(lower_line[..byte_idx].chars().count())
}

pub fn search_workspace_text(
    doc_dir: &Path,
    git_root: Option<&Path>,
    query: &str,
    case_sensitive: bool,
) -> WorkspaceSearchResult {
    search_workspace_text_cancellable(doc_dir, git_root, query, case_sensitive, &|| false)
        .unwrap_or_else(|| WorkspaceSearchResult {
            query: query.trim().to_string(),
            files: Vec::new(),
            total_matches: 0,
            truncated: false,
        })
}

pub fn search_workspace_text_cancellable(
    doc_dir: &Path,
    git_root: Option<&Path>,
    query: &str,
    case_sensitive: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<WorkspaceSearchResult> {
    let q = query.trim();
    if q.is_empty() {
        return Some(WorkspaceSearchResult {
            query: String::new(),
            files: Vec::new(),
            total_matches: 0,
            truncated: false,
        });
    }
    if is_cancelled() {
        return None;
    }

    let tree = workspace::scan_workspace_cancellable(doc_dir, git_root, is_cancelled)?;
    let mut file_list = Vec::new();
    collect_workspace_files(&tree.nodes, &mut file_list);

    let needle = if case_sensitive {
        q.to_string()
    } else {
        q.to_lowercase()
    };

    let mut files = Vec::new();
    let mut total_matches = 0usize;
    let mut truncated = false;

    'outer: for (path, rel_path, name) in file_list {
        if is_cancelled() {
            return None;
        }
        let Some(text) = read_searchable_text(&path) else {
            continue;
        };
        let mut file_matches = Vec::new();
        for (line_idx, raw_line) in text.lines().enumerate() {
            if let Some(char_pos) = find_match_char_pos(raw_line, &needle, case_sensitive) {
                let col = char_pos.min(raw_line.chars().count()) + 1;
                file_matches.push(LineMatch {
                    line: line_idx + 1,
                    col,
                    snippet: make_snippet(raw_line, char_pos),
                });
                total_matches += 1;
                if total_matches >= MAX_TOTAL_MATCHES {
                    truncated = true;
                    break;
                }
                if file_matches.len() >= MAX_MATCHES_PER_FILE {
                    break;
                }
            }
        }
        if !file_matches.is_empty() {
            files.push(FileSearchMatches {
                path: util::strip_verbatim_str(&path),
                rel_path,
                name,
                matches: file_matches,
            });
        }
        if truncated {
            break 'outer;
        }
    }

    Some(WorkspaceSearchResult {
        query: q.to_string(),
        files,
        total_matches,
        truncated,
    })
}

fn line_references_target(line: &str, file_name_lower: &str, stem_lower: &str) -> Option<usize> {
    let lower = line.to_ascii_lowercase();

    // Check wiki-links: [[stem]], [[stem|Label]], [[stem#heading]], [[stem.md]]
    let mut search_from = 0usize;
    while let Some(rel_start) = lower[search_from..].find("[[") {
        let abs_start = search_from + rel_start;
        let rest = &lower[abs_start + 2..];
        let Some(close_rel) = rest.find("]]") else {
            break;
        };
        let inner = &rest[..close_rel];
        let target_part = inner
            .split(['|', '#'])
            .next()
            .unwrap_or("")
            .trim()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("");
        if target_part == stem_lower || target_part == file_name_lower {
            return Some(abs_start);
        }
        search_from = abs_start + 2 + close_rel + 2;
    }

    // Check standard Markdown links: ](path/to/file.md) or ](file.md#section)
    search_from = 0;
    while let Some(rel_start) = lower[search_from..].find("](") {
        let abs_start = search_from + rel_start;
        let rest = &lower[abs_start + 2..];
        let Some(close_rel) = rest.find(')') else {
            break;
        };
        let href = rest[..close_rel]
            .split(['#', '?', ' '])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['<', '>']);
        let leaf = href.rsplit(['/', '\\']).next().unwrap_or("");
        if leaf == file_name_lower {
            return Some(abs_start);
        }
        search_from = abs_start + 2 + close_rel + 1;
    }

    None
}

pub fn find_backlinks(
    current_file: &Path,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> Vec<BacklinkHit> {
    find_backlinks_cancellable(current_file, doc_dir, git_root, &|| false).unwrap_or_default()
}

pub fn find_backlinks_cancellable(
    current_file: &Path,
    doc_dir: &Path,
    git_root: Option<&Path>,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<Vec<BacklinkHit>> {
    if is_cancelled() {
        return None;
    }
    let Some(file_name) = current_file.file_name().and_then(|s| s.to_str()) else {
        return Some(Vec::new());
    };
    let Some(stem) = current_file.file_stem().and_then(|s| s.to_str()) else {
        return Some(Vec::new());
    };
    let file_name_lower = file_name.to_ascii_lowercase();
    let stem_lower = stem.to_ascii_lowercase();
    let clean_current = util::strip_verbatim(current_file);

    let tree = workspace::scan_workspace_cancellable(doc_dir, git_root, is_cancelled)?;
    let mut file_list = Vec::new();
    collect_workspace_files(&tree.nodes, &mut file_list);

    let mut hits = Vec::new();
    for (path, rel_path, name) in file_list {
        if is_cancelled() {
            return None;
        }
        let clean_candidate = util::strip_verbatim(&path);
        if util::paths_equal(&clean_candidate, &clean_current) {
            continue;
        }
        let Some(text) = read_searchable_text(&path) else {
            continue;
        };
        for (idx, line) in text.lines().enumerate() {
            if let Some(byte_idx) = line_references_target(line, &file_name_lower, &stem_lower) {
                let mut safe_idx = byte_idx.min(line.len());
                while safe_idx > 0 && !line.is_char_boundary(safe_idx) {
                    safe_idx -= 1;
                }
                let char_pos = line[..safe_idx].chars().count();
                hits.push(BacklinkHit {
                    path: util::strip_verbatim_str(&path),
                    rel_path: rel_path.clone(),
                    name: name.clone(),
                    line: idx + 1,
                    snippet: make_snippet(line, char_pos),
                });
                if hits.len() >= MAX_BACKLINKS {
                    return Some(hits);
                }
                break; // One representative backlink per referring file keeps the list scannable.
            }
        }
    }

    Some(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_workspace_search_and_backlinks() {
        let dir = TempDir::new().unwrap();
        let a = dir.path().join("Architecture.md");
        let b = dir.path().join("README.md");
        let c = dir.path().join("Notes.md");

        std::fs::write(&a, "# Architecture\n\nCaelMark uses Rust and Comrak.").unwrap();
        std::fs::write(
            &b,
            "# Home\n\nSee [Architecture Guide](./Architecture.md#overview) for details.\nRust is fast.",
        )
        .unwrap();
        std::fs::write(
            &c,
            "# Notes\n\nRefer to [[Architecture|System Design]] here.",
        )
        .unwrap();

        let res = search_workspace_text(dir.path(), None, "rust", false);
        assert_eq!(res.total_matches, 2);
        assert_eq!(res.files.len(), 2);
        assert!(!res.truncated);

        let cs = search_workspace_text(dir.path(), None, "rust", true);
        assert_eq!(cs.total_matches, 0);

        let backlinks = find_backlinks(&a, dir.path(), None);
        assert_eq!(backlinks.len(), 2);
        assert!(backlinks.iter().any(|h| h.name == "README.md"));
        assert!(backlinks.iter().any(|h| h.name == "Notes.md"));
    }

    #[test]
    fn test_case_insensitive_search_handles_unicode_byte_length_changes_without_panic() {
        let dir = TempDir::new().unwrap();
        let doc = dir.path().join("unicode.md");
        // 'İ' (U+0130: 2 bytes -> 3 bytes on to_lowercase) and 'K' (U+212A: 3 bytes -> 1 byte)
        // followed by multibyte em-dash and CJK on a >160 char line.
        let long_prefix = "İİİİİ KKK — 日本語テスト ".repeat(6);
        let content = format!("{long_prefix}NeedleMatch — trailing text");
        std::fs::write(&doc, &content).unwrap();

        let res = search_workspace_text(dir.path(), None, "needlematch", false);
        assert_eq!(res.total_matches, 1);
        assert!(res.files[0].matches[0].snippet.contains("NeedleMatch"));
    }
}
