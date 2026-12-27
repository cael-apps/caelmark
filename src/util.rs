use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static WEBKIT_COMPOSITING_ENV_SET: AtomicBool = AtomicBool::new(false);

/// Records that CaelMark itself set `WEBKIT_DISABLE_COMPOSITING_MODE` at startup so child
/// processes do not inherit our process-local WebKit GPU preference.
pub fn mark_webkit_compositing_env_set() {
    WEBKIT_COMPOSITING_ENV_SET.store(true, Ordering::Release);
}

/// Strips `WEBKIT_DISABLE_COMPOSITING_MODE` from a child `Command` if CaelMark set it.
pub fn scrub_child_env(cmd: &mut std::process::Command) {
    if WEBKIT_COMPOSITING_ENV_SET.load(Ordering::Acquire) {
        cmd.env_remove("WEBKIT_DISABLE_COMPOSITING_MODE");
    }
}

/// Encodes a string slice as a null-terminated UTF-16 vector for Windows APIs.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Platform-aware path equality: case-insensitive on Windows, exact on Unix.
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(target_os = "windows"))]
    {
        a == b
    }
}

fn is_verbatim_drive_suffix(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

/// Strips a local Windows verbatim drive prefix (`\\?\C:\...`) while preserving
/// `\\?\UNC\...`, `\\?\GLOBALROOT\...`, `\\?\Volume{...}\...`, and any other non-drive verbatim paths.
pub fn strip_verbatim_str(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if is_verbatim_drive_suffix(rest) {
            return rest.to_string();
        }
    }
    s.into_owned()
}

/// Returns a `PathBuf` with any local Windows verbatim drive prefix (`\\?\C:\...`) removed.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if is_verbatim_drive_suffix(rest) {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Lexically collapses `.` and `Normal + ..` segments without touching the filesystem.
pub fn lexical_normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(any(target_os = "windows", test))]
fn is_allowed_windows_reparse_tag(tag: u32) -> bool {
    const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
    const IO_REPARSE_TAG_CLOUD_MASK: u32 = 0x0000_F000;
    tag == IO_REPARSE_TAG_WOF || (tag & !IO_REPARSE_TAG_CLOUD_MASK) == IO_REPARSE_TAG_CLOUD
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_find_query(s: &str) -> Option<String> {
    let (prefix, rest) = if let Some(after) = s.strip_prefix(r"\\?\") {
        // Only allow verbatim local drive paths (`\\?\C:\...`), never `\\?\UNC\...` or device namespaces.
        let b = after.as_bytes();
        if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
            return None;
        }
        (r"\\?\", after)
    } else {
        ("", s)
    };
    let trimmed = rest.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() || trimmed.contains('*') || trimmed.contains('?') {
        return None;
    }
    // Preserve bare drive root `C:\` instead of trimming to `C:`.
    let b = trimmed.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return Some(format!("{prefix}{trimmed}\\"));
    }
    Some(format!("{prefix}{trimmed}"))
}

#[cfg(target_os = "windows")]
fn windows_reparse_tag(path: &Path) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let s = path.to_string_lossy();
    let query = normalize_windows_find_query(&s)?;
    let wide = to_wide_null(&query);
    let mut data = WIN32_FIND_DATAW::default();
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut data) }.ok()?;
    let _ = unsafe { FindClose(handle) };
    Some(data.dwReserved0)
}

/// Returns `true` if `path`/`meta` is a symbolic link or a disallowed Windows reparse point.
///
/// On Windows, allows ONLY known-safe Microsoft cloud placeholder tags (`IO_REPARSE_TAG_CLOUD*`,
/// used by OneDrive Files On-Demand / iCloud / Dropbox) and NTFS transparent compression
/// (`IO_REPARSE_TAG_WOF`). Symlinks, mount points/junctions, DFS, NFS, AppExecLink, and all
/// unknown or unreadable reparse tags are rejected (fail closed).
#[cfg(target_os = "windows")]
pub fn is_symlink_or_reparse_path(path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    if meta.file_type().is_symlink() {
        return true;
    }
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return match windows_reparse_tag(path) {
            Some(tag) => !is_allowed_windows_reparse_tag(tag),
            None => true,
        };
    }
    false
}

/// Returns `true` if `meta` is a symbolic link.
#[cfg(not(target_os = "windows"))]
pub fn is_symlink_or_reparse_path(_path: &Path, meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Returns `true` if `s` contains Unicode bidirectional formatting controls that could visually
/// disguise URLs or filenames in confirmation dialogs and previews.
pub fn contains_bidi_control(s: &str) -> bool {
    s.chars().any(is_bidi_control)
}

/// Removes Unicode bidirectional formatting controls from a display string.
pub fn strip_bidi_controls(s: &str) -> String {
    if !contains_bidi_control(s) {
        return s.to_string();
    }
    s.chars().filter(|&c| !is_bidi_control(c)).collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Splits an HTML `srcset` attribute into candidate entries without breaking commas
/// inside `data:<mime>;base64,<payload>` URIs.
pub fn split_srcset_candidates(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let is_data_uri = raw[start..]
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case("data:"));
        let mut saw_data_comma = false;
        while i < bytes.len() {
            if bytes[i] == b',' {
                if is_data_uri && !saw_data_comma {
                    saw_data_comma = true;
                    i += 1;
                    continue;
                }
                break;
            }
            i += 1;
        }
        let entry = raw[start..i].trim();
        if !entry.is_empty() {
            out.push(entry);
        }
        if i < bytes.len() && bytes[i] == b',' {
            i += 1;
        }
    }
    out
}

/// Checks if `path` or ANY of its ancestor components is a symlink/junction whose target
/// (including multi-hop local symlink chains and intermediate ancestor symlinks up to 8 hops)
/// resolves to a UNC or raw device path, without traversing over the network.
pub fn symlink_targets_unc(path: &Path) -> bool {
    let mut remaining_hops = 8usize;
    if path_components_target_unc(path, &mut remaining_hops) {
        return true;
    }
    // Also check lexically normalized form for non-verbatim paths containing `.` or `..`
    // so `nonexistent\..\unc_junction\a.md` cannot bypass the ancestor check before Win32
    // collapses `..` internally.
    let raw = path.to_string_lossy();
    if !raw.starts_with(r"\\?\")
        && path.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        let normalized = lexical_normalize_path(path);
        if normalized != path {
            let mut norm_hops = 8usize;
            if path_components_target_unc(&normalized, &mut norm_hops) {
                return true;
            }
        }
    }
    false
}

fn path_components_target_unc(path: &Path, remaining_hops: &mut usize) -> bool {
    if crate::protocol::is_unc_path_str(&path.to_string_lossy()) {
        return true;
    }
    let mut prefix = PathBuf::new();
    for comp in path.components() {
        prefix.push(comp.as_os_str());
        if matches!(
            comp,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&prefix) else {
            return false;
        };
        if !is_symlink_or_reparse_path(&prefix, &meta) {
            continue;
        }
        // Fail closed if `read_link` errors on a blocked non-cloud/non-WOF reparse point
        // (e.g., DFS, NFS, or an unreadable junction/symlink).
        let Ok(target) = std::fs::read_link(&prefix) else {
            return true;
        };
        if crate::protocol::is_unc_path_str(&target.to_string_lossy()) {
            return true;
        }
        if *remaining_hops == 0 {
            // Exceeded hop limit (likely symlink loop) — treat defensively as blocked.
            return true;
        }
        *remaining_hops -= 1;
        let resolved = if target.is_absolute() {
            target
        } else if let Some(parent) = prefix.parent() {
            parent.join(target)
        } else {
            target
        };
        if crate::protocol::is_unc_path_str(&resolved.to_string_lossy()) {
            return true;
        }
        if path_components_target_unc(&resolved, remaining_hops) {
            return true;
        }
        // Also check the lexically normalized form of non-verbatim symlink targets so a
        // target like `nonexistent\..\unc_junction` cannot bypass the check before Win32
        // collapses `..` internally.
        let resolved_raw = resolved.to_string_lossy();
        if !resolved_raw.starts_with(r"\\?\")
            && resolved.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )
            })
        {
            let norm_resolved = lexical_normalize_path(&resolved);
            if norm_resolved != resolved
                && path_components_target_unc(&norm_resolved, remaining_hops)
            {
                return true;
            }
        }
        prefix = resolved;
    }
    false
}

/// Opens a local file for reading without following a trailing symbolic link on Unix
/// (`O_NOFOLLOW` with architecture-exact kernel constants), closing symlink-swap TOCTOU
/// windows between `symlink_metadata()` and `open()`.
pub fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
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
    opts.open(path)
}

/// Checks whether any path component strictly below `base` down to `target` is a symlink or
/// Windows reparse point. Returns `false` if `target` is not lexically beneath `base`.
pub fn has_relative_symlink_component(base: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(base) else {
        return false;
    };
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        cur.push(comp.as_os_str());
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if is_symlink_or_reparse_path(&cur, &meta) {
                return true;
            }
        }
    }
    false
}

/// Validates that `path` is not a UNC or raw device path both before and after canonicalization.
///
/// Checking before `std::fs::canonicalize` prevents outbound SMB/NTLM handshakes to remote shares,
/// and checking before `strip_verbatim` catches junctions or symlinks that resolve to UNC or device targets.
pub fn canonical_local_path(path: &Path) -> Result<PathBuf, PathBuf> {
    if crate::protocol::is_unc_path_str(&path.to_string_lossy()) || symlink_targets_unc(path) {
        return Err(path.to_path_buf());
    }
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if crate::protocol::is_unc_path_str(&canon.to_string_lossy()) {
        return Err(canon);
    }
    let clean = strip_verbatim(&canon);
    if crate::protocol::is_unc_path_str(&clean.to_string_lossy()) {
        return Err(clean);
    }
    Ok(clean)
}

#[derive(Debug, Clone)]
pub enum LocalFileError {
    UncBlocked(PathBuf),
    SymlinkBlocked(PathBuf),
    NotFound(PathBuf),
    NotAFile(PathBuf),
    Io(String),
}

/// Validates a local regular file WITHOUT following symlinks or disallowed reparse points,
/// checking `symlink_metadata` *before* `canonicalize` so symlinks cannot bypass validation
/// or redirect to non-Markdown targets.
pub fn canonical_local_regular_file(path: &Path) -> Result<PathBuf, LocalFileError> {
    if crate::protocol::is_unc_path_str(&path.to_string_lossy()) || symlink_targets_unc(path) {
        return Err(LocalFileError::UncBlocked(path.to_path_buf()));
    }
    let pre_meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(LocalFileError::NotFound(path.to_path_buf()));
        }
        Err(e) => return Err(LocalFileError::Io(e.to_string())),
    };
    if is_symlink_or_reparse_path(path, &pre_meta) {
        return Err(LocalFileError::SymlinkBlocked(path.to_path_buf()));
    }
    if !pre_meta.file_type().is_file() {
        return Err(LocalFileError::NotAFile(path.to_path_buf()));
    }
    let clean = canonical_local_path(path).map_err(LocalFileError::UncBlocked)?;
    let clean_meta = std::fs::symlink_metadata(&clean).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            LocalFileError::NotFound(clean.clone())
        } else {
            LocalFileError::Io(e.to_string())
        }
    })?;
    if is_symlink_or_reparse_path(&clean, &clean_meta) {
        return Err(LocalFileError::SymlinkBlocked(clean));
    }
    if !clean_meta.file_type().is_file() {
        return Err(LocalFileError::NotAFile(clean));
    }
    Ok(clean)
}

/// Ensures `dir` is a safe local directory (no UNC/device path, no NTFS ADS colon, no
/// symlink/reparse point in the app-owned tail below `base` or at the leaf), creating it if
/// missing and re-verifying after creation.
pub fn ensure_safe_dir_with_base(base: Option<&Path>, dir: &Path) -> Result<(), String> {
    let raw = dir.to_string_lossy();
    if cael_core::util::is_unc_or_device_path_str(&raw)
        || cael_core::util::has_ntfs_ads_colon(dir)
        || cael_core::util::symlink_targets_unc(dir)
    {
        return Err("Invalid directory path".to_string());
    }
    if let Some(b) = base {
        if has_relative_symlink_component(b, dir) {
            return Err("Invalid directory path".to_string());
        }
    }
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_symlink_or_reparse_path(dir, &meta) || !meta.file_type().is_dir() {
                return Err("Invalid directory path".to_string());
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
            if cael_core::util::symlink_targets_unc(dir) {
                return Err("Invalid directory path".to_string());
            }
            if let Some(b) = base {
                if has_relative_symlink_component(b, dir) {
                    return Err("Invalid directory path".to_string());
                }
            }
            let meta = std::fs::symlink_metadata(dir).map_err(|err| err.to_string())?;
            if is_symlink_or_reparse_path(dir, &meta) || !meta.file_type().is_dir() {
                return Err("Invalid directory path".to_string());
            }
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Validates a 3-level app-owned directory such as `<config_dir>/<publisher>/<app>/locales`
/// or `<config_dir>/<publisher>/<app>/themes` without rejecting legitimate OS-level symlinks
/// above `<config_dir>`.
pub fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    let base = dir.parent().and_then(Path::parent).and_then(Path::parent);
    ensure_safe_dir_with_base(base, dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_windows_reparse_tag_allowlist() {
        // Allowed: WOF transparent compression + Cloud Filter placeholders (OneDrive/iCloud/Dropbox)
        assert!(is_allowed_windows_reparse_tag(0x8000_0017)); // IO_REPARSE_TAG_WOF
        assert!(is_allowed_windows_reparse_tag(0x9000_001A)); // IO_REPARSE_TAG_CLOUD
        assert!(is_allowed_windows_reparse_tag(0x9000_101A)); // IO_REPARSE_TAG_CLOUD_1
        assert!(is_allowed_windows_reparse_tag(0x9000_F01A)); // IO_REPARSE_TAG_CLOUD_F

        // Blocked: symlinks, mount points/junctions, DFS, NFS, AppExecLink, unknown
        assert!(!is_allowed_windows_reparse_tag(0xA000_000C)); // IO_REPARSE_TAG_SYMLINK
        assert!(!is_allowed_windows_reparse_tag(0xA000_0003)); // IO_REPARSE_TAG_MOUNT_POINT
        assert!(!is_allowed_windows_reparse_tag(0x8000_000A)); // IO_REPARSE_TAG_DFS
        assert!(!is_allowed_windows_reparse_tag(0x8000_0014)); // IO_REPARSE_TAG_NFS
        assert!(!is_allowed_windows_reparse_tag(0x8000_001B)); // IO_REPARSE_TAG_APPEXECLINK
        assert!(!is_allowed_windows_reparse_tag(0x1234_5678)); // unknown third-party
    }

    #[test]
    fn test_to_wide_null_and_strip_verbatim() {
        assert_eq!(to_wide_null("ab"), vec![b'a' as u16, b'b' as u16, 0]);
        assert_eq!(to_wide_null(""), vec![0]);

        let verbatim = Path::new(r"\\?\C:\docs\README.md");
        assert_eq!(strip_verbatim_str(verbatim), r"C:\docs\README.md");
        assert_eq!(
            strip_verbatim(verbatim),
            PathBuf::from(r"C:\docs\README.md")
        );

        let unc = Path::new(r"\\?\UNC\server\share\README.md");
        assert_eq!(strip_verbatim_str(unc), r"\\?\UNC\server\share\README.md");
        assert_eq!(strip_verbatim(unc), unc);

        let globalroot = Path::new(r"\\?\GLOBALROOT\Device\Mup\a\b");
        assert_eq!(
            strip_verbatim_str(globalroot),
            r"\\?\GLOBALROOT\Device\Mup\a\b"
        );
        assert_eq!(strip_verbatim(globalroot), globalroot);

        let volume = Path::new(r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\a.md");
        assert_eq!(strip_verbatim(volume), volume);
    }

    #[test]
    fn test_canonical_local_path_blocks_unc_and_device_paths() {
        assert_eq!(
            canonical_local_path(Path::new(r"\\server\share\a.md")),
            Err(PathBuf::from(r"\\server\share\a.md"))
        );
        assert_eq!(
            canonical_local_path(Path::new(r"\\?\GLOBALROOT\Device\Mup\a\b")),
            Err(PathBuf::from(r"\\?\GLOBALROOT\Device\Mup\a\b"))
        );
        assert_eq!(
            canonical_local_path(Path::new(r"\\.\PhysicalDrive0")),
            Err(PathBuf::from(r"\\.\PhysicalDrive0"))
        );

        let dir = TempDir::new().unwrap();
        let file = dir.path().join("doc.md");
        std::fs::write(&file, "# hi").unwrap();
        let ok = canonical_local_path(&file).expect("local file should succeed");
        assert!(!ok.to_string_lossy().starts_with(r"\\?\"));
        assert!(ok.is_file());
    }

    #[test]
    fn test_bidi_controls_and_srcset_candidate_splitting() {
        let spoof = "https://evil.com/\u{202E}txt.exe";
        assert!(contains_bidi_control(spoof));
        assert_eq!(strip_bidi_controls(spoof), "https://evil.com/txt.exe");
        assert!(!contains_bidi_control("https://example.com/normal.md"));

        let srcset =
            "data:image/png;base64,iVBORw0= 1x, assets/my pic.png 2x, https://example.com/a.webp";
        let parts = split_srcset_candidates(srcset);
        assert_eq!(
            parts,
            vec![
                "data:image/png;base64,iVBORw0= 1x",
                "assets/my pic.png 2x",
                "https://example.com/a.webp",
            ]
        );
    }

    #[test]
    fn test_windows_find_query_and_lexical_normalize_edge_cases() {
        assert_eq!(
            normalize_windows_find_query(r"\\?\C:\Docs\OneDrive\note.md"),
            Some(r"\\?\C:\Docs\OneDrive\note.md".to_string())
        );
        assert_eq!(
            normalize_windows_find_query(r"\\?\C:\Docs\OneDrive\"),
            Some(r"\\?\C:\Docs\OneDrive".to_string())
        );
        assert_eq!(
            normalize_windows_find_query(r"C:\\\\"),
            Some(r"C:\".to_string())
        );
        assert_eq!(
            normalize_windows_find_query(r"\\?\C:\"),
            Some(r"\\?\C:\".to_string())
        );
        // Must reject UNC verbatim, device namespaces, and wildcards.
        assert_eq!(
            normalize_windows_find_query(r"\\?\UNC\server\share\a.md"),
            None
        );
        assert_eq!(
            normalize_windows_find_query(r"\\?\GLOBALROOT\Device\Mup"),
            None
        );
        assert_eq!(normalize_windows_find_query(r"C:\docs\*.md"), None);
        assert_eq!(normalize_windows_find_query(r"\\?\C:\docs\a?.md"), None);

        #[cfg(target_os = "windows")]
        {
            let collapsed =
                lexical_normalize_path(Path::new(r"C:\docs\nonexistent\..\junction\a.md"));
            assert_eq!(collapsed, PathBuf::from(r"C:\docs\junction\a.md"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let collapsed = lexical_normalize_path(Path::new("/docs/nonexistent/../junction/a.md"));
            assert_eq!(collapsed, PathBuf::from("/docs/junction/a.md"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_open_nofollow_rejects_symlink() {
        let dir = TempDir::new().unwrap();
        let real = dir.path().join("real.txt");
        let link = dir.path().join("link.txt");
        std::fs::write(&real, b"ok").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(open_nofollow(&real).is_ok());
        assert!(open_nofollow(&link).is_err());
    }

    #[cfg(unix)]
    fn try_create_dir_symlink(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[cfg(windows)]
    fn try_create_dir_symlink(target: &Path, link: &Path) -> bool {
        match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => true,
            Err(err) if err.raw_os_error() == Some(1314) => {
                eprintln!("Skipping symlink test on Windows without symlink privilege: {err}");
                false
            }
            Err(err) => {
                eprintln!("Skipping symlink test on Windows: {err}");
                false
            }
        }
    }

    #[test]
    fn ensure_safe_dir_rejects_unc_and_device_paths() {
        for bad in [
            r"\\server\share\Cael\CaelMark\locales",
            r"\\?\UNC\server\share\Cael\CaelMark\locales",
            r"//server/share/Cael/CaelMark/locales",
            r"\\.\pipe\caelmark",
        ] {
            let p = Path::new(bad);
            assert!(
                ensure_safe_dir(p).is_err(),
                "expected UNC/device rejection for {bad}"
            );
        }
    }

    #[test]
    fn ensure_safe_dir_rejects_ntfs_ads_colon() {
        let tmp = TempDir::new().expect("tempdir");
        let ads = tmp
            .path()
            .join("Cael")
            .join("CaelMark")
            .join("locales:stream");
        assert!(ensure_safe_dir(&ads).is_err());
        assert!(ensure_safe_dir(Path::new(r"C:\safe\Cael\CaelMark\locales:ads")).is_err());
    }

    #[test]
    fn ensure_safe_dir_creates_and_accepts_regular_dir() {
        let tmp = TempDir::new().expect("tempdir");
        let target = tmp.path().join("Cael").join("CaelMark").join("locales");
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &target).is_ok());
        assert!(target.is_dir());
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &target).is_ok());
    }

    #[test]
    fn ensure_safe_dir_rejects_regular_file() {
        let tmp = TempDir::new().expect("tempdir");
        let app_dir = tmp.path().join("Cael").join("CaelMark");
        std::fs::create_dir_all(&app_dir).expect("create app dir");
        let file_path = app_dir.join("locales");
        std::fs::write(&file_path, b"not a directory").expect("write file");
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &file_path).is_err());
    }

    #[test]
    fn ensure_safe_dir_rejects_symlink_in_app_owned_tail() {
        let tmp = TempDir::new().expect("tempdir");
        let real_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&real_dir).expect("create real dir");
        let pub_link = tmp.path().join("Cael");
        if !try_create_dir_symlink(&real_dir, &pub_link) {
            return;
        }
        let target = pub_link.join("CaelMark").join("locales");
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &target).is_err());
        assert!(
            !real_dir.join("CaelMark").exists(),
            "create_dir_all must not follow a symlinked publisher dir"
        );
    }

    #[test]
    fn ensure_safe_dir_rejects_symlink_leaf() {
        let tmp = TempDir::new().expect("tempdir");
        let real_dir = tmp.path().join("real_locales");
        std::fs::create_dir_all(&real_dir).expect("create real dir");
        let app_dir = tmp.path().join("Cael").join("CaelMark");
        std::fs::create_dir_all(&app_dir).expect("create app dir");
        let leaf_link = app_dir.join("locales");
        if !try_create_dir_symlink(&real_dir, &leaf_link) {
            return;
        }
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &leaf_link).is_err());
    }
}
