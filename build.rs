use std::path::PathBuf;
use std::process::Command;

fn parse_theme_display_name(id: &str, css: &str) -> String {
    for line in css.lines().take(5) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("/*") {
            let inner = rest.trim_end_matches("*/").trim();
            if let Some(name) = inner.strip_prefix("@name:") {
                let name = name.trim();
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
    }
    id.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn generate_builtin_themes(manifest_dir: &std::path::Path, out_dir: &std::path::Path) {
    println!("cargo:rerun-if-changed=themes");
    let themes_dir = manifest_dir.join("themes");
    let mut entries: Vec<(String, String, String)> = Vec::new();

    if let Ok(read_dir) = std::fs::read_dir(&themes_dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            let is_css = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
            if !is_css || !path.is_file() {
                continue;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let id: String = stem
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if id.is_empty() {
                continue;
            }
            let css = std::fs::read_to_string(&path).unwrap_or_default();
            let name = parse_theme_display_name(&id, &css);
            entries.push((id, name, css));
        }
    }

    entries.sort_by(|a, b| match (a.0 == "default", b.0 == "default") {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.0.cmp(&b.0),
    });

    let mut out = String::from("pub const BUILTIN_THEMES: &[(&str, &str, &str)] = &[\n");
    for (id, name, css) in &entries {
        out.push_str(&format!("    ({:?}, {:?}, {:?}),\n", id, name, css));
    }
    out.push_str("];\n");

    std::fs::write(out_dir.join("builtin_themes.rs"), out).expect("write builtin_themes.rs");
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    generate_builtin_themes(&manifest_dir, &out_dir);

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon_path = manifest_dir.join("assets").join("icon.ico");
    if !icon_path.exists() {
        println!("cargo:warning=assets/icon.ico missing; skipping Win32 resource");
        return;
    }

    let pkg_ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.11.0".to_string());
    let core_ver = pkg_ver.split('-').next().unwrap_or(&pkg_ver);
    let mut ver_parts = core_ver.split('.');
    let maj: u16 = ver_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let min: u16 = ver_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let pat: u16 = ver_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let rc_ver = format!("{maj},{min},{pat},0");

    let icon_escaped = icon_path.to_string_lossy().replace('\\', "/");
    let rc_content = format!(
        r#"1 ICON "{icon_escaped}"

1 VERSIONINFO
FILEVERSION {rc_ver}
PRODUCTVERSION {rc_ver}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "FileDescription", "CaelMark Markdown Viewer & Editor"
            VALUE "FileVersion", "{pkg_ver}"
            VALUE "InternalName", "caelmark"
            VALUE "OriginalFilename", "caelmark.exe"
            VALUE "ProductName", "CaelMark"
            VALUE "ProductVersion", "{pkg_ver}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let rc_path = out_dir.join("caelmark.rc");
    let res_path = out_dir.join("caelmark.res");
    std::fs::write(&rc_path, rc_content).expect("write caelmark.rc");

    let status = Command::new("rc.exe")
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bin=caelmark={}", res_path.display());
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with status {s}; icon resource skipped");
        }
        Err(e) => {
            println!("cargo:warning=rc.exe not invoked ({e}); icon resource skipped");
        }
    }
}
