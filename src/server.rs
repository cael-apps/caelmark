use crate::app_state::{read_state, SharedDocState};
use caelmark::assets;
use caelmark::markdown;
use caelmark::protocol::{self, ProtocolError};
use caelmark::template::{self, DocumentPageContext, EmptyPageContext};
use caelmark::themes;
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use wry::http::{Request, Response, StatusCode};
use wry::RequestAsyncResponder;

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let q = query?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode_str(v).decode_utf8_lossy().into_owned());
            }
        }
    }
    None
}

fn build_http_response(
    status: StatusCode,
    content_type: &str,
    body: Cow<'static, [u8]>,
    csp: Option<&str>,
    nosniff: bool,
    cache_static: bool,
) -> Response<Cow<'static, [u8]>> {
    let cache_ctrl = if cache_static {
        "public, max-age=3600"
    } else {
        "no-store"
    };
    let mut builder = Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", cache_ctrl)
        .header("Referrer-Policy", "no-referrer");
    if let Some(c) = csp {
        builder = builder.header("Content-Security-Policy", c);
    }
    if nosniff {
        builder = builder.header("X-Content-Type-Options", "nosniff");
    }
    builder.body(body).unwrap_or_else(|_| {
        Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Cow::Borrowed(b"Internal error" as &[u8]))
            .unwrap()
    })
}

fn commit_or_fallback_i18n_locked(
    st: &mut SharedDocState,
    loaded_lang: &str,
    captured_gen: u64,
    localizer: cael_core::i18n::Localizer,
    i18n_payload: cael_core::i18n::I18nBootPayload,
) -> (cael_core::i18n::Localizer, cael_core::i18n::I18nBootPayload) {
    // Guard against stale in-flight renders overwriting concurrent `set_language` or
    // `reload_locales` updates (including A -> B -> A language transitions).
    if st.i18n_generation == captured_gen && st.config.language == loaded_lang {
        st.localizer = localizer.clone();
        (localizer, i18n_payload)
    } else {
        let active_loc = st.localizer.clone();
        let fallback_payload = cael_core::i18n::I18nBootPayload {
            config_language: cael_core::i18n::sanitize_config_language(&st.config.language),
            active_locale: active_loc.active_locale().to_string(),
            system_locale: i18n_payload.system_locale,
            dir: active_loc.dir(),
            available_locales: i18n_payload.available_locales,
            strings: active_loc.strings().clone(),
            locales_dir_display: i18n_payload.locales_dir_display,
            shared_locales_dir_display: i18n_payload.shared_locales_dir_display,
            load_warnings: Vec::new(),
        };
        (active_loc, fallback_payload)
    }
}

fn render_page_with_state(
    st: &SharedDocState,
    available_themes: &[themes::ThemeInfo],
    theme_warnings: &[themes::ThemeWarning],
    localizer: &cael_core::i18n::Localizer,
    i18n_payload: &cael_core::i18n::I18nBootPayload,
) -> template::RenderedPage {
    let tab = st.active_tab();
    let tabs = st.tab_summaries();
    match (&tab.rendered, tab.current_file.is_some() || tab.is_untitled) {
        (Some(doc), true) => {
            let file_name = tab.display_title();
            template::render_document_page(&DocumentPageContext {
                doc,
                raw_markdown: &tab.raw_markdown,
                file_path: tab.current_file.as_deref(),
                file_name: &file_name,
                is_untitled: tab.is_untitled,
                dirty: tab.dirty,
                view_mode: tab.view_mode,
                external_conflict: tab.external_conflict,
                allow_remote_images_once: tab.allow_remote_images_once,
                line_ending: tab.line_ending,
                has_bom: tab.has_bom,
                editor_scroll_top: tab.editor_scroll_top,
                editor_sel_start: tab.editor_sel_start,
                editor_sel_end: tab.editor_sel_end,
                config: &st.config,
                system_dark: st.system_dark,
                can_back: tab.history.can_back(),
                can_forward: tab.history.can_forward(),
                is_associated: st.is_associated,
                tabs: &tabs,
                themes: available_themes,
                theme_warnings,
                localizer,
                i18n: i18n_payload,
                user_fonts: &st.user_fonts.snapshot(),
            })
        }
        _ => template::render_empty_state_page(&EmptyPageContext {
            config: &st.config,
            system_dark: st.system_dark,
            is_associated: st.is_associated,
            tabs: &tabs,
            themes: available_themes,
            theme_warnings,
            localizer,
            i18n: i18n_payload,
            user_fonts: &st.user_fonts.snapshot(),
        }),
    }
}

pub fn handle_mdapp_request(
    state: &Arc<RwLock<SharedDocState>>,
    req: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    if path == "/doc" || path == "/" {
        let theme_catalog = themes::load_themes();
        let is_pdf_export = query_param(req.uri().query(), "export_pdf").as_deref() == Some("1");
        let page = if is_pdf_export {
            // Keep `--export-pdf` deterministic English without reading user drop-in catalogs.
            let empty = std::collections::BTreeMap::new();
            let loc = caelmark::i18n::load_builtin_localizer(cael_core::i18n::DEFAULT_LOCALE);
            let payload = cael_core::i18n::build_boot_payload(
                &caelmark::i18n::CAELMARK_META,
                cael_core::i18n::DEFAULT_LOCALE,
                cael_core::i18n::DEFAULT_LOCALE,
                caelmark::i18n::BUILTIN_APP_LOCALES,
                cael_core::i18n::BUILTIN_COMMON_LOCALES,
                &empty,
                &empty,
                Vec::new(),
            );
            let st = read_state(state);
            render_page_with_state(&st, &theme_catalog.themes, &[], &loc, &payload)
        } else {
            let (cfg_language, captured_gen) = {
                let st = read_state(state);
                (st.config.language.clone(), st.i18n_generation)
            };
            // Load runtime i18n (including drop-in catalogs) strictly on HTML page renders
            // and outside the SharedDocState lock so disk I/O never blocks concurrent readers.
            let (loc, payload) = caelmark::i18n::load_runtime_i18n(&cfg_language);
            let mut st = crate::app_state::write_state(state);
            let (render_loc, render_payload) =
                commit_or_fallback_i18n_locked(&mut st, &cfg_language, captured_gen, loc, payload);
            render_page_with_state(
                &st,
                &theme_catalog.themes,
                &theme_catalog.warnings,
                &render_loc,
                &render_payload,
            )
        };
        return build_http_response(
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Owned(page.html.into_bytes()),
            Some(&page.csp),
            true,
            false,
        );
    }

    if path == "/theme.css" {
        let (cfg_theme, accent_light, accent_dark) = {
            let st = read_state(state);
            (
                st.config.color_theme.clone(),
                st.config.accent_light.clone(),
                st.config.accent_dark.clone(),
            )
        };
        let theme_id = query_param(req.uri().query(), "id").unwrap_or(cfg_theme);
        let base_css = themes::resolve_theme_css(&theme_id);
        let css = themes::compose_theme_with_accent_css(&base_css, &accent_light, &accent_dark);
        return build_http_response(
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Owned(css.into_bytes()),
            None,
            true,
            false,
        );
    }

    if path == "/custom.css" {
        let css = themes::load_custom_css();
        return build_http_response(
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Owned(css.into_bytes()),
            None,
            true,
            false,
        );
    }

    if path == "/syntax.css" {
        return build_http_response(
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Borrowed(markdown::syntax_theme_css().as_bytes()),
            None,
            true,
            true,
        );
    }

    if let Some(id) = path.strip_prefix(cael_core::fonts::USER_FONT_ROUTE_PREFIX) {
        if cael_core::fonts::is_valid_user_font_id(id) {
            let store = Arc::clone(&read_state(state).user_fonts);
            if let Some((bytes, mime)) = store.get_asset(id) {
                return build_http_response(
                    StatusCode::OK,
                    mime,
                    Cow::Owned(bytes.to_vec()),
                    None,
                    true,
                    false,
                );
            }
        }
        return build_http_response(
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Not Found"),
            None,
            true,
            false,
        );
    }

    if let Some(asset) = assets::get_asset(path) {
        let cache_static = path.starts_with("/vendor/")
            || path.starts_with("/cael/")
            || path == "/viewer.css"
            || path == "/viewer.js"
            || path == "/icon-128.png";
        return build_http_response(
            StatusCode::OK,
            asset.mime,
            asset.bytes,
            None,
            true,
            cache_static,
        );
    }

    build_http_response(
        StatusCode::NOT_FOUND,
        "text/plain; charset=utf-8",
        Cow::Borrowed(b"Not Found"),
        None,
        true,
        false,
    )
}

fn if_none_match_matches(header: &str, etag: &str) -> bool {
    let trimmed = header.trim();
    if trimmed == "*" {
        return true;
    }
    trimmed.split(',').any(|raw| {
        let token = raw.trim();
        let candidate = token.strip_prefix("W/").unwrap_or(token).trim();
        candidate == etag
    })
}

struct MdfileJob {
    ephemeral_webview: bool,
    doc_dir: PathBuf,
    git_root: Option<PathBuf>,
    uri_path: String,
    if_none_match: Option<String>,
    responder: RequestAsyncResponder,
}

struct MdfilePool {
    queue: Arc<(Mutex<VecDeque<MdfileJob>>, Condvar)>,
}

impl MdfilePool {
    fn new(threads: usize) -> Self {
        let queue = Arc::new((Mutex::new(VecDeque::<MdfileJob>::new()), Condvar::new()));
        for i in 0..threads {
            let q = Arc::clone(&queue);
            let _ = std::thread::Builder::new()
                .name(format!("caelmark-mdfile-{i}"))
                .spawn(move || loop {
                    let job = {
                        let (lock, cv) = &*q;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.is_empty() {
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        guard.pop_front()
                    };
                    if let Some(j) = job {
                        let resp = serve_mdfile_from_disk(
                            j.ephemeral_webview,
                            &j.doc_dir,
                            j.git_root.as_deref(),
                            &j.uri_path,
                            j.if_none_match.as_deref(),
                        );
                        j.responder.respond(resp);
                    }
                });
        }
        Self { queue }
    }

    fn submit(&self, job: MdfileJob) {
        const MAX_MDFILE_QUEUE: usize = 128;
        let (lock, cv) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_MDFILE_QUEUE {
            drop(guard);
            job.responder.respond(build_http_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "text/plain; charset=utf-8",
                Cow::Borrowed(b"Too many pending media requests"),
                Some("default-src 'none'"),
                true,
                false,
            ));
            return;
        }
        guard.push_back(job);
        cv.notify_one();
    }
}

fn mdfile_pool() -> &'static MdfilePool {
    static POOL: OnceLock<MdfilePool> = OnceLock::new();
    POOL.get_or_init(|| MdfilePool::new(4))
}

fn serve_mdfile_from_disk(
    ephemeral_webview: bool,
    doc_dir: &std::path::Path,
    git_root: Option<&std::path::Path>,
    uri_path: &str,
    if_none_match: Option<&str>,
) -> Response<Cow<'static, [u8]>> {
    match protocol::resolve_mdfile_meta(uri_path, doc_dir, git_root) {
        Ok(meta) => {
            if meta.len > protocol::MAX_MDFILE_BYTES {
                return build_http_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "text/plain; charset=utf-8",
                    Cow::Borrowed(b"Payload Too Large"),
                    Some("default-src 'none'"),
                    true,
                    false,
                );
            }
            if !ephemeral_webview
                && if_none_match.is_some_and(|hdr| if_none_match_matches(hdr, &meta.etag))
            {
                return Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header("ETag", &meta.etag)
                    .header("Cache-Control", "private, no-cache")
                    .header("Referrer-Policy", "no-referrer")
                    .header("X-Content-Type-Options", "nosniff")
                    .body(Cow::Borrowed(b"" as &[u8]))
                    .unwrap_or_else(|_| {
                        build_http_response(
                            StatusCode::NOT_MODIFIED,
                            meta.mime,
                            Cow::Borrowed(b""),
                            None,
                            true,
                            false,
                        )
                    });
            }
            match protocol::read_resolved_mdfile(&meta, protocol::MAX_MDFILE_BYTES) {
                Ok(media) => {
                    let mut builder = Response::builder()
                        .status(StatusCode::OK)
                        .header("Content-Type", media.mime)
                        .header("Referrer-Policy", "no-referrer")
                        .header(
                            "Content-Security-Policy",
                            "default-src 'none'; style-src 'unsafe-inline'",
                        )
                        .header("X-Content-Type-Options", "nosniff");
                    if ephemeral_webview {
                        builder = builder.header("Cache-Control", "no-store");
                    } else {
                        builder = builder
                            .header("ETag", &meta.etag)
                            .header("Cache-Control", "private, no-cache");
                    }
                    builder.body(Cow::Owned(media.bytes)).unwrap_or_else(|_| {
                        build_http_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "text/plain; charset=utf-8",
                            Cow::Borrowed(b"Internal error"),
                            Some("default-src 'none'"),
                            true,
                            false,
                        )
                    })
                }
                Err(ProtocolError::PayloadTooLarge) => build_http_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "text/plain; charset=utf-8",
                    Cow::Borrowed(b"Payload Too Large"),
                    Some("default-src 'none'"),
                    true,
                    false,
                ),
                Err(_) => build_http_response(
                    StatusCode::NOT_FOUND,
                    "text/plain; charset=utf-8",
                    Cow::Borrowed(b"Not Found"),
                    Some("default-src 'none'"),
                    true,
                    false,
                ),
            }
        }
        Err(ProtocolError::Forbidden) => build_http_response(
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Forbidden"),
            Some("default-src 'none'"),
            true,
            false,
        ),
        Err(ProtocolError::PayloadTooLarge) => build_http_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Payload Too Large"),
            Some("default-src 'none'"),
            true,
            false,
        ),
        Err(ProtocolError::NotFound) | Err(ProtocolError::Io(_)) => build_http_response(
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Not Found"),
            Some("default-src 'none'"),
            true,
            false,
        ),
    }
}

/// Handles `mdfile://` asynchronously off the UI thread: snapshots `(doc_dir, git_root)` under
/// a brief read lock, releases the lock immediately, and dispatches disk I/O to a lazy 4-thread pool.
pub fn handle_mdfile_request_async(
    state: &Arc<RwLock<SharedDocState>>,
    req: Request<Vec<u8>>,
    responder: RequestAsyncResponder,
) {
    let ctx = {
        let st = read_state(state);
        let tab = st.active_tab();
        tab.doc_dir
            .clone()
            .map(|doc_dir| (st.config.ephemeral_webview, doc_dir, tab.git_root.clone()))
    };
    let Some((ephemeral_webview, doc_dir, git_root)) = ctx else {
        responder.respond(build_http_response(
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"No active document"),
            Some("default-src 'none'"),
            true,
            false,
        ));
        return;
    };
    let uri_path = req.uri().path().to_string();
    let if_none_match = req
        .headers()
        .get("if-none-match")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());
    mdfile_pool().submit(MdfileJob {
        ephemeral_webview,
        doc_dir,
        git_root,
        uri_path,
        if_none_match,
        responder,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_if_none_match_weak_and_list_matching() {
        let etag = "\"0123456789abcdef-10-20\"";
        assert!(if_none_match_matches(etag, etag));
        assert!(if_none_match_matches("*", etag));
        assert!(if_none_match_matches("W/\"0123456789abcdef-10-20\"", etag));
        assert!(if_none_match_matches(
            "\"other\", W/\"0123456789abcdef-10-20\", \"third\"",
            etag
        ));
        assert!(!if_none_match_matches("\"other\", \"third\"", etag));
    }

    #[test]
    fn test_pdf_export_request_does_not_downgrade_shared_localizer() {
        let cfg = caelmark::config::AppConfig {
            language: "ar".to_string(),
            ..caelmark::config::AppConfig::default()
        };
        let shared = Arc::new(RwLock::new(SharedDocState {
            config: cfg,
            system_dark: false,
            is_associated: false,
            tabs: vec![crate::app_state::TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            latest_preview_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            localizer: caelmark::i18n::load_builtin_localizer("ar"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        }));
        let req = Request::builder()
            .uri("http://mdapp.localhost/doc?export_pdf=1")
            .body(Vec::new())
            .unwrap();
        let resp = handle_mdapp_request(&shared, &req);
        assert_eq!(resp.status(), StatusCode::OK);
        let html = std::str::from_utf8(resp.body()).unwrap();
        assert!(html.contains("lang=\"en-US\" dir=\"ltr\""));
        assert_eq!(read_state(&shared).localizer.active_locale(), "ar");
    }

    #[test]
    fn test_stale_i18n_generation_does_not_overwrite_localizer() {
        let mut st = SharedDocState {
            config: caelmark::config::AppConfig {
                language: "ar".to_string(),
                ..caelmark::config::AppConfig::default()
            },
            system_dark: false,
            is_associated: false,
            tabs: vec![crate::app_state::TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            latest_preview_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            localizer: caelmark::i18n::load_builtin_localizer("ar"),
            i18n_generation: 2,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };
        let empty = std::collections::BTreeMap::new();
        let stale_loc = caelmark::i18n::load_builtin_localizer("en-US");
        let stale_payload = cael_core::i18n::build_boot_payload(
            &caelmark::i18n::CAELMARK_META,
            "en-US",
            "en-US",
            caelmark::i18n::BUILTIN_APP_LOCALES,
            cael_core::i18n::BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
            Vec::new(),
        );
        // Even if loaded_lang matches current config ("ar"), stale generation must not overwrite.
        let (render_loc, render_payload) = commit_or_fallback_i18n_locked(
            &mut st,
            "ar",
            1,
            stale_loc.clone(),
            stale_payload.clone(),
        );
        assert_eq!(st.localizer.active_locale(), "ar");
        assert_eq!(render_loc.active_locale(), "ar");
        assert_eq!(render_payload.active_locale, "ar");
        assert_eq!(render_payload.config_language, "ar");
        assert_eq!(render_payload.dir, cael_core::i18n::TextDir::Rtl);
        assert!(render_payload.load_warnings.is_empty());

        // Matching generation and language commits normally.
        let fresh_loc = caelmark::i18n::load_builtin_localizer("uk");
        let fresh_payload = cael_core::i18n::build_boot_payload(
            &caelmark::i18n::CAELMARK_META,
            "uk",
            "en-US",
            caelmark::i18n::BUILTIN_APP_LOCALES,
            cael_core::i18n::BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
            Vec::new(),
        );
        st.config.language = "uk".to_string();
        let (render_loc2, render_payload2) =
            commit_or_fallback_i18n_locked(&mut st, "uk", 2, fresh_loc, fresh_payload);
        assert_eq!(st.localizer.active_locale(), "uk");
        assert_eq!(render_loc2.active_locale(), "uk");
        assert_eq!(render_payload2.active_locale, "uk");
    }

    #[test]
    fn test_mdapp_serves_bundled_and_opaque_user_fonts() {
        let tmp = tempfile::tempdir().unwrap();
        let shared_dir = tmp.path().join("Cael").join("fonts");
        let app_dir = tmp.path().join("Cael").join("CaelMark").join("fonts");
        std::fs::create_dir_all(&shared_dir).unwrap();
        std::fs::create_dir_all(&app_dir).unwrap();
        let mut fake = vec![0u8; 64];
        fake[0..4].copy_from_slice(b"wOF2");
        std::fs::write(app_dir.join("MyFace-Regular.woff2"), &fake).unwrap();

        let store = Arc::new(cael_core::fonts::UserFontStore::new());
        let payload = store.reload(&app_dir, &shared_dir);
        let id = payload.faces[0].id.clone();

        let shared = Arc::new(RwLock::new(SharedDocState {
            config: caelmark::config::AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![crate::app_state::TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            latest_preview_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            localizer: caelmark::i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::clone(&store),
        }));

        let bundled_req = Request::builder()
            .uri("http://mdapp.localhost/cael/fonts/AtkinsonHyperlegibleNext-Variable.woff2")
            .body(Vec::new())
            .unwrap();
        let bundled_resp = handle_mdapp_request(&shared, &bundled_req);
        assert_eq!(bundled_resp.status(), StatusCode::OK);
        assert_eq!(
            bundled_resp.headers().get("Content-Type").unwrap(),
            "font/woff2"
        );
        assert_eq!(
            bundled_resp
                .headers()
                .get("X-Content-Type-Options")
                .unwrap(),
            "nosniff"
        );

        let user_req = Request::builder()
            .uri(format!("http://mdapp.localhost/cael/user-fonts/{id}"))
            .body(Vec::new())
            .unwrap();
        let user_resp = handle_mdapp_request(&shared, &user_req);
        assert_eq!(user_resp.status(), StatusCode::OK);
        assert_eq!(
            user_resp.headers().get("Content-Type").unwrap(),
            "font/woff2"
        );
        assert_eq!(
            user_resp.headers().get("Cache-Control").unwrap(),
            "no-store"
        );
        assert_eq!(
            user_resp.headers().get("X-Content-Type-Options").unwrap(),
            "nosniff"
        );
        assert_eq!(user_resp.body().as_ref(), fake.as_slice());

        // Reload invalidates old generation ID; traversal/invalid IDs return 404.
        let _ = store.reload(&app_dir, &shared_dir);
        for bad in [
            format!("/cael/user-fonts/{id}"),
            "/cael/user-fonts/../secret".to_string(),
            "/cael/user-fonts/UF-1-0".to_string(),
        ] {
            let req = Request::builder()
                .uri(format!("http://mdapp.localhost{bad}"))
                .body(Vec::new())
                .unwrap();
            let resp = handle_mdapp_request(&shared, &req);
            assert_eq!(
                resp.status(),
                StatusCode::NOT_FOUND,
                "expected 404 for {bad}"
            );
        }
    }
}
