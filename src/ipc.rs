#[cfg(target_os = "windows")]
use crate::app_state::to_wry_theme;
use crate::app_state::{
    apply_window_appearance, begin_save_tab_to_disk, clear_webview_profile_best_effort,
    commit_history_step, continue_save_tab_to_disk, effective_theme_str, format_window_title,
    history_step_needs_dirty_confirm, hydrate_active_tab_if_needed, load_document_into_state,
    open_path_in_background_tab, open_path_in_new_or_existing_tab, open_path_in_new_tab,
    push_tabs_and_title, read_state, reload_current_file, save_scroll_for_active_tab,
    save_session_state, save_window_geometry, show_app_dialog, show_app_notice,
    show_unc_blocked_dialog, spawn_workspace_folder_scan, sync_window_for_active_tab,
    validate_external_open_path, write_state, AfterDirtyPrompt, AppDialogSpec, BackgroundWorkers,
    BacklinksJob, DiffJob, HistoryStatePayload, HtmlExportJob, LinkPreviewPayload, LoadDocOptions,
    PendingDialog, PendingExternalAction, PreviewJob, PreviewWorker, SaveTabOutcome, SearchJob,
    SharedDocState, UserEvent, WorkspaceScanJob,
};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use caelmark::config::{self, ViewMode};
use caelmark::fonts;
use caelmark::markdown::{self, RenderOptions};
use caelmark::protocol::{self, HistoryEntry, LinkAction};
use caelmark::single_instance;
use caelmark::storage;
use caelmark::template;
use caelmark::themes;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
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
    pub bg_workers: &'a BackgroundWorkers,
    pub pending_close_token: &'a mut Option<u64>,
    pub pending_external_action: &'a mut Option<(u64, PendingExternalAction)>,
    pub pending_dialog: &'a mut Option<(u64, PendingDialog)>,
    pub next_dialog_id: &'a mut u64,
    pub startup_notice: &'a mut Option<AppDialogSpec>,
    pub control_flow: &'a mut ControlFlow,
}

fn alloc_dialog_id(ctx: &mut IpcContext<'_>) -> u64 {
    let id = *ctx.next_dialog_id;
    *ctx.next_dialog_id += 1;
    id
}

fn present_pending_dialog(ctx: &mut IpcContext<'_>, spec: AppDialogSpec, pending: PendingDialog) {
    *ctx.pending_dialog = Some((spec.id, pending));
    show_app_dialog(ctx.webview, &spec);
}

fn prompt_or_replace_active_tab(ctx: &mut IpcContext<'_>, after: AfterDirtyPrompt) {
    let dirty_info = {
        let st = read_state(ctx.shared);
        let tab = st.active_tab();
        tab.dirty.then(|| (tab.id, tab.display_title()))
    };
    if let Some((tab_id, title)) = dirty_info {
        let id = alloc_dialog_id(ctx);
        present_pending_dialog(
            ctx,
            AppDialogSpec::unsaved_changes(id, &title, false),
            PendingDialog::UnsavedChanges { tab_id, after },
        );
    } else {
        execute_after_dirty_prompt(ctx, after);
    }
}

fn finish_save_outcome(
    ctx: &mut IpcContext<'_>,
    outcome: SaveTabOutcome,
    after_save: Option<AfterDirtyPrompt>,
) {
    match outcome {
        SaveTabOutcome::Saved => {
            if let Some(after) = after_save {
                execute_after_dirty_prompt(ctx, after);
            }
        }
        SaveTabOutcome::NeedsDialog(boxed) => {
            let (spec, pending) = *boxed;
            present_pending_dialog(ctx, spec, pending);
        }
        SaveTabOutcome::CanceledOrFailed => {}
    }
}

fn execute_after_dirty_prompt(ctx: &mut IpcContext<'_>, after: AfterDirtyPrompt) {
    match after {
        AfterDirtyPrompt::CloseTab(id) => {
            let (version, frag, scroll) = {
                let mut st = write_state(ctx.shared);
                st.close_tab(id);
                st.doc_version += 1;
                let version = st.doc_version;
                let tab = st.active_tab_mut();
                (version, tab.pending_fragment.take(), tab.scroll_y)
            };
            let _ = hydrate_active_tab_if_needed(ctx.shared);
            save_session_state(ctx.config_path, ctx.shared);
            sync_window_for_active_tab(ctx.shared, ctx.watcher, ctx.window);
            let mdapp = protocol::MDAPP_ORIGIN;
            let url = match frag.filter(|f| !f.is_empty()) {
                Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
                None if scroll > 0 => format!("{mdapp}/doc?v={version}&scroll={scroll}"),
                None => format!("{mdapp}/doc?v={version}"),
            };
            let _ = ctx.webview.load_url(&url);
        }
        AfterDirtyPrompt::CloseWindow {
            mut remaining,
            scroll_y,
        } => {
            while let Some((tab_id, fallback_title)) = remaining.first().cloned() {
                remaining.remove(0);
                let live_title = {
                    let st = read_state(ctx.shared);
                    st.tabs
                        .iter()
                        .find(|t| t.id == tab_id && t.dirty)
                        .map(crate::app_state::TabState::display_title)
                };
                if let Some(title) = live_title {
                    let display = if title.is_empty() {
                        fallback_title
                    } else {
                        title
                    };
                    let id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::unsaved_changes(id, &display, true),
                        PendingDialog::UnsavedChanges {
                            tab_id,
                            after: AfterDirtyPrompt::CloseWindow {
                                remaining,
                                scroll_y,
                            },
                        },
                    );
                    return;
                }
            }
            if let Some(y) = scroll_y {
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
        AfterDirtyPrompt::OpenFileDialog => {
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
                    ctx.webview,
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
        AfterDirtyPrompt::OpenPath {
            path,
            line,
            find_query,
        } => {
            if let Some(mut url) = load_document_into_state(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                &path,
                LoadDocOptions {
                    fragment: None,
                    scroll_y: None,
                    push_history: true,
                },
            ) {
                if let Some(line) = line {
                    let sep = if url.contains('?') { '&' } else { '?' };
                    url.push_str(&format!("{sep}line={line}"));
                    if let Some(q) = find_query.filter(|s| !s.is_empty()) {
                        let enc = utf8_percent_encode(&q, NON_ALPHANUMERIC).to_string();
                        url.push_str(&format!("&q={enc}"));
                    }
                }
                let _ = ctx.webview.load_url(&url);
            }
        }
        AfterDirtyPrompt::NavigateMarkdown {
            path,
            fragment,
            from_scroll,
        } => {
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
                ctx.webview,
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
        AfterDirtyPrompt::StepHistory {
            from_scroll_y,
            back,
        } => {
            commit_history_step(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                from_scroll_y,
                back,
            );
        }
        AfterDirtyPrompt::FilesDropped(paths) => {
            if let Some((first, rest)) = paths.split_first() {
                if let Some(url) = load_document_into_state(
                    ctx.shared,
                    ctx.config_path,
                    ctx.watcher,
                    ctx.window,
                    ctx.webview,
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
    }
}

pub fn execute_external_action(action: PendingExternalAction, ctx: &mut IpcContext<'_>) {
    match action {
        PendingExternalAction::FilesDropped(paths) => {
            if !paths.is_empty() {
                prompt_or_replace_active_tab(ctx, AfterDirtyPrompt::FilesDropped(paths));
            }
        }
        PendingExternalAction::FolderDropped(dir_path) => {
            spawn_workspace_folder_scan(ctx.proxy, ctx.webview, &dir_path);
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
    ctx: &mut IpcContext<'_>,
    action: LinkAction,
    open_safe: bool,
    allowed_exts: &[String],
    confirm_ext: bool,
) {
    match action {
        LinkAction::External(url) => {
            if confirm_ext {
                let id = alloc_dialog_id(ctx);
                present_pending_dialog(
                    ctx,
                    AppDialogSpec::confirm_external_link(id, &url),
                    PendingDialog::ConfirmExternalLink { url },
                );
            } else {
                let _ = windows_assoc::open_external_url(&url);
            }
        }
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
    ctx: &IpcContext<'_>,
    val: &serde_json::Value,
) -> Option<bool> {
    let mut st = write_state(ctx.shared);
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
                show_app_notice(ctx.webview, "error", "Document Too Large", msg, None);
                return None;
            }
        }
    }
    Some(dirty_changed)
}

fn apply_optional_active_draft(ctx: &IpcContext<'_>, val: &serde_json::Value) -> bool {
    apply_optional_active_draft_with_dirty(ctx, val).is_some()
}

pub fn handle_ipc_message(msg: &str, ctx: &mut IpcContext<'_>) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(msg) else {
        return;
    };
    let Some(action) = val.get("action").and_then(|a| a.as_str()) else {
        return;
    };

    match action {
        "dialog_response" => {
            let id = val.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
            let choice = val.get("choice").and_then(|v| v.as_str()).unwrap_or("");
            if id == 0 {
                return;
            }
            let pending = match ctx.pending_dialog.as_ref() {
                Some((stored_id, _)) if *stored_id == id => {
                    ctx.pending_dialog.take().map(|(_, p)| p)
                }
                _ => None,
            };
            let Some(pending) = pending else {
                return;
            };
            match pending {
                PendingDialog::UnsavedChanges { tab_id, after } => match choice {
                    "save" => {
                        let outcome = begin_save_tab_to_disk(
                            ctx.shared,
                            ctx.config_path,
                            ctx.watcher,
                            ctx.window,
                            ctx.webview,
                            tab_id,
                            false,
                            None,
                            None,
                            Some(Box::new(after.clone())),
                            ctx.next_dialog_id,
                        );
                        finish_save_outcome(ctx, outcome, Some(after));
                    }
                    "discard" => {
                        execute_after_dirty_prompt(ctx, after);
                    }
                    _ => {}
                },
                PendingDialog::ConfirmDiscardReload { path } => {
                    if choice == "discard" {
                        reload_current_file(ctx.shared, ctx.window, ctx.webview, &path, true);
                    }
                }
                PendingDialog::ConfirmLossyUtf8(mut cont) => {
                    if choice == "save" {
                        cont.skip_lossy_confirm = true;
                        let after = cont.after_save.as_deref().cloned();
                        let outcome = continue_save_tab_to_disk(
                            ctx.shared,
                            ctx.config_path,
                            ctx.watcher,
                            ctx.window,
                            ctx.webview,
                            cont,
                            ctx.next_dialog_id,
                        );
                        finish_save_outcome(ctx, outcome, after);
                    }
                }
                PendingDialog::ConfirmOverwriteConflict(mut cont) => {
                    if choice == "overwrite" {
                        cont.skip_conflict_confirm = true;
                        let after = cont.after_save.as_deref().cloned();
                        let outcome = continue_save_tab_to_disk(
                            ctx.shared,
                            ctx.config_path,
                            ctx.watcher,
                            ctx.window,
                            ctx.webview,
                            cont,
                            ctx.next_dialog_id,
                        );
                        finish_save_outcome(ctx, outcome, after);
                    }
                }
                PendingDialog::ConfirmExternalLink { url } => {
                    if choice == "open" {
                        let _ = windows_assoc::open_external_url(&url);
                    }
                }
            }
        }
        "open_file_dialog" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            prompt_or_replace_active_tab(ctx, AfterDirtyPrompt::OpenFileDialog);
        }
        "open_path" => {
            if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
                let path = PathBuf::from(p);
                if protocol::is_unc_path_str(p) || !protocol::is_markdown_path(&path) {
                    return;
                }
                let target_line = val
                    .get("line")
                    .and_then(|v| v.as_u64())
                    .map(|n| n.min(5_000_000) as usize);
                let find_query = val
                    .get("find_query")
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(200).collect::<String>());
                // Fast-path: jumping to a line inside the already-active file avoids a reload.
                let is_same_active = {
                    let st = read_state(ctx.shared);
                    st.active_tab()
                        .current_file
                        .as_ref()
                        .is_some_and(|cur| util::paths_equal(cur, &path))
                };
                if is_same_active {
                    if let Some(line) = target_line {
                        let q_json =
                            template::safe_json_for_script_tag(&find_query.unwrap_or_default());
                        let _ = ctx.webview.evaluate_script(&format!(
                            "window.__caelmarkJumpToLine && window.__caelmarkJumpToLine({line}, {q_json});"
                        ));
                    }
                    return;
                }
                if !apply_optional_active_draft(ctx, &val) {
                    return;
                }
                prompt_or_replace_active_tab(
                    ctx,
                    AfterDirtyPrompt::OpenPath {
                        path,
                        line: target_line,
                        find_query,
                    },
                );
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
                    if !apply_optional_active_draft(ctx, &val) {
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
                if !apply_optional_active_draft(ctx, &val) {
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
                    let _ = hydrate_active_tab_if_needed(ctx.shared);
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
                if is_closing_active && !apply_optional_active_draft(ctx, &val) {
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
                    let dialog_id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::unsaved_changes(dialog_id, &title, true),
                        PendingDialog::UnsavedChanges {
                            tab_id: id,
                            after: AfterDirtyPrompt::CloseTab(id),
                        },
                    );
                    return;
                }
                execute_after_dirty_prompt(ctx, AfterDirtyPrompt::CloseTab(id));
            }
        }
        "new_tab" => {
            if !apply_optional_active_draft(ctx, &val) {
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
            if !apply_optional_active_draft(ctx, &val) {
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
            if !apply_optional_active_draft(ctx, &val) {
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
            let Some(dirty_changed) = apply_optional_active_draft_with_dirty(ctx, &val) else {
                return;
            };
            {
                let mut st = write_state(ctx.shared);
                let tab = st.active_tab_mut();
                tab.view_mode = mode;
                if mode != ViewMode::Read {
                    tab.ensure_saved_baseline();
                } else if !tab.dirty {
                    tab.saved_markdown_lf = None;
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
            if !apply_optional_active_draft(ctx, &val) {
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
            let (tab_id, epoch, dirty_changed, enable_wikilinks) = {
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
                    st.config.enable_wikilinks,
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
                enable_wikilinks,
            });
        }
        "get_raw_markdown" => {
            let seq = val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            let payload_json = {
                let mut st = write_state(ctx.shared);
                let active_id = st.active_tab_id;
                let req_tab_id = val
                    .get("tab_id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(active_id);
                if req_tab_id != active_id {
                    None
                } else {
                    let tab = st.active_tab_mut();
                    let baseline = tab.ensure_saved_baseline().to_string();
                    Some(template::safe_json_for_script_tag(&serde_json::json!({
                        "tab_id": active_id,
                        "seq": seq,
                        "raw_markdown": tab.raw_markdown,
                        "saved_baseline_lf": baseline,
                        "dirty": tab.dirty,
                    })))
                }
            };
            if let Some(json) = payload_json {
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkRawMarkdown && window.__caelmarkRawMarkdown({json});"
                ));
            }
        }
        "toggle_task_item" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let Some(line) = val.get("line").and_then(|v| v.as_u64()).map(|n| n as usize) else {
                return;
            };
            let result = {
                let mut st = write_state(ctx.shared);
                let active_id = st.active_tab_id;
                let enable_wikilinks = st.config.enable_wikilinks;
                let (current_raw, in_editor) = {
                    let tab = st.active_tab();
                    (tab.raw_markdown.clone(), tab.view_mode != ViewMode::Read)
                };
                if let Some(updated_md) = markdown::toggle_task_checkbox_line(&current_raw, line) {
                    let _ = st.apply_tab_draft(active_id, &updated_md);
                    let doc = markdown::render_markdown_with_options(
                        &updated_md,
                        RenderOptions {
                            sourcepos: in_editor,
                            enable_wikilinks,
                        },
                    );
                    let (dirty, saved_baseline_lf) = {
                        let tab = st.active_tab_mut();
                        let baseline = tab.ensure_saved_baseline().to_string();
                        (tab.dirty, baseline)
                    };
                    let json = template::safe_json_for_script_tag(&serde_json::json!({
                        "raw_markdown": updated_md,
                        "saved_baseline_lf": saved_baseline_lf,
                        "dirty": dirty,
                        "html_body": doc.html_body,
                        "toc": doc.toc,
                        "frontmatter": doc.frontmatter,
                        "has_math": doc.has_math,
                        "has_mermaid": doc.has_mermaid,
                        "remote_image_count": doc.remote_image_count,
                        "word_count": doc.word_count,
                        "reading_minutes": doc.reading_minutes,
                        "file_bytes": updated_md.len(),
                        "render_time_us": doc.render_time_us,
                    }));
                    st.active_tab_mut().rendered = Some(doc);
                    Some(json)
                } else {
                    None
                }
            };
            if let Some(json) = result {
                push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkTaskToggled && window.__caelmarkTaskToggled({json});"
                ));
            }
        }
        "save_pasted_image" => {
            let mime = val.get("mime").and_then(|v| v.as_str()).unwrap_or("");
            let Some(b64) = val.get("base64").and_then(|v| v.as_str()) else {
                return;
            };
            if b64.is_empty() || b64.len() > 21 * 1024 * 1024 {
                let _ = ctx.webview.evaluate_script(
                    "window.__caelmarkToast && window.__caelmarkToast(\"Image exceeds maximum paste size (15 MB).\");",
                );
                return;
            }
            let (doc_path_opt, assets_folder) = {
                let st = read_state(ctx.shared);
                (
                    st.active_tab().current_file.clone(),
                    st.config.image_assets_folder.clone(),
                )
            };
            let Some(doc_path) = doc_path_opt else {
                let _ = ctx.webview.evaluate_script(
                    "window.__caelmarkToast && window.__caelmarkToast(\"Save this document first before pasting images.\");",
                );
                return;
            };
            let Ok(bytes) = BASE64_STANDARD.decode(b64) else {
                let _ = ctx.webview.evaluate_script(
                    "window.__caelmarkToast && window.__caelmarkToast(\"Invalid clipboard image data.\");",
                );
                return;
            };
            match storage::save_pasted_image(&doc_path, &assets_folder, mime, &bytes) {
                Ok(rel_path) => {
                    let json = template::safe_json_for_script_tag(&rel_path);
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkInsertImage && window.__caelmarkInsertImage({json});"
                    ));
                }
                Err(e) => {
                    let msg =
                        template::safe_json_for_script_tag(&format!("Image paste failed: {e}"));
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkToast && window.__caelmarkToast({msg});"
                    ));
                }
            }
        }
        "compute_diff" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let mode = val
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("unsaved")
                .to_string();
            let job = {
                let mut st = write_state(ctx.shared);
                let doc_version = st.doc_version;
                let tab = st.active_tab_mut();
                DiffJob {
                    doc_version,
                    mode,
                    title: tab.display_title(),
                    current_draft: tab.raw_markdown.clone(),
                    saved_baseline: tab.ensure_saved_baseline().to_string(),
                    file_path: tab.current_file.clone(),
                }
            };
            ctx.bg_workers.submit_diff(job);
        }
        "allow_remote_images_tab" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let scroll = val
                .get("from_scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, 5_000_000) as i32);
            let ver = {
                let mut st = write_state(ctx.shared);
                let tab = st.active_tab_mut();
                tab.allow_remote_images_once = true;
                if let Some(y) = scroll {
                    tab.scroll_y = y;
                }
                st.doc_version += 1;
                st.bump_preview_epoch();
                st.doc_version
            };
            let _ = ctx.webview.load_url(&format!(
                "{}/doc?v={ver}&preserve=1",
                protocol::MDAPP_ORIGIN
            ));
        }
        "search_workspace" => {
            let seq = val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            let query = val
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let case_sensitive = val
                .get("case_sensitive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let scan_params = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                tab.doc_dir.clone().map(|d| (d, tab.git_root.clone()))
            };
            if let Some((doc_dir, git_root)) = scan_params {
                ctx.bg_workers.submit_search(SearchJob {
                    seq,
                    doc_dir,
                    git_root,
                    query,
                    case_sensitive,
                });
            }
        }
        "find_backlinks" => {
            let params = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                match (&tab.current_file, &tab.doc_dir) {
                    (Some(cur), Some(dir)) => Some(BacklinksJob {
                        doc_version: st.doc_version,
                        current_file: cur.clone(),
                        doc_dir: dir.clone(),
                        git_root: tab.git_root.clone(),
                    }),
                    _ => None,
                }
            };
            if let Some(job) = params {
                ctx.bg_workers.submit_backlinks(job);
            }
        }
        "get_metrics" => {
            ctx.bg_workers.submit_metrics();
        }
        "clear_reading_history" => {
            let disable_persistence = val
                .get("disable_persistence")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Ok(updated) = config::update_at(ctx.config_path, |cfg| {
                cfg.clear_reading_history();
                if disable_persistence {
                    cfg.restore_session = false;
                    cfg.remember_scroll_position = false;
                }
            }) {
                let (restore_on, scroll_on) = {
                    let mut st = write_state(ctx.shared);
                    st.config = updated;
                    st.clear_all_tab_histories();
                    (
                        st.config.restore_session,
                        st.config.remember_scroll_position,
                    )
                };
                let msg = if disable_persistence {
                    "Cleared all reading history and disabled session/scroll persistence."
                } else {
                    "Cleared recent files, saved scroll positions, and navigation history."
                };
                let msg_json = template::safe_json_for_script_tag(&msg);
                let _ = ctx.webview.evaluate_script(&format!(
                    "try {{ sessionStorage.removeItem('caelmark_reload_state'); }} catch (_) {{}} window.__caelmarkHistoryCleared && window.__caelmarkHistoryCleared({{ restore_session: {restore_on}, remember_scroll_position: {scroll_on}, message: {msg_json} }});"
                ));
            }
        }
        "save_file" | "save_file_as" => {
            let tab_id = read_state(ctx.shared).active_tab_id;
            let draft_override = val.get("draft_markdown").and_then(|v| v.as_str());
            let draft_seq = val.get("draft_seq").and_then(|v| v.as_u64());
            let outcome = begin_save_tab_to_disk(
                ctx.shared,
                ctx.config_path,
                ctx.watcher,
                ctx.window,
                ctx.webview,
                tab_id,
                action == "save_file_as",
                draft_override,
                draft_seq,
                None,
                ctx.next_dialog_id,
            );
            finish_save_outcome(ctx, outcome, None);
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
                            show_app_notice(
                                ctx.webview,
                                "error",
                                "Conflict Check Failed",
                                format!("Could not verify the current file on disk: {e}"),
                                Some(path.display().to_string()),
                            );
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
                        if !apply_optional_active_draft(ctx, &val) {
                            return;
                        }
                        let from_scroll = val
                            .get("from_scroll_y")
                            .and_then(|v| v.as_i64())
                            .map(|n| n.clamp(0, i32::MAX as i64) as i32);
                        prompt_or_replace_active_tab(
                            ctx,
                            AfterDirtyPrompt::NavigateMarkdown {
                                path,
                                fragment,
                                from_scroll,
                            },
                        );
                    }
                    other => {
                        dispatch_non_markdown_link(
                            ctx,
                            other,
                            open_safe,
                            &allowed_exts,
                            confirm_ext,
                        );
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
                            if !apply_optional_active_draft(ctx, &val) {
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
                                if !apply_optional_active_draft(ctx, &val) {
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
                        dispatch_non_markdown_link(
                            ctx,
                            other,
                            open_safe,
                            &allowed_exts,
                            confirm_ext,
                        );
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
                                show_unc_blocked_dialog(ctx.webview, &blocked);
                                return;
                            }
                        };
                        if !clean.is_file() {
                            show_app_notice(
                                ctx.webview,
                                "error",
                                "Unable to Open File",
                                "File not found.",
                                Some(clean.display().to_string()),
                            );
                        } else if let Ok(exe) = std::env::current_exe() {
                            let mut cmd = std::process::Command::new(exe);
                            cmd.arg("--new-window");
                            if let Some(f) = fragment.filter(|f| !f.is_empty()) {
                                cmd.arg(format!("--fragment={f}"));
                            }
                            let _ = cmd.arg("--").arg(clean).spawn();
                        }
                    }
                    LinkAction::Anchor(fragment) => {
                        if let (Some(cur), Ok(exe)) = (cur_file, std::env::current_exe()) {
                            let mut cmd = std::process::Command::new(exe);
                            cmd.arg("--new-window");
                            if !fragment.is_empty() {
                                cmd.arg(format!("--fragment={fragment}"));
                            }
                            let _ = cmd.arg("--").arg(util::strip_verbatim(&cur)).spawn();
                        }
                    }
                    other => {
                        dispatch_non_markdown_link(
                            ctx,
                            other,
                            open_safe,
                            &allowed_exts,
                            confirm_ext,
                        );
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
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let from_scroll = val
                .get("scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, i32::MAX as i64) as i32);
            let back = action == "history_back";
            match history_step_needs_dirty_confirm(ctx.shared, back) {
                None => {}
                Some(true) => {
                    prompt_or_replace_active_tab(
                        ctx,
                        AfterDirtyPrompt::StepHistory {
                            from_scroll_y: from_scroll,
                            back,
                        },
                    );
                }
                Some(false) => {
                    commit_history_step(
                        ctx.shared,
                        ctx.config_path,
                        ctx.watcher,
                        ctx.window,
                        ctx.webview,
                        from_scroll,
                        back,
                    );
                }
            }
        }
        "reveal_current_file" => {
            let cur = read_state(ctx.shared).active_tab().current_file.clone();
            if let Some(p) = cur {
                let _ = windows_assoc::reveal_in_explorer(&p);
            }
        }
        "manual_reload" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let (cur, dirty, title) = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (tab.current_file.clone(), tab.dirty, tab.display_title())
            };
            if let Some(p) = cur {
                if dirty {
                    let id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::confirm_discard_reload(id, &title),
                        PendingDialog::ConfirmDiscardReload { path: p },
                    );
                    return;
                }
                reload_current_file(ctx.shared, ctx.window, ctx.webview, &p, true);
            }
        }
        "export_html" | "export_portable_html" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let inline_images = action == "export_portable_html";
            let export_meta = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                let has_doc = tab.current_file.is_some() || tab.is_untitled;
                if !has_doc {
                    None
                } else {
                    let title = tab.display_title();
                    let default_name = tab
                        .current_file
                        .as_ref()
                        .and_then(|p| p.file_stem())
                        .and_then(|s| s.to_str())
                        .map(|s| format!("{s}.html"))
                        .unwrap_or_else(|| "document.html".to_string());
                    let needs_rerender = tab.dirty || tab.view_mode != ViewMode::Read;
                    Some((
                        default_name,
                        title,
                        effective_theme_str(st.config.theme, st.system_dark),
                        st.config.color_theme.clone(),
                        if needs_rerender {
                            Some(tab.raw_markdown.clone())
                        } else {
                            None
                        },
                        if needs_rerender {
                            None
                        } else {
                            tab.rendered.clone()
                        },
                        st.config.enable_wikilinks,
                        st.config.print.include_frontmatter,
                        st.config.block_remote_images,
                        tab.doc_dir.clone(),
                        tab.git_root.clone(),
                    ))
                }
            };
            if let Some((
                default_name,
                title,
                eff_theme,
                color_theme,
                raw_markdown,
                cached_doc,
                enable_wikilinks,
                include_frontmatter,
                block_remote_images,
                doc_dir,
                git_root,
            )) = export_meta
            {
                if let Some(save_path) = rfd::FileDialog::new()
                    .add_filter("HTML Document", &["html", "htm"])
                    .set_file_name(&default_name)
                    .save_file()
                {
                    ctx.bg_workers.submit_html_export(HtmlExportJob {
                        save_path,
                        inline_images,
                        title,
                        eff_theme,
                        color_theme,
                        raw_markdown,
                        cached_doc,
                        enable_wikilinks,
                        include_frontmatter,
                        block_remote_images,
                        doc_dir,
                        git_root,
                    });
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
                    if let Err(e) =
                        storage::atomic_write_file(&save_path, None, &bytes, 25 * 1024 * 1024)
                    {
                        show_app_notice(
                            ctx.webview,
                            "error",
                            "Export Failed",
                            e.to_string(),
                            Some(save_path.display().to_string()),
                        );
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
                            if let Err(e) = storage::atomic_write_file(
                                &save_path,
                                None,
                                &media.bytes,
                                protocol::MAX_MDFILE_BYTES,
                            ) {
                                show_app_notice(
                                    ctx.webview,
                                    "error",
                                    "Save Image Failed",
                                    e.to_string(),
                                    Some(save_path.display().to_string()),
                                );
                            }
                        }
                    }
                }
            }
        }
        "open_themes_folder" => {
            themes::invalidate_themes_cache();
            let dir = themes::user_themes_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = windows_assoc::open_folder(&dir);
        }
        "check_updates" => {
            ctx.bg_workers.submit_update_check();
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
            if !apply_optional_active_draft(ctx, &val) {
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
                        updated_win_title,
                    ) = {
                        let mut st = write_state(ctx.shared);
                        let csp_changed =
                            st.config.block_remote_images != updated.block_remote_images;
                        let title_path_changed = st.config.title_bar_path != updated.title_bar_path;
                        let turned_strict_offline =
                            !st.config.block_remote_images && updated.block_remote_images;
                        let turned_ephemeral =
                            !st.config.ephemeral_webview && updated.ephemeral_webview;
                        let wikilinks_changed =
                            st.config.enable_wikilinks != updated.enable_wikilinks;
                        let link_changed = st.config.open_safe_local_files
                            != updated.open_safe_local_files
                            || st.config.allowed_file_extensions != updated.allowed_file_extensions;
                        let session_turned_on =
                            !st.config.restore_session && updated.restore_session;
                        st.config = updated;
                        if turned_strict_offline {
                            for t in &mut st.tabs {
                                t.allow_remote_images_once = false;
                            }
                        }
                        if turned_ephemeral {
                            clear_webview_profile_best_effort();
                        }
                        let has_doc =
                            st.active_tab().current_file.is_some() || st.active_tab().is_untitled;
                        if wikilinks_changed && has_doc {
                            let enable_wl = st.config.enable_wikilinks;
                            let tab = st.active_tab_mut();
                            let in_ed = tab.view_mode != ViewMode::Read;
                            tab.rendered = Some(markdown::render_markdown_with_options(
                                &tab.raw_markdown,
                                RenderOptions {
                                    sourcepos: in_ed,
                                    enable_wikilinks: enable_wl,
                                },
                            ));
                        }
                        let reload_ver = if (csp_changed || wikilinks_changed) && has_doc {
                            st.doc_version += 1;
                            st.bump_preview_epoch();
                            Some(st.doc_version)
                        } else {
                            None
                        };
                        let new_title = title_path_changed.then(|| {
                            format_window_title(st.active_tab(), st.config.title_bar_path)
                        });
                        (
                            st.config.clone(),
                            st.system_dark,
                            st.config.theme,
                            st.config.always_on_top,
                            st.config.open_in_tabs,
                            reload_ver,
                            link_changed,
                            session_turned_on,
                            new_title,
                        )
                    };
                    if let Some(new_title) = updated_win_title {
                        ctx.window.set_title(&new_title);
                    }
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
            if let Some(notice) = ctx.startup_notice.take() {
                show_app_dialog(ctx.webview, &notice);
            }
        }
        "close_window" => {
            *ctx.pending_close_token = None;
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let scroll_y = val
                .get("scroll_y")
                .and_then(|v| v.as_i64())
                .map(|n| n.clamp(0, 5_000_000) as i32);
            let dirty_tabs = read_state(ctx.shared).dirty_tab_ids();
            execute_after_dirty_prompt(
                ctx,
                AfterDirtyPrompt::CloseWindow {
                    remaining: dirty_tabs,
                    scroll_y,
                },
            );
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
                tab.doc_dir.clone().map(|doc_dir| WorkspaceScanJob {
                    doc_version: st.doc_version,
                    doc_dir,
                    git_root: tab.git_root.clone(),
                })
            };
            if let Some(job) = scan_params {
                ctx.bg_workers.submit_workspace_scan(job);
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
