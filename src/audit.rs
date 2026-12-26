use crate::markdown::TocEntry;
use crate::protocol::{self, ProtocolError};
use crate::util;
use crate::workspace::{self, WorkspaceNode};
use comrak::nodes::{AstNode, NodeCode, NodeValue};
use comrak::{parse_document, Anchorizer, Arena, Options};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_AUDIT_FINDINGS: usize = 1_000;
const MAX_AUDIT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ANCHOR_CACHE_ENTRIES: usize = 500;
const MAX_DISPLAY_TARGET_CHARS: usize = 300;

const MDFILE_PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'\\')
    .add(b'^')
    .add(b'|');

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    BrokenFileLink,
    MissingAnchor,
    BrokenWikilink,
    MissingImage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditScope {
    CurrentFile,
    Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditFinding {
    pub kind: AuditKind,
    pub source_path: String,
    pub source_rel_path: String,
    pub source_name: String,
    pub line: usize,
    pub target: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditReport {
    pub scope: AuditScope,
    pub files_scanned: usize,
    pub links_checked: usize,
    pub images_checked: usize,
    pub external_skipped: usize,
    pub truncated: bool,
    pub findings: Vec<AuditFinding>,
}

fn audit_comrak_options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.superscript = true;
    options.extension.subscript = true;
    options.extension.footnotes = true;
    options.extension.description_lists = true;
    options.extension.front_matter_delimiter = Some("---".to_string());
    options.extension.header_id_prefix = Some(String::new());
    options.extension.header_id_prefix_in_href = true;
    options.extension.math_dollars = true;
    options.extension.math_code = true;
    options.extension.alerts = true;
    options.parse.smart = false;
    options
}

fn collect_heading_text<'a>(node: &'a AstNode<'a>, out: &mut String) {
    match &node.data.borrow().value {
        NodeValue::Text(t) => out.push_str(t.as_ref()),
        NodeValue::Code(NodeCode { literal, .. }) => out.push_str(literal),
        NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
        NodeValue::Math(m) => out.push_str(&m.literal),
        _ => {
            for child in node.children() {
                collect_heading_text(child, out);
            }
        }
    }
}

fn extract_headings_from_root<'a>(root: &'a AstNode<'a>) -> (Vec<TocEntry>, HashSet<String>) {
    let mut entries = Vec::new();
    let mut anchors = HashSet::new();
    let mut anchorizer = Anchorizer::new();

    for node in root.descendants() {
        let data = node.data.borrow();
        let NodeValue::Heading(h) = &data.value else {
            continue;
        };
        let level = h.level;
        drop(data);

        let mut text = String::new();
        collect_heading_text(node, &mut text);
        let text_trimmed = text.trim().to_string();
        let id = anchorizer.anchorize(&text_trimmed);
        if !text_trimmed.is_empty() {
            if !id.is_empty() {
                anchors.insert(id.clone());
            }
            entries.push(TocEntry {
                level,
                id,
                text: text_trimmed,
            });
        }
    }

    (entries, anchors)
}

/// Extracts heading entries (`h1`..`h6`) using the exact Comrak options and `Anchorizer`
/// logic as [`crate::markdown::render_markdown_with_options`].
pub fn extract_heading_entries(markdown: &str) -> Vec<TocEntry> {
    let clean = markdown.strip_prefix('\u{FEFF}').unwrap_or(markdown);
    let options = audit_comrak_options();
    let arena = Arena::new();
    let root = parse_document(&arena, clean, &options);
    extract_headings_from_root(root).0
}

/// Extracts the full set of normalized heading anchor slugs (`h1`..`h6`) for `#anchor` checks.
pub fn extract_heading_anchors(markdown: &str) -> HashSet<String> {
    let clean = markdown.strip_prefix('\u{FEFF}').unwrap_or(markdown);
    let options = audit_comrak_options();
    let arena = Arena::new();
    let root = parse_document(&arena, clean, &options);
    extract_headings_from_root(root).1
}

#[derive(Clone, Copy)]
struct SourceInfo<'a> {
    path: &'a str,
    rel_path: &'a str,
    name: &'a str,
}

struct AuditContext<'a> {
    doc_dir: Option<&'a Path>,
    git_root: Option<&'a Path>,
    enable_wikilinks: bool,
    active_file: Option<(PathBuf, &'a str)>,
    anchor_cache: HashMap<PathBuf, HashSet<String>>,
    links_checked: usize,
    images_checked: usize,
    external_skipped: usize,
    truncated: bool,
    findings: Vec<AuditFinding>,
}

impl<'a> AuditContext<'a> {
    fn new(
        doc_dir: Option<&'a Path>,
        git_root: Option<&'a Path>,
        enable_wikilinks: bool,
        active_file: Option<(&Path, &'a str)>,
    ) -> Self {
        Self {
            doc_dir,
            git_root,
            enable_wikilinks,
            active_file: active_file.map(|(p, text)| {
                let norm =
                    util::canonical_local_path(p).unwrap_or_else(|_| util::strip_verbatim(p));
                (norm, text)
            }),
            anchor_cache: HashMap::new(),
            links_checked: 0,
            images_checked: 0,
            external_skipped: 0,
            truncated: false,
            findings: Vec::new(),
        }
    }

    fn push_finding(
        &mut self,
        kind: AuditKind,
        source: SourceInfo<'_>,
        line: usize,
        target: &str,
        detail: impl Into<String>,
    ) {
        if self.findings.len() >= MAX_AUDIT_FINDINGS {
            self.truncated = true;
            return;
        }
        let clean_target = truncate_display(&util::strip_bidi_controls(target));
        let clean_detail = util::strip_bidi_controls(&detail.into());
        self.findings.push(AuditFinding {
            kind,
            source_path: source.path.to_string(),
            source_rel_path: source.rel_path.to_string(),
            source_name: source.name.to_string(),
            line: line.max(1),
            target: clean_target,
            detail: clean_detail,
        });
    }

    fn cache_anchors(&mut self, key: PathBuf, anchors: HashSet<String>) {
        if self.anchor_cache.len() < MAX_ANCHOR_CACHE_ENTRIES {
            self.anchor_cache.entry(key).or_insert(anchors);
        }
    }

    fn load_target_anchors(&mut self, canonical_path: &Path) -> Option<HashSet<String>> {
        let key = anchor_cache_key(canonical_path);
        if let Some(cached) = self.anchor_cache.get(&key) {
            return Some(cached.clone());
        }

        let clean_target = util::strip_verbatim(canonical_path);
        let text = if let Some((ref active_path, active_text)) = self.active_file {
            if util::paths_equal(&clean_target, active_path) {
                Some(active_text.to_string())
            } else {
                read_audit_file(canonical_path)
            }
        } else {
            read_audit_file(canonical_path)
        }?;

        let anchors = extract_heading_anchors(&text);
        self.cache_anchors(key, anchors.clone());
        Some(anchors)
    }
}

fn truncate_display(s: &str) -> String {
    if s.chars().count() <= MAX_DISPLAY_TARGET_CHARS {
        return s.to_string();
    }
    let mut out = String::with_capacity(MAX_DISPLAY_TARGET_CHARS * 2);
    for ch in s.chars().take(MAX_DISPLAY_TARGET_CHARS) {
        out.push(ch);
    }
    out.push('…');
    out
}

fn anchor_cache_key(path: &Path) -> PathBuf {
    let clean = util::strip_verbatim(path);
    #[cfg(target_os = "windows")]
    {
        PathBuf::from(clean.to_string_lossy().to_ascii_lowercase())
    }
    #[cfg(not(target_os = "windows"))]
    {
        clean
    }
}

fn read_audit_file(path: &Path) -> Option<String> {
    if protocol::is_unc_path_str(&path.to_string_lossy()) || util::symlink_targets_unc(path) {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if util::is_symlink_or_reparse_path(path, &meta) || !meta.file_type().is_file() {
        return None;
    }
    if meta.len() > MAX_AUDIT_FILE_BYTES {
        return None;
    }
    let file = util::open_nofollow(path).ok()?;
    let file_meta = file.metadata().ok()?;
    if !file_meta.file_type().is_file() || file_meta.len() > MAX_AUDIT_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(file_meta.len().min(65536) as usize);
    file.take(MAX_AUDIT_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_AUDIT_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string())
}

fn is_external_link_scheme(lower: &str) -> bool {
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
}

fn is_blocked_scheme(lower: &str) -> bool {
    lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
        || lower.starts_with("mdfile:")
        || lower.starts_with("mdapp:")
}

fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_join(base: &Path, rel: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for seg in rel.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

fn ascend_without_root(start: &Path, max_levels: usize) -> PathBuf {
    let home_stop = dirs::home_dir()
        .map(|h| std::fs::canonicalize(&h).unwrap_or(h))
        .map(|h| util::strip_verbatim(&h));
    let mut base = start.to_path_buf();
    for _ in 0..max_levels {
        if let Some(ref home) = home_stop {
            if util::paths_equal(&util::strip_verbatim(&base), home) {
                break;
            }
        }
        if let Some(p) = base.parent() {
            if !p.as_os_str().is_empty() && p.parent().is_some() {
                if let Some(ref home) = home_stop {
                    if util::paths_equal(&util::strip_verbatim(p), home) {
                        break;
                    }
                    if let Some(home_parent) = home.parent() {
                        if util::paths_equal(
                            &util::strip_verbatim(p),
                            &util::strip_verbatim(home_parent),
                        ) {
                            break;
                        }
                    }
                }
                base = p.to_path_buf();
            } else {
                break;
            }
        } else {
            break;
        }
    }
    base
}

fn canonical_allowed_root(doc_dir: &Path, git_root: Option<&Path>) -> PathBuf {
    if let Some(root) = git_root {
        std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
    } else {
        let canon_doc = std::fs::canonicalize(doc_dir).unwrap_or_else(|_| doc_dir.to_path_buf());
        ascend_without_root(&canon_doc, 2)
    }
}

fn lexical_allowed_root(doc_dir: &Path, git_root: Option<&Path>) -> PathBuf {
    if let Some(root) = git_root {
        util::lexical_normalize_path(root)
    } else {
        ascend_without_root(doc_dir, 2)
    }
}

fn normalize_fragment_for_lookup(raw_frag: &str) -> Option<String> {
    let trimmed = raw_frag.trim().trim_start_matches('#');
    if trimmed.is_empty() {
        return None;
    }
    let decoded = percent_decode_str(trimmed).decode_utf8().ok()?;
    Some(decoded.to_lowercase())
}

fn anchor_matches(anchors: &HashSet<String>, raw_frag: &str) -> bool {
    let Some(norm) = normalize_fragment_for_lookup(raw_frag) else {
        return false;
    };
    if anchors.contains(&norm) {
        return true;
    }
    if let Some(stripped) = norm.strip_prefix("user-content-") {
        if anchors.contains(stripped) {
            return true;
        }
    }
    false
}

fn wikilink_anchor_matches(anchors: &HashSet<String>, raw_frag: &str) -> bool {
    let trimmed = raw_frag.trim();
    if trimmed.is_empty() {
        return true;
    }
    if anchor_matches(anchors, trimmed) {
        return true;
    }
    let space_slug = trimmed.replace(' ', "-").to_lowercase();
    if anchors.contains(&space_slug) {
        return true;
    }
    let mut anchorizer = Anchorizer::new();
    let slug = anchorizer.anchorize(trimmed);
    !slug.is_empty() && anchors.contains(&slug)
}

enum LocalResolveError {
    UncBlocked,
    SymlinkBlocked,
    OutsideWorkspace,
    NotFound,
    NotAFile,
    Io(String),
}

enum LocalTarget {
    File(PathBuf),
    Dir,
}

fn resolve_safe_local_target(
    candidate: &Path,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> Result<LocalTarget, LocalResolveError> {
    let norm_candidate = util::lexical_normalize_path(candidate);
    let lex_root = lexical_allowed_root(doc_dir, git_root);
    if !norm_candidate.starts_with(&lex_root) && !candidate.starts_with(&lex_root) {
        return Err(LocalResolveError::OutsideWorkspace);
    }

    if protocol::is_unc_path_str(&candidate.to_string_lossy())
        || util::symlink_targets_unc(candidate)
        || util::has_relative_symlink_component(&lex_root, candidate)
        || util::has_relative_symlink_component(&lex_root, &norm_candidate)
    {
        if protocol::is_unc_path_str(&candidate.to_string_lossy())
            || util::symlink_targets_unc(candidate)
        {
            return Err(LocalResolveError::UncBlocked);
        }
        return Err(LocalResolveError::SymlinkBlocked);
    }

    let pre_meta = match std::fs::symlink_metadata(candidate) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(LocalResolveError::NotFound);
        }
        Err(e) => return Err(LocalResolveError::Io(e.to_string())),
    };

    if util::is_symlink_or_reparse_path(candidate, &pre_meta) {
        return Err(LocalResolveError::SymlinkBlocked);
    }
    if !pre_meta.file_type().is_file() && !pre_meta.file_type().is_dir() {
        return Err(LocalResolveError::NotAFile);
    }

    let canonical = match std::fs::canonicalize(candidate) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(LocalResolveError::NotFound);
        }
        Err(e) => return Err(LocalResolveError::Io(e.to_string())),
    };

    if protocol::is_unc_path_str(&canonical.to_string_lossy()) {
        return Err(LocalResolveError::UncBlocked);
    }

    let allowed_root = canonical_allowed_root(doc_dir, git_root);
    if !canonical.starts_with(&allowed_root) {
        return Err(LocalResolveError::OutsideWorkspace);
    }

    let canon_meta = std::fs::symlink_metadata(&canonical).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            LocalResolveError::NotFound
        } else {
            LocalResolveError::Io(e.to_string())
        }
    })?;
    if util::is_symlink_or_reparse_path(&canonical, &canon_meta) {
        return Err(LocalResolveError::SymlinkBlocked);
    }
    if canon_meta.file_type().is_dir() {
        Ok(LocalTarget::Dir)
    } else if canon_meta.file_type().is_file() {
        Ok(LocalTarget::File(canonical))
    } else {
        Err(LocalResolveError::NotAFile)
    }
}

fn local_resolve_error_detail(err: LocalResolveError) -> String {
    match err {
        LocalResolveError::UncBlocked => "Blocked UNC or device path".to_string(),
        LocalResolveError::SymlinkBlocked => "Symlink or reparse point blocked".to_string(),
        LocalResolveError::OutsideWorkspace => "Target path escapes workspace root".to_string(),
        LocalResolveError::NotFound => "Target file not found".to_string(),
        LocalResolveError::NotAFile => "Target is not a regular file".to_string(),
        LocalResolveError::Io(e) => format!("Cannot access target: {e}"),
    }
}

fn check_link(
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
    current_anchors: &HashSet<String>,
    line: usize,
    raw_url: &str,
) {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        ctx.links_checked += 1;
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            raw_url,
            "Empty link target",
        );
        return;
    }

    let lower = trimmed.to_ascii_lowercase();
    if is_external_link_scheme(&lower) {
        ctx.external_skipped += 1;
        return;
    }

    ctx.links_checked += 1;

    if is_blocked_scheme(&lower) {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "Unsafe or blocked URL scheme",
        );
        return;
    }

    if protocol::is_unc_path_str(trimmed) {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "Blocked UNC or device path",
        );
        return;
    }

    if let Some(frag) = trimmed.strip_prefix('#') {
        if frag.trim().is_empty() {
            return;
        }
        if !anchor_matches(current_anchors, frag) {
            ctx.push_finding(
                AuditKind::MissingAnchor,
                source,
                line,
                trimmed,
                format!("Heading anchor #{frag} not found in current document"),
            );
        }
        return;
    }

    let (raw_path_and_query, frag_opt) = match trimmed.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (trimmed, None),
    };
    let raw_path = raw_path_and_query
        .split_once('?')
        .map_or(raw_path_and_query, |(p, _)| p);

    let Ok(decoded_cow) = percent_decode_str(raw_path).decode_utf8() else {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "Invalid percent-encoding in link path",
        );
        return;
    };
    let decoded = decoded_cow.as_ref();

    if decoded.contains('\0') {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "Invalid null byte in link path",
        );
        return;
    }

    if protocol::is_unc_path_str(decoded) {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "Blocked UNC or device path",
        );
        return;
    }

    if let Some(colon_idx) = decoded.find(':') {
        let is_drive = colon_idx == 1 && decoded.as_bytes()[0].is_ascii_alphabetic();
        if !is_drive || decoded[2..].contains(':') {
            let detail = if decoded[..colon_idx]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
                && decoded[colon_idx..].starts_with("://")
            {
                "Unsafe or blocked URL scheme"
            } else {
                "Blocked colon, scheme, or alternate data stream"
            };
            ctx.push_finding(AuditKind::BrokenFileLink, source, line, trimmed, detail);
            return;
        }
    }

    let Some(effective_doc_dir) = doc_dir.or(ctx.doc_dir) else {
        ctx.push_finding(
            AuditKind::BrokenFileLink,
            source,
            line,
            trimmed,
            "No document directory to resolve relative link",
        );
        return;
    };

    let candidate = if has_windows_drive_prefix(decoded) {
        util::lexical_normalize_path(&PathBuf::from(decoded))
    } else if let Some(stripped) = decoded.strip_prefix('/') {
        let base = ctx.git_root.unwrap_or(effective_doc_dir);
        normalize_join(base, stripped)
    } else {
        normalize_join(effective_doc_dir, decoded)
    };

    let resolved = match resolve_safe_local_target(&candidate, effective_doc_dir, ctx.git_root) {
        Ok(target) => target,
        Err(err) => {
            ctx.push_finding(
                AuditKind::BrokenFileLink,
                source,
                line,
                trimmed,
                local_resolve_error_detail(err),
            );
            return;
        }
    };

    let Some(frag) = frag_opt.filter(|f| !f.trim().is_empty()) else {
        return;
    };

    match resolved {
        LocalTarget::Dir => {
            ctx.push_finding(
                AuditKind::MissingAnchor,
                source,
                line,
                trimmed,
                "Directory links do not support heading anchors",
            );
        }
        LocalTarget::File(canon_file) => {
            if !protocol::is_markdown_path(&canon_file) {
                return;
            }
            if let Some(target_anchors) = ctx.load_target_anchors(&canon_file) {
                if !anchor_matches(&target_anchors, frag) {
                    ctx.push_finding(
                        AuditKind::MissingAnchor,
                        source,
                        line,
                        trimmed,
                        format!("Heading anchor #{frag} not found in target file"),
                    );
                }
            }
        }
    }
}

fn image_path_to_mdfile_uri(decoded: &str) -> Result<String, &'static str> {
    if decoded.is_empty() {
        return Err("Empty image path");
    }
    if decoded.contains('\0') {
        return Err("Invalid null byte in image path");
    }
    if protocol::is_unc_path_str(decoded) || decoded.starts_with('\\') {
        return Err("Blocked UNC or device path");
    }
    if decoded.contains(':') {
        return Err("Blocked scheme, drive prefix, or alternate data stream");
    }

    let slash_norm = decoded.replace('\\', "/");
    if let Some(rest) = slash_norm.strip_prefix('/') {
        let mut parts: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err("Image path escapes workspace root");
                    }
                }
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            return Err("Empty image path");
        }
        let normalized = parts.join("/");
        let encoded = utf8_percent_encode(&normalized, MDFILE_PATH_ENCODE_SET).to_string();
        Ok(format!("/root/{encoded}"))
    } else {
        let mut up: usize = 0;
        let mut parts: Vec<&str> = Vec::new();
        for seg in slash_norm.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        up += 1;
                    }
                }
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            return Err("Empty image path");
        }
        let normalized = parts.join("/");
        let encoded = utf8_percent_encode(&normalized, MDFILE_PATH_ENCODE_SET).to_string();
        if up == 0 {
            Ok(format!("/rel/{encoded}"))
        } else {
            Ok(format!("/up/{up}/{encoded}"))
        }
    }
}

fn describe_forbidden_image(
    decoded: &str,
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> String {
    let ext = Path::new(decoded).extension().and_then(|s| s.to_str());
    if ext.is_none_or(|e| protocol::mime_for_extension(e).is_none()) {
        return "Unsupported or blocked image extension".to_string();
    }

    // Best-effort check to distinguish symlink/reparse point from workspace escape.
    let candidate = if let Some(rest) = uri_path.strip_prefix("/rel/") {
        let rel = percent_decode_str(rest).decode_utf8_lossy();
        Some(normalize_join(doc_dir, &rel))
    } else if let Some(rest) = uri_path.strip_prefix("/root/") {
        let rel = percent_decode_str(rest).decode_utf8_lossy();
        Some(normalize_join(git_root.unwrap_or(doc_dir), &rel))
    } else if let Some(rest) = uri_path.strip_prefix("/up/") {
        rest.split_once('/').and_then(|(levels_str, tail)| {
            let levels = levels_str.parse::<usize>().ok()?;
            if !(1..=64).contains(&levels) {
                return None;
            }
            let mut base = doc_dir.to_path_buf();
            for _ in 0..levels {
                if !base.pop() {
                    return None;
                }
            }
            let rel = percent_decode_str(tail).decode_utf8_lossy();
            Some(normalize_join(&base, &rel))
        })
    } else {
        None
    };

    if let Some(cand) = candidate {
        if protocol::is_unc_path_str(&cand.to_string_lossy()) || util::symlink_targets_unc(&cand) {
            return "Blocked UNC or device path".to_string();
        }
        let lex_root = lexical_allowed_root(doc_dir, git_root);
        let norm_cand = util::lexical_normalize_path(&cand);
        if !norm_cand.starts_with(&lex_root) {
            return "Image path escapes workspace root".to_string();
        }
        if std::fs::symlink_metadata(&cand)
            .is_ok_and(|m| util::is_symlink_or_reparse_path(&cand, &m))
        {
            return "Symlink or reparse point blocked".to_string();
        }
        if util::has_relative_symlink_component(&lex_root, &cand)
            || util::has_relative_symlink_component(&lex_root, &norm_cand)
        {
            return "Symlink or reparse point blocked".to_string();
        }
    }

    "Image path forbidden or outside workspace".to_string()
}

fn check_image(
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
    line: usize,
    raw_src: &str,
) {
    let trimmed = raw_src.trim();
    if trimmed.is_empty() {
        ctx.images_checked += 1;
        ctx.push_finding(
            AuditKind::MissingImage,
            source,
            line,
            raw_src,
            "Empty image source",
        );
        return;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        ctx.external_skipped += 1;
        return;
    }
    if lower.starts_with("data:") {
        return;
    }

    ctx.images_checked += 1;

    if is_blocked_scheme(&lower) {
        ctx.push_finding(
            AuditKind::MissingImage,
            source,
            line,
            trimmed,
            "Unsafe or blocked URL scheme",
        );
        return;
    }

    if protocol::is_unc_path_str(trimmed) || trimmed.starts_with('\\') {
        ctx.push_finding(
            AuditKind::MissingImage,
            source,
            line,
            trimmed,
            "Blocked UNC or device path",
        );
        return;
    }

    let path_only = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let Ok(decoded_cow) = percent_decode_str(path_only).decode_utf8() else {
        ctx.push_finding(
            AuditKind::MissingImage,
            source,
            line,
            trimmed,
            "Invalid percent-encoding in image path",
        );
        return;
    };
    let decoded = decoded_cow.as_ref();

    let uri_path = match image_path_to_mdfile_uri(decoded) {
        Ok(u) => u,
        Err(reason) => {
            ctx.push_finding(AuditKind::MissingImage, source, line, trimmed, reason);
            return;
        }
    };

    let Some(effective_doc_dir) = doc_dir.or(ctx.doc_dir) else {
        ctx.push_finding(
            AuditKind::MissingImage,
            source,
            line,
            trimmed,
            "No document directory to resolve local image",
        );
        return;
    };

    match protocol::resolve_mdfile_meta(&uri_path, effective_doc_dir, ctx.git_root) {
        Ok(_) => {}
        Err(ProtocolError::NotFound) => {
            ctx.push_finding(
                AuditKind::MissingImage,
                source,
                line,
                trimmed,
                "Image file not found",
            );
        }
        Err(ProtocolError::Forbidden) => {
            let detail =
                describe_forbidden_image(decoded, &uri_path, effective_doc_dir, ctx.git_root);
            ctx.push_finding(AuditKind::MissingImage, source, line, trimmed, detail);
        }
        Err(ProtocolError::PayloadTooLarge) => {
            ctx.push_finding(
                AuditKind::MissingImage,
                source,
                line,
                trimmed,
                "Image file exceeds size limit",
            );
        }
        Err(ProtocolError::Io(e)) => {
            ctx.push_finding(
                AuditKind::MissingImage,
                source,
                line,
                trimmed,
                format!("Cannot access image: {e}"),
            );
        }
    }
}

struct HtmlImgRef<'a> {
    src: Cow<'a, str>,
    line_offset: usize,
}

fn decode_basic_html_entities(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }
    Cow::Owned(
        raw.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">"),
    )
}

/// Bounded linear-time scanner for `<img ... src="...">` inside raw HTML blocks/inlines.
/// Zero regex; skips HTML comments; guarantees UTF-8 char-boundary slices because every
/// delimiter is ASCII (`0x00..=0x7F`).
fn extract_html_img_srcs(html: &str) -> Vec<HtmlImgRef<'_>> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line_offset = 0usize;
    let mut out = Vec::new();

    while i < len {
        if bytes[i] == b'\n' {
            line_offset += 1;
            i += 1;
            continue;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }

        // Skip HTML comments `<!-- ... -->`.
        if bytes[i..].starts_with(b"<!--") {
            i += 4;
            while i < len {
                if bytes[i] == b'\n' {
                    line_offset += 1;
                    i += 1;
                } else if bytes[i..].starts_with(b"-->") {
                    i += 3;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        // Match `<img` followed by whitespace, `/`, `>`, or EOF.
        let is_img_tag = i + 4 <= len
            && bytes[i + 1..i + 4].eq_ignore_ascii_case(b"img")
            && (i + 4 == len
                || bytes[i + 4].is_ascii_whitespace()
                || bytes[i + 4] == b'/'
                || bytes[i + 4] == b'>');
        if !is_img_tag {
            i += 1;
            continue;
        }

        let tag_line_offset = line_offset;
        let mut recorded_src = false;
        i += 4;

        while i < len {
            while i < len && bytes[i].is_ascii_whitespace() {
                if bytes[i] == b'\n' {
                    line_offset += 1;
                }
                i += 1;
            }
            if i >= len {
                break;
            }
            if bytes[i] == b'>' {
                i += 1;
                break;
            }
            if bytes[i] == b'/' {
                i += 1;
                continue;
            }

            let name_start = i;
            while i < len
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'='
                && bytes[i] != b'>'
                && bytes[i] != b'/'
            {
                i += 1;
            }
            let name_end = i;

            while i < len && bytes[i].is_ascii_whitespace() {
                if bytes[i] == b'\n' {
                    line_offset += 1;
                }
                i += 1;
            }

            if i >= len || bytes[i] != b'=' {
                if name_end == name_start && i < len {
                    i += 1;
                }
                continue;
            }
            i += 1; // consume '='

            while i < len && bytes[i].is_ascii_whitespace() {
                if bytes[i] == b'\n' {
                    line_offset += 1;
                }
                i += 1;
            }

            let (val_start, val_end) = if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let vs = i;
                while i < len && bytes[i] != quote {
                    if bytes[i] == b'\n' {
                        line_offset += 1;
                    }
                    i += 1;
                }
                let ve = i;
                if i < len && bytes[i] == quote {
                    i += 1;
                }
                (vs, ve)
            } else {
                let vs = i;
                while i < len
                    && !bytes[i].is_ascii_whitespace()
                    && bytes[i] != b'>'
                    && !(bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'>')
                {
                    i += 1;
                }
                (vs, i)
            };

            if !recorded_src && html[name_start..name_end].eq_ignore_ascii_case("src") {
                recorded_src = true;
                out.push(HtmlImgRef {
                    src: decode_basic_html_entities(&html[val_start..val_end]),
                    line_offset: tag_line_offset,
                });
            }
        }
    }

    out
}

/// Bounded linear-time scanner for `[[Target]]`, `[[Target|Label]]`, `[[Target#Heading]]`,
/// and `[[Target.md]]` inside a Comrak `NodeValue::Text` node (mirrors
/// `src/markdown.rs::split_wikilink_segments`).
fn extract_wikilinks(text: &str) -> Vec<&str> {
    if !text.contains("[[") {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut cached_close: Option<usize> = None;

    while i + 1 < bytes.len() {
        if bytes[i] == b'[' && bytes[i + 1] == b'[' {
            let prev_is_bang = i > 0 && bytes[i - 1] == b'!';
            if !prev_is_bang {
                if cached_close.is_none_or(|c| c < i + 2) {
                    cached_close = text[i + 2..].find("]]").map(|rel| i + 2 + rel);
                }
                let Some(close_pos) = cached_close else {
                    break;
                };
                let inner = &text[i + 2..close_pos];
                if !inner.is_empty()
                    && !inner.contains('[')
                    && !inner.contains(']')
                    && !inner.contains('\n')
                    && !inner.contains('\r')
                {
                    let raw_target = match inner.split_once('|') {
                        Some((t, _)) => t.trim(),
                        None => inner.trim(),
                    };
                    if !raw_target.is_empty() {
                        out.push(raw_target);
                    }
                    i = close_pos + 2;
                    cached_close = None;
                    continue;
                }
                if let Some(next_open_rel) = text[i + 1..close_pos].rfind("[[") {
                    i = i + 1 + next_open_rel;
                } else {
                    i = close_pos + 2;
                    cached_close = None;
                }
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    out
}

fn check_wikilink(
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
    current_anchors: &HashSet<String>,
    line: usize,
    raw_target: &str,
) {
    let display = format!("[[{raw_target}]]");
    let (file_part, frag_part) = match raw_target.split_once('#') {
        Some((f, h)) => (f.trim(), Some(h.trim())),
        None => (raw_target.trim(), None),
    };

    // Match `markdown.rs::encode_wikilink_href`: empty `file_part` is not rendered as a wikilink.
    if file_part.is_empty() {
        let _ = current_anchors;
        return;
    }

    ctx.links_checked += 1;

    if protocol::is_unc_path_str(file_part)
        || file_part.contains(':')
        || file_part.chars().any(|c| c.is_control())
    {
        ctx.push_finding(
            AuditKind::BrokenWikilink,
            source,
            line,
            &display,
            "Unsafe or invalid wiki-link target",
        );
        return;
    }

    let normalized_file = file_part.replace('\\', "/");
    let lower = normalized_file.to_ascii_lowercase();
    let target_rel = if lower.ends_with(".md")
        || lower.ends_with(".markdown")
        || lower.ends_with(".mdown")
        || lower.ends_with(".mkd")
    {
        normalized_file
    } else {
        format!("{normalized_file}.md")
    };

    let Some(effective_doc_dir) = doc_dir.or(ctx.doc_dir) else {
        ctx.push_finding(
            AuditKind::BrokenWikilink,
            source,
            line,
            &display,
            "No document directory to resolve wiki-link",
        );
        return;
    };

    let mut bases: Vec<&Path> = Vec::with_capacity(2);
    if let Some(stripped) = target_rel.strip_prefix('/') {
        let root_base = ctx.git_root.unwrap_or(effective_doc_dir);
        let cand = normalize_join(root_base, stripped);
        check_wikilink_candidate(
            ctx,
            source,
            effective_doc_dir,
            line,
            &display,
            &cand,
            frag_part,
        );
        return;
    }

    bases.push(effective_doc_dir);
    if let Some(root) = ctx.git_root {
        if !util::paths_equal(
            &util::strip_verbatim(root),
            &util::strip_verbatim(effective_doc_dir),
        ) {
            bases.push(root);
        }
    }

    let mut last_err: Option<LocalResolveError> = None;
    let mut found_file: Option<PathBuf> = None;
    for base in bases {
        let cand = normalize_join(base, &target_rel);
        match resolve_safe_local_target(&cand, effective_doc_dir, ctx.git_root) {
            Ok(LocalTarget::File(canon)) => {
                found_file = Some(canon);
                break;
            }
            Ok(LocalTarget::Dir) => {
                last_err = Some(LocalResolveError::NotAFile);
            }
            Err(LocalResolveError::NotFound) => {
                if last_err.is_none() {
                    last_err = Some(LocalResolveError::NotFound);
                }
            }
            Err(e) => {
                last_err = Some(e);
                break;
            }
        }
    }

    let Some(canon_file) = found_file else {
        let detail = match last_err.unwrap_or(LocalResolveError::NotFound) {
            LocalResolveError::NotFound => format!("Wiki-link target '{target_rel}' not found"),
            other => local_resolve_error_detail(other),
        };
        ctx.push_finding(AuditKind::BrokenWikilink, source, line, &display, detail);
        return;
    };

    check_wikilink_anchor(ctx, source, line, &display, &canon_file, frag_part);
}

fn check_wikilink_candidate(
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    effective_doc_dir: &Path,
    line: usize,
    display: &str,
    cand: &Path,
    frag_part: Option<&str>,
) {
    match resolve_safe_local_target(cand, effective_doc_dir, ctx.git_root) {
        Ok(LocalTarget::File(canon_file)) => {
            check_wikilink_anchor(ctx, source, line, display, &canon_file, frag_part);
        }
        Ok(LocalTarget::Dir) => {
            ctx.push_finding(
                AuditKind::BrokenWikilink,
                source,
                line,
                display,
                "Wiki-link target is a directory",
            );
        }
        Err(err) => {
            ctx.push_finding(
                AuditKind::BrokenWikilink,
                source,
                line,
                display,
                local_resolve_error_detail(err),
            );
        }
    }
}

fn check_wikilink_anchor(
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    line: usize,
    display: &str,
    canon_file: &Path,
    frag_part: Option<&str>,
) {
    let Some(frag) = frag_part.filter(|h| !h.is_empty()) else {
        return;
    };
    if let Some(anchors) = ctx.load_target_anchors(canon_file) {
        if !wikilink_anchor_matches(&anchors, frag) {
            ctx.push_finding(
                AuditKind::BrokenWikilink,
                source,
                line,
                display,
                format!("Heading anchor #{frag} not found in wiki-link target"),
            );
        }
    }
}

fn walk_ast<'a>(
    node: &'a AstNode<'a>,
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
    current_anchors: &HashSet<String>,
) {
    if ctx.truncated {
        return;
    }

    let data = node.data.borrow();
    let line = data.sourcepos.start.line.max(1);
    match &data.value {
        NodeValue::CodeBlock(_)
        | NodeValue::Code(_)
        | NodeValue::FrontMatter(_)
        | NodeValue::Math(_) => {
            return;
        }
        NodeValue::Link(link) => {
            let url = link.url.clone();
            drop(data);
            check_link(ctx, source, doc_dir, current_anchors, line, &url);
            // Still descend so nested images like `[![alt](img.png)](https://example.com)` are audited,
            // while skipping wikilinks inside links via `inside_link` check on children.
            for child in node.children() {
                walk_ast_skip_wikilinks(child, ctx, source, doc_dir);
            }
            return;
        }
        NodeValue::Image(link) => {
            let url = link.url.clone();
            drop(data);
            check_image(ctx, source, doc_dir, line, &url);
            return;
        }
        NodeValue::HtmlBlock(hb) => {
            let literal = hb.literal.clone();
            drop(data);
            for img in extract_html_img_srcs(&literal) {
                if ctx.truncated {
                    return;
                }
                check_image(
                    ctx,
                    source,
                    doc_dir,
                    line.saturating_add(img.line_offset),
                    img.src.as_ref(),
                );
            }
            return;
        }
        NodeValue::HtmlInline(hi) => {
            let literal = hi.clone();
            drop(data);
            for img in extract_html_img_srcs(&literal) {
                if ctx.truncated {
                    return;
                }
                check_image(
                    ctx,
                    source,
                    doc_dir,
                    line.saturating_add(img.line_offset),
                    img.src.as_ref(),
                );
            }
            return;
        }
        NodeValue::Text(t) => {
            if ctx.enable_wikilinks && t.contains("[[") {
                let text = t.to_string();
                drop(data);
                for raw_target in extract_wikilinks(&text) {
                    if ctx.truncated {
                        return;
                    }
                    check_wikilink(ctx, source, doc_dir, current_anchors, line, raw_target);
                }
            }
            return;
        }
        _ => {}
    }
    drop(data);

    for child in node.children() {
        walk_ast(child, ctx, source, doc_dir, current_anchors);
        if ctx.truncated {
            return;
        }
    }
}

fn walk_ast_skip_wikilinks<'a>(
    node: &'a AstNode<'a>,
    ctx: &mut AuditContext<'_>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
) {
    if ctx.truncated {
        return;
    }
    let data = node.data.borrow();
    let line = data.sourcepos.start.line.max(1);
    match &data.value {
        NodeValue::CodeBlock(_)
        | NodeValue::Code(_)
        | NodeValue::FrontMatter(_)
        | NodeValue::Math(_)
        | NodeValue::Text(_) => return,
        NodeValue::Image(link) => {
            let url = link.url.clone();
            drop(data);
            check_image(ctx, source, doc_dir, line, &url);
            return;
        }
        NodeValue::HtmlBlock(hb) => {
            let literal = hb.literal.clone();
            drop(data);
            for img in extract_html_img_srcs(&literal) {
                if ctx.truncated {
                    return;
                }
                check_image(
                    ctx,
                    source,
                    doc_dir,
                    line.saturating_add(img.line_offset),
                    img.src.as_ref(),
                );
            }
            return;
        }
        NodeValue::HtmlInline(hi) => {
            let literal = hi.clone();
            drop(data);
            for img in extract_html_img_srcs(&literal) {
                if ctx.truncated {
                    return;
                }
                check_image(
                    ctx,
                    source,
                    doc_dir,
                    line.saturating_add(img.line_offset),
                    img.src.as_ref(),
                );
            }
            return;
        }
        _ => {}
    }
    drop(data);

    for child in node.children() {
        walk_ast_skip_wikilinks(child, ctx, source, doc_dir);
        if ctx.truncated {
            return;
        }
    }
}

fn audit_single_document(
    markdown: &str,
    file_path: Option<&Path>,
    source: SourceInfo<'_>,
    doc_dir: Option<&Path>,
    ctx: &mut AuditContext<'_>,
) {
    let clean = markdown.strip_prefix('\u{FEFF}').unwrap_or(markdown);
    let options = audit_comrak_options();
    let arena = Arena::new();
    let root = parse_document(&arena, clean, &options);
    let (_entries, anchors) = extract_headings_from_root(root);

    if let Some(p) = file_path {
        let norm = util::canonical_local_path(p).unwrap_or_else(|_| util::strip_verbatim(p));
        let key = anchor_cache_key(&norm);
        ctx.cache_anchors(key, anchors.clone());
    }

    walk_ast(root, ctx, source, doc_dir, &anchors);
}

fn compute_source_labels(
    file_path: Option<&Path>,
    doc_dir: Option<&Path>,
    git_root: Option<&Path>,
) -> (String, String, String) {
    let Some(path) = file_path else {
        return (
            String::new(),
            "Untitled".to_string(),
            "Untitled".to_string(),
        );
    };
    let clean = util::strip_verbatim(path);
    let source_path = clean.to_string_lossy().into_owned();
    let source_name = clean
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| source_path.clone());
    let base = git_root.or(doc_dir).map(util::strip_verbatim);
    let source_rel_path = base
        .as_deref()
        .and_then(|b| clean.strip_prefix(b).ok())
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| source_name.clone());
    (source_path, source_rel_path, source_name)
}

/// Audits a single Markdown document buffer offline for broken links, missing `#anchor`s,
/// broken `[[wiki-links]]`, and missing local images.
pub fn audit_document_text(
    markdown: &str,
    file_path: Option<&Path>,
    doc_dir: Option<&Path>,
    git_root: Option<&Path>,
    enable_wikilinks: bool,
) -> AuditReport {
    let effective_doc_dir = doc_dir.or_else(|| file_path.and_then(Path::parent));
    let (source_path, source_rel_path, source_name) =
        compute_source_labels(file_path, effective_doc_dir, git_root);
    let source = SourceInfo {
        path: &source_path,
        rel_path: &source_rel_path,
        name: &source_name,
    };
    let active_file = file_path.map(|p| (p, markdown));
    let mut ctx = AuditContext::new(effective_doc_dir, git_root, enable_wikilinks, active_file);

    audit_single_document(markdown, file_path, source, effective_doc_dir, &mut ctx);

    AuditReport {
        scope: AuditScope::CurrentFile,
        files_scanned: 1,
        links_checked: ctx.links_checked,
        images_checked: ctx.images_checked,
        external_skipped: ctx.external_skipped,
        truncated: ctx.truncated,
        findings: ctx.findings,
    }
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

/// Audits all Markdown files in a workspace offline with cooperative cancellation.
/// If `active_file` is provided, its in-memory text is used instead of reading from disk
/// so unsaved edits are reflected accurately.
pub fn audit_workspace_cancellable(
    doc_dir: &Path,
    git_root: Option<&Path>,
    active_file: Option<(&Path, &str)>,
    enable_wikilinks: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<AuditReport> {
    if is_cancelled() {
        return None;
    }

    let tree = workspace::scan_workspace_cancellable(doc_dir, git_root, is_cancelled)?;
    let mut file_list = Vec::new();
    collect_workspace_files(&tree.nodes, &mut file_list);

    let mut ctx = AuditContext::new(Some(doc_dir), git_root, enable_wikilinks, active_file);
    let mut files_scanned = 0usize;

    let active_clean = active_file.map(|(p, text)| {
        let norm = util::canonical_local_path(p).unwrap_or_else(|_| util::strip_verbatim(p));
        (norm, text)
    });

    for (path, rel_path, name) in file_list {
        if is_cancelled() {
            return None;
        }
        if ctx.truncated {
            break;
        }

        let clean_path = util::strip_verbatim(&path);
        let canon_for_match =
            util::canonical_local_path(&path).unwrap_or_else(|_| clean_path.clone());
        let text = if let Some((ref active_path, active_text)) = active_clean {
            if util::paths_equal(&canon_for_match, active_path) {
                Some(active_text.to_string())
            } else {
                read_audit_file(&path)
            }
        } else {
            read_audit_file(&path)
        };
        let Some(content) = text else {
            continue;
        };

        let source_path = clean_path.to_string_lossy().into_owned();
        let source = SourceInfo {
            path: &source_path,
            rel_path: &rel_path,
            name: &name,
        };
        let file_dir = path.parent().or(Some(doc_dir));
        audit_single_document(&content, Some(&clean_path), source, file_dir, &mut ctx);
        files_scanned += 1;
    }

    Some(AuditReport {
        scope: AuditScope::Workspace,
        files_scanned,
        links_checked: ctx.links_checked,
        images_checked: ctx.images_checked,
        external_skipped: ctx.external_skipped,
        truncated: ctx.truncated,
        findings: ctx.findings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_bytes(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn test_extract_heading_entries_matches_comrak_anchorizer() {
        let md = "\u{FEFF}# Overview\n\n## Section\n\n### `Code` Title\n\n#### Section\n\n##### Deep Level\n\n###### Deepest $x^2$\n";
        let entries = extract_heading_entries(md);
        let anchors = extract_heading_anchors(md);

        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].level, 1);
        assert_eq!(entries[0].id, "overview");
        assert_eq!(entries[1].id, "section");
        assert_eq!(entries[2].id, "code-title");
        assert_eq!(entries[3].id, "section-1");
        assert_eq!(entries[4].level, 5);
        assert_eq!(entries[4].id, "deep-level");
        assert_eq!(entries[5].level, 6);
        assert!(anchors.contains("section"));
        assert!(anchors.contains("section-1"));
        assert!(anchors.contains("deep-level"));
        assert!(anchors.contains(&entries[5].id));
    }

    #[test]
    fn test_relative_root_percent_encoded_and_missing_links() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_bytes(&root.join(".git").join("HEAD"), b"ref: refs/heads/main");
        let doc = root.join("docs").join("index.md");
        write_bytes(&root.join("docs").join("my guide.md"), b"# My Guide\n");
        write_bytes(&root.join("LICENSE"), b"MIT");

        let md = "\
[Valid space](my%20guide.md)
[Valid root](/LICENSE)
[Valid anchor](my%20guide.md#my-guide)
[Missing file](nope.md)
[Missing cross anchor](my%20guide.md#does-not-exist)
[Bad root](/missing.md)
[Empty]()
";
        let report = audit_document_text(md, Some(&doc), doc.parent(), Some(root), false);
        assert_eq!(report.scope, AuditScope::CurrentFile);
        assert_eq!(report.files_scanned, 1);
        assert_eq!(report.links_checked, 7);
        assert_eq!(report.findings.len(), 4);

        assert_eq!(report.findings[0].kind, AuditKind::BrokenFileLink);
        assert_eq!(report.findings[0].line, 4);
        assert_eq!(report.findings[0].target, "nope.md");

        assert_eq!(report.findings[1].kind, AuditKind::MissingAnchor);
        assert_eq!(report.findings[1].line, 5);
        assert_eq!(report.findings[1].target, "my%20guide.md#does-not-exist");

        assert_eq!(report.findings[2].kind, AuditKind::BrokenFileLink);
        assert_eq!(report.findings[2].line, 6);

        assert_eq!(report.findings[3].kind, AuditKind::BrokenFileLink);
        assert_eq!(report.findings[3].line, 7);
    }

    #[test]
    fn test_duplicate_and_user_content_anchors() {
        let md = "\
# Sec

## Sec

[First](#sec)
[Second](#sec-1)
[Prefixed](#user-content-sec-1)
[Missing](#sec-2)
[Top](#)
";
        let report = audit_document_text(md, None, None, None, false);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, AuditKind::MissingAnchor);
        assert_eq!(report.findings[0].target, "#sec-2");
        assert_eq!(report.findings[0].line, 8);
    }

    #[test]
    fn test_wikilinks_enabled_vs_disabled() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let guide = root.join("Guide.md");
        write_bytes(&guide, b"# Guide\n\n## Install Steps\n");
        let doc = root.join("Home.md");
        let md = "\
[[Guide]]
[[Guide|Read the guide]]
[[Guide#Install Steps]]
[[Guide.md#install-steps]]
[[Missing]]
[[Guide#Nope]]
![[NotAWikilink]]
";
        let disabled = audit_document_text(md, Some(&doc), Some(root), None, false);
        assert!(disabled.findings.is_empty());
        assert_eq!(disabled.links_checked, 0);

        let enabled = audit_document_text(md, Some(&doc), Some(root), None, true);
        assert_eq!(enabled.links_checked, 6);
        assert_eq!(enabled.findings.len(), 2);
        assert_eq!(enabled.findings[0].kind, AuditKind::BrokenWikilink);
        assert_eq!(enabled.findings[0].target, "[[Missing]]");
        assert_eq!(enabled.findings[0].line, 5);
        assert_eq!(enabled.findings[1].kind, AuditKind::BrokenWikilink);
        assert_eq!(enabled.findings[1].target, "[[Guide#Nope]]");
        assert_eq!(enabled.findings[1].line, 6);
    }

    #[test]
    fn test_images_and_raw_html_img_with_line_offsets() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_bytes(&root.join(".git").join("HEAD"), b"ref: refs/heads/main");
        write_bytes(&root.join("root.png"), b"\x89PNG");
        write_bytes(&root.join("up.png"), b"\x89PNG");
        write_bytes(&root.join("docs").join("local.png"), b"\x89PNG");
        write_bytes(&root.join("docs").join("note.txt"), b"not an image");

        let doc = root.join("docs").join("page.md");
        let md = "\
![ok](local.png)
![up](../up.png)
![root](/root.png)
![missing](absent.png)
![badext](note.txt)
![remote](https://example.com/a.png)
![data](data:image/png;base64,AAAA)

<div>
  <!-- <img src=\"commented-out.png\"> -->
  <img data-src=\"ignored.png\"
       src=\"html-missing.png\" alt=\"x\">
  <img src='local.png'>
</div>

Inline <img src=\"inline-bad.png\"> here.
";
        let report = audit_document_text(md, Some(&doc), doc.parent(), Some(root), false);
        assert_eq!(report.external_skipped, 1);
        assert_eq!(report.findings.len(), 4);

        assert_eq!(report.findings[0].kind, AuditKind::MissingImage);
        assert_eq!(report.findings[0].target, "absent.png");
        assert_eq!(report.findings[0].line, 4);

        assert_eq!(report.findings[1].kind, AuditKind::MissingImage);
        assert_eq!(report.findings[1].target, "note.txt");
        assert_eq!(report.findings[1].line, 5);
        assert!(report.findings[1].detail.contains("extension"));

        assert_eq!(report.findings[2].kind, AuditKind::MissingImage);
        assert_eq!(report.findings[2].target, "html-missing.png");
        assert_eq!(report.findings[2].line, 11);

        assert_eq!(report.findings[3].kind, AuditKind::MissingImage);
        assert_eq!(report.findings[3].target, "inline-bad.png");
        assert_eq!(report.findings[3].line, 16);
    }

    #[test]
    fn test_ignores_code_blocks_inline_code_and_frontmatter() {
        let md = "\
---
title: \"[bad](missing.md) [[Nope]] ![x](y.png)\"
---

Use `[ignored](missing.md)`, `[[NoWiki]]`, and `![img](gone.png)`.

```markdown
[fenced](missing.md)
[[FencedWiki]]
![fenced](gone.png)
<img src=\"fenced.png\">
```

    [indented](missing.md)
    [[IndentedWiki]]
";
        let report = audit_document_text(md, None, None, None, true);
        assert!(report.findings.is_empty());
        assert_eq!(report.links_checked, 0);
        assert_eq!(report.images_checked, 0);
    }

    #[test]
    fn test_external_schemes_skipped_never_fetched() {
        let md = "\
[HTTPS](https://example.invalid/page)
[HTTP](http://example.invalid/page)
[Mail](mailto:user@example.invalid)
[Tel](tel:+15551234567)
![Remote](https://example.invalid/img.png)
![InsecureRemote](http://example.invalid/img.png)
";
        let report = audit_document_text(md, None, None, None, true);
        assert!(report.findings.is_empty());
        assert_eq!(report.external_skipped, 6);
        assert_eq!(report.links_checked, 0);
        assert_eq!(report.images_checked, 0);
    }

    #[test]
    fn test_hostile_inputs_unc_traversal_schemes_and_bidi() {
        let dir = TempDir::new().unwrap();
        let repo = dir.path().join("repo");
        write_bytes(&repo.join(".git").join("HEAD"), b"ref: refs/heads/main");
        write_bytes(&dir.path().join("outside.md"), b"# Outside");
        write_bytes(&dir.path().join("outside.png"), b"\x89PNG");
        let doc = repo.join("doc.md");

        let md = "\
[unc](//server/share/a.md)
[dev](//./PhysicalDrive0)
[escape](../outside.md)
[js](javascript:alert(1))
[vb](vbscript:msgbox(1))
[data](data:text/html,hi)
[bidi](evil\u{202E}txt.md)
[ads](file.txt:stream)
![img_unc](//server/share/a.png)
![img_escape](../outside.png)
![img_js](javascript:alert(1))
";
        let report = audit_document_text(md, Some(&doc), Some(&repo), Some(&repo), true);
        assert_eq!(report.findings.len(), 11);
        for f in &report.findings {
            assert!(!util::contains_bidi_control(&f.target));
            assert!(!util::contains_bidi_control(&f.detail));
        }
        assert!(report.findings[0].detail.contains("UNC"));
        assert!(report.findings[1].detail.contains("UNC"));
        assert!(report.findings[2].detail.contains("escapes"));
        assert!(report.findings[3].detail.contains("scheme"));
        assert!(report.findings[9].detail.contains("escapes"));
    }

    #[cfg(unix)]
    #[test]
    fn test_unix_symlink_blocked_for_links_and_images() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_bytes(&root.join("real.md"), b"# Real\n");
        write_bytes(&root.join("real.png"), b"\x89PNG");
        std::os::unix::fs::symlink(root.join("real.md"), root.join("sym.md")).unwrap();
        std::os::unix::fs::symlink(root.join("real.png"), root.join("sym.png")).unwrap();

        let doc = root.join("doc.md");
        let md = "[sym](sym.md)\n![sym](sym.png)\n";
        let report = audit_document_text(md, Some(&doc), Some(root), Some(root), false);
        assert_eq!(report.findings.len(), 2);
        assert_eq!(report.findings[0].kind, AuditKind::BrokenFileLink);
        assert!(report.findings[0].detail.to_lowercase().contains("symlink"));
        assert_eq!(report.findings[1].kind, AuditKind::MissingImage);
        assert!(report.findings[1].detail.to_lowercase().contains("symlink"));
    }

    #[test]
    fn test_multibyte_utf8_and_hostile_wikilink_patterns() {
        let md = "\
# 日本語の見出し 🚀

[Jump](#日本語の見出し-)
[Broken](#存在しない)
[[未完成
[[[[[[nested]]]]]]
[[a]] [[b|ラベル]]
<img src=\"写真.png\">
";
        let report = audit_document_text(md, None, None, None, true);
        // Should never panic on multibyte UTF-8 or pathological bracket runs.
        assert!(report
            .findings
            .iter()
            .any(|f| f.kind == AuditKind::MissingAnchor));
        assert!(report
            .findings
            .iter()
            .any(|f| f.kind == AuditKind::BrokenWikilink));
        assert!(report
            .findings
            .iter()
            .any(|f| f.kind == AuditKind::MissingImage));
    }

    #[test]
    fn test_workspace_audit_uses_active_buffer_and_cancellation() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let a = root.join("a.md");
        let b = root.join("b.md");
        write_bytes(&a, b"# Old Heading\n");
        write_bytes(&b, b"[To New](a.md#new-heading)\n");

        // On disk `a.md` only has `# Old Heading`, so without active buffer it fails.
        let disk_report = audit_workspace_cancellable(root, None, None, true, &|| false).unwrap();
        assert_eq!(disk_report.scope, AuditScope::Workspace);
        assert_eq!(disk_report.files_scanned, 2);
        assert_eq!(disk_report.findings.len(), 1);
        assert_eq!(disk_report.findings[0].kind, AuditKind::MissingAnchor);

        // With unsaved in-memory buffer for `a.md` having `# New Heading`, cross-file link resolves!
        let mem_report =
            audit_workspace_cancellable(root, None, Some((&a, "# New Heading\n")), true, &|| false)
                .unwrap();
        assert!(mem_report.findings.is_empty());

        // Cancelled callback returns None immediately.
        let cancelled = audit_workspace_cancellable(root, None, None, true, &|| true);
        assert!(cancelled.is_none());
    }

    #[test]
    fn test_findings_truncated_at_max_audit_findings() {
        let mut md = String::new();
        for i in 0..(MAX_AUDIT_FINDINGS + 50) {
            md.push_str(&format!("[b{i}](missing_{i}.md)\n"));
        }
        let report = audit_document_text(&md, None, None, None, false);
        assert!(report.truncated);
        assert_eq!(report.findings.len(), MAX_AUDIT_FINDINGS);
    }
}
