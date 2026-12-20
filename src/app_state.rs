use caelmark::config::{self, AppConfig, ThemeMode, ViewMode};
use caelmark::markdown::{self, RenderedDocument};
use caelmark::protocol::{self, History, HistoryEntry};
use caelmark::storage::{self, ContentFingerprint, LineEnding, LoadedFile};
use caelmark::template::{self, TabSummary};
use caelmark::themes;
use caelmark::updater::UpdateCheckResult;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace::{self, WorkspaceTree};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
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
    PreviewRendered {
        epoch: u64,
        seq: u64,
        tab_id: u64,
        doc: RenderedDocument,
    },
    ShowWindow,
    CloseFallback(u64),
    ActionFlushFallback(u64),
}

#[derive(Debug)]
pub struct PreviewJob {
    pub epoch: u64,
    pub seq: u64,
    pub tab_id: u64,
    pub markdown: String,
}

#[derive(Default)]
struct PreviewSlot {
    job: Option<PreviewJob>,
    shutdown: bool,
}

pub struct PreviewWorker {
    slot: Arc<(Mutex<PreviewSlot>, Condvar)>,
}

impl PreviewWorker {
    pub fn start(
        proxy: tao::event_loop::EventLoopProxy<UserEvent>,
        preview_epoch: Arc<AtomicU64>,
        latest_preview_seq: Arc<AtomicU64>,
    ) -> Self {
        let slot = Arc::new((Mutex::new(PreviewSlot::default()), Condvar::new()));
        let slot_bg = Arc::clone(&slot);
        let _ = std::thread::Builder::new()
            .name("caelmark-preview-worker".to_string())
            .spawn(move || loop {
                let job = {
                    let (lock, cv) = &*slot_bg;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while guard.job.is_none() && !guard.shutdown {
                        guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    if guard.shutdown && guard.job.is_none() {
                        return;
                    }
                    guard.job.take()
                };
                if let Some(j) = job {
                    if preview_epoch.load(Ordering::Relaxed) != j.epoch
                        || latest_preview_seq.load(Ordering::Relaxed) != j.seq
                    {
                        continue;
                    }
                    let doc = markdown::render_markdown_with_sourcepos(&j.markdown, true);
                    if preview_epoch.load(Ordering::Relaxed) != j.epoch
                        || latest_preview_seq.load(Ordering::Relaxed) != j.seq
                    {
                        continue;
                    }
                    let _ = proxy.send_event(UserEvent::PreviewRendered {
                        epoch: j.epoch,
                        seq: j.seq,
                        tab_id: j.tab_id,
                        doc,
                    });
                }
            });
        Self { slot }
    }

    pub fn submit(&self, job: PreviewJob) {
        let (lock, cv) = &*self.slot;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.job = Some(job);
        cv.notify_one();
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            cv.notify_all();
        }
    }
}

pub enum PendingExternalAction {
    FilesDropped(Vec<PathBuf>),
    FolderDropped(PathBuf),
    ExternalOpen(Option<PathBuf>),
}

pub struct TabState {
    pub id: u64,
    pub current_file: Option<PathBuf>,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub raw_markdown: String,
    pub saved_markdown_lf: Option<String>,
    pub rendered: Option<RenderedDocument>,
    pub history: History,
    pub scroll_y: i32,
    pub pending_fragment: Option<String>,
    pub is_untitled: bool,
    pub untitled_label: Option<String>,
    pub dirty: bool,
    pub view_mode: ViewMode,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub had_invalid_utf8: bool,
    pub last_disk_fingerprint: Option<ContentFingerprint>,
    pub external_conflict: bool,
    pub editor_scroll_top: i32,
    pub editor_sel_start: usize,
    pub editor_sel_end: usize,
}

impl TabState {
    pub fn empty(id: u64) -> Self {
        Self {
            id,
            current_file: None,
            doc_dir: None,
            git_root: None,
            raw_markdown: String::new(),
            saved_markdown_lf: None,
            rendered: None,
            history: History::new(),
            scroll_y: 0,
            pending_fragment: None,
            is_untitled: false,
            untitled_label: None,
            dirty: false,
            view_mode: ViewMode::Read,
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            last_disk_fingerprint: None,
            external_conflict: false,
            editor_scroll_top: 0,
            editor_sel_start: 0,
            editor_sel_end: 0,
        }
    }

    pub fn display_title(&self) -> String {
        if let Some(ref label) = self.untitled_label {
            if self.current_file.is_none() && self.is_untitled {
                return label.clone();
            }
        }
        self.current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("New Tab")
            .to_string()
    }

    pub fn is_blank_start_tab(&self) -> bool {
        self.current_file.is_none() && !self.is_untitled && !self.dirty
    }

    pub fn ensure_saved_baseline(&mut self) -> &str {
        if self.saved_markdown_lf.is_none() {
            self.saved_markdown_lf = Some(storage::normalize_line_endings_lf(&self.raw_markdown));
        }
        self.saved_markdown_lf.as_deref().unwrap_or("")
    }

    pub fn apply_loaded_file(
        &mut self,
        path: PathBuf,
        doc_dir: Option<PathBuf>,
        git_root: Option<PathBuf>,
        loaded: LoadedFile,
        rendered: RenderedDocument,
        default_view_mode: ViewMode,
    ) {
        self.saved_markdown_lf = if default_view_mode != ViewMode::Read {
            Some(storage::normalize_line_endings_lf(&loaded.text))
        } else {
            None
        };
        self.raw_markdown = loaded.text;
        self.line_ending = loaded.line_ending;
        self.has_bom = loaded.has_bom;
        self.had_invalid_utf8 = loaded.had_invalid_utf8;
        self.last_disk_fingerprint = Some(loaded.fingerprint);
        self.dirty = false;
        self.external_conflict = false;
        self.is_untitled = false;
        self.untitled_label = None;
        self.current_file = Some(path);
        self.doc_dir = doc_dir;
        self.git_root = git_root;
        self.rendered = Some(rendered);
        self.view_mode = default_view_mode;
        self.editor_scroll_top = 0;
        self.editor_sel_start = 0;
        self.editor_sel_end = 0;
    }
}

pub fn format_window_title(tab: &TabState) -> String {
    if tab.is_blank_start_tab() {
        return "CaelMark".to_string();
    }
    let prefix = if tab.dirty { "● " } else { "" };
    let title = tab.display_title();
    format!("CaelMark - {prefix}{title}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskChangeOutcome {
    Ignored,
    Conflict,
    Reloaded { needs_full_reload: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavePromptResult {
    Save,
    Discard,
    Cancel,
}

pub struct SharedDocState {
    pub config: AppConfig,
    pub system_dark: bool,
    pub is_associated: bool,
    pub tabs: Vec<TabState>,
    pub active_tab_id: u64,
    pub next_tab_id: u64,
    pub next_untitled_num: u64,
    pub doc_version: u64,
    pub preview_epoch: Arc<AtomicU64>,
    pub latest_preview_seq: Arc<AtomicU64>,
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
                dirty: t.dirty,
                is_untitled: t.is_untitled,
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
        let mut tab = TabState::empty(id);
        tab.view_mode = self.config.view_mode;
        self.tabs.push(tab);
        self.active_tab_id = id;
        id
    }

    pub fn add_untitled_tab(&mut self) -> u64 {
        let label = format!("Untitled-{}.md", self.next_untitled_num);
        self.next_untitled_num += 1;
        let mode = match self.config.view_mode {
            ViewMode::Edit => ViewMode::Edit,
            _ => ViewMode::Split,
        };
        let empty_rendered = markdown::render_markdown_with_sourcepos("", true);

        let target_id = if self.active_tab().is_blank_start_tab() {
            self.active_tab_id
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(TabState::empty(id));
            self.active_tab_id = id;
            id
        };

        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == target_id) {
            tab.current_file = None;
            tab.doc_dir = None;
            tab.git_root = None;
            tab.raw_markdown.clear();
            tab.saved_markdown_lf = Some(String::new());
            tab.rendered = Some(empty_rendered);
            tab.is_untitled = true;
            tab.untitled_label = Some(label);
            tab.dirty = false;
            tab.external_conflict = false;
            tab.view_mode = mode;
            tab.line_ending = LineEnding::Lf;
            tab.has_bom = false;
            tab.had_invalid_utf8 = false;
            tab.last_disk_fingerprint = None;
            tab.scroll_y = 0;
            tab.editor_scroll_top = 0;
            tab.editor_sel_start = 0;
            tab.editor_sel_end = 0;
        }
        target_id
    }

    pub fn apply_tab_draft(&mut self, tab_id: u64, markdown: &str) -> Result<bool, &'static str> {
        if markdown.len() as u64 > markdown::MAX_MARKDOWN_FILE_BYTES {
            return Err("Document exceeds maximum supported size (25 MB).");
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return Ok(false);
        };
        let baseline = tab.ensure_saved_baseline().to_string();
        let norm = storage::normalize_line_endings_lf(markdown);
        let is_dirty = norm != baseline;
        let changed = tab.dirty != is_dirty;
        tab.raw_markdown = norm;
        tab.dirty = is_dirty;
        Ok(changed)
    }

    pub fn set_tab_dirty_flag(&mut self, tab_id: u64, dirty: bool) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        // Only allow setting dirty=true without full content verification;
        // clearing dirty requires apply_tab_draft matching baseline or save completion.
        if !dirty {
            return false;
        }
        let changed = !tab.dirty;
        tab.dirty = true;
        changed
    }

    pub fn mark_tab_saved(
        &mut self,
        tab_id: u64,
        saved_path: PathBuf,
        content_lf: String,
        fp: ContentFingerprint,
        line_ending: LineEnding,
        has_bom: bool,
    ) {
        let doc_dir = saved_path.parent().map(Path::to_path_buf);
        let git_root = protocol::find_git_root(&saved_path);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            let cur_lf = storage::normalize_line_endings_lf(&tab.raw_markdown);
            let still_dirty = cur_lf != content_lf;
            tab.current_file = Some(saved_path.clone());
            tab.doc_dir = doc_dir;
            tab.git_root = git_root;
            tab.is_untitled = false;
            tab.untitled_label = None;
            tab.dirty = still_dirty;
            tab.external_conflict = false;
            tab.had_invalid_utf8 = false;
            tab.line_ending = line_ending;
            tab.has_bom = has_bom;
            tab.saved_markdown_lf = Some(content_lf.clone());
            if !still_dirty {
                tab.raw_markdown = content_lf;
            }
            tab.last_disk_fingerprint = Some(fp);
            if tab.history.current().is_none() {
                tab.history.push(HistoryEntry::new(saved_path, None));
            }
        }
    }

    pub fn dirty_tab_ids(&self) -> Vec<(u64, String)> {
        self.tabs
            .iter()
            .filter(|t| t.dirty)
            .map(|t| (t.id, t.display_title()))
            .collect()
    }

    pub fn apply_disk_change_to_active(
        &mut self,
        loaded: LoadedFile,
        new_doc: RenderedDocument,
        force_full: bool,
    ) -> DiskChangeOutcome {
        let tab = self.active_tab_mut();
        if !force_full && tab.last_disk_fingerprint == Some(loaded.fingerprint) {
            return DiskChangeOutcome::Ignored;
        }
        if !force_full && tab.dirty {
            tab.external_conflict = true;
            return DiskChangeOutcome::Conflict;
        }
        let prev_math = tab.rendered.as_ref().is_some_and(|d| d.has_math);
        let prev_mermaid = tab.rendered.as_ref().is_some_and(|d| d.has_mermaid);
        let needs_full_reload = force_full
            || (new_doc.has_math && !prev_math && tab.view_mode == ViewMode::Read)
            || (new_doc.has_mermaid && !prev_mermaid && tab.view_mode == ViewMode::Read);
        tab.saved_markdown_lf = if tab.view_mode != ViewMode::Read {
            Some(storage::normalize_line_endings_lf(&loaded.text))
        } else {
            None
        };
        tab.raw_markdown = loaded.text;
        tab.line_ending = loaded.line_ending;
        tab.has_bom = loaded.has_bom;
        tab.had_invalid_utf8 = loaded.had_invalid_utf8;
        tab.last_disk_fingerprint = Some(loaded.fingerprint);
        tab.dirty = false;
        tab.external_conflict = false;
        tab.rendered = Some(new_doc);
        self.doc_version += 1;
        self.bump_preview_epoch();
        DiskChangeOutcome::Reloaded { needs_full_reload }
    }

    pub fn bump_preview_epoch(&self) {
        self.preview_epoch.fetch_add(1, Ordering::Relaxed);
        self.latest_preview_seq.store(0, Ordering::Relaxed);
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
        self.bump_preview_epoch();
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
    pub dirty: bool,
    pub external_conflict: bool,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub force_update_editor: bool,
}

#[derive(Serialize)]
pub struct PreviewPatchPayload<'a> {
    pub seq: u64,
    pub tab_id: u64,
    pub html_body: &'a str,
    pub toc: &'a [markdown::TocEntry],
    pub frontmatter: &'a [markdown::FrontmatterEntry],
    pub has_math: bool,
    pub has_mermaid: bool,
    pub word_count: usize,
    pub reading_minutes: u32,
}

#[derive(Serialize)]
pub struct SaveCompletePayload<'a> {
    pub tab_id: u64,
    pub saved_draft_seq: Option<u64>,
    pub file_path: &'a str,
    pub file_name: &'a str,
    pub dirty: bool,
    pub is_untitled: bool,
    pub external_conflict: bool,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub tabs: &'a [TabSummary],
}

#[derive(Serialize)]
pub struct TabsTitlePayload<'a> {
    pub tabs: &'a [TabSummary],
    pub dirty: bool,
    pub file_name: &'a str,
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
    pub loaded: LoadedFile,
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
    let (current_file, title) = {
        let st = read_state(shared);
        let tab = st.active_tab();
        (tab.current_file.clone(), format_window_title(tab))
    };

    match current_file {
        Some(path) => {
            if let Some(w) = watcher.as_mut() {
                let _ = w.watch(&path);
            }
        }
        None => {
            if let Some(w) = watcher.as_mut() {
                w.clear();
            }
        }
    }
    window.set_title(&title);
}

pub fn prompt_unsaved_changes(title: &str) -> SavePromptResult {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Unsaved Changes")
        .set_description(format!(
            "Save changes to \"{title}\" before continuing?\n\nYes: Save changes\nNo: Discard unsaved changes\nCancel: Stay in document"
        ))
        .set_buttons(rfd::MessageButtons::YesNoCancel)
        .show();
    match res {
        rfd::MessageDialogResult::Yes => SavePromptResult::Save,
        rfd::MessageDialogResult::No => SavePromptResult::Discard,
        _ => SavePromptResult::Cancel,
    }
}

pub fn prompt_confirm_discard_reload(title: &str) -> bool {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Unsaved Changes")
        .set_description(format!(
            "\"{title}\" has unsaved edits.\n\nDiscard your edits and reload from disk?"
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    res == rfd::MessageDialogResult::Yes
}

pub fn prompt_confirm_overwrite_conflict(title: &str) -> bool {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — File Changed on Disk")
        .set_description(format!(
            "\"{title}\" was modified externally on disk.\n\nOverwrite the file on disk with your edits?"
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    res == rfd::MessageDialogResult::Yes
}

pub fn prompt_confirm_lossy_utf8(title: &str) -> bool {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Encoding Warning")
        .set_description(format!(
            "\"{title}\" contained invalid UTF-8 bytes when opened.\n\nSaving will replace invalid sequences with U+FFFD replacement characters. Save anyway?"
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    res == rfd::MessageDialogResult::Yes
}

pub fn push_tabs_and_title(
    shared: &Arc<RwLock<SharedDocState>>,
    window: &tao::window::Window,
    webview: &wry::WebView,
) {
    let (tabs, dirty, file_name, win_title) = {
        let st = read_state(shared);
        let tab = st.active_tab();
        (
            st.tab_summaries(),
            tab.dirty,
            tab.display_title(),
            format_window_title(tab),
        )
    };
    window.set_title(&win_title);
    let payload = TabsTitlePayload {
        tabs: &tabs,
        dirty,
        file_name: &file_name,
    };
    let json = template::safe_json_for_script_tag(&payload);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkDirtyState && window.__caelmarkDirtyState({json});"
    ));
}

#[allow(clippy::too_many_arguments)]
pub fn save_tab_to_disk(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    tab_id: u64,
    force_save_as: bool,
    draft_override: Option<&str>,
    draft_seq: Option<u64>,
) -> bool {
    if let Some(md) = draft_override {
        let res = write_state(shared).apply_tab_draft(tab_id, md);
        if let Err(msg) = res {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CaelMark — Save Failed")
                .set_description(msg)
                .show();
            return false;
        }
    }

    let snapshot = {
        let st = read_state(shared);
        st.tabs.iter().find(|t| t.id == tab_id).map(|t| {
            (
                t.current_file.clone(),
                t.doc_dir.clone(),
                t.display_title(),
                t.raw_markdown.clone(),
                t.line_ending,
                t.has_bom,
                t.had_invalid_utf8,
                t.external_conflict,
                t.last_disk_fingerprint,
            )
        })
    };
    let Some((
        current_file,
        doc_dir,
        display_title,
        raw_markdown,
        line_ending,
        has_bom,
        had_invalid_utf8,
        external_conflict,
        last_disk_fingerprint,
    )) = snapshot
    else {
        return false;
    };

    let (target_path, expected_parent) = match (&current_file, force_save_as) {
        (Some(existing), false) => (existing.clone(), doc_dir),
        _ => {
            let default_name = if display_title.is_empty() {
                "Untitled.md".to_string()
            } else {
                display_title.clone()
            };
            let mut dlg = rfd::FileDialog::new()
                .set_title(format!("Save \"{default_name}\""))
                .add_filter("Markdown Files", &["md", "markdown", "mdown", "mkd"])
                .set_file_name(&default_name);
            if let Some(dir) = doc_dir.as_deref() {
                dlg = dlg.set_directory(dir);
            }
            let Some(picked) = dlg.save_file() else {
                return false;
            };
            match storage::normalize_save_as_path(&picked) {
                Ok(p) => (p, None),
                Err(e) => {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title("CaelMark — Invalid Save Location")
                        .set_description(e.to_string())
                        .show();
                    return false;
                }
            }
        }
    };

    let same_as_current = current_file.as_ref().is_some_and(|cur| {
        if cfg!(target_os = "windows") {
            util::strip_verbatim_str(&target_path)
                .eq_ignore_ascii_case(&util::strip_verbatim_str(cur))
        } else {
            util::strip_verbatim(&target_path) == util::strip_verbatim(cur)
        }
    });

    if had_invalid_utf8 && same_as_current && !prompt_confirm_lossy_utf8(&display_title) {
        return false;
    }

    if same_as_current {
        let disk_changed = external_conflict
            || last_disk_fingerprint.is_some_and(|last_fp| {
                storage::fingerprint_file(&target_path, markdown::MAX_MARKDOWN_FILE_BYTES)
                    .ok()
                    .is_some_and(|disk_fp| disk_fp != last_fp)
            });
        if disk_changed && !prompt_confirm_overwrite_conflict(&display_title) {
            return false;
        }
    }

    let content_lf = storage::normalize_line_endings_lf(&raw_markdown);
    let (written_path, fp) = match storage::atomic_write_markdown(
        &target_path,
        expected_parent.as_deref(),
        &content_lf,
        line_ending,
        has_bom,
    ) {
        Ok(res) => res,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CaelMark — Save Failed")
                .set_description(format!("{}\n\n{e}", target_path.display()))
                .show();
            return false;
        }
    };

    let updated_cfg = config::update_at(config_path, |cfg| {
        cfg.push_recent_file(&written_path);
    })
    .ok();

    let (is_active, still_dirty, tabs_summary, file_name, win_title) = {
        let mut st = write_state(shared);
        if let Some(cfg) = updated_cfg {
            st.config = cfg;
        }
        st.mark_tab_saved(
            tab_id,
            written_path.clone(),
            content_lf,
            fp,
            line_ending,
            has_bom,
        );
        let active = st.active_tab();
        let tab_ref = st.tabs.iter().find(|t| t.id == tab_id);
        (
            st.active_tab_id == tab_id,
            tab_ref.is_some_and(|t| t.dirty),
            st.tab_summaries(),
            tab_ref
                .map(TabState::display_title)
                .unwrap_or_else(|| "Document".to_string()),
            format_window_title(active),
        )
    };

    save_session_state(config_path, shared);
    if is_active {
        sync_window_for_active_tab(shared, watcher, window);
    } else {
        window.set_title(&win_title);
    }

    let path_str = written_path.to_string_lossy();
    let payload = SaveCompletePayload {
        tab_id,
        saved_draft_seq: draft_seq,
        file_path: &path_str,
        file_name: &file_name,
        dirty: still_dirty,
        is_untitled: false,
        external_conflict: false,
        line_ending,
        has_bom,
        tabs: &tabs_summary,
    };
    let json = template::safe_json_for_script_tag(&payload);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkSaveComplete && window.__caelmarkSaveComplete({json});"
    ));
    true
}

pub fn confirm_replace_active_tab_if_dirty(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
) -> bool {
    let dirty_info = {
        let st = read_state(shared);
        let tab = st.active_tab();
        tab.dirty.then(|| (tab.id, tab.display_title()))
    };
    let Some((tab_id, title)) = dirty_info else {
        return true;
    };
    match prompt_unsaved_changes(&title) {
        SavePromptResult::Save => save_tab_to_disk(
            shared,
            config_path,
            watcher,
            window,
            webview,
            tab_id,
            false,
            None,
            None,
        ),
        SavePromptResult::Discard => true,
        SavePromptResult::Cancel => false,
    }
}

pub fn confirm_all_dirty_tabs_for_close(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
) -> bool {
    let dirty_tabs = read_state(shared).dirty_tab_ids();
    for (tab_id, title) in dirty_tabs {
        match prompt_unsaved_changes(&title) {
            SavePromptResult::Save => {
                if !save_tab_to_disk(
                    shared,
                    config_path,
                    watcher,
                    window,
                    webview,
                    tab_id,
                    false,
                    None,
                    None,
                ) {
                    return false;
                }
            }
            SavePromptResult::Discard => {}
            SavePromptResult::Cancel => return false,
        }
    }
    true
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

    let loaded = match storage::read_markdown_file_detailed(
        &clean_path,
        markdown::MAX_MARKDOWN_FILE_BYTES,
    ) {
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

    let default_mode = read_state(shared).config.view_mode;
    let rendered =
        markdown::render_markdown_with_sourcepos(&loaded.text, default_mode != ViewMode::Read);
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
        let cfg_mode = st.config.view_mode;
        {
            let tab = st.active_tab_mut();
            tab.apply_loaded_file(
                clean_path.clone(),
                doc_dir,
                git_root,
                loaded,
                rendered,
                cfg_mode,
            );
            tab.scroll_y = saved_scroll.unwrap_or(0);
            if opts.push_history {
                tab.history
                    .push(HistoryEntry::new(clean_path.clone(), opts.fragment.clone()));
            }
        }
        st.doc_version += 1;
        st.bump_preview_epoch();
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
        } else {
            if !confirm_replace_active_tab_if_dirty(shared, config_path, watcher, window, webview) {
                return;
            }
            if let Some(url) = load_document_into_state(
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
            st.bump_preview_epoch();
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
        if st.active_tab().current_file.is_some() || st.active_tab().is_untitled {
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

pub fn prepare_tab_document(
    config_path: &Path,
    path: &Path,
    default_view_mode: ViewMode,
) -> Option<PreparedTabDoc> {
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

    let loaded = match storage::read_markdown_file_detailed(
        &clean_path,
        markdown::MAX_MARKDOWN_FILE_BYTES,
    ) {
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

    let rendered =
        markdown::render_markdown_with_sourcepos(&loaded.text, default_view_mode != ViewMode::Read);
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
        loaded,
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
    let default_mode = read_state(shared).config.view_mode;
    let Some(doc) = prepare_tab_document(config_path, path, default_mode) else {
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
        let cfg_mode = st.config.view_mode;
        let tab = st.tabs.iter_mut().find(|t| t.id == id).unwrap();
        let clean_path = doc.clean_path.clone();
        tab.apply_loaded_file(
            clean_path.clone(),
            doc.doc_dir,
            doc.git_root,
            doc.loaded,
            doc.rendered,
            cfg_mode,
        );
        tab.scroll_y = saved_scroll.unwrap_or(0);
        tab.pending_fragment = None;
        tab.history
            .push(HistoryEntry::new(clean_path, opts.fragment.clone()));
        st.doc_version += 1;
        st.bump_preview_epoch();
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
    let default_mode = read_state(shared).config.view_mode;
    let Some(doc) = prepare_tab_document(config_path, path, default_mode) else {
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
        let cfg_mode = st.config.view_mode;
        let clean_path = doc.clean_path.clone();
        new_tab.apply_loaded_file(
            clean_path.clone(),
            doc.doc_dir,
            doc.git_root,
            doc.loaded,
            doc.rendered,
            cfg_mode,
        );
        new_tab.pending_fragment = fragment.clone().filter(|f| !f.is_empty());
        new_tab
            .history
            .push(HistoryEntry::new(clean_path, fragment));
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
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    force_full: bool,
) {
    let loaded = match storage::read_markdown_file_detailed(path, markdown::MAX_MARKDOWN_FILE_BYTES)
    {
        Ok(l) => l,
        Err(e) => {
            if force_full {
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("CaelMark — Unable to Reload File")
                    .set_description(format!("{}\n\n{e}", path.display()))
                    .show();
            }
            return;
        }
    };
    let in_editor = read_state(shared).active_tab().view_mode != ViewMode::Read;
    let new_doc = markdown::render_markdown_with_sourcepos(&loaded.text, in_editor);

    let (outcome, version, win_title) = {
        let mut st = write_state(shared);
        let outcome = st.apply_disk_change_to_active(loaded, new_doc, force_full);
        let win_title = format_window_title(st.active_tab());
        (outcome, st.doc_version, win_title)
    };

    match outcome {
        DiskChangeOutcome::Ignored => {}
        DiskChangeOutcome::Conflict => {
            let _ = webview.evaluate_script(
                "window.__caelmarkExternalConflict && window.__caelmarkExternalConflict(true);",
            );
        }
        DiskChangeOutcome::Reloaded { needs_full_reload } => {
            window.set_title(&win_title);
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
                        dirty: tab.dirty,
                        external_conflict: tab.external_conflict,
                        line_ending: tab.line_ending,
                        has_bom: tab.has_bom,
                        force_update_editor: true,
                    };
                    let json = template::safe_json_for_script_tag(&payload);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkLiveReload && window.__caelmarkLiveReload({json});"
                    ));
                }
            }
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
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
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
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };

        assert!(!st.reorder_tab(1, 1));
        assert!(!st.reorder_tab(1, 99));
        assert!(st.reorder_tab(3, 1));
        let ids: Vec<u64> = st.tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }

    #[test]
    fn test_untitled_tab_dirty_and_saved_transitions() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };

        let id = st.add_untitled_tab();
        assert_eq!(id, 1, "reuses blank start tab");
        assert!(st.active_tab().is_untitled);
        assert_eq!(st.active_tab().view_mode, ViewMode::Split);
        assert_eq!(st.active_tab().display_title(), "Untitled-1.md");
        assert!(!st.active_tab().dirty);
        assert_eq!(
            format_window_title(st.active_tab()),
            "CaelMark - Untitled-1.md"
        );

        let changed = st.apply_tab_draft(id, "# Draft").unwrap();
        assert!(changed);
        assert!(st.active_tab().dirty);
        assert_eq!(
            format_window_title(st.active_tab()),
            "CaelMark - ● Untitled-1.md"
        );
        assert_eq!(st.dirty_tab_ids().len(), 1);

        // Reverting back to saved baseline clears dirty flag cleanly.
        assert!(st.apply_tab_draft(id, "").unwrap());
        assert!(!st.active_tab().dirty);

        // Opening a second untitled tab pushes a new tab because tab 1 is untitled.
        let id2 = st.add_untitled_tab();
        assert_eq!(id2, 2);
        assert_eq!(st.active_tab().display_title(), "Untitled-2.md");

        let fp = storage::compute_fingerprint(b"# Saved\r\n");
        let saved_path = if cfg!(windows) {
            PathBuf::from(r"C:\docs\saved.md")
        } else {
            PathBuf::from("/docs/saved.md")
        };
        let _ = st.apply_tab_draft(id2, "# Saved\n").unwrap();
        st.mark_tab_saved(
            id2,
            saved_path,
            "# Saved\n".to_string(),
            fp,
            LineEnding::CrLf,
            false,
        );
        assert!(!st.active_tab().is_untitled);
        assert!(!st.active_tab().dirty);
        assert_eq!(st.active_tab().display_title(), "saved.md");
        assert_eq!(st.active_tab().line_ending, LineEnding::CrLf);
        assert_eq!(st.active_tab().last_disk_fingerprint, Some(fp));
    }

    #[test]
    fn test_self_save_suppression_and_dirty_external_conflict() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };

        let initial_bytes = b"# Hello\r\n";
        let initial_file = LoadedFile {
            text: "# Hello\r\n".to_string(),
            line_ending: LineEnding::CrLf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(initial_bytes),
        };
        st.active_tab_mut().apply_loaded_file(
            PathBuf::from(r"C:\docs\note.md"),
            Some(PathBuf::from(r"C:\docs")),
            None,
            initial_file.clone(),
            markdown::render_markdown(&initial_file.text),
            ViewMode::Split,
        );

        // Self-save event with identical fingerprint is ignored.
        let outcome_self = st.apply_disk_change_to_active(
            initial_file.clone(),
            markdown::render_markdown("# Hello\r\n"),
            false,
        );
        assert_eq!(outcome_self, DiskChangeOutcome::Ignored);

        // CRLF -> LF textarea normalization must not falsely mark dirty.
        assert!(!st.apply_tab_draft(1, "# Hello\n").unwrap());
        assert!(!st.active_tab().dirty);

        // Dirty edits + external disk change triggers conflict without clobbering edits.
        assert!(st.apply_tab_draft(1, "# My Local Edit\n").unwrap());
        let ext_file = LoadedFile {
            text: "# External Change\r\n".to_string(),
            line_ending: LineEnding::CrLf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# External Change\r\n"),
        };
        let outcome_conflict = st.apply_disk_change_to_active(
            ext_file.clone(),
            markdown::render_markdown_with_sourcepos(&ext_file.text, true),
            false,
        );
        assert_eq!(outcome_conflict, DiskChangeOutcome::Conflict);
        assert!(st.active_tab().external_conflict);
        assert_eq!(st.active_tab().raw_markdown, "# My Local Edit\n");

        // Force manual reload replaces buffer and clears conflict + dirty.
        let outcome_force = st.apply_disk_change_to_active(
            ext_file.clone(),
            markdown::render_markdown_with_sourcepos(&ext_file.text, true),
            true,
        );
        assert!(matches!(
            outcome_force,
            DiskChangeOutcome::Reloaded {
                needs_full_reload: true
            }
        ));
        assert!(!st.active_tab().dirty);
        assert!(!st.active_tab().external_conflict);
        assert_eq!(st.active_tab().raw_markdown, "# External Change\r\n");
    }

    #[test]
    fn test_mark_tab_saved_preserves_dirty_when_buffer_changed_during_save() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };
        let id = st.add_untitled_tab();
        assert!(st.apply_tab_draft(id, "# Edited while saving").unwrap());
        let fp = storage::compute_fingerprint(b"# Snapshot");
        st.mark_tab_saved(
            id,
            PathBuf::from(r"C:\docs\race.md"),
            "# Snapshot".to_string(),
            fp,
            LineEnding::Lf,
            false,
        );
        assert!(
            st.active_tab().dirty,
            "newer edits must stay dirty after earlier snapshot finishes saving"
        );
        assert_eq!(st.active_tab().raw_markdown, "# Edited while saving");
        assert_eq!(
            st.active_tab().saved_markdown_lf.as_deref(),
            Some("# Snapshot")
        );
    }

    #[test]
    fn test_set_dirty_cannot_clear_flag_and_reload_bumps_preview_epoch() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };
        let id = st.add_untitled_tab();
        assert!(st.set_tab_dirty_flag(id, true));
        assert!(st.active_tab().dirty);
        assert!(!st.set_tab_dirty_flag(id, false));
        assert!(st.active_tab().dirty);

        st.latest_preview_seq.store(42, Ordering::Relaxed);
        let prev_epoch = st.preview_epoch.load(Ordering::Relaxed);
        let ext = LoadedFile {
            text: "# Fresh".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# Fresh"),
        };
        let _ = st.apply_disk_change_to_active(ext, markdown::render_markdown("# Fresh"), true);
        assert!(st.preview_epoch.load(Ordering::Relaxed) > prev_epoch);
        assert_eq!(st.latest_preview_seq.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_read_mode_does_not_allocate_saved_baseline_and_double_bom_clears_dirty() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
        };
        let loaded = LoadedFile {
            text: "\u{FEFF}# Double BOM".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: true,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"\xEF\xBB\xBF\xEF\xBB\xBF# Double BOM"),
        };
        st.active_tab_mut().apply_loaded_file(
            PathBuf::from(r"C:\docs\dbom.md"),
            Some(PathBuf::from(r"C:\docs")),
            None,
            loaded,
            markdown::render_markdown("# Double BOM"),
            ViewMode::Read,
        );
        assert!(st.active_tab().saved_markdown_lf.is_none());

        assert!(st.apply_tab_draft(1, "\u{FEFF}# Changed").unwrap());
        assert!(st.active_tab().dirty);
        assert!(st.apply_tab_draft(1, "\u{FEFF}# Double BOM").unwrap());
        assert!(!st.active_tab().dirty);
    }
}
