use cael_core::fonts::UserFontsPayload;
use cael_core::i18n::{build_boot_payload, BUILTIN_COMMON_LOCALES, DEFAULT_LOCALE};
use cael_core::themes::{load_themes_with_dirs, resolve_theme_css_with_dirs, ThemeInfo};
use cael_ui::get_asset;
use caelmark::assets::get_asset as get_app_asset;
use caelmark::config::{AppConfig, ViewMode};
use caelmark::i18n::{load_builtin_localizer, BUILTIN_APP_LOCALES, CAELMARK_META};
use caelmark::markdown::{render_markdown_with_options, syntax_theme_css, RenderOptions};
use caelmark::protocol::{MDAPP_ORIGIN, MDFILE_ORIGIN};
use caelmark::storage::LineEnding;
use caelmark::template::{
    render_document_page, render_empty_state_page, DocumentPageContext, EmptyPageContext,
    TabSummary,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const SAMPLE_MD: &str = r#"---
title: CaelMark UI Conformance
author: CaelApps
---

# Welcome to CaelMark

مرحبا بكم في اختبار الاتجاه التلقائي.

English paragraph for typography and reading width verification.

> [!NOTE]
> Informational note for localized alert titles.

> [!WARNING]
> Warning alert verifying icon preservation.

## Code & Inline Sample

```rust
fn main() {
    println!("hello caelmark");
}
```

- [x] Verify Atkinson fonts
- [ ] Verify split preview

| Column | Value |
| :--- | ---: |
| Alpha | 42 |
"#;

fn rewrite_html_for_localhost(html: &str) -> String {
    html.replace(MDAPP_ORIGIN, "")
}

fn rewrite_csp_for_localhost(csp: &str) -> String {
    csp.replace(MDAPP_ORIGIN, "'self'")
        .replace(MDFILE_ORIGIN, "'self'")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: emit_ui_shell <out_dir>")?,
    );
    fs::create_dir_all(out_dir.join("cael").join("fonts"))?;
    fs::create_dir_all(out_dir.join("themes"))?;

    let empty = BTreeMap::new();
    let cfg = AppConfig {
        toc_open: true,
        block_remote_images: true,
        ..AppConfig::default()
    };
    let empty_themes_dir = out_dir.parent().unwrap_or(&out_dir).join("_empty_themes");
    let _ = fs::create_dir_all(&empty_themes_dir);
    let catalog = load_themes_with_dirs(&empty_themes_dir, &empty_themes_dir);
    let themes: Vec<ThemeInfo> = catalog.themes;

    let en_loc = load_builtin_localizer(DEFAULT_LOCALE);
    let en_i18n = build_boot_payload(
        &CAELMARK_META,
        "system",
        DEFAULT_LOCALE,
        BUILTIN_APP_LOCALES,
        BUILTIN_COMMON_LOCALES,
        &empty,
        &empty,
        Vec::new(),
    );
    let user_fonts = UserFontsPayload::default();

    let tabs = vec![TabSummary {
        id: 1,
        title: "conformance.md".to_string(),
        file_path: Some("demo/conformance.md".to_string()),
        active: true,
        dirty: false,
        is_untitled: false,
    }];

    let doc = render_markdown_with_options(
        SAMPLE_MD,
        RenderOptions {
            sourcepos: true,
            enable_wikilinks: false,
        },
    );
    let doc_page = render_document_page(&DocumentPageContext {
        doc: &doc,
        raw_markdown: SAMPLE_MD,
        file_path: Some(Path::new("demo/conformance.md")),
        file_name: "conformance.md",
        is_untitled: false,
        dirty: false,
        view_mode: ViewMode::Read,
        external_conflict: false,
        allow_remote_images_once: false,
        line_ending: LineEnding::Lf,
        has_bom: false,
        editor_scroll_top: 0,
        editor_sel_start: 0,
        editor_sel_end: 0,
        config: &cfg,
        system_dark: false,
        can_back: false,
        can_forward: false,
        is_associated: false,
        tabs: &tabs,
        themes: &themes,
        theme_warnings: &[],
        localizer: &en_loc,
        i18n: &en_i18n,
        user_fonts: &user_fonts,
    });
    fs::write(
        out_dir.join("index.html"),
        rewrite_html_for_localhost(&doc_page.html),
    )?;
    fs::write(
        out_dir.join("csp.txt"),
        rewrite_csp_for_localhost(&doc_page.csp),
    )?;

    let empty_page = render_empty_state_page(&EmptyPageContext {
        config: &cfg,
        system_dark: false,
        is_associated: false,
        tabs: &[],
        themes: &themes,
        theme_warnings: &[],
        localizer: &en_loc,
        i18n: &en_i18n,
        user_fonts: &user_fonts,
    });
    fs::write(
        out_dir.join("empty.html"),
        rewrite_html_for_localhost(&empty_page.html),
    )?;

    for path in [
        "/cael/base-tokens.css",
        "/cael/fonts.css",
        "/cael/chrome.css",
        "/cael/chrome.js",
        "/cael/i18n.js",
        "/cael/fonts/AtkinsonHyperlegibleNext-Variable.woff2",
        "/cael/fonts/AtkinsonHyperlegibleNext-Italic-Variable.woff2",
        "/cael/fonts/AtkinsonHyperlegibleMono-Variable.woff2",
        "/cael/fonts/AtkinsonHyperlegibleMono-Italic-Variable.woff2",
        "/cael/fonts/OFL.txt",
    ] {
        let asset = get_asset(path).ok_or_else(|| format!("missing cael-ui asset {path}"))?;
        let rel = path.trim_start_matches('/');
        fs::write(out_dir.join(rel), asset.bytes)?;
    }

    for path in ["/viewer.css", "/viewer.js", "/icon-128.png"] {
        let asset = get_app_asset(path).ok_or_else(|| format!("missing app asset {path}"))?;
        let rel = path.trim_start_matches('/');
        fs::write(out_dir.join(rel), asset.bytes.as_ref())?;
    }
    fs::write(out_dir.join("syntax.css"), syntax_theme_css())?;

    let mut themes_json = Vec::new();
    for info in &themes {
        let css = resolve_theme_css_with_dirs(&info.id, &empty_themes_dir, &empty_themes_dir);
        fs::write(
            out_dir.join("themes").join(format!("{}.css", info.id)),
            &css,
        )?;
        themes_json.push(serde_json::json!({
            "id": info.id,
            "name": info.name,
            "is_user": info.is_user,
        }));
    }
    fs::write(
        out_dir.join("themes.json"),
        serde_json::to_vec(&themes_json)?,
    )?;

    let mut all_locales = serde_json::Map::new();
    for entry in BUILTIN_APP_LOCALES {
        let payload = build_boot_payload(
            &CAELMARK_META,
            entry.code,
            DEFAULT_LOCALE,
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
            Vec::new(),
        );
        all_locales.insert(entry.code.to_string(), serde_json::to_value(payload)?);
    }
    fs::write(
        out_dir.join("all_locales.json"),
        serde_json::to_vec(&all_locales)?,
    )?;

    let fixtures = serde_json::json!({
        "raw_markdown": SAMPLE_MD,
        "rendered_html": doc.html_body,
        "toc": doc.toc,
        "frontmatter": doc.frontmatter,
        "word_count": doc.word_count,
        "reading_minutes": doc.reading_minutes,
    });
    fs::write(
        out_dir.join("fixtures.json"),
        serde_json::to_vec(&fixtures)?,
    )?;
    let _ = fs::remove_dir_all(&empty_themes_dir);
    Ok(())
}
