use std::path::{Path, PathBuf};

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

/// Returns `true` if `meta` represents a symlink or Windows reparse point.
pub fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Checks if `path` or ANY of its ancestor components is a symlink/junction whose target
/// (including multi-hop local symlink chains up to 8 hops) resolves to a UNC or raw device path,
/// without traversing over the network.
pub fn symlink_targets_unc(path: &Path) -> bool {
    const MAX_HOPS: usize = 8;
    let mut prefix = PathBuf::new();
    for comp in path.components() {
        prefix.push(comp.as_os_str());
        if matches!(
            comp,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) {
            continue;
        }
        if single_link_chain_targets_unc(&prefix, MAX_HOPS) {
            return true;
        }
    }
    false
}

fn single_link_chain_targets_unc(start: &Path, max_hops: usize) -> bool {
    let mut current = start.to_path_buf();
    for _ in 0..max_hops {
        let Ok(meta) = std::fs::symlink_metadata(&current) else {
            return false;
        };
        if !is_symlink_or_reparse(&meta) {
            return false;
        }
        let Ok(target) = std::fs::read_link(&current) else {
            return false;
        };
        if crate::protocol::is_unc_path_str(&target.to_string_lossy()) {
            return true;
        }
        current = if target.is_absolute() {
            target
        } else if let Some(parent) = current.parent() {
            parent.join(target)
        } else {
            target
        };
        if crate::protocol::is_unc_path_str(&current.to_string_lossy()) {
            return true;
        }
    }
    // Exceeded hop limit (likely symlink loop) — treat defensively as blocked.
    true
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
            if is_symlink_or_reparse(&meta) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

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
}
