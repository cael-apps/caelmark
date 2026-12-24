use crate::util::strip_verbatim_str;
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const MAX_MDFILE_BYTES: u64 = 50 * 1024 * 1024;

#[cfg(target_os = "windows")]
pub const MDAPP_ORIGIN: &str = "http://mdapp.localhost";
#[cfg(not(target_os = "windows"))]
pub const MDAPP_ORIGIN: &str = "mdapp://localhost";

#[cfg(target_os = "windows")]
pub const MDFILE_ORIGIN: &str = "http://mdfile.localhost";
#[cfg(not(target_os = "windows"))]
pub const MDFILE_ORIGIN: &str = "mdfile://localhost";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub path: PathBuf,
    pub fragment: Option<String>,
    pub scroll_y: Option<i32>,
}

impl HistoryEntry {
    pub fn new(path: PathBuf, fragment: Option<String>) -> Self {
        Self {
            path,
            fragment,
            scroll_y: None,
        }
    }
}

#[derive(Debug, Default)]
pub struct History {
    entries: Vec<HistoryEntry>,
    index: Option<usize>,
}

const MAX_HISTORY_ENTRIES: usize = 256;

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        if let Some(idx) = self.index {
            if let Some(cur) = self.entries.get(idx) {
                if cur.path == entry.path && cur.fragment == entry.fragment {
                    return;
                }
            }
            self.entries.truncate(idx + 1);
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            let overflow = self.entries.len() - MAX_HISTORY_ENTRIES;
            self.entries.drain(0..overflow);
        }
        self.index = Some(self.entries.len() - 1);
    }

    pub fn set_current_scroll_y(&mut self, scroll_y: Option<i32>) {
        if let Some(idx) = self.index {
            if let Some(cur) = self.entries.get_mut(idx) {
                cur.scroll_y = scroll_y;
            }
        }
    }

    pub fn go_back(&mut self) -> Option<&HistoryEntry> {
        let idx = self.index?;
        if idx == 0 {
            return None;
        }
        self.index = Some(idx - 1);
        self.entries.get(idx - 1)
    }

    pub fn go_forward(&mut self) -> Option<&HistoryEntry> {
        let idx = self.index?;
        if idx + 1 >= self.entries.len() {
            return None;
        }
        self.index = Some(idx + 1);
        self.entries.get(idx + 1)
    }

    pub fn peek_back(&self) -> Option<&HistoryEntry> {
        let idx = self.index?;
        if idx == 0 {
            return None;
        }
        self.entries.get(idx - 1)
    }

    pub fn peek_forward(&self) -> Option<&HistoryEntry> {
        let idx = self.index?;
        self.entries.get(idx + 1)
    }

    pub fn can_back(&self) -> bool {
        matches!(self.index, Some(idx) if idx > 0)
    }

    pub fn can_forward(&self) -> bool {
        matches!(self.index, Some(idx) if idx + 1 < self.entries.len())
    }

    pub fn current(&self) -> Option<&HistoryEntry> {
        self.index.and_then(|idx| self.entries.get(idx))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaResponse {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    Forbidden,
    NotFound,
    PayloadTooLarge,
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    Anchor(String),
    External(String),
    MarkdownFile {
        path: PathBuf,
        fragment: Option<String>,
    },
    OpenFile(PathBuf),
    RevealInExplorer(PathBuf),
    OpenFolder(PathBuf),
    Blocked(String),
}

pub const SAFE_OPEN_EXTENSIONS: &[&str] = &[
    "txt", "log", "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "avif", "tiff", "csv",
    "tsv", "json", "yaml", "yml", "toml", "ini", "cfg", "conf", "rst", "adoc", "tex", "mp3", "wav",
    "ogg", "mp4", "webm",
];

pub const DANGEROUS_EXTENSIONS: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "ps1",
    "ps2",
    "ps1xml",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "ws",
    "wsc",
    "sct",
    "msi",
    "msp",
    "mst",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "diagcab",
    "scr",
    "pif",
    "hta",
    "cpl",
    "lnk",
    "url",
    "website",
    "scf",
    "library-ms",
    "search-ms",
    "searchconnector-ms",
    "settingcontent-ms",
    "rdp",
    "vsto",
    "reg",
    "inf",
    "jar",
    "jnlp",
    "dll",
    "sys",
    "drv",
    "ocx",
    "chm",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "docm",
    "docb",
    "xlsm",
    "pptm",
    "dotm",
    "xltm",
    "potm",
    "vsdm",
    "vstm",
    "vssm",
    "ppsm",
    "sldm",
    "mdb",
    "mde",
    "accdb",
    "accde",
    "ade",
    "adp",
    "one",
    "onepkg",
    "appref-ms",
    "application",
    "gadget",
    "msc",
    "sh",
    "py",
    "rb",
    "pl",
    "php",
    "svg",
    "svgz",
    "html",
    "htm",
    "xhtml",
    "xml",
    "xsl",
    "xslt",
    "doc",
    "xls",
    "ppt",
    "rtf",
    "mht",
    "mhtml",
    "desktop",
    "appimage",
    "run",
    "bash",
    "zsh",
    "fish",
    "csh",
    "ksh",
    "deb",
    "rpm",
    "flatpak",
    "flatpakref",
    "snap",
    "so",
    "xll",
    "xlam",
    "ppam",
    "pyw",
    "pyz",
    "theme",
    "themepack",
    "iqy",
    "slk",
    "shs",
    "shb",
    "vsw",
    "mjs",
    "cjs",
    "xbap",
];

pub fn default_allowed_extensions() -> Vec<String> {
    SAFE_OPEN_EXTENSIONS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub fn is_dangerous_extension(ext: &str) -> bool {
    let clean = ext.trim().trim_start_matches('.');
    DANGEROUS_EXTENSIONS
        .iter()
        .any(|d| clean.eq_ignore_ascii_case(d))
}

pub fn sanitize_allowed_extensions(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        let clean = item.trim().trim_start_matches('.').to_ascii_lowercase();
        if clean.is_empty() || clean.len() > 16 {
            continue;
        }
        if !clean.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '+' || c == '-'
        }) {
            continue;
        }
        if is_dangerous_extension(&clean) {
            continue;
        }
        if !out.iter().any(|existing| existing == &clean) {
            out.push(clean);
        }
    }
    out
}

pub fn is_extension_allowed(path: &Path, open_safe_local_files: bool, allowed: &[String]) -> bool {
    if !open_safe_local_files {
        return false;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if is_dangerous_extension(ext) {
        return false;
    }
    allowed.iter().any(|a| ext.eq_ignore_ascii_case(a))
}

pub fn is_safe_open_extension(path: &Path) -> bool {
    let defaults = default_allowed_extensions();
    is_extension_allowed(path, true, &defaults)
}

pub fn find_git_root(start: &Path) -> Option<PathBuf> {
    if is_unc_path_str(&start.to_string_lossy()) || crate::util::symlink_targets_unc(start) {
        return None;
    }
    let start_dir = if std::fs::symlink_metadata(start).is_ok_and(|m| m.file_type().is_file()) {
        start.parent()?
    } else {
        start
    };
    let home = dirs::home_dir().map(|h| crate::util::strip_verbatim(&h));
    let mut cur = Some(start_dir);
    while let Some(dir) = cur {
        // Never treat a dotfiles `$HOME/.git` repository as a document workspace root,
        // which would otherwise widen `mdfile://` and workspace search across all of `$HOME`.
        if let Some(ref h) = home {
            if crate::util::paths_equal(&crate::util::strip_verbatim(dir), h) {
                break;
            }
        }
        let git_entry = dir.join(".git");
        if std::fs::symlink_metadata(&git_entry)
            .is_ok_and(|m| !crate::util::is_symlink_or_reparse_path(&git_entry, &m))
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

pub fn mime_for_extension(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "avif" => Some("image/avif"),
        "tiff" => Some("image/tiff"),
        _ => None,
    }
}

pub fn is_markdown_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "mdown" | "mkd"
    )
}

pub fn is_unc_path_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();

    // Exact Windows local verbatim drive path `\\?\C:\...` is allowed;
    // any other verbatim/device/UNC prefix (including mixed-slash `\/`, `/\`) is blocked.
    if trimmed.starts_with(r"\\?\") {
        let rest = &bytes[4..];
        let is_verbatim_drive =
            rest.len() >= 3 && rest[0].is_ascii_alphabetic() && rest[1] == b':' && rest[2] == b'\\';
        return !is_verbatim_drive;
    }

    // Any two leading slashes (\\, //, \/, /\) cover UNC shares and Win32 device prefixes.
    if bytes.len() >= 2
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && (bytes[1] == b'\\' || bytes[1] == b'/')
    {
        return true;
    }

    // NT object namespace prefix `\??\` (and slash-mixed variants).
    if bytes.len() >= 4
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && bytes[1] == b'?'
        && bytes[2] == b'?'
        && (bytes[3] == b'\\' || bytes[3] == b'/')
    {
        return true;
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(after_scheme) = lower.strip_prefix("file:") {
        let rest = after_scheme.as_bytes();
        // `file://host/...`, `file:////...`, `file://\\...`, `file:///\/...`, `file:///\\...`
        if rest.len() >= 2
            && (rest[0] == b'/' || rest[0] == b'\\')
            && (rest[1] == b'/' || rest[1] == b'\\')
        {
            let after_slashes = &rest[2..];
            if after_slashes.is_empty() || after_slashes[0] != b'/' {
                return true;
            }
            if after_slashes.len() >= 2 && (after_slashes[1] == b'/' || after_slashes[1] == b'\\') {
                return true;
            }
        }
    }
    false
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
        .map(|h| crate::util::strip_verbatim(&h));
    let mut base = start.to_path_buf();
    for _ in 0..max_levels {
        if let Some(ref home) = home_stop {
            if crate::util::paths_equal(&crate::util::strip_verbatim(&base), home) {
                break;
            }
        }
        if let Some(p) = base.parent() {
            if !p.as_os_str().is_empty() && p.parent().is_some() {
                if let Some(ref home) = home_stop {
                    if crate::util::paths_equal(&crate::util::strip_verbatim(p), home) {
                        break;
                    }
                    if let Some(home_parent) = home.parent() {
                        if crate::util::paths_equal(
                            &crate::util::strip_verbatim(p),
                            &crate::util::strip_verbatim(home_parent),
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

pub struct ResolvedMediaMeta {
    pub path: PathBuf,
    pub mime: &'static str,
    pub etag: String,
    pub len: u64,
}

fn resolve_mdfile_meta_inner(
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> Result<ResolvedMediaMeta, ProtocolError> {
    let path_only = uri_path.split(['?', '#']).next().unwrap_or(uri_path);

    let (base, encoded_tail): (Cow<'_, Path>, &str) =
        if let Some(rest) = path_only.strip_prefix("/rel/") {
            (Cow::Borrowed(doc_dir), rest)
        } else if let Some(rest) = path_only.strip_prefix("/root/") {
            (Cow::Borrowed(git_root.unwrap_or(doc_dir)), rest)
        } else if let Some(rest) = path_only.strip_prefix("/up/") {
            let Some((levels_str, tail)) = rest.split_once('/') else {
                return Err(ProtocolError::Forbidden);
            };
            if levels_str.is_empty() || !levels_str.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ProtocolError::Forbidden);
            }
            let levels = levels_str
                .parse::<usize>()
                .map_err(|_| ProtocolError::Forbidden)?;
            if !(1..=64).contains(&levels) {
                return Err(ProtocolError::Forbidden);
            }
            let mut ascended = doc_dir.to_path_buf();
            for _ in 0..levels {
                if !ascended.pop() {
                    return Err(ProtocolError::Forbidden);
                }
            }
            (Cow::Owned(ascended), tail)
        } else {
            return Err(ProtocolError::Forbidden);
        };

    let decoded = percent_decode_str(encoded_tail)
        .decode_utf8()
        .map_err(|_| ProtocolError::Forbidden)?
        .into_owned();

    if decoded.contains('\0')
        || decoded.is_empty()
        || decoded.contains(':')
        || is_unc_path_str(&decoded)
        || decoded.starts_with('/')
        || decoded.starts_with('\\')
        || has_windows_drive_prefix(&decoded)
    {
        return Err(ProtocolError::Forbidden);
    }

    let candidate = normalize_join(&base, &decoded);

    if is_unc_path_str(&candidate.to_string_lossy())
        || crate::util::symlink_targets_unc(&candidate)
        || crate::util::has_relative_symlink_component(&base, &candidate)
    {
        return Err(ProtocolError::Forbidden);
    }

    // Check extension before disk access so non-media files are always Forbidden.
    let ext = candidate
        .extension()
        .and_then(|s| s.to_str())
        .ok_or(ProtocolError::Forbidden)?;
    let _ = mime_for_extension(ext).ok_or(ProtocolError::Forbidden)?;

    // Reject symlinks/reparse points BEFORE canonicalize() so an untrusted repo cannot
    // trigger outbound SMB/NTLM handshakes or alias non-image files (e.g. `logo.png -> ../.env`).
    let pre_meta = match std::fs::symlink_metadata(&candidate) {
        Ok(meta) => {
            if crate::util::is_symlink_or_reparse_path(&candidate, &meta)
                || !meta.file_type().is_file()
            {
                return Err(ProtocolError::Forbidden);
            }
            meta
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ProtocolError::NotFound),
        Err(e) => return Err(ProtocolError::Io(e.to_string())),
    };

    let canonical = match std::fs::canonicalize(&candidate) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ProtocolError::NotFound),
        Err(e) => return Err(ProtocolError::Io(e.to_string())),
    };

    if is_unc_path_str(&canonical.to_string_lossy()) {
        return Err(ProtocolError::Forbidden);
    }

    // Re-validate extension after canonicalization to ensure the resolved target is media.
    let canon_ext = canonical
        .extension()
        .and_then(|s| s.to_str())
        .ok_or(ProtocolError::Forbidden)?;
    let mime = mime_for_extension(canon_ext).ok_or(ProtocolError::Forbidden)?;

    let allowed_root = if let Some(root) = git_root {
        std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
    } else {
        let canon_doc_dir =
            std::fs::canonicalize(doc_dir).unwrap_or_else(|_| doc_dir.to_path_buf());
        ascend_without_root(&canon_doc_dir, 2)
    };
    if !canonical.starts_with(&allowed_root) {
        return Err(ProtocolError::Forbidden);
    }

    let mtime_nanos = pre_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let len = pre_meta.len();
    // Hash canonical path into the ETag so distinct documents with identically sized/dated
    // assets (e.g., same-second `git checkout` or template icons) never collide across tabs.
    let mut path_hash: u64 = 0xcbf29ce484222325;
    for &b in canonical.as_os_str().as_encoded_bytes() {
        path_hash ^= u64::from(b);
        path_hash = path_hash.wrapping_mul(0x100000001b3);
    }
    let etag = format!("\"{path_hash:016x}-{len:x}-{mtime_nanos:x}\"");

    Ok(ResolvedMediaMeta {
        path: canonical,
        mime,
        etag,
        len,
    })
}

pub fn resolve_mdfile_meta(
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> Result<ResolvedMediaMeta, ProtocolError> {
    resolve_mdfile_meta_inner(uri_path, doc_dir, git_root)
}

pub fn read_resolved_mdfile(
    meta: &ResolvedMediaMeta,
    max_bytes: u64,
) -> Result<MediaResponse, ProtocolError> {
    if meta.len > max_bytes {
        return Err(ProtocolError::PayloadTooLarge);
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NOFOLLOW closes local symlink-swap TOCTOU between resolve and open.
        // Constants match each OS/architecture kernel ABI (e.g. Linux ARM64 uses 0o100000,
        // while x86_64 uses 0o400000 and macOS/BSD use 0x0100).
        #[cfg(all(
            target_os = "linux",
            any(
                target_arch = "aarch64",
                target_arch = "arm",
                target_arch = "powerpc",
                target_arch = "powerpc64"
            )
        ))]
        const O_NOFOLLOW: i32 = 0o100000;
        #[cfg(all(
            target_os = "linux",
            any(
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            )
        ))]
        const O_NOFOLLOW: i32 = 0x20000;
        #[cfg(all(
            target_os = "linux",
            not(any(
                target_arch = "aarch64",
                target_arch = "arm",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            ))
        ))]
        const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NOFOLLOW: i32 = 0x0100;
        opts.custom_flags(O_NOFOLLOW);
    }
    let file = opts.open(&meta.path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ProtocolError::NotFound
        } else {
            ProtocolError::Io(e.to_string())
        }
    })?;
    let file_meta = file
        .metadata()
        .map_err(|e| ProtocolError::Io(e.to_string()))?;
    if !file_meta.file_type().is_file() {
        return Err(ProtocolError::Forbidden);
    }
    if file_meta.len() > max_bytes {
        return Err(ProtocolError::PayloadTooLarge);
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| ProtocolError::Io(e.to_string()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(ProtocolError::PayloadTooLarge);
    }

    Ok(MediaResponse {
        bytes,
        mime: meta.mime,
    })
}

pub fn resolve_mdfile_request(
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
) -> Result<MediaResponse, ProtocolError> {
    resolve_mdfile_request_with_limit(uri_path, doc_dir, git_root, MAX_MDFILE_BYTES)
}

pub fn resolve_mdfile_request_with_limit(
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
    max_bytes: u64,
) -> Result<MediaResponse, ProtocolError> {
    let meta = resolve_mdfile_meta_inner(uri_path, doc_dir, git_root)?;
    read_resolved_mdfile(&meta, max_bytes)
}

pub fn classify_link(href: &str, doc_dir: Option<&Path>, git_root: Option<&Path>) -> LinkAction {
    let defaults = default_allowed_extensions();
    classify_link_with_policy(href, doc_dir, git_root, true, &defaults)
}

pub fn classify_link_with_policy(
    href: &str,
    doc_dir: Option<&Path>,
    git_root: Option<&Path>,
    open_safe_local_files: bool,
    allowed_exts: &[String],
) -> LinkAction {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return LinkAction::Blocked("empty link".to_string());
    }
    if let Some(frag) = trimmed.strip_prefix('#') {
        return LinkAction::Anchor(frag.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        if crate::util::contains_bidi_control(trimmed) {
            return LinkAction::Blocked(crate::util::strip_bidi_controls(trimmed));
        }
        return LinkAction::External(trimmed.to_string());
    }
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
        || is_unc_path_str(trimmed)
    {
        return LinkAction::Blocked(trimmed.to_string());
    }

    let (raw_path, fragment) = match trimmed.split_once('#') {
        Some((p, f)) => (p, Some(f.to_string())),
        None => (trimmed, None),
    };

    let Ok(decoded_cow) = percent_decode_str(raw_path).decode_utf8() else {
        return LinkAction::Blocked(trimmed.to_string());
    };
    let decoded = decoded_cow.as_ref();
    if decoded.contains('\0') || is_unc_path_str(decoded) {
        return LinkAction::Blocked(trimmed.to_string());
    }

    // Reject arbitrary scheme prefixes and NTFS Alternate Data Streams (`file.exe:stream.txt`),
    // allowing only a single Windows drive-letter colon at index 1.
    if let Some(colon_idx) = decoded.find(':') {
        let is_drive = colon_idx == 1 && decoded.as_bytes()[0].is_ascii_alphabetic();
        if !is_drive || decoded[2..].contains(':') {
            return LinkAction::Blocked(trimmed.to_string());
        }
    }

    let resolved = if has_windows_drive_prefix(decoded) {
        crate::util::lexical_normalize_path(&PathBuf::from(decoded))
    } else if let Some(stripped) = decoded.strip_prefix('/') {
        let Some(base) = git_root.or(doc_dir) else {
            return LinkAction::Blocked(trimmed.to_string());
        };
        normalize_join(base, stripped)
    } else {
        let Some(base) = doc_dir else {
            return LinkAction::Blocked(trimmed.to_string());
        };
        normalize_join(base, decoded)
    };

    if is_unc_path_str(&resolved.to_string_lossy()) || crate::util::symlink_targets_unc(&resolved) {
        return LinkAction::Blocked(trimmed.to_string());
    }

    // Inspect symlink_metadata BEFORE exists()/canonicalize() so hovering over a link
    // to a symlink pointing at a UNC/device share never triggers SMB/NTLM traffic.
    let target = match std::fs::symlink_metadata(&resolved) {
        Ok(meta) => {
            if crate::util::is_symlink_or_reparse_path(&resolved, &meta) {
                match std::fs::read_link(&resolved) {
                    Ok(link_target) if !is_unc_path_str(&link_target.to_string_lossy()) => {}
                    _ => return LinkAction::Blocked(trimmed.to_string()),
                }
            }
            match std::fs::canonicalize(&resolved) {
                Ok(c) => crate::util::strip_verbatim(&c),
                Err(_) => return LinkAction::Blocked(trimmed.to_string()),
            }
        }
        Err(_) => {
            let mut clean = PathBuf::new();
            for comp in resolved.components() {
                match comp {
                    Component::ParentDir => {
                        clean.pop();
                    }
                    Component::CurDir => {}
                    other => clean.push(other.as_os_str()),
                }
            }
            clean
        }
    };

    if is_unc_path_str(&target.to_string_lossy()) {
        return LinkAction::Blocked(trimmed.to_string());
    }

    if is_markdown_path(&target) {
        return LinkAction::MarkdownFile {
            path: target,
            fragment,
        };
    }

    if target.is_dir() {
        LinkAction::OpenFolder(target)
    } else if target.is_file() {
        if is_extension_allowed(&target, open_safe_local_files, allowed_exts) {
            LinkAction::OpenFile(target)
        } else {
            LinkAction::RevealInExplorer(target)
        }
    } else {
        LinkAction::Blocked(trimmed.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LinkPreview {
    pub kind: &'static str,
    pub label: String,
}

pub fn format_link_preview(action: &LinkAction) -> LinkPreview {
    let mut preview = match action {
        LinkAction::Anchor(id) => LinkPreview {
            kind: "anchor",
            label: format!("#{id}"),
        },
        LinkAction::External(url) => LinkPreview {
            kind: "external",
            label: url.clone(),
        },
        LinkAction::MarkdownFile { path, fragment } => {
            let clean = strip_verbatim_str(path);
            let base_label = match fragment.as_deref().filter(|f| !f.is_empty()) {
                Some(frag) => format!("{clean}#{frag}"),
                None => clean,
            };
            if path.is_file() {
                LinkPreview {
                    kind: "markdown",
                    label: base_label,
                }
            } else {
                LinkPreview {
                    kind: "missing",
                    label: format!("{base_label} (not found)"),
                }
            }
        }
        LinkAction::OpenFile(path) => LinkPreview {
            kind: "file",
            label: format!("Open file: {}", strip_verbatim_str(path)),
        },
        LinkAction::RevealInExplorer(path) => LinkPreview {
            kind: "explorer",
            label: if cfg!(target_os = "windows") {
                format!("Reveal in Explorer: {}", strip_verbatim_str(path))
            } else {
                format!("Reveal in File Manager: {}", strip_verbatim_str(path))
            },
        },
        LinkAction::OpenFolder(path) => LinkPreview {
            kind: "folder",
            label: format!("Open folder: {}", strip_verbatim_str(path)),
        },
        LinkAction::Blocked(raw) => LinkPreview {
            kind: "blocked",
            label: format!("Blocked: {raw}"),
        },
    };
    preview.label = crate::util::strip_bidi_controls(&preview.label);
    preview
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_mime_allowlist_and_blocked_extensions() {
        let allowed = [
            ("png", "image/png"),
            ("PNG", "image/png"),
            ("jpg", "image/jpeg"),
            ("jpeg", "image/jpeg"),
            ("gif", "image/gif"),
            ("webp", "image/webp"),
            ("svg", "image/svg+xml"),
            ("bmp", "image/bmp"),
            ("ico", "image/x-icon"),
            ("avif", "image/avif"),
            ("tiff", "image/tiff"),
        ];
        for (ext, expected) in allowed {
            assert_eq!(mime_for_extension(ext), Some(expected), "ext={ext}");
        }
        for blocked in ["exe", "txt", "html", "js", "env", "ps1", "md", "pdf"] {
            assert_eq!(mime_for_extension(blocked), None, "blocked={blocked}");
        }
    }

    #[test]
    fn test_resolve_mdfile_relative_parent_git_root_spaces_and_unicode() {
        let root = TempDir::new().unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        let docs = root.path().join("docs");
        let assets = root.path().join("assets");
        let spaced = docs.join("my images");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::create_dir_all(&spaced).unwrap();

        let png_bytes = b"\x89PNG\r\n\x1a\n";
        std::fs::write(spaced.join("café pic.png"), png_bytes).unwrap();
        std::fs::write(assets.join("logo.svg"), b"<svg></svg>").unwrap();

        let git_root = find_git_root(&docs).unwrap();
        assert_eq!(git_root, root.path());

        let resp1 = resolve_mdfile_request(
            "/rel/my%20images/caf%C3%A9%20pic.png",
            &docs,
            Some(&git_root),
        )
        .unwrap();
        assert_eq!(resp1.mime, "image/png");
        assert_eq!(resp1.bytes, png_bytes);

        let resp2 =
            resolve_mdfile_request("/rel/../assets/logo.svg", &docs, Some(&git_root)).unwrap();
        assert_eq!(resp2.mime, "image/svg+xml");

        let resp2_up =
            resolve_mdfile_request("/up/1/assets/logo.svg", &docs, Some(&git_root)).unwrap();
        assert_eq!(resp2_up.mime, "image/svg+xml");

        let resp3 =
            resolve_mdfile_request("/root/assets/logo.svg", &docs, Some(&git_root)).unwrap();
        assert_eq!(resp3.mime, "image/svg+xml");
    }

    #[test]
    fn test_resolve_mdfile_blocks_unc_and_non_media() {
        let root = TempDir::new().unwrap();
        std::fs::write(root.path().join("secret.txt"), b"secret").unwrap();

        assert_eq!(
            resolve_mdfile_request("/rel/secret.txt", root.path(), None),
            Err(ProtocolError::Forbidden)
        );
        assert_eq!(
            resolve_mdfile_request("/rel/%5C%5Cserver%5Cshare%5Ca.png", root.path(), None),
            Err(ProtocolError::Forbidden)
        );
        assert_eq!(
            resolve_mdfile_request("/rel///server/share/a.png", root.path(), None),
            Err(ProtocolError::Forbidden)
        );
        assert_eq!(
            resolve_mdfile_request("/rel/C:/Windows/win.ini", root.path(), None),
            Err(ProtocolError::Forbidden)
        );
    }

    #[test]
    fn test_classify_link_all_cases() {
        let root = TempDir::new().unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        let docs = root.path().join("docs");
        let sub = docs.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let other_md = root.path().join("GUIDE.markdown");
        let data_txt = docs.join("notes.txt");
        let unsafe_bat = docs.join("run.bat");
        std::fs::write(&other_md, "# Guide").unwrap();
        std::fs::write(&data_txt, "hello").unwrap();
        std::fs::write(&unsafe_bat, "@echo off").unwrap();

        assert_eq!(
            classify_link("#install-steps", Some(&docs), Some(root.path())),
            LinkAction::Anchor("install-steps".to_string())
        );
        assert_eq!(
            classify_link("https://example.com/a", Some(&docs), Some(root.path())),
            LinkAction::External("https://example.com/a".to_string())
        );
        assert_eq!(
            classify_link("mailto:dev@example.com", Some(&docs), Some(root.path())),
            LinkAction::External("mailto:dev@example.com".to_string())
        );

        match classify_link("../GUIDE.markdown#usage", Some(&docs), Some(root.path())) {
            LinkAction::MarkdownFile { path, fragment } => {
                assert_eq!(
                    std::fs::canonicalize(&path).unwrap(),
                    std::fs::canonicalize(&other_md).unwrap()
                );
                assert_eq!(fragment.as_deref(), Some("usage"));
            }
            other => panic!("unexpected: {other:?}"),
        }

        match classify_link("notes.txt", Some(&docs), Some(root.path())) {
            LinkAction::OpenFile(p) => {
                assert_eq!(
                    std::fs::canonicalize(&p).unwrap(),
                    std::fs::canonicalize(&data_txt).unwrap()
                );
            }
            other => panic!("unexpected: {other:?}"),
        }

        match classify_link("run.bat", Some(&docs), Some(root.path())) {
            LinkAction::RevealInExplorer(p) => {
                assert_eq!(
                    std::fs::canonicalize(&p).unwrap(),
                    std::fs::canonicalize(&unsafe_bat).unwrap()
                );
            }
            other => panic!("unexpected: {other:?}"),
        }

        match classify_link("sub", Some(&docs), Some(root.path())) {
            LinkAction::OpenFolder(p) => {
                assert_eq!(
                    std::fs::canonicalize(&p).unwrap(),
                    std::fs::canonicalize(&sub).unwrap()
                );
            }
            other => panic!("unexpected: {other:?}"),
        }

        assert!(matches!(
            classify_link(r"\\server\share\file.md", Some(&docs), Some(root.path())),
            LinkAction::Blocked(_)
        ));
        assert!(matches!(
            classify_link("javascript:alert(1)", Some(&docs), Some(root.path())),
            LinkAction::Blocked(_)
        ));
    }

    #[test]
    fn test_history_back_forward_and_branch_truncation() {
        let mut h = History::new();
        assert!(!h.can_back());
        assert!(!h.can_forward());

        let a = HistoryEntry::new(PathBuf::from("a.md"), None);
        let b = HistoryEntry::new(PathBuf::from("b.md"), Some("top".into()));
        let c = HistoryEntry::new(PathBuf::from("c.md"), None);

        h.push(a.clone());
        assert_eq!(h.current(), Some(&a));
        assert!(!h.can_back());

        h.push(b.clone());
        assert!(h.can_back());
        assert!(!h.can_forward());

        assert_eq!(h.go_back(), Some(&a));
        assert!(!h.can_back());
        assert!(h.can_forward());

        h.push(c.clone());
        assert_eq!(h.current(), Some(&c));
        assert!(h.can_back());
        assert!(!h.can_forward());
        assert_eq!(h.go_back(), Some(&a));
        assert_eq!(h.go_forward(), Some(&c));
    }

    #[test]
    fn test_history_anchor_jumps_within_same_file() {
        let mut h = History::new();
        let file = PathBuf::from(r"C:\docs\README.md");

        h.push(HistoryEntry::new(file.clone(), None));
        h.set_current_scroll_y(Some(420));
        h.push(HistoryEntry::new(file.clone(), Some("section-1".into())));

        // Duplicate same path + fragment is ignored even if scroll_y differs
        h.set_current_scroll_y(Some(900));
        h.push(HistoryEntry::new(file.clone(), Some("section-1".into())));
        assert_eq!(h.entries.len(), 2);

        h.push(HistoryEntry::new(file.clone(), Some("section-2".into())));
        assert!(h.can_back());

        let back1 = h.go_back().unwrap();
        assert_eq!(back1.fragment.as_deref(), Some("section-1"));
        assert_eq!(back1.scroll_y, Some(900));

        let back0 = h.go_back().unwrap();
        assert_eq!(back0.fragment, None);
        assert_eq!(back0.scroll_y, Some(420));
        assert!(!h.can_back());
        assert!(h.can_forward());

        let fwd1 = h.go_forward().unwrap();
        assert_eq!(fwd1.fragment.as_deref(), Some("section-1"));
    }

    #[test]
    fn test_format_link_preview_all_variants() {
        let dir = TempDir::new().unwrap();
        let existing_md = dir.path().join("GUIDE.md");
        std::fs::write(&existing_md, "# Guide").unwrap();
        let missing_md = dir.path().join("MISSING.md");

        assert_eq!(
            format_link_preview(&LinkAction::Anchor("intro".into())),
            LinkPreview {
                kind: "anchor",
                label: "#intro".into(),
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::External("https://example.com".into())),
            LinkPreview {
                kind: "external",
                label: "https://example.com".into(),
            }
        );
        let existing_input = if cfg!(target_os = "windows") {
            PathBuf::from(format!(r"\\?\{}", existing_md.display()))
        } else {
            existing_md.clone()
        };
        assert_eq!(
            format_link_preview(&LinkAction::MarkdownFile {
                path: existing_input,
                fragment: Some("usage".into()),
            }),
            LinkPreview {
                kind: "markdown",
                label: format!("{}#usage", existing_md.display()),
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::MarkdownFile {
                path: missing_md.clone(),
                fragment: None,
            }),
            LinkPreview {
                kind: "missing",
                label: format!("{} (not found)", missing_md.display()),
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::OpenFile(PathBuf::from(
                r"\\?\C:\docs\notes.txt"
            ))),
            LinkPreview {
                kind: "file",
                label: r"Open file: C:\docs\notes.txt".into(),
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::RevealInExplorer(PathBuf::from(
                r"\\?\C:\docs\run.bat"
            ))),
            LinkPreview {
                kind: "explorer",
                label: if cfg!(target_os = "windows") {
                    r"Reveal in Explorer: C:\docs\run.bat".into()
                } else {
                    r"Reveal in File Manager: C:\docs\run.bat".into()
                },
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::OpenFolder(PathBuf::from(r"C:\docs\sub"))),
            LinkPreview {
                kind: "folder",
                label: r"Open folder: C:\docs\sub".into(),
            }
        );
        assert_eq!(
            format_link_preview(&LinkAction::Blocked("javascript:alert(1)".into())),
            LinkPreview {
                kind: "blocked",
                label: "Blocked: javascript:alert(1)".into(),
            }
        );
    }

    #[test]
    fn test_resolve_mdfile_blocks_traversal_above_git_root_and_excess_parent_depth() {
        let outer = TempDir::new().unwrap();
        let outside_img = outer.path().join("outside.png");
        std::fs::write(&outside_img, b"\x89PNG\r\n\x1a\n").unwrap();

        let repo = outer.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let docs = repo.join("docs");
        std::fs::create_dir_all(&docs).unwrap();

        // With git_root: escaping above repo root is Forbidden
        assert_eq!(
            resolve_mdfile_request("/rel/../../outside.png", &docs, Some(&repo)),
            Err(ProtocolError::Forbidden)
        );
        assert_eq!(
            resolve_mdfile_request("/up/2/outside.png", &docs, Some(&repo)),
            Err(ProtocolError::Forbidden)
        );

        // Without git_root: escaping > 2 parent directories above doc_dir is Forbidden
        let deep = outer.path().join("a").join("b").join("c").join("d");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(
            resolve_mdfile_request("/rel/../../../../outside.png", &deep, None),
            Err(ProtocolError::Forbidden)
        );
        assert_eq!(
            resolve_mdfile_request("/up/4/outside.png", &deep, None),
            Err(ProtocolError::Forbidden)
        );
        // 2 levels up without git_root is allowed
        let mid_ok = outer.path().join("a").join("b");
        assert!(resolve_mdfile_request("/rel/../../outside.png", &mid_ok, None).is_ok());
        assert!(resolve_mdfile_request("/up/2/outside.png", &mid_ok, None).is_ok());
    }

    #[test]
    fn test_resolve_mdfile_rejects_invalid_up_routes() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.png"), b"\x89PNG\r\n\x1a\n").unwrap();

        for bad in [
            "/up/0/a.png",
            "/up/abc/a.png",
            "/up/65/a.png",
            "/up/1/",
            "/up/1",
            "/up/1//server/share/a.png",
        ] {
            assert_eq!(
                resolve_mdfile_request(bad, dir.path(), None),
                Err(ProtocolError::Forbidden),
                "expected Forbidden for {bad}"
            );
        }
    }

    #[test]
    fn test_sanitize_allowed_extensions_strips_dangerous_and_normalizes() {
        let raw = vec![
            ".PDF".to_string(),
            "  bat ".to_string(),
            ".EXE".to_string(),
            "docx".to_string(),
            "pdf".to_string(),
            "ps1".to_string(),
            "bad/ext".to_string(),
            "".to_string(),
            "c++".to_string(),
        ];
        assert_eq!(
            sanitize_allowed_extensions(&raw),
            vec!["pdf", "docx", "c++"]
        );
        assert!(is_dangerous_extension(".bat"));
        assert!(is_dangerous_extension("EXE"));
        assert!(!is_dangerous_extension("pdf"));
    }

    #[test]
    fn test_classify_link_with_policy_respects_toggle_custom_list_and_blocklist() {
        let dir = TempDir::new().unwrap();
        let txt = dir.path().join("notes.txt");
        let docx = dir.path().join("spec.docx");
        let bat = dir.path().join("run.bat");
        std::fs::write(&txt, "hi").unwrap();
        std::fs::write(&docx, "doc").unwrap();
        std::fs::write(&bat, "@echo off").unwrap();

        let custom = vec!["docx".to_string(), "bat".to_string()];

        // Toggle off: even allowed .docx reveals in Explorer
        assert!(matches!(
            classify_link_with_policy("spec.docx", Some(dir.path()), None, false, &custom),
            LinkAction::RevealInExplorer(_)
        ));
        assert!(matches!(
            classify_link_with_policy("notes.txt", Some(dir.path()), None, false, &custom),
            LinkAction::RevealInExplorer(_)
        ));

        // Toggle on with custom list: .docx opens directly, .txt (not in custom) reveals, .bat STILL blocked
        assert!(matches!(
            classify_link_with_policy("spec.docx", Some(dir.path()), None, true, &custom),
            LinkAction::OpenFile(_)
        ));
        assert!(matches!(
            classify_link_with_policy("notes.txt", Some(dir.path()), None, true, &custom),
            LinkAction::RevealInExplorer(_)
        ));
        assert!(matches!(
            classify_link_with_policy("run.bat", Some(dir.path()), None, true, &custom),
            LinkAction::RevealInExplorer(_)
        ));
    }

    #[test]
    fn test_is_unc_path_str_blocks_unc_and_device_paths_allows_verbatim_drives() {
        assert!(!is_unc_path_str(r"C:\docs\README.md"));
        assert!(!is_unc_path_str(r"\\?\C:\docs\README.md"));
        assert!(!is_unc_path_str(r"\\?\d:\a\b.md"));

        assert!(is_unc_path_str(r"\\server\share\a.md"));
        assert!(is_unc_path_str(r"//server/share/a.md"));
        assert!(is_unc_path_str(r"\\?\UNC\server\share\a.md"));
        assert!(is_unc_path_str(
            r"\\?\GLOBALROOT\Device\Mup\server\share\a.md"
        ));
        assert!(is_unc_path_str(
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\a.md"
        ));
        assert!(is_unc_path_str(r"\\?\Pipe\MyPipe"));
        assert!(is_unc_path_str(r"\\?\C:/docs/README.md"));
        assert!(is_unc_path_str(r"\\.\PhysicalDrive0"));
        assert!(is_unc_path_str(r"\\.\UNC\server\share\a.md"));
        assert!(is_unc_path_str(r"\??\C:\docs\README.md"));
        assert!(is_unc_path_str("file:////server/share/a.md"));
        assert!(is_unc_path_str(r"file://\\server\share\a.md"));
        assert!(is_unc_path_str("file://server/share/a.md"));
        assert!(!is_unc_path_str("file:///C:/docs/a.md"));
    }

    #[test]
    fn test_svg_and_newly_blocked_dangerous_extensions_cannot_be_enabled() {
        assert!(!is_safe_open_extension(Path::new("diagram.svg")));

        let newly_blocked = [
            "svg",
            "html",
            "htm",
            "xhtml",
            "mht",
            "mhtml",
            "scf",
            "library-ms",
            "searchconnector-ms",
            "settingcontent-ms",
            "msix",
            "msixbundle",
            "appx",
            "appxbundle",
            "diagcab",
            "ps2",
            "ps1xml",
            "sct",
            "wsc",
            "ws",
            "jnlp",
            "website",
            "desktop",
            "appimage",
        ];

        for ext in newly_blocked {
            assert!(is_dangerous_extension(ext), "expected dangerous: {ext}");
            assert!(
                sanitize_allowed_extensions(&[ext.to_string()]).is_empty(),
                "expected stripped from allowlist: {ext}"
            );
        }

        let dir = TempDir::new().unwrap();
        let svg = dir.path().join("diagram.svg");
        let html = dir.path().join("page.html");
        let msix = dir.path().join("app.msix");
        let scf = dir.path().join("cmd.scf");
        std::fs::write(&svg, "<svg></svg>").unwrap();
        std::fs::write(&html, "<h1>hi</h1>").unwrap();
        std::fs::write(&msix, "pkg").unwrap();
        std::fs::write(&scf, "[Shell]").unwrap();

        let forced: Vec<String> = newly_blocked.iter().map(|s| (*s).to_string()).collect();
        for (name, p) in [
            ("diagram.svg", &svg),
            ("page.html", &html),
            ("app.msix", &msix),
            ("cmd.scf", &scf),
        ] {
            assert!(
                !is_extension_allowed(p, true, &forced),
                "should never allow {name}"
            );
            assert!(
                matches!(
                    classify_link_with_policy(name, Some(dir.path()), None, true, &forced),
                    LinkAction::RevealInExplorer(_)
                ),
                "expected RevealInExplorer for {name}"
            );
        }
    }

    #[test]
    fn test_resolve_mdfile_enforces_size_limit() {
        let dir = TempDir::new().unwrap();
        let small = dir.path().join("small.png");
        let big = dir.path().join("big.png");
        std::fs::write(&small, [1u8; 8]).unwrap();
        std::fs::write(&big, [2u8; 32]).unwrap();

        let ok = resolve_mdfile_request_with_limit("/rel/small.png", dir.path(), None, 16)
            .expect("small image within limit should succeed");
        assert_eq!(ok.bytes.len(), 8);

        let err = resolve_mdfile_request_with_limit("/rel/big.png", dir.path(), None, 16);
        assert_eq!(err, Err(ProtocolError::PayloadTooLarge));
    }

    #[test]
    fn test_mixed_slash_unc_and_mdfile_colon_and_symlink_rejection() {
        for bad in [
            r"\/server\share\doc.md",
            r"/\server\share\doc.md",
            r"\/?\GLOBALROOT\Device\Mup",
            r"/\.\PhysicalDrive0",
            r"/??/C:/Windows",
            r"\??/C:/Windows",
            r"file:///\/server/share/a.md",
            r"file:///\\server\share\a.md",
            r"file:///\server/share/a.md",
        ] {
            assert!(
                is_unc_path_str(bad),
                "expected mixed-slash UNC block for {bad}"
            );
        }

        let dir = TempDir::new().unwrap();
        assert_eq!(
            resolve_mdfile_request("/rel/sub/C:/Windows/win.ini", dir.path(), None),
            Err(ProtocolError::Forbidden)
        );

        let secret = dir.path().join(".env");
        std::fs::write(&secret, "SECRET=1").unwrap();
        let symlink_png = dir.path().join("logo.png");
        let created_symlink = {
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&secret, &symlink_png).is_ok()
            }
            #[cfg(target_os = "windows")]
            {
                std::os::windows::fs::symlink_file(&secret, &symlink_png).is_ok()
            }
        };
        if created_symlink {
            assert_eq!(
                resolve_mdfile_request("/rel/logo.png", dir.path(), None),
                Err(ProtocolError::Forbidden)
            );
        }
    }

    #[test]
    fn test_ascend_without_root_never_widens_to_drive_root() {
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                ascend_without_root(Path::new(r"C:\docs"), 2),
                PathBuf::from(r"C:\docs")
            );
            assert_eq!(
                ascend_without_root(Path::new(r"C:\a\b"), 2),
                PathBuf::from(r"C:\a")
            );
            assert_eq!(
                ascend_without_root(Path::new(r"C:\a\b\c"), 2),
                PathBuf::from(r"C:\a")
            );
            assert_eq!(
                ascend_without_root(Path::new(r"\\?\C:\docs"), 2),
                PathBuf::from(r"\\?\C:\docs")
            );
            assert_eq!(
                ascend_without_root(Path::new(r"\\?\C:\a\b"), 2),
                PathBuf::from(r"\\?\C:\a")
            );
            assert_eq!(
                ascend_without_root(Path::new(r"C:\"), 2),
                PathBuf::from(r"C:\")
            );
        }

        #[cfg(unix)]
        {
            assert_eq!(
                ascend_without_root(Path::new("/docs"), 2),
                PathBuf::from("/docs")
            );
            assert_eq!(
                ascend_without_root(Path::new("/a/b"), 2),
                PathBuf::from("/a")
            );
            assert_eq!(
                ascend_without_root(Path::new("/a/b/c"), 2),
                PathBuf::from("/a")
            );
            assert_eq!(ascend_without_root(Path::new("/"), 2), PathBuf::from("/"));
        }
    }

    #[test]
    fn test_xml_legacy_office_blocked_home_confinement_bidi_and_etag() {
        for ext in ["xml", "xsl", "xslt", "doc", "xls", "ppt", "rtf"] {
            assert!(is_dangerous_extension(ext), "expected dangerous: {ext}");
            assert!(!is_safe_open_extension(Path::new(&format!("file.{ext}"))));
            assert!(sanitize_allowed_extensions(&[ext.to_string()]).is_empty());
        }

        if let Some(home) = dirs::home_dir() {
            let downloads = home.join("Downloads");
            let confined = ascend_without_root(&downloads, 2);
            assert!(
                !crate::util::paths_equal(
                    &crate::util::strip_verbatim(&confined),
                    &crate::util::strip_verbatim(&home)
                ),
                "ascend_without_root must not widen Downloads into home_dir"
            );
        }

        let bidi_url = "https://evil.example/\u{202E}gpj.trusted.com";
        let action = classify_link(bidi_url, None, None);
        assert!(matches!(action, LinkAction::Blocked(_)));
        let preview = format_link_preview(&action);
        assert!(!crate::util::contains_bidi_control(&preview.label));

        let dir = TempDir::new().unwrap();
        let sub_a = dir.path().join("a");
        let sub_b = dir.path().join("b");
        std::fs::create_dir_all(&sub_a).unwrap();
        std::fs::create_dir_all(&sub_b).unwrap();
        let img_a = sub_a.join("dot.png");
        let img_b = sub_b.join("dot.png");
        std::fs::write(&img_a, b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(&img_b, b"\x89PNG\r\n\x1a\n").unwrap();
        let meta_a = resolve_mdfile_meta("/rel/dot.png", &sub_a, None).unwrap();
        let meta_b = resolve_mdfile_meta("/rel/dot.png", &sub_b, None).unwrap();
        assert_eq!(meta_a.mime, "image/png");
        assert!(meta_a.etag.starts_with('"') && meta_a.etag.ends_with('"'));
        assert_ne!(
            meta_a.etag, meta_b.etag,
            "identical assets in different document folders must produce distinct ETags"
        );
    }

    #[test]
    fn test_ntfs_ads_expanded_dangerous_extensions_and_history_cap() {
        for ext in [
            "search-ms",
            "rdp",
            "vsto",
            "svgz",
            "one",
            "onepkg",
            "mdb",
            "mde",
            "accdb",
            "accde",
            "ade",
            "adp",
            "vsdm",
            "vstm",
            "vssm",
            "ppsm",
            "sldm",
            "docb",
        ] {
            assert!(is_dangerous_extension(ext), "expected dangerous: {ext}");
            assert!(!is_safe_open_extension(Path::new(&format!("doc.{ext}"))));
            assert!(sanitize_allowed_extensions(&[ext.to_string()]).is_empty());
        }

        // NTFS Alternate Data Stream second colon must be blocked before filesystem touch.
        let dir = TempDir::new().unwrap();
        assert!(matches!(
            classify_link(r"C:\docs\payload.exe:stream.txt", Some(dir.path()), None),
            LinkAction::Blocked(_)
        ));
        assert!(matches!(
            classify_link("notes.txt:Zone.Identifier", Some(dir.path()), None),
            LinkAction::Blocked(_)
        ));

        // History is capped at 256 entries while preserving the newest navigation state.
        let mut h = History::new();
        for i in 0..320 {
            h.push(HistoryEntry::new(
                PathBuf::from(format!("doc_{i}.md")),
                None,
            ));
        }
        assert_eq!(h.current().unwrap().path, PathBuf::from("doc_319.md"));
        let mut back_steps = 0usize;
        while h.go_back().is_some() {
            back_steps += 1;
        }
        assert_eq!(back_steps, 255);
        assert_eq!(h.current().unwrap().path, PathBuf::from("doc_64.md"));
    }
}
