use crate::assets;
use crate::markdown::{self, RenderedDocument};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/builtin_themes.rs"));

const MAX_USER_CSS_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    pub is_user: bool,
}

pub fn user_themes_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "windows")]
    {
        base.join("Cael").join("CaelMark").join("themes")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("cael").join("caelmark").join("themes")
    }
}

pub fn custom_css_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "windows")]
    {
        base.join("Cael").join("CaelMark").join("custom.css")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("cael").join("caelmark").join("custom.css")
    }
}

pub fn sanitize_theme_id(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        "default".to_string()
    } else {
        clean
    }
}

pub fn parse_theme_display_name(id: &str, css: &str) -> String {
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

pub fn list_themes_with_dir(user_dir: &Path) -> Vec<ThemeInfo> {
    let mut themes: Vec<ThemeInfo> = BUILTIN_THEMES
        .iter()
        .map(|(id, name, _)| ThemeInfo {
            id: (*id).to_string(),
            name: (*name).to_string(),
            is_user: false,
        })
        .collect();

    let mut extra_user: Vec<ThemeInfo> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(user_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_css = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
            if !is_css || !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let id = sanitize_theme_id(stem);
            if id.is_empty() {
                continue;
            }
            let css = read_capped_text(&path);
            let name = parse_theme_display_name(&id, &css);
            if let Some(existing) = themes.iter_mut().find(|t| t.id == id) {
                existing.name = name;
                existing.is_user = true;
            } else if !extra_user.iter().any(|t| t.id == id) {
                extra_user.push(ThemeInfo {
                    id,
                    name,
                    is_user: true,
                });
            }
        }
    }

    extra_user.sort_by(|a, b| a.id.cmp(&b.id));
    themes.extend(extra_user);
    themes
}

pub fn list_themes() -> Vec<ThemeInfo> {
    list_themes_with_dir(&user_themes_dir())
}

fn read_capped_text(path: &Path) -> String {
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    if file
        .take(MAX_USER_CSS_BYTES as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn resolve_theme_css_with_dir(id: &str, user_dir: &Path) -> String {
    let clean = sanitize_theme_id(id);
    let user_file = user_dir.join(format!("{clean}.css"));
    if user_file.is_file() {
        let css = read_capped_text(&user_file);
        if !css.is_empty() {
            return css;
        }
    }
    if let Some((_, _, css)) = BUILTIN_THEMES.iter().find(|(bid, _, _)| *bid == clean) {
        return (*css).to_string();
    }
    BUILTIN_THEMES
        .iter()
        .find(|(bid, _, _)| *bid == "default")
        .map(|(_, _, css)| (*css).to_string())
        .unwrap_or_default()
}

pub fn resolve_theme_css(id: &str) -> String {
    resolve_theme_css_with_dir(id, &user_themes_dir())
}

pub fn load_custom_css_from(path: &Path) -> String {
    if !path.is_file() {
        return String::new();
    }
    read_capped_text(path)
}

pub fn load_custom_css() -> String {
    load_custom_css_from(&custom_css_path())
}

fn escape_html_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn neutralize_style_close(css: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let needle = "</style";
    if !lower.contains(needle) {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len() + 8);
    let mut last = 0;
    for (idx, _) in lower.match_indices(needle) {
        out.push_str(&css[last..idx]);
        out.push_str(r"<\/style");
        last = idx + needle.len();
    }
    out.push_str(&css[last..]);
    out
}

pub fn export_standalone_html(
    title: &str,
    effective_theme: &str,
    theme_css: &str,
    custom_css: &str,
    doc: &RenderedDocument,
    include_frontmatter: bool,
) -> String {
    let viewer_css = neutralize_style_close(
        &assets::get_asset("/viewer.css")
            .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
            .unwrap_or_default(),
    );
    let syntax_css = neutralize_style_close(markdown::syntax_theme_css());
    let safe_theme_css = neutralize_style_close(theme_css);
    let safe_custom_css = neutralize_style_close(custom_css);
    let safe_theme = if effective_theme == "dark" {
        "dark"
    } else {
        "light"
    };

    let fm_html = if include_frontmatter && !doc.frontmatter.is_empty() {
        let mut rows = String::new();
        for entry in &doc.frontmatter {
            rows.push_str(&format!(
                "<tr><th>{}</th><td>{}</td></tr>",
                escape_html_text(&entry.key),
                escape_html_text(&entry.value)
            ));
        }
        format!(
            r#"<div id="frontmatter-bar"><details class="fm-details" open><summary class="fm-summary">Document Metadata ({})</summary><table class="fm-table"><tbody>{rows}</tbody></table></details></div>"#,
            doc.frontmatter.len()
        )
    } else {
        String::new()
    };

    let safe_title = escape_html_text(title);
    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="{safe_theme}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src https: data:;">
<title>{safe_title}</title>
<style>
{viewer_css}
{safe_theme_css}
{syntax_css}
{safe_custom_css}
html, body {{
  height: auto;
  overflow: auto;
}}
#doc-wrapper {{
  max-width: 860px;
  margin: 0 auto;
  padding: 36px 28px 64px;
}}
</style>
</head>
<body>
<main id="doc-wrapper">
  {fm_html}
  <article id="doc-content" class="markdown-body">{body}</article>
</main>
</body>
</html>"#,
        body = doc.html_body
    )
}

pub fn parse_hex_rgb(raw: &str) -> Option<(u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() == 6 && hex.is_ascii() {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some((r, g, b))
    } else if hex.len() == 3 && hex.is_ascii() {
        let r1 = u8::from_str_radix(&hex[0..1], 16).ok()?;
        let g1 = u8::from_str_radix(&hex[1..2], 16).ok()?;
        let b1 = u8::from_str_radix(&hex[2..3], 16).ok()?;
        Some((r1 * 17, g1 * 17, b1 * 17))
    } else {
        None
    }
}

pub fn parse_hex_colorref(raw: &str) -> Option<u32> {
    let (r, g, b) = parse_hex_rgb(raw)?;
    Some(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

fn find_css_var_in_block(block: &str, var_name: &str) -> Option<String> {
    for decl in block.split(';') {
        if let Some((lhs, rhs)) = decl.split_once(':') {
            if lhs.trim() == var_name {
                return Some(rhs.trim().to_string());
            }
        }
    }
    None
}

fn find_theme_block(theme_css: &str, dark: bool) -> Option<&str> {
    let needle = if dark {
        "data-theme=\"dark\""
    } else {
        "data-theme=\"light\""
    };
    let pos = theme_css.find(needle)?;
    let after = &theme_css[pos..];
    let open = after.find('{')?;
    let rest = &after[open + 1..];
    let close = rest.find('}')?;
    Some(&rest[..close])
}

pub fn extract_theme_bg_rgb(theme_css: &str, dark: bool) -> (u8, u8, u8) {
    let fallback = if dark { (0, 0, 0) } else { (255, 255, 255) };
    let Some(block) = find_theme_block(theme_css, dark) else {
        return fallback;
    };
    find_css_var_in_block(block, "--bg")
        .and_then(|v| parse_hex_rgb(&v))
        .unwrap_or(fallback)
}

pub fn extract_theme_titlebar_colors(theme_css: &str, dark: bool) -> (Option<u32>, Option<u32>) {
    let Some(block) = find_theme_block(theme_css, dark) else {
        return (None, None);
    };
    let bg = find_css_var_in_block(block, "--bg-toolbar")
        .or_else(|| find_css_var_in_block(block, "--bg"))
        .and_then(|v| parse_hex_colorref(&v));
    let fg = find_css_var_in_block(block, "--text").and_then(|v| parse_hex_colorref(&v));
    (bg, fg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::render_markdown;
    use tempfile::TempDir;

    #[test]
    fn test_builtin_themes_discovered_with_default_first() {
        let dir = TempDir::new().unwrap();
        let list = list_themes_with_dir(dir.path());
        assert!(!list.is_empty());
        assert_eq!(list[0].id, "default");
        assert_eq!(list[0].name, "Default");
        assert!(!list[0].is_user);

        for id in [
            "default",
            "catppuccin",
            "dracula",
            "github",
            "gruvbox",
            "high-contrast",
            "nord",
            "one-dark",
            "paper",
            "sepia",
            "solarized",
            "tokyo-night",
        ] {
            assert!(
                list.iter().any(|t| t.id == id),
                "Expected built-in theme '{id}' to be present"
            );
        }
    }

    #[test]
    fn test_user_themes_override_and_extend_builtins() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("my-custom.css"),
            "/* @name: My Custom */\nhtml[data-theme=\"light\"] { --bg: #fdf6e3; }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("nord.css"),
            "/* @name: Nord Custom */\nhtml[data-theme=\"dark\"] { --bg: #111111; }\n",
        )
        .unwrap();

        let list = list_themes_with_dir(dir.path());
        let nord = list.iter().find(|t| t.id == "nord").unwrap();
        assert_eq!(nord.name, "Nord Custom");
        assert!(nord.is_user);

        let custom = list.iter().find(|t| t.id == "my-custom").unwrap();
        assert_eq!(custom.name, "My Custom");
        assert!(custom.is_user);

        let resolved_nord = resolve_theme_css_with_dir("nord", dir.path());
        assert!(resolved_nord.contains("#111111"));

        let resolved_unknown = resolve_theme_css_with_dir("../evil", dir.path());
        assert!(resolved_unknown.contains("--bg:"));
    }

    #[test]
    fn test_load_custom_css_optional() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("custom.css");
        assert!(load_custom_css_from(&path).is_empty());

        std::fs::write(&path, "body { letter-spacing: 0.01em; }").unwrap();
        assert_eq!(
            load_custom_css_from(&path),
            "body { letter-spacing: 0.01em; }"
        );
    }

    #[test]
    fn test_export_standalone_html_inlines_css_and_body() {
        let doc = render_markdown(
            "---\nauthor: Test\n---\n\n# Export Title\n\n```rust\nlet x = 1;\n```\n",
        );
        let dir = TempDir::new().unwrap();
        let theme_css = resolve_theme_css_with_dir("paper", dir.path());
        let html = export_standalone_html(
            "My <Doc>",
            "light",
            &theme_css,
            "/* user-custom */",
            &doc,
            true,
        );

        assert!(html.contains("<title>My &lt;Doc&gt;</title>"));
        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("--bg: #fbf7ef;"));
        assert!(html.contains(".sy-"));
        assert!(html.contains("/* user-custom */"));
        assert!(html.contains("Document Metadata (1)"));
        assert!(html.contains("<main id=\"doc-wrapper\">"));
        assert!(html.contains("Export Title"));
        assert!(!html.contains(crate::protocol::MDAPP_ORIGIN));
    }

    #[test]
    fn test_parse_hex_colorref_and_extract_titlebar_colors() {
        assert_eq!(parse_hex_colorref("#0a0a0a"), Some(0x000a0a0a));
        assert_eq!(parse_hex_colorref("#0969da"), Some(0x00da6909));
        assert_eq!(parse_hex_colorref(" #abc "), Some(0x00ccbbaa));
        assert_eq!(parse_hex_colorref("rgb(0,0,0)"), None);
        assert_eq!(parse_hex_colorref("#12345"), None);

        let dir = TempDir::new().unwrap();
        let default_css = resolve_theme_css_with_dir("default", dir.path());
        assert_eq!(
            extract_theme_titlebar_colors(&default_css, true),
            (Some(0x000a0a0a), Some(0x00f6f3f0))
        );
        assert_eq!(
            extract_theme_titlebar_colors(&default_css, false),
            (Some(0x00f6f4f3), Some(0x0028231f))
        );

        let nord_css = resolve_theme_css_with_dir("nord", dir.path());
        assert_eq!(
            extract_theme_titlebar_colors(&nord_css, true),
            (Some(0x00362c27), Some(0x00f4efec))
        );

        assert_eq!(extract_theme_bg_rgb(&default_css, true), (0, 0, 0));
        assert_eq!(extract_theme_bg_rgb(&default_css, false), (255, 255, 255));
        assert_eq!(extract_theme_bg_rgb(&nord_css, true), (46, 52, 64));
        let paper_css = resolve_theme_css_with_dir("paper", dir.path());
        assert_eq!(extract_theme_bg_rgb(&paper_css, false), (251, 247, 239));
        assert_eq!(extract_theme_bg_rgb("", true), (0, 0, 0));
        assert_eq!(extract_theme_bg_rgb("", false), (255, 255, 255));
    }

    #[test]
    fn test_export_standalone_html_neutralizes_style_breakout_and_sets_csp() {
        let doc = render_markdown("# Safe Export");
        let html = export_standalone_html(
            "Doc",
            "light",
            "body { color: red; }</StYlE><script>alert(1)</script>",
            "</style><img src=x onerror=alert(2)>",
            &doc,
            false,
        );
        assert!(html.contains(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src https: data:;">"#
        ));
        assert_eq!(html.to_ascii_lowercase().matches("</style>").count(), 1);
        assert!(!html.contains("</StYlE><script>"));
        assert!(!html.contains("</style><img"));
        assert!(html.contains(r"<\/style><script>"));
    }

    #[test]
    fn test_all_builtin_themes_integrity() {
        const REQUIRED_VARS: &[&str] = &[
            "--bg",
            "--bg-elevated",
            "--bg-toolbar",
            "--bg-hover",
            "--bg-active",
            "--text",
            "--text-muted",
            "--border",
            "--border-muted",
            "--accent",
            "--accent-fg",
            "--code-bg",
            "--inline-code-bg",
            "--quote-border",
            "--table-alt",
            "--shadow",
            "--find-bg",
            "--find-active-bg",
            "--find-active-fg",
            "--alert-note",
            "--alert-tip",
            "--alert-important",
            "--alert-warning",
            "--alert-caution",
            "--scrollbar-track",
            "--scrollbar-thumb",
            "--scrollbar-thumb-hover",
        ];

        assert!(!BUILTIN_THEMES.is_empty());
        for &(id, name, css) in BUILTIN_THEMES {
            assert!(!id.is_empty());
            assert!(!name.is_empty(), "empty name for theme {id}");

            let mut depth = 0i32;
            let mut blocks = 0usize;
            for ch in css.chars() {
                if ch == '{' {
                    depth += 1;
                    blocks += 1;
                } else if ch == '}' {
                    depth -= 1;
                    assert!(depth >= 0, "unbalanced closing brace in theme {id}");
                }
            }
            assert_eq!(depth, 0, "unbalanced braces in theme {id}");
            assert!(blocks >= 2, "expected light and dark blocks in theme {id}");

            let light_block = find_theme_block(css, false)
                .unwrap_or_else(|| panic!("theme {id} missing light block"));
            let dark_block = find_theme_block(css, true)
                .unwrap_or_else(|| panic!("theme {id} missing dark block"));

            for var in REQUIRED_VARS {
                assert!(
                    find_css_var_in_block(light_block, var).is_some(),
                    "theme {id} light block missing {var}"
                );
                assert!(
                    find_css_var_in_block(dark_block, var).is_some(),
                    "theme {id} dark block missing {var}"
                );
            }

            let (l_bg, l_fg) = extract_theme_titlebar_colors(css, false);
            assert!(
                l_bg.is_some() && l_fg.is_some(),
                "theme {id} light titlebar colors invalid"
            );
            let (d_bg, d_fg) = extract_theme_titlebar_colors(css, true);
            assert!(
                d_bg.is_some() && d_fg.is_some(),
                "theme {id} dark titlebar colors invalid"
            );

            for (mode, block) in [("light", light_block), ("dark", dark_block)] {
                let hex = |var: &str| -> (u8, u8, u8) {
                    let raw = find_css_var_in_block(block, var)
                        .unwrap_or_else(|| panic!("theme {id} {mode} missing {var}"));
                    parse_hex_rgb(&raw)
                        .unwrap_or_else(|| panic!("theme {id} {mode} invalid hex {var}={raw}"))
                };
                let bg = hex("--bg");
                let bg_elev = hex("--bg-elevated");
                let bg_tb = hex("--bg-toolbar");
                let text = hex("--text");
                let muted = hex("--text-muted");
                let accent = hex("--accent");
                let accent_fg = hex("--accent-fg");

                for (label, fg_c, bg_c) in [
                    ("text/bg", text, bg),
                    ("text/bg-toolbar", text, bg_tb),
                    ("text-muted/bg", muted, bg),
                    ("text-muted/bg-elevated", muted, bg_elev),
                    ("accent/bg", accent, bg),
                    ("accent-fg/accent", accent_fg, accent),
                ] {
                    let ratio = wcag_contrast_ratio(fg_c, bg_c);
                    assert!(
                        ratio >= 4.5,
                        "theme {id} {mode} {label} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                    );
                }
            }
        }
    }

    fn srgb_luminance((r, g, b): (u8, u8, u8)) -> f64 {
        let channel = |v: u8| {
            let c = v as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn wcag_contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
        let l1 = srgb_luminance(a);
        let l2 = srgb_luminance(b);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}
