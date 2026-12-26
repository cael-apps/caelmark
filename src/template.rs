use crate::config::{
    AppConfig, PrintConfig, ReadingWidth, SidebarTab, ThemeMode, TitleBarPath, ViewMode,
};
use crate::markdown::{FrontmatterEntry, RenderedDocument, TocEntry};
use crate::storage::LineEnding;
use crate::themes::ThemeInfo;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct TabSummary {
    pub id: u64,
    pub title: String,
    pub file_path: Option<String>,
    pub active: bool,
    pub dirty: bool,
    pub is_untitled: bool,
}

pub struct DocumentPageContext<'a> {
    pub doc: &'a RenderedDocument,
    pub raw_markdown: &'a str,
    pub file_path: Option<&'a Path>,
    pub file_name: &'a str,
    pub is_untitled: bool,
    pub dirty: bool,
    pub view_mode: ViewMode,
    pub external_conflict: bool,
    pub allow_remote_images_once: bool,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub editor_scroll_top: i32,
    pub editor_sel_start: usize,
    pub editor_sel_end: usize,
    pub config: &'a AppConfig,
    pub system_dark: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub is_associated: bool,
    pub tabs: &'a [TabSummary],
    pub themes: &'a [ThemeInfo],
}

pub struct EmptyPageContext<'a> {
    pub config: &'a AppConfig,
    pub system_dark: bool,
    pub is_associated: bool,
    pub tabs: &'a [TabSummary],
    pub themes: &'a [ThemeInfo],
}

#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub html: String,
    pub csp: String,
    pub nonce: String,
}

/// Privacy-minimized projection of `AppConfig` serialized into `<script id="app-state">`.
/// Omits persisted path lists (`session_tabs`, `scroll_positions`) and window geometry
/// that the WebView frontend never reads.
#[derive(Serialize)]
pub struct FrontendConfig<'a> {
    pub theme: ThemeMode,
    pub color_theme: &'a str,
    pub zoom_percent: u32,
    pub body_font: &'a str,
    pub code_font: &'a str,
    pub base_font_size: u32,
    pub toc_font_size: u32,
    pub reading_width: ReadingWidth,
    pub view_mode: ViewMode,
    pub split_ratio: u32,
    pub source_wrap: bool,
    pub smart_html_paste: bool,
    pub typewriter_scroll: bool,
    pub enable_wikilinks: bool,
    pub ephemeral_webview: bool,
    pub webview_gpu_acceleration: bool,
    pub boost_ui_contrast: bool,
    pub modal_backdrop_blur: bool,
    pub inactive_tab_eviction: crate::config::InactiveTabEviction,
    pub image_assets_folder: &'a str,
    pub title_bar_path: TitleBarPath,
    pub show_metrics: bool,
    pub toolbar_visible: bool,
    pub toc_open: bool,
    pub toc_width: u32,
    pub sidebar_tab: SidebarTab,
    pub open_in_tabs: bool,
    pub open_middle_click_in_background: bool,
    pub always_show_tab_bar: bool,
    pub restore_session: bool,
    pub remember_scroll_position: bool,
    pub always_on_top: bool,
    pub mica_backdrop: bool,
    pub match_titlebar_color: bool,
    pub block_remote_images: bool,
    pub confirm_external_links: bool,
    pub open_safe_local_files: bool,
    pub allowed_file_extensions: &'a [String],
    pub print: &'a PrintConfig,
    pub recent_files: &'a [String],
}

impl<'a> From<&'a AppConfig> for FrontendConfig<'a> {
    fn from(c: &'a AppConfig) -> Self {
        Self {
            theme: c.theme,
            color_theme: &c.color_theme,
            zoom_percent: c.zoom_percent,
            body_font: &c.body_font,
            code_font: &c.code_font,
            base_font_size: c.base_font_size,
            toc_font_size: c.toc_font_size,
            reading_width: c.reading_width,
            view_mode: c.view_mode,
            split_ratio: c.split_ratio,
            source_wrap: c.source_wrap,
            smart_html_paste: c.smart_html_paste,
            typewriter_scroll: c.typewriter_scroll,
            enable_wikilinks: c.enable_wikilinks,
            ephemeral_webview: c.ephemeral_webview,
            webview_gpu_acceleration: c.webview_gpu_acceleration,
            boost_ui_contrast: c.boost_ui_contrast,
            modal_backdrop_blur: c.modal_backdrop_blur,
            inactive_tab_eviction: c.inactive_tab_eviction,
            image_assets_folder: &c.image_assets_folder,
            title_bar_path: c.title_bar_path,
            show_metrics: c.show_metrics,
            toolbar_visible: c.toolbar_visible,
            toc_open: c.toc_open,
            toc_width: c.toc_width,
            sidebar_tab: c.sidebar_tab,
            open_in_tabs: c.open_in_tabs,
            open_middle_click_in_background: c.open_middle_click_in_background,
            always_show_tab_bar: c.always_show_tab_bar,
            restore_session: c.restore_session,
            remember_scroll_position: c.remember_scroll_position,
            always_on_top: c.always_on_top,
            mica_backdrop: c.mica_backdrop,
            match_titlebar_color: c.match_titlebar_color,
            block_remote_images: c.block_remote_images,
            confirm_external_links: c.confirm_external_links,
            open_safe_local_files: c.open_safe_local_files,
            allowed_file_extensions: &c.allowed_file_extensions,
            print: &c.print,
            recent_files: &c.recent_files,
        }
    }
}

#[derive(Serialize)]
pub struct AppStatePayload<'a> {
    pub is_empty: bool,
    pub is_untitled: bool,
    pub dirty: bool,
    pub view_mode: ViewMode,
    pub external_conflict: bool,
    pub allow_remote_images_once: bool,
    pub remote_image_count: usize,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub editor_scroll_top: i32,
    pub editor_sel_start: usize,
    pub editor_sel_end: usize,
    pub file_path: Option<String>,
    pub file_name: String,
    pub raw_markdown: &'a str,
    pub raw_markdown_loaded: bool,
    pub toc: &'a [TocEntry],
    pub frontmatter: &'a [FrontmatterEntry],
    pub has_math: bool,
    pub has_mermaid: bool,
    pub word_count: usize,
    pub reading_minutes: u32,
    pub file_bytes: usize,
    pub render_time_us: u64,
    pub can_back: bool,
    pub can_forward: bool,
    pub is_associated: bool,
    pub system_dark: bool,
    pub config: FrontendConfig<'a>,
    pub tabs: &'a [TabSummary],
    pub themes: &'a [ThemeInfo],
    pub default_safe_extensions: &'static [&'static str],
    pub dangerous_extensions: &'static [&'static str],
    pub app_version: &'static str,
    pub repo_url: &'static str,
    pub mdapp_origin: &'static str,
    pub mdfile_origin: &'static str,
    pub platform: &'static str,
}

fn current_platform_str() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn generate_nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS CSPRNG must succeed");
    STANDARD_NO_PAD.encode(bytes)
}

pub fn build_csp_with_options(nonce: &str, block_remote_images: bool) -> String {
    let mdapp = crate::protocol::MDAPP_ORIGIN;
    let mdfile = crate::protocol::MDFILE_ORIGIN;
    let img_src = if block_remote_images {
        format!("img-src 'self' {mdapp} {mdfile} data:;")
    } else {
        format!("img-src 'self' {mdapp} {mdfile} https: data:;")
    };
    format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'self' {mdapp} 'unsafe-inline'; {img_src} font-src 'self' {mdapp}; connect-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none';"
    )
}

pub fn build_csp(nonce: &str) -> String {
    build_csp_with_options(nonce, false)
}

pub fn safe_json_for_script_tag<T: Serialize>(value: &T) -> String {
    let json = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    // Fast zero-copy path when no script-breaking characters are present.
    let needs_escape = json.bytes().any(|b| matches!(b, b'<' | b'>' | b'&'))
        || json.contains('\u{2028}')
        || json.contains('\u{2029}');
    if !needs_escape {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 32);
    let mut last = 0usize;
    for (idx, ch) in json.char_indices() {
        let esc = match ch {
            '<' => "\\u003c",
            '>' => "\\u003e",
            '&' => "\\u0026",
            '\u{2028}' => "\\u2028",
            '\u{2029}' => "\\u2029",
            _ => continue,
        };
        out.push_str(&json[last..idx]);
        out.push_str(esc);
        last = idx + ch.len_utf8();
    }
    out.push_str(&json[last..]);
    out
}

fn escape_html_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn effective_theme_str(mode: ThemeMode, system_dark: bool) -> &'static str {
    match mode {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
        ThemeMode::System => {
            if system_dark {
                "dark"
            } else {
                "light"
            }
        }
    }
}

fn theme_mode_str(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

pub fn render_document_page(ctx: &DocumentPageContext<'_>) -> RenderedPage {
    let nonce = generate_nonce();
    let block_remote = ctx.config.block_remote_images && !ctx.allow_remote_images_once;
    let csp = build_csp_with_options(&nonce, block_remote);
    let file_name = if ctx.file_name.is_empty() {
        ctx.file_path
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("Document")
            .to_string()
    } else {
        ctx.file_name.to_string()
    };
    let file_path_str = ctx.file_path.map(|p| p.to_string_lossy().to_string());
    let title_prefix = if ctx.dirty { "● " } else { "" };
    let page_title = match ctx.config.title_bar_path {
        TitleBarPath::Hidden => format!("{title_prefix}CaelMark"),
        TitleBarPath::FullPath => {
            let label = file_path_str.as_deref().unwrap_or(&file_name);
            format!("CaelMark - {title_prefix}{label}")
        }
        TitleBarPath::Filename => format!("CaelMark - {title_prefix}{file_name}"),
    };
    let view_mode_str = ctx.view_mode.as_str();

    let embed_raw = ctx.view_mode != ViewMode::Read || ctx.is_untitled;
    let payload = AppStatePayload {
        is_empty: false,
        is_untitled: ctx.is_untitled,
        dirty: ctx.dirty,
        view_mode: ctx.view_mode,
        external_conflict: ctx.external_conflict,
        allow_remote_images_once: ctx.allow_remote_images_once,
        remote_image_count: ctx.doc.remote_image_count,
        line_ending: ctx.line_ending,
        has_bom: ctx.has_bom,
        editor_scroll_top: ctx.editor_scroll_top,
        editor_sel_start: ctx.editor_sel_start,
        editor_sel_end: ctx.editor_sel_end,
        file_path: file_path_str,
        file_name: file_name.clone(),
        raw_markdown: if embed_raw { ctx.raw_markdown } else { "" },
        raw_markdown_loaded: embed_raw,
        toc: &ctx.doc.toc,
        frontmatter: &ctx.doc.frontmatter,
        has_math: ctx.doc.has_math,
        has_mermaid: ctx.doc.has_mermaid,
        word_count: ctx.doc.word_count,
        reading_minutes: ctx.doc.reading_minutes,
        file_bytes: ctx.raw_markdown.len(),
        render_time_us: ctx.doc.render_time_us,
        can_back: ctx.can_back,
        can_forward: ctx.can_forward,
        is_associated: ctx.is_associated,
        system_dark: ctx.system_dark,
        config: FrontendConfig::from(ctx.config),
        tabs: ctx.tabs,
        themes: ctx.themes,
        default_safe_extensions: crate::protocol::SAFE_OPEN_EXTENSIONS,
        dangerous_extensions: crate::protocol::DANGEROUS_EXTENSIONS,
        app_version: crate::updater::CURRENT_VERSION,
        repo_url: crate::updater::REPO_URL,
        mdapp_origin: crate::protocol::MDAPP_ORIGIN,
        mdfile_origin: crate::protocol::MDFILE_ORIGIN,
        platform: current_platform_str(),
    };

    let state_json = safe_json_for_script_tag(&payload);
    let eff_theme = effective_theme_str(ctx.config.theme, ctx.system_dark);
    let mode_str = theme_mode_str(ctx.config.theme);
    let print_margins = ctx.config.print.margins.css_value();
    let print_page_css = if ctx.config.print.page_numbers {
        format!(
            "@page {{ margin: {print_margins}; @bottom-center {{ content: counter(page) \" / \" counter(pages); font-size: 9pt; color: #59636e; }} }}"
        )
    } else {
        format!("@page {{ margin: {print_margins}; }}")
    };
    let mdapp = crate::protocol::MDAPP_ORIGIN;

    let katex_css_tag = if ctx.doc.has_math {
        format!("<link rel=\"stylesheet\" href=\"{mdapp}/vendor/katex/katex.min.css\">")
    } else {
        String::new()
    };
    let katex_js_tag = if ctx.doc.has_math {
        format!(
            "<script defer nonce=\"{nonce}\" src=\"{mdapp}/vendor/katex/katex.min.js\"></script>"
        )
    } else {
        String::new()
    };
    let mermaid_js_tag = if ctx.doc.has_mermaid {
        format!(
            "<script defer nonce=\"{nonce}\" src=\"{mdapp}/vendor/mermaid/mermaid.min.js\"></script>"
        )
    } else {
        String::new()
    };

    let syntax_css_tag =
        if ctx.view_mode != ViewMode::Read || ctx.doc.html_body.contains("class=\"sy-") {
            format!("<link rel=\"stylesheet\" href=\"{mdapp}/syntax.css\">")
        } else {
            String::new()
        };

    let contrast_mode = if ctx.config.boost_ui_contrast {
        "high"
    } else {
        "standard"
    };
    let blur_mode = if ctx.config.modal_backdrop_blur {
        "on"
    } else {
        "off"
    };
    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en" data-theme="{eff_theme}" data-theme-mode="{mode_str}" data-view-mode="{view_mode_str}" data-contrast="{contrast_mode}" data-backdrop-blur="{blur_mode}" data-print-force-light="{force_light}" data-print-wrap-code="{wrap_code}" data-print-frontmatter="{inc_fm}" data-print-cover="{print_cover}" data-print-page-numbers="{print_page_nums}" data-empty="false">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>{page_title}</title>
<link rel="stylesheet" href="{mdapp}/viewer.css">
<link rel="stylesheet" id="theme-css" href="{mdapp}/theme.css">
{syntax_css_tag}
<link rel="stylesheet" id="custom-css" href="{mdapp}/custom.css">
{katex_css_tag}
<style id="print-page-style">{print_page_css}</style>
<script id="app-state" type="application/json">{state_json}</script>
</head>
<body class="{toolbar_class}">
<div id="app-root">
  <a id="skip-link" class="skip-link" href="#reader-pane">Skip to document content</a>
  <header id="toolbar" aria-label="Document toolbar"></header>
  <div id="tab-bar" class="hidden" role="tablist" aria-label="Open documents"></div>
  <div id="find-bar" class="hidden" role="search" aria-label="Find in page"></div>
  <div id="workspace">
    <aside id="toc-sidebar" class="{toc_class}" aria-label="Sidebar"></aside>
    <div id="sidebar-resizer" class="{toc_class}" role="separator" aria-orientation="vertical" aria-label="Resize sidebar" aria-controls="toc-sidebar" aria-valuemin="180" aria-valuemax="520" aria-valuenow="{toc_width}" tabindex="0"></div>
    <div id="reader-pane" role="main" aria-label="Document preview" tabindex="-1">
      <div id="doc-wrapper">
        <div id="print-cover-header" class="hidden"></div>
        <div id="frontmatter-bar" class="hidden"></div>
        <article id="doc-content" class="markdown-body">{doc_html}</article>
      </div>
      <section id="source-view" class="hidden" aria-label="Markdown source"></section>
    </div>
  </div>
  <footer id="status-bar" class="hidden" aria-label="Status bar"></footer>
  <div id="popover-root"></div>
  <div id="context-menu" class="popover hidden" role="menu" aria-label="Context menu"></div>
  <div id="lightbox" class="hidden" aria-modal="true" role="dialog" aria-label="Image and diagram viewer"></div>
  <div id="slide-deck" class="hidden" aria-modal="true" role="dialog" aria-label="Slide deck presentation"></div>
  <div id="about-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="about-modal-title"></div>
  <div id="prefs-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="prefs-modal-title"></div>
  <div id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette"></div>
  <div id="diff-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="diff-modal-title"></div>
  <div id="copy-notice-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="copy-notice-title"></div>
  <div id="app-dialog-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="app-dialog-title"></div>
  <div id="drop-overlay" class="hidden" aria-hidden="true">
    <div class="drop-card">Drop Markdown file or folder to open</div>
  </div>
  <div id="link-preview" class="hidden" aria-hidden="true"></div>
  <div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>
</div>
{katex_js_tag}
{mermaid_js_tag}
<script defer nonce="{nonce}" src="{mdapp}/viewer.js"></script>
</body>
</html>"##,
        page_title = escape_html_text(&page_title),
        force_light = ctx.config.print.force_light,
        wrap_code = ctx.config.print.wrap_code,
        inc_fm = ctx.config.print.include_frontmatter,
        print_cover = ctx.config.print.frontmatter_cover,
        print_page_nums = ctx.config.print.page_numbers,
        toolbar_class = if ctx.config.toolbar_visible {
            ""
        } else {
            "toolbar-hidden"
        },
        toc_class = if ctx.config.toc_open { "" } else { "closed" },
        toc_width = ctx.config.toc_width,
        doc_html = ctx.doc.html_body,
    );

    RenderedPage { html, csp, nonce }
}

pub fn render_empty_state_page(ctx: &EmptyPageContext<'_>) -> RenderedPage {
    let nonce = generate_nonce();
    let csp = build_csp_with_options(&nonce, ctx.config.block_remote_images);
    let payload = AppStatePayload {
        is_empty: true,
        is_untitled: false,
        dirty: false,
        view_mode: ViewMode::Read,
        external_conflict: false,
        allow_remote_images_once: false,
        remote_image_count: 0,
        line_ending: LineEnding::Lf,
        has_bom: false,
        editor_scroll_top: 0,
        editor_sel_start: 0,
        editor_sel_end: 0,
        file_path: None,
        file_name: "CaelMark".to_string(),
        raw_markdown: "",
        raw_markdown_loaded: true,
        toc: &[],
        frontmatter: &[],
        has_math: false,
        has_mermaid: false,
        word_count: 0,
        reading_minutes: 0,
        file_bytes: 0,
        render_time_us: 0,
        can_back: false,
        can_forward: false,
        is_associated: ctx.is_associated,
        system_dark: ctx.system_dark,
        config: FrontendConfig::from(ctx.config),
        tabs: ctx.tabs,
        themes: ctx.themes,
        default_safe_extensions: crate::protocol::SAFE_OPEN_EXTENSIONS,
        dangerous_extensions: crate::protocol::DANGEROUS_EXTENSIONS,
        app_version: crate::updater::CURRENT_VERSION,
        repo_url: crate::updater::REPO_URL,
        mdapp_origin: crate::protocol::MDAPP_ORIGIN,
        mdfile_origin: crate::protocol::MDFILE_ORIGIN,
        platform: current_platform_str(),
    };

    let state_json = safe_json_for_script_tag(&payload);
    let eff_theme = effective_theme_str(ctx.config.theme, ctx.system_dark);
    let mode_str = theme_mode_str(ctx.config.theme);
    let mdapp = crate::protocol::MDAPP_ORIGIN;

    let contrast_mode = if ctx.config.boost_ui_contrast {
        "high"
    } else {
        "standard"
    };
    let blur_mode = if ctx.config.modal_backdrop_blur {
        "on"
    } else {
        "off"
    };
    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en" data-theme="{eff_theme}" data-theme-mode="{mode_str}" data-contrast="{contrast_mode}" data-backdrop-blur="{blur_mode}" data-empty="true">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>CaelMark</title>
<link rel="stylesheet" href="{mdapp}/viewer.css">
<link rel="stylesheet" id="theme-css" href="{mdapp}/theme.css">
<link rel="stylesheet" id="custom-css" href="{mdapp}/custom.css">
<script id="app-state" type="application/json">{state_json}</script>
</head>
<body>
<div id="app-root">
  <a id="skip-link" class="skip-link" href="#empty-state">Skip to main content</a>
  <header id="toolbar" aria-label="Toolbar"></header>
  <div id="tab-bar" class="hidden" role="tablist" aria-label="Open documents"></div>
  <main id="empty-state" tabindex="-1"></main>
  <footer id="status-bar" class="hidden" aria-label="Status bar"></footer>
  <div id="popover-root"></div>
  <div id="context-menu" class="popover hidden" role="menu" aria-label="Context menu"></div>
  <div id="about-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="about-modal-title"></div>
  <div id="prefs-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="prefs-modal-title"></div>
  <div id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette"></div>
  <div id="diff-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="diff-modal-title"></div>
  <div id="copy-notice-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="copy-notice-title"></div>
  <div id="app-dialog-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="app-dialog-title"></div>
  <div id="drop-overlay" class="hidden" aria-hidden="true">
    <div class="drop-card">Drop Markdown file or folder to open</div>
  </div>
  <div id="link-preview" class="hidden" aria-hidden="true"></div>
  <div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>
</div>
<script defer nonce="{nonce}" src="{mdapp}/viewer.js"></script>
</body>
</html>"##
    );

    RenderedPage { html, csp, nonce }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::render_markdown;
    use std::path::PathBuf;

    #[test]
    fn test_nonce_uniqueness_and_strict_csp() {
        let n1 = generate_nonce();
        let n2 = generate_nonce();
        assert_ne!(n1, n2);
        assert!(n1.len() >= 16);

        let csp = build_csp(&n1);
        assert!(csp.contains(&format!("script-src 'nonce-{n1}'")));
        assert!(csp.contains("default-src 'none'"));
        assert!(csp.contains(crate::protocol::MDFILE_ORIGIN));
        assert!(csp.contains("object-src 'none'"));
        assert!(csp.contains("frame-src 'none'"));
        assert!(csp.contains("https:"));
    }

    #[test]
    fn test_strict_offline_csp_blocks_https_images() {
        let nonce = generate_nonce();
        let strict_csp = build_csp_with_options(&nonce, true);
        assert!(!strict_csp.contains("https:"));
        assert!(strict_csp.contains(&format!("{} data:;", crate::protocol::MDFILE_ORIGIN)));

        let cfg = AppConfig {
            block_remote_images: true,
            ..AppConfig::default()
        };
        let doc = render_markdown("![Remote](https://example.com/a.png)");
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "![Remote](https://example.com/a.png)",
            file_path: Some(Path::new(r"C:\docs\test.md")),
            file_name: "test.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(!page.csp.contains("https:"));
    }

    #[test]
    fn test_lazy_katex_and_mermaid_injection() {
        let cfg = AppConfig::default();
        let path = PathBuf::from(r"C:\docs\README.md");

        let plain = render_markdown("# Plain\n\nNo math or mermaid.");
        let page_plain = render_document_page(&DocumentPageContext {
            doc: &plain,
            raw_markdown: "# Plain\n\nNo math or mermaid.",
            file_path: Some(&path),
            file_name: "README.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(!page_plain.html.contains("katex.min.css"));
        assert!(!page_plain.html.contains("katex.min.js"));
        assert!(!page_plain.html.contains("mermaid.min.js"));
        assert!(page_plain.html.contains("id=\"theme-css\""));
        assert!(page_plain.html.contains("id=\"custom-css\""));
        assert!(page_plain.html.contains("id=\"tab-bar\""));
        assert!(page_plain.html.contains("id=\"about-modal\""));
        assert!(page_plain.html.contains("id=\"prefs-modal\""));
        assert!(page_plain.html.contains(&format!(
            "nonce=\"{}\" src=\"{}/viewer.js\"",
            page_plain.nonce,
            crate::protocol::MDAPP_ORIGIN
        )));

        let math_doc = render_markdown("Math: $x^2$");
        let page_math = render_document_page(&DocumentPageContext {
            doc: &math_doc,
            raw_markdown: "Math: $x^2$",
            file_path: Some(&path),
            file_name: "README.md",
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
            system_dark: true,
            can_back: true,
            can_forward: false,
            is_associated: true,
            tabs: &[],
            themes: &[],
        });
        assert!(page_math.html.contains("katex.min.css"));
        assert!(page_math.html.contains(&format!(
            "nonce=\"{}\" src=\"{}/vendor/katex/katex.min.js\"",
            page_math.nonce,
            crate::protocol::MDAPP_ORIGIN
        )));
        assert!(!page_math.html.contains("mermaid.min.js"));

        let mermaid_doc = render_markdown("```mermaid\ngraph TD\nA-->B\n```");
        let page_mermaid = render_document_page(&DocumentPageContext {
            doc: &mermaid_doc,
            raw_markdown: "```mermaid\ngraph TD\nA-->B\n```",
            file_path: Some(&path),
            file_name: "README.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(!page_mermaid.html.contains("katex.min.js"));
        assert!(page_mermaid.html.contains(&format!(
            "nonce=\"{}\" src=\"{}/vendor/mermaid/mermaid.min.js\"",
            page_mermaid.nonce,
            crate::protocol::MDAPP_ORIGIN
        )));
    }

    #[test]
    fn test_script_closing_tag_escaped_in_raw_source_json() {
        let mut cfg = AppConfig::default();
        cfg.set_session(vec![r"C:\secret\session_tab.md".to_string()], 0);
        cfg.set_scroll_position(Path::new(r"C:\secret\scroll_file.md"), 250);
        let path = PathBuf::from(r"C:\docs\evil.md");
        let raw = "Hello </script><script>alert(1)</script> <!-- comment -->";
        let doc = render_markdown(raw);

        // Read mode omits raw_markdown (fetched lazily on demand) and omits session/scroll paths.
        let read_page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: raw,
            file_path: Some(&path),
            file_name: "evil.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(read_page.html.contains("\"raw_markdown\":\"\""));
        assert!(read_page.html.contains("\"raw_markdown_loaded\":false"));
        assert!(!read_page.html.contains("session_tab.md"));
        assert!(!read_page.html.contains("scroll_file.md"));

        // Split mode embeds raw_markdown safely escaped for `<script>`.
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: raw,
            file_path: Some(&path),
            file_name: "evil.md",
            is_untitled: false,
            dirty: false,
            view_mode: ViewMode::Split,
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
            tabs: &[],
            themes: &[],
        });
        let marker = "<script id=\"app-state\" type=\"application/json\">";
        let start = page.html.find(marker).unwrap() + marker.len();
        let after = &page.html[start..];
        let end = after.find("</script>").unwrap();
        let json_block = &after[..end];
        assert!(!json_block.contains("<script"));
        assert!(!json_block.contains("</script"));
        assert!(json_block.contains(r"\u003c/script\u003e"));
        assert!(json_block.contains("\"raw_markdown_loaded\":true"));
        assert!(!json_block.contains("session_tab.md"));
        assert!(!json_block.contains("scroll_file.md"));
    }

    #[test]
    fn test_empty_state_page_renders_recent_files_and_controls() {
        let cfg = AppConfig {
            recent_files: vec![r"C:\docs\README.md".into()],
            ..AppConfig::default()
        };
        let page = render_empty_state_page(&EmptyPageContext {
            config: &cfg,
            system_dark: true,
            is_associated: false,
            tabs: &[],
            themes: &[],
        });
        assert!(page.html.contains("data-empty=\"true\""));
        assert!(page.html.contains("data-theme=\"dark\""));
        assert!(page.html.contains("README.md"));
        assert!(page.html.contains("id=\"tab-bar\""));
        assert!(page.html.contains("id=\"about-modal\""));
        assert!(page.html.contains("id=\"prefs-modal\""));
        assert!(page
            .html
            .contains(&format!("{}/viewer.js", crate::protocol::MDAPP_ORIGIN)));
    }

    #[test]
    fn test_app_state_script_precedes_doc_content_in_head() {
        let cfg = AppConfig::default();
        let path = PathBuf::from(r"C:\docs\clobber.md");
        let raw = r#"<div id="app-state">{}</div>"#;
        let doc = render_markdown(raw);
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: raw,
            file_path: Some(&path),
            file_name: "clobber.md",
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
            tabs: &[],
            themes: &[],
        });

        let head_end = page.html.find("</head>").unwrap();
        let app_state_pos = page
            .html
            .find("<script id=\"app-state\" type=\"application/json\">")
            .unwrap();
        let doc_content_pos = page.html.find("<article id=\"doc-content\"").unwrap();
        assert!(app_state_pos < head_end, "#app-state must be inside <head>");
        assert!(app_state_pos < doc_content_pos);
        assert!(!doc.html_body.contains("id=\"app-state\""));
    }

    #[test]
    fn test_accessibility_landmarks_skip_link_and_live_region() {
        let cfg = AppConfig::default();
        let path = PathBuf::from(r"C:\docs\a11y.md");
        let doc = render_markdown("# Heading\n\nBody text.");
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Heading\n\nBody text.",
            file_path: Some(&path),
            file_name: "a11y.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(page
            .html
            .contains(r##"<a id="skip-link" class="skip-link" href="#reader-pane">"##));
        assert!(page.html.contains(
            r#"<div id="reader-pane" role="main" aria-label="Document preview" tabindex="-1">"#
        ));
        assert!(page
            .html
            .contains(r#"id="lightbox" class="hidden" aria-modal="true" role="dialog" aria-label="Image and diagram viewer""#));
        assert!(page
            .html
            .contains(r#"<div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>"#));
        assert!(page.html.contains(r#"id="sidebar-resizer""#));
        assert!(page.html.contains(
            r#"role="separator" aria-orientation="vertical" aria-label="Resize sidebar""#
        ));
        assert!(page.html.contains(r#"aria-valuenow="250""#));
        assert!(page
            .html
            .contains(r#"id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette""#));

        let empty = render_empty_state_page(&EmptyPageContext {
            config: &cfg,
            system_dark: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
        });
        assert!(empty
            .html
            .contains(r##"<a id="skip-link" class="skip-link" href="#empty-state">"##));
        assert!(empty
            .html
            .contains(r#"<main id="empty-state" tabindex="-1">"#));
        assert!(empty
            .html
            .contains(r#"id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette""#));
        assert!(empty
            .html
            .contains(r#"<div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>"#));
    }

    #[test]
    fn test_read_mode_omits_editor_dom_and_untitled_page_renders_dirty_title() {
        let cfg = AppConfig::default();
        let doc = render_markdown("# Draft");
        let read_page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Draft",
            file_path: Some(Path::new(r"C:\docs\draft.md")),
            file_name: "draft.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(!read_page.html.contains("id=\"editor-pane\""));
        assert!(!read_page.html.contains("id=\"editor-resizer\""));
        assert!(read_page.html.contains("data-view-mode=\"read\""));
        assert!(read_page
            .html
            .contains(r#"<meta name="referrer" content="no-referrer">"#));
        assert!(!read_page.html.contains("/syntax.css"));

        let code_doc = render_markdown("```rust\nfn main() {}\n```");
        let code_read_page = render_document_page(&DocumentPageContext {
            doc: &code_doc,
            raw_markdown: "```rust\nfn main() {}\n```",
            file_path: Some(Path::new(r"C:\docs\code.md")),
            file_name: "code.md",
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
            tabs: &[],
            themes: &[],
        });
        assert!(code_read_page.html.contains("/syntax.css"));

        let untitled_page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Draft",
            file_path: None,
            file_name: "Untitled-1.md",
            is_untitled: true,
            dirty: true,
            view_mode: ViewMode::Split,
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
            tabs: &[],
            themes: &[],
        });
        assert!(untitled_page
            .html
            .contains("<title>CaelMark - ● Untitled-1.md</title>"));
        assert!(untitled_page.html.contains("data-view-mode=\"split\""));
        assert!(untitled_page.html.contains("\"is_untitled\":true"));
        assert!(untitled_page.html.contains("\"dirty\":true"));
        assert!(untitled_page
            .csp
            .contains(&format!("script-src 'nonce-{}'", untitled_page.nonce)));
    }

    #[test]
    fn test_safe_json_for_script_tag_and_contrast_blur_attrs() {
        let plain = serde_json::json!({"ok": "plain text 123"});
        assert_eq!(
            safe_json_for_script_tag(&plain),
            r#"{"ok":"plain text 123"}"#
        );

        let hostile = serde_json::json!({"x": "</script><img &>\u{2028}\u{2029}"});
        let escaped = safe_json_for_script_tag(&hostile);
        assert!(!escaped.contains("</script>"));
        assert!(!escaped.contains('<'));
        assert!(!escaped.contains('>'));
        assert!(!escaped.contains('&'));
        assert!(!escaped.contains('\u{2028}'));
        assert!(!escaped.contains('\u{2029}'));
        assert!(escaped.contains(r"\u003c/script\u003e\u003cimg \u0026\u003e\u2028\u2029"));

        let default_cfg = AppConfig::default();
        let doc = render_markdown("# Hi");
        let page_off = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Hi",
            file_path: None,
            file_name: "hi.md",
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
            config: &default_cfg,
            system_dark: false,
            can_back: false,
            can_forward: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
        });
        assert!(!page_off.html.contains("data-contrast=\"high\""));
        assert!(!page_off.html.contains("data-backdrop-blur=\"on\""));

        let boosted_cfg = AppConfig {
            boost_ui_contrast: true,
            modal_backdrop_blur: true,
            ..AppConfig::default()
        };
        let page_on = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Hi",
            file_path: None,
            file_name: "hi.md",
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
            config: &boosted_cfg,
            system_dark: false,
            can_back: false,
            can_forward: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
        });
        assert!(page_on.html.contains("data-contrast=\"high\""));
        assert!(page_on.html.contains("data-backdrop-blur=\"on\""));
    }
}
