use std::path::{Path, PathBuf};

/// Encodes a string slice as a null-terminated UTF-16 vector for Windows APIs.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Strips a local Windows verbatim prefix (`\\?\C:\...`) while preserving `\\?\UNC\...`.
pub fn strip_verbatim_str(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.to_ascii_uppercase().starts_with(r"UNC\") {
            s.into_owned()
        } else {
            rest.to_string()
        }
    } else {
        s.into_owned()
    }
}

/// Returns a `PathBuf` with any local Windows verbatim prefix (`\\?\`) removed.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if !rest.to_ascii_uppercase().starts_with(r"UNC\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Validates that `path` is not a UNC or raw device path both before and after canonicalization.
///
/// Checking before `std::fs::canonicalize` prevents outbound SMB/NTLM handshakes to remote shares,
/// and checking after catches junctions or symlinks that resolve to UNC or device targets.
pub fn canonical_local_path(path: &Path) -> Result<PathBuf, PathBuf> {
    if crate::protocol::is_unc_path_str(&path.to_string_lossy()) {
        return Err(path.to_path_buf());
    }
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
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
