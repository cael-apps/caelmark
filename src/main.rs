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
    apply_window_appearance, cleanup_stale_ephemeral_profiles, commit_disk_reload,
    confirm_all_dirty_tabs_for_close_fallback, finish_open_workspace_folder, format_window_title,
    make_unc_blocked_notice, read_state, save_exit_state, show_app_notice, write_state,
    AfterDirtyPrompt, AppDialogSpec, BackgroundWorkers, DiskReloadJob, DiskReloadWorkerOutcome,
    PendingDialog, PendingDialogEntry, PendingExternalAction, PreviewPatchPayload, PreviewWorker,
    SharedDocState, TabState, UserEvent,
};
use caelmark::config::{self, ViewMode};
use caelmark::i18n;
use caelmark::markdown::{self, RenderOptions};
use caelmark::protocol::{self, HistoryEntry};
use caelmark::single_instance;
use caelmark::storage;
use caelmark::template;
use caelmark::themes;
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace;
use ipc::{execute_external_action, handle_ipc_message, start_pipe_listener, IpcContext};
use std::collections::VecDeque;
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

#[derive(Debug, Default, PartialEq, Eq)]
struct ExportHtmlArgs {
    input: PathBuf,
    output: Option<PathBuf>,
    inline_images: bool,
    theme: Option<String>,
    dark: Option<bool>,
    offline: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ExportPdfArgs {
    input: PathBuf,
    output: PathBuf,
    theme: Option<String>,
    dark: Option<bool>,
    offline: bool,
    force_light: bool,
    margins: Option<config::PrintMargins>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedCli {
    action: Option<CliAction>,
    export_html: Option<ExportHtmlArgs>,
    export_pdf: Option<ExportPdfArgs>,
    export_pdf_missing_output: bool,
    diff_files: Option<(PathBuf, PathBuf)>,
    new_window: bool,
    fragment: Option<String>,
    file: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    Register,
    Unregister,
}

fn parse_cli_args<I>(args: I) -> ParsedCli
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut parsed = ParsedCli::default();
    let mut iter = args.into_iter();
    let mut after_double_dash = false;
    let mut export_input: Option<PathBuf> = None;
    let mut export_pdf_input: Option<PathBuf> = None;
    let mut export_output: Option<PathBuf> = None;
    let mut export_inline = false;
    let mut export_theme: Option<String> = None;
    let mut export_dark: Option<bool> = None;
    let mut export_offline = false;
    let mut export_force_light = false;
    let mut export_margins: Option<config::PrintMargins> = None;

    while let Some(arg) = iter.next() {
        if after_double_dash {
            if parsed.file.is_none() {
                parsed.file = Some(PathBuf::from(arg));
            }
            continue;
        }
        let s = arg.to_string_lossy();
        if s == "--" {
            after_double_dash = true;
            continue;
        }
        if s == "-h" || s == "--help" {
            parsed.action = Some(CliAction::Help);
            return parsed;
        }
        if s == "-V" || s == "--version" {
            parsed.action = Some(CliAction::Version);
            return parsed;
        }
        if s == "--register" {
            parsed.action = Some(CliAction::Register);
            continue;
        }
        if s == "--unregister" {
            parsed.action = Some(CliAction::Unregister);
            continue;
        }
        if s == "--new-window" {
            parsed.new_window = true;
            continue;
        }
        if s == "--diff" {
            let a = iter.next();
            let b = iter.next();
            if let (Some(left), Some(right)) = (a, b) {
                parsed.diff_files = Some((PathBuf::from(left), PathBuf::from(right)));
            }
            continue;
        }
        if let Some(inp) = s.strip_prefix("--export-html=") {
            if !inp.is_empty() {
                export_input = Some(PathBuf::from(inp));
            }
            continue;
        }
        if s == "--export-html" {
            if let Some(next_val) = iter.next() {
                export_input = Some(PathBuf::from(next_val));
            }
            continue;
        }
        if let Some(inp) = s.strip_prefix("--export-pdf=") {
            if !inp.is_empty() {
                export_pdf_input = Some(PathBuf::from(inp));
            }
            continue;
        }
        if s == "--export-pdf" {
            if let Some(next_val) = iter.next() {
                export_pdf_input = Some(PathBuf::from(next_val));
            }
            continue;
        }
        if s == "--force-light" {
            export_force_light = true;
            continue;
        }
        if let Some(m) = s.strip_prefix("--margins=") {
            export_margins = parse_print_margins(m);
            continue;
        }
        if s == "--margins" {
            if let Some(next_val) = iter.next() {
                export_margins = parse_print_margins(&next_val.to_string_lossy());
            }
            continue;
        }
        if let Some(out) = s.strip_prefix("--output=") {
            if !out.is_empty() {
                export_output = Some(PathBuf::from(out));
            }
            continue;
        }
        if s == "-o" || s == "--output" {
            if let Some(next_val) = iter.next() {
                export_output = Some(PathBuf::from(next_val));
            }
            continue;
        }
        if s == "--inline-images" {
            export_inline = true;
            continue;
        }
        if let Some(t) = s.strip_prefix("--theme=") {
            if !t.is_empty() {
                export_theme = Some(t.to_string());
            }
            continue;
        }
        if s == "--theme" {
            if let Some(next_val) = iter.next() {
                export_theme = Some(next_val.to_string_lossy().into_owned());
            }
            continue;
        }
        if s == "--dark" {
            export_dark = Some(true);
            continue;
        }
        if s == "--light" {
            export_dark = Some(false);
            continue;
        }
        if s == "--offline" {
            export_offline = true;
            continue;
        }
        if let Some(frag) = s.strip_prefix("--fragment=") {
            if !frag.is_empty() {
                parsed.fragment = Some(frag.to_string());
            }
            continue;
        }
        if s == "--fragment" {
            if let Some(next_val) = iter.next() {
                let frag = next_val.to_string_lossy().into_owned();
                if !frag.is_empty() {
                    parsed.fragment = Some(frag);
                }
            }
            continue;
        }
        if !s.starts_with("--") && parsed.file.is_none() {
            parsed.file = Some(PathBuf::from(arg));
        }
    }

    if let Some(input) = export_input {
        parsed.export_html = Some(ExportHtmlArgs {
            input,
            output: export_output.clone(),
            inline_images: export_inline,
            theme: export_theme.clone(),
            dark: export_dark,
            offline: export_offline,
        });
    }
    if let Some(input) = export_pdf_input {
        if let Some(output) = export_output {
            parsed.export_pdf = Some(ExportPdfArgs {
                input,
                output,
                theme: export_theme,
                dark: export_dark,
                offline: export_offline,
                force_light: export_force_light,
                margins: export_margins,
            });
        } else {
            parsed.export_pdf_missing_output = true;
        }
    }
    parsed
}

fn parse_print_margins(raw: &str) -> Option<config::PrintMargins> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "compact" | "narrow" => Some(config::PrintMargins::Compact),
        "normal" => Some(config::PrintMargins::Normal),
        "wide" => Some(config::PrintMargins::Wide),
        _ => None,
    }
}

fn validate_pdf_output_path(output: &Path) -> Result<(PathBuf, PathBuf), String> {
    let raw_str = output.to_string_lossy();
    if protocol::is_unc_path_str(&raw_str) || util::symlink_targets_unc(output) {
        return Err(format!(
            "Blocked UNC or device output path: {}",
            output.display()
        ));
    }
    if let Some(ext) = output.extension().and_then(|e| e.to_str()) {
        if protocol::is_dangerous_extension(ext) {
            return Err(format!("Refusing dangerous output extension: .{ext}"));
        }
        if !ext.eq_ignore_ascii_case("pdf") {
            return Err("Output path for --export-pdf must end with .pdf".to_string());
        }
    } else {
        return Err("Output path for --export-pdf must end with .pdf".to_string());
    }
    let abs = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("Failed to resolve current directory: {e}"))?
            .join(output)
    };
    let parent = abs
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "Output path has no parent directory.".to_string())?;
    if protocol::is_unc_path_str(&parent.to_string_lossy()) || util::symlink_targets_unc(parent) {
        return Err("Blocked UNC or symlink parent directory for PDF output.".to_string());
    }
    if let Ok(pmeta) = std::fs::symlink_metadata(parent) {
        if util::is_symlink_or_reparse_path(parent, &pmeta) || !pmeta.file_type().is_dir() {
            return Err(
                "Output parent directory cannot be a symlink or non-directory.".to_string(),
            );
        }
    } else {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory: {e}"))?;
    }
    let canon_parent = util::canonical_local_path(parent)
        .map_err(|_| "Blocked UNC or symlink parent directory for PDF output.".to_string())?;
    let file_name = abs
        .file_name()
        .ok_or_else(|| "Output path must specify a filename.".to_string())?;
    let safe_abs = canon_parent.join(file_name);
    if util::has_relative_symlink_component(&canon_parent, &safe_abs) {
        return Err("Refusing to follow symbolic link at output path.".to_string());
    }
    if let Ok(meta) = std::fs::symlink_metadata(&safe_abs) {
        if util::is_symlink_or_reparse_path(&safe_abs, &meta) || !meta.file_type().is_file() {
            return Err("Refusing to overwrite symlink or non-file output path.".to_string());
        }
    }
    let mut rnd = [0u8; 4];
    getrandom::fill(&mut rnd).map_err(|e| format!("OS CSPRNG unavailable: {e}"))?;
    let rand_hex = u32::from_le_bytes(rnd);
    let tmp_name = format!(
        ".caelmark-pdf-{}-{rand_hex:08x}.tmp.pdf",
        std::process::id()
    );
    let tmp_path = canon_parent.join(tmp_name);
    Ok((safe_abs, tmp_path))
}

fn finalize_pdf_atomic(tmp_path: &Path, final_path: &Path) -> Result<(), String> {
    use std::io::Read;
    let tmeta = std::fs::symlink_metadata(tmp_path)
        .map_err(|e| format!("Generated PDF missing ({}): {e}", tmp_path.display()))?;
    if util::is_symlink_or_reparse_path(tmp_path, &tmeta) || !tmeta.file_type().is_file() {
        let _ = std::fs::remove_file(tmp_path);
        return Err("Generated temporary PDF path is not a regular file.".to_string());
    }
    let mut f = util::open_nofollow(tmp_path)
        .map_err(|e| format!("Generated PDF missing ({}): {e}", tmp_path.display()))?;
    let mut magic = [0u8; 5];
    let n = f
        .read(&mut magic)
        .map_err(|e| format!("Failed to inspect generated PDF: {e}"))?;
    drop(f);
    if n < 5 || &magic != b"%PDF-" {
        let _ = std::fs::remove_file(tmp_path);
        return Err("Generated output did not contain a valid %PDF- header.".to_string());
    }
    if let Ok(fmeta) = std::fs::symlink_metadata(final_path) {
        if util::is_symlink_or_reparse_path(final_path, &fmeta) || !fmeta.file_type().is_file() {
            let _ = std::fs::remove_file(tmp_path);
            return Err("Refusing to overwrite symlink or non-file output path.".to_string());
        }
    }
    std::fs::rename(tmp_path, final_path).map_err(|e| {
        let _ = std::fs::remove_file(tmp_path);
        format!("Failed to move PDF into {}: {e}", final_path.display())
    })
}

fn run_cli_export_pdf(args: &ExportPdfArgs, cfg: &config::AppConfig) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return Err(
                "No display server found (DISPLAY/WAYLAND_DISPLAY unset). On headless Linux, run under xvfb-run, e.g.: xvfb-run caelmark --export-pdf input.md -o out.pdf"
                    .to_string(),
            );
        }
    }

    let clean_in = util::canonical_local_regular_file(&args.input).map_err(|e| match e {
        util::LocalFileError::UncBlocked(p) => {
            format!("Blocked UNC or device path: {}", p.display())
        }
        util::LocalFileError::SymlinkBlocked(p) => {
            format!(
                "Refusing to follow symbolic link or reparse point: {}",
                p.display()
            )
        }
        util::LocalFileError::NotFound(p) => format!("File not found: {}", p.display()),
        util::LocalFileError::NotAFile(p) => format!("Path is not a regular file: {}", p.display()),
        util::LocalFileError::Io(msg) => {
            format!("Failed to access {}: {msg}", args.input.display())
        }
    })?;
    if !protocol::is_markdown_path(&clean_in) {
        return Err(format!(
            "Only Markdown files can be exported: {}",
            clean_in.display()
        ));
    }
    let (final_out, tmp_out) = validate_pdf_output_path(&args.output)?;
    let loaded = storage::read_markdown_file_detailed(&clean_in, markdown::MAX_MARKDOWN_FILE_BYTES)
        .map_err(|e| format!("Failed to read {}: {e}", clean_in.display()))?;
    let rendered = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: false,
            enable_wikilinks: cfg.enable_wikilinks,
        },
    );

    let mut pdf_cfg = cfg.clone();
    pdf_cfg.toolbar_visible = false;
    pdf_cfg.toc_open = false;
    pdf_cfg.view_mode = ViewMode::Read;
    pdf_cfg.always_show_tab_bar = false;
    if let Some(ref t) = args.theme {
        let clean_t = themes::sanitize_theme_id(t);
        if !clean_t.is_empty() {
            pdf_cfg.color_theme = clean_t;
        }
    }
    if let Some(dark) = args.dark {
        pdf_cfg.theme = if dark {
            config::ThemeMode::Dark
        } else {
            config::ThemeMode::Light
        };
    }
    if args.offline {
        pdf_cfg.block_remote_images = true;
    }
    if args.force_light {
        pdf_cfg.print.force_light = true;
    }
    if let Some(m) = args.margins {
        pdf_cfg.print.margins = m;
    }
    // Keep headless PDF exports deterministic English regardless of user locale.
    pdf_cfg.language = cael_core::i18n::DEFAULT_LOCALE.to_string();
    let margin_inches = pdf_cfg.print.margins.inches();

    let mut tab = TabState::empty(1);
    let doc_dir = clean_in.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&clean_in);
    tab.apply_loaded_file(
        clean_in,
        doc_dir,
        git_root,
        loaded,
        rendered,
        ViewMode::Read,
    );

    let preview_epoch = Arc::new(AtomicU64::new(0));
    let latest_preview_seq = Arc::new(AtomicU64::new(0));
    let shared = Arc::new(RwLock::new(SharedDocState {
        config: pdf_cfg,
        system_dark: windows_assoc::is_system_dark_mode(),
        is_associated: false,
        tabs: vec![tab],
        active_tab_id: 1,
        next_tab_id: 2,
        next_untitled_num: 1,
        doc_version: 1,
        nav_version: 1,
        preview_epoch,
        latest_preview_seq,
        localizer: i18n::load_builtin_localizer(cael_core::i18n::DEFAULT_LOCALE),
        i18n_generation: 0,
        user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
    }));

    enum PdfEvent {
        Ready,
        Finished(Result<(), String>),
        Timeout,
    }

    let event_loop = EventLoopBuilder::<PdfEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_visible(false)
        .with_title("CaelMark PDF Export")
        .with_inner_size(LogicalSize::new(1024.0, 768.0))
        .build(&event_loop)
        .map_err(|e| format!("Failed to create hidden export window: {e}"))?;

    let state_for_mdapp = Arc::clone(&shared);
    let state_for_mdfile = Arc::clone(&shared);
    let ipc_proxy = proxy.clone();
    let allowed_origin_prefix = format!("{}/", protocol::MDAPP_ORIGIN);
    let ipc_origin_prefix = allowed_origin_prefix.clone();
    let initial_url = format!("{}/doc?export_pdf=1", protocol::MDAPP_ORIGIN);

    let pdf_ephemeral_dir = if cfg!(target_os = "windows") {
        let base_local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        let dir = base_local
            .join("Cael")
            .join("CaelMark")
            .join(format!("WebView2-pdf-ephemeral-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        Some(dir)
    } else {
        None
    };
    let mut web_context = WebContext::new(pdf_ephemeral_dir.clone());
    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_incognito(true)
        .with_custom_protocol("mdapp".to_string(), move |_id, req| {
            server::handle_mdapp_request(&state_for_mdapp, &req)
        })
        .with_asynchronous_custom_protocol("mdfile".to_string(), move |_id, req, responder| {
            server::handle_mdfile_request_async(&state_for_mdfile, req, responder);
        })
        .with_navigation_handler(move |uri| uri.starts_with(&allowed_origin_prefix))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            let uri_str = req.uri().to_string();
            if uri_str.starts_with(&ipc_origin_prefix) || uri_str == protocol::MDAPP_ORIGIN {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(req.body()) {
                    if val.get("action").and_then(|a| a.as_str()) == Some("pdf_export_ready") {
                        let _ = ipc_proxy.send_event(PdfEvent::Ready);
                    }
                }
            }
        })
        .with_url(&initial_url);

    #[cfg(target_os = "windows")]
    let webview = {
        let browser_args = build_webview2_browser_args(false);
        builder
            .with_additional_browser_args(&browser_args)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .build(&window)
            .map_err(|e| format!("Failed to initialize WebView2 for PDF export: {e}"))?
    };

    #[cfg(not(target_os = "windows"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("get GTK vbox");
        builder
            .build_gtk(vbox)
            .map_err(|e| format!("Failed to initialize WebKitGTK for PDF export: {e}"))?
    };

    let timeout_proxy = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        let _ = timeout_proxy.send_event(PdfEvent::Timeout);
    });

    let mut started_print = false;
    let final_result: Arc<std::sync::Mutex<Option<Result<(), String>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let final_result_run = Arc::clone(&final_result);
    let tmp_out_run = tmp_out.clone();
    let final_out_run = final_out.clone();
    let webview_opt = Some(webview);
    let mut web_context_opt = Some(web_context);

    use tao::platform::run_return::EventLoopExtRunReturn;
    let mut event_loop = event_loop;
    event_loop.run_return(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(PdfEvent::Ready) if !started_print => {
                started_print = true;
                let Some(wv) = webview_opt.as_ref() else {
                    if let Ok(mut g) = final_result_run.lock() {
                        *g = Some(Err("WebView unavailable.".to_string()));
                    }
                    *control_flow = ControlFlow::Exit;
                    return;
                };
                #[cfg(target_os = "windows")]
                {
                    use webview2_com::Microsoft::Web::WebView2::Win32::{
                        ICoreWebView2Environment6, ICoreWebView2_2, ICoreWebView2_7,
                    };
                    use webview2_com::PrintToPdfCompletedHandler;
                    use windows::core::{Interface, PCWSTR};
                    use wry::WebViewExtWindows;

                    let print_res = (|| -> Result<(), String> {
                        let core = unsafe { wv.controller().CoreWebView2() }
                            .map_err(|e| format!("CoreWebView2 failed: {e}"))?;
                        let wv7 = core
                            .cast::<ICoreWebView2_7>()
                            .map_err(|e| format!("WebView2 PrintToPdf unavailable: {e}"))?;
                        let wv2 = core
                            .cast::<ICoreWebView2_2>()
                            .map_err(|e| format!("WebView2 Environment unavailable: {e}"))?;
                        let env = unsafe { wv2.Environment() }
                            .map_err(|e| format!("Failed to get WebView2 environment: {e}"))?;
                        let env6 = env
                            .cast::<ICoreWebView2Environment6>()
                            .map_err(|e| format!("WebView2 print settings unavailable: {e}"))?;
                        let settings = unsafe { env6.CreatePrintSettings() }
                            .map_err(|e| format!("CreatePrintSettings failed: {e}"))?;
                        unsafe {
                            let _ = settings.SetShouldPrintBackgrounds(true);
                            let _ = settings.SetShouldPrintHeaderAndFooter(false);
                            let _ = settings.SetMarginTop(margin_inches);
                            let _ = settings.SetMarginBottom(margin_inches);
                            let _ = settings.SetMarginLeft(margin_inches);
                            let _ = settings.SetMarginRight(margin_inches);
                        }
                        let tmp_wide = util::to_wide_null(&tmp_out_run.to_string_lossy());
                        let done_proxy = proxy.clone();
                        let handler =
                            PrintToPdfCompletedHandler::create(Box::new(move |res, is_success| {
                                let out = if res.is_ok() && is_success {
                                    Ok(())
                                } else {
                                    Err("WebView2 PrintToPdf reported failure.".to_string())
                                };
                                let _ = done_proxy.send_event(PdfEvent::Finished(out));
                                Ok(())
                            }));
                        unsafe {
                            wv7.PrintToPdf(PCWSTR(tmp_wide.as_ptr()), &settings, &handler)
                                .map_err(|e| format!("PrintToPdf call failed: {e}"))?;
                        }
                        Ok(())
                    })();
                    if let Err(err) = print_res {
                        if let Ok(mut g) = final_result_run.lock() {
                            *g = Some(Err(err));
                        }
                        *control_flow = ControlFlow::Exit;
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
                    use webkit2gtk::{PrintOperation, PrintOperationExt};
                    use wry::WebViewExtUnix;

                    const URI_ENCODE: &AsciiSet = &CONTROLS
                        .add(b' ')
                        .add(b'%')
                        .add(b'#')
                        .add(b'?')
                        .add(b'"')
                        .add(b'<')
                        .add(b'>');
                    let _ = margin_inches;
                    let raw_path = tmp_out_run.to_string_lossy();
                    let encoded = utf8_percent_encode(&raw_path, URI_ENCODE).to_string();
                    let file_uri = format!("file://{encoded}");
                    let settings = gtk::PrintSettings::new();
                    settings.set_printer("Print to File");
                    settings.set("output-file-format", Some("pdf"));
                    settings.set("output-uri", Some(&file_uri));
                    let op = PrintOperation::new(&wv.webview());
                    op.set_print_settings(&settings);
                    let ok_proxy = proxy.clone();
                    op.connect_finished(move |_| {
                        let _ = ok_proxy.send_event(PdfEvent::Finished(Ok(())));
                    });
                    let err_proxy = proxy.clone();
                    op.connect_failed(move |_, err| {
                        let _ = err_proxy.send_event(PdfEvent::Finished(Err(format!(
                            "WebKit print failed: {err}"
                        ))));
                    });
                    op.print();
                }
            }
            Event::UserEvent(PdfEvent::Finished(res)) => {
                if let Ok(mut g) = final_result_run.lock() {
                    *g = Some(res.and_then(|()| finalize_pdf_atomic(&tmp_out_run, &final_out_run)));
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(PdfEvent::Timeout) => {
                let _ = std::fs::remove_file(&tmp_out_run);
                if let Ok(mut g) = final_result_run.lock() {
                    *g = Some(Err("PDF export timed out after 20 seconds.".to_string()));
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => {
                drop(web_context_opt.take());
            }
            _ => {}
        }
    });

    let outcome = final_result.lock().ok().and_then(|mut g| g.take());
    if let Some(ref dir) = pdf_ephemeral_dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    match outcome {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => {
            let _ = std::fs::remove_file(&tmp_out);
            Err(e)
        }
        None => {
            let _ = std::fs::remove_file(&tmp_out);
            Err("PDF export exited unexpectedly before completing.".to_string())
        }
    }
}

fn run_cli_export_html(args: &ExportHtmlArgs, cfg: &config::AppConfig) -> Result<(), String> {
    use std::io::Write;
    let clean_in = util::canonical_local_regular_file(&args.input).map_err(|e| match e {
        util::LocalFileError::UncBlocked(p) => {
            format!("Blocked UNC or device path: {}", p.display())
        }
        util::LocalFileError::SymlinkBlocked(p) => {
            format!(
                "Refusing to follow symbolic link or reparse point: {}",
                p.display()
            )
        }
        util::LocalFileError::NotFound(p) => format!("File not found: {}", p.display()),
        util::LocalFileError::NotAFile(p) => format!("Path is not a regular file: {}", p.display()),
        util::LocalFileError::Io(msg) => {
            format!("Failed to access {}: {msg}", args.input.display())
        }
    })?;
    if !protocol::is_markdown_path(&clean_in) {
        return Err(format!(
            "Only Markdown files can be exported: {}",
            clean_in.display()
        ));
    }
    let loaded = storage::read_markdown_file_detailed(&clean_in, markdown::MAX_MARKDOWN_FILE_BYTES)
        .map_err(|e| format!("Failed to read {}: {e}", clean_in.display()))?;
    let doc = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: false,
            enable_wikilinks: cfg.enable_wikilinks,
        },
    );
    let title = clean_in
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Document");
    let eff_theme = match args.dark {
        Some(true) => "dark",
        Some(false) => "light",
        None => match cfg.theme {
            config::ThemeMode::Dark => "dark",
            _ => "light",
        },
    };
    let theme_id = args.theme.as_deref().unwrap_or(&cfg.color_theme);
    let theme_css = themes::resolve_theme_css(theme_id);
    let custom_css = themes::load_custom_css();
    let block_remote = args.offline || cfg.block_remote_images;
    let doc_dir = clean_in.parent();
    let git_root = protocol::find_git_root(&clean_in);

    let html = if args.inline_images {
        themes::export_portable_html(
            title,
            eff_theme,
            &theme_css,
            &custom_css,
            &doc,
            cfg.print.include_frontmatter,
            block_remote,
            doc_dir,
            git_root.as_deref(),
        )
    } else {
        themes::export_standalone_html_with_options(
            title,
            eff_theme,
            &theme_css,
            &custom_css,
            &doc,
            cfg.print.include_frontmatter,
            block_remote,
        )
    };

    match args.output.as_deref() {
        Some(out_path) if out_path.as_os_str() != "-" => {
            storage::atomic_write_file(out_path, None, html.as_bytes(), 50 * 1024 * 1024)
                .map_err(|e| format!("Failed to write {}: {e}", out_path.display()))?;
        }
        _ => {
            let mut stdout = std::io::stdout().lock();
            stdout
                .write_all(html.as_bytes())
                .map_err(|e| format!("Failed to write stdout: {e}"))?;
        }
    }
    Ok(())
}

fn is_droppable_image_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp"
        )
    })
}

fn main() {
    let cli = parse_cli_args(std::env::args_os().skip(1));
    if matches!(cli.action, Some(CliAction::Version)) {
        println!("CaelMark {}", caelmark::updater::CURRENT_VERSION);
        std::process::exit(0);
    }

    let config_path = config::default_config_path();
    let mut initial_cfg = config::load_from(&config_path);

    if let Some(action) = cli.action {
        let (cli_loc, _) = i18n::load_runtime_i18n(&initial_cfg.language);
        let code = match action {
            CliAction::Help => {
                let desc = cli_loc.t("caelmark.app.description");
                println!(
                    "{}",
                    cli_loc.t_fmt(
                        "caelmark.cli.help",
                        &[
                            ("app", i18n::CAELMARK_META.display_name),
                            ("version", caelmark::updater::CURRENT_VERSION),
                            ("description", desc),
                            ("slug", i18n::CAELMARK_META.slug),
                        ],
                    )
                );
                0
            }
            CliAction::Version => 0,
            CliAction::Register => match windows_assoc::register() {
                Ok(()) => {
                    println!(
                        "{}",
                        cli_loc.t_fmt(
                            "caelmark.cli.registered",
                            &[("app", i18n::CAELMARK_META.display_name)],
                        )
                    );
                    0
                }
                Err(e) => {
                    eprintln!(
                        "{}",
                        cli_loc.t_fmt("caelmark.cli.register_failed", &[("error", &e.to_string())])
                    );
                    1
                }
            },
            CliAction::Unregister => match windows_assoc::unregister() {
                Ok(()) => {
                    println!(
                        "{}",
                        cli_loc.t_fmt(
                            "caelmark.cli.unregistered",
                            &[("app", i18n::CAELMARK_META.display_name)],
                        )
                    );
                    0
                }
                Err(e) => {
                    eprintln!(
                        "{}",
                        cli_loc.t_fmt(
                            "caelmark.cli.unregister_failed",
                            &[("error", &e.to_string())],
                        )
                    );
                    1
                }
            },
        };
        std::process::exit(code);
    }

    // Configure Linux WebKit compositing env BEFORE spawning any threads or GTK/EventLoop
    // (concurrent setenv/getenv across threads is POSIX UB). Track when CaelMark set it so child
    // processes spawned later scrub it cleanly.
    #[cfg(not(target_os = "windows"))]
    if !initial_cfg.webview_gpu_acceleration
        && std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none()
    {
        std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
        util::mark_webkit_compositing_env_set();
    }

    if let Some(ref export_args) = cli.export_html {
        let code = match run_cli_export_html(export_args, &initial_cfg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
        std::process::exit(code);
    }

    if let Some(ref pdf_args) = cli.export_pdf {
        let code = match run_cli_export_pdf(pdf_args, &initial_cfg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
        std::process::exit(code);
    }
    if cli.export_pdf_missing_output {
        let (cli_loc, _) = i18n::load_runtime_i18n(&initial_cfg.language);
        eprintln!("{}", cli_loc.t("caelmark.cli.export_pdf_output_required"));
        std::process::exit(1);
    }

    let force_new_window = cli.new_window || cli.diff_files.is_some();
    let mut pending_startup_diff: Option<(PathBuf, PathBuf)> = None;
    let raw_arg_file = if let Some((ref left, ref right)) = cli.diff_files {
        match (
            util::canonical_local_regular_file(left),
            util::canonical_local_regular_file(right),
        ) {
            (Ok(clean_left), Ok(clean_right))
                if protocol::is_markdown_path(&clean_left)
                    && protocol::is_markdown_path(&clean_right) =>
            {
                pending_startup_diff = Some((clean_left, clean_right.clone()));
                Some(clean_right)
            }
            _ => {
                let (cli_loc, _) = i18n::load_runtime_i18n(&initial_cfg.language);
                eprintln!("{}", cli_loc.t("caelmark.cli.diff_requires_two_files"));
                std::process::exit(1);
            }
        }
    } else {
        cli.file
    };
    let initial_fragment = cli.fragment;

    let pipe_name = single_instance::default_pipe_name();
    if initial_cfg.open_in_tabs && !force_new_window {
        let forward_path = match raw_arg_file.as_deref() {
            Some(p) => util::canonical_local_regular_file(p).ok(),
            None => None,
        };
        if (raw_arg_file.is_none() || forward_path.is_some())
            && single_instance::try_forward_to_existing(&pipe_name, forward_path.as_deref())
        {
            return;
        }
    }

    let system_dark = windows_assoc::is_system_dark_mode();
    let is_associated = windows_assoc::is_registered();

    let mut initial_tabs: Vec<TabState> = Vec::new();
    let mut initial_active_tab_id: u64 = 1;
    let mut next_tab_id: u64 = 2;
    let mut startup_notice: Option<AppDialogSpec> = None;

    if let Some(arg_path) = raw_arg_file {
        let mut initial_tab = TabState::empty(1);
        let arg_pre_meta = if protocol::is_unc_path_str(&arg_path.to_string_lossy())
            || util::symlink_targets_unc(&arg_path)
        {
            Err(util::LocalFileError::UncBlocked(arg_path.clone()))
        } else {
            match std::fs::symlink_metadata(&arg_path) {
                Ok(m) if util::is_symlink_or_reparse_path(&arg_path, &m) => {
                    Err(util::LocalFileError::SymlinkBlocked(arg_path.clone()))
                }
                Ok(m) => Ok(m),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Err(util::LocalFileError::NotFound(arg_path.clone()))
                }
                Err(e) => Err(util::LocalFileError::Io(e.to_string())),
            }
        };
        match arg_pre_meta {
            Err(util::LocalFileError::UncBlocked(blocked)) => {
                startup_notice = Some(make_unc_blocked_notice(&blocked));
            }
            Err(util::LocalFileError::SymlinkBlocked(p)) => {
                startup_notice = Some(AppDialogSpec::notice(
                    "warning",
                    "Symbolic Link Blocked",
                    "For security, opening symbolic links or disallowed reparse points is blocked.",
                    Some(p.display().to_string()),
                ));
            }
            Err(util::LocalFileError::NotFound(p)) => {
                startup_notice = Some(AppDialogSpec::notice(
                    "error",
                    "Unable to Open File",
                    "File not found.",
                    Some(p.display().to_string()),
                ));
            }
            Err(util::LocalFileError::NotAFile(p)) => {
                startup_notice = Some(AppDialogSpec::notice(
                    "error",
                    "Unable to Open File",
                    "Path is not a regular file.",
                    Some(p.display().to_string()),
                ));
            }
            Err(util::LocalFileError::Io(msg)) => {
                startup_notice = Some(AppDialogSpec::notice(
                    "error",
                    "Unable to Open File",
                    msg,
                    Some(arg_path.display().to_string()),
                ));
            }
            Ok(meta) if meta.file_type().is_dir() => match util::canonical_local_path(&arg_path) {
                Err(blocked) => startup_notice = Some(make_unc_blocked_notice(&blocked)),
                Ok(clean) => {
                    if clean.parent().is_none() {
                        startup_notice = Some(AppDialogSpec::notice(
                            "warning",
                            "Unable to Open Folder",
                            "Cannot open filesystem root.",
                            Some(clean.display().to_string()),
                        ));
                    } else {
                        let tree = workspace::scan_workspace(&clean, None);
                        match workspace::find_default_markdown_file(&tree) {
                            Some(entry_file) => {
                                match util::canonical_local_regular_file(&entry_file) {
                                    Ok(clean_entry) if protocol::is_markdown_path(&clean_entry) => {
                                        match storage::read_markdown_file_detailed(
                                            &clean_entry,
                                            markdown::MAX_MARKDOWN_FILE_BYTES,
                                        ) {
                                            Ok(loaded) => {
                                                let rendered =
                                                    markdown::render_markdown_with_options(
                                                        &loaded.text,
                                                        RenderOptions {
                                                            sourcepos: initial_cfg.view_mode
                                                                != ViewMode::Read,
                                                            enable_wikilinks: initial_cfg
                                                                .enable_wikilinks,
                                                        },
                                                    );
                                                let doc_dir =
                                                    clean_entry.parent().map(Path::to_path_buf);
                                                let git_root =
                                                    protocol::find_git_root(&clean_entry)
                                                        .or(Some(clean));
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
                                                if let Ok(updated) =
                                                    config::update_at(&config_path, |cfg| {
                                                        cfg.toc_open = true;
                                                        cfg.sidebar_tab = config::SidebarTab::Files;
                                                        cfg.push_recent_file(&clean_entry);
                                                    })
                                                {
                                                    initial_cfg = updated;
                                                }
                                                if initial_fragment.is_none() {
                                                    initial_tab.scroll_y = initial_cfg
                                                        .get_scroll_position(&clean_entry)
                                                        .unwrap_or(0);
                                                }
                                            }
                                            Err(e) => {
                                                startup_notice = Some(AppDialogSpec::notice(
                                                    "error",
                                                    "Unable to Open File",
                                                    e.to_string(),
                                                    Some(clean_entry.display().to_string()),
                                                ));
                                            }
                                        }
                                    }
                                    _ => {
                                        startup_notice = Some(AppDialogSpec::notice(
                                            "warning",
                                            "Unable to Open File",
                                            "Skipped symbolic link or non-Markdown entry file.",
                                            Some(entry_file.display().to_string()),
                                        ));
                                    }
                                }
                            }
                            None => {
                                startup_notice = Some(AppDialogSpec::notice(
                                    "info",
                                    "No Markdown Files",
                                    "No Markdown files were found in this folder.",
                                    Some(clean.display().to_string()),
                                ));
                            }
                        }
                    }
                }
            },
            Ok(_) => match util::canonical_local_regular_file(&arg_path) {
                Ok(clean) if !protocol::is_markdown_path(&clean) => {
                    startup_notice = Some(AppDialogSpec::notice(
                        "warning",
                        "Unsupported File Type",
                        "Only Markdown files can be opened.",
                        Some(clean.display().to_string()),
                    ));
                }
                Ok(clean) => match storage::read_markdown_file_detailed(
                    &clean,
                    markdown::MAX_MARKDOWN_FILE_BYTES,
                ) {
                    Ok(loaded) => {
                        let rendered = markdown::render_markdown_with_options(
                            &loaded.text,
                            RenderOptions {
                                sourcepos: initial_cfg.view_mode != ViewMode::Read,
                                enable_wikilinks: initial_cfg.enable_wikilinks,
                            },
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
                            initial_tab.scroll_y =
                                initial_cfg.get_scroll_position(&clean).unwrap_or(0);
                        }
                    }
                    Err(e) => {
                        startup_notice = Some(AppDialogSpec::notice(
                            "error",
                            "Unable to Open File",
                            e.to_string(),
                            Some(clean.display().to_string()),
                        ));
                    }
                },
                Err(util::LocalFileError::UncBlocked(blocked)) => {
                    startup_notice = Some(make_unc_blocked_notice(&blocked));
                }
                Err(util::LocalFileError::SymlinkBlocked(p)) => {
                    startup_notice = Some(AppDialogSpec::notice(
                        "warning",
                        "Symbolic Link Blocked",
                        "For security, opening symbolic links or disallowed reparse points is blocked.",
                        Some(p.display().to_string()),
                    ));
                }
                Err(e) => {
                    startup_notice = Some(AppDialogSpec::notice(
                        "error",
                        "Unable to Open File",
                        format!("{e:?}"),
                        Some(arg_path.display().to_string()),
                    ));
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
            let Ok(clean) = util::canonical_local_regular_file(p) else {
                continue;
            };
            if !protocol::is_markdown_path(&clean) {
                continue;
            }
            let scroll = initial_cfg.get_scroll_position(&clean).unwrap_or(0);
            let tab = TabState::deferred_session(id_counter, clean, scroll, initial_cfg.view_mode);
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
            // Hydrate ONLY the active restored tab eagerly; inactive tabs hydrate lazily on switch.
            if let Some(active) = initial_tabs
                .iter_mut()
                .find(|t| t.id == initial_active_tab_id)
            {
                if let Some(clean) = active.current_file.clone() {
                    if let Ok(loaded) = storage::read_markdown_file_detailed(
                        &clean,
                        markdown::MAX_MARKDOWN_FILE_BYTES,
                    ) {
                        let rendered = markdown::render_markdown_with_options(
                            &loaded.text,
                            RenderOptions {
                                sourcepos: initial_cfg.view_mode != ViewMode::Read,
                                enable_wikilinks: initial_cfg.enable_wikilinks,
                            },
                        );
                        let doc_dir = clean.parent().map(Path::to_path_buf);
                        let git_root = protocol::find_git_root(&clean);
                        let keep_scroll = active.scroll_y;
                        active.apply_loaded_file(
                            clean.clone(),
                            doc_dir,
                            git_root,
                            loaded,
                            rendered,
                            initial_cfg.view_mode,
                        );
                        active.scroll_y = keep_scroll;
                    }
                }
            }
        }
    } else {
        initial_tabs.push(TabState::empty(1));
    }

    let initial_title = initial_tabs
        .iter()
        .find(|t| t.id == initial_active_tab_id)
        .map(|t| format_window_title(t, initial_cfg.title_bar_path))
        .unwrap_or_else(|| "CaelMark".to_string());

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
    let initial_localizer = i18n::load_builtin_localizer(&initial_cfg.language);
    let user_fonts = Arc::new(cael_core::fonts::UserFontStore::new());
    user_fonts.reload(
        &i18n::CAELMARK_META.fonts_dir(),
        &cael_core::app_meta::AppMeta::shared_fonts_dir(),
    );
    let shared = Arc::new(RwLock::new(SharedDocState {
        config: initial_cfg,
        system_dark,
        is_associated,
        tabs: initial_tabs,
        active_tab_id: initial_active_tab_id,
        next_tab_id,
        next_untitled_num: 1,
        doc_version: 1,
        nav_version: 1,
        preview_epoch: Arc::clone(&preview_epoch),
        latest_preview_seq: Arc::clone(&latest_preview_seq),
        localizer: initial_localizer,
        i18n_generation: 0,
        user_fonts,
    }));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let preview_worker = PreviewWorker::start(proxy.clone(), preview_epoch, latest_preview_seq);
    let bg_workers = BackgroundWorkers::new(proxy.clone());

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

    let (ephemeral_webview, webview_gpu_acceleration) = {
        let st = read_state(&shared);
        (
            st.config.ephemeral_webview,
            st.config.webview_gpu_acceleration,
        )
    };

    // Separate WebView2 User Data Folders per GPU acceleration setting, and isolate ephemeral
    // sessions into a per-process directory on Windows (and true in-memory context on Linux) so
    // multiple windows never race or delete each other's active profile files.
    let base_local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let ephemeral_dir_to_clean: Option<PathBuf>;
    let mut web_context = if ephemeral_webview {
        if cfg!(target_os = "windows") {
            let dir_name = format!(
                "WebView2{}-ephemeral-{}",
                if webview_gpu_acceleration { "-gpu" } else { "" },
                std::process::id()
            );
            let dir = base_local.join("Cael").join("CaelMark").join(dir_name);
            let _ = std::fs::create_dir_all(&dir);
            ephemeral_dir_to_clean = Some(dir.clone());
            WebContext::new(Some(dir))
        } else {
            ephemeral_dir_to_clean = None;
            // On Linux WebKitGTK, `with_incognito(true)` creates a true in-memory ephemeral
            // WebContext without needing an on-disk data directory.
            WebContext::new(None)
        }
    } else {
        ephemeral_dir_to_clean = None;
        let webview_dir_name = if cfg!(target_os = "windows") {
            if webview_gpu_acceleration {
                "WebView2-gpu"
            } else {
                "WebView2"
            }
        } else {
            "WebKit"
        };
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
        WebContext::new(Some(webview_data_dir))
    };
    let state_for_drop = Arc::clone(&shared);
    let ipc_origin_prefix = allowed_origin_prefix.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_background_color((init_bg.0, init_bg.1, init_bg.2, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_incognito(ephemeral_webview)
        .with_custom_protocol("mdapp".to_string(), move |_id, req| {
            server::handle_mdapp_request(&state_for_mdapp, &req)
        })
        .with_asynchronous_custom_protocol("mdfile".to_string(), move |_id, req, responder| {
            server::handle_mdfile_request_async(&state_for_mdfile, req, responder);
        })
        .with_navigation_handler(move |uri| uri.starts_with(&allowed_origin_prefix))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            let uri_str = req.uri().to_string();
            if uri_str.starts_with(&ipc_origin_prefix) || uri_str == protocol::MDAPP_ORIGIN {
                let _ = ipc_proxy.send_event(UserEvent::IpcMessage(req.into_body()));
            }
        })
        .with_drag_drop_handler(move |event| {
            let is_safe_local_dir = |p: &Path| {
                !protocol::is_unc_path_str(&p.to_string_lossy())
                    && !util::symlink_targets_unc(p)
                    && std::fs::symlink_metadata(p).is_ok_and(|m| {
                        !util::is_symlink_or_reparse_path(p, &m) && m.file_type().is_dir()
                    })
            };
            match event {
                DragDropEvent::Enter { paths, .. } => {
                    let in_editor =
                        read_state(&state_for_drop).active_tab().view_mode != ViewMode::Read;
                    let has_valid = paths.iter().any(|p| {
                        protocol::is_markdown_path(p)
                            || (in_editor
                                && !protocol::is_unc_path_str(&p.to_string_lossy())
                                && is_droppable_image_path(p))
                            || is_safe_local_dir(p)
                    });
                    if has_valid {
                        let _ = drop_proxy.send_event(UserEvent::DragHover(true));
                    }
                    true
                }
                DragDropEvent::Leave => {
                    let _ = drop_proxy.send_event(UserEvent::DragHover(false));
                    true
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = drop_proxy.send_event(UserEvent::DragHover(false));
                    let in_editor =
                        read_state(&state_for_drop).active_tab().view_mode != ViewMode::Read;
                    let md_paths: Vec<PathBuf> = paths
                        .iter()
                        .filter(|p| protocol::is_markdown_path(p))
                        .cloned()
                        .collect();
                    if !md_paths.is_empty() {
                        let _ = drop_proxy.send_event(UserEvent::FilesDropped(md_paths));
                    } else if in_editor
                        && paths.iter().any(|p| {
                            !protocol::is_unc_path_str(&p.to_string_lossy())
                                && is_droppable_image_path(p)
                        })
                    {
                        let imgs: Vec<PathBuf> = paths
                            .into_iter()
                            .filter(|p| {
                                !protocol::is_unc_path_str(&p.to_string_lossy())
                                    && is_droppable_image_path(p)
                            })
                            .collect();
                        if !imgs.is_empty() {
                            let _ = drop_proxy.send_event(UserEvent::ImageFilesDropped(imgs));
                        }
                    } else if let Some(dir) = paths.into_iter().find(|p| is_safe_local_dir(p)) {
                        let _ = drop_proxy.send_event(UserEvent::FolderDropped(dir));
                    }
                    true
                }
                _ => false,
            }
        })
        .with_url(&initial_url);

    #[cfg(target_os = "windows")]
    let webview = {
        let browser_args = build_webview2_browser_args(webview_gpu_acceleration);
        let wv = match builder
            .with_theme(initial_wry_theme)
            .with_additional_browser_args(&browser_args)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .build(&window)
        {
            Ok(wv) => wv,
            Err(err) => {
                eprintln!("Failed to initialize WebView2: {err}");
                return;
            }
        };
        tune_webview2_runtime(&wv);
        wv
    };

    #[cfg(not(target_os = "windows"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("get GTK vbox");
        match builder.build_gtk(vbox) {
            Ok(wv) => wv,
            Err(err) => {
                eprintln!("Failed to initialize WebKitGTK: {err}");
                return;
            }
        }
    };

    // Defer recent-file / scroll-history pruning off the critical cold-start path so slow or
    // disconnected mounts never delay first paint.
    {
        let prune_cfg_path = config_path.clone();
        let prune_shared = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("caelmark-prune-recent".to_string())
            .spawn(move || {
                cleanup_stale_ephemeral_profiles();
                let mut probe = read_state(&prune_shared).config.clone();
                let orig_recent: std::collections::HashSet<String> =
                    probe.recent_files.iter().cloned().collect();
                let orig_scroll: std::collections::HashSet<String> = probe
                    .scroll_positions
                    .iter()
                    .map(|e| e.path.clone())
                    .collect();
                if probe.prune_missing_recent_files() {
                    let kept_recent: std::collections::HashSet<String> =
                        probe.recent_files.into_iter().collect();
                    let kept_scroll: std::collections::HashSet<String> =
                        probe.scroll_positions.into_iter().map(|e| e.path).collect();
                    let removed_recent: std::collections::HashSet<String> =
                        orig_recent.difference(&kept_recent).cloned().collect();
                    let removed_scroll: std::collections::HashSet<String> =
                        orig_scroll.difference(&kept_scroll).cloned().collect();
                    if !removed_recent.is_empty() || !removed_scroll.is_empty() {
                        {
                            let mut st = write_state(&prune_shared);
                            st.config
                                .recent_files
                                .retain(|p| !removed_recent.contains(p));
                            st.config
                                .scroll_positions
                                .retain(|e| !removed_scroll.contains(&e.path));
                        }
                        config::schedule_update_at(&prune_cfg_path, |cfg| {
                            cfg.prune_missing_recent_files();
                        });
                    }
                }
            });
    }

    let mut window_shown = false;
    let mut last_logical_size: Option<(u32, u32)> = None;
    let mut last_phys_pos: Option<(i32, i32)> = None;
    let mut next_flush_token: u64 = 1;
    let mut pending_close_token: Option<u64> = None;
    let mut pending_external_actions: VecDeque<(u64, PendingExternalAction)> = VecDeque::new();
    let mut pending_dialog: Option<PendingDialogEntry> = None;
    let mut next_dialog_id: u64 = 1;
    let mut last_update_release_url: Option<String> = None;

    let mut webview = Some(webview);
    let mut web_context = Some(web_context);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        if let Event::LoopDestroyed = event {
            config::flush_pending_saves();
            drop(webview.take());
            drop(web_context.take());
            if let Some(ref dir) = ephemeral_dir_to_clean {
                // WebView2's child processes release directory locks asynchronously right
                // after the controller drops; retry briefly and rely on
                // `cleanup_stale_ephemeral_profiles()` for any rare leftover/crash recovery.
                for attempt in 0..4 {
                    if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
                        break;
                    }
                    if attempt < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            }
            return;
        }
        let Some(webview) = webview.as_ref() else {
            return;
        };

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
                // Avoid clobbering an active multi-tab CloseWindow dialog (including conflict
                // or lossy-UTF8 save follow-ups) on duplicate X/Alt+F4.
                let close_dialog_active = match pending_dialog.as_ref().map(|e| &e.kind) {
                    Some(PendingDialog::UnsavedChanges {
                        after: AfterDirtyPrompt::CloseWindow { .. },
                        ..
                    }) => true,
                    Some(
                        PendingDialog::ConfirmOverwriteConflict(cont)
                        | PendingDialog::ConfirmLossyUtf8(cont),
                    ) => matches!(
                        cont.after_save.as_deref(),
                        Some(AfterDirtyPrompt::CloseWindow { .. })
                    ),
                    _ => false,
                };
                if close_dialog_active {
                    window.set_focus();
                    return;
                }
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
                    save_exit_state(
                        &config_path,
                        &shared,
                        &window,
                        last_logical_size,
                        last_phys_pos,
                    );
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::CloseFallback(token)) => {
                if pending_close_token == Some(token) {
                    pending_close_token = None;
                    if confirm_all_dirty_tabs_for_close_fallback(
                        &shared,
                        &config_path,
                        &mut watcher,
                        &window,
                    ) {
                        window.set_visible(false);
                        save_exit_state(
                            &config_path,
                            &shared,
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
                    pending_external_actions.push_back((token, act));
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
                        webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        bg_workers: &bg_workers,
                        pending_close_token: &mut pending_close_token,
                        pending_external_actions: &mut pending_external_actions,
                        pending_dialog: &mut pending_dialog,
                        next_dialog_id: &mut next_dialog_id,
                        startup_notice: &mut startup_notice,
                        pending_startup_diff: &mut pending_startup_diff,
                        last_update_release_url: &last_update_release_url,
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
                    pending_external_actions.push_back((token, act));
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
                        webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        bg_workers: &bg_workers,
                        pending_close_token: &mut pending_close_token,
                        pending_external_actions: &mut pending_external_actions,
                        pending_dialog: &mut pending_dialog,
                        next_dialog_id: &mut next_dialog_id,
                        startup_notice: &mut startup_notice,
                        pending_startup_diff: &mut pending_startup_diff,
                        last_update_release_url: &last_update_release_url,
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
                        pending_external_actions.push_back((token, act));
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
                            webview,
                            hwnd,
                            proxy: &proxy,
                            pipe_name: &pipe_name,
                            pipe_listener_started: &mut pipe_listener_started,
                            force_new_window,
                            window_shown: &mut window_shown,
                            last_logical_size,
                            last_phys_pos,
                            preview_worker: &preview_worker,
                            bg_workers: &bg_workers,
                            pending_close_token: &mut pending_close_token,
                            pending_external_actions: &mut pending_external_actions,
                            pending_dialog: &mut pending_dialog,
                            next_dialog_id: &mut next_dialog_id,
                            startup_notice: &mut startup_notice,
                            pending_startup_diff: &mut pending_startup_diff,
                            last_update_release_url: &last_update_release_url,
                            control_flow,
                        };
                        execute_external_action(act, &mut ctx);
                    }
                }
            }
            Event::UserEvent(UserEvent::ActionFlushFallback(token)) => {
                let pending = pending_external_actions
                    .iter()
                    .position(|(t, _)| *t == token)
                    .and_then(|idx| pending_external_actions.remove(idx))
                    .map(|(_, act)| act);
                if let Some(act) = pending {
                    let mut ctx = IpcContext {
                        shared: &shared,
                        config_path: &config_path,
                        watcher: &mut watcher,
                        window: &window,
                        webview,
                        hwnd,
                        proxy: &proxy,
                        pipe_name: &pipe_name,
                        pipe_listener_started: &mut pipe_listener_started,
                        force_new_window,
                        window_shown: &mut window_shown,
                        last_logical_size,
                        last_phys_pos,
                        preview_worker: &preview_worker,
                        bg_workers: &bg_workers,
                        pending_close_token: &mut pending_close_token,
                        pending_external_actions: &mut pending_external_actions,
                        pending_dialog: &mut pending_dialog,
                        next_dialog_id: &mut next_dialog_id,
                        startup_notice: &mut startup_notice,
                        pending_startup_diff: &mut pending_startup_diff,
                        last_update_release_url: &last_update_release_url,
                        control_flow,
                    };
                    execute_external_action(act, &mut ctx);
                }
            }
            Event::UserEvent(UserEvent::UpdateCheckDone(result)) => {
                if let Some(ref url) = result.release_url {
                    last_update_release_url = Some(url.clone());
                }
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
                // Validate staleness under a brief read lock, serialize JSON outside any lock,
                // then commit the rendered document under a brief write lock.
                let file_bytes_opt = {
                    let st = read_state(&shared);
                    if st.preview_epoch.load(Ordering::Relaxed) != epoch
                        || st.latest_preview_seq.load(Ordering::Relaxed) != seq
                        || st.active_tab_id != tab_id
                    {
                        None
                    } else {
                        Some(st.active_tab().raw_markdown.len())
                    }
                };
                if let Some(file_bytes) = file_bytes_opt {
                    let payload = PreviewPatchPayload {
                        seq,
                        tab_id,
                        html_body: &doc.html_body,
                        toc: &doc.toc,
                        frontmatter: &doc.frontmatter,
                        has_math: doc.has_math,
                        has_mermaid: doc.has_mermaid,
                        remote_image_count: doc.remote_image_count,
                        word_count: doc.word_count,
                        reading_minutes: doc.reading_minutes,
                        file_bytes,
                        render_time_us: doc.render_time_us,
                    };
                    let json = template::safe_json_for_script_tag(&payload);
                    let committed = {
                        let mut st = write_state(&shared);
                        if st.preview_epoch.load(Ordering::Relaxed) == epoch
                            && st.latest_preview_seq.load(Ordering::Relaxed) == seq
                            && st.active_tab_id == tab_id
                        {
                            st.active_tab_mut().rendered = Some(doc);
                            true
                        } else {
                            false
                        }
                    };
                    if committed {
                        let _ = webview.evaluate_script(&format!(
                            "window.__caelmarkPreviewPatched && window.__caelmarkPreviewPatched({json});"
                        ));
                    }
                }
            }
            Event::UserEvent(UserEvent::MetricsReady(m)) => {
                let json = template::safe_json_for_script_tag(&m);
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkMetrics && window.__caelmarkMetrics({json});"
                ));
            }
            Event::UserEvent(UserEvent::WorkspaceSearchDone(seq, result)) => {
                let json = template::safe_json_for_script_tag(&serde_json::json!({
                    "seq": seq,
                    "result": result,
                }));
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkWorkspaceSearch && window.__caelmarkWorkspaceSearch({json});"
                ));
            }
            Event::UserEvent(UserEvent::BacklinksReady(ver, hits)) => {
                if read_state(&shared).doc_version == ver {
                    let json = template::safe_json_for_script_tag(&hits);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkBacklinks && window.__caelmarkBacklinks({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::AuditReady {
                request_id,
                doc_version,
                report,
            }) => {
                if read_state(&shared).doc_version == doc_version {
                    let json = template::safe_json_for_script_tag(&serde_json::json!({
                        "request_id": request_id,
                        "report": report,
                    }));
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkAuditResult && window.__caelmarkAuditResult({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::HtmlPasteConverted {
                seq,
                tab_id,
                doc_version,
                result,
            }) => {
                let matches = {
                    let st = read_state(&shared);
                    st.active_tab_id == tab_id && st.doc_version == doc_version
                };
                if matches {
                    let payload = match result {
                        Ok(markdown) => serde_json::json!({
                            "seq": seq,
                            "ok": true,
                            "markdown": markdown,
                        }),
                        Err(error) => serde_json::json!({
                            "seq": seq,
                            "ok": false,
                            "error": error,
                        }),
                    };
                    let json = template::safe_json_for_script_tag(&payload);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkHtmlPasteConverted && window.__caelmarkHtmlPasteConverted({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::CompletionTargetsReady(ver, targets)) => {
                if read_state(&shared).doc_version == ver {
                    let json = template::safe_json_for_script_tag(&serde_json::json!({
                        "doc_version": ver,
                        "files": targets.files,
                        "images": targets.images,
                    }));
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkCompletionTargets && window.__caelmarkCompletionTargets({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::FileHeadingsReady {
                seq,
                doc_version,
                target_path,
                headings,
            }) => {
                if read_state(&shared).doc_version == doc_version {
                    let json = template::safe_json_for_script_tag(&serde_json::json!({
                        "seq": seq,
                        "target_path": target_path,
                        "headings": headings,
                    }));
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkFileHeadings && window.__caelmarkFileHeadings({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::DiffReady(ver, payload)) => {
                let matches = {
                    let st = read_state(&shared);
                    st.doc_version == ver && st.active_tab_id == payload.tab_id
                };
                if matches {
                    let json = template::safe_json_for_script_tag(&payload);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkDiffResult && window.__caelmarkDiffResult({json});"
                    ));
                }
            }
            Event::UserEvent(UserEvent::HtmlExportDone(result)) => match result {
                Ok(msg) => {
                    let json = template::safe_json_for_script_tag(&msg);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkToast && window.__caelmarkToast({json});"
                    ));
                }
                Err(err_desc) => {
                    show_app_notice(webview, "error", "Export Failed", err_desc, None);
                }
            },
            Event::UserEvent(UserEvent::ExportedFileSaved(result)) => match result {
                Ok(msg) => {
                    let json = template::safe_json_for_script_tag(&msg);
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkToast && window.__caelmarkToast({json});"
                    ));
                }
                Err((err_desc, save_path)) => {
                    show_app_notice(
                        webview,
                        "error",
                        "Export Failed",
                        err_desc,
                        Some(save_path.display().to_string()),
                    );
                }
            },
            Event::UserEvent(UserEvent::FontsListed(list)) => {
                let json = template::safe_json_for_script_tag(&list);
                let _ = webview.evaluate_script(&format!(
                    "window.__caelmarkFonts && window.__caelmarkFonts({json});"
                ));
            }
            Event::UserEvent(UserEvent::PastedImageSaved {
                tab_id,
                doc_version,
                result,
            }) => {
                let still_active = {
                    let st = read_state(&shared);
                    st.active_tab_id == tab_id && st.doc_version == doc_version
                };
                if still_active {
                    match result {
                        Ok(rel_path) => {
                            let json = template::safe_json_for_script_tag(&rel_path);
                            let _ = webview.evaluate_script(&format!(
                                "window.__caelmarkInsertImage && window.__caelmarkInsertImage({json});"
                            ));
                        }
                        Err(msg) => {
                            let json = template::safe_json_for_script_tag(&msg);
                            let _ = webview.evaluate_script(&format!(
                                "window.__caelmarkToast && window.__caelmarkToast({json});"
                            ));
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::DroppedImagesSaved {
                tab_id,
                doc_version,
                saved,
                skipped,
                last_err,
            }) => {
                let still_active = {
                    let st = read_state(&shared);
                    st.active_tab_id == tab_id && st.doc_version == doc_version
                };
                if still_active {
                    if !saved.is_empty() {
                        let json = template::safe_json_for_script_tag(&saved);
                        let _ = webview.evaluate_script(&format!(
                            "window.__caelmarkInsertImages && window.__caelmarkInsertImages({json}, {skipped});"
                        ));
                    } else if let Some(err) = last_err {
                        let msg = template::safe_json_for_script_tag(&format!(
                            "Image drop failed: {err}"
                        ));
                        let _ = webview.evaluate_script(&format!(
                            "window.__caelmarkToast && window.__caelmarkToast({msg});"
                        ));
                    } else {
                        let _ = webview.evaluate_script(
                            "window.__caelmarkToast && window.__caelmarkToast(\"Dropped image is blocked, missing, a symlink, or exceeds 15 MB.\");",
                        );
                    }
                }
            }
            Event::UserEvent(UserEvent::MdfileImageSaved(Err((msg, save_path)))) => {
                show_app_notice(
                    webview,
                    "error",
                    "Save Image Failed",
                    msg,
                    Some(save_path.display().to_string()),
                );
            }
            Event::UserEvent(UserEvent::MdfileImageSaved(Ok(()))) => {}
            Event::UserEvent(UserEvent::DiskReloadReady {
                path,
                force_full,
                outcome,
            }) => match outcome {
                DiskReloadWorkerOutcome::ReadFailed(err) => {
                    if force_full {
                        show_app_notice(
                            webview,
                            "error",
                            "Unable to Reload File",
                            err,
                            Some(path.display().to_string()),
                        );
                    }
                }
                DiskReloadWorkerOutcome::Unchanged => {}
                DiskReloadWorkerOutcome::Conflict => {
                    let mut st = write_state(&shared);
                    let still_matches = st
                        .active_tab()
                        .current_file
                        .as_ref()
                        .is_some_and(|cur| util::paths_equal(cur, &path));
                    if still_matches && st.active_tab().dirty {
                        st.active_tab_mut().external_conflict = true;
                        drop(st);
                        let _ = webview.evaluate_script(
                            "window.__caelmarkExternalConflict && window.__caelmarkExternalConflict(true);",
                        );
                    }
                }
                DiskReloadWorkerOutcome::Rendered { loaded, doc } => {
                    commit_disk_reload(&shared, &window, webview, &path, force_full, loaded, doc);
                }
            },
            Event::UserEvent(UserEvent::ImageFilesDropped(img_paths)) => {
                let (tab_id, doc_version, doc_path_opt, assets_folder) = {
                    let st = read_state(&shared);
                    (
                        st.active_tab_id,
                        st.doc_version,
                        st.active_tab().current_file.clone(),
                        st.config.image_assets_folder.clone(),
                    )
                };
                if let Some(doc_path) = doc_path_opt {
                    bg_workers.submit_save_dropped_images(
                        tab_id,
                        doc_version,
                        doc_path,
                        assets_folder,
                        img_paths,
                    );
                } else {
                    let _ = webview.evaluate_script(
                        "window.__caelmarkToast && window.__caelmarkToast(\"Save this document first before dropping images.\");",
                    );
                }
            }
            Event::UserEvent(UserEvent::FolderScanDone(clean_dir, entry_file)) => {
                finish_open_workspace_folder(
                    &shared,
                    &config_path,
                    &mut watcher,
                    &window,
                    webview,
                    clean_dir,
                    entry_file,
                );
            }
            Event::UserEvent(UserEvent::FileChanged(changed_path)) => {
                let clean_changed = util::strip_verbatim(&changed_path);
                let job_opt = {
                    let st = read_state(&shared);
                    let tab = st.active_tab();
                    if tab
                        .current_file
                        .as_ref()
                        .is_some_and(|cur| util::paths_equal(cur, &clean_changed))
                    {
                        Some(DiskReloadJob {
                            path: clean_changed,
                            force_full: false,
                            in_editor: tab.view_mode != ViewMode::Read,
                            enable_wikilinks: st.config.enable_wikilinks,
                            last_fp: tab.last_disk_fingerprint,
                            dirty: tab.dirty,
                        })
                    } else {
                        None
                    }
                };
                if let Some(job) = job_opt {
                    bg_workers.submit_disk_reload(job);
                }
            }
            Event::UserEvent(UserEvent::IpcMessage(msg)) => {
                let mut ctx = IpcContext {
                    shared: &shared,
                    config_path: &config_path,
                    watcher: &mut watcher,
                    window: &window,
                    webview,
                    hwnd,
                    proxy: &proxy,
                    pipe_name: &pipe_name,
                    pipe_listener_started: &mut pipe_listener_started,
                    force_new_window,
                    window_shown: &mut window_shown,
                    last_logical_size,
                    last_phys_pos,
                    preview_worker: &preview_worker,
                    bg_workers: &bg_workers,
                    pending_close_token: &mut pending_close_token,
                    pending_external_actions: &mut pending_external_actions,
                    pending_dialog: &mut pending_dialog,
                    next_dialog_id: &mut next_dialog_id,
                    startup_notice: &mut startup_notice,
                    pending_startup_diff: &mut pending_startup_diff,
                    last_update_release_url: &last_update_release_url,
                    control_flow,
                };
                handle_ipc_message(&msg, &mut ctx);
            }
            _ => {}
        }
    });
}

#[cfg(any(target_os = "windows", test))]
fn build_webview2_browser_args(gpu_acceleration: bool) -> String {
    let mut args = String::from(
        "--disable-background-networking \
         --disable-component-update \
         --disable-domain-reliability \
         --disable-extensions \
         --disable-sync \
         --disable-speech-api \
         --disable-speech-synthesis-api \
         --disable-breakpad \
         --disable-crash-reporter \
         --disable-gpu-shader-disk-cache \
         --disk-cache-size=1 \
         --media-cache-size=1 \
         --renderer-process-limit=1 \
         --disable-features=SpareRendererForSitePerProcess,Translate,OptimizationHints,AutofillServerCommunication,MediaRouter,DialMediaRouteProvider,msEdgeLLM,msEdgeShoppingAssistant,msEdgeCollections,msEdgeSidebarV2,msSmartScreenProtection",
    );
    if !gpu_acceleration {
        args.push_str(" --disable-gpu --disable-gpu-compositing");
    }
    args
}

#[cfg(target_os = "windows")]
fn tune_webview2_runtime(webview: &wry::WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings4, ICoreWebView2Settings5, ICoreWebView2Settings6, ICoreWebView2_19,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let controller = webview.controller();
    let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
        return;
    };
    if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
        unsafe {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
    }
    if let Ok(settings) = unsafe { core.Settings() } {
        unsafe {
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
        }
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            unsafe {
                let _ = s4.SetIsGeneralAutofillEnabled(false);
                let _ = s4.SetIsPasswordAutosaveEnabled(false);
            }
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            unsafe {
                let _ = s5.SetIsPinchZoomEnabled(false);
            }
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            unsafe {
                let _ = s6.SetIsSwipeNavigationEnabled(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn test_cli_fragment_cannot_inject_register_or_unregister() {
        let p1 = parse_cli_args(os(&[
            "--new-window",
            "--fragment",
            "--register",
            "README.md",
        ]));
        assert_eq!(p1.action, None);
        assert!(p1.new_window);
        assert_eq!(p1.fragment.as_deref(), Some("--register"));
        assert_eq!(p1.file, Some(PathBuf::from("README.md")));

        let p2 = parse_cli_args(os(&[
            "--new-window",
            "--fragment=--unregister",
            "--",
            "--weird-file.md",
        ]));
        assert_eq!(p2.action, None);
        assert!(p2.new_window);
        assert_eq!(p2.fragment.as_deref(), Some("--unregister"));
        assert_eq!(p2.file, Some(PathBuf::from("--weird-file.md")));

        let p3 = parse_cli_args(os(&["--register"]));
        assert_eq!(p3.action, Some(CliAction::Register));
    }

    #[test]
    fn test_webview2_browser_args_respect_gpu_toggle() {
        let low_mem = build_webview2_browser_args(false);
        assert!(low_mem.contains("SpareRendererForSitePerProcess"));
        assert!(!low_mem.contains("--max-old-space-size=64"));
        assert!(low_mem.contains("--disable-gpu"));
        assert!(low_mem.contains("--disable-gpu-compositing"));

        let gpu_on = build_webview2_browser_args(true);
        assert!(gpu_on.contains("SpareRendererForSitePerProcess"));
        assert!(!gpu_on.contains("--disable-gpu "));
        assert!(!gpu_on.contains("--disable-gpu-compositing"));
    }

    #[test]
    fn test_cli_export_html_args_and_execution() {
        let dir = tempfile::TempDir::new().unwrap();
        let md_path = dir.path().join("sample.md");
        let img_path = dir.path().join("dot.png");
        let out_path = dir.path().join("sample.html");
        std::fs::write(&img_path, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        std::fs::write(&md_path, "# Export Test\n\n![dot](dot.png)\n").unwrap();

        let parsed = parse_cli_args(os(&[
            "--export-html",
            md_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--inline-images",
            "--dark",
            "--offline",
            "--theme",
            "nord",
        ]));
        let exp = parsed.export_html.expect("export_html args parsed");
        assert!(exp.inline_images);
        assert_eq!(exp.dark, Some(true));
        assert!(exp.offline);
        assert_eq!(exp.theme.as_deref(), Some("nord"));

        let cfg = config::AppConfig {
            language: "ar".to_string(),
            ..config::AppConfig::default()
        };
        run_cli_export_html(&exp, &cfg).expect("headless export should succeed");
        let html = std::fs::read_to_string(&out_path).unwrap();
        assert!(html.contains("<html lang=\"en\" data-theme=\"dark\">"));
        let html_start = html.find("<html").expect("html opening tag");
        let html_tag_end = html[html_start..].find('>').expect("html tag end");
        let html_tag = &html[html_start..html_start + html_tag_end + 1];
        assert!(!html_tag.contains("dir=\"rtl\""));
        assert!(html.contains("data:image/png;base64,"));
        assert!(html.contains("img-src data:;"));
    }

    #[test]
    fn test_cli_diff_args_parsing() {
        let parsed = parse_cli_args(os(&["--diff", "old.md", "new.md"]));
        assert_eq!(
            parsed.diff_files,
            Some((PathBuf::from("old.md"), PathBuf::from("new.md")))
        );
        assert_eq!(parsed.file, None);

        let missing = parse_cli_args(os(&["--diff", "only_one.md"]));
        assert_eq!(missing.diff_files, None);
    }

    #[test]
    fn test_cli_export_pdf_args_and_output_validation() {
        let parsed = parse_cli_args(os(&[
            "--export-pdf",
            "doc.md",
            "-o",
            "out.pdf",
            "--theme",
            "nord",
            "--light",
            "--offline",
            "--force-light",
            "--margins",
            "narrow",
        ]));
        let pdf = parsed.export_pdf.expect("export_pdf parsed");
        assert_eq!(pdf.input, PathBuf::from("doc.md"));
        assert_eq!(pdf.output, PathBuf::from("out.pdf"));
        assert_eq!(pdf.theme.as_deref(), Some("nord"));
        assert_eq!(pdf.dark, Some(false));
        assert!(pdf.offline);
        assert!(pdf.force_light);
        assert_eq!(pdf.margins, Some(config::PrintMargins::Compact));

        assert!(validate_pdf_output_path(Path::new(r"\\server\share\out.pdf")).is_err());
        assert!(validate_pdf_output_path(Path::new("out.exe")).is_err());
        assert!(validate_pdf_output_path(Path::new("out.txt")).is_err());
    }

    #[test]
    fn test_cli_help_and_version_short_circuit_later_actions() {
        let p_help = parse_cli_args(os(&["--help", "--register"]));
        assert_eq!(p_help.action, Some(CliAction::Help));

        let p_help_short = parse_cli_args(os(&["-h", "--unregister"]));
        assert_eq!(p_help_short.action, Some(CliAction::Help));

        let p_ver = parse_cli_args(os(&["--version", "--unregister"]));
        assert_eq!(p_ver.action, Some(CliAction::Version));

        let p_ver_short = parse_cli_args(os(&["-V", "--register"]));
        assert_eq!(p_ver_short.action, Some(CliAction::Version));
    }
}
