use crate::markdown::MAX_MARKDOWN_FILE_BYTES;
use crate::protocol::{is_markdown_path, is_unc_path_str};
use crate::util;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "lf",
            LineEnding::CrLf => "crlf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentFingerprint {
    pub len: u64,
    pub hash1: u64,
    pub hash2: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFile {
    pub text: String,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub had_invalid_utf8: bool,
    pub fingerprint: ContentFingerprint,
}

/// Computes a fast, deterministic 128-bit content fingerprint + byte length
/// used to suppress self-save file-watcher notifications without blind time windows.
pub fn compute_fingerprint(bytes: &[u8]) -> ContentFingerprint {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    const MIX_INIT: u64 = 0x9e37_79b9_7f4a_7c15;
    const MIX_PRIME: u64 = 0xff51_afd7_ed55_8ccd;

    let mut h1 = FNV_OFFSET;
    let mut h2 = MIX_INIT;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(FNV_PRIME);
        h2 = h2.rotate_left(11) ^ u64::from(b).wrapping_mul(MIX_PRIME);
        h2 = h2.wrapping_add(0x517c_c1b7_2722_0a95);
    }
    h2 ^= bytes.len() as u64;
    h2 = h2.wrapping_mul(MIX_PRIME);
    h2 ^= h2 >> 33;

    ContentFingerprint {
        len: bytes.len() as u64,
        hash1: h1,
        hash2: h2,
    }
}

pub fn detect_line_ending(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
        } else if bytes[i] == b'\n' {
            lf += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    if crlf > 0 && crlf >= lf {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    }
}

pub fn normalize_line_endings_lf(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

pub fn encode_markdown_bytes(content: &str, line_ending: LineEnding, has_bom: bool) -> Vec<u8> {
    let lf = normalize_line_endings_lf(content);
    let body = match line_ending {
        LineEnding::Lf => lf,
        LineEnding::CrLf => {
            let mut out = String::with_capacity(lf.len() + lf.matches('\n').count());
            for ch in lf.chars() {
                if ch == '\n' {
                    out.push('\r');
                }
                out.push(ch);
            }
            out
        }
    };
    let mut bytes = Vec::with_capacity(body.len() + if has_bom { 3 } else { 0 });
    if has_bom {
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

fn size_limit_error(max_bytes: u64) -> io::Error {
    let label = if max_bytes >= 1024 * 1024 {
        format!("{} MB", max_bytes / (1024 * 1024))
    } else {
        format!("{max_bytes} bytes")
    };
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("File exceeds maximum supported size ({label})."),
    )
}

fn open_verified_local_file(path: &Path) -> io::Result<File> {
    if is_unc_path_str(&path.to_string_lossy()) || util::symlink_targets_unc(path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "UNC and raw device paths are blocked.",
        ));
    }
    let pre_meta = std::fs::symlink_metadata(path)?;
    if util::is_symlink_or_reparse_path(path, &pre_meta) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Refusing to follow symbolic link or reparse point.",
        ));
    }
    if !pre_meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Path is not a regular file.",
        ));
    }
    let clean = util::canonical_local_path(path).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "UNC and raw device paths are blocked.",
        )
    })?;
    let clean_meta = std::fs::symlink_metadata(&clean)?;
    if util::is_symlink_or_reparse_path(&clean, &clean_meta) || !clean_meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Resolved target is not a regular local file.",
        ));
    }
    let file = util::open_nofollow(&clean)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Opened handle is not a regular file.",
        ));
    }
    Ok(file)
}

pub fn read_markdown_file_detailed(path: &Path, max_bytes: u64) -> io::Result<LoadedFile> {
    let file = open_verified_local_file(path)?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > max_bytes {
            return Err(size_limit_error(max_bytes));
        }
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(size_limit_error(max_bytes));
    }

    let fingerprint = compute_fingerprint(&bytes);
    let has_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let (decoded, had_invalid_utf8) = match String::from_utf8(bytes) {
        Ok(s) => (s, false),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
    };
    let text = strip_bom(&decoded).to_string();
    let line_ending = detect_line_ending(&text);

    Ok(LoadedFile {
        text,
        line_ending,
        has_bom,
        had_invalid_utf8,
        fingerprint,
    })
}

pub fn fingerprint_file(path: &Path, max_bytes: u64) -> io::Result<ContentFingerprint> {
    let file = open_verified_local_file(path)?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > max_bytes {
            return Err(size_limit_error(max_bytes));
        }
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(size_limit_error(max_bytes));
    }
    Ok(compute_fingerprint(&bytes))
}

fn has_invalid_filename_chars(name: &str) -> bool {
    name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    })
}

/// Returns true if `name` is a reserved Windows device filename (with or without extension or spaces).
pub fn is_windows_reserved_name(name: &str) -> bool {
    let trimmed = name.trim_end_matches([' ', '.']);
    if trimmed.is_empty() {
        return true;
    }
    let before_stream = trimmed.split(':').next().unwrap_or(trimmed);
    let stem = before_stream
        .split('.')
        .next()
        .unwrap_or(before_stream)
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "CLOCK$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    if cfg!(target_os = "windows") {
        util::strip_verbatim_str(a).eq_ignore_ascii_case(&util::strip_verbatim_str(b))
    } else {
        a == b
    }
}

/// Normalizes a user-chosen Save As path, appending `.md` if no extension is given
/// and rejecting non-Markdown extensions, UNC/device paths, and reserved names.
pub fn normalize_save_as_path(raw: &Path) -> io::Result<PathBuf> {
    let raw_str = raw.to_string_lossy();
    if raw_str.trim().is_empty() || raw_str.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid save path.",
        ));
    }
    if is_unc_path_str(&raw_str) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC or raw device paths is blocked.",
        ));
    }
    let Some(file_name) = raw.file_name().and_then(|s| s.to_str()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must include a file name.",
        ));
    };
    if file_name.is_empty()
        || has_invalid_filename_chars(file_name)
        || file_name.ends_with(['.', ' '])
        || is_windows_reserved_name(file_name)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid or reserved file name.",
        ));
    }

    let normalized = if raw.extension().is_none() {
        let mut os: OsString = raw.as_os_str().to_os_string();
        os.push(".md");
        PathBuf::from(os)
    } else {
        raw.to_path_buf()
    };

    if !is_markdown_path(&normalized) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save target must use a Markdown extension (.md, .markdown, .mdown, .mkd).",
        ));
    }
    Ok(normalized)
}

fn check_existing_target_safety(final_target: &Path, canon_parent: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(final_target) {
        Ok(meta) => {
            if util::is_symlink_or_reparse_path(final_target, &meta) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Refusing to save through a symbolic link or reparse point.",
                ));
            }
            if !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Save target exists and is not a regular file.",
                ));
            }
            let raw_canon_target = std::fs::canonicalize(final_target)?;
            if is_unc_path_str(&raw_canon_target.to_string_lossy()) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Save target resolves to a blocked UNC or device path.",
                ));
            }
            let canon_target = util::strip_verbatim(&raw_canon_target);
            if is_unc_path_str(&canon_target.to_string_lossy()) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Save target resolves to a blocked UNC or device path.",
                ));
            }
            match canon_target.parent() {
                Some(p) if paths_equal(p, canon_parent) => Ok(()),
                _ => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Save target resolves outside its parent directory.",
                )),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Validates that `target` is safe to write atomically: rejects UNC/device paths,
/// null bytes, reserved device names, symlink/reparse targets, non-regular files,
/// and parent-directory mismatches against `expected_parent` when provided.
pub fn verify_save_target(target: &Path, expected_parent: Option<&Path>) -> io::Result<PathBuf> {
    let raw_str = target.to_string_lossy();
    if raw_str.trim().is_empty() || raw_str.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid save path.",
        ));
    }
    if is_unc_path_str(&raw_str) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC or raw device paths is blocked.",
        ));
    }

    let Some(file_name_os) = target.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must include a file name.",
        ));
    };
    let mut comps = target.components();
    if !matches!(comps.next_back(), Some(Component::Normal(_))) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must end with a normal file name.",
        ));
    }
    let file_name = file_name_os
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Non-UTF-8 file name."))?;
    if file_name.is_empty()
        || has_invalid_filename_chars(file_name)
        || file_name.ends_with(['.', ' '])
        || is_windows_reserved_name(file_name)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid or reserved file name.",
        ));
    }

    // Reject multi-hop UNC/device symlinks on target BEFORE symlink_metadata().
    if util::symlink_targets_unc(target) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Refusing to save through a symlink pointing to a UNC or device path.",
        ));
    }

    // Check symlink_metadata on the raw target before canonicalizing parent.
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if util::is_symlink_or_reparse_path(target, &meta) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to save through a symbolic link or reparse point.",
            ));
        }
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save target exists and is not a regular file.",
            ));
        }
    }

    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save path must have a valid parent directory.",
            )
        })?;
    if is_unc_path_str(&parent.to_string_lossy()) || util::symlink_targets_unc(parent) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC or raw device paths is blocked.",
        ));
    }

    let raw_canon_parent = std::fs::canonicalize(parent)?;
    if is_unc_path_str(&raw_canon_parent.to_string_lossy()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Parent directory resolves to a blocked UNC or device path.",
        ));
    }
    let canon_parent = util::strip_verbatim(&raw_canon_parent);
    if is_unc_path_str(&canon_parent.to_string_lossy()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Parent directory resolves to a blocked UNC or device path.",
        ));
    }
    if !canon_parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Parent directory does not exist.",
        ));
    }

    if let Some(exp) = expected_parent {
        if is_unc_path_str(&exp.to_string_lossy()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expected parent directory is blocked.",
            ));
        }
        // Compare against the already-canonical expected parent recorded at open time
        // so swapping a junction/symlink parent between open and save is detected.
        let clean_exp = util::strip_verbatim(exp);
        if !paths_equal(&canon_parent, &clean_exp) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Save parent directory changed unexpectedly.",
            ));
        }
    }

    let final_target = canon_parent.join(file_name);
    check_existing_target_safety(&final_target, &canon_parent)?;
    Ok(final_target)
}

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn create_unique_temp_file(parent: &Path) -> io::Result<(PathBuf, File)> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();

    for _ in 0..16 {
        let mut rnd = [0u8; 4];
        getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
        let rand_hex = u32::from_le_bytes(rnd);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".cm-{pid}-{rand_hex:08x}-{seq}.tmp"));

        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Unable to allocate unique temporary save file.",
    ))
}

fn atomic_write_with_replace<F>(
    target: &Path,
    expected_parent: Option<&Path>,
    bytes: &[u8],
    max_bytes: u64,
    mut replace_fn: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if bytes.len() as u64 > max_bytes {
        return Err(size_limit_error(max_bytes));
    }
    let final_target = verify_save_target(target, expected_parent)?;
    let canon_parent = final_target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing parent directory."))?;

    let existing_perms = std::fs::symlink_metadata(&final_target)
        .ok()
        .map(|m| m.permissions());

    let (tmp_path, mut tmp_file) = create_unique_temp_file(canon_parent)?;
    let mut guard = TempFileGuard(Some(tmp_path.clone()));

    tmp_file.write_all(bytes)?;
    tmp_file.flush()?;
    if let Some(perms) = existing_perms {
        #[cfg(unix)]
        {
            let _ = tmp_file.set_permissions(perms);
        }
        #[cfg(not(unix))]
        {
            let _ = perms;
        }
    }
    tmp_file.sync_all()?;
    drop(tmp_file);

    // Re-verify immediately before each replace attempt to shrink the TOCTOU window.
    let mut last_err = None;
    for _ in 0..10 {
        check_existing_target_safety(&final_target, canon_parent)?;
        match replace_fn(&tmp_path, &final_target) {
            Ok(()) => {
                guard.disarm();
                #[cfg(unix)]
                {
                    if let Ok(dir) = File::open(canon_parent) {
                        let _ = dir.sync_all();
                    }
                }
                return Ok(final_target);
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| io::Error::other("Failed to replace target file.")))
}

pub fn atomic_write_file(
    target: &Path,
    expected_parent: Option<&Path>,
    bytes: &[u8],
    max_bytes: u64,
) -> io::Result<PathBuf> {
    atomic_write_with_replace(target, expected_parent, bytes, max_bytes, |tmp, dst| {
        std::fs::rename(tmp, dst)
    })
}

pub fn atomic_write_markdown(
    target: &Path,
    expected_parent: Option<&Path>,
    content: &str,
    line_ending: LineEnding,
    has_bom: bool,
) -> io::Result<(PathBuf, ContentFingerprint)> {
    let encoded = encode_markdown_bytes(content, line_ending, has_bom);
    let fp = compute_fingerprint(&encoded);
    let written = atomic_write_file(target, expected_parent, &encoded, MAX_MARKDOWN_FILE_BYTES)?;
    Ok((written, fp))
}

const MAX_PASTED_IMAGE_BYTES: u64 = 15 * 1024 * 1024;

fn detect_validated_image_ext(mime: &str, bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 8 {
        return None;
    }
    let m = mime.trim().to_ascii_lowercase();
    if (m == "image/png" || m.is_empty()) && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if (m == "image/jpeg" || m == "image/jpg" || m.is_empty())
        && bytes.starts_with(&[0xFF, 0xD8, 0xFF])
    {
        return Some("jpg");
    }
    if (m == "image/gif" || m.is_empty())
        && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"))
    {
        return Some("gif");
    }
    if (m == "image/webp" || m.is_empty())
        && bytes.len() >= 12
        && &bytes[0..4] == b"RIFF"
        && &bytes[8..12] == b"WEBP"
    {
        return Some("webp");
    }
    None
}

/// Sanitizes a single-segment relative assets subfolder name (alphanumeric, `-`, `_`, `.`,
/// max 48 chars, rejecting path separators, `..`, and Windows reserved device names).
pub fn sanitize_assets_folder(raw: &str) -> String {
    let raw_trimmed = raw.trim();
    if raw_trimmed.is_empty()
        || raw_trimmed.contains('/')
        || raw_trimmed.contains('\\')
        || raw_trimmed.contains("..")
    {
        return "assets".to_string();
    }
    let clean: String = raw_trimmed
        .chars()
        .filter(|&c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let trimmed = clean.trim_matches('.');
    if trimmed.is_empty() || trimmed.contains("..") || is_windows_reserved_name(trimmed) {
        "assets".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Saves a pasted or dropped image safely into `<doc_dir>/<assets_subdir>/` using
/// magic-byte verification and atomic writes, returning the relative Markdown path.
pub fn save_pasted_image(
    doc_path: &Path,
    assets_subdir: &str,
    mime: &str,
    bytes: &[u8],
) -> io::Result<String> {
    if bytes.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Empty image data.",
        ));
    }
    if bytes.len() as u64 > MAX_PASTED_IMAGE_BYTES {
        return Err(size_limit_error(MAX_PASTED_IMAGE_BYTES));
    }
    let ext = detect_validated_image_ext(mime, bytes).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported or invalid image format (expected PNG, JPEG, GIF, or WebP).",
        )
    })?;

    let clean_doc = util::canonical_local_path(doc_path).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Cannot save images for a blocked UNC or device document path.",
        )
    })?;
    let doc_dir = clean_doc.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Document has no parent directory.",
        )
    })?;

    let folder = sanitize_assets_folder(assets_subdir);
    let assets_dir = doc_dir.join(&folder);
    match std::fs::symlink_metadata(&assets_dir) {
        Ok(meta) => {
            if util::is_symlink_or_reparse_path(&assets_dir, &meta) || !meta.file_type().is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Assets folder exists as a symlink or non-directory.",
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir(&assets_dir)?;
        }
        Err(e) => return Err(e),
    }

    // Re-verify assets_dir after creation/lookup to eliminate symlink-swap TOCTOU.
    let recheck_meta = std::fs::symlink_metadata(&assets_dir)?;
    if util::is_symlink_or_reparse_path(&assets_dir, &recheck_meta)
        || !recheck_meta.file_type().is_dir()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Assets folder changed into a symlink or non-directory.",
        ));
    }

    let canon_assets = util::canonical_local_path(&assets_dir).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Assets directory resolves to a blocked path.",
        )
    })?;
    let canon_doc_dir =
        util::canonical_local_path(doc_dir).unwrap_or_else(|_| doc_dir.to_path_buf());
    if !canon_assets
        .parent()
        .is_some_and(|p| util::paths_equal(p, &canon_doc_dir))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Assets directory resolves outside the document parent directory.",
        ));
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut rnd = [0u8; 4];
    getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
    let rand_hex = u32::from_le_bytes(rnd);
    let file_name = format!("image-{ts}-{rand_hex:08x}.{ext}");
    let target = canon_assets.join(&file_name);

    atomic_write_file(&target, Some(&canon_assets), bytes, MAX_PASTED_IMAGE_BYTES)?;
    Ok(format!("{folder}/{file_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_line_ending_detection_and_normalization() {
        assert_eq!(detect_line_ending("a\nb\nc"), LineEnding::Lf);
        assert_eq!(detect_line_ending("a\r\nb\r\nc"), LineEnding::CrLf);
        assert_eq!(detect_line_ending("a\r\nb\nc"), LineEnding::CrLf);
        assert_eq!(detect_line_ending("a\r\nb\nc\nd"), LineEnding::Lf);
        assert_eq!(detect_line_ending("single line"), LineEnding::Lf);

        assert_eq!(normalize_line_endings_lf("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(normalize_line_endings_lf("plain\n"), "plain\n");
    }

    #[test]
    fn test_bom_and_line_ending_roundtrip_without_double_bom() {
        let dir = TempDir::new().unwrap();
        let crlf_bom = dir.path().join("crlf_bom.md");
        let original = b"\xEF\xBB\xBF# Title\r\n\r\nBody line\r\n";
        std::fs::write(&crlf_bom, original).unwrap();

        let loaded = read_markdown_file_detailed(&crlf_bom, MAX_MARKDOWN_FILE_BYTES).unwrap();
        assert!(loaded.has_bom);
        assert!(!loaded.had_invalid_utf8);
        assert_eq!(loaded.line_ending, LineEnding::CrLf);
        assert_eq!(loaded.text, "# Title\r\n\r\nBody line\r\n");
        assert_eq!(loaded.fingerprint, compute_fingerprint(original));

        // Simulate textarea LF normalization (no duplicate BOM header).
        let edited = "# Title\n\nBody line\n";
        let (written, new_fp) =
            atomic_write_markdown(&crlf_bom, None, edited, loaded.line_ending, loaded.has_bom)
                .unwrap();
        assert_eq!(written.file_name().unwrap(), "crlf_bom.md");

        let disk = std::fs::read(&crlf_bom).unwrap();
        assert_eq!(disk, original);
        assert_eq!(new_fp, compute_fingerprint(&disk));
        assert!(!disk.starts_with(b"\xEF\xBB\xBF\xEF\xBB\xBF"));
    }

    #[test]
    fn test_double_bom_roundtrips_without_dropping_second_bom() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("double_bom.md");
        let original = b"\xEF\xBB\xBF\xEF\xBB\xBF# Double\n";
        std::fs::write(&path, original).unwrap();

        let loaded = read_markdown_file_detailed(&path, MAX_MARKDOWN_FILE_BYTES).unwrap();
        assert!(loaded.has_bom);
        assert!(loaded.text.starts_with('\u{FEFF}'));

        atomic_write_markdown(
            &path,
            None,
            &loaded.text,
            loaded.line_ending,
            loaded.has_bom,
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn test_lf_without_bom_preserved() {
        let dir = TempDir::new().unwrap();
        let lf_path = dir.path().join("lf.md");
        let encoded = encode_markdown_bytes("# Hi\r\nThere\n", LineEnding::Lf, false);
        assert_eq!(encoded, b"# Hi\nThere\n");
        atomic_write_markdown(&lf_path, None, "# Hi\nThere\n", LineEnding::Lf, false).unwrap();
        assert_eq!(std::fs::read(&lf_path).unwrap(), b"# Hi\nThere\n");
    }

    #[test]
    fn test_atomic_write_cleans_temp_file_on_rename_failure() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("doc.md");
        std::fs::write(&target, b"# Original").unwrap();

        let err = atomic_write_with_replace(&target, None, b"# Updated", 1024, |_tmp, _dst| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated rename failure",
            ))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read(&target).unwrap(), b"# Original");

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp files leaked: {leftovers:?}");
    }

    #[test]
    fn test_atomic_write_enforces_size_limit_and_leaves_no_temp_files() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("small.md");
        let err = atomic_write_file(&target, None, b"0123456789abcdef", 8).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(!target.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn test_verify_save_target_blocks_unc_device_reserved_and_parent_mismatch() {
        for bad in [
            r"\\server\share\doc.md",
            r"\\?\GLOBALROOT\Device\a.md",
            r"\\.\PhysicalDrive0",
            "//server/share/doc.md",
        ] {
            let err = verify_save_target(Path::new(bad), None).unwrap_err();
            assert_eq!(
                err.kind(),
                io::ErrorKind::PermissionDenied,
                "expected block for {bad}"
            );
        }

        let dir = TempDir::new().unwrap();
        let other = TempDir::new().unwrap();
        assert!(verify_save_target(&dir.path().join("CON.md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("CON .md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("CONIN$.md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("CONOUT$.md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("CLOCK$.md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("nul"), None).is_err());
        assert!(verify_save_target(&dir.path().join("lpt1.markdown"), None).is_err());
        assert!(verify_save_target(&dir.path().join("notes.md:stream"), None).is_err());
        assert!(verify_save_target(&dir.path().join("bad\tname.md"), None).is_err());
        assert!(verify_save_target(&dir.path().join("bad.md."), None).is_err());
        assert!(verify_save_target(&dir.path().join("bad.md "), None).is_err());

        let mismatch = verify_save_target(&dir.path().join("ok.md"), Some(other.path()));
        assert_eq!(
            mismatch.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn test_verify_save_target_rejects_directory_target() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("folder.md");
        std::fs::create_dir(&sub).unwrap();
        let err = verify_save_target(&sub, None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn test_verify_save_target_rejects_symlink_escape() {
        let dir = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        let victim = outside.path().join("victim.md");
        std::fs::write(&victim, "original").unwrap();
        let link = dir.path().join("escape.md");

        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&victim, &link).is_ok();
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_file(&victim, &link).is_ok();

        if created {
            let err = verify_save_target(&link, None).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "original");
        }
    }

    #[test]
    fn test_normalize_save_as_path() {
        let dir = TempDir::new().unwrap();
        let no_ext = dir.path().join("notes");
        assert_eq!(
            normalize_save_as_path(&no_ext).unwrap(),
            dir.path().join("notes.md")
        );
        let ok_md = dir.path().join("guide.markdown");
        assert_eq!(normalize_save_as_path(&ok_md).unwrap(), ok_md);

        assert!(normalize_save_as_path(&dir.path().join("evil.exe")).is_err());
        assert!(normalize_save_as_path(&dir.path().join("page.html")).is_err());
        assert!(normalize_save_as_path(&dir.path().join("AUX.md")).is_err());
        assert!(normalize_save_as_path(&dir.path().join("notes:stream.md")).is_err());
        assert!(normalize_save_as_path(&dir.path().join("NUL .md")).is_err());
        assert!(normalize_save_as_path(&dir.path().join("bad*name.md")).is_err());
        assert!(normalize_save_as_path(Path::new(r"\\server\share\notes.md")).is_err());
    }

    #[test]
    fn test_read_detailed_and_fingerprint_reject_symlink_and_directory() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("folder.md");
        std::fs::create_dir(&sub).unwrap();
        assert!(read_markdown_file_detailed(&sub, MAX_MARKDOWN_FILE_BYTES).is_err());
        assert!(fingerprint_file(&sub, MAX_MARKDOWN_FILE_BYTES).is_err());

        let outside = TempDir::new().unwrap();
        let target = outside.path().join("secret.md");
        std::fs::write(&target, "# Secret").unwrap();
        let link = dir.path().join("sym.md");
        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&target, &link).is_ok();
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_file(&target, &link).is_ok();
        if created {
            assert_eq!(
                read_markdown_file_detailed(&link, MAX_MARKDOWN_FILE_BYTES)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                fingerprint_file(&link, MAX_MARKDOWN_FILE_BYTES)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
        }
    }

    #[test]
    fn test_fingerprint_detects_single_byte_change() {
        let a = compute_fingerprint(b"# Hello world");
        let b = compute_fingerprint(b"# Hello worle");
        let c = compute_fingerprint(b"# Hello world");
        assert_eq!(a, c);
        assert_ne!(a, b);
    }

    #[test]
    fn test_save_pasted_image_validates_magic_bytes_and_writes_atomically() {
        let dir = TempDir::new().unwrap();
        let doc = dir.path().join("notes.md");
        std::fs::write(&doc, "# Notes").unwrap();

        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let rel = save_pasted_image(&doc, "assets", "image/png", png).unwrap();
        assert!(rel.starts_with("assets/image-"));
        assert!(rel.ends_with(".png"));
        let saved_bytes = std::fs::read(dir.path().join(&rel)).unwrap();
        assert_eq!(saved_bytes, png);

        // Spoofed non-image payload must be rejected.
        assert!(save_pasted_image(&doc, "assets", "image/png", b"not a png at all").is_err());
        // Path traversal folder name falls back safely to `assets`.
        let safe_rel = save_pasted_image(&doc, "../../evil", "image/png", png).unwrap();
        assert!(safe_rel.starts_with("assets/image-"));
    }

    #[cfg(unix)]
    #[test]
    fn test_atomic_write_preserves_existing_file_mode_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("perms.md");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();

        atomic_write_file(&target, None, b"new", 1024).unwrap();
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }
}
