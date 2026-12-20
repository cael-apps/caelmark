use caelmark::config::{self, AppConfig, ThemeMode};
use caelmark::markdown::{self, RenderedDocument};
use caelmark::protocol::{self, History, HistoryEntry};
use caelmark::template::{self, TabSummary};
use caelmark::themes;
use caelmark::updater::UpdateCheckResult;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace::{self, WorkspaceTree};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
#[cfg(target_os = "windows")]
use wry::Theme as WryTheme;

#[derive(Debug)]
pub enum UserEvent {
    IpcMessage(String),
    FileChanged(PathBuf),
    FilesDropped(Vec<PathBuf>),
    FolderDropped(PathBuf),
    DragHover(bool),
    ExternalOpen(Option<PathBuf>),
    UpdateCheckDone(UpdateCheckResult),
    WorkspaceTreeReady(u64, WorkspaceTree),
    ShowWindow,
}

pub struct TabState {
    pub id: u64,
    pub current_file: Option<PathBuf>,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub raw_markdown: String,
    pub rendered: Option<RenderedDocument>,
    pub history: History,
    pub scroll_y: i32,
    pub pending_fragment: Option<String>,
}

impl TabState {
    pub fn empty(id: u64) -> Self {
        Self {
            id,
            current_file: None,
            doc_dir: None,
            git_root: None,
            raw_markdown: String::new(),
            rendered: None,
            history: History::new(),
            scroll_y: 0,
            pending_fragment: None,
        }
    }

    pub fn display_title(&self) -> String {
        self.current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("New Tab")
            .to_string()
    }
}

pub struct SharedDocState {
    pub config: AppConfig,
    pub system_dark: bool,
    pub is_associated: bool,
    pub tabs: Vec<TabState>,
    pub active_tab_id: u64,
    pub next_tab_id: u64,
    pub doc_version: u64,
}

impl SharedDocState {
    pub fn active_tab(&self) -> &TabState {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .unwrap_or(&self.tabs[0])
    }

    pub fn active_tab_mut(&mut self) -> &mut TabState {
        let target = self.active_tab_id;
        if let Some(idx) = self.tabs.iter().position(|t| t.id == target) {
            &mut self.tabs[idx]
        } else {
            &mut self.tabs[0]
        }
    }

    pub fn tab_summaries(&self) -> Vec<TabSummary> {
        self.tabs
            .iter()
            .map(|t| TabSummary {
                id: t.id,
                title: t.display_title(),
                file_path: t
                    .current_file
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                active: t.id == self.active_tab_id,
            })
            .collect()
    }

    pub fn find_tab_by_path(&self, path: &Path) -> Option<u64> {
        let needle = path.to_string_lossy();
        self.tabs.iter().find_map(|t| {
            t.current_file
                .as_ref()
                .filter(|p| p.to_string_lossy().eq_ignore_ascii_case(&needle))
                .map(|_| t.id)
        })
    }

    pub fn add_empty_tab(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(TabState::empty(id));
        self.active_tab_id = id;
        id
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            let fresh_id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(TabState::empty(fresh_id));
            self.active_tab_id = fresh_id;
        } else if self.active_tab_id == id {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.active_tab_id = self.tabs[next_idx].id;
        }
    }

    pub fn reorder_tab(&mut self, from_id: u64, to_id: u64) -> bool {
        if from_id == to_id {
            return false;
        }
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == from_id) else {
            return false;
        };
        let Some(to_idx) = self.tabs.iter().position(|t| t.id == to_id) else {
            return false;
        };
        let tab = self.tabs.remove(from_idx);
        self.tabs.insert(to_idx, tab);
        true
    }
}

pub fn read_state(shared: &Arc<RwLock<SharedDocState>>) -> RwLockReadGuard<'_, SharedDocState> {
    shared.read().unwrap_or_else(|e| e.into_inner())
}

pub fn write_state(shared: &Arc<RwLock<SharedDocState>>) -> RwLockWriteGuard<'_, SharedDocState> {
    shared.write().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize)]
pub struct LiveReloadPayload<'a> {
    pub raw_markdown: &'a str,
    pub html_body: &'a str,
    pub toc: &'a [markdown::TocEntry],
    pub frontmatter: &'a [markdown::FrontmatterEntry],
    pub has_math: bool,
    pub has_mermaid: bool,
    pub word_count: usize,
    pub reading_minutes: u32,
}

#[derive(Serialize)]
pub struct LinkPreviewPayload<'a> {
    pub seq: u64,
    pub href: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
}

#[derive(Serialize)]
pub struct HistoryStatePayload {
    pub can_back: bool,
    pub can_forward: bool,
}

#[derive(Serialize)]
struct HistoryJumpPayload<'a> {
    fragment: Option<&'a str>,
    scroll_y: Option<i32>,
    can_back: bool,
    can_forward: bool,
}

pub struct LoadDocOptions {
    pub fragment: Option<String>,
    pub scroll_y: Option<i32>,
    pub push_history: bool,
}

pub struct PreparedTabDoc {
    pub clean_path: PathBuf,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub raw_markdown: String,
    pub rendered: RenderedDocument,
    pub updated_cfg: Option<AppConfig>,
}

pub fn effective_dark(theme: ThemeMode, system_dark: bool) -> bool {
    match theme {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_dark,
    }
}

pub fn effective_theme_str(theme: ThemeMode, system_dark: bool) -> &'static str {
    if effective_dark(theme, system_dark) {
        "dark"
    } else {
        "light"
    }
}

#[cfg(target_os = "windows")]
pub fn to_wry_theme(theme: ThemeMode) -> WryTheme {
    match theme {
        ThemeMode::Light => WryTheme::Light,
        ThemeMode::Dark => WryTheme::Dark,
        ThemeMode::System => WryTheme::Auto,
    }
}

pub fn show_unc_blocked_dialog(path: &Path) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Network Path Blocked")
        .set_description(format!(
            "For security, CaelMark blocks loading files over UNC or raw device paths:\n\n{}",
            path.display()
        ))
        .show();
}

/// Validates a path received from an external source (single-instance pipe or UI IPC).
/// Rejects UNC/device paths before canonicalization and rejects non-Markdown extensions.
pub fn validate_external_open_path(path: &Path) -> Option<PathBuf> {
    let clean = util::canonical_local_path(path).ok()?;
    if !protocol::is_markdown_path(&clean) {
        return None;
    }
    Some(clean)
}

pub fn apply_window_appearance(hwnd: isize, cfg: &AppConfig, system_dark: bool) -> (u8, u8, u8) {
    let dark = effective_dark(cfg.theme, system_dark);
    windows_assoc::set_titlebar_dark_mode(hwnd, dark);
    windows_assoc::set_mica_backdrop(hwnd, cfg.mica_backdrop);
    let css = themes::resolve_theme_css(&cfg.color_theme);
    let bg_rgb = themes::extract_theme_bg_rgb(&css, dark);
    windows_assoc::set_window_background_brush(hwnd, bg_rgb.0, bg_rgb.1, bg_rgb.2);
    if cfg.match_titlebar_color {
        let (caption_bgr, text_bgr) = themes::extract_theme_titlebar_colors(&css, dark);
        windows_assoc::set_titlebar_colors(hwnd, caption_bgr, text_bgr);
    } else {
        windows_assoc::set_titlebar_colors(hwnd, None, None);
    }
    bg_rgb
}

pub fn save_window_geometry(
    config_path: &Path,
    window: &tao::window::Window,
    last_logical_size: Option<(u32, u32)>,
    last_phys_pos: Option<(i32, i32)>,
) {
    let is_max = window.is_maximized();
    let _ = config::update_at(config_path, |cfg| {
        cfg.window_maximized = is_max;
        if let Some((w, h)) = last_logical_size {
            cfg.window_width = Some(w);
            cfg.window_height = Some(h);
        }
        if let Some((x, y)) = last_phys_pos {
            cfg.window_x = Some(x);
            cfg.window_y = Some(y);
        }
    });
}

pub fn open_external_with_policy(url: &str, confirm: bool) {
    if confirm {
        let res = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("CaelMark — Open External Link")
            .set_description(format!(
                "Open this external link in your default application?\n\n{url}"
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if res != rfd::MessageDialogResult::Yes {
            return;
        }
    }
    let _ = windows_assoc::open_external_url(url);
}

pub fn sync_window_for_active_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
) {
    let current_file = {
        let st = read_state(shared);
        st.active_tab().current_file.clone()
    };

    match current_file {
        Some(path) => {
            if let Some(w) = watcher.as_mut() {
                let _ = w.watch(&path);
            }
            if let Some(title_name) = path.file_name().and_then(|s| s.to_str()) {
                window.set_title(&format!("CaelMark - {title_name}"));
            } else {
                window.set_title("CaelMark");
            }
        }
        None => {
            if let Some(w) = watcher.as_mut() {
                w.clear();
            }
            window.set_title("CaelMark");
        }
    }
}

pub fn load_document_into_state(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    path: &Path,
    opts: LoadDocOptions,
) -> Option<String> {
    let clean_path = match util::canonical_local_path(path) {
        Ok(p) => p,
        Err(blocked) => {
            show_unc_blocked_dialog(&blocked);
            return None;
        }
    };

    let raw = match markdown::read_markdown_file(&clean_path) {
        Ok(s) => s,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CaelMark — Unable to Open File")
                .set_description(format!("{}\n\n{e}", clean_path.display()))
                .show();
            return None;
        }
    };

    let rendered = markdown::render_markdown(&raw);
    let doc_dir = clean_path.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&clean_path);

    let updated_cfg = config::update_at(config_path, |cfg| {
        cfg.push_recent_file(&clean_path);
    })
    .ok();

    let resolved_scroll = opts.scroll_y;
    let effective_scroll = {
        let mut st = write_state(shared);
        if let Some(cfg) = updated_cfg {
            st.config = cfg;
        }
        let has_fragment = opts.fragment.as_deref().is_some_and(|f| !f.is_empty());
        let saved_scroll = if has_fragment {
            None
        } else {
            resolved_scroll.or_else(|| st.config.get_scroll_position(&clean_path))
        };
        {
            let tab = st.active_tab_mut();
            tab.current_file = Some(clean_path.clone());
            tab.doc_dir = doc_dir;
            tab.git_root = git_root;
            tab.raw_markdown = raw;
            tab.rendered = Some(rendered);
            tab.scroll_y = saved_scroll.unwrap_or(0);
            if opts.push_history {
                tab.history
                    .push(HistoryEntry::new(clean_path.clone(), opts.fragment.clone()));
            }
        }
        st.doc_version += 1;
        (st.doc_version, saved_scroll)
    };
    let (version, saved_scroll) = effective_scroll;

    save_session_state(config_path, shared);
    sync_window_for_active_tab(shared, watcher, window);

    let mdapp = protocol::MDAPP_ORIGIN;
    let url = match opts.fragment.filter(|f| !f.is_empty()) {
        Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
        None => match saved_scroll.filter(|&y| y > 0) {
            Some(y) => format!("{mdapp}/doc?v={version}&scroll={y}"),
            None => format!("{mdapp}/doc?v={version}"),
        },
    };
    Some(url)
}

pub fn save_session_state(config_path: &Path, shared: &Arc<RwLock<SharedDocState>>) {
    let (restore_session, remember_scroll, tab_paths, active_idx, active_file_scroll) = {
        let st = read_state(shared);
        let mut paths = Vec::new();
        let mut active_index = 0usize;
        for tab in &st.tabs {
            if let Some(ref p) = tab.current_file {
                let s = util::strip_verbatim_str(p);
                if !s.trim().is_empty() && !protocol::is_unc_path_str(&s) {
                    if tab.id == st.active_tab_id {
                        active_index = paths.len();
                    }
                    paths.push(s);
                }
            }
        }
        let active_tab = st.active_tab();
        let active_scroll = active_tab
            .current_file
            .as_ref()
            .map(|p| (p.clone(), active_tab.scroll_y));
        (
            st.config.restore_session,
            st.config.remember_scroll_position,
            paths,
            active_index,
            active_scroll,
        )
    };

    if let Ok(updated) = config::update_at(config_path, |cfg| {
        if restore_session {
            cfg.set_session(tab_paths, active_idx);
        } else {
            cfg.clear_session();
        }
        if remember_scroll {
            if let Some((ref file, scroll_y)) = active_file_scroll {
                cfg.set_scroll_position(file, scroll_y);
            }
        }
    }) {
        write_state(shared).config = updated;
    }
}

pub fn save_scroll_for_active_tab(
    config_path: &Path,
    shared: &Arc<RwLock<SharedDocState>>,
    scroll_y: i32,
) {
    let clamped = scroll_y.clamp(0, 5_000_000);
    let persist_target = {
        let mut st = write_state(shared);
        let remember = st.config.remember_scroll_position;
        let tab = st.active_tab_mut();
        tab.scroll_y = clamped;
        if remember {
            tab.current_file.clone()
        } else {
            None
        }
    };
    if let Some(file) = persist_target {
        if let Ok(updated) = config::update_at(config_path, |cfg| {
            cfg.set_scroll_position(&file, clamped);
        }) {
            write_state(shared).config = updated;
        }
    }
}

pub fn step_history(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    from_scroll_y: Option<i32>,
    back: bool,
) {
    let stepped = {
        let mut st = write_state(shared);
        let tab = st.active_tab_mut();
        tab.history.set_current_scroll_y(from_scroll_y);
        let entry = if back {
            tab.history.go_back().cloned()
        } else {
            tab.history.go_forward().cloned()
        };
        entry.map(|e| {
            let same_file = tab.current_file.as_ref().is_some_and(|cur| {
                cur.to_string_lossy()
                    .eq_ignore_ascii_case(&e.path.to_string_lossy())
            });
            let can_back = tab.history.can_back();
            let can_forward = tab.history.can_forward();
            (e, same_file, can_back, can_forward)
        })
    };

    if let Some((e, same_file, can_back, can_forward)) = stepped {
        if same_file {
            let payload = HistoryJumpPayload {
                fragment: e.fragment.as_deref(),
                scroll_y: e.scroll_y,
                can_back,
                can_forward,
            };
            let json = template::safe_json_for_script_tag(&payload);
            let _ = webview.evaluate_script(&format!(
                "window.__caelmarkHistoryJump && window.__caelmarkHistoryJump({json});"
            ));
        } else if let Some(url) = load_document_into_state(
            shared,
            config_path,
            watcher,
            window,
            &e.path,
            LoadDocOptions {
                fragment: e.fragment,
                scroll_y: e.scroll_y,
                push_history: false,
            },
        ) {
            let _ = webview.load_url(&url);
        }
    }
}

pub fn open_path_in_new_or_existing_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    fragment: Option<String>,
) {
    let clean_path = match util::canonical_local_path(path) {
        Ok(p) => p,
        Err(blocked) => {
            show_unc_blocked_dialog(&blocked);
            return;
        }
    };
    let existing = {
        let mut st = write_state(shared);
        if let Some(tab_id) = st.find_tab_by_path(&clean_path) {
            st.active_tab_id = tab_id;
            st.doc_version += 1;
            let scroll = st.active_tab().scroll_y;
            Some((st.doc_version, scroll))
        } else {
            None
        }
    };

    if let Some((version, scroll)) = existing {
        save_session_state(config_path, shared);
        sync_window_for_active_tab(shared, watcher, window);
        let mdapp = protocol::MDAPP_ORIGIN;
        let url = match fragment.filter(|f| !f.is_empty()) {
            Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
            None if scroll > 0 => format!("{mdapp}/doc?v={version}&scroll={scroll}"),
            None => format!("{mdapp}/doc?v={version}"),
        };
        let _ = webview.load_url(&url);
        return;
    }

    let created_new_tab = {
        let mut st = write_state(shared);
        if st.active_tab().current_file.is_some() {
            let prev_id = st.active_tab_id;
            let new_id = st.add_empty_tab();
            Some((prev_id, new_id))
        } else {
            None
        }
    };

    if let Some(url) = load_document_into_state(
        shared,
        config_path,
        watcher,
        window,
        &clean_path,
        LoadDocOptions {
            fragment,
            scroll_y: None,
            push_history: true,
        },
    ) {
        let _ = webview.load_url(&url);
    } else if let Some((prev_id, new_id)) = created_new_tab {
        let mut st = write_state(shared);
        st.close_tab(new_id);
        st.active_tab_id = prev_id;
    }
}

pub fn prepare_tab_document(config_path: &Path, path: &Path) -> Option<PreparedTabDoc> {
    let clean_path = match util::canonical_local_path(path) {
        Ok(p) => p,
        Err(blocked) => {
            show_unc_blocked_dialog(&blocked);
            return None;
        }
    };
    if !clean_path.is_file() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("CaelMark — Unable to Open File")
            .set_description(format!("{}\n\nFile not found.", clean_path.display()))
            .show();
        return None;
    }

    let raw_markdown = match markdown::read_markdown_file(&clean_path) {
        Ok(s) => s,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CaelMark — Unable to Open File")
                .set_description(format!("{}\n\n{e}", clean_path.display()))
                .show();
            return None;
        }
    };

    let rendered = markdown::render_markdown(&raw_markdown);
    let doc_dir = clean_path.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&clean_path);
    let updated_cfg = config::update_at(config_path, |cfg| {
        cfg.push_recent_file(&clean_path);
    })
    .ok();

    Some(PreparedTabDoc {
        clean_path,
        doc_dir,
        git_root,
        raw_markdown,
        rendered,
        updated_cfg,
    })
}

pub fn open_path_in_new_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    opts: LoadDocOptions,
) {
    let Some(doc) = prepare_tab_document(config_path, path) else {
        return;
    };

    let (version, saved_scroll) = {
        let mut st = write_state(shared);
        if let Some(cfg) = doc.updated_cfg {
            st.config = cfg;
        }
        if let Some(y) = opts.scroll_y {
            st.active_tab_mut().scroll_y = y;
        }
        let has_fragment = opts.fragment.as_deref().is_some_and(|f| !f.is_empty());
        let saved_scroll = if has_fragment {
            None
        } else {
            opts.scroll_y
                .or_else(|| st.config.get_scroll_position(&doc.clean_path))
        };
        let id = st.add_empty_tab();
        let tab = st.tabs.iter_mut().find(|t| t.id == id).unwrap();
        tab.current_file = Some(doc.clean_path.clone());
        tab.doc_dir = doc.doc_dir;
        tab.git_root = doc.git_root;
        tab.raw_markdown = doc.raw_markdown;
        tab.rendered = Some(doc.rendered);
        tab.scroll_y = saved_scroll.unwrap_or(0);
        tab.pending_fragment = None;
        tab.history
            .push(HistoryEntry::new(doc.clean_path, opts.fragment.clone()));
        st.doc_version += 1;
        (st.doc_version, saved_scroll)
    };

    save_session_state(config_path, shared);
    sync_window_for_active_tab(shared, watcher, window);
    let mdapp = protocol::MDAPP_ORIGIN;
    let url = match opts.fragment.filter(|f| !f.is_empty()) {
        Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
        None => match saved_scroll.filter(|&y| y > 0) {
            Some(y) => format!("{mdapp}/doc?v={version}&scroll={y}"),
            None => format!("{mdapp}/doc?v={version}"),
        },
    };
    let _ = webview.load_url(&url);
}

pub fn open_workspace_folder(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    dir_path: &Path,
) {
    let clean_dir = match util::canonical_local_path(dir_path) {
        Ok(p) => p,
        Err(blocked) => {
            show_unc_blocked_dialog(&blocked);
            return;
        }
    };
    if clean_dir.parent().is_none() || !clean_dir.is_dir() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("CaelMark — Unable to Open Folder")
            .set_description(format!(
                "Cannot open filesystem root or non-directory:\n\n{}",
                clean_dir.display()
            ))
            .show();
        return;
    }

    let tree = workspace::scan_workspace(&clean_dir, None);
    let Some(entry_file) = workspace::find_default_markdown_file(&tree) else {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("CaelMark — No Markdown Files")
            .set_description(format!(
                "No Markdown files were found in:\n\n{}",
                clean_dir.display()
            ))
            .show();
        return;
    };

    if let Ok(updated) = config::update_at(config_path, |cfg| {
        cfg.toc_open = true;
        cfg.sidebar_tab = config::SidebarTab::Files;
    }) {
        write_state(shared).config = updated;
    }

    open_path_in_new_or_existing_tab(
        shared,
        config_path,
        watcher,
        window,
        webview,
        &entry_file,
        None,
    );

    let needs_folder_reload = {
        let mut st = write_state(shared);
        let tab = st.active_tab_mut();
        if tab.git_root.is_none() {
            tab.git_root = Some(clean_dir);
            true
        } else {
            false
        }
    };
    if needs_folder_reload {
        save_session_state(config_path, shared);
    }
}

pub fn open_path_in_background_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    webview: &wry::WebView,
    path: &Path,
    fragment: Option<String>,
) {
    let Some(doc) = prepare_tab_document(config_path, path) else {
        return;
    };

    let tabs_summary = {
        let mut st = write_state(shared);
        if let Some(cfg) = doc.updated_cfg {
            st.config = cfg;
        }
        let id = st.next_tab_id;
        st.next_tab_id += 1;
        let mut new_tab = TabState::empty(id);
        new_tab.current_file = Some(doc.clean_path.clone());
        new_tab.doc_dir = doc.doc_dir;
        new_tab.git_root = doc.git_root;
        new_tab.raw_markdown = doc.raw_markdown;
        new_tab.rendered = Some(doc.rendered);
        new_tab.pending_fragment = fragment.clone().filter(|f| !f.is_empty());
        new_tab
            .history
            .push(HistoryEntry::new(doc.clean_path, fragment));
        st.tabs.push(new_tab);
        st.tab_summaries()
    };

    save_session_state(config_path, shared);
    let json = template::safe_json_for_script_tag(&tabs_summary);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkTabsUpdated && window.__caelmarkTabsUpdated({json});"
    ));
}

pub fn reload_current_file(
    shared: &Arc<RwLock<SharedDocState>>,
    webview: &wry::WebView,
    path: &Path,
    force_full: bool,
) {
    let Ok(raw) = markdown::read_markdown_file(path) else {
        return;
    };
    let new_doc = markdown::render_markdown(&raw);

    let (needs_full_reload, version) = {
        let mut st = write_state(shared);
        let need_reload = {
            let tab = st.active_tab_mut();
            let prev_math = tab.rendered.as_ref().is_some_and(|d| d.has_math);
            let prev_mermaid = tab.rendered.as_ref().is_some_and(|d| d.has_mermaid);
            let reload = force_full
                || (new_doc.has_math && !prev_math)
                || (new_doc.has_mermaid && !prev_mermaid);
            tab.raw_markdown = raw;
            tab.rendered = Some(new_doc);
            reload
        };
        st.doc_version += 1;
        (need_reload, st.doc_version)
    };

    if needs_full_reload {
        let reloaded_param = if force_full { "&reloaded=1" } else { "" };
        let mdapp = protocol::MDAPP_ORIGIN;
        let _ = webview.load_url(&format!(
            "{mdapp}/doc?v={version}&preserve=1{reloaded_param}"
        ));
    } else {
        let st = read_state(shared);
        let tab = st.active_tab();
        if let Some(ref doc) = tab.rendered {
            let payload = LiveReloadPayload {
                raw_markdown: &tab.raw_markdown,
                html_body: &doc.html_body,
                toc: &doc.toc,
                frontmatter: &doc.frontmatter,
                has_math: doc.has_math,
                has_mermaid: doc.has_mermaid,
                word_count: doc.word_count,
                reading_minutes: doc.reading_minutes,
            };
            let json = template::safe_json_for_script_tag(&payload);
            let _ = webview.evaluate_script(&format!(
                "window.__caelmarkLiveReload && window.__caelmarkLiveReload({json});"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_validate_external_open_path_filters_unc_device_and_non_markdown() {
        assert!(validate_external_open_path(Path::new(r"\\server\share\readme.md")).is_none());
        assert!(validate_external_open_path(Path::new(r"\\?\GLOBALROOT\Device\a.md")).is_none());
        assert!(validate_external_open_path(Path::new(r"\\.\PhysicalDrive0")).is_none());

        let dir = TempDir::new().unwrap();
        let md = dir.path().join("notes.md");
        let exe = dir.path().join("tool.exe");
        let txt = dir.path().join("plain.txt");
        std::fs::write(&md, "# Hello").unwrap();
        std::fs::write(&exe, "MZ").unwrap();
        std::fs::write(&txt, "text").unwrap();

        assert!(validate_external_open_path(&exe).is_none());
        assert!(validate_external_open_path(&txt).is_none());
        let ok = validate_external_open_path(&md).expect("markdown path should be accepted");
        assert!(ok.ends_with("notes.md"));
    }

    #[test]
    fn test_shared_doc_state_tab_lifecycle() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            doc_version: 1,
        };

        let t2 = st.add_empty_tab();
        assert_eq!(t2, 2);
        assert_eq!(st.active_tab_id, 2);
        assert_eq!(st.tabs.len(), 2);

        st.close_tab(2);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_id, 1);

        st.close_tab(1);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_id, 3);
    }

    #[test]
    fn test_shared_doc_state_reorder_tab() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1), TabState::empty(2), TabState::empty(3)],
            active_tab_id: 1,
            next_tab_id: 4,
            doc_version: 1,
        };

        assert!(!st.reorder_tab(1, 1));
        assert!(!st.reorder_tab(1, 99));
        assert!(st.reorder_tab(3, 1));
        let ids: Vec<u64> = st.tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }
}
