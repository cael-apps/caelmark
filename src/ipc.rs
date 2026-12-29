#[cfg(target_os = "windows")]
use crate::app_state::to_wry_theme;
use crate::app_state::{
    apply_window_appearance, begin_save_tab_to_disk, commit_history_step,
    continue_save_tab_to_disk, effective_theme_str, format_window_title,
    history_step_needs_dirty_confirm, hydrate_active_tab_if_needed, load_document_into_state,
    open_path_in_background_tab, open_path_in_new_or_existing_tab, open_path_in_new_tab,
    push_tabs_and_title, read_state, reload_current_file, resolve_open_document_path,
    save_exit_state, save_scroll_for_active_tab, save_session_state, save_session_state_with,
    show_app_dialog, show_app_notice, show_toast, spawn_workspace_folder_scan,
    sync_window_for_active_tab, validate_external_open_path, write_state, AfterDirtyPrompt,
    AppDialogSpec, AuditJob, BackgroundWorkers, BacklinksJob, CompletionTargetsJob, DiffJob,
    ExportedFileKind, FileHeadingsJob, HistoryStatePayload, HtmlExportJob, HtmlPasteJob,
    LinkPreviewPayload, LoadDocOptions, PendingDialog, PendingDialogEntry, PendingExternalAction,
    PreviewJob, PreviewWorker, SaveTabOutcome, SearchJob, SharedDocState, UserEvent,
    WorkspaceScanJob,
};
use caelmark::config::{self, ViewMode};
use caelmark::i18n;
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
use std::collections::VecDeque;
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
    pub pending_external_actions: &'a mut VecDeque<(u64, PendingExternalAction)>,
    pub pending_dialog: &'a mut Option<PendingDialogEntry>,
    pub next_dialog_id: &'a mut u64,
    pub startup_notice: &'a mut Option<AppDialogSpec>,
    pub pending_startup_diff: &'a mut Option<(PathBuf, PathBuf)>,
    pub control_flow: &'a mut ControlFlow,
}

fn alloc_dialog_id(ctx: &mut IpcContext<'_>) -> u64 {
    let id = *ctx.next_dialog_id;
    *ctx.next_dialog_id += 1;
    id
}

fn present_pending_dialog(ctx: &mut IpcContext<'_>, spec: AppDialogSpec, pending: PendingDialog) {
    let (nav_version, tab_id) = {
        let st = read_state(ctx.shared);
        (st.nav_version, st.active_tab_id)
    };
    *ctx.pending_dialog = Some(PendingDialogEntry {
        id: spec.id,
        nav_version,
        tab_id,
        kind: pending,
    });
    show_app_dialog(ctx.webview, &spec);
}

fn emit_i18n_updated(webview: &wry::WebView, payload: &cael_core::i18n::I18nBootPayload) {
    let json = template::safe_json_for_script_tag(payload);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkI18nUpdated && window.__caelmarkI18nUpdated({json});"
    ));
}

fn prompt_or_replace_active_tab(ctx: &mut IpcContext<'_>, after: AfterDirtyPrompt) {
    let dirty_info = {
        let st = read_state(ctx.shared);
        let tab = st.active_tab();
        tab.dirty
            .then(|| (tab.id, tab.display_title(), st.localizer.clone()))
    };
    if let Some((tab_id, title, loc)) = dirty_info {
        let id = alloc_dialog_id(ctx);
        present_pending_dialog(
            ctx,
            AppDialogSpec::unsaved_changes_i18n(&loc, id, &title, false),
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
            ctx.bg_workers.cancel_workspace_queries();
            let (version, frag, scroll) = {
                let mut st = write_state(ctx.shared);
                st.close_tab(id);
                let version = st.bump_nav();
                let tab = st.active_tab_mut();
                (version, tab.pending_fragment.take(), tab.scroll_y)
            };
            if !hydrate_active_tab_if_needed(ctx.shared) {
                let failed_path = read_state(ctx.shared).active_tab().current_file.clone();
                *ctx.startup_notice = Some(AppDialogSpec::notice(
                    "error",
                    "Unable to Open File",
                    "This file could not be read or exceeds the 25 MB limit.",
                    failed_path.map(|p| p.display().to_string()),
                ));
            }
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
                    let loc = read_state(ctx.shared).localizer.clone();
                    let id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::unsaved_changes_i18n(&loc, id, &display, true),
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
            ctx.window.set_visible(false);
            save_exit_state(
                ctx.config_path,
                ctx.shared,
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
                ctx.bg_workers.cancel_workspace_queries();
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
            ctx.bg_workers.cancel_workspace_queries();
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
            ctx.bg_workers.cancel_workspace_queries();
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
                ctx.bg_workers.cancel_workspace_queries();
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
                let loc = read_state(ctx.shared).localizer.clone();
                let id = alloc_dialog_id(ctx);
                present_pending_dialog(
                    ctx,
                    AppDialogSpec::confirm_external_link_i18n(&loc, id, &url),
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
            let (cur_nav, cur_tab) = {
                let st = read_state(ctx.shared);
                (st.nav_version, st.active_tab_id)
            };
            let entry = match ctx.pending_dialog.as_ref() {
                Some(e) if e.id == id => ctx.pending_dialog.take(),
                _ => None,
            };
            let Some(entry) = entry else {
                return;
            };
            let allow_cross_tab = matches!(
                entry.kind,
                PendingDialog::UnsavedChanges {
                    after: AfterDirtyPrompt::CloseWindow { .. } | AfterDirtyPrompt::CloseTab(_),
                    ..
                }
            );
            if entry.nav_version != cur_nav || (!allow_cross_tab && entry.tab_id != cur_tab) {
                return;
            }
            match entry.kind {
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
                PendingDialog::ConfirmDiscardReload { tab_id, path } => {
                    if choice == "discard" {
                        let still_matches = {
                            let st = read_state(ctx.shared);
                            st.active_tab_id == tab_id
                                && st
                                    .active_tab()
                                    .current_file
                                    .as_ref()
                                    .is_some_and(|cur| util::paths_equal(cur, &path))
                        };
                        if still_matches {
                            reload_current_file(ctx.shared, ctx.window, ctx.webview, &path, true);
                        }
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
                let raw_path = PathBuf::from(p);
                let Some(path) = validate_external_open_path(&raw_path) else {
                    return;
                };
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
                let raw_path = PathBuf::from(p);
                let Some(path) = validate_external_open_path(&raw_path) else {
                    return;
                };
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
                        let version = st.bump_nav();
                        st.bump_preview_epoch();
                        let tab = st.active_tab_mut();
                        let frag = tab.pending_fragment.take();
                        let scroll = tab.scroll_y;
                        Some((version, frag, scroll, departing))
                    } else {
                        None
                    }
                };
                if let Some((version, frag, scroll, departing)) = nav_opt {
                    *ctx.pending_dialog = None;
                    ctx.bg_workers.cancel_workspace_queries();
                    if !hydrate_active_tab_if_needed(ctx.shared) {
                        let failed_path = read_state(ctx.shared).active_tab().current_file.clone();
                        *ctx.startup_notice = Some(AppDialogSpec::notice(
                            "error",
                            "Unable to Open File",
                            "This file could not be read or exceeds the 25 MB limit.",
                            failed_path.map(|p| p.display().to_string()),
                        ));
                    }
                    save_session_state_with(
                        ctx.config_path,
                        ctx.shared,
                        None,
                        departing.as_ref().map(|(p, y)| (p.as_path(), *y)),
                    );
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
                    let loc = read_state(ctx.shared).localizer.clone();
                    let dialog_id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::unsaved_changes_i18n(&loc, dialog_id, &title, true),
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
                let version = st.bump_nav();
                st.bump_preview_epoch();
                version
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
                let version = st.bump_nav();
                st.bump_preview_epoch();
                version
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
                .pending_external_actions
                .iter()
                .position(|(t, _)| *t == token)
                .and_then(|idx| ctx.pending_external_actions.remove(idx))
                .map(|(_, act)| act);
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
            // Clone inputs under a brief lock, then serialize multi-MB JSON outside the lock.
            let snapshot = {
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
                    // Avoid allocating/serializing a duplicate baseline copy when the tab is clean;
                    // JS derives `savedBaselineLf` lazily from `raw_markdown` only when editing.
                    let baseline = if tab.dirty {
                        Some(tab.ensure_saved_baseline().to_string())
                    } else {
                        None
                    };
                    Some((active_id, tab.raw_markdown.clone(), baseline, tab.dirty))
                }
            };
            if let Some((active_id, raw_markdown, baseline, dirty)) = snapshot {
                let json = template::safe_json_for_script_tag(&serde_json::json!({
                    "tab_id": active_id,
                    "seq": seq,
                    "raw_markdown": raw_markdown,
                    "saved_baseline_lf": baseline,
                    "dirty": dirty,
                }));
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
            // Snapshot under a brief read lock, then run both Comrak passes + Syntect + Ammonia
            // + JSON serialization completely outside the lock.
            let snap = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (
                    st.active_tab_id,
                    st.doc_version,
                    st.config.enable_wikilinks,
                    tab.raw_markdown.clone(),
                    tab.view_mode != ViewMode::Read,
                )
            };
            let (active_id, expected_ver, enable_wikilinks, current_raw, in_editor) = snap;
            let Some(updated_md) = markdown::toggle_task_checkbox_line(&current_raw, line) else {
                return;
            };
            let doc = markdown::render_markdown_with_options(
                &updated_md,
                RenderOptions {
                    sourcepos: in_editor,
                    enable_wikilinks,
                },
            );
            let commit = {
                let mut st = write_state(ctx.shared);
                if st.active_tab_id != active_id || st.doc_version != expected_ver {
                    None
                } else {
                    let _ = st.apply_tab_draft(active_id, &updated_md);
                    // Invalidate any in-flight PreviewWorker job from before this checkbox toggle
                    // so it cannot revert the newly toggled checkbox in `tab.rendered` or the DOM.
                    st.bump_preview_epoch();
                    let (dirty, saved_baseline_lf) = {
                        let tab = st.active_tab_mut();
                        let baseline = tab.ensure_saved_baseline().to_string();
                        (tab.dirty, baseline)
                    };
                    Some((dirty, saved_baseline_lf))
                }
            };
            if let Some((dirty, saved_baseline_lf)) = commit {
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
                {
                    let mut st = write_state(ctx.shared);
                    if st.active_tab_id == active_id && st.doc_version == expected_ver {
                        st.active_tab_mut().rendered = Some(doc);
                    }
                }
                push_tabs_and_title(ctx.shared, ctx.window, ctx.webview);
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkTaskToggled && window.__caelmarkTaskToggled({json});"
                ));
            }
        }
        "save_pasted_image" => {
            let mime = val
                .get("mime")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let Some(b64) = val.get("base64").and_then(|v| v.as_str()) else {
                return;
            };
            if b64.is_empty() || b64.len() > 21 * 1024 * 1024 {
                let msg = read_state(ctx.shared)
                    .localizer
                    .t("caelmark.toast.paste_too_large")
                    .to_string();
                show_toast(ctx.webview, &msg);
                return;
            }
            let (tab_id, doc_version, doc_path_opt, assets_folder) = {
                let st = read_state(ctx.shared);
                (
                    st.active_tab_id,
                    st.doc_version,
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
            ctx.bg_workers.submit_save_pasted_image(
                tab_id,
                doc_version,
                doc_path,
                assets_folder,
                mime,
                b64.to_string(),
            );
        }
        "compute_diff" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let request_id = val.get("request_id").and_then(|v| v.as_u64()).unwrap_or(0);
            let mode = val
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("unsaved")
                .to_string();
            let baseline_kind = val
                .get("baseline_kind")
                .and_then(|v| v.as_str())
                .unwrap_or(if mode == "conflict" {
                    "conflict"
                } else {
                    "unsaved"
                })
                .to_string();
            let baseline_kind = match baseline_kind.as_str() {
                "unsaved" | "conflict" | "git_head" | "tab" | "file" => baseline_kind,
                _ => "unsaved".to_string(),
            };
            let view_kind = match val.get("view_kind").and_then(|v| v.as_str()) {
                Some("prose") => "prose".to_string(),
                _ => "raw".to_string(),
            };
            let swap = val.get("swap").and_then(|v| v.as_bool()).unwrap_or(false);
            let compare_tab_id = val.get("compare_tab_id").and_then(|v| v.as_u64());
            let raw_compare_file = val
                .get("compare_file_path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            let compare_file_path = raw_compare_file.as_deref().and_then(|p| {
                if protocol::is_unc_path_str(&p.to_string_lossy())
                    || util::symlink_targets_unc(p)
                    || !protocol::is_markdown_path(p)
                {
                    None
                } else {
                    Some(p.to_path_buf())
                }
            });
            let compare_file_invalid = raw_compare_file.is_some() && compare_file_path.is_none();
            if compare_file_invalid && baseline_kind == "file" {
                let err_payload = template::safe_json_for_script_tag(&serde_json::json!({
                    "request_id": request_id,
                    "tab_id": read_state(ctx.shared).active_tab_id,
                    "mode": mode,
                    "baseline_kind": "file",
                    "view_kind": view_kind,
                    "swap": swap,
                    "title": read_state(ctx.shared).active_tab().display_title(),
                    "left_label": "Blocked file",
                    "right_label": read_state(ctx.shared).active_tab().display_title(),
                    "disk_missing": false,
                    "in_git_repo": read_state(ctx.shared).active_tab().git_root.is_some(),
                    "error": "Blocked comparison file (must be a safe local Markdown file).",
                }));
                let _ = ctx.webview.evaluate_script(&format!(
                    "window.__caelmarkDiffResult && window.__caelmarkDiffResult({err_payload});"
                ));
                return;
            }

            let (job, tab_hydrate_path) = {
                let mut st = write_state(ctx.shared);
                let doc_version = st.doc_version;
                let tab_id = st.active_tab_id;
                let enable_wikilinks = st.config.enable_wikilinks;
                let mut compare_tab_title = None;
                let mut compare_tab_text = None;
                let mut tab_hydrate_path = None;
                if baseline_kind == "tab" {
                    if let Some(target_id) = compare_tab_id {
                        if let Some(other) = st.tabs.iter().find(|t| t.id == target_id) {
                            compare_tab_title = Some(other.display_title());
                            if other.rendered.is_some() || other.is_untitled || other.dirty {
                                compare_tab_text = Some(other.raw_markdown.clone());
                            } else {
                                tab_hydrate_path = other.current_file.clone();
                            }
                        }
                    }
                }
                let tab = st.active_tab_mut();
                let in_git_repo = tab.git_root.is_some();
                let final_baseline = if compare_file_invalid && baseline_kind == "file" {
                    "file".to_string()
                } else {
                    baseline_kind
                };
                (
                    DiffJob {
                        request_id,
                        tab_id,
                        doc_version,
                        mode,
                        baseline_kind: final_baseline,
                        view_kind,
                        swap,
                        title: tab.display_title(),
                        current_draft: tab.raw_markdown.clone(),
                        saved_baseline: tab.ensure_saved_baseline().to_string(),
                        file_path: tab.current_file.clone(),
                        in_git_repo,
                        compare_tab_title,
                        compare_tab_text,
                        compare_file_path,
                        enable_wikilinks,
                    },
                    tab_hydrate_path,
                )
            };
            let mut job = job;
            if job.baseline_kind == "tab" && job.compare_tab_text.is_none() {
                if let Some(path) = tab_hydrate_path {
                    job.compare_file_path = Some(path);
                }
            }
            ctx.bg_workers.submit_diff(job);
        }
        "convert_html_paste" => {
            let seq = val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            let Some(html) = val.get("html").and_then(|v| v.as_str()) else {
                return;
            };
            let (tab_id, doc_version) = {
                let st = read_state(ctx.shared);
                (st.active_tab_id, st.doc_version)
            };
            if html.len() > caelmark::html_to_md::MAX_PASTE_HTML_BYTES {
                let _ = ctx.proxy.send_event(UserEvent::HtmlPasteConverted {
                    seq,
                    tab_id,
                    doc_version,
                    result: Err("Clipboard HTML exceeds maximum size (2 MB).".to_string()),
                });
                return;
            }
            ctx.bg_workers.submit_html_paste(HtmlPasteJob {
                seq,
                tab_id,
                doc_version,
                html: html.to_string(),
            });
        }
        "pick_diff_file" => {
            let picked = rfd::FileDialog::new()
                .add_filter("Markdown Files", &["md", "markdown", "mdown", "mkd"])
                .pick_file();
            if let Some(p) = picked {
                if let Some(clean) = validate_external_open_path(&p) {
                    let name = clean
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(util::strip_bidi_controls)
                        .unwrap_or_else(|| "file.md".to_string());
                    let payload = template::safe_json_for_script_tag(&serde_json::json!({
                        "path": util::strip_verbatim_str(&clean),
                        "name": name,
                    }));
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkDiffFilePicked && window.__caelmarkDiffFilePicked({payload});"
                    ));
                } else {
                    show_app_notice(
                        ctx.webview,
                        "warning",
                        "File Blocked",
                        "The selected file is blocked (UNC, device path, or symbolic link).",
                        Some(p.display().to_string()),
                    );
                }
            }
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
                let ver = st.bump_nav();
                st.bump_preview_epoch();
                ver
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
        "run_link_audit" => {
            if !apply_optional_active_draft(ctx, &val) {
                return;
            }
            let request_id = val.get("request_id").and_then(|v| v.as_u64()).unwrap_or(0);
            let scope = match val.get("scope").and_then(|v| v.as_str()) {
                Some("workspace") => "workspace".to_string(),
                _ => "current_file".to_string(),
            };
            let job = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                AuditJob {
                    request_id,
                    doc_version: st.doc_version,
                    scope,
                    file_path: tab.current_file.clone(),
                    doc_dir: tab.doc_dir.clone(),
                    git_root: tab.git_root.clone(),
                    active_markdown: tab.raw_markdown.clone(),
                    enable_wikilinks: st.config.enable_wikilinks,
                }
            };
            ctx.bg_workers.submit_audit(job);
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
                        let Some(clean) = resolve_open_document_path(ctx.webview, &path, true)
                        else {
                            return;
                        };
                        if let Ok(exe) = std::env::current_exe() {
                            let mut cmd = std::process::Command::new(exe);
                            util::scrub_child_env(&mut cmd);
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
                            util::scrub_child_env(&mut cmd);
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
            let (tab_id, cur, dirty, title) = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (
                    tab.id,
                    tab.current_file.clone(),
                    tab.dirty,
                    tab.display_title(),
                )
            };
            if let Some(p) = cur {
                if dirty {
                    let loc = read_state(ctx.shared).localizer.clone();
                    let id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::confirm_discard_reload_i18n(&loc, id, &title),
                        PendingDialog::ConfirmDiscardReload { tab_id, path: p },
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
                        st.config.accent_light.clone(),
                        st.config.accent_dark.clone(),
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
                accent_light,
                accent_dark,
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
                        accent_light,
                        accent_dark,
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
                    .filter(|s| {
                        !s.is_empty()
                            && s.len() <= 10 * 1024 * 1024
                            && (s.contains("<svg") || s.contains("<SVG"))
                    })
                    .map(|s| {
                        (
                            "SVG Image",
                            "svg",
                            sanitize_export_filename(default_raw, "diagram.svg"),
                            ExportedFileKind::Svg(s.to_string()),
                        )
                    }),
                "png" => val
                    .get("base64")
                    .and_then(|v| v.as_str())
                    .filter(|s| {
                        !s.is_empty() && s.len() <= 28 * 1024 * 1024 && s.starts_with("iVBORw0KGgo")
                    })
                    .map(|s| {
                        (
                            "PNG Image",
                            "png",
                            sanitize_export_filename(default_raw, "diagram.png"),
                            ExportedFileKind::PngBase64(s.to_string()),
                        )
                    }),
                _ => None,
            };
            if let Some((filter_label, ext, file_name, export_kind)) = parsed {
                if let Some(save_path) = rfd::FileDialog::new()
                    .add_filter(filter_label, &[ext])
                    .set_file_name(&file_name)
                    .save_file()
                {
                    ctx.bg_workers
                        .submit_save_exported_file(export_kind, save_path);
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
                    if protocol::resolve_mdfile_meta(uri_path, &doc_dir, git_root.as_deref())
                        .is_ok()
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
                            ctx.bg_workers.submit_save_mdfile_image(
                                uri_path.to_string(),
                                doc_dir,
                                git_root,
                                save_path,
                            );
                        }
                    }
                }
            }
        }
        "open_themes_folder" => {
            themes::invalidate_themes_cache();
            let dir = themes::user_themes_dir();
            let open_res = util::ensure_safe_dir(&dir)
                .and_then(|()| windows_assoc::open_folder(&dir).map_err(|e| e.to_string()));
            if let Err(err) = open_res {
                let loc = read_state(ctx.shared).localizer.clone();
                show_app_dialog(
                    ctx.webview,
                    &AppDialogSpec::notice_i18n(
                        &loc,
                        "warning",
                        loc.t("common.dialog.notice_title"),
                        loc.t("caelmark.dialog.open_themes_failed"),
                        Some(err),
                    ),
                );
            }
        }
        "reload_themes" => {
            themes::invalidate_themes_cache();
            let catalog = themes::load_themes();
            let (cfg_snapshot, sys_dark, loc) = {
                let st = read_state(ctx.shared);
                (st.config.clone(), st.system_dark, st.localizer.clone())
            };
            let bg = apply_window_appearance(ctx.hwnd, &cfg_snapshot, sys_dark);
            let _ = ctx.webview.set_background_color((bg.0, bg.1, bg.2, 255));
            let json = template::safe_json_for_script_tag(&catalog);
            let _ = ctx.webview.evaluate_script(&format!(
                "window.__caelmarkThemesReloaded && window.__caelmarkThemesReloaded({json});"
            ));
            show_toast(ctx.webview, loc.t("common.prefs.theme.reloaded"));
        }
        "export_theme" => {
            let (theme_id, loc) = {
                let st = read_state(ctx.shared);
                let id = val
                    .get("theme_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| st.config.color_theme.clone());
                (id, st.localizer.clone())
            };
            let (default_name, css) = themes::build_export_theme_css(&theme_id);
            let dir = themes::user_themes_dir();
            let mut dialog = rfd::FileDialog::new()
                .set_title(cael_core::i18n::strip_unsafe_bidi_controls(
                    loc.t("common.prefs.theme.export_current"),
                ))
                .add_filter("CSS", &["css"])
                .set_file_name(&default_name);
            if util::ensure_safe_dir(&dir).is_ok() {
                dialog = dialog.set_directory(&dir);
            }
            if let Some(target) = dialog.save_file() {
                match themes::write_exported_theme_atomic(&target, &css) {
                    Ok(()) => {
                        let raw_str = target.to_string_lossy();
                        let leaf = raw_str.rsplit(['/', '\\']).next().unwrap_or("");
                        let cleaned: String = cael_core::i18n::strip_unsafe_bidi_controls(leaf)
                            .chars()
                            .filter(|c| !c.is_control())
                            .collect();
                        let trimmed = cleaned.trim();
                        let saved_name = if trimmed.is_empty() || trimmed == "." || trimmed == ".."
                        {
                            cael_core::i18n::strip_unsafe_bidi_controls(&default_name)
                        } else {
                            trimmed.to_string()
                        };
                        let msg = loc.t_fmt(
                            "common.prefs.theme.exported",
                            &[("file", saved_name.as_str())],
                        );
                        show_toast(ctx.webview, &msg);
                        let msg_json = template::safe_json_for_script_tag(&msg);
                        let _ = ctx.webview.evaluate_script(&format!(
                            "window.__caelmarkThemeStatus && window.__caelmarkThemeStatus({msg_json});"
                        ));
                    }
                    Err(err) => {
                        show_app_dialog(
                            ctx.webview,
                            &AppDialogSpec::notice_i18n(
                                &loc,
                                "warning",
                                loc.t("common.dialog.notice_title"),
                                loc.t("common.prefs.theme.export_current"),
                                Some(err),
                            ),
                        );
                    }
                }
            }
        }
        "set_language" => {
            if let Some(raw_lang) = val.get("language").and_then(|v| v.as_str()) {
                let next_lang = cael_core::i18n::sanitize_config_language(raw_lang);
                let persist_lang = next_lang.clone();
                config::schedule_update_at(ctx.config_path, move |cfg| {
                    cfg.language = persist_lang;
                });
                let (new_localizer, i18n_payload) = i18n::load_runtime_i18n(&next_lang);
                let lang_label = i18n_payload
                    .available_locales
                    .iter()
                    .find(|s| s.code == i18n_payload.active_locale)
                    .map(|s| s.native_name.clone())
                    .unwrap_or_else(|| i18n_payload.active_locale.clone());
                {
                    let mut st = write_state(ctx.shared);
                    st.config.language = next_lang;
                    st.localizer = new_localizer.clone();
                    st.i18n_generation = st.i18n_generation.wrapping_add(1);
                }
                emit_i18n_updated(ctx.webview, &i18n_payload);
                show_toast(
                    ctx.webview,
                    &new_localizer.t_fmt(
                        "common.prefs.language.changed",
                        &[("language", lang_label.as_str())],
                    ),
                );
            }
        }
        "reload_locales" => {
            let cfg_lang = read_state(ctx.shared).config.language.clone();
            let (new_localizer, i18n_payload) = i18n::load_runtime_i18n(&cfg_lang);
            {
                let mut st = write_state(ctx.shared);
                st.localizer = new_localizer.clone();
                st.i18n_generation = st.i18n_generation.wrapping_add(1);
            }
            emit_i18n_updated(ctx.webview, &i18n_payload);
            show_toast(
                ctx.webview,
                new_localizer.t("common.prefs.language.reloaded"),
            );
        }
        "open_locales_folder" => {
            let dir = i18n::CAELMARK_META.locales_dir();
            let open_res = util::ensure_safe_dir(&dir)
                .and_then(|()| windows_assoc::open_folder(&dir).map_err(|e| e.to_string()));
            if let Err(err) = open_res {
                let loc = read_state(ctx.shared).localizer.clone();
                show_app_dialog(
                    ctx.webview,
                    &AppDialogSpec::notice_i18n(
                        &loc,
                        "warning",
                        loc.t("common.dialog.notice_title"),
                        loc.t("caelmark.dialog.open_locales_failed"),
                        Some(err),
                    ),
                );
            }
        }
        "export_locale_template" => {
            let mode = val
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let (cfg_lang, loc) = {
                let st = read_state(ctx.shared);
                (st.config.language.clone(), st.localizer.clone())
            };
            match i18n::build_export_locale_json(mode, &cfg_lang) {
                Ok((default_name, json)) => {
                    let title_key = if mode == "english" {
                        "common.prefs.language.export_template"
                    } else {
                        "common.prefs.language.export_current"
                    };
                    let dir = i18n::CAELMARK_META.locales_dir();
                    let mut dialog = rfd::FileDialog::new()
                        .set_title(cael_core::i18n::strip_unsafe_bidi_controls(
                            loc.t(title_key),
                        ))
                        .add_filter("JSON", &["json"])
                        .set_file_name(&default_name);
                    if util::ensure_safe_dir(&dir).is_ok() {
                        dialog = dialog.set_directory(&dir);
                    }
                    if let Some(target) = dialog.save_file() {
                        match cael_core::i18n::write_exported_locale_atomic(&target, &json) {
                            Ok(()) => {
                                let saved_name = target
                                    .file_name()
                                    .map(|n| {
                                        cael_core::i18n::strip_unsafe_bidi_controls(
                                            &n.to_string_lossy(),
                                        )
                                    })
                                    .unwrap_or_else(|| {
                                        cael_core::i18n::strip_unsafe_bidi_controls(&default_name)
                                    });
                                show_toast(
                                    ctx.webview,
                                    &format!("{}: {saved_name}", loc.t("caelmark.status.saved")),
                                );
                            }
                            Err(err) => {
                                show_app_dialog(
                                    ctx.webview,
                                    &AppDialogSpec::notice_i18n(
                                        &loc,
                                        "warning",
                                        loc.t("common.dialog.notice_title"),
                                        loc.t("caelmark.dialog.export_locale_failed"),
                                        Some(err.to_string()),
                                    ),
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    show_app_dialog(
                        ctx.webview,
                        &AppDialogSpec::notice_i18n(
                            &loc,
                            "warning",
                            loc.t("common.dialog.notice_title"),
                            loc.t("caelmark.dialog.export_locale_failed"),
                            Some(err),
                        ),
                    );
                }
            }
        }
        "check_updates" => {
            ctx.bg_workers.submit_update_check();
        }
        "open_external" => {
            if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                let trimmed = url.trim();
                let lower = trimmed.to_ascii_lowercase();
                let safe_scheme = lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("mailto:");
                if safe_scheme
                    && !trimmed.chars().any(|c| c.is_control())
                    && !util::contains_bidi_control(trimmed)
                {
                    let loc = read_state(ctx.shared).localizer.clone();
                    let id = alloc_dialog_id(ctx);
                    present_pending_dialog(
                        ctx,
                        AppDialogSpec::confirm_external_link_i18n(&loc, id, trimmed),
                        PendingDialog::ConfirmExternalLink {
                            url: trimmed.to_string(),
                        },
                    );
                }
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
                let patch_owned = patch.clone();
                let (
                    cfg_snapshot,
                    sys_dark,
                    theme_mode,
                    pinned,
                    tabs_on,
                    appearance_changed,
                    accent_changed,
                    csp_changed,
                    wikilinks_rerender,
                    link_policy_changed,
                    snapshot_session_now,
                    updated_win_title,
                    ephemeral_turned_on,
                ) = {
                    let mut st = write_state(ctx.shared);
                    let mut updated = st.config.clone();
                    updated.apply_json_patch(&patch_owned);
                    let appearance_changed = st.config.theme != updated.theme
                        || st.config.color_theme != updated.color_theme
                        || st.config.mica_backdrop != updated.mica_backdrop
                        || st.config.match_titlebar_color != updated.match_titlebar_color;
                    let accent_changed = st.config.accent_light != updated.accent_light
                        || st.config.accent_dark != updated.accent_dark;
                    let csp_changed = st.config.block_remote_images != updated.block_remote_images;
                    let title_path_changed = st.config.title_bar_path != updated.title_bar_path;
                    let turned_strict_offline =
                        !st.config.block_remote_images && updated.block_remote_images;
                    let turned_ephemeral =
                        !st.config.ephemeral_webview && updated.ephemeral_webview;
                    let wikilinks_changed = st.config.enable_wikilinks != updated.enable_wikilinks;
                    let eviction_changed =
                        st.config.inactive_tab_eviction != updated.inactive_tab_eviction;
                    let link_changed = st.config.open_safe_local_files
                        != updated.open_safe_local_files
                        || st.config.allowed_file_extensions != updated.allowed_file_extensions;
                    let session_turned_on = !st.config.restore_session && updated.restore_session;
                    st.config = updated;
                    if turned_strict_offline {
                        for t in &mut st.tabs {
                            t.allow_remote_images_once = false;
                        }
                    }
                    if eviction_changed {
                        st.evict_inactive_tab_renders();
                    }
                    let has_doc =
                        st.active_tab().current_file.is_some() || st.active_tab().is_untitled;
                    let wikilinks_rerender = if wikilinks_changed && has_doc {
                        let tab = st.active_tab();
                        Some((
                            st.active_tab_id,
                            st.doc_version,
                            tab.raw_markdown.clone(),
                            tab.view_mode != ViewMode::Read,
                            st.config.enable_wikilinks,
                        ))
                    } else {
                        None
                    };
                    let new_title = title_path_changed
                        .then(|| format_window_title(st.active_tab(), st.config.title_bar_path));
                    (
                        st.config.clone(),
                        st.system_dark,
                        st.config.theme,
                        st.config.always_on_top,
                        st.config.open_in_tabs,
                        appearance_changed,
                        accent_changed,
                        csp_changed && has_doc,
                        wikilinks_rerender,
                        link_changed,
                        session_turned_on,
                        new_title,
                        turned_ephemeral,
                    )
                };

                // Persist config patch asynchronously off the main UI thread (coalesced ~300 ms).
                config::schedule_update_at(ctx.config_path, move |cfg| {
                    cfg.apply_json_patch(&patch_owned);
                });

                // Render wikilinks toggle outside `write_state` lock, then commit briefly.
                let mut reload_ver = None;
                if let Some((tab_id, expected_ver, raw_md, in_ed, enable_wl)) = wikilinks_rerender {
                    let new_doc = markdown::render_markdown_with_options(
                        &raw_md,
                        RenderOptions {
                            sourcepos: in_ed,
                            enable_wikilinks: enable_wl,
                        },
                    );
                    let mut st = write_state(ctx.shared);
                    if st.active_tab_id == tab_id && st.doc_version == expected_ver {
                        st.active_tab_mut().rendered = Some(new_doc);
                        let ver = st.bump_nav();
                        st.bump_preview_epoch();
                        reload_ver = Some(ver);
                    }
                } else if csp_changed {
                    let mut st = write_state(ctx.shared);
                    let ver = st.bump_nav();
                    st.bump_preview_epoch();
                    reload_ver = Some(ver);
                }

                if ephemeral_turned_on {
                    show_app_notice(
                        ctx.webview,
                        "info",
                        "Ephemeral WebView Enabled",
                        "CaelMark will launch an isolated in-memory/temporary WebView profile the next time you restart.",
                        None,
                    );
                }
                if let Some(new_title) = updated_win_title {
                    ctx.window.set_title(&new_title);
                }
                if snapshot_session_now {
                    save_session_state(ctx.config_path, ctx.shared);
                }
                if appearance_changed {
                    let bg = apply_window_appearance(ctx.hwnd, &cfg_snapshot, sys_dark);
                    let _ = ctx.webview.set_background_color((bg.0, bg.1, bg.2, 255));
                    #[cfg(target_os = "windows")]
                    let _ = ctx.webview.set_theme(to_wry_theme(theme_mode));
                    #[cfg(not(target_os = "windows"))]
                    let _ = theme_mode;
                }
                if accent_changed {
                    let accent_css = cael_core::themes::render_accent_override_css(
                        &cfg_snapshot.accent_light,
                        &cfg_snapshot.accent_dark,
                    );
                    let accent_json = template::safe_json_for_script_tag(&accent_css);
                    let _ = ctx.webview.evaluate_script(&format!(
                        "window.__caelmarkAccentCssUpdated && window.__caelmarkAccentCssUpdated({accent_json});"
                    ));
                }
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
                if let Some(ver) = reload_ver {
                    let _ = ctx.webview.load_url(&format!(
                        "{}/doc?v={ver}&preserve=1",
                        protocol::MDAPP_ORIGIN
                    ));
                }
            }
        }
        "app_ready" => {
            *ctx.pending_dialog = None;
            if !*ctx.window_shown {
                *ctx.window_shown = true;
                ctx.window.set_visible(true);
                ctx.window.set_focus();
            }
            if let Some(notice) = ctx.startup_notice.take() {
                show_app_dialog(ctx.webview, &notice);
            } else if let Some((left_path, right_path)) = ctx.pending_startup_diff.take() {
                let (tab_id, doc_version, right_title, right_md, in_git_repo, enable_wikilinks) = {
                    let st = read_state(ctx.shared);
                    let tab = st.active_tab();
                    (
                        st.active_tab_id,
                        st.doc_version,
                        tab.display_title(),
                        tab.raw_markdown.clone(),
                        tab.git_root.is_some(),
                        st.config.enable_wikilinks,
                    )
                };
                ctx.bg_workers.submit_diff(DiffJob {
                    request_id: 1,
                    tab_id,
                    doc_version,
                    mode: "compare".to_string(),
                    baseline_kind: "file".to_string(),
                    view_kind: "raw".to_string(),
                    swap: false,
                    title: right_title,
                    current_draft: right_md,
                    saved_baseline: String::new(),
                    file_path: Some(right_path),
                    in_git_repo,
                    compare_tab_title: None,
                    compare_tab_text: None,
                    compare_file_path: Some(left_path),
                    enable_wikilinks,
                });
            }
        }
        "close_window" => {
            if let Some(tok) = val.get("token").and_then(|v| v.as_u64()) {
                if *ctx.pending_close_token != Some(tok) {
                    return;
                }
            }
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
            ctx.bg_workers.submit_list_fonts();
        }
        "reload_fonts" => {
            let store = Arc::clone(&read_state(ctx.shared).user_fonts);
            let payload = store.reload(
                &i18n::CAELMARK_META.fonts_dir(),
                &cael_core::app_meta::AppMeta::shared_fonts_dir(),
            );
            let json = template::safe_json_for_script_tag(&payload);
            let _ = ctx.webview.evaluate_script(&format!(
                "window.__caelmarkUserFonts && window.__caelmarkUserFonts({json});"
            ));
            let loc = read_state(ctx.shared).localizer.clone();
            show_toast(ctx.webview, loc.t("common.prefs.font.reloaded"));
        }
        "open_fonts_folder" => {
            let dir = i18n::CAELMARK_META.fonts_dir();
            let open_res = cael_core::util::ensure_safe_dir(&dir)
                .and_then(|()| windows_assoc::open_folder(&dir).map_err(|e| e.to_string()));
            if let Err(err) = open_res {
                let loc = read_state(ctx.shared).localizer.clone();
                show_app_dialog(
                    ctx.webview,
                    &AppDialogSpec::notice_i18n(
                        &loc,
                        "warning",
                        loc.t("common.dialog.notice_title"),
                        err,
                        None,
                    ),
                );
            }
        }
        "list_completion_targets" => {
            let job_opt = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                tab.doc_dir.clone().map(|doc_dir| CompletionTargetsJob {
                    doc_version: st.doc_version,
                    doc_dir,
                    git_root: tab.git_root.clone(),
                })
            };
            if let Some(job) = job_opt {
                ctx.bg_workers.submit_completion_targets(job);
            }
        }
        "get_file_headings" => {
            let seq = val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            let Some(target_path) = val
                .get("target_path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            else {
                return;
            };
            let (doc_version, doc_dir, git_root, allowed_exts) = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (
                    st.doc_version,
                    tab.doc_dir.clone(),
                    tab.git_root.clone(),
                    st.config.allowed_file_extensions.clone(),
                )
            };
            let href = if protocol::is_markdown_path(Path::new(target_path)) {
                target_path.to_string()
            } else {
                format!("{target_path}.md")
            };
            let resolved = match protocol::classify_link_with_policy(
                &href,
                doc_dir.as_deref(),
                git_root.as_deref(),
                false,
                &allowed_exts,
            ) {
                LinkAction::MarkdownFile { path, .. } => Some(path),
                _ => None,
            };
            if let Some(resolved_path) = resolved {
                ctx.bg_workers.submit_file_headings(FileHeadingsJob {
                    seq,
                    doc_version,
                    target_path: target_path.to_string(),
                    resolved_path,
                });
            }
        }
        "get_slide_notes" => {
            let (doc_version, notes) = {
                let st = read_state(ctx.shared);
                let tab = st.active_tab();
                (
                    st.doc_version,
                    markdown::extract_slide_notes(&tab.raw_markdown),
                )
            };
            let json = template::safe_json_for_script_tag(&serde_json::json!({
                "doc_version": doc_version,
                "notes": notes,
            }));
            let _ = ctx.webview.evaluate_script(&format!(
                "window.__caelmarkSlideNotes && window.__caelmarkSlideNotes({json});"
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
