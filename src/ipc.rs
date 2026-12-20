#[cfg(target_os = "windows")]
use crate::app_state::to_wry_theme;
use crate::app_state::{
    apply_window_appearance, confirm_all_dirty_tabs_for_close, confirm_replace_active_tab_if_dirty,
    effective_theme_str, load_document_into_state, open_external_with_policy,
    open_path_in_background_tab, open_path_in_new_or_existing_tab, open_path_in_new_tab,
    open_workspace_folder, prompt_confirm_discard_reload, prompt_unsaved_changes,
    push_tabs_and_title, read_state, reload_current_file, save_scroll_for_active_tab,
    save_session_state, save_tab_to_disk, save_window_geometry, show_unc_blocked_dialog,
    step_history, sync_window_for_active_tab, validate_external_open_path, write_state,
    HistoryStatePayload, LinkPreviewPayload, LoadDocOptions, PendingExternalAction, PreviewJob,
    PreviewWorker, SavePromptResult, SharedDocState, UserEvent,
};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use caelmark::config::{self, ViewMode};
use caelmark::fonts;
use caelmark::markdown;
use caelmark::protocol::{self, HistoryEntry, LinkAction};
use caelmark::single_instance;
use caelmark::storage;
use caelmark::template;
use caelmark::themes;
use caelmark::updater;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace;
use percent_encoding::percent_decode_str;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use tao::event_loop::{ControlFlow, EventLoopProxy};
use tao::window::Fullscreen;
#[cfg(target_os = "windows")]
use wry::WebViewExtWindows;

pub struct IpcContext<'a> {
    pub shared: &'a Arc<RwLock<SharedDocState>>,
    pub config_path: &'a Path,
    pub watcher: &'a mut Option<FileWatcher>,
    pub window: &'a tao::window::Window,
    pub webview: &'a wry::WebView,
    pub hwnd: isize,
    pub proxy: &'a EventLoopProxy<UserEvent>,
    pub pipe_name: &'a str,
    pub pipe_listener_started: &'a mut bool,
    pub force_new_window: bool,
    pub window_shown: &'a mut bool,
    pub last_logical_size: Option<(u32, u32)>,
    pub last_phys_pos: Option<(i32, i32)>,
    pub preview_worker: &'a PreviewWorker,
    pub pending_close_token: &'a mut Option<u64>,
    pub pending_external_action: &'a mut Option<(u64, PendingExternalAction)>,
    pub control_flow: &'a mut ControlFlow,
}

pub fn execute_external_action(action: PendingExternalAction, ctx: &mut IpcContext<'_>) {
    match action {
        PendingExternalAction::FilesDropped(paths) => {
            if let Some((first, rest)) = paths.split_first() {
                if !confirm_replace_active_tab_if_dirty(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    ctx.webview,
                ) {
                    return;
                }
                if let Some(url) = load_document_into_state(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    first,
                    LoadDocOptions {
                        fragment: None,
                        scroll_y: None,
                        push_history: true,
                    },
                ) {
                    let _ = ctx.webview.load_url(&url);
                }
                for extra in rest {
                    open_path_in_new_or_existing_tab(
                        ctx.shared,
                        ctx.config_path,
                        ctx.watcher,
                        ctx.window,
                        ctx.webview,
                        extra,
                        None,
                    );
                }
            }
        }
        PendingExternalAction::FolderDropped(dir_path) => {
            open_workspace_folder(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                &dir_path,
            );
        }
        PendingExternalAction::ExternalOpen(path_opt) => {
            if let Some(path) = path_opt {
                if let Some(valid_path) = validate_external_open_path(&path) {
                    open_path_in_new_or_existing_tab(
                        ctx.shared,
                        ctx.config_path,
                        ctx.watcher,
                        ctx.window,
                        ctx.webview,
                        &valid_path,
                        None,
                    );
                }
            }
        }
    }
}

pub fn start_pipe_listener(pipe_name: &str, proxy: EventLoopProxy<UserEvent>) {
    single_instance::start_listener(pipe_name.to_string(), move |path_opt| {
        let _ = proxy.send_event(UserEvent::ExternalOpen(path_opt));
    });
}

fn dispatch_non_markdown_link(
    action: LinkAction,
    open_safe: bool,
    allowed_exts: &[String],
    confirm_ext: bool,
) {
    match action {
        LinkAction::External(url) => open_external_with_policy(&url, confirm_ext),
        LinkAction::OpenFile(p) => {
            if windows_assoc::open_local_file_with_policy(&p, open_safe, allowed_exts).is_err() {
                let _ = windows_assoc::reveal_in_explorer(&p);
            }
        }
        LinkAction::RevealInExplorer(p) => {
            let _ = windows_assoc::reveal_in_explorer(&p);
        }
        LinkAction::OpenFolder(p) => {
            let _ = windows_assoc::open_folder(&p);
        }
        LinkAction::MarkdownFile { .. } | LinkAction::Anchor(_) | LinkAction::Blocked(_) => {}
    }
}

fn apply_optional_active_draft_with_dirty(
    shared: &Arc<RwLock<SharedDocState>>,
    val: &serde_json::Value,
) -> Option<bool> {
    let mut st = write_state(shared);
    let tab_id = st.active_tab_id;
    if let Some(scroll) = val.get("editor_scroll_top").and_then(|v| v.as_i64()) {
        st.active_tab_mut().editor_scroll_top = scroll.clamp(0, 5_000_000) as i32;
    }
    if let Some(sel_start) = val.get("editor_sel_start").and_then(|v| v.as_u64()) {
        st.active_tab_mut().editor_sel_start = sel_start.min(usize::MAX as u64) as usize;
    }
    if let Some(sel_end) = val.get("editor_sel_end").and_then(|v| v.as_u64()) {
        st.active_tab_mut().editor_sel_end = sel_end.min(usize::MAX as u64) as usize;
    }
    let mut dirty_changed = false;
    if let Some(md) = val.get("draft_markdown").and_then(|v| v.as_str()) {
        match st.apply_tab_draft(tab_id, md) {
            Ok(changed) => dirty_changed = changed,
            Err(msg) => {
                drop(st);
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("CaelMark — Document Too Large")
                    .set_description(msg)
                    .show();
                return None;
            }
        }
    }
    Some(dirty_changed)
}

fn apply_optional_active_draft(
    shared: &Arc<RwLock<SharedDocState>>,
    val: &serde_json::Value,
) -> bool {
    apply_optional_active_draft_with_dirty(shared, val).is_some()
}

pub fn handle_ipc_message(msg: &str, ctx: &mut IpcContext<'_>) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(msg) else {
        return;
    };
    let Some(action) = val.get("action").and_then(|a| a.as_str()) else {
        return;
    };

    match action {
        "open_file_dialog" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            if !confirm_replace_active_tab_if_dirty(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
            ) {
                return;
            }
            let picked = rfd::FileDialog::new()
                .add_filter("Markdown Files", &["md", "markdown", "mdown", "mkd"])
                .add_filter("All Files", &["*"])
                .pick_file();
            if let Some(p) = picked {
                if let Some(url) = load_document_into_state(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    &p,
                    LoadDocOptions {
                        fragment: None,
                        scroll_y: None,
                        push_history: true,
                    },
                ) {
                    let _ = ctx.webview.load_url(&url);
                }
            }
        }
        "open_path" => {
            if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
                let path = PathBuf::from(p);
                if protocol::is_unc_path_str(p) || !protocol::is_markdown_path(&path) {
                    return;
                }
                if !apply_optional_active_draft(ctx.shared, &val) {
                    return;
                }
                if !confirm_replace_active_tab_if_dirty(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    ctx.webview,
                ) {
                    return;
                }
                if let Some(url) = load_document_into_state(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    &path,
                    LoadDocOptions {
                        fragment: None,
                        scroll_y: None,
                        push_history: true,
                    },
                ) {
                    let _ = ctx.webview.load_url(&url);
                }
            }
        }
        "open_path_new_tab" => {
            if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
                let path = PathBuf::from(p);
                if protocol::is_unc_path_str(p) || !protocol::is_markdown_path(&path) {
                    return;
                }
                let background = val
                    .get("background")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let from_scroll = val
                    .get("from_scroll_y")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                if background {
                    open_path_in_background_tab(
                        ctx.shared,
                        ctx.config_path,
                        ctx.webview,
                        &path,
                        None,
                    );
                } else {
                    if !apply_optional_active_draft(ctx.shared, &val) {
                        return;
                    }
                    open_path_in_new_tab(
                        ctx.shared,
                        ctx.config_path,
                        ctx.watcher,
                        ctx.window,
                        ctx.webview,
                        &path,
                        LoadDocOptions {
                            fragment: None,
                            scroll_y: from_scroll,
                            push_history: true,
                        },
                    );
                }
            }
        }
        "switch_tab" => {
            if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                if !apply_optional_active_draft(ctx.shared, &val) {
                    return;
                }
                let from_scroll = val
                    .get("from_scroll_y")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                let nav_opt = {
                    let mut st = write_state(ctx.shared);
                    if st.tabs.iter().any(|t| t.id == id) {
                        if let Some(y) = from_scroll {
                            st.active_tab_mut().scroll_y = y;
                        }
                        let departing = if st.config.remember_scroll_position {
                            st.active_tab()
                                .current_file
                                .as_ref()
                                .map(|p| (p.clone(), st.active_tab().scroll_y))
                        } else {
                            None
                        };
                        st.active_tab_id = id;
                        st.doc_version += 1;
                        st.bump_preview_epoch();
                        let version = st.doc_version;
                        let tab = st.active_tab_mut();
                        let frag = tab.pending_fragment.take();
                        let scroll = tab.scroll_y;
                        Some((version, frag, scroll, departing))
                    } else {
                        None
                    }
                };
                if let Some((version, frag, scroll, departing)) = nav_opt {
                    if let Some((dep_file, dep_y)) = departing {
                        if let Ok(updated) = config::update_at(ctx.config_path, |cfg| {
                            cfg.set_scroll_position(&dep_file, dep_y);
                        }) {
                            write_state(ctx.shared).config = updated;
                        }
                    }
                    save_session_state(ctx.config_path, ctx.shared);
                    sync_window_for_active_tab(ctx.shared, ctx.watcher, ctx.window);
                    let mdapp = protocol::MDAPP_ORIGIN;
                    let url = match frag.filter(|f| !f.is_empty()) {
                        Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
                        None if scroll > 0 => {
                            format!("{mdapp}/doc?v={version}&scroll={scroll}")
                        }
                        None => format!("{mdapp}/doc?v={version}"),
                    };
                    let _ = ctx.webview.load_url(&url);
                }
            }
        }
        "close_tab" => {
            if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                let is_closing_active = read_state(ctx.shared).active_tab_id == id;
                if is_closing_active && !apply_optional_active_draft(ctx.shared, &val) {
                    return;
                }
                let dirty_title = {
                    let st = read_state(ctx.shared);
                    st.tabs
                        .iter()
                        .find(|t| t.id == id && t.dirty)
                        .map(crate::app_state::TabState::display_title)
                };
                if let Some(title) = dirty_title {
                    match prompt_unsaved_changes(&title) {
                        SavePromptResult::Save => {
                            if !save_tab_to_disk(
                                ctx.shared,
                                ctx.config_path,
                                ctx.watcher,
                                ctx.window,
                                ctx.webview,
                                id,
                                false,
                                None,
                                None,
                            ) {
                                return;
                            }
                        }
                        SavePromptResult::Discard => {}
                        SavePromptResult::Cancel => return,
                    }
                }
                let (version, frag, scroll) = {
                    let mut st = write_state(ctx.shared);
                    st.close_tab(id);
                    st.doc_version += 1;
                    let version = st.doc_version;
                    let tab = st.active_tab_mut();
                    (version, tab.pending_fragment.take(), tab.scroll_y)
                };
                save_session_state(ctx.config_path, ctx.shared);
                sync_window_for_active_tab(ctx.shared, ctx.watcher, ctx.window);
                let mdapp = protocol::MDAPP_ORIGIN;
                let url = match frag.filter(|f| !f.is_empty()) {
                    Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
                    None if scroll > 0 => {
                        format!("{mdapp}/doc?v={version}&scroll={scroll}")
                    }
                    None => format!("{mdapp}/doc?v={version}"),
                };
                let _ = ctx.webview.load_url(&url);
            }
        }
        "new_tab" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let from_scroll = val
                .get("from_scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, i32::MAX as i64) as i32);
            let version = {
                let mut st = write_state(ctx.shared);
                if let Some(y) = from_scroll {
                    st.active_tab_mut().scroll_y = y;
                }
                st.add_empty_tab();
                st.doc_version += 1;
                st.bump_preview_epoch();
                st.doc_version
            };
            save_session_state(ctx.config_path, ctx.shared);
            sync_window_for_active_tab(ctx.shared, ctx.watcher, ctx.window);
            let _ = ctx
                .webview
                .load_url(&format!("{}/doc?v={version}", protocol::MDAPP_ORIGIN));
        }
        "new_untitled_tab" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let from_scroll = val
                .get("from_scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, i32::MAX as i64) as i32);
            let version = {
                let mut st = write_state(ctx.shared);
                if let Some(y) = from_scroll {
                    st.active_tab_mut().scroll_y = y;
                }
                st.add_untitled_tab();
                st.doc_version += 1;
                st.bump_preview_epoch();
                st.doc_version
            };
            save_session_state(ctx.config_path, ctx.shared);
            sync_window_for_active_tab(ctx.shared, ctx.watcher, ctx.window);
            let _ = ctx
                .webview
                .load_url(&format!("{}/doc?v={version}", protocol::MDAPP_ORIGIN));
        }
        "flush_for_action" => {
            let Some(token) = val.get("token").and_then(|v| v.as_u64()) else {
                return;
            };
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let pending = ctx
                .pending_external_action
                .take()
                .and_then(|(t, act)| (t == token).then_some(act));
            if let Some(act) = pending {
                execute_external_action(act, ctx);
            }
        }
        "set_view_mode" => {
            let mode = match val.get("mode").and_then(|v| v.as_str()) {
                Some("split") => ViewMode::Split,
                Some("edit") => ViewMode::Edit,
                Some("read") => ViewMode::Read,
                _ => return,
            };
            let Some(dirty_changed) = apply_optional_active_draft_with_dirty(ctx.shared, &val)
            else {
                return;
            };
            {
                let mut st = write_state(ctx.shared);
                let tab = st.active_tab_mut();
                tab.view_mode = mode;
                if mode != ViewMode::Read {
                    tab.ensure_saved_baseline();
                }
            }
            if dirty_changed {
                push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
            }
        }
        "set_dirty" => {
            let tab_id = val.get("tab_id").and_then(|v| v.as_u64());
            let dirty = val.get("dirty").and_then(|v| v.as_bool()).unwrap_or(false);
            let changed = {
                let mut st = write_state(ctx.shared);
                let target_id = tab_id.unwrap_or(st.active_tab_id);
                if target_id == st.active_tab_id {
                    st.set_tab_dirty_flag(target_id, dirty)
                } else {
                    false
                }
            };
            if changed {
                push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
            }
        }
        "flush_draft" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
        }
        "render_preview" => {
            let Some(seq) = val.get("seq").and_then(|v| v.as_u64()) else {
                return;
            };
            let Some(raw_md) = val.get("markdown").and_then(|v| v.as_str()) else {
                return;
            };
            if seq == 0 || seq == u64::MAX {
                return;
            }
            if raw_md.len() as u64 > markdown::MAX_MARKDOWN_FILE_BYTES {
                let _ = ctx.webview.evaluate_script(
                    "window.__caelmarkPreviewError && window.__caelmarkPreviewError(\"Document exceeds maximum supported preview size (25 MB).\");",
                );
                return;
            }
            let (tab_id, epoch, dirty_changed) = {
                let mut st = write_state(ctx.shared);
                let active_id = st.active_tab_id;
                let req_tab_id = val
                    .get("tab_id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(active_id);
                if req_tab_id != active_id {
                    return;
                }
                let prev = st.latest_preview_seq.fetch_max(seq, Ordering::Relaxed);
                if seq <= prev {
                    return;
                }
                let dirty_changed = st.apply_tab_draft(active_id, raw_md).unwrap_or(false);
                (
                    active_id,
                    st.preview_epoch.load(Ordering::Relaxed),
                    dirty_changed,
                )
            };
            if dirty_changed {
                push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
            }
            ctx.preview_worker.submit(PreviewJob {
                epoch,
                seq,
                tab_id,
                markdown: raw_md.to_string(),
            });
        }
        "save_file" | "save_file_as" => {
            let tab_id = read_state(ctx.shared).active_tab_id;
            let draft_override = val.get("draft_markdown").and_then(|v| v.as_str());
            let draft_seq = val.get("draft_seq").and_then(|v| v.as_u64());
            let _ = save_tab_to_disk(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                tab_id,
                action == "save_file_as",
                draft_override,
                draft_seq,
            );
        }
        "resolve_conflict" => {
            let resolution = val.get("resolution").and_then(|v| v.as_str()).unwrap_or("");
            let cur_file = read_state(ctx.shared).active_tab().current_file.clone();
            let Some(path) = cur_file else {
                return;
            };
            match resolution {
                "reload" => {
                    reload_current_file(ctx.shared, ctx.window, ctx.webview, &path, true);
                }
                "keep" => {
                    match storage::fingerprint_file(&path, markdown::MAX_MARKDOWN_FILE_BYTES) {
                        Ok(fp) => {
                            let mut st = write_state(ctx.shared);
                            let tab = st.active_tab_mut();
                            tab.last_disk_fingerprint = Some(fp);
                            tab.external_conflict = false;
                            drop(st);
                            let _ = ctx.webview.evaluate_script(
                                "window.__caelmarkExternalConflict && window.__caelmarkExternalConflict(false);",
                            );
                        }
                        Err(e) => {
                            rfd::MessageDialog::new()
                                .set_level(rfd::MessageLevel::Error)
                                .set_title("CaelMark — Conflict Check Failed")
                                .set_description(format!(
                                    "Could not verify the current file on disk:\n{}\n\n{e}",
                                    path.display()
                                ))
                                .show();
                        }
                    }
                }
                _ => {}
            }
        }
        "reorder_tab" => {
            if let (Some(from_id), Some(to_id)) = (
                val.get("from_id").and_then(|v| v.as_u64()),
                val.get("to_id").and_then(|v| v.as_u64()),
            ) {
                let tabs_opt = {
                    let mut st = write_state(ctx.shared);
                    if st.reorder_tab(from_id, to_id) {
                        Some(st.tab_summaries())
                    } else {
                        None
                    }
                };
                if let Some(tabs_summary) = tabs_opt {
                    save_session_state(ctx.config_path, ctx.shared);
                    let json = template::safe_json_for_script_tag(&tabs_summary);
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkTabsUpdated && window.__caelmarkTabsUpdated({json});"
                    ));
                }
            }
        }
        "save_scroll" => {
            if let Some(y) = val
                .get("scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, 5_000_000) as i32)
            {
                save_scroll_for_active_tab(ctx.config_path, ctx.shared, y);
            }
        }
        "navigate_link" => {
            if let Some(href) = val.get("href").and_then(|v| v.as_str()) {
                let (doc_dir, git_root, open_safe, allowed_exts, confirm_ext) = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    (
                        tab.doc_dir.clone(),
                        tab.git_root.clone(),
                        st.config.open_safe_local_files,
                        st.config.allowed_file_extensions.clone(),
                        st.config.confirm_external_links,
                    )
                };
                match protocol::classify_link_with_policy(
                    href,
                    doc_dir.as_deref(),
                    git_root.as_deref(),
                    open_safe,
                    &allowed_exts,
                ) {
                    LinkAction::MarkdownFile { path, fragment } => {
                        if !apply_optional_active_draft(ctx.shared, &val) {
                            return;
                        }
                        if !confirm_replace_active_tab_if_dirty(
                            ctx.shared,
                            ctx.config_path,
                            ctx.watcher,
                            ctx.window,
                            ctx.webview,
                        ) {
                            return;
                        }
                        let from_scroll = val
                            .get("from_scroll_y")
                            .and_then(|v| v.as_i64())
                            .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                        if from_scroll.is_some() {
                            write_state(ctx.shared)
                                .active_tab_mut()
                                .history
                                .set_current_scroll_y(from_scroll);
                        }
                        if let Some(url) = load_document_into_state(
                            ctx.shared,
                            ctx.config_path,
                            ctx.watcher,
                            ctx.window,
                            &path,
                            LoadDocOptions {
                                fragment,
                                scroll_y: None,
                                push_history: true,
                            },
                        ) {
                            let _ = ctx.webview.load_url(&url);
                        }
                    }
                    other => {
                        dispatch_non_markdown_link(other, open_safe, &allowed_exts, confirm_ext);
                    }
                }
            }
        }
        "open_link_new_tab" => {
            if let Some(href) = val.get("href").and_then(|v| v.as_str()) {
                let background = val
                    .get("background")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let from_scroll = val
                    .get("from_scroll_y")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                let (doc_dir, git_root, cur_file, open_safe, allowed_exts, confirm_ext) = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    (
                        tab.doc_dir.clone(),
                        tab.git_root.clone(),
                        tab.current_file.clone(),
                        st.config.open_safe_local_files,
                        st.config.allowed_file_extensions.clone(),
                        st.config.confirm_external_links,
                    )
                };
                match protocol::classify_link_with_policy(
                    href,
                    doc_dir.as_deref(),
                    git_root.as_deref(),
                    open_safe,
                    &allowed_exts,
                ) {
                    LinkAction::MarkdownFile { path, fragment } => {
                        if background {
                            open_path_in_background_tab(
                                ctx.shared,
                                ctx.config_path,
                                ctx.webview,
                                &path,
                                fragment,
                            );
                        } else {
                            if !apply_optional_active_draft(ctx.shared, &val) {
                                return;
                            }
                            open_path_in_new_tab(
                                ctx.shared,
                                ctx.config_path,
                                ctx.watcher,
                                ctx.window,
                                ctx.webview,
                                &path,
                                LoadDocOptions {
                                    fragment,
                                    scroll_y: from_scroll,
                                    push_history: true,
                                },
                            );
                        }
                    }
                    LinkAction::Anchor(fragment) => {
                        if let Some(cur) = cur_file {
                            if background {
                                open_path_in_background_tab(
                                    ctx.shared,
                                    ctx.config_path,
                                    ctx.webview,
                                    &cur,
                                    Some(fragment),
                                );
                            } else {
                                if !apply_optional_active_draft(ctx.shared, &val) {
                                    return;
                                }
                                open_path_in_new_tab(
                                    ctx.shared,
                                    ctx.config_path,
                                    ctx.watcher,
                                    ctx.window,
                                    ctx.webview,
                                    &cur,
                                    LoadDocOptions {
                                        fragment: Some(fragment),
                                        scroll_y: from_scroll,
                                        push_history: true,
                                    },
                                );
                            }
                        }
                    }
                    other => {
                        dispatch_non_markdown_link(other, open_safe, &allowed_exts, confirm_ext);
                    }
                }
            }
        }
        "open_link_new_window" => {
            if let Some(href) = val.get("href").and_then(|v| v.as_str()) {
                let (doc_dir, git_root, cur_file, open_safe, allowed_exts, confirm_ext) = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    (
                        tab.doc_dir.clone(),
                        tab.git_root.clone(),
                        tab.current_file.clone(),
                        st.config.open_safe_local_files,
                        st.config.allowed_file_extensions.clone(),
                        st.config.confirm_external_links,
                    )
                };
                match protocol::classify_link_with_policy(
                    href,
                    doc_dir.as_deref(),
                    git_root.as_deref(),
                    open_safe,
                    &allowed_exts,
                ) {
                    LinkAction::MarkdownFile { path, fragment } => {
                        let clean = match util::canonical_local_path(&path) {
                            Ok(p) => p,
                            Err(blocked) => {
                                show_unc_blocked_dialog(&blocked);
                                return;
                            }
                        };
                        if !clean.is_file() {
                            rfd::MessageDialog::new()
                                .set_level(rfd::MessageLevel::Error)
                                .set_title("CaelMark — Unable to Open File")
                                .set_description(format!("{}\n\nFile not found.", clean.display()))
                                .show();
                        } else if let Ok(exe) = std::env::current_exe() {
                            let mut cmd = std::process::Command::new(exe);
                            cmd.arg("--new-window");
                            if let Some(f) = fragment.filter(|f| !f.is_empty()) {
                                cmd.arg("--fragment").arg(f);
                            }
                            let _ = cmd.arg(clean).spawn();
                        }
                    }
                    LinkAction::Anchor(fragment) => {
                        if let (Some(cur), Ok(exe)) = (cur_file, std::env::current_exe()) {
                            let mut cmd = std::process::Command::new(exe);
                            cmd.arg("--new-window");
                            if !fragment.is_empty() {
                                cmd.arg("--fragment").arg(fragment);
                            }
                            let _ = cmd.arg(util::strip_verbatim(&cur)).spawn();
                        }
                    }
                    other => {
                        dispatch_non_markdown_link(other, open_safe, &allowed_exts, confirm_ext);
                    }
                }
            }
        }
        "preview_link" => {
            if let Some(href) = val.get("href").and_then(|v| v.as_str()) {
                let seq = val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
                let (doc_dir, git_root, open_safe, allowed_exts) = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    (
                        tab.doc_dir.clone(),
                        tab.git_root.clone(),
                        st.config.open_safe_local_files,
                        st.config.allowed_file_extensions.clone(),
                    )
                };
                let action = protocol::classify_link_with_policy(
                    href,
                    doc_dir.as_deref(),
                    git_root.as_deref(),
                    open_safe,
                    &allowed_exts,
                );
                let preview = protocol::format_link_preview(&action);
                let payload = LinkPreviewPayload {
                    seq,
                    href,
                    kind: preview.kind,
                    label: &preview.label,
                };
                let json = template::safe_json_for_script_tag(&payload);
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkLinkPreview && window.__caelmarkLinkPreview({json});"
                ));
            }
        }
        "push_anchor" => {
            if let Some(fragment) = val.get("fragment").and_then(|v| v.as_str()) {
                let from_scroll = val
                    .get("from_scroll_y")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                let state_opt = {
                    let mut st = write_state(ctx.shared);
                    let tab = st.active_tab_mut();
                    tab.current_file.clone().map(|cur_path| {
                        tab.history.set_current_scroll_y(from_scroll);
                        let frag = if fragment.is_empty() {
                            None
                        } else {
                            Some(fragment.to_string())
                        };
                        tab.history.push(HistoryEntry::new(cur_path, frag));
                        HistoryStatePayload {
                            can_back: tab.history.can_back(),
                            can_forward: tab.history.can_forward(),
                        }
                    })
                };
                if let Some(hs) = state_opt {
                    let json = template::safe_json_for_script_tag(&hs);
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkHistoryState && window.__caelmarkHistoryState({json});"
                    ));
                }
            }
        }
        "history_back" | "history_forward" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let from_scroll = val
                .get("scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, i32::MAX as i64) as i32);
            step_history(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                from_scroll,
                action == "history_back",
            );
        }
        "reveal_current_file" => {
            let cur = read_state(ctx.shared).active_tab().current_file.clone();
            if let Some(p) = cur {
                let _ = windows_assoc::reveal_in_explorer(&p);
            }
        }
        "manual_reload" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let (cur, dirty, title) = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (tab.current_file.clone(), tab.dirty, tab.display_title())
            };
            if let Some(p) = cur {
                if dirty && !prompt_confirm_discard_reload(&title) {
                    return;
                }
                reload_current_file(ctx.shared, ctx.window, ctx.webview, &p, true);
            }
        }
        "export_html" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            let export_data = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                let rendered_opt = if tab.dirty {
                    Some(markdown::render_markdown(&tab.raw_markdown))
                } else {
                    tab.rendered.clone()
                };
                rendered_opt.map(|doc| {
                    let title = tab.display_title();
                    let default_name = tab
                        .current_file
                        .as_ref()
                        .and_then(|p| p.file_stem())
                        .and_then(|s| s.to_str())
                        .map(|s| format!("{s}.html"))
                        .unwrap_or_else(|| "document.html".to_string());
                    let eff_theme = effective_theme_str(st.config.theme, st.system_dark);
                    let theme_css = themes::resolve_theme_css(&st.config.color_theme);
                    let custom_css = themes::load_custom_css();
                    let html = themes::export_standalone_html(
                        &title,
                        eff_theme,
                        &theme_css,
                        &custom_css,
                        &doc,
                        st.config.print.include_frontmatter,
                    );
                    (default_name, html)
                })
            };
            if let Some((default_name, html)) = export_data {
                if let Some(save_path) = rfd::FileDialog::new()
                    .add_filter("HTML Document", &["html", "htm"])
                    .set_file_name(&default_name)
                    .save_file()
                {
                    if let Err(e) = std::fs::write(&save_path, html) {
                        rfd::MessageDialog::new()
                            .set_level(rfd::MessageLevel::Error)
                            .set_title("CaelMark — Export Failed")
                            .set_description(format!("{}\n\n{e}", save_path.display()))
                            .show();
                    }
                }
            }
        }
        "save_exported_file" => {
            let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let default_raw = val
                .get("default_name")
                .and_then(|v| v.as_str())
                .unwrap_or("diagram");
            let parsed = match kind {
                "svg" => val
                    .get("utf8")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && s.len() <= 10 * 1024 * 1024)
                    .map(|s| {
                        (
                            "SVG Image",
                            "svg",
                            sanitize_export_filename(default_raw, "diagram.svg"),
                            s.as_bytes().to_vec(),
                        )
                    }),
                "png" => val
                    .get("base64")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && s.len() <= 28 * 1024 * 1024)
                    .and_then(|b64| BASE64_STANDARD.decode(b64).ok())
                    .filter(|bytes| {
                        bytes.len() <= 20 * 1024 * 1024 && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    })
                    .map(|bytes| {
                        (
                            "PNG Image",
                            "png",
                            sanitize_export_filename(default_raw, "diagram.png"),
                            bytes,
                        )
                    }),
                _ => None,
            };
            if let Some((filter_label, ext, file_name, bytes)) = parsed {
                if let Some(save_path) = rfd::FileDialog::new()
                    .add_filter(filter_label, &[ext])
                    .set_file_name(&file_name)
                    .save_file()
                {
                    if let Err(e) = std::fs::write(&save_path, bytes) {
                        rfd::MessageDialog::new()
                            .set_level(rfd::MessageLevel::Error)
                            .set_title("CaelMark — Export Failed")
                            .set_description(format!("{}\n\n{e}", save_path.display()))
                            .show();
                    }
                }
            }
        }
        "save_mdfile_image" => {
            if let Some(raw_uri) = val.get("uri_path").and_then(|v| v.as_str()) {
                let uri_path = raw_uri
                    .strip_prefix(protocol::MDFILE_ORIGIN)
                    .unwrap_or(raw_uri);
                let resolve_ctx = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    tab.doc_dir.clone().map(|d| (d, tab.git_root.clone()))
                };
                if let Some((doc_dir, git_root)) = resolve_ctx {
                    if let Ok(media) =
                        protocol::resolve_mdfile_request(uri_path, &doc_dir, git_root.as_deref())
                    {
                        let decoded_tail = percent_decode_str(
                            uri_path.split(['?', '#']).next().unwrap_or(uri_path),
                        )
                        .decode_utf8_lossy()
                        .into_owned();
                        let default_name = sanitize_export_filename(&decoded_tail, "image.png");
                        let ext_hint = Path::new(&default_name)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("png");
                        if let Some(save_path) = rfd::FileDialog::new()
                            .add_filter("Image", &[ext_hint])
                            .set_file_name(&default_name)
                            .save_file()
                        {
                            if let Err(e) = std::fs::write(&save_path, media.bytes) {
                                rfd::MessageDialog::new()
                                    .set_level(rfd::MessageLevel::Error)
                                    .set_title("CaelMark — Save Image Failed")
                                    .set_description(format!("{}\n\n{e}", save_path.display()))
                                    .show();
                            }
                        }
                    }
                }
            }
        }
        "open_themes_folder" => {
            let dir = themes::user_themes_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = windows_assoc::open_folder(&dir);
        }
        "check_updates" => {
            let tx = ctx.proxy.clone();
            let _ = std::thread::Builder::new()
                .name("caelmark-update-check".to_string())
                .spawn(move || {
                    let res = updater::check_for_updates();
                    let _ = tx.send_event(UserEvent::UpdateCheckDone(res));
                });
        }
        "open_external" => {
            if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                let _ = windows_assoc::open_external_url(url);
            }
        }
        "clear_recent_files" => {
            if let Ok(updated) = config::update_at(ctx.config_path, |cfg| {
                cfg.clear_recent_files();
            }) {
                write_state(ctx.shared).config = updated;
                let _ = ctx.webview.evaluate_script(
                    "window.__caelmarkRecentFiles && window.__caelmarkRecentFiles([]);",
                );
            }
        }
        "toggle_always_on_top" => {
            if let Ok(updated) = config::update_at(ctx.config_path, |cfg| {
                cfg.always_on_top = !cfg.always_on_top;
            }) {
                let pinned = updated.always_on_top;
                write_state(ctx.shared).config = updated;
                ctx.window.set_always_on_top(pinned);
            }
        }
        "update_config" => {
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            if let Some(patch) = val.get("patch") {
                if let Ok(updated) = config::update_at(ctx.config_path, |cfg| {
                    cfg.apply_json_patch(patch);
                }) {
                    let (
                        cfg_snapshot,
                        sys_dark,
                        theme_mode,
                        pinned,
                        tabs_on,
                        csp_changed_ver,
                        link_policy_changed,
                        snapshot_session_now,
                    ) = {
                        let mut st = write_state(ctx.shared);
                        let csp_changed =
                            st.config.block_remote_images != updated.block_remote_images;
                        let link_changed = st.config.open_safe_local_files
                            != updated.open_safe_local_files
                            || st.config.allowed_file_extensions != updated.allowed_file_extensions;
                        let session_turned_on =
                            !st.config.restore_session && updated.restore_session;
                        st.config = updated;
                        let has_doc =
                            st.active_tab().current_file.is_some() || st.active_tab().is_untitled;
                        let reload_ver = if csp_changed && has_doc {
                            st.doc_version += 1;
                            st.bump_preview_epoch();
                            Some(st.doc_version)
                        } else {
                            None
                        };
                        (
                            st.config.clone(),
                            st.system_dark,
                            st.config.theme,
                            st.config.always_on_top,
                            st.config.open_in_tabs,
                            reload_ver,
                            link_changed,
                            session_turned_on,
                        )
                    };
                    if snapshot_session_now {
                        save_session_state(ctx.config_path, ctx.shared);
                    }
                    let bg = apply_window_appearance(ctx.hwnd, &cfg_snapshot, sys_dark);
                    let _ = ctx.webview.set_background_color((bg.0, bg.1, bg.2, 255));
                    #[cfg(target_os = "windows")]
                    let _ = ctx.webview.set_theme(to_wry_theme(theme_mode));
                    #[cfg(not(target_os = "windows"))]
                    let _ = theme_mode;
                    ctx.window.set_always_on_top(pinned);
                    if tabs_on && !*ctx.pipe_listener_started && !ctx.force_new_window {
                        start_pipe_listener(ctx.pipe_name, ctx.proxy.clone());
                        *ctx.pipe_listener_started = true;
                    }
                    if link_policy_changed {
                        let _ = ctx.webview.evaluate_script(
                            "window.__caelmarkClearLinkCache && window.__caelmarkClearLinkCache();",
                        );
                    }
                    if let Some(ver) = csp_changed_ver {
                        let _ = ctx.webview.load_url(&format!(
                            "{}/doc?v={ver}&preserve=1",
                            protocol::MDAPP_ORIGIN
                        ));
                    }
                }
            }
        }
        "app_ready" => {
            if !*ctx.window_shown {
                *ctx.window_shown = true;
                ctx.window.set_visible(true);
                ctx.window.set_focus();
            }
        }
        "close_window" => {
            *ctx.pending_close_token = None;
            if !apply_optional_active_draft(ctx.shared, &val) {
                return;
            }
            if !confirm_all_dirty_tabs_for_close(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
            ) {
                return;
            }
            if let Some(y) = val
                .get("scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, 5_000_000) as i32)
            {
                save_scroll_for_active_tab(ctx.config_path, ctx.shared, y);
            }
            save_session_state(ctx.config_path, ctx.shared);
            ctx.window.set_visible(false);
            save_window_geometry(
                ctx.config_path,
                ctx.window,
                ctx.last_logical_size,
                ctx.last_phys_pos,
            );
            *ctx.control_flow = ControlFlow::Exit;
        }
        "toggle_association" => {
            let currently = windows_assoc::is_registered();
            let res = if currently {
                windows_assoc::unregister()
            } else {
                windows_assoc::register()
            };
            if res.is_ok() {
                let now = windows_assoc::is_registered();
                write_state(ctx.shared).is_associated = now;
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkAssocStatus && window.__caelmarkAssocStatus({now});"
                ));
            }
        }
        "open_default_apps" => {
            let _ = windows_assoc::open_default_apps_settings();
        }
        "list_fonts" => {
            let list = fonts::list_system_fonts();
            let json = template::safe_json_for_script_tag(&list);
            let _ = ctx.webview.evaluate_script(&format!(
                "window.__caelmarkFonts && window.__caelmarkFonts({json});"
            ));
        }
        "list_workspace_files" => {
            let scan_params = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                tab.doc_dir
                    .clone()
                    .map(|dir| (dir, tab.git_root.clone(), st.doc_version))
            };
            if let Some((dir, git_root, ver)) = scan_params {
                let tx = ctx.proxy.clone();
                let _ = std::thread::Builder::new()
                    .name("caelmark-workspace-scan".to_string())
                    .spawn(move || {
                        let tree = workspace::scan_workspace(&dir, git_root.as_deref());
                        let _ = tx.send_event(UserEvent::WorkspaceTreeReady(ver, tree));
                    });
            }
        }
        "toggle_fullscreen" => {
            if ctx.window.fullscreen().is_some() {
                ctx.window.set_fullscreen(None);
            } else {
                ctx.window
                    .set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
        _ => {}
    }
}

fn sanitize_export_filename(raw: &str, fallback: &str) -> String {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = leaf
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}
