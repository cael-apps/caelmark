#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app_state;
mod ipc;
mod server;

#[cfg(target_os = "windows")]
use app_state::to_wry_theme;
use app_state::{
    apply_window_appearance, confirm_all_dirty_tabs_for_close, read_state, reload_current_file,
    save_session_state, save_window_geometry, show_unc_blocked_dialog, write_state,
    PendingExternalAction, PreviewPatchPayload, PreviewWorker, SharedDocState, TabState, UserEvent,
};
use caelmark::config::{self, ViewMode};
use caelmark::markdown;
use caelmark::protocol::{self, HistoryEntry};
use caelmark::single_instance;
use caelmark::storage;
use caelmark::template;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace;
use ipc::{execute_external_action, handle_ipc_message, start_pipe_listener, IpcContext};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon, WindowBuilder};
#[cfg(target_os = "windows")]
use wry::WebViewBuilderExtWindows;
use wry::{DragDropEvent, WebContext, WebViewBuilder};

fn create_app_icon() -> Option<Icon> {
    const ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");
    Icon::from_rgba(ICON_64_RGBA.to_vec(), 64, 64).ok()
}

fn handle_cli_flags() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for arg in &args {
        if arg == "--register" {
            return Some(match windows_assoc::register() {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Registration failed: {e}");
                    1
                }
            });
        }
        if arg == "--unregister" {
            return Some(match windows_assoc::unregister() {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Unregistration failed: {e}");
                    1
                }
            });
        }
    }
    None
}

fn has_new_window_flag() -> bool {
    std::env::args().skip(1).any(|a| a == "--new-window")
}

fn initial_file_arg() -> Option<PathBuf> {
    let mut skip_next = false;
    for a in std::env::args_os().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        let s = a.to_string_lossy();
        if s == "--fragment" {
            skip_next = true;
            continue;
        }
        if !s.starts_with("--") {
            return Some(PathBuf::from(a));
        }
    }
    None
}

fn initial_fragment_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--fragment" {
            return args.next().filter(|s| !s.is_empty());
        }
    }
    None
}

fn main() {
    if let Some(code) = handle_cli_flags() {
        std::process::exit(code);
    }

    let force_new_window = has_new_window_flag();
    let raw_arg_file = initial_file_arg();
    let initial_fragment = initial_fragment_arg();
    let config_path = config::default_config_path();
    let mut initial_cfg = config::load_from(&config_path);

    let pipe_name = single_instance::default_pipe_name();
    if initial_cfg.open_in_tabs && !force_new_window {
        let forward_path = match raw_arg_file.as_deref() {
            Some(p) => util::canonical_local_path(p).ok(),
            None => None,
        };
        if (raw_arg_file.is_none() || forward_path.is_some())
            && single_instance::try_forward_to_existing(&pipe_name, forward_path.as_deref())
        {
            return;
        }
    }

    if initial_cfg.prune_missing_recent_files() {
        if let Ok(updated) = config::update_at(&config_path, |cfg| {
            cfg.prune_missing_recent_files();
        }) {
            initial_cfg = updated;
        }
    }
    let system_dark = windows_assoc::is_system_dark_mode();
    let is_associated = windows_assoc::is_registered();

    let mut initial_tabs: Vec<TabState> = Vec::new();
    let mut initial_active_tab_id: u64 = 1;
    let mut next_tab_id: u64 = 2;
    let mut initial_title = "CaelMark".to_string();

    if let Some(arg_path) = raw_arg_file {
        let mut initial_tab = TabState::empty(1);
        match util::canonical_local_path(&arg_path) {
            Err(blocked) => show_unc_blocked_dialog(&blocked),
            Ok(clean) if clean.is_dir() => {
                if clean.parent().is_none() {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title("CaelMark — Unable to Open Folder")
                        .set_description(format!(
                            "Cannot open filesystem root:\n\n{}",
                            clean.display()
                        ))
                        .show();
                } else {
                    let tree = workspace::scan_workspace(&clean, None);
                    match workspace::find_default_markdown_file(&tree) {
                        Some(entry_file) => {
                            let clean_entry =
                                util::canonical_local_path(&entry_file).unwrap_or(entry_file);
                            match storage::read_markdown_file_detailed(
                                &clean_entry,
                                markdown::MAX_MARKDOWN_FILE_BYTES,
                            ) {
                                Ok(loaded) => {
                                    let rendered = markdown::render_markdown_with_sourcepos(
                                        &loaded.text,
                                        initial_cfg.view_mode != ViewMode::Read,
                                    );
                                    let doc_dir = clean_entry.parent().map(Path::to_path_buf);
                                    let git_root =
                                        protocol::find_git_root(&clean_entry).or(Some(clean));
                                    initial_tab.apply_loaded_file(
                                        clean_entry.clone(),
                                        doc_dir,
                                        git_root,
                                        loaded,
                                        rendered,
                                        initial_cfg.view_mode,
                                    );
                                    initial_tab.history.push(HistoryEntry::new(
                                        clean_entry.clone(),
                                        initial_fragment.clone(),
                                    ));
                                    if let Ok(updated) = config::update_at(&config_path, |cfg| {
                                        cfg.toc_open = true;
                                        cfg.sidebar_tab = config::SidebarTab::Files;
                                        cfg.push_recent_file(&clean_entry);
                                    }) {
                                        initial_cfg = updated;
                                    }
                                    if initial_fragment.is_none() {
                                        initial_tab.scroll_y = initial_cfg
                                            .get_scroll_position(&clean_entry)
                                            .unwrap_or(0);
                                    }
                                    if let Some(name) =
                                        clean_entry.file_name().and_then(|s| s.to_str())
                                    {
                                        initial_title = format!("CaelMark - {name}");
                                    }
                                }
                                Err(e) => {
                                    rfd::MessageDialog::new()
                                        .set_level(rfd::MessageLevel::Error)
                                        .set_title("CaelMark — Unable to Open File")
                                        .set_description(format!(
                                            "{}\n\n{e}",
                                            clean_entry.display()
                                        ))
                                        .show();
                                }
                            }
                        }
                        None => {
                            rfd::MessageDialog::new()
                                .set_level(rfd::MessageLevel::Info)
                                .set_title("CaelMark — No Markdown Files")
                                .set_description(format!(
                                    "No Markdown files were found in:\n\n{}",
                                    clean.display()
                                ))
                                .show();
                        }
                    }
                }
            }
            Ok(clean) => match storage::read_markdown_file_detailed(
                &clean,
                markdown::MAX_MARKDOWN_FILE_BYTES,
            ) {
                Ok(loaded) => {
                    let rendered = markdown::render_markdown_with_sourcepos(
                        &loaded.text,
                        initial_cfg.view_mode != ViewMode::Read,
                    );
                    let doc_dir = clean.parent().map(Path::to_path_buf);
                    let git_root = protocol::find_git_root(&clean);
                    initial_tab.apply_loaded_file(
                        clean.clone(),
                        doc_dir,
                        git_root,
                        loaded,
                        rendered,
                        initial_cfg.view_mode,
                    );
                    initial_tab
                        .history
                        .push(HistoryEntry::new(clean.clone(), initial_fragment.clone()));
                    if let Ok(updated) = config::update_at(&config_path, |cfg| {
                        cfg.push_recent_file(&clean);
                    }) {
                        initial_cfg = updated;
                    }
                    if initial_fragment.is_none() {
                        initial_tab.scroll_y = initial_cfg.get_scroll_position(&clean).unwrap_or(0);
                    }
                    if let Some(name) = clean.file_name().and_then(|s| s.to_str()) {
                        initial_title = format!("CaelMark - {name}");
                    }
                }
                Err(e) => {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("CaelMark — Unable to Open File")
                        .set_description(format!("{}\n\n{e}", clean.display()))
                        .show();
                }
            },
        }
        initial_tabs.push(initial_tab);
    } else if !force_new_window
        && initial_cfg.restore_session
        && !initial_cfg.session_tabs.is_empty()
    {
        let mut id_counter = 1u64;
        let saved_active = initial_cfg.session_active_index;
        let mut restored_active_id: Option<u64> = None;
        for (src_idx, raw_path) in initial_cfg.session_tabs.iter().enumerate() {
            let p = Path::new(raw_path);
            let Ok(clean) = util::canonical_local_path(p) else {
                continue;
            };
            if !protocol::is_markdown_path(&clean) || !clean.is_file() {
                continue;
            }
            let Ok(loaded) =
                storage::read_markdown_file_detailed(&clean, markdown::MAX_MARKDOWN_FILE_BYTES)
            else {
                continue;
            };
            let rendered = markdown::render_markdown_with_sourcepos(
                &loaded.text,
                initial_cfg.view_mode != ViewMode::Read,
            );
            let mut tab = TabState::empty(id_counter);
            let doc_dir = clean.parent().map(Path::to_path_buf);
            let git_root = protocol::find_git_root(&clean);
            tab.apply_loaded_file(
                clean.clone(),
                doc_dir,
                git_root,
                loaded,
                rendered,
                initial_cfg.view_mode,
            );
            tab.scroll_y = initial_cfg.get_scroll_position(&clean).unwrap_or(0);
            tab.history.push(HistoryEntry::new(clean, None));
            if src_idx == saved_active || (restored_active_id.is_none() && src_idx > saved_active) {
                restored_active_id = Some(id_counter);
            }
            initial_tabs.push(tab);
            id_counter += 1;
        }
        if initial_tabs.is_empty() {
            initial_tabs.push(TabState::empty(1));
            initial_active_tab_id = 1;
            next_tab_id = 2;
        } else {
            initial_active_tab_id =
                restored_active_id.unwrap_or_else(|| initial_tabs.last().unwrap().id);
            next_tab_id = id_counter;
            if let Some(active) = initial_tabs.iter().find(|t| t.id == initial_active_tab_id) {
                if let Some(ref p) = active.current_file {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        initial_title = format!("CaelMark - {name}");
                    }
                }
            }
        }
    } else {
        initial_tabs.push(TabState::empty(1));
    }

    let start_always_on_top = initial_cfg.always_on_top;
    let start_open_in_tabs = initial_cfg.open_in_tabs;
    #[cfg(target_os = "windows")]
    let initial_wry_theme = to_wry_theme(initial_cfg.theme);
    let init_w = initial_cfg.window_width.unwrap_or(1080) as f64;
    let init_h = initial_cfg.window_height.unwrap_or(780) as f64;
    let init_pos = match (initial_cfg.window_x, initial_cfg.window_y) {
        (Some(x), Some(y)) if x > -30000 && y > -30000 => Some(PhysicalPosition::new(x, y)),
        _ => None,
    };
    let init_max = initial_cfg.window_maximized;
    let initial_watch_file = initial_tabs
        .iter()
        .find(|t| t.id == initial_active_tab_id)
        .and_then(|t| t.current_file.clone());

    let preview_epoch = Arc::new(AtomicU64::new(0));
    let latest_preview_seq = Arc::new(AtomicU64::new(0));
    let shared = Arc::new(RwLock::new(SharedDocState {
        config: initial_cfg,
        system_dark,
        is_associated,
        tabs: initial_tabs,
        active_tab_id: initial_active_tab_id,
        next_tab_id,
        next_untitled_num: 1,
        doc_version: 1,
        preview_epoch: Arc::clone(&preview_epoch),
        latest_preview_seq: Arc::clone(&latest_preview_seq),
    }));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let preview_worker = PreviewWorker::start(proxy.clone(), preview_epoch, latest_preview_seq);

    let mut pipe_listener_started = false;
    if start_open_in_tabs && !force_new_window {
        start_pipe_listener(&pipe_name, proxy.clone());
        pipe_listener_started = true;
    }

    let mut win_builder = WindowBuilder::new()
        .with_visible(false)
        .with_title(&initial_title)
        .with_inner_size(LogicalSize::new(init_w, init_h))
        .with_maximized(init_max);
    if let Some(pos) = init_pos {
        let on_screen = event_loop.available_monitors().any(|m| {
            let mp = m.position();
            let ms = m.size();
            pos.x >= mp.x - 16
                && pos.x < mp.x + ms.width as i32 - 80
                && pos.y >= mp.y - 16
                && pos.y < mp.y + ms.height as i32 - 60
        });
        if on_screen {
            win_builder = win_builder.with_position(pos);
        }
    }
    if let Some(icon) = create_app_icon() {
        win_builder = win_builder.with_window_icon(Some(icon));
    }
    let window = win_builder.build(&event_loop).expect("create window");
    #[cfg(target_os = "windows")]
    let hwnd = window.hwnd();
    #[cfg(not(target_os = "windows"))]
    let hwnd: isize = 0;
    let init_bg = apply_window_appearance(hwnd, &read_state(&shared).config, system_dark);
    if start_always_on_top {
        window.set_always_on_top(true);
    }

    let watch_proxy = event_loop.create_proxy();
    let mut watcher = FileWatcher::new(move |path| {
        let _ = watch_proxy.send_event(UserEvent::FileChanged(path));
    })
    .ok();
    if let (Some(w), Some(f)) = (watcher.as_mut(), initial_watch_file.as_ref()) {
        let _ = w.watch(f);
    }

    let state_for_mdapp = Arc::clone(&shared);
    let state_for_mdfile = Arc::clone(&shared);
    let ipc_proxy = proxy.clone();
    let drop_proxy = proxy.clone();
    let show_proxy = proxy.clone();

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(350));
        let _ = show_proxy.send_event(UserEvent::ShowWindow);
    });

    let mdapp = protocol::MDAPP_ORIGIN;
    let (has_init_file, init_scroll) = {
        let st = read_state(&shared);
        let tab = st.active_tab();
        (tab.current_file.is_some(), tab.scroll_y)
    };
    let initial_url = match initial_fragment.as_deref() {
        Some(f) if has_init_file && !f.is_empty() => format!("{mdapp}/doc#{f}"),
        _ if has_init_file && init_scroll > 0 => format!("{mdapp}/doc?scroll={init_scroll}"),
        _ => format!("{mdapp}/doc"),
    };
    let allowed_origin_prefix = format!("{mdapp}/");

    let webview_dir_name = if cfg!(target_os = "windows") {
        "WebView2"
    } else {
        "WebKit"
    };
    let base_local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let webview_data_dir = if cfg!(target_os = "windows") {
        base_local
            .join("Cael")
            .join("CaelMark")
            .join(webview_dir_name)
    } else {
        base_local
            .join("cael")
            .join("caelmark")
            .join(webview_dir_name)
    };
    let _ = std::fs::create_dir_all(&webview_data_dir);
    let mut web_context = WebContext::new(Some(webview_data_dir));

    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_background_color((init_bg.0, init_bg.1, init_bg.2, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_custom_protocol("mdapp".to_string(), move |_id, req| {
            server::handle_mdapp_request(&state_for_mdapp, &req)
        })
        .with_custom_protocol("mdfile".to_string(), move |_id, req| {
            server::handle_mdfile_request(&state_for_mdfile, &req)
        })
        .with_navigation_handler(move |uri| uri.starts_with(&allowed_origin_prefix))
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::IpcMessage(req.into_body()));
        })
        .with_drag_drop_handler(move |event| {
            match event {
                DragDropEvent::Enter { paths, .. } => {
                    let has_valid = paths.iter().any(|p| {
                        protocol::is_markdown_path(p)
                            || (p.is_dir() && !protocol::is_unc_path_str(&p.to_string_lossy()))
                    });
                    if has_valid {
                        let _ = drop_proxy.send_event(UserEvent::DragHover(true));
                    }
                }
                DragDropEvent::Leave => {
                    let _ = drop_proxy.send_event(UserEvent::DragHover(false));
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = drop_proxy.send_event(UserEvent::DragHover(false));
                    let md_paths: Vec<PathBuf> = paths
                        .iter()
                        .filter(|p| protocol::is_markdown_path(p))
                        .cloned()
                        .collect();
                    if !md_paths.is_empty() {
                        let _ = drop_proxy.send_event(UserEvent::FilesDropped(md_paths));
                    } else if let Some(dir) = paths
                        .into_iter()
                        .find(|p| p.is_dir() && !protocol::is_unc_path_str(&p.to_string_lossy()))
                    {
                        let _ = drop_proxy.send_event(UserEvent::FolderDropped(dir));
                    }
                }
                _ => {}
            }
            false
        })
        .with_url(&initial_url);

    #[cfg(target_os = "windows")]
    let webview = builder
        .with_theme(initial_wry_theme)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .build(&window)
        .expect("create WebView2");

    #[cfg(not(target_os = "windows"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("get GTK vbox");
        builder.build_gtk(vbox).expect("create WebKitGTK webview")
    };

    let mut window_shown = false;
    let mut last_logical_size: Option<(u32, u32)> = None;
    let mut last_phys_pos: Option<(i32, i32)> = None;
    let mut next_flush_token: u64 = 1;
    let mut pending_close_token: Option<u64> = None;
    let mut pending_external_action: Option<(u64, PendingExternalAction)> = None;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(phys_size),
                ..
            } => {
                if !window.is_maximized()
                    && !window.is_minimized()
                    && phys_size.width >= 480
                    && phys_size.height >= 360
                {
                    let logical = phys_size.to_logical::<u32>(window.scale_factor());
                    last_logical_size = Some((logical.width, logical.height));
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(pos),
                ..
            } => {
                if !window.is_maximized()
                    && !window.is_minimized()
                    && pos.x > -30000
                    && pos.y > -30000
                {
                    last_phys_pos = Some((pos.x, pos.y));
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let needs_flush = {
                    let st = read_state(&shared);
                    st.active_tab().view_mode != ViewMode::Read || st.tabs.iter().any(|t| t.dirty)
                };
                if needs_flush {
                    let token = next_flush_token;
                    next_flush_token += 1;
                    pending_close_token = Some(token);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkRequestClose && window.__caelmarkRequestClose({token});"
                    ));
                    let tx = proxy.clone();
                    let _ = std::thread::Builder::new()
                        .name("caelmark-close-fallback".to_string())
                        .spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(600));
                            let _ = tx.send_event(UserEvent::CloseFallback(token));
                        });
                } else {
                    window.set_visible(false);
                    save_session_state(&config_path, &shared);
                    save_window_geometry(&config_path, &window, last_logical_size, last_phys_pos);
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::CloseFallback(token)) => {
                if pending_close_token == Some(token) {
                    pending_close_token = None;
                    if confirm_all_dirty_tabs_for_close(
                        &shared,
                        &config_path,
                        &mut watcher,
                        &window,
                        &webview,
                    ) {
                        window.set_visible(false);
                        save_session_state(&config_path, &shared);
                        save_window_geometry(
                            &config_path,
                            &window,
                            last_logical_size,
                            last_phys_pos,
                        );
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::ThemeChanged(_),
                ..
            } => {
                let sys_dark = windows_assoc::is_system_dark_mode();
                let cfg_snapshot = {
                    let mut st = write_state(&shared);
                    st.system_dark = sys_dark;
                    st.config.clone()
                };
                let bg = apply_window_appearance(hwnd, &cfg_snapshot, sys_dark);
                let _ = webview.set_background_color((bg.0, bg.1, bg.2, 255));
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkSystemTheme && window.__caelmarkSystemTheme({sys_dark});"
                ));
            }
            Event::UserEvent(UserEvent::DragHover(active)) => {
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkDragState && window.__caelmarkDragState({active});"
                ));
            }
            Event::UserEvent(UserEvent::FilesDropped(paths)) => {
                let act = PendingExternalAction::FilesDropped(paths);
                let needs_flush = {
                    let st = read_state(&shared);
                    st.active_tab().view_mode != ViewMode::Read || st.active_tab().dirty
                };
                if needs_flush {
                    let token = next_flush_token;
                    next_flush_token += 1;
                    pending_external_action = Some((token, act));
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkFlushForAction && window.__caelmarkFlushForAction({token});"
                    ));
                    let tx = proxy.clone();
                    let _ = std::thread::Builder::new()
                        .name("caelmark-action-flush".to_string())
                        .spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(600));
                            let _ = tx.send_event(UserEvent::ActionFlushFallback(token));
                        });
                } else {
                    let mut ctx = IpcContext {
                        shared: &shared,
                        config_path: &config_path,
                        watcher: &mut watcher,
                        window: &window,
                        webview: &webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        pending_close_token: &mut pending_close_token,
                        pending_external_action: &mut pending_external_action,
                        control_flow,
                    };
                    execute_external_action(act, &mut ctx);
                }
            }
            Event::UserEvent(UserEvent::FolderDropped(dir_path)) => {
                let act = PendingExternalAction::FolderDropped(dir_path);
                let needs_flush = {
                    let st = read_state(&shared);
                    st.active_tab().view_mode != ViewMode::Read || st.active_tab().dirty
                };
                if needs_flush {
                    let token = next_flush_token;
                    next_flush_token += 1;
                    pending_external_action = Some((token, act));
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkFlushForAction && window.__caelmarkFlushForAction({token});"
                    ));
                    let tx = proxy.clone();
                    let _ = std::thread::Builder::new()
                        .name("caelmark-action-flush".to_string())
                        .spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(600));
                            let _ = tx.send_event(UserEvent::ActionFlushFallback(token));
                        });
                } else {
                    let mut ctx = IpcContext {
                        shared: &shared,
                        config_path: &config_path,
                        watcher: &mut watcher,
                        window: &window,
                        webview: &webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        pending_close_token: &mut pending_close_token,
                        pending_external_action: &mut pending_external_action,
                        control_flow,
                    };
                    execute_external_action(act, &mut ctx);
                }
            }
            Event::UserEvent(UserEvent::ShowWindow) => {
                if !window_shown {
                    window_shown = true;
                    window.set_visible(true);
                    window.set_focus();
                }
            }
            Event::UserEvent(UserEvent::ExternalOpen(path_opt)) => {
                if !window_shown {
                    window_shown = true;
                    window.set_visible(true);
                }
                window.set_minimized(false);
                window.set_focus();
                if path_opt.is_some() {
                    let act = PendingExternalAction::ExternalOpen(path_opt);
                    let needs_flush = {
                        let st = read_state(&shared);
                        st.active_tab().view_mode != ViewMode::Read || st.active_tab().dirty
                    };
                    if needs_flush {
                        let token = next_flush_token;
                        next_flush_token += 1;
                        pending_external_action = Some((token, act));
                        let _ = webview.evaluate_script(&format!(
                            "window.__caelmarkFlushForAction && window.__caelmarkFlushForAction({token});"
                        ));
                        let tx = proxy.clone();
                        let _ = std::thread::Builder::new()
                            .name("caelmark-action-flush".to_string())
                            .spawn(move || {
                                std::thread::sleep(std::time::Duration::from_millis(600));
                                let _ = tx.send_event(UserEvent::ActionFlushFallback(token));
                            });
                    } else {
                        let mut ctx = IpcContext {
                            shared: &shared,
                            config_path: &config_path,
                            watcher: &mut watcher,
                            window: &window,
                            webview: &webview,
                            hwnd,
                            proxy: &proxy,
                            pipe_name: &pipe_name,
                            pipe_listener_started: &mut pipe_listener_started,
                            force_new_window,
                            window_shown: &mut window_shown,
                            last_logical_size,
                            last_phys_pos,
                            preview_worker: &preview_worker,
                            pending_close_token: &mut pending_close_token,
                            pending_external_action: &mut pending_external_action,
                            control_flow,
                        };
                        execute_external_action(act, &mut ctx);
                    }
                }
            }
            Event::UserEvent(UserEvent::ActionFlushFallback(token)) => {
                let pending = pending_external_action
                    .take()
                    .and_then(|(t, act)| (t == token).then_some(act));
                if let Some(act) = pending {
                    let mut ctx = IpcContext {
                        shared: &shared,
                        config_path: &config_path,
                        watcher: &mut watcher,
                        window: &window,
                        webview: &webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        pending_close_token: &mut pending_close_token,
                        pending_external_action: &mut pending_external_action,
                        control_flow,
                    };
                    execute_external_action(act, &mut ctx);
                }
            }
            Event::UserEvent(UserEvent::UpdateCheckDone(result)) => {
                let json = caelmark::template::safe_json_for_script_tag(&result);
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkUpdateResult && window.__caelmarkUpdateResult({json});"
                ));
            }
            Event::UserEvent(UserEvent::WorkspaceTreeReady(ver, tree)) => {
                if read_state(&shared).doc_version == ver {
                    let json = caelmark::template::safe_json_for_script_tag(&tree);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkWorkspaceTree && window.__caelmarkWorkspaceTree({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::PreviewRendered {
                epoch,
                seq,
                tab_id,
                doc,
            }) => {
                let payload_json = {
                    let mut st = write_state(&shared);
                    if st.preview_epoch.load(Ordering::Relaxed) != epoch
                        || st.latest_preview_seq.load(Ordering::Relaxed) != seq
                        || st.active_tab_id != tab_id
                    {
                        None
                    } else {
                        let payload = PreviewPatchPayload {
                            seq,
                            tab_id,
                            html_body: &doc.html_body,
                            toc: &doc.toc,
                            frontmatter: &doc.frontmatter,
                            has_math: doc.has_math,
                            has_mermaid: doc.has_mermaid,
                            word_count: doc.word_count,
                            reading_minutes: doc.reading_minutes,
                        };
                        let json = template::safe_json_for_script_tag(&payload);
                        st.active_tab_mut().rendered = Some(doc);
                        Some(json)
                    }
                };
                if let Some(json) = payload_json {
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkPreviewPatched && window.__caelmarkPreviewPatched({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::FileChanged(changed_path)) => {
                let clean_changed = util::strip_verbatim(&changed_path);
                let is_current = {
                    let st = read_state(&shared);
                    st.active_tab().current_file.as_ref().is_some_and(|cur| {
                        cur.to_string_lossy()
                            .eq_ignore_ascii_case(&clean_changed.to_string_lossy())
                    })
                };
                if !is_current {
                    return;
                }
                reload_current_file(&shared, &window, &webview, &clean_changed, false);
            }
            Event::UserEvent(UserEvent::IpcMessage(msg)) => {
                let mut ctx = IpcContext {
                    shared: &shared,
                    config_path: &config_path,
                    watcher: &mut watcher,
                    window: &window,
                    webview: &webview,
                    hwnd,
                    proxy: &proxy,
                    pipe_name: &pipe_name,
                    pipe_listener_started: &mut pipe_listener_started,
                    force_new_window,
                    window_shown: &mut window_shown,
                    last_logical_size,
                    last_phys_pos,
                    preview_worker: &preview_worker,
                    pending_close_token: &mut pending_close_token,
                    pending_external_action: &mut pending_external_action,
                    control_flow,
                };
                handle_ipc_message(&msg, &mut ctx);
            }
            _ => {}
        }
    });
}
