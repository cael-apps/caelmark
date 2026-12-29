use crate::config::{
    AppConfig, PrintConfig, ReadingWidth, SidebarTab, ThemeMode, TitleBarPath, ViewMode,
};
use crate::markdown::{FrontmatterEntry, RenderedDocument, TocEntry};
use crate::storage::LineEnding;
use crate::themes::{ThemeInfo, ThemeWarning};
use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use cael_core::fonts::UserFontsPayload;
use cael_core::i18n::{strip_unsafe_bidi_controls, I18nBootPayload, Localizer};
use cael_core::util::escape_html_text;
use cael_ui::render_html_root_attrs_with_locale;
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
    pub theme_warnings: &'a [ThemeWarning],
    pub localizer: &'a Localizer,
    pub i18n: &'a I18nBootPayload,
    pub user_fonts: &'a UserFontsPayload,
}

pub struct EmptyPageContext<'a> {
    pub config: &'a AppConfig,
    pub system_dark: bool,
    pub is_associated: bool,
    pub tabs: &'a [TabSummary],
    pub themes: &'a [ThemeInfo],
    pub theme_warnings: &'a [ThemeWarning],
    pub localizer: &'a Localizer,
    pub i18n: &'a I18nBootPayload,
    pub user_fonts: &'a UserFontsPayload,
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
    pub accent_light: &'a str,
    pub accent_dark: &'a str,
    pub zoom_percent: u32,
    pub ui_font: &'a str,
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
            accent_light: &c.accent_light,
            accent_dark: &c.accent_dark,
            zoom_percent: c.zoom_percent,
            ui_font: &c.ui_font,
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
    pub theme_warnings: &'a [ThemeWarning],
    pub default_safe_extensions: &'static [&'static str],
    pub dangerous_extensions: &'static [&'static str],
    pub app_version: &'static str,
    pub repo_url: &'static str,
    pub mdapp_origin: &'static str,
    pub mdfile_origin: &'static str,
    pub platform: &'static str,
    pub i18n: &'a I18nBootPayload,
    pub user_fonts: &'a UserFontsPayload,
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

fn sanitize_i18n_html(localizer: &Localizer, key: &str) -> String {
    escape_html_text(&strip_unsafe_bidi_controls(localizer.t(key)))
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
    let raw_file_name = if ctx.file_name.is_empty() {
        ctx.file_path
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("Document")
            .to_string()
    } else {
        ctx.file_name.to_string()
    };
    let file_name = strip_unsafe_bidi_controls(&raw_file_name);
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
        theme_warnings: ctx.theme_warnings,
        default_safe_extensions: crate::protocol::SAFE_OPEN_EXTENSIONS,
        dangerous_extensions: crate::protocol::DANGEROUS_EXTENSIONS,
        app_version: crate::updater::CURRENT_VERSION,
        repo_url: crate::updater::REPO_URL,
        mdapp_origin: crate::protocol::MDAPP_ORIGIN,
        mdfile_origin: crate::protocol::MDFILE_ORIGIN,
        platform: current_platform_str(),
        i18n: ctx.i18n,
        user_fonts: ctx.user_fonts,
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
    let accent_override_css = cael_core::themes::render_accent_override_css(
        &ctx.config.accent_light,
        &ctx.config.accent_dark,
    );

    let root_attrs = render_html_root_attrs_with_locale(
        ctx.localizer.active_locale(),
        ctx.localizer.dir().as_str(),
        eff_theme,
        mode_str,
        ctx.config.boost_ui_contrast,
        ctx.config.modal_backdrop_blur,
    );
    let skip_to_doc = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.skip_to_document");
    let toolbar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.toolbar");
    let open_docs_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.open_documents");
    let find_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.find_in_page");
    let sidebar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.sidebar");
    let resize_sidebar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.resize_sidebar");
    let doc_preview_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.document_preview");
    let md_source_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.markdown_source");
    let status_bar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.status_bar");
    let context_menu_aria = sanitize_i18n_html(ctx.localizer, "common.a11y.context_menu");
    let lightbox_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.lightbox");
    let slide_deck_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.slide_deck");
    let palette_aria = sanitize_i18n_html(ctx.localizer, "common.a11y.command_palette");
    let drop_overlay_text = sanitize_i18n_html(ctx.localizer, "caelmark.drop.overlay");
    let safe_page_title = escape_html_text(&strip_unsafe_bidi_controls(&page_title));

    let html = format!(
        r##"<!DOCTYPE html>
<html {root_attrs} data-view-mode="{view_mode_str}" data-print-force-light="{force_light}" data-print-wrap-code="{wrap_code}" data-print-frontmatter="{inc_fm}" data-print-cover="{print_cover}" data-print-page-numbers="{print_page_nums}" data-empty="false">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>{safe_page_title}</title>
<link rel="stylesheet" href="{mdapp}/cael/fonts.css">
<link rel="stylesheet" href="{mdapp}/viewer.css">
<link rel="stylesheet" id="theme-css" href="{mdapp}/theme.css">
{syntax_css_tag}
<style id="user-accent-css">{accent_override_css}</style>
<link rel="stylesheet" id="custom-css" href="{mdapp}/custom.css">
{katex_css_tag}
<style id="print-page-style">{print_page_css}</style>
<script id="app-state" type="application/json">{state_json}</script>
</head>
<body class="{toolbar_class}">
<div id="app-root">
  <a id="skip-link" class="skip-link" href="#reader-pane" data-i18n="caelmark.a11y.skip_to_document">{skip_to_doc}</a>
  <header id="toolbar" role="toolbar" aria-label="{toolbar_aria}" data-i18n-aria-label="caelmark.a11y.toolbar"></header>
  <div id="tab-bar" class="hidden" role="tablist" aria-label="{open_docs_aria}" data-i18n-aria-label="caelmark.a11y.open_documents"></div>
  <div id="find-bar" class="hidden" role="search" aria-label="{find_aria}" data-i18n-aria-label="caelmark.a11y.find_in_page"></div>
  <div id="workspace">
    <aside id="toc-sidebar" class="{toc_class}" aria-label="{sidebar_aria}" data-i18n-aria-label="caelmark.a11y.sidebar"></aside>
    <div id="sidebar-resizer" class="{toc_class}" role="separator" aria-orientation="vertical" aria-label="{resize_sidebar_aria}" data-i18n-aria-label="caelmark.a11y.resize_sidebar" aria-controls="toc-sidebar" aria-valuemin="180" aria-valuemax="520" aria-valuenow="{toc_width}" tabindex="0"></div>
    <div id="reader-pane" role="main" aria-label="{doc_preview_aria}" data-i18n-aria-label="caelmark.a11y.document_preview" tabindex="-1">
      <div id="doc-wrapper">
        <div id="print-cover-header" class="hidden"></div>
        <div id="frontmatter-bar" class="hidden"></div>
        <article id="doc-content" class="markdown-body">{doc_html}</article>
      </div>
      <section id="source-view" class="hidden" dir="ltr" aria-label="{md_source_aria}" data-i18n-aria-label="caelmark.a11y.markdown_source"></section>
    </div>
  </div>
  <footer id="status-bar" class="hidden" aria-label="{status_bar_aria}" data-i18n-aria-label="caelmark.a11y.status_bar"></footer>
  <div id="popover-root"></div>
  <div id="context-menu" class="popover hidden" role="menu" aria-label="{context_menu_aria}" data-i18n-aria-label="common.a11y.context_menu"></div>
  <div id="lightbox" class="hidden" aria-modal="true" role="dialog" aria-label="{lightbox_aria}" data-i18n-aria-label="caelmark.a11y.lightbox"></div>
  <div id="slide-deck" class="hidden" aria-modal="true" role="dialog" aria-label="{slide_deck_aria}" data-i18n-aria-label="caelmark.a11y.slide_deck"></div>
  <div id="about-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="about-modal-title"></div>
  <div id="prefs-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="prefs-modal-title"></div>
  <div id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="{palette_aria}" data-i18n-aria-label="common.a11y.command_palette"></div>
  <div id="diff-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="diff-modal-title"></div>
  <div id="copy-notice-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="copy-notice-title"></div>
  <div id="app-dialog-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="app-dialog-title"></div>
  <div id="drop-overlay" class="hidden" aria-hidden="true">
    <div class="drop-card" data-i18n="caelmark.drop.overlay">{drop_overlay_text}</div>
  </div>
  <div id="link-preview" class="hidden" aria-hidden="true"></div>
  <div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>
</div>
{katex_js_tag}
{mermaid_js_tag}
<script nonce="{nonce}" src="{mdapp}/cael/i18n.js"></script>
<script nonce="{nonce}" src="{mdapp}/cael/chrome.js"></script>
<script defer nonce="{nonce}" src="{mdapp}/viewer.js"></script>
</body>
</html>"##,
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
        theme_warnings: ctx.theme_warnings,
        default_safe_extensions: crate::protocol::SAFE_OPEN_EXTENSIONS,
        dangerous_extensions: crate::protocol::DANGEROUS_EXTENSIONS,
        app_version: crate::updater::CURRENT_VERSION,
        repo_url: crate::updater::REPO_URL,
        mdapp_origin: crate::protocol::MDAPP_ORIGIN,
        mdfile_origin: crate::protocol::MDFILE_ORIGIN,
        platform: current_platform_str(),
        i18n: ctx.i18n,
        user_fonts: ctx.user_fonts,
    };

    let state_json = safe_json_for_script_tag(&payload);
    let eff_theme = effective_theme_str(ctx.config.theme, ctx.system_dark);
    let mode_str = theme_mode_str(ctx.config.theme);
    let mdapp = crate::protocol::MDAPP_ORIGIN;
    let accent_override_css = cael_core::themes::render_accent_override_css(
        &ctx.config.accent_light,
        &ctx.config.accent_dark,
    );

    let root_attrs = render_html_root_attrs_with_locale(
        ctx.localizer.active_locale(),
        ctx.localizer.dir().as_str(),
        eff_theme,
        mode_str,
        ctx.config.boost_ui_contrast,
        ctx.config.modal_backdrop_blur,
    );
    let skip_to_main = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.skip_to_main");
    let toolbar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.toolbar_simple");
    let open_docs_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.open_documents");
    let status_bar_aria = sanitize_i18n_html(ctx.localizer, "caelmark.a11y.status_bar");
    let context_menu_aria = sanitize_i18n_html(ctx.localizer, "common.a11y.context_menu");
    let palette_aria = sanitize_i18n_html(ctx.localizer, "common.a11y.command_palette");
    let drop_overlay_text = sanitize_i18n_html(ctx.localizer, "caelmark.drop.overlay");

    let html = format!(
        r##"<!DOCTYPE html>
<html {root_attrs} data-empty="true">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>CaelMark</title>
<link rel="stylesheet" href="{mdapp}/cael/fonts.css">
<link rel="stylesheet" href="{mdapp}/viewer.css">
<link rel="stylesheet" id="theme-css" href="{mdapp}/theme.css">
<style id="user-accent-css">{accent_override_css}</style>
<link rel="stylesheet" id="custom-css" href="{mdapp}/custom.css">
<script id="app-state" type="application/json">{state_json}</script>
</head>
<body>
<div id="app-root">
  <a id="skip-link" class="skip-link" href="#empty-state" data-i18n="caelmark.a11y.skip_to_main">{skip_to_main}</a>
  <header id="toolbar" role="toolbar" aria-label="{toolbar_aria}" data-i18n-aria-label="caelmark.a11y.toolbar_simple"></header>
  <div id="tab-bar" class="hidden" role="tablist" aria-label="{open_docs_aria}" data-i18n-aria-label="caelmark.a11y.open_documents"></div>
  <main id="empty-state" tabindex="-1"></main>
  <footer id="status-bar" class="hidden" aria-label="{status_bar_aria}" data-i18n-aria-label="caelmark.a11y.status_bar"></footer>
  <div id="popover-root"></div>
  <div id="context-menu" class="popover hidden" role="menu" aria-label="{context_menu_aria}" data-i18n-aria-label="common.a11y.context_menu"></div>
  <div id="about-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="about-modal-title"></div>
  <div id="prefs-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="prefs-modal-title"></div>
  <div id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="{palette_aria}" data-i18n-aria-label="common.a11y.command_palette"></div>
  <div id="diff-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="diff-modal-title"></div>
  <div id="copy-notice-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="copy-notice-title"></div>
  <div id="app-dialog-modal" class="hidden" aria-modal="true" role="dialog" aria-labelledby="app-dialog-title"></div>
  <div id="drop-overlay" class="hidden" aria-hidden="true">
    <div class="drop-card" data-i18n="caelmark.drop.overlay">{drop_overlay_text}</div>
  </div>
  <div id="link-preview" class="hidden" aria-hidden="true"></div>
  <div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>
</div>
<script nonce="{nonce}" src="{mdapp}/cael/i18n.js"></script>
<script nonce="{nonce}" src="{mdapp}/cael/chrome.js"></script>
<script defer nonce="{nonce}" src="{mdapp}/viewer.js"></script>
</body>
</html>"##
    );

    RenderedPage { html, csp, nonce }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{load_builtin_localizer, BUILTIN_APP_LOCALES, CAELMARK_META};
    use crate::markdown::render_markdown;
    use cael_core::i18n::{
        build_boot_payload, build_localizer, parse_and_sanitize_catalog, CatalogValue,
        BUILTIN_COMMON_LOCALES, DEFAULT_LOCALE,
    };
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn test_i18n_for(lang: &str) -> (Localizer, I18nBootPayload) {
        let loc = load_builtin_localizer(lang);
        let empty = BTreeMap::new();
        let payload = build_boot_payload(
            &CAELMARK_META,
            lang,
            DEFAULT_LOCALE,
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
            Vec::new(),
        );
        (loc, payload)
    }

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
        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(!page.csp.contains("https:"));
    }

    #[test]
    fn test_lazy_katex_and_mermaid_injection() {
        let cfg = AppConfig::default();
        let path = PathBuf::from(r"C:\docs\README.md");

        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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

        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
        let (loc, i18n) = test_i18n_for("en-US");
        let page = render_empty_state_page(&EmptyPageContext {
            config: &cfg,
            system_dark: true,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(page.html.contains(
            r##"<a id="skip-link" class="skip-link" href="#reader-pane" data-i18n="caelmark.a11y.skip_to_document">"##
        ));
        assert!(page.html.contains(
            r#"<div id="reader-pane" role="main" aria-label="Document preview" data-i18n-aria-label="caelmark.a11y.document_preview" tabindex="-1">"#
        ));
        assert!(page.html.contains(
            r#"id="lightbox" class="hidden" aria-modal="true" role="dialog" aria-label="Image and diagram viewer" data-i18n-aria-label="caelmark.a11y.lightbox""#
        ));
        assert!(page.html.contains(
            r#"<div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>"#
        ));
        assert!(page.html.contains(r#"id="sidebar-resizer""#));
        assert!(page.html.contains(
            r#"role="separator" aria-orientation="vertical" aria-label="Resize sidebar" data-i18n-aria-label="caelmark.a11y.resize_sidebar""#
        ));
        assert!(page.html.contains(r#"aria-valuenow="250""#));
        assert!(page.html.contains(
            r#"id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette" data-i18n-aria-label="common.a11y.command_palette""#
        ));

        let empty = render_empty_state_page(&EmptyPageContext {
            config: &cfg,
            system_dark: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(empty.html.contains(
            r##"<a id="skip-link" class="skip-link" href="#empty-state" data-i18n="caelmark.a11y.skip_to_main">"##
        ));
        assert!(empty
            .html
            .contains(r#"<main id="empty-state" tabindex="-1">"#));
        assert!(empty.html.contains(
            r#"id="palette-modal" class="hidden" aria-modal="true" role="dialog" aria-label="Command Palette" data-i18n-aria-label="common.a11y.command_palette""#
        ));
        assert!(empty.html.contains(
            r#"<div id="sr-announcer" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>"#
        ));
    }

    #[test]
    fn test_read_mode_omits_editor_dom_and_untitled_page_renders_dirty_title() {
        let cfg = AppConfig::default();
        let doc = render_markdown("# Draft");
        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
        let (loc, i18n) = test_i18n_for("en-US");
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(page_on.html.contains("data-contrast=\"high\""));
        assert!(page_on.html.contains("data-backdrop-blur=\"on\""));
    }

    #[test]
    fn test_arabic_rtl_template_and_script_order() {
        let cfg = AppConfig {
            language: "ar".to_string(),
            ..AppConfig::default()
        };
        let (loc, i18n) = test_i18n_for("ar");
        let doc = render_markdown("# مرحبا");
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# مرحبا",
            file_path: None,
            file_name: "notes.md",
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(page.html.contains("lang=\"ar\" dir=\"rtl\""));
        assert!(page
            .html
            .contains("id=\"source-view\" class=\"hidden\" dir=\"ltr\""));
        let i18n_pos = page.html.find("/cael/i18n.js\"></script>").unwrap();
        let viewer_pos = page.html.find("/viewer.js\"></script>").unwrap();
        assert!(
            i18n_pos < viewer_pos,
            "/cael/i18n.js must load before /viewer.js"
        );
        assert!(page.html.contains(&format!(
            "nonce=\"{}\" src=\"{}/cael/i18n.js\"",
            page.nonce,
            crate::protocol::MDAPP_ORIGIN
        )));

        let empty = render_empty_state_page(&EmptyPageContext {
            config: &cfg,
            system_dark: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(empty.html.contains("lang=\"ar\" dir=\"rtl\""));
        let empty_i18n_pos = empty.html.find("/cael/i18n.js\"></script>").unwrap();
        let empty_viewer_pos = empty.html.find("/viewer.js\"></script>").unwrap();
        assert!(empty_i18n_pos < empty_viewer_pos);
    }

    #[test]
    fn test_hostile_dropin_strings_escaped_in_html_and_boot_payload() {
        let hostile_json = r#"{
            "_meta": {
                "code": "zz-TEST",
                "name": "Test<script>",
                "nativeName": "Test<img src=x onerror=alert(1)>\u202E",
                "dir": "rtl",
                "fallback": "en-US"
            },
            "strings": {
                "caelmark.a11y.skip_to_document": "Skip</script><script>alert(1)</script>\u202E\u2066",
                "caelmark.drop.overlay": "Drop<img src=x onerror=alert(2)>\u202D"
            }
        }"#;
        let parsed = parse_and_sanitize_catalog(hostile_json.as_bytes(), "zz-TEST")
            .expect("hostile catalog should parse safely");
        let mut app_dropins = BTreeMap::new();
        app_dropins.insert("zz-TEST".to_string(), parsed);
        let empty = BTreeMap::new();
        let (loc, _) = build_localizer(
            "zz-TEST",
            DEFAULT_LOCALE,
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &app_dropins,
            &empty,
        );
        let mut i18n = build_boot_payload(
            &CAELMARK_META,
            "zz-TEST",
            DEFAULT_LOCALE,
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &app_dropins,
            &empty,
            Vec::new(),
        );
        // Also simulate an unsanitized HTML-bearing value injected straight into boot payload strings.
        i18n.strings.insert(
            "caelmark.drop.overlay".to_string(),
            CatalogValue::Text("Bad</script><img src=x>".to_string()),
        );
        let cfg = AppConfig::default();
        let doc = render_markdown("# Hi");
        let page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Hi",
            file_path: None,
            file_name: "safe\u{202E}txt.md",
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
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(!page.html.contains("<script>alert(1)</script>"));
        assert!(!page.html.contains("<img src=x"));
        assert!(!page.html.contains('\u{202E}'));
        assert!(!page.html.contains('\u{202D}'));
        assert!(!page.html.contains('\u{2066}'));
        let marker = "<script id=\"app-state\" type=\"application/json\">";
        let start = page.html.find(marker).unwrap() + marker.len();
        let json_block = &page.html[start..start + page.html[start..].find("</script>").unwrap()];
        assert!(!json_block.contains("</script>"));
        assert!(json_block.contains(r"\u003c/script\u003e"));
    }

    #[test]
    fn test_template_accent_css_placement_omission_and_script_order() {
        let doc = render_markdown("# Accent");
        let (loc, i18n) = test_i18n_for("en-US");

        // Default accents emit an empty anchor strictly between theme-css and custom-css.
        let def_cfg = AppConfig::default();
        let def_page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Accent",
            file_path: None,
            file_name: "accent.md",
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
            config: &def_cfg,
            system_dark: false,
            can_back: false,
            can_forward: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(def_page
            .html
            .contains("<style id=\"user-accent-css\"></style>"));
        assert!(!def_page.html.contains("--accent:"));
        let chrome_pos = def_page.html.find("/cael/chrome.js\"></script>").unwrap();
        let viewer_pos = def_page.html.find("/viewer.js\"></script>").unwrap();
        assert!(
            chrome_pos < viewer_pos,
            "chrome.js must load before viewer.js"
        );
        assert!(def_page.html.contains(&format!(
            "nonce=\"{}\" src=\"{}/cael/chrome.js\"",
            def_page.nonce,
            crate::protocol::MDAPP_ORIGIN
        )));

        // Custom accents emit strictly between theme-css and custom-css; hostile values are dropped.
        let custom_cfg = AppConfig {
            accent_light: "emerald".to_string(),
            accent_dark: "#f5b83d".to_string(),
            ..AppConfig::default()
        };
        let custom_page = render_document_page(&DocumentPageContext {
            doc: &doc,
            raw_markdown: "# Accent",
            file_path: None,
            file_name: "accent.md",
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
            config: &custom_cfg,
            system_dark: false,
            can_back: false,
            can_forward: false,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        let theme_pos = custom_page.html.find("id=\"theme-css\"").unwrap();
        let accent_pos = custom_page.html.find("id=\"user-accent-css\"").unwrap();
        let custom_pos = custom_page.html.find("id=\"custom-css\"").unwrap();
        assert!(theme_pos < accent_pos && accent_pos < custom_pos);
        assert!(custom_page.html.contains("--accent: #0d7a52;"));
        assert!(custom_page.html.contains("--accent: #f5b83d;"));
        assert!(custom_page.html.contains("\"accent_light\":\"emerald\""));
        assert!(custom_page.html.contains("\"accent_dark\":\"#f5b83d\""));

        let hostile_cfg = AppConfig {
            accent_light: "</style><script>alert(1)</script>".to_string(),
            accent_dark: "rgb(0,0,0)".to_string(),
            ..AppConfig::default()
        };
        let hostile_page = render_empty_state_page(&EmptyPageContext {
            config: &hostile_cfg,
            system_dark: true,
            is_associated: false,
            tabs: &[],
            themes: &[],
            theme_warnings: &[],
            localizer: &loc,
            i18n: &i18n,
            user_fonts: &UserFontsPayload::default(),
        });
        assert!(hostile_page
            .html
            .contains("<style id=\"user-accent-css\"></style>"));
        assert!(!hostile_page.html.contains("<script>alert(1)</script>"));
    }
}
