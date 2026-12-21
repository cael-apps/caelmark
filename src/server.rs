use crate::app_state::{read_state, SharedDocState};
use caelmark::assets;
use caelmark::markdown;
use caelmark::protocol::{self, ProtocolError};
use caelmark::template::{self, DocumentPageContext, EmptyPageContext};
use caelmark::themes;
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::sync::{Arc, RwLock};
use wry::http::{Request, Response, StatusCode};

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

pub fn handle_mdapp_request(
    state: &Arc<RwLock<SharedDocState>>,
    req: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    if path == "/doc" || path == "/" {
        let available_themes = themes::list_themes();
        let st = read_state(state);
        let tab = st.active_tab();
        let tabs = st.tab_summaries();
        let page = match (&tab.rendered, tab.current_file.is_some() || tab.is_untitled) {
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
                    themes: &available_themes,
                })
            }
            _ => template::render_empty_state_page(&EmptyPageContext {
                config: &st.config,
                system_dark: st.system_dark,
                is_associated: st.is_associated,
                tabs: &tabs,
                themes: &available_themes,
            }),
        };
        return build_http_response(
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Owned(page.html.into_bytes()),
            Some(&page.csp),
            false,
            false,
        );
    }

    if path == "/theme.css" {
        let theme_id = query_param(req.uri().query(), "id")
            .unwrap_or_else(|| read_state(state).config.color_theme.clone());
        let css = themes::resolve_theme_css(&theme_id);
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

    if let Some(asset) = assets::get_asset(path) {
        let cache_static =
            path.starts_with("/vendor/") || path == "/viewer.css" || path == "/viewer.js";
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

pub fn handle_mdfile_request(
    state: &Arc<RwLock<SharedDocState>>,
    req: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let st = read_state(state);
    let tab = st.active_tab();
    let Some(doc_dir) = tab.doc_dir.as_deref() else {
        return build_http_response(
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"No active document"),
            Some("default-src 'none'"),
            true,
            false,
        );
    };

    match protocol::resolve_mdfile_request(req.uri().path(), doc_dir, tab.git_root.as_deref()) {
        Ok(media) => build_http_response(
            StatusCode::OK,
            media.mime,
            Cow::Owned(media.bytes),
            Some("default-src 'none'; style-src 'unsafe-inline'"),
            true,
            false,
        ),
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
