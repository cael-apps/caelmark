use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReadingWidth {
    Narrow,
    #[default]
    Standard,
    Wide,
    Full,
}

impl ReadingWidth {
    pub fn css_value(&self) -> &'static str {
        match self {
            ReadingWidth::Narrow => "680px",
            ReadingWidth::Standard => "860px",
            ReadingWidth::Wide => "1120px",
            ReadingWidth::Full => "100%",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PrintMargins {
    Compact,
    #[default]
    Normal,
    Wide,
}

impl PrintMargins {
    pub fn css_value(&self) -> &'static str {
        match self {
            PrintMargins::Compact => "8mm",
            PrintMargins::Normal => "15mm",
            PrintMargins::Wide => "25mm",
        }
    }

    pub fn inches(&self) -> f64 {
        match self {
            PrintMargins::Compact => 0.315,
            PrintMargins::Normal => 0.59,
            PrintMargins::Wide => 0.985,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintConfig {
    pub force_light: bool,
    pub font_scale: u32,
    pub margins: PrintMargins,
    pub wrap_code: bool,
    pub include_frontmatter: bool,
    pub frontmatter_cover: bool,
    pub page_numbers: bool,
}

impl Default for PrintConfig {
    fn default() -> Self {
        Self {
            force_light: true,
            font_scale: 100,
            margins: PrintMargins::Normal,
            wrap_code: true,
            include_frontmatter: false,
            frontmatter_cover: false,
            page_numbers: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SidebarTab {
    #[default]
    Outline,
    Files,
    Search,
    Links,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TitleBarPath {
    Hidden,
    #[default]
    Filename,
    FullPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum InactiveTabEviction {
    Off,
    #[default]
    Auto,
    Aggressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Read,
    Split,
    Edit,
}

impl ViewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewMode::Read => "read",
            ViewMode::Split => "split",
            ViewMode::Edit => "edit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollEntry {
    pub path: String,
    pub scroll_y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub color_theme: String,
    pub accent_light: String,
    pub accent_dark: String,
    pub language: String,
    pub zoom_percent: u32,
    pub ui_font: String,
    pub body_font: String,
    pub code_font: String,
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
    pub inactive_tab_eviction: InactiveTabEviction,
    pub image_assets_folder: String,
    #[serde(alias = "status_bar_path")]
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
    pub allowed_file_extensions: Vec<String>,
    pub print: PrintConfig,
    pub recent_files: Vec<String>,
    pub session_tabs: Vec<String>,
    pub session_active_index: usize,
    pub scroll_positions: Vec<ScrollEntry>,
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    pub window_maximized: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            color_theme: "default".to_string(),
            accent_light: cael_core::themes::ACCENT_VALUE_DEFAULT.to_string(),
            accent_dark: cael_core::themes::ACCENT_VALUE_DEFAULT.to_string(),
            language: "system".to_string(),
            zoom_percent: 100,
            ui_font: cael_core::fonts::FONT_VALUE_DEFAULT.to_string(),
            body_font: cael_core::fonts::FONT_VALUE_DEFAULT.to_string(),
            code_font: cael_core::fonts::FONT_VALUE_DEFAULT.to_string(),
            base_font_size: 16,
            toc_font_size: 13,
            reading_width: ReadingWidth::Standard,
            view_mode: ViewMode::Read,
            split_ratio: 50,
            source_wrap: true,
            smart_html_paste: true,
            typewriter_scroll: false,
            enable_wikilinks: false,
            ephemeral_webview: true,
            webview_gpu_acceleration: false,
            boost_ui_contrast: false,
            modal_backdrop_blur: false,
            inactive_tab_eviction: InactiveTabEviction::Auto,
            image_assets_folder: "assets".to_string(),
            title_bar_path: TitleBarPath::Filename,
            show_metrics: false,
            toolbar_visible: true,
            toc_open: false,
            toc_width: 250,
            sidebar_tab: SidebarTab::Outline,
            open_in_tabs: true,
            open_middle_click_in_background: true,
            always_show_tab_bar: false,
            restore_session: true,
            remember_scroll_position: true,
            always_on_top: false,
            mica_backdrop: true,
            match_titlebar_color: true,
            block_remote_images: false,
            confirm_external_links: false,
            open_safe_local_files: true,
            allowed_file_extensions: crate::protocol::default_allowed_extensions(),
            print: PrintConfig::default(),
            recent_files: Vec::new(),
            session_tabs: Vec::new(),
            session_active_index: 0,
            scroll_positions: Vec::new(),
            window_width: None,
            window_height: None,
            window_x: None,
            window_y: None,
            window_maximized: false,
        }
    }
}

/// Sanitizes CaelMark's content/reading font preference while migrating legacy presets
/// (`"System UI"` → `"system"`, `"Serif"` → `"serif"`, `"Monospace"` → `"monospace"`).
pub fn sanitize_content_font_pref(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(cael_core::fonts::FONT_VALUE_DEFAULT) {
        return cael_core::fonts::FONT_VALUE_DEFAULT.to_string();
    }
    if trimmed.eq_ignore_ascii_case("System UI")
        || trimmed.eq_ignore_ascii_case(cael_core::fonts::FONT_VALUE_SYSTEM)
    {
        return cael_core::fonts::FONT_VALUE_SYSTEM.to_string();
    }
    if trimmed.eq_ignore_ascii_case("serif") {
        return "serif".to_string();
    }
    if trimmed.eq_ignore_ascii_case("monospace") {
        return "monospace".to_string();
    }
    cael_core::fonts::sanitize_font_family(trimmed)
        .unwrap_or_else(|| cael_core::fonts::FONT_VALUE_DEFAULT.to_string())
}

fn paths_match(a: &str, b: &str) -> bool {
    if cfg!(target_os = "windows") {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

impl AppConfig {
    pub fn clamp(&mut self) {
        if self.color_theme.trim().is_empty() {
            self.color_theme = "default".to_string();
        }
        self.accent_light = cael_core::themes::sanitize_accent_pref(&self.accent_light);
        self.accent_dark = cael_core::themes::sanitize_accent_pref(&self.accent_dark);
        self.language = cael_core::i18n::sanitize_config_language(&self.language);
        self.ui_font = cael_core::fonts::sanitize_font_pref(&self.ui_font);
        self.body_font = sanitize_content_font_pref(&self.body_font);
        self.code_font = cael_core::fonts::sanitize_font_pref(&self.code_font);
        self.zoom_percent = self.zoom_percent.clamp(50, 300);
        self.base_font_size = self.base_font_size.clamp(12, 24);
        self.toc_font_size = self.toc_font_size.clamp(10, 20);
        self.toc_width = self.toc_width.clamp(180, 520);
        self.split_ratio = self.split_ratio.clamp(20, 80);
        self.image_assets_folder = sanitize_assets_folder(&self.image_assets_folder);
        self.allowed_file_extensions =
            crate::protocol::sanitize_allowed_extensions(&self.allowed_file_extensions);
        self.print.font_scale = self.print.font_scale.clamp(50, 200);
        self.window_width = self.window_width.map(|w| w.clamp(480, 7680));
        self.window_height = self.window_height.map(|h| h.clamp(360, 4320));
        self.window_x = self.window_x.map(|x| x.clamp(-16000, 16000));
        self.window_y = self.window_y.map(|y| y.clamp(-16000, 16000));
        self.recent_files
            .retain(|p| !p.trim().is_empty() && !crate::protocol::is_unc_path_str(p));
        if self.recent_files.len() > 10 {
            self.recent_files.truncate(10);
        }
        self.session_tabs
            .retain(|p| !p.trim().is_empty() && !crate::protocol::is_unc_path_str(p));
        if self.session_tabs.len() > 32 {
            self.session_tabs.truncate(32);
        }
        self.session_active_index = self
            .session_active_index
            .min(self.session_tabs.len().saturating_sub(1));
        self.scroll_positions.retain_mut(|e| {
            let valid = !e.path.trim().is_empty()
                && !crate::protocol::is_unc_path_str(&e.path)
                && e.scroll_y > 0;
            if valid {
                e.scroll_y = e.scroll_y.clamp(1, 5_000_000);
            }
            valid
        });
        if self.scroll_positions.len() > 100 {
            self.scroll_positions.truncate(100);
        }
    }

    pub fn push_recent_file(&mut self, path: &Path) {
        let display = path.to_string_lossy().to_string();
        self.recent_files
            .retain(|existing| !paths_match(existing, &display));
        self.recent_files.insert(0, display);
        self.recent_files
            .retain(|p| !p.trim().is_empty() && !crate::protocol::is_unc_path_str(p));
        if self.recent_files.len() > 10 {
            self.recent_files.truncate(10);
        }
    }

    pub fn prune_missing_recent_files(&mut self) -> bool {
        let before_recent = self.recent_files.len();
        let before_scroll = self.scroll_positions.len();
        let is_safe_existing_file = |raw: &str| {
            let p = Path::new(raw);
            !crate::protocol::is_unc_path_str(raw)
                && !crate::util::symlink_targets_unc(p)
                && std::fs::symlink_metadata(p).is_ok_and(|m| {
                    !crate::util::is_symlink_or_reparse_path(p, &m) && m.file_type().is_file()
                })
        };
        self.recent_files.retain(|p| is_safe_existing_file(p));
        self.scroll_positions
            .retain(|e| is_safe_existing_file(&e.path));
        self.recent_files.len() != before_recent || self.scroll_positions.len() != before_scroll
    }

    pub fn clear_recent_files(&mut self) {
        self.recent_files.clear();
        self.scroll_positions.clear();
    }

    pub fn clear_reading_history(&mut self) {
        self.recent_files.clear();
        self.scroll_positions.clear();
        self.session_tabs.clear();
        self.session_active_index = 0;
    }

    pub fn get_scroll_position(&self, path: &Path) -> Option<i32> {
        if !self.remember_scroll_position {
            return None;
        }
        let target = crate::util::strip_verbatim_str(path);
        if target.trim().is_empty() || crate::protocol::is_unc_path_str(&target) {
            return None;
        }
        self.scroll_positions
            .iter()
            .find(|e| paths_match(&e.path, &target))
            .filter(|e| e.scroll_y > 0)
            .map(|e| e.scroll_y)
    }

    pub fn set_scroll_position(&mut self, path: &Path, scroll_y: i32) {
        if !self.remember_scroll_position {
            return;
        }
        let target = crate::util::strip_verbatim_str(path);
        if target.trim().is_empty() || crate::protocol::is_unc_path_str(&target) {
            return;
        }
        self.scroll_positions
            .retain(|e| !paths_match(&e.path, &target));
        if scroll_y > 0 {
            self.scroll_positions.insert(
                0,
                ScrollEntry {
                    path: target,
                    scroll_y: scroll_y.clamp(1, 5_000_000),
                },
            );
            if self.scroll_positions.len() > 100 {
                self.scroll_positions.truncate(100);
            }
        }
    }

    pub fn set_session(&mut self, tab_paths: Vec<String>, active_index: usize) {
        self.session_tabs = tab_paths
            .into_iter()
            .filter(|p| !p.trim().is_empty() && !crate::protocol::is_unc_path_str(p))
            .take(32)
            .collect();
        self.session_active_index = active_index.min(self.session_tabs.len().saturating_sub(1));
    }

    pub fn clear_session(&mut self) {
        self.session_tabs.clear();
        self.session_active_index = 0;
    }

    pub fn clear_scroll_positions(&mut self) {
        self.scroll_positions.clear();
    }

    pub fn apply_json_patch(&mut self, patch: &serde_json::Value) {
        let Some(obj) = patch.as_object() else {
            return;
        };
        if let Some(v) = obj.get("theme").and_then(|v| v.as_str()) {
            match v {
                "system" => self.theme = ThemeMode::System,
                "light" => self.theme = ThemeMode::Light,
                "dark" => self.theme = ThemeMode::Dark,
                _ => {}
            }
        }
        if let Some(v) = obj.get("zoom_percent").and_then(|v| v.as_u64()) {
            self.zoom_percent = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = obj.get("ui_font").and_then(|v| v.as_str()) {
            self.ui_font = cael_core::fonts::sanitize_font_pref(v);
        }
        if let Some(v) = obj.get("body_font").and_then(|v| v.as_str()) {
            self.body_font = sanitize_content_font_pref(v);
        }
        if let Some(v) = obj.get("code_font").and_then(|v| v.as_str()) {
            self.code_font = cael_core::fonts::sanitize_font_pref(v);
        }
        if let Some(v) = obj.get("base_font_size").and_then(|v| v.as_u64()) {
            self.base_font_size = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = obj.get("toc_font_size").and_then(|v| v.as_u64()) {
            self.toc_font_size = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = obj.get("reading_width").and_then(|v| v.as_str()) {
            match v {
                "narrow" => self.reading_width = ReadingWidth::Narrow,
                "standard" => self.reading_width = ReadingWidth::Standard,
                "wide" => self.reading_width = ReadingWidth::Wide,
                "full" => self.reading_width = ReadingWidth::Full,
                _ => {}
            }
        }
        if let Some(v) = obj.get("view_mode").and_then(|v| v.as_str()) {
            match v {
                "read" => self.view_mode = ViewMode::Read,
                "split" => self.view_mode = ViewMode::Split,
                "edit" => self.view_mode = ViewMode::Edit,
                _ => {}
            }
        }
        if let Some(v) = obj.get("split_ratio").and_then(|v| v.as_u64()) {
            self.split_ratio = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = obj.get("source_wrap").and_then(|v| v.as_bool()) {
            self.source_wrap = v;
        }
        if let Some(v) = obj.get("smart_html_paste").and_then(|v| v.as_bool()) {
            self.smart_html_paste = v;
        }
        if let Some(v) = obj.get("typewriter_scroll").and_then(|v| v.as_bool()) {
            self.typewriter_scroll = v;
        }
        if let Some(v) = obj.get("enable_wikilinks").and_then(|v| v.as_bool()) {
            self.enable_wikilinks = v;
        }
        if let Some(v) = obj.get("ephemeral_webview").and_then(|v| v.as_bool()) {
            self.ephemeral_webview = v;
        }
        if let Some(v) = obj
            .get("webview_gpu_acceleration")
            .and_then(|v| v.as_bool())
        {
            self.webview_gpu_acceleration = v;
        }
        if let Some(v) = obj.get("image_assets_folder").and_then(|v| v.as_str()) {
            self.image_assets_folder = sanitize_assets_folder(v);
        }
        if let Some(v) = obj
            .get("title_bar_path")
            .or_else(|| obj.get("status_bar_path"))
            .and_then(|v| v.as_str())
        {
            match v {
                "hidden" => self.title_bar_path = TitleBarPath::Hidden,
                "filename" => self.title_bar_path = TitleBarPath::Filename,
                "full_path" => self.title_bar_path = TitleBarPath::FullPath,
                _ => {}
            }
        }
        if let Some(v) = obj.get("show_metrics").and_then(|v| v.as_bool()) {
            self.show_metrics = v;
        }
        if let Some(v) = obj.get("toolbar_visible").and_then(|v| v.as_bool()) {
            self.toolbar_visible = v;
        }
        if let Some(v) = obj.get("toc_open").and_then(|v| v.as_bool()) {
            self.toc_open = v;
        }
        if let Some(v) = obj.get("toc_width").and_then(|v| v.as_u64()) {
            self.toc_width = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = obj.get("sidebar_tab").and_then(|v| v.as_str()) {
            match v {
                "outline" => self.sidebar_tab = SidebarTab::Outline,
                "files" => self.sidebar_tab = SidebarTab::Files,
                "search" => self.sidebar_tab = SidebarTab::Search,
                "links" => self.sidebar_tab = SidebarTab::Links,
                _ => {}
            }
        }
        if let Some(v) = obj.get("color_theme").and_then(|v| v.as_str()) {
            let clean = crate::themes::sanitize_theme_id(v);
            if !clean.is_empty() {
                self.color_theme = clean;
            }
        }
        if let Some(v) = obj.get("accent_light").and_then(|v| v.as_str()) {
            self.accent_light = cael_core::themes::sanitize_accent_pref(v);
        }
        if let Some(v) = obj.get("accent_dark").and_then(|v| v.as_str()) {
            self.accent_dark = cael_core::themes::sanitize_accent_pref(v);
        }
        if let Some(v) = obj.get("open_in_tabs").and_then(|v| v.as_bool()) {
            self.open_in_tabs = v;
        }
        if let Some(v) = obj
            .get("open_middle_click_in_background")
            .and_then(|v| v.as_bool())
        {
            self.open_middle_click_in_background = v;
        }
        if let Some(v) = obj.get("always_show_tab_bar").and_then(|v| v.as_bool()) {
            self.always_show_tab_bar = v;
        }
        if let Some(v) = obj.get("restore_session").and_then(|v| v.as_bool()) {
            self.restore_session = v;
            if !v {
                self.clear_session();
            }
        }
        if let Some(v) = obj
            .get("remember_scroll_position")
            .and_then(|v| v.as_bool())
        {
            self.remember_scroll_position = v;
            if !v {
                self.clear_scroll_positions();
            }
        }
        if let Some(v) = obj.get("always_on_top").and_then(|v| v.as_bool()) {
            self.always_on_top = v;
        }
        if let Some(v) = obj.get("boost_ui_contrast").and_then(|v| v.as_bool()) {
            self.boost_ui_contrast = v;
        }
        if let Some(v) = obj.get("modal_backdrop_blur").and_then(|v| v.as_bool()) {
            self.modal_backdrop_blur = v;
        }
        if let Some(s) = obj.get("inactive_tab_eviction").and_then(|v| v.as_str()) {
            match s {
                "off" => self.inactive_tab_eviction = InactiveTabEviction::Off,
                "auto" => self.inactive_tab_eviction = InactiveTabEviction::Auto,
                "aggressive" => self.inactive_tab_eviction = InactiveTabEviction::Aggressive,
                _ => {}
            }
        }
        if let Some(v) = obj.get("mica_backdrop").and_then(|v| v.as_bool()) {
            self.mica_backdrop = v;
        }
        if let Some(v) = obj.get("match_titlebar_color").and_then(|v| v.as_bool()) {
            self.match_titlebar_color = v;
        }
        if let Some(v) = obj.get("block_remote_images").and_then(|v| v.as_bool()) {
            self.block_remote_images = v;
        }
        if let Some(v) = obj.get("confirm_external_links").and_then(|v| v.as_bool()) {
            self.confirm_external_links = v;
        }
        if let Some(v) = obj.get("open_safe_local_files").and_then(|v| v.as_bool()) {
            self.open_safe_local_files = v;
        }
        if let Some(arr) = obj
            .get("allowed_file_extensions")
            .and_then(|v| v.as_array())
        {
            let raw: Vec<String> = arr
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect();
            self.allowed_file_extensions = raw;
        }
        if let Some(print_obj) = obj.get("print").and_then(|v| v.as_object()) {
            if let Some(v) = print_obj.get("force_light").and_then(|v| v.as_bool()) {
                self.print.force_light = v;
            }
            if let Some(v) = print_obj.get("font_scale").and_then(|v| v.as_u64()) {
                self.print.font_scale = v.min(u32::MAX as u64) as u32;
            }
            if let Some(v) = print_obj.get("margins").and_then(|v| v.as_str()) {
                match v {
                    "compact" => self.print.margins = PrintMargins::Compact,
                    "normal" => self.print.margins = PrintMargins::Normal,
                    "wide" => self.print.margins = PrintMargins::Wide,
                    _ => {}
                }
            }
            if let Some(v) = print_obj.get("wrap_code").and_then(|v| v.as_bool()) {
                self.print.wrap_code = v;
            }
            if let Some(v) = print_obj
                .get("include_frontmatter")
                .and_then(|v| v.as_bool())
            {
                self.print.include_frontmatter = v;
            }
            if let Some(v) = print_obj.get("frontmatter_cover").and_then(|v| v.as_bool()) {
                self.print.frontmatter_cover = v;
            }
            if let Some(v) = print_obj.get("page_numbers").and_then(|v| v.as_bool()) {
                self.print.page_numbers = v;
            }
        }
        self.clamp();
    }
}

fn sanitize_assets_folder(raw: &str) -> String {
    crate::storage::sanitize_assets_folder(raw)
}

pub fn default_config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "windows")]
    {
        base.join("Cael").join("CaelMark").join("config.toml")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("cael").join("caelmark").join("config.toml")
    }
}

pub fn load_from(path: &Path) -> AppConfig {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return AppConfig::default();
    };
    let mut cfg: AppConfig = toml::from_str(&raw).unwrap_or_default();
    cfg.clamp();
    cfg
}

struct LockGuard(PathBuf);

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn acquire_lock(lock_path: &Path) -> std::io::Result<LockGuard> {
    use std::fs::OpenOptions;
    use std::time::{Duration, Instant, SystemTime};

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(lock_path) {
            Ok(_) => return Ok(LockGuard(lock_path.to_path_buf())),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    if let Ok(meta) = std::fs::metadata(lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .unwrap_or_default()
                                > Duration::from_secs(10)
                            {
                                let _ = std::fs::remove_file(lock_path);
                                continue;
                            }
                        }
                    }
                }
                if Instant::now() >= deadline {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn update_at<F: FnOnce(&mut AppConfig)>(path: &Path, f: F) -> std::io::Result<AppConfig> {
    flush_pending_saves_for(path);
    update_at_inner(path, f)
}

fn update_at_inner<F: FnOnce(&mut AppConfig)>(path: &Path, f: F) -> std::io::Result<AppConfig> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
    }

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.toml");
    let lock_path = path.with_file_name(format!("{file_name}.lock"));
    let _guard = acquire_lock(&lock_path)?;

    let mut cfg = load_from(path);
    f(&mut cfg);
    cfg.clamp();

    let toml_str = toml::to_string_pretty(&cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let pid = std::process::id();
    let (tmp_path, mut tmp_file) = {
        let mut created = None;
        for _ in 0..16 {
            let mut rnd = [0u8; 4];
            let _ = getrandom::fill(&mut rnd);
            let rand_hex = u32::from_le_bytes(rnd);
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate =
                path.with_file_name(format!(".{file_name}.{pid}.{rand_hex:08x}.{seq}.tmp"));
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => {
                    created = Some((candidate, f));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        created.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "Unable to allocate unique temporary config file",
            )
        })?
    };

    {
        if let Err(e) = tmp_file
            .write_all(toml_str.as_bytes())
            .and_then(|()| tmp_file.sync_all())
        {
            drop(tmp_file);
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        drop(tmp_file);
    }

    let mut last_err = None;
    for _ in 0..20 {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(cfg),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    let _ = std::fs::remove_file(&tmp_path);
    Err(last_err.unwrap_or_else(|| std::io::Error::other("Failed to replace config file")))
}

type ConfigPatchFn = Box<dyn FnOnce(&mut AppConfig) + Send>;

struct PendingConfigBatch {
    patches: Vec<(PathBuf, ConfigPatchFn)>,
    flush_requested: bool,
    flushing: bool,
    first_push: Option<std::time::Instant>,
    last_push: std::time::Instant,
}

struct DebouncedConfigSaver {
    state: std::sync::Arc<(std::sync::Mutex<PendingConfigBatch>, std::sync::Condvar)>,
    started: std::sync::atomic::AtomicBool,
}

impl DebouncedConfigSaver {
    fn new() -> Self {
        Self {
            state: std::sync::Arc::new((
                std::sync::Mutex::new(PendingConfigBatch {
                    patches: Vec::new(),
                    flush_requested: false,
                    flushing: false,
                    first_push: None,
                    last_push: std::time::Instant::now(),
                }),
                std::sync::Condvar::new(),
            )),
            started: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn ensure_started(&self) -> bool {
        if self.started.load(std::sync::atomic::Ordering::Acquire) {
            return true;
        }
        let shared = std::sync::Arc::clone(&self.state);
        match std::thread::Builder::new()
            .name("caelmark-config-saver".to_string())
            .spawn(move || {
                const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);
                const MAX_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);
                let (lock, cv) = &*shared;
                loop {
                    let batch = {
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.patches.is_empty() {
                            guard.flush_requested = false;
                            guard.first_push = None;
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        while !guard.flush_requested {
                            let debounce_elapsed = guard.last_push.elapsed();
                            let max_elapsed = guard
                                .first_push
                                .map(|t| t.elapsed())
                                .unwrap_or(debounce_elapsed);
                            if debounce_elapsed >= DEBOUNCE || max_elapsed >= MAX_WAIT {
                                break;
                            }
                            let rem_debounce = DEBOUNCE.saturating_sub(debounce_elapsed);
                            let rem_max = MAX_WAIT.saturating_sub(max_elapsed);
                            let (g, _) = cv
                                .wait_timeout(guard, rem_debounce.min(rem_max))
                                .unwrap_or_else(|e| e.into_inner());
                            guard = g;
                        }
                        let batch = std::mem::take(&mut guard.patches);
                        guard.flush_requested = false;
                        guard.first_push = None;
                        guard.flushing = true;
                        batch
                    };
                    // Group consecutive patches targeting the same config file into one atomic write.
                    let mut iter = batch.into_iter().peekable();
                    while let Some((first_path, first_fn)) = iter.next() {
                        let mut group = vec![first_fn];
                        while let Some((next_path, _)) = iter.peek() {
                            if *next_path == first_path {
                                if let Some((_, f)) = iter.next() {
                                    group.push(f);
                                }
                            } else {
                                break;
                            }
                        }
                        let _ = update_at_inner(&first_path, |cfg| {
                            for f in group {
                                f(cfg);
                            }
                        });
                    }
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    guard.flushing = false;
                    cv.notify_all();
                }
            }) {
            Ok(_) => {
                self.started
                    .store(true, std::sync::atomic::Ordering::Release);
                true
            }
            Err(_) => false,
        }
    }

    fn schedule<F>(&self, path: &Path, f: F)
    where
        F: FnOnce(&mut AppConfig) + Send + 'static,
    {
        if !self.ensure_started() {
            let _ = update_at_inner(path, f);
            return;
        }
        let now = std::time::Instant::now();
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.first_push.is_none() {
            guard.first_push = Some(now);
        }
        guard.patches.push((path.to_path_buf(), Box::new(f)));
        guard.last_push = now;
        cv.notify_all();
    }

    fn flush(&self, target_path: Option<&Path>) {
        if !self.started.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let has_matching = match target_path {
            Some(p) => guard.flushing || guard.patches.iter().any(|(qp, _)| qp == p),
            None => guard.flushing || !guard.patches.is_empty(),
        };
        if !has_matching {
            return;
        }
        guard.flush_requested = true;
        cv.notify_all();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while (!guard.patches.is_empty() || guard.flushing) && std::time::Instant::now() < deadline
        {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            let (g, _) = cv
                .wait_timeout(guard, rem)
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }
}

fn global_config_saver() -> &'static DebouncedConfigSaver {
    static SAVER: std::sync::OnceLock<DebouncedConfigSaver> = std::sync::OnceLock::new();
    SAVER.get_or_init(DebouncedConfigSaver::new)
}

/// Queues a config mutation onto the debounced background writer (~300 ms coalescing,
/// off the main UI thread) so routine tab switches, scroll saves, and UI preference tweaks
/// never stall window input on synchronous `fsync` while staying multi-window safe.
pub fn schedule_update_at<F>(path: &Path, f: F)
where
    F: FnOnce(&mut AppConfig) + Send + 'static,
{
    global_config_saver().schedule(path, f);
}

fn flush_pending_saves_for(path: &Path) {
    global_config_saver().flush(Some(path));
}

/// Synchronously flushes any queued background config saves before process exit.
pub fn flush_pending_saves() {
    global_config_saver().flush(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[test]
    fn test_default_config_matches_spec() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.theme, ThemeMode::System);
        assert_eq!(cfg.color_theme, "default");
        assert_eq!(cfg.zoom_percent, 100);
        assert_eq!(cfg.ui_font, "default");
        assert_eq!(cfg.body_font, "default");
        assert_eq!(cfg.code_font, "default");
        assert_eq!(cfg.base_font_size, 16);
        assert_eq!(cfg.toc_font_size, 13);
        assert_eq!(cfg.reading_width, ReadingWidth::Standard);
        assert_eq!(cfg.reading_width.css_value(), "860px");
        assert!(cfg.toolbar_visible);
        assert!(!cfg.toc_open);
        assert_eq!(cfg.toc_width, 250);
        assert_eq!(cfg.sidebar_tab, SidebarTab::Outline);
        assert!(cfg.open_in_tabs);
        assert!(cfg.open_middle_click_in_background);
        assert!(!cfg.always_show_tab_bar);
        assert!(cfg.restore_session);
        assert!(cfg.remember_scroll_position);
        assert!(!cfg.always_on_top);
        assert!(cfg.mica_backdrop);
        assert!(cfg.match_titlebar_color);
        assert!(!cfg.block_remote_images);
        assert!(!cfg.confirm_external_links);
        assert!(cfg.open_safe_local_files);
        assert!(cfg.allowed_file_extensions.iter().any(|e| e == "pdf"));
        assert!(cfg.print.force_light);
        assert_eq!(cfg.print.font_scale, 100);
        assert_eq!(cfg.print.margins, PrintMargins::Normal);
        assert_eq!(cfg.print.margins.css_value(), "15mm");
        assert!(cfg.print.wrap_code);
        assert!(!cfg.print.include_frontmatter);
        assert!(cfg.recent_files.is_empty());
        assert!(cfg.session_tabs.is_empty());
        assert_eq!(cfg.session_active_index, 0);
        assert!(cfg.scroll_positions.is_empty());
    }

    #[test]
    fn test_clamping_zoom_font_size_and_print_scale() {
        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "zoom_percent": 999,
            "base_font_size": 4,
            "toc_font_size": 4,
            "toc_width": 50,
            "print": {
                "font_scale": 10
            }
        }));
        assert_eq!(cfg.zoom_percent, 300);
        assert_eq!(cfg.base_font_size, 12);
        assert_eq!(cfg.toc_font_size, 10);
        assert_eq!(cfg.toc_width, 180);
        assert_eq!(cfg.print.font_scale, 50);

        cfg.apply_json_patch(&serde_json::json!({
            "zoom_percent": 20,
            "base_font_size": 99,
            "toc_font_size": 99,
            "toc_width": 999,
            "print": {
                "font_scale": 400
            }
        }));
        assert_eq!(cfg.zoom_percent, 50);
        assert_eq!(cfg.base_font_size, 24);
        assert_eq!(cfg.toc_font_size, 20);
        assert_eq!(cfg.toc_width, 520);
        assert_eq!(cfg.print.font_scale, 200);
    }

    #[test]
    fn test_recent_files_dedup_case_insensitive_and_cap_10() {
        let mut cfg = AppConfig::default();
        for i in 0..12 {
            cfg.push_recent_file(Path::new(&format!(r"C:\Docs\file_{i}.md")));
        }
        assert_eq!(cfg.recent_files.len(), 10);
        assert_eq!(cfg.recent_files[0], r"C:\Docs\file_11.md");

        // Re-adding an existing file moves it to front without duplicating
        // (case-insensitive on Windows, case-sensitive on Unix).
        let duplicate = if cfg!(target_os = "windows") {
            r"c:\docs\FILE_5.MD"
        } else {
            r"C:\Docs\file_5.md"
        };
        cfg.push_recent_file(Path::new(duplicate));
        assert_eq!(cfg.recent_files.len(), 10);
        assert_eq!(cfg.recent_files[0], duplicate);
        assert_eq!(
            cfg.recent_files
                .iter()
                .filter(|p| paths_match(p, r"C:\Docs\file_5.md"))
                .count(),
            1
        );
    }

    #[test]
    fn test_load_corrupt_or_partial_toml_falls_back_to_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        std::fs::write(&path, "not = [valid toml").unwrap();
        assert_eq!(load_from(&path), AppConfig::default());

        std::fs::write(&path, "theme = \"dark\"\nzoom_percent = 999\n").unwrap();
        let partial = load_from(&path);
        assert_eq!(partial.theme, ThemeMode::Dark);
        assert_eq!(partial.zoom_percent, 300);
        assert_eq!(partial.base_font_size, 16);
        assert_eq!(partial.toc_font_size, 13);
    }

    #[test]
    fn test_concurrent_update_at_does_not_corrupt_config() {
        let dir = TempDir::new().unwrap();
        let path = Arc::new(dir.path().join("nested").join("config.toml"));

        let mut handles = Vec::new();
        for i in 0..4 {
            let p = Arc::clone(&path);
            handles.push(std::thread::spawn(move || {
                for j in 0..3 {
                    let fpath = PathBuf::from(format!(r"C:\Concurrent\doc_{i}_{j}.md"));
                    update_at(&p, |cfg| {
                        cfg.push_recent_file(&fpath);
                        cfg.zoom_percent = 100 + (i as u32) * 10;
                    })
                    .unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let raw = std::fs::read_to_string(&*path).unwrap();
        let parsed: AppConfig = toml::from_str(&raw).expect("config.toml must remain valid TOML");
        assert_eq!(parsed.recent_files.len(), 10);
        assert!((100..=300).contains(&parsed.zoom_percent));
    }

    #[test]
    fn test_window_geometry_persistence_and_clamping() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let saved = update_at(&path, |cfg| {
            cfg.window_width = Some(100);
            cfg.window_height = Some(99999);
            cfg.window_x = Some(-30000);
            cfg.window_y = Some(240);
            cfg.window_maximized = true;
        })
        .unwrap();

        assert_eq!(saved.window_width, Some(480));
        assert_eq!(saved.window_height, Some(4320));
        assert_eq!(saved.window_x, Some(-16000));
        assert_eq!(saved.window_y, Some(240));
        assert!(saved.window_maximized);

        let loaded = load_from(&path);
        assert_eq!(loaded.window_width, Some(480));
        assert_eq!(loaded.window_height, Some(4320));
        assert_eq!(loaded.window_x, Some(-16000));
        assert_eq!(loaded.window_y, Some(240));
        assert!(loaded.window_maximized);
    }

    #[test]
    fn test_prune_and_clear_recent_files() {
        let dir = TempDir::new().unwrap();
        let real = dir.path().join("real.md");
        std::fs::write(&real, "# Real").unwrap();
        let ghost = dir.path().join("ghost.md");

        let mut cfg = AppConfig::default();
        cfg.push_recent_file(&ghost);
        cfg.push_recent_file(&real);
        assert_eq!(cfg.recent_files.len(), 2);

        assert!(cfg.prune_missing_recent_files());
        assert_eq!(cfg.recent_files, vec![real.to_string_lossy().to_string()]);
        assert!(!cfg.prune_missing_recent_files());

        cfg.clear_recent_files();
        assert!(cfg.recent_files.is_empty());
    }

    #[test]
    fn test_color_theme_tabs_and_pin_patch() {
        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "color_theme": "Nord",
            "sidebar_tab": "files",
            "toc_width": 320,
            "open_in_tabs": false,
            "open_middle_click_in_background": false,
            "always_show_tab_bar": true,
            "always_on_top": true,
            "mica_backdrop": false,
            "match_titlebar_color": false,
        }));
        assert_eq!(cfg.color_theme, "nord");
        assert_eq!(cfg.sidebar_tab, SidebarTab::Files);
        assert_eq!(cfg.toc_width, 320);
        assert!(!cfg.open_in_tabs);
        assert!(!cfg.open_middle_click_in_background);
        assert!(cfg.always_show_tab_bar);
        assert!(cfg.always_on_top);
        assert!(!cfg.mica_backdrop);
        assert!(!cfg.match_titlebar_color);
    }

    #[test]
    fn test_security_settings_patch_and_sanitization() {
        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "block_remote_images": true,
            "confirm_external_links": true,
            "open_safe_local_files": false,
            "allowed_file_extensions": [".TXT", "bat", "exe", "docx", "txt"]
        }));
        assert!(cfg.block_remote_images);
        assert!(cfg.confirm_external_links);
        assert!(!cfg.open_safe_local_files);
        assert_eq!(cfg.allowed_file_extensions, vec!["txt", "docx"]);
    }

    #[test]
    fn test_session_and_scroll_position_persistence_and_toggles() {
        let mut cfg = AppConfig::default();
        let p1 = Path::new(if cfg!(windows) {
            r"\\?\C:\docs\a.md"
        } else {
            "/docs/a.md"
        });
        let p2 = Path::new(if cfg!(windows) {
            r"C:\docs\b.md"
        } else {
            "/docs/b.md"
        });
        let unc = Path::new(r"\\server\share\leak.md");

        cfg.set_scroll_position(p1, 420);
        cfg.set_scroll_position(unc, 900);
        assert_eq!(cfg.get_scroll_position(p1), Some(420));
        assert_eq!(cfg.get_scroll_position(unc), None);

        // Moving to 0 removes the entry cleanly.
        cfg.set_scroll_position(p1, 0);
        assert_eq!(cfg.get_scroll_position(p1), None);

        // Cap at 100 entries (LRU ordering).
        for i in 0..110 {
            let p = PathBuf::from(format!("/docs/f_{i}.md"));
            cfg.set_scroll_position(&p, i + 10);
        }
        assert_eq!(cfg.scroll_positions.len(), 100);
        assert_eq!(cfg.scroll_positions[0].path, "/docs/f_109.md");

        // Session filters UNC paths and clamps active index.
        cfg.set_session(
            vec![
                p1.to_string_lossy().into_owned(),
                unc.to_string_lossy().into_owned(),
                p2.to_string_lossy().into_owned(),
            ],
            99,
        );
        assert_eq!(cfg.session_tabs.len(), 2);
        assert_eq!(cfg.session_active_index, 1);

        // Toggling options off clears stored state and prevents new writes.
        cfg.apply_json_patch(&serde_json::json!({
            "restore_session": false,
            "remember_scroll_position": false
        }));
        assert!(!cfg.restore_session);
        assert!(!cfg.remember_scroll_position);
        assert!(cfg.session_tabs.is_empty());
        assert!(cfg.scroll_positions.is_empty());

        cfg.set_scroll_position(p2, 250);
        assert_eq!(cfg.get_scroll_position(p2), None);
    }

    #[test]
    fn test_view_mode_and_split_ratio_persistence_and_clamping() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let def = AppConfig::default();
        assert_eq!(def.view_mode, ViewMode::Read);
        assert_eq!(def.split_ratio, 50);

        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "view_mode": "split",
            "split_ratio": 5,
        }));
        assert_eq!(cfg.view_mode, ViewMode::Split);
        assert_eq!(cfg.split_ratio, 20);

        cfg.apply_json_patch(&serde_json::json!({
            "view_mode": "edit",
            "split_ratio": 95,
        }));
        assert_eq!(cfg.view_mode, ViewMode::Edit);
        assert_eq!(cfg.split_ratio, 80);

        // Invalid enum string must leave existing view_mode unchanged.
        cfg.apply_json_patch(&serde_json::json!({
            "view_mode": "invalid",
        }));
        assert_eq!(cfg.view_mode, ViewMode::Edit);

        let saved = update_at(&path, |c| {
            c.view_mode = ViewMode::Split;
            c.split_ratio = 62;
        })
        .unwrap();
        assert_eq!(saved.view_mode, ViewMode::Split);
        assert_eq!(saved.split_ratio, 62);

        let loaded = load_from(&path);
        assert_eq!(loaded.view_mode, ViewMode::Split);
        assert_eq!(loaded.split_ratio, 62);
    }

    #[test]
    fn test_clamp_strips_unc_recent_files_and_clear_wipes_scroll_history() {
        let mut cfg = AppConfig {
            recent_files: vec![
                r"\\evil\share\leak.md".to_string(),
                r"\/evil\share\mixed.md".to_string(),
                r"C:\docs\ok.md".to_string(),
            ],
            ..Default::default()
        };
        cfg.set_scroll_position(Path::new(r"C:\docs\ok.md"), 420);
        cfg.clamp();
        assert_eq!(cfg.recent_files, vec![r"C:\docs\ok.md".to_string()]);
        assert_eq!(cfg.scroll_positions.len(), 1);

        cfg.clear_recent_files();
        assert!(cfg.recent_files.is_empty());
        assert!(cfg.scroll_positions.is_empty());
    }

    #[test]
    fn test_new_feature_config_options_and_clear_reading_history() {
        let mut cfg = AppConfig::default();
        assert!(cfg.smart_html_paste);
        assert!(!cfg.typewriter_scroll);
        assert!(!cfg.enable_wikilinks);
        assert!(cfg.ephemeral_webview);
        assert_eq!(cfg.image_assets_folder, "assets");

        cfg.apply_json_patch(&serde_json::json!({
            "smart_html_paste": false,
            "typewriter_scroll": true,
            "enable_wikilinks": true,
            "ephemeral_webview": false,
            "image_assets_folder": "../CON",
            "sidebar_tab": "search"
        }));
        assert!(!cfg.smart_html_paste);
        assert!(cfg.typewriter_scroll);
        assert!(cfg.enable_wikilinks);
        assert!(!cfg.ephemeral_webview);
        assert_eq!(cfg.image_assets_folder, "assets");
        assert_eq!(cfg.sidebar_tab, SidebarTab::Search);

        cfg.apply_json_patch(&serde_json::json!({ "sidebar_tab": "links" }));
        assert_eq!(cfg.sidebar_tab, SidebarTab::Links);

        cfg.apply_json_patch(&serde_json::json!({ "image_assets_folder": "media_files" }));
        assert_eq!(cfg.image_assets_folder, "media_files");

        cfg.push_recent_file(Path::new(r"C:\docs\a.md"));
        cfg.set_scroll_position(Path::new(r"C:\docs\a.md"), 120);
        cfg.set_session(vec![r"C:\docs\a.md".to_string()], 0);
        cfg.clear_reading_history();
        assert!(cfg.recent_files.is_empty());
        assert!(cfg.scroll_positions.is_empty());
        assert!(cfg.session_tabs.is_empty());
        assert_eq!(cfg.session_active_index, 0);
    }

    #[test]
    fn test_title_bar_path_and_metrics_config_persistence() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let def = AppConfig::default();
        assert_eq!(def.title_bar_path, TitleBarPath::Filename);
        assert!(!def.show_metrics);
        assert!(!def.webview_gpu_acceleration);

        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "title_bar_path": "full_path",
            "show_metrics": true,
            "webview_gpu_acceleration": true,
        }));
        assert_eq!(cfg.title_bar_path, TitleBarPath::FullPath);
        assert!(cfg.show_metrics);
        assert!(cfg.webview_gpu_acceleration);

        cfg.apply_json_patch(&serde_json::json!({
            "title_bar_path": "hidden",
            "show_metrics": false,
        }));
        assert_eq!(cfg.title_bar_path, TitleBarPath::Hidden);
        assert!(!cfg.show_metrics);

        // Invalid enum string must leave existing title_bar_path unchanged.
        cfg.apply_json_patch(&serde_json::json!({
            "title_bar_path": "bogus",
        }));
        assert_eq!(cfg.title_bar_path, TitleBarPath::Hidden);

        let saved = update_at(&path, |c| {
            c.title_bar_path = TitleBarPath::FullPath;
            c.show_metrics = true;
        })
        .unwrap();
        assert_eq!(saved.title_bar_path, TitleBarPath::FullPath);
        assert!(saved.show_metrics);

        let loaded = load_from(&path);
        assert_eq!(loaded.title_bar_path, TitleBarPath::FullPath);
        assert!(loaded.show_metrics);
    }

    #[test]
    fn test_performance_and_contrast_prefs_and_debounced_saver() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let def = AppConfig::default();
        assert!(!def.boost_ui_contrast);
        assert!(!def.modal_backdrop_blur);
        assert_eq!(def.inactive_tab_eviction, InactiveTabEviction::Auto);

        let mut cfg = AppConfig::default();
        cfg.apply_json_patch(&serde_json::json!({
            "boost_ui_contrast": true,
            "modal_backdrop_blur": true,
            "inactive_tab_eviction": "aggressive",
        }));
        assert!(cfg.boost_ui_contrast);
        assert!(cfg.modal_backdrop_blur);
        assert_eq!(cfg.inactive_tab_eviction, InactiveTabEviction::Aggressive);

        cfg.apply_json_patch(&serde_json::json!({
            "inactive_tab_eviction": "off",
        }));
        assert_eq!(cfg.inactive_tab_eviction, InactiveTabEviction::Off);

        // Invalid enum string must leave existing policy intact.
        cfg.apply_json_patch(&serde_json::json!({
            "inactive_tab_eviction": "bogus",
        }));
        assert_eq!(cfg.inactive_tab_eviction, InactiveTabEviction::Off);

        // Coalesce multiple debounced mutations and verify strict linearizability when
        // followed immediately by a synchronous `update_at` (e.g., Clear Reading History).
        schedule_update_at(&path, |c| {
            c.boost_ui_contrast = true;
            c.push_recent_file(Path::new(r"C:\docs\queued.md"));
        });
        schedule_update_at(&path, |c| {
            c.modal_backdrop_blur = true;
            c.inactive_tab_eviction = InactiveTabEviction::Aggressive;
        });
        // Synchronous update must flush the queued patches first so clearing history
        // cannot be overwritten later by the earlier debounced `push_recent_file`.
        let after_sync = update_at(&path, |c| {
            c.clear_reading_history();
        })
        .unwrap();
        assert!(after_sync.boost_ui_contrast);
        assert!(after_sync.modal_backdrop_blur);
        assert_eq!(
            after_sync.inactive_tab_eviction,
            InactiveTabEviction::Aggressive
        );
        assert!(after_sync.recent_files.is_empty());

        flush_pending_saves();
        let loaded = load_from(&path);
        assert!(loaded.boost_ui_contrast);
        assert!(loaded.modal_backdrop_blur);
        assert_eq!(
            loaded.inactive_tab_eviction,
            InactiveTabEviction::Aggressive
        );
        assert!(loaded.recent_files.is_empty());
    }

    #[test]
    fn test_language_default_and_clamp() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.language, "system");

        cfg.language = "en_gb".to_string();
        cfg.clamp();
        assert_eq!(cfg.language, "en-GB");

        cfg.language = "../evil/../../path".to_string();
        cfg.clamp();
        assert_eq!(cfg.language, "system");

        cfg.language = "   ".to_string();
        cfg.clamp();
        assert_eq!(cfg.language, "system");

        cfg.language = "ar".to_string();
        cfg.clamp();
        assert_eq!(cfg.language, "ar");
    }

    #[test]
    fn test_font_prefs_default_migration_and_sanitization() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.ui_font, "default");
        assert_eq!(cfg.body_font, "default");
        assert_eq!(cfg.code_font, "default");

        cfg.body_font = "System UI".to_string();
        cfg.clamp();
        assert_eq!(cfg.body_font, "system");

        cfg.body_font = "Serif".to_string();
        cfg.clamp();
        assert_eq!(cfg.body_font, "serif");

        cfg.body_font = "Monospace".to_string();
        cfg.clamp();
        assert_eq!(cfg.body_font, "monospace");

        cfg.ui_font = "Bad; background:url(x)".to_string();
        cfg.body_font = "Evil<script>".to_string();
        cfg.code_font = "Roboto\u{202E}Mono".to_string();
        cfg.clamp();
        assert_eq!(cfg.ui_font, "default");
        assert_eq!(cfg.body_font, "default");
        assert_eq!(cfg.code_font, "RobotoMono");

        cfg.apply_json_patch(&serde_json::json!({
            "ui_font": "system",
            "body_font": "Georgia",
            "code_font": "Bad\"quote"
        }));
        assert_eq!(cfg.ui_font, "system");
        assert_eq!(cfg.body_font, "Georgia");
        assert_eq!(cfg.code_font, "default");
    }

    #[test]
    fn test_accent_prefs_defaults_and_sanitization() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.accent_light, "default");
        assert_eq!(cfg.accent_dark, "default");

        cfg.accent_light = "  Emerald  ".to_string();
        cfg.accent_dark = "#abc".to_string();
        cfg.clamp();
        assert_eq!(cfg.accent_light, "emerald");
        assert_eq!(cfg.accent_dark, "#aabbcc");

        cfg.apply_json_patch(&serde_json::json!({
            "accent_light": " #1CC68C ",
            "accent_dark": "VIOLET"
        }));
        assert_eq!(cfg.accent_light, "#1cc68c");
        assert_eq!(cfg.accent_dark, "violet");

        cfg.apply_json_patch(&serde_json::json!({
            "accent_light": "THEME",
            "accent_dark": "default"
        }));
        assert_eq!(cfg.accent_light, "default");
        assert_eq!(cfg.accent_dark, "default");

        for hostile in [
            "</style><script>alert(1)</script>",
            "#ff0000; background:url(x)",
            "rgb(0,0,0)",
            "#12345",
            "#gggggg",
            "emerald\u{202E}",
            "",
        ] {
            cfg.accent_light = hostile.to_string();
            cfg.accent_dark = hostile.to_string();
            cfg.clamp();
            assert_eq!(cfg.accent_light, "default", "hostile light: {hostile:?}");
            assert_eq!(cfg.accent_dark, "default", "hostile dark: {hostile:?}");
        }
    }
}
