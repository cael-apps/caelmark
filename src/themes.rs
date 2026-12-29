use crate::assets;
use crate::markdown::{self, RenderedDocument};
pub use cael_core::themes::{ThemeCatalog, ThemeInfo, ThemeWarning};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(test)]
include!(concat!(env!("OUT_DIR"), "/builtin_themes.rs"));

pub fn user_themes_dir() -> PathBuf {
    cael_core::themes::user_themes_dir(&crate::i18n::CAELMARK_META)
}

pub fn shared_themes_dir() -> PathBuf {
    cael_core::themes::shared_themes_dir()
}

pub fn custom_css_path() -> PathBuf {
    cael_core::themes::custom_css_path(&crate::i18n::CAELMARK_META)
}

pub fn sanitize_theme_id(raw: &str) -> String {
    cael_core::themes::sanitize_theme_id(raw)
}

pub fn parse_theme_display_name(id: &str, css: &str) -> String {
    cael_core::themes::parse_theme_display_name(id, css)
}

pub fn load_themes_with_dirs(app_dir: &Path, shared_dir: &Path) -> ThemeCatalog {
    cael_core::themes::load_themes_with_dirs(app_dir, shared_dir)
}

pub fn load_themes() -> ThemeCatalog {
    cael_core::themes::load_themes(&crate::i18n::CAELMARK_META)
}

pub fn list_themes_with_dir(user_dir: &Path) -> Vec<ThemeInfo> {
    cael_core::themes::list_themes_with_dir(user_dir)
}

pub fn invalidate_themes_cache() {
    cael_core::themes::invalidate_themes_cache();
}

pub fn list_themes() -> Vec<ThemeInfo> {
    cael_core::themes::list_themes(&crate::i18n::CAELMARK_META)
}

pub fn resolve_theme_css_with_dirs(id: &str, app_dir: &Path, shared_dir: &Path) -> String {
    cael_core::themes::resolve_theme_css_with_dirs(id, app_dir, shared_dir)
}

pub fn resolve_theme_css_with_dir(id: &str, user_dir: &Path) -> String {
    cael_core::themes::resolve_theme_css_with_dir(id, user_dir)
}

pub fn resolve_theme_css(id: &str) -> String {
    cael_core::themes::resolve_theme_css(&crate::i18n::CAELMARK_META, id)
}

pub fn load_custom_css_from(path: &Path) -> String {
    cael_core::themes::load_custom_css_from(path)
}

pub fn load_custom_css() -> String {
    cael_core::themes::load_custom_css(&crate::i18n::CAELMARK_META)
}

pub fn build_export_theme_css(active_theme_id: &str) -> (String, String) {
    cael_core::themes::build_export_theme_css(&crate::i18n::CAELMARK_META, active_theme_id)
}

pub fn write_exported_theme_atomic(target: &Path, css: &str) -> Result<(), String> {
    cael_core::themes::write_exported_theme_atomic(target, css)
}

pub fn compose_theme_with_accent_css(
    base_theme_css: &str,
    accent_light: &str,
    accent_dark: &str,
) -> String {
    let accent_css = cael_core::themes::render_accent_override_css(accent_light, accent_dark);
    if accent_css.is_empty() {
        base_theme_css.to_string()
    } else {
        format!("{base_theme_css}\n/* accent overrides */\n{accent_css}")
    }
}

fn escape_html_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn neutralize_style_close(css: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let needle = "</style";
    if !lower.contains(needle) {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len() + 8);
    let mut last = 0;
    for (idx, _) in lower.match_indices(needle) {
        out.push_str(&css[last..idx]);
        out.push_str(r"<\/style");
        last = idx + needle.len();
    }
    out.push_str(&css[last..]);
    out
}

pub fn export_standalone_html(
    title: &str,
    effective_theme: &str,
    theme_css: &str,
    custom_css: &str,
    doc: &RenderedDocument,
    include_frontmatter: bool,
) -> String {
    export_standalone_html_with_options(
        title,
        effective_theme,
        theme_css,
        custom_css,
        doc,
        include_frontmatter,
        false,
    )
}

pub fn export_standalone_html_with_options(
    title: &str,
    effective_theme: &str,
    theme_css: &str,
    custom_css: &str,
    doc: &RenderedDocument,
    include_frontmatter: bool,
    block_remote_images: bool,
) -> String {
    export_html_internal(
        title,
        effective_theme,
        theme_css,
        custom_css,
        doc,
        include_frontmatter,
        block_remote_images,
        None,
    )
}

/// Sanitizes local SVG bytes via a strict HTML5/SVG allowlist (`ammonia`) before embedding
/// them as `data:image/svg+xml;base64,...` inside a portable HTML export.
/// Runs in O(N) time and blocks `<script>`, namespace-prefixed tags, `<foreignObject>`,
/// `<style>`, `<image>`, `<use>`, SMIL animations, event attributes, and external `url(...)`.
fn sanitize_svg_for_data_uri(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::borrow::Cow;
    use std::collections::HashSet;

    let raw = String::from_utf8_lossy(bytes);
    let mut builder = ammonia::Builder::empty();
    let svg_tags: HashSet<&str> = [
        "svg",
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
        "title",
        "desc",
    ]
    .into_iter()
    .collect();
    builder.tags(svg_tags);
    builder.add_generic_attributes(["id", "aria-hidden", "aria-label"]);
    builder.add_tag_attributes(
        "svg",
        [
            "viewBox",
            "xmlns",
            "width",
            "height",
            "fill",
            "stroke",
            "preserveAspectRatio",
        ],
    );
    for svg_child in [
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
    ] {
        builder.add_tag_attributes(
            svg_child,
            [
                "d",
                "cx",
                "cy",
                "r",
                "rx",
                "ry",
                "x",
                "y",
                "x1",
                "y1",
                "x2",
                "y2",
                "dx",
                "dy",
                "text-anchor",
                "font-size",
                "font-weight",
                "font-family",
                "points",
                "fill",
                "stroke",
                "stroke-width",
                "stroke-linecap",
                "stroke-linejoin",
                "stroke-dasharray",
                "transform",
                "opacity",
                "fill-opacity",
                "stroke-opacity",
                "fill-rule",
                "clip-rule",
                "offset",
                "stop-color",
                "stop-opacity",
                "gradientUnits",
                "gradientTransform",
            ],
        );
    }
    builder.url_schemes(HashSet::new());
    builder.attribute_filter(|element, attribute, value| match (element, attribute) {
        ("svg", "xmlns") => {
            if value.trim() == "http://www.w3.org/2000/svg" {
                Some(Cow::Borrowed("http://www.w3.org/2000/svg"))
            } else {
                None
            }
        }
        (_, "fill" | "stroke") => markdown::sanitize_svg_paint_attr(value, false),
        _ => Some(Cow::Borrowed(value)),
    });

    trim_to_root_svg_and_xml_fix(builder.clean(&raw).to_string())
}

/// Finds the closing `>` of an HTML/SVG tag starting at `start_lt`, tracking single and
/// double quotes so `>` inside quoted attribute values (e.g., `aria-label="/>"`) never
/// prematurely closes the tag.
fn find_tag_close(s: &str, start_lt: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start_lt + 1;
    let mut quote: u8 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn trim_to_root_svg_and_xml_fix(mut cleaned: String) -> Option<Vec<u8>> {
    let svg_start = cleaned.find("<svg")?;
    if svg_start > 0 {
        cleaned.drain(..svg_start);
    }
    let mut depth = 0usize;
    let mut pos = 0usize;
    let mut root_end: Option<usize> = None;
    let bytes = cleaned.as_bytes();
    while pos < bytes.len() {
        let Some(rel_lt) = cleaned[pos..].find('<') else {
            break;
        };
        let lt = pos + rel_lt;
        let rest = &cleaned[lt..];
        if rest.starts_with("<svg")
            && rest
                .as_bytes()
                .get(4)
                .is_none_or(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        {
            let gt = find_tag_close(&cleaned, lt)?;
            let self_closing = gt > lt && bytes[gt - 1] == b'/';
            if self_closing {
                if depth == 0 {
                    root_end = Some(gt + 1);
                    break;
                }
            } else {
                depth += 1;
            }
            pos = gt + 1;
        } else if rest.starts_with("</svg")
            && rest
                .as_bytes()
                .get(5)
                .is_none_or(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            let gt = find_tag_close(&cleaned, lt)?;
            if depth > 0 {
                depth -= 1;
                if depth == 0 {
                    root_end = Some(gt + 1);
                    break;
                }
            }
            pos = gt + 1;
        } else if rest.starts_with("<!--") {
            if let Some(end_rel) = rest.find("-->") {
                pos = lt + end_rel + 3;
            } else {
                break;
            }
        } else if rest
            .as_bytes()
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/' || *b == b'!')
        {
            // Skip entire non-svg tag including quoted attribute values so `</svg>` inside
            // an attribute like `aria-label="</svg>"` can never prematurely close root depth.
            pos = find_tag_close(&cleaned, lt)
                .map(|gt| gt + 1)
                .unwrap_or(bytes.len());
        } else {
            pos = lt + 1;
        }
    }
    let root_end = root_end?;
    cleaned.truncate(root_end);
    // HtmlSerializer leaves literal `<` inside double-quoted attributes, which is invalid XML
    // in `image/svg+xml`; escape any literal `<` inside quoted tag attributes to `&lt;`.
    cleaned = escape_lt_in_xml_tag_attrs(&cleaned);
    // HtmlSerializer emits `&nbsp;` for U+00A0, which is undefined in strict XML (`image/svg+xml`).
    if cleaned.contains("&nbsp;") {
        cleaned = cleaned.replace("&nbsp;", "&#160;");
    }
    let open_end = find_tag_close(&cleaned, 0)?;
    if !cleaned[..open_end].contains("xmlns=") {
        let insert_at = if open_end > 0 && cleaned.as_bytes()[open_end - 1] == b'/' {
            open_end - 1
        } else {
            open_end
        };
        cleaned.insert_str(insert_at, " xmlns=\"http://www.w3.org/2000/svg\"");
    }
    Some(cleaned.into_bytes())
}

fn escape_lt_in_xml_tag_attrs(svg: &str) -> String {
    let bytes = svg.as_bytes();
    let mut out = String::with_capacity(svg.len());
    let mut i = 0usize;
    let mut in_tag = false;
    let mut quote: u8 = 0;
    let mut copied = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_tag {
            if b == b'<' {
                if svg[i..].starts_with("<!--") {
                    if let Some(rel) = svg[i..].find("-->") {
                        i += rel + 3;
                        continue;
                    }
                    break;
                }
                in_tag = true;
            }
        } else if quote != 0 {
            if b == quote {
                quote = 0;
            } else if b == b'<' {
                out.push_str(&svg[copied..i]);
                out.push_str("&lt;");
                copied = i + 1;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            in_tag = false;
        }
        i += 1;
    }
    if copied == 0 {
        return svg.to_string();
    }
    out.push_str(&svg[copied..]);
    out
}

fn sanitize_svg_css_text(input: &str) -> String {
    let mut cur = input.to_string();
    for _ in 0..4 {
        // Strip CSS comments linearly (`/* ... */`).
        let mut no_comments = String::with_capacity(cur.len());
        let mut i = 0usize;
        while i < cur.len() {
            if let Some(rel) = cur[i..].find("/*") {
                let start = i + rel;
                no_comments.push_str(&cur[i..start]);
                if let Some(end_rel) = cur[start + 2..].find("*/") {
                    i = start + 2 + end_rel + 2;
                } else {
                    break;
                }
            } else {
                no_comments.push_str(&cur[i..]);
                break;
            }
        }
        // Only decode CSS backslash escapes into harmless ASCII letters or `@` so obfuscated
        // keywords (`\75 rl`, `\40 import`) are caught below, while strictly DROPPING all other
        // escapes (`\3c `, `\3e `, `\2f `) so post-ammonia CSS processing can NEVER synthesize
        // `<`, `>`, `&`, or markup breakouts like `</style><script>`.
        let mut unescaped = String::with_capacity(no_comments.len());
        let mut chars = no_comments.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                let mut hex = String::new();
                while hex.len() < 6 && chars.peek().is_some_and(|ch| ch.is_ascii_hexdigit()) {
                    if let Some(h) = chars.next() {
                        hex.push(h);
                    }
                }
                if !hex.is_empty() {
                    if chars.peek().is_some_and(|ch| ch.is_ascii_whitespace()) {
                        chars.next();
                    }
                    if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                        if let Some(decoded) = char::from_u32(cp) {
                            if decoded.is_ascii_alphabetic() || decoded == '@' {
                                unescaped.push(decoded);
                            }
                        }
                    }
                } else if let Some(next_ch) = chars.next() {
                    if next_ch.is_ascii_alphabetic() || next_ch == '@' {
                        unescaped.push(next_ch);
                    }
                }
            } else {
                unescaped.push(c);
            }
        }
        // Strip `@import ...;` directives and external `url(...)` / `image(...)` / `image-set(...)` / `src(...)`.
        let lower = unescaped.to_ascii_lowercase();
        let mut out = String::with_capacity(unescaped.len());
        let mut pos = 0usize;
        while pos < unescaped.len() {
            let rest_lower = &lower[pos..];
            if rest_lower.starts_with("@import") {
                if let Some(semi) = rest_lower.find(';') {
                    pos += semi + 1;
                    continue;
                } else {
                    break;
                }
            }
            if rest_lower.starts_with("url(")
                || rest_lower.starts_with("image(")
                || rest_lower.starts_with("image-set(")
                || rest_lower.starts_with("src(")
            {
                let paren_rel = rest_lower.find('(').unwrap_or(0);
                let inner_start = pos + paren_rel + 1;
                let mut depth = 1usize;
                let mut end = inner_start;
                for (off, ch) in unescaped[inner_start..].char_indices() {
                    if ch == '(' {
                        depth += 1;
                    } else if ch == ')' {
                        depth -= 1;
                        if depth == 0 {
                            end = inner_start + off;
                            break;
                        }
                    }
                }
                if depth > 0 {
                    end = unescaped.len();
                }
                let is_url = rest_lower.starts_with("url(");
                let inner = unescaped[inner_start..end]
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .trim();
                let safe_local = is_url
                    && inner.strip_prefix('#').is_some_and(|frag| {
                        !frag.is_empty()
                            && frag
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    });
                if safe_local {
                    out.push_str(&unescaped[pos..end.min(unescaped.len())]);
                    if end < unescaped.len() {
                        out.push(')');
                    }
                } else {
                    out.push_str("none");
                }
                pos = if end < unescaped.len() { end + 1 } else { end };
                continue;
            }
            let ch = unescaped[pos..].chars().next().unwrap();
            out.push(ch);
            pos += ch.len_utf8();
        }
        if out == cur {
            break;
        }
        cur = out;
    }
    // Never emit raw `<`, NUL, or CDATA terminator `]]>` inside `<style>` text.
    cur.replace(['<', '\0'], "").replace("]]>", "")
}

/// Sanitizes every `<style>...</style>` block in an ammonia-cleaned SVG while handling
/// HTML5 foreign-content nested `<style>` tags and skipping attribute values via `find_tag_close`.
fn sanitize_svg_style_blocks(cleaned: &str) -> String {
    let bytes = cleaned.as_bytes();
    let mut out = String::with_capacity(cleaned.len());
    let mut css_buf = String::new();
    let mut style_depth = 0usize;
    let mut pos = 0usize;

    while pos < bytes.len() {
        let Some(rel_lt) = cleaned[pos..].find('<') else {
            if style_depth > 0 {
                css_buf.push_str(&cleaned[pos..]);
            } else {
                out.push_str(&cleaned[pos..]);
            }
            break;
        };
        let lt = pos + rel_lt;
        if lt > pos {
            if style_depth > 0 {
                css_buf.push_str(&cleaned[pos..lt]);
            } else {
                out.push_str(&cleaned[pos..lt]);
            }
        }
        let rest = &cleaned[lt..];
        if rest.starts_with("<!--") {
            let next = rest.find("-->").map(|r| lt + r + 3).unwrap_or(bytes.len());
            if style_depth == 0 {
                out.push_str(&cleaned[lt..next]);
            }
            pos = next;
            continue;
        }

        let Some(gt) = find_tag_close(cleaned, lt) else {
            if style_depth == 0 {
                out.push_str(&cleaned[lt..]);
            }
            break;
        };
        let is_style_open = rest.len() >= 6
            && rest[..6].eq_ignore_ascii_case("<style")
            && rest
                .as_bytes()
                .get(6)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/');
        let is_style_close = rest.len() >= 7
            && rest[..7].eq_ignore_ascii_case("</style")
            && rest
                .as_bytes()
                .get(7)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>');

        if is_style_open {
            let self_closing = gt > lt && bytes[gt - 1] == b'/';
            if style_depth == 0 {
                if !self_closing {
                    out.push_str("<style>");
                    style_depth = 1;
                }
            } else if !self_closing {
                style_depth += 1;
            }
        } else if is_style_close {
            if style_depth > 0 {
                style_depth -= 1;
                if style_depth == 0 {
                    out.push_str(&sanitize_svg_css_text(&css_buf));
                    out.push_str("</style>");
                    css_buf.clear();
                }
            }
        } else if style_depth == 0 {
            out.push_str(&cleaned[lt..=gt]);
        }
        pos = gt + 1;
    }

    if style_depth > 0 {
        out.push_str(&sanitize_svg_css_text(&css_buf));
        out.push_str("</style>");
    }
    out
}

/// Sanitizes an SVG exported from the viewer (e.g., Mermaid diagram SVG saved to disk)
/// on the Rust side before writing, keeping Mermaid diagram styling (`<style>` after CSS
/// sanitization and `<marker>`) while strictly removing `<script>`, `<foreignObject>`,
/// `<image>`, SMIL, `on*` handlers, and external URLs.
pub fn sanitize_svg_export_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::borrow::Cow;
    use std::collections::HashSet;
    let raw = std::str::from_utf8(bytes).ok()?;
    let mut builder = ammonia::Builder::empty();
    let svg_tags: HashSet<&str> = [
        "svg",
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "marker",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
        "title",
        "desc",
        "style",
    ]
    .into_iter()
    .collect();
    builder.tags(svg_tags);
    builder.rm_clean_content_tags(["style"]);
    builder.add_clean_content_tags([
        "script",
        "foreignObject",
        "foreignobject",
        "iframe",
        "object",
        "embed",
    ]);
    builder.add_generic_attributes(["id", "class", "aria-hidden", "aria-label", "role", "style"]);
    builder.add_tag_attributes(
        "svg",
        [
            "viewBox",
            "xmlns",
            "width",
            "height",
            "fill",
            "stroke",
            "preserveAspectRatio",
            "aria-roledescription",
        ],
    );
    for svg_child in [
        "g",
        "path",
        "circle",
        "ellipse",
        "rect",
        "line",
        "polyline",
        "polygon",
        "text",
        "tspan",
        "defs",
        "marker",
        "linearGradient",
        "radialGradient",
        "stop",
        "clipPath",
    ] {
        builder.add_tag_attributes(
            svg_child,
            [
                "d",
                "cx",
                "cy",
                "r",
                "rx",
                "ry",
                "x",
                "y",
                "x1",
                "y1",
                "x2",
                "y2",
                "dx",
                "dy",
                "width",
                "height",
                "text-anchor",
                "dominant-baseline",
                "alignment-baseline",
                "font-size",
                "font-weight",
                "font-family",
                "points",
                "fill",
                "stroke",
                "stroke-width",
                "stroke-linecap",
                "stroke-linejoin",
                "stroke-dasharray",
                "transform",
                "opacity",
                "fill-opacity",
                "stroke-opacity",
                "fill-rule",
                "clip-rule",
                "clip-path",
                "marker-start",
                "marker-mid",
                "marker-end",
                "markerWidth",
                "markerHeight",
                "markerUnits",
                "refX",
                "refY",
                "orient",
                "viewBox",
                "offset",
                "stop-color",
                "stop-opacity",
                "gradientUnits",
                "gradientTransform",
            ],
        );
    }
    builder.url_schemes(HashSet::new());
    builder.attribute_filter(|element, attribute, value| match (element, attribute) {
        ("svg", "xmlns") => {
            if value.trim() == "http://www.w3.org/2000/svg" {
                Some(Cow::Borrowed("http://www.w3.org/2000/svg"))
            } else {
                None
            }
        }
        (_, "fill" | "stroke" | "clip-path" | "marker-start" | "marker-mid" | "marker-end") => {
            markdown::sanitize_svg_paint_attr(value, false)
        }
        (_, "style") => Some(Cow::Owned(sanitize_svg_css_text(value))),
        _ => Some(Cow::Borrowed(value)),
    });

    let cleaned = builder.clean(raw).to_string();
    let style_sanitized = sanitize_svg_style_blocks(&cleaned);
    trim_to_root_svg_and_xml_fix(style_sanitized)
}

fn resolve_cached_data_uri(
    uri_path: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
    max_encoded_bytes: usize,
    encoded_bytes: &mut usize,
    cache: &mut HashMap<String, Option<String>>,
) -> Option<String> {
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine;

    if let Some(cached) = cache.get(uri_path) {
        return cached.clone();
    }
    if uri_path.is_empty() || *encoded_bytes >= max_encoded_bytes {
        cache.insert(uri_path.to_string(), None);
        return None;
    }
    // Base64 expands 3 bytes into 4; cap raw read to 3/4 of remaining encoded budget.
    let remaining_encoded = max_encoded_bytes - *encoded_bytes;
    let max_raw = ((remaining_encoded / 4) * 3) as u64;
    let limit = max_raw.min(crate::protocol::MAX_MDFILE_BYTES);
    if limit == 0 {
        cache.insert(uri_path.to_string(), None);
        return None;
    }
    let resolved = match crate::protocol::resolve_mdfile_request_with_limit(
        uri_path, doc_dir, git_root, limit,
    ) {
        Ok(media) => {
            let payload_bytes = if media.mime == "image/svg+xml" {
                match sanitize_svg_for_data_uri(&media.bytes) {
                    Some(b) => b,
                    None => {
                        cache.insert(uri_path.to_string(), None);
                        return None;
                    }
                }
            } else {
                media.bytes
            };
            let b64 = BASE64_STANDARD.encode(&payload_bytes);
            let data_uri = format!("data:{};base64,{b64}", media.mime);
            if *encoded_bytes + data_uri.len() <= max_encoded_bytes {
                *encoded_bytes += data_uri.len();
                Some(data_uri)
            } else {
                None
            }
        }
        Err(_) => None,
    };
    cache.insert(uri_path.to_string(), resolved.clone());
    resolved
}

/// Rewrites ONLY `src` / `srcset` attributes on actual `<img>` and `<source>` HTML start tags
/// produced by `ammonia`/`html5ever`, leaving text nodes (such as code fences or prose containing
/// literal `src="..."`), comments, and all other elements completely untouched.
fn rewrite_media_tag_attrs<F>(html: &str, attr_name: &str, mut transform: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    if !html.contains("<img") && !html.contains("<source") {
        return html.to_string();
    }
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut copied = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        let rest = &html[lt..];

        // Skip HTML comments verbatim.
        if rest.starts_with("<!--") {
            if let Some(end_rel) = rest.find("-->") {
                i = lt + end_rel + 3;
                continue;
            }
            break;
        }

        // Only inspect `<img ...>` and `<source ...>` start tags.
        let tag_prefix_len = if rest.len() >= 4
            && rest[..4].eq_ignore_ascii_case("<img")
            && rest
                .as_bytes()
                .get(4)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            4
        } else if rest.len() >= 7
            && rest[..7].eq_ignore_ascii_case("<source")
            && rest
                .as_bytes()
                .get(7)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            7
        } else {
            // Advance past the entire non-media start/end tag (including quoted attributes)
            // so `<span title="<img alt='">` cannot spoof a media tag or break quote tracking.
            if rest
                .as_bytes()
                .get(1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/' || *b == b'!')
            {
                i = find_tag_close(html, lt)
                    .map(|gt| gt + 1)
                    .unwrap_or(bytes.len());
            } else {
                i = lt + 1;
            }
            continue;
        };

        let Some(tag_end) = find_tag_close(html, lt) else {
            break;
        };

        // Parse attributes strictly inside `html[lt + tag_prefix_len .. tag_end]`.
        let mut p = lt + tag_prefix_len;
        while p < tag_end {
            while p < tag_end && (bytes[p].is_ascii_whitespace() || bytes[p] == b'/') {
                p += 1;
            }
            if p >= tag_end {
                break;
            }
            let name_start = p;
            while p < tag_end
                && !bytes[p].is_ascii_whitespace()
                && bytes[p] != b'='
                && bytes[p] != b'/'
            {
                p += 1;
            }
            let name = &html[name_start..p];
            while p < tag_end && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            if p >= tag_end || bytes[p] != b'=' {
                continue;
            }
            p += 1; // skip '='
            while p < tag_end && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            if p >= tag_end {
                break;
            }
            let (val_start, val_end, next_p) = if bytes[p] == b'"' || bytes[p] == b'\'' {
                let q = bytes[p];
                let vs = p + 1;
                let mut ve = vs;
                while ve < tag_end && bytes[ve] != q {
                    ve += 1;
                }
                (vs, ve, (ve + 1).min(tag_end))
            } else {
                let vs = p;
                let mut ve = vs;
                while ve < tag_end && !bytes[ve].is_ascii_whitespace() {
                    ve += 1;
                }
                (vs, ve, ve)
            };

            if name.eq_ignore_ascii_case(attr_name) {
                let val = &html[val_start..val_end];
                if let Some(new_val) = transform(val) {
                    out.push_str(&html[copied..val_start]);
                    out.push_str(&new_val);
                    copied = val_end;
                }
            }
            p = next_p;
        }
        i = tag_end + 1;
    }

    if copied == 0 {
        return html.to_string();
    }
    out.push_str(&html[copied..]);
    out
}

pub fn inline_mdfile_images(
    html: &str,
    doc_dir: &Path,
    git_root: Option<&Path>,
    max_encoded_bytes: usize,
) -> String {
    let origin = crate::protocol::MDFILE_ORIGIN;
    if !html.contains(origin) {
        return html.to_string();
    }

    let mut encoded_bytes = 0usize;
    let mut cache: HashMap<String, Option<String>> = HashMap::new();

    // Rewrite `<img src="http://mdfile.localhost/...">` (and `<source src=...>`)
    let after_src = rewrite_media_tag_attrs(html, "src", |val| {
        let uri_path = val.strip_prefix(origin)?;
        let data_uri = resolve_cached_data_uri(
            uri_path,
            doc_dir,
            git_root,
            max_encoded_bytes,
            &mut encoded_bytes,
            &mut cache,
        );
        // Never leak internal `mdfile.localhost/up/N/...` paths if inlining fails.
        Some(data_uri.unwrap_or_default())
    });

    // Rewrite `<source srcset="http://mdfile.localhost/... 2x, ...">`
    rewrite_media_tag_attrs(&after_src, "srcset", |val| {
        if !val.contains(origin) {
            return None;
        }
        let mut kept_parts = Vec::new();
        for part in crate::util::split_srcset_candidates(val) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut ws = trimmed.splitn(2, char::is_whitespace);
            let url = ws.next().unwrap_or("");
            let descriptor = ws.next().map(str::trim).unwrap_or("");
            if let Some(uri_path) = url.strip_prefix(origin) {
                if let Some(data_uri) = resolve_cached_data_uri(
                    uri_path,
                    doc_dir,
                    git_root,
                    max_encoded_bytes,
                    &mut encoded_bytes,
                    &mut cache,
                ) {
                    if descriptor.is_empty() {
                        kept_parts.push(data_uri);
                    } else {
                        kept_parts.push(format!("{data_uri} {descriptor}"));
                    }
                }
            } else {
                kept_parts.push(trimmed.to_string());
            }
        }
        Some(kept_parts.join(", "))
    })
}

fn strip_disallowed_export_urls(html: &str, strip_mdfile: bool, strip_remote: bool) -> String {
    let origin = crate::protocol::MDFILE_ORIGIN;
    let is_disallowed = |url: &str| -> bool {
        let trimmed = url.trim();
        let is_mdfile = trimmed.starts_with(origin);
        let lower = trimmed.to_ascii_lowercase();
        (strip_mdfile && is_mdfile)
            || (strip_remote
                && !is_mdfile
                && (lower.starts_with("https://") || lower.starts_with("http://")))
    };

    let after_src =
        rewrite_media_tag_attrs(html, "src", |val| is_disallowed(val).then(String::new));

    rewrite_media_tag_attrs(&after_src, "srcset", |val| {
        let mut changed = false;
        let mut kept = Vec::new();
        for part in crate::util::split_srcset_candidates(val) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let url = trimmed.split_whitespace().next().unwrap_or("");
            if is_disallowed(url) {
                changed = true;
            } else {
                kept.push(trimmed.to_string());
            }
        }
        changed.then(|| kept.join(", "))
    })
}

#[allow(clippy::too_many_arguments)]
pub fn export_portable_html(
    title: &str,
    effective_theme: &str,
    theme_css: &str,
    custom_css: &str,
    doc: &RenderedDocument,
    include_frontmatter: bool,
    block_remote_images: bool,
    doc_dir: Option<&Path>,
    git_root: Option<&Path>,
) -> String {
    export_html_internal(
        title,
        effective_theme,
        theme_css,
        custom_css,
        doc,
        include_frontmatter,
        block_remote_images,
        doc_dir.map(|d| (d, git_root)),
    )
}

#[allow(clippy::too_many_arguments)]
fn export_html_internal(
    title: &str,
    effective_theme: &str,
    theme_css: &str,
    custom_css: &str,
    doc: &RenderedDocument,
    include_frontmatter: bool,
    block_remote_images: bool,
    inline_images_ctx: Option<(&Path, Option<&Path>)>,
) -> String {
    let viewer_css = neutralize_style_close(
        &assets::get_asset("/viewer.css")
            .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
            .unwrap_or_default(),
    );
    let syntax_css = neutralize_style_close(markdown::syntax_theme_css());
    let safe_theme_css = neutralize_style_close(theme_css);
    let safe_custom_css = neutralize_style_close(custom_css);
    let safe_theme = if effective_theme == "dark" {
        "dark"
    } else {
        "light"
    };
    let img_src = if block_remote_images {
        "img-src data:;"
    } else {
        "img-src https: data:;"
    };

    let fm_html = if include_frontmatter && !doc.frontmatter.is_empty() {
        let mut rows = String::new();
        for entry in &doc.frontmatter {
            rows.push_str(&format!(
                "<tr><th>{}</th><td>{}</td></tr>",
                escape_html_text(&entry.key),
                escape_html_text(&entry.value)
            ));
        }
        format!(
            r#"<div id="frontmatter-bar"><details class="fm-details" open><summary class="fm-summary">Document Metadata ({})</summary><table class="fm-table"><tbody>{rows}</tbody></table></details></div>"#,
            doc.frontmatter.len()
        )
    } else {
        String::new()
    };

    let safe_title = escape_html_text(title);
    // Strip disallowed remote URLs BEFORE inlining `mdfile://` into `data:...;base64,...`,
    // then strip any remaining un-inlined `mdfile://` URLs with a data-URI-safe srcset parser.
    let pre_filtered = if block_remote_images {
        strip_disallowed_export_urls(&doc.html_body, false, true)
    } else {
        doc.html_body.clone()
    };
    let inlined_html = match inline_images_ctx {
        Some((dir, git_root)) => {
            inline_mdfile_images(&pre_filtered, dir, git_root, 24 * 1024 * 1024)
        }
        None => pre_filtered,
    };
    let body_html = strip_disallowed_export_urls(&inlined_html, true, block_remote_images);
    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="{safe_theme}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; {img_src}">
<title>{safe_title}</title>
<style>
{viewer_css}
{safe_theme_css}
{syntax_css}
{safe_custom_css}
html, body {{
  height: auto;
  overflow: auto;
}}
#doc-wrapper {{
  max-width: 860px;
  margin: 0 auto;
  padding: 36px 28px 64px;
}}
</style>
</head>
<body>
<main id="doc-wrapper">
  {fm_html}
  <article id="doc-content" class="markdown-body">{body_html}</article>
</main>
</body>
</html>"#
    )
}

pub fn parse_hex_rgb(raw: &str) -> Option<(u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() == 6 && hex.is_ascii() {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some((r, g, b))
    } else if hex.len() == 3 && hex.is_ascii() {
        let r1 = u8::from_str_radix(&hex[0..1], 16).ok()?;
        let g1 = u8::from_str_radix(&hex[1..2], 16).ok()?;
        let b1 = u8::from_str_radix(&hex[2..3], 16).ok()?;
        Some((r1 * 17, g1 * 17, b1 * 17))
    } else {
        None
    }
}

pub fn parse_hex_colorref(raw: &str) -> Option<u32> {
    let (r, g, b) = parse_hex_rgb(raw)?;
    Some(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

fn find_css_var_in_block(block: &str, var_name: &str) -> Option<String> {
    for decl in block.split(';') {
        if let Some((lhs, rhs)) = decl.split_once(':') {
            if lhs.trim() == var_name {
                return Some(rhs.trim().to_string());
            }
        }
    }
    None
}

fn find_theme_block(theme_css: &str, dark: bool) -> Option<&str> {
    let needle = if dark {
        "data-theme=\"dark\""
    } else {
        "data-theme=\"light\""
    };
    let pos = theme_css.find(needle)?;
    let after = &theme_css[pos..];
    let open = after.find('{')?;
    let rest = &after[open + 1..];
    let close = rest.find('}')?;
    Some(&rest[..close])
}

pub fn extract_theme_bg_rgb(theme_css: &str, dark: bool) -> (u8, u8, u8) {
    let fallback = if dark { (0, 0, 0) } else { (255, 255, 255) };
    let Some(block) = find_theme_block(theme_css, dark) else {
        return fallback;
    };
    find_css_var_in_block(block, "--bg")
        .and_then(|v| parse_hex_rgb(&v))
        .unwrap_or(fallback)
}

pub fn extract_theme_titlebar_colors(theme_css: &str, dark: bool) -> (Option<u32>, Option<u32>) {
    let Some(block) = find_theme_block(theme_css, dark) else {
        return (None, None);
    };
    let bg = find_css_var_in_block(block, "--bg-toolbar")
        .or_else(|| find_css_var_in_block(block, "--bg"))
        .and_then(|v| parse_hex_colorref(&v));
    let fg = find_css_var_in_block(block, "--text").and_then(|v| parse_hex_colorref(&v));
    (bg, fg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::render_markdown;
    use tempfile::TempDir;

    #[test]
    fn test_builtin_themes_discovered_with_default_first() {
        let dir = TempDir::new().unwrap();
        let list = list_themes_with_dir(dir.path());
        assert!(!list.is_empty());
        assert_eq!(list[0].id, "default");
        assert_eq!(list[0].name, "Default");
        assert!(!list[0].is_user);

        for id in [
            "default",
            "catppuccin",
            "dracula",
            "github",
            "gruvbox",
            "high-contrast",
            "nord",
            "one-dark",
            "paper",
            "sepia",
            "solarized",
            "tokyo-night",
        ] {
            assert!(
                list.iter().any(|t| t.id == id),
                "Expected built-in theme '{id}' to be present"
            );
        }
    }

    #[test]
    fn test_user_themes_override_and_extend_builtins() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("my-custom.css"),
            "/* @name: My Custom */\nhtml[data-theme=\"light\"] { --bg: #fdf6e3; }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("nord.css"),
            "/* @name: Nord Custom */\nhtml[data-theme=\"dark\"] { --bg: #111111; }\n",
        )
        .unwrap();

        let list = list_themes_with_dir(dir.path());
        let nord = list.iter().find(|t| t.id == "nord").unwrap();
        assert_eq!(nord.name, "Nord Custom");
        assert!(nord.is_user);

        let custom = list.iter().find(|t| t.id == "my-custom").unwrap();
        assert_eq!(custom.name, "My Custom");
        assert!(custom.is_user);

        let resolved_nord = resolve_theme_css_with_dir("nord", dir.path());
        assert!(resolved_nord.contains("#111111"));

        let resolved_unknown = resolve_theme_css_with_dir("../evil", dir.path());
        assert!(resolved_unknown.contains("--bg:"));
    }

    #[test]
    fn test_load_custom_css_optional() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("custom.css");
        assert!(load_custom_css_from(&path).is_empty());

        std::fs::write(&path, "body { letter-spacing: 0.01em; }").unwrap();
        assert_eq!(
            load_custom_css_from(&path),
            "body { letter-spacing: 0.01em; }"
        );
    }

    #[test]
    fn test_export_standalone_html_inlines_css_and_body() {
        let doc = render_markdown(
            "---\nauthor: Test\n---\n\n# Export Title\n\n```rust\nlet x = 1;\n```\n",
        );
        let dir = TempDir::new().unwrap();
        let theme_css = resolve_theme_css_with_dir("paper", dir.path());
        let html = export_standalone_html(
            "My <Doc>",
            "light",
            &theme_css,
            "/* user-custom */",
            &doc,
            true,
        );

        assert!(html.contains("<title>My &lt;Doc&gt;</title>"));
        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("--bg: #fbf7ef;"));
        assert!(html.contains(".sy-"));
        assert!(html.contains("/* user-custom */"));
        assert!(html.contains("Document Metadata (1)"));
        assert!(html.contains("<main id=\"doc-wrapper\">"));
        assert!(html.contains("Export Title"));
        assert!(!html.contains(crate::protocol::MDAPP_ORIGIN));
        assert!(!html.contains("font/woff2"));
        assert!(!html.contains("data:font/"));
        assert!(!html.contains("/cael/fonts/"));
    }

    #[test]
    fn test_parse_hex_colorref_and_extract_titlebar_colors() {
        assert_eq!(parse_hex_colorref("#0a0a0a"), Some(0x000a0a0a));
        assert_eq!(parse_hex_colorref("#0969da"), Some(0x00da6909));
        assert_eq!(parse_hex_colorref(" #abc "), Some(0x00ccbbaa));
        assert_eq!(parse_hex_colorref("rgb(0,0,0)"), None);
        assert_eq!(parse_hex_colorref("#12345"), None);

        let dir = TempDir::new().unwrap();
        let default_css = resolve_theme_css_with_dir("default", dir.path());
        assert_eq!(
            extract_theme_titlebar_colors(&default_css, true),
            (Some(0x000a0a0a), Some(0x00f6f3f0))
        );
        assert_eq!(
            extract_theme_titlebar_colors(&default_css, false),
            (Some(0x00f6f4f3), Some(0x0028231f))
        );

        let nord_css = resolve_theme_css_with_dir("nord", dir.path());
        assert_eq!(
            extract_theme_titlebar_colors(&nord_css, true),
            (Some(0x00362c27), Some(0x00f4efec))
        );

        assert_eq!(extract_theme_bg_rgb(&default_css, true), (0, 0, 0));
        assert_eq!(extract_theme_bg_rgb(&default_css, false), (255, 255, 255));
        assert_eq!(extract_theme_bg_rgb(&nord_css, true), (46, 52, 64));
        let paper_css = resolve_theme_css_with_dir("paper", dir.path());
        assert_eq!(extract_theme_bg_rgb(&paper_css, false), (251, 247, 239));
        assert_eq!(extract_theme_bg_rgb("", true), (0, 0, 0));
        assert_eq!(extract_theme_bg_rgb("", false), (255, 255, 255));
    }

    #[test]
    fn test_export_standalone_html_neutralizes_style_breakout_and_sets_csp() {
        let doc = render_markdown("# Safe Export");
        let html = export_standalone_html(
            "Doc",
            "light",
            "body { color: red; }</StYlE><script>alert(1)</script>",
            "</style><img src=x onerror=alert(2)>",
            &doc,
            false,
        );
        assert!(html.contains(r#"<meta name="referrer" content="no-referrer">"#));
        assert!(html.contains(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src https: data:;">"#
        ));
        assert_eq!(html.to_ascii_lowercase().matches("</style>").count(), 1);
        assert!(!html.contains("</StYlE><script>"));
        assert!(!html.contains("</style><img"));
        assert!(html.contains(r"<\/style><script>"));

        let offline_html =
            export_standalone_html_with_options("Offline Doc", "light", "", "", &doc, false, true);
        assert!(offline_html.contains(r#"<meta name="referrer" content="no-referrer">"#));
        assert!(offline_html.contains(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;">"#
        ));

        let dir = TempDir::new().unwrap();
        let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        std::fs::write(dir.path().join("pic.png"), png_bytes).unwrap();
        std::fs::write(
            dir.path().join("icon.svg"),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"><script>evil()</script><foreignObject>bad</foreignObject><circle r=\"4\"/></svg>",
        )
        .unwrap();
        let img_doc = render_markdown(
            "![local](pic.png)\n![dup](pic.png)\n![remote](https://tracker.example/p.png)\n<picture><source srcset=\"icon.svg 2x\"><img src=\"pic.png\" alt=\"p\"></picture>",
        );
        let portable = export_portable_html(
            "Portable",
            "light",
            "",
            "",
            &img_doc,
            false,
            true,
            Some(dir.path()),
            None,
        );
        assert!(portable.contains("src=\"data:image/png;base64,"));
        assert!(portable.contains("srcset=\"data:image/svg+xml;base64,"));
        assert!(portable.contains(" 2x\""));
        assert!(portable.contains("img-src data:;"));
        // Strict offline export must strip remote tracking URLs from HTML source too.
        assert!(!portable.contains("https://tracker.example/p.png"));
        assert!(!portable.contains(crate::protocol::MDFILE_ORIGIN));
        // Decode inlined SVG and confirm script/onload/foreignObject were stripped.
        use base64::Engine;
        let svg_marker = "data:image/svg+xml;base64,";
        let s_idx = portable.find(svg_marker).unwrap() + svg_marker.len();
        let s_end = portable[s_idx..].find([' ', '"']).unwrap() + s_idx;
        let svg_decoded = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(&portable[s_idx..s_end])
                .unwrap(),
        )
        .unwrap();
        assert!(!svg_decoded.contains("<script"));
        assert!(!svg_decoded.contains("onload"));
        assert!(!svg_decoded.contains("foreignObject"));
        assert!(svg_decoded.contains("<circle"));
    }

    #[test]
    fn test_all_builtin_themes_integrity() {
        const REQUIRED_VARS: &[&str] = &[
            "--bg",
            "--bg-elevated",
            "--bg-toolbar",
            "--bg-hover",
            "--bg-active",
            "--text",
            "--text-muted",
            "--border",
            "--border-muted",
            "--accent",
            "--accent-fg",
            "--code-bg",
            "--inline-code-bg",
            "--quote-border",
            "--table-alt",
            "--shadow",
            "--find-bg",
            "--find-active-bg",
            "--find-active-fg",
            "--alert-note",
            "--alert-tip",
            "--alert-important",
            "--alert-warning",
            "--alert-caution",
            "--scrollbar-track",
            "--scrollbar-thumb",
            "--scrollbar-thumb-hover",
        ];

        assert!(!BUILTIN_THEMES.is_empty());
        for &(id, name, css) in BUILTIN_THEMES {
            assert!(!id.is_empty());
            assert!(!name.is_empty(), "empty name for theme {id}");

            let mut depth = 0i32;
            let mut blocks = 0usize;
            for ch in css.chars() {
                if ch == '{' {
                    depth += 1;
                    blocks += 1;
                } else if ch == '}' {
                    depth -= 1;
                    assert!(depth >= 0, "unbalanced closing brace in theme {id}");
                }
            }
            assert_eq!(depth, 0, "unbalanced braces in theme {id}");
            assert!(blocks >= 2, "expected light and dark blocks in theme {id}");

            let light_block = find_theme_block(css, false)
                .unwrap_or_else(|| panic!("theme {id} missing light block"));
            let dark_block = find_theme_block(css, true)
                .unwrap_or_else(|| panic!("theme {id} missing dark block"));

            for var in REQUIRED_VARS {
                assert!(
                    find_css_var_in_block(light_block, var).is_some(),
                    "theme {id} light block missing {var}"
                );
                assert!(
                    find_css_var_in_block(dark_block, var).is_some(),
                    "theme {id} dark block missing {var}"
                );
            }

            let (l_bg, l_fg) = extract_theme_titlebar_colors(css, false);
            assert!(
                l_bg.is_some() && l_fg.is_some(),
                "theme {id} light titlebar colors invalid"
            );
            let (d_bg, d_fg) = extract_theme_titlebar_colors(css, true);
            assert!(
                d_bg.is_some() && d_fg.is_some(),
                "theme {id} dark titlebar colors invalid"
            );

            for (mode, block) in [("light", light_block), ("dark", dark_block)] {
                let hex = |var: &str| -> (u8, u8, u8) {
                    let raw = find_css_var_in_block(block, var)
                        .unwrap_or_else(|| panic!("theme {id} {mode} missing {var}"));
                    parse_hex_rgb(&raw)
                        .unwrap_or_else(|| panic!("theme {id} {mode} invalid hex {var}={raw}"))
                };
                let bg = hex("--bg");
                let bg_elev = hex("--bg-elevated");
                let bg_tb = hex("--bg-toolbar");
                let text = hex("--text");
                let muted = hex("--text-muted");
                let accent = hex("--accent");
                let accent_fg = hex("--accent-fg");
                let find_active_bg = hex("--find-active-bg");
                let find_active_fg = hex("--find-active-fg");
                let alert_note = hex("--alert-note");
                let alert_tip = hex("--alert-tip");
                let alert_important = hex("--alert-important");
                let alert_warn = hex("--alert-warning");
                let alert_caution = hex("--alert-caution");

                for (label, fg_c, bg_c) in [
                    ("text/bg", text, bg),
                    ("text/bg-toolbar", text, bg_tb),
                    ("text-muted/bg", muted, bg),
                    ("text-muted/bg-elevated", muted, bg_elev),
                    ("text-muted/bg-toolbar", muted, bg_tb),
                    ("accent/bg", accent, bg),
                    ("accent-fg/accent", accent_fg, accent),
                    ("find-active-fg/bg", find_active_fg, find_active_bg),
                    ("alert-note/bg-elevated", alert_note, bg_elev),
                    ("alert-warning/bg-toolbar", alert_warn, bg_tb),
                    ("alert-warning/bg-elevated", alert_warn, bg_elev),
                    ("alert-tip/bg-elevated", alert_tip, bg_elev),
                    ("alert-important/bg-elevated", alert_important, bg_elev),
                    ("alert-caution/bg-elevated", alert_caution, bg_elev),
                ] {
                    let ratio = wcag_contrast_ratio(fg_c, bg_c);
                    assert!(
                        ratio >= 4.5,
                        "theme {id} {mode} {label} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                    );
                }

                if id == "high-contrast" {
                    let find_bg = hex("--find-bg");
                    let find_ratio = wcag_contrast_ratio(text, find_bg);
                    assert!(
                        find_ratio >= 4.5,
                        "high-contrast {mode} text/find-bg contrast {find_ratio:.2}:1 is below WCAG AA 4.5:1"
                    );
                }
            }
        }
        assert!(
            !include_str!("../assets/viewer.css").contains("#d97706"),
            "viewer.css must use theme CSS variable --alert-warning instead of hardcoded #d97706"
        );
    }

    fn srgb_luminance((r, g, b): (u8, u8, u8)) -> f64 {
        let channel = |v: u8| {
            let c = v as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn wcag_contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
        let l1 = srgb_luminance(a);
        let l2 = srgb_luminance(b);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn test_sanitize_svg_blocks_bypasses_external_refs_and_stays_linear() {
        let hostile = r#"<?xml version="1.0"?>
<svg viewBox="0 0 10 10" onload="alert(0)">
  <defs><linearGradient id="g"><stop offset="0%" stop-color="red"/></linearGradient></defs>
  <scripted/><script>alert(1)</script>
  <s:script xmlns:s="http://www.w3.org/2000/svg">alert(2)</s:script>
  <foreignObject><img src="https://tracker.example/fo.png"/></foreignObject>
  <style>@import url(https://tracker.example/a.css);</style>
  <image href="https://tracker.example/img.png"/>
  <use href="https://tracker.example/use.svg#x"/>
  <animate attributeName="href" to="javascript:alert(3)"/>
  <rect width="10" height="10" fill="url(#g)" stroke="url(https://tracker.example/s.svg#p)" onclick="alert(4)"/>
</svg>"#;
        let cleaned_bytes =
            sanitize_svg_for_data_uri(hostile.as_bytes()).expect("valid svg output");
        let cleaned = String::from_utf8(cleaned_bytes).unwrap();
        assert!(cleaned.starts_with("<svg"));
        assert!(cleaned.contains("xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(cleaned.contains("viewBox=\"0 0 10 10\""));
        assert!(cleaned.contains("fill=\"url(#g)\""));
        for forbidden in [
            "<script",
            "s:script",
            "alert(",
            "foreignObject",
            "foreignobject",
            "<style",
            "@import",
            "<image",
            "<use",
            "<animate",
            "onload",
            "onclick",
            "javascript:",
            "tracker.example",
        ] {
            assert!(
                !cleaned.contains(forbidden),
                "SVG sanitizer leaked forbidden token `{forbidden}` in: {cleaned}"
            );
        }

        // Linear-time stress check on thousands of `<script/>` occurrences.
        let stress = format!("<svg>{}</svg>", "<script/>".repeat(2000));
        let start = std::time::Instant::now();
        let res = sanitize_svg_for_data_uri(stress.as_bytes()).expect("stress svg");
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(!String::from_utf8_lossy(&res).contains("script"));

        // Strict XML validity: U+00A0 must become numeric `&#160;` (never `&nbsp;`),
        // nested `<svg>` must stay intact, and trailing nodes after root `</svg>` are trimmed.
        let xml_edge = "<svg viewBox=\"0 0 20 20\"><svg><text>Hello\u{00A0}World</text></svg></svg><title>trailing</title>junk";
        let xml_cleaned = String::from_utf8(
            sanitize_svg_for_data_uri(xml_edge.as_bytes()).expect("xml edge svg"),
        )
        .unwrap();
        assert!(!xml_cleaned.contains("&nbsp;"));
        assert!(xml_cleaned.contains("&#160;"));
        assert!(xml_cleaned.ends_with("</svg>"));
        assert!(!xml_cleaned.contains("trailing"));
        assert!(!xml_cleaned.contains("junk"));
    }

    #[test]
    fn test_portable_export_srcset_preserves_data_uri_comma_while_stripping_remote() {
        let dir = tempfile::TempDir::new().unwrap();
        let img = dir.path().join("local.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let md = r#"<picture><source srcset="local.png 1x, https://tracker.example/b.png 2x"><img src="local.png" alt="p"></picture>"#;
        let doc = markdown::render_markdown(md);
        let html = export_portable_html(
            "Test",
            "light",
            "",
            "",
            &doc,
            false,
            true,
            Some(dir.path()),
            None,
        );
        assert!(!html.contains("tracker.example"));
        assert!(
            html.contains("srcset=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUg== 1x\""),
            "base64 data URI in srcset must remain intact: {html}"
        );
    }

    #[test]
    fn test_portable_export_leaves_prose_and_code_urls_untouched() {
        let dir = tempfile::TempDir::new().unwrap();
        let img = dir.path().join("ok.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let origin = crate::protocol::MDFILE_ORIGIN;
        let md = format!(
            concat!(
                "![real](ok.png)\n",
                "![tracker](https://tracker.example/real.png)\n\n",
                "Prose mention: src=\"{origin}/rel/ok.png\" and src=\"https://tracker.example/prose.png\".\n\n",
                "```html\n",
                "<img src=\"{origin}/rel/ok.png\" srcset=\"https://tracker.example/code.png 2x\">\n",
                "```\n"
            ),
            origin = origin
        );
        let doc = markdown::render_markdown(&md);
        let html = export_portable_html(
            "Prose Check",
            "light",
            "",
            "",
            &doc,
            false,
            true,
            Some(dir.path()),
            None,
        );
        // Real `<img>` elements are rewritten/stripped.
        assert!(html.contains("src=\"data:image/png;base64,"));
        assert!(!html.contains("https://tracker.example/real.png"));
        // Literal examples in prose and fenced code blocks MUST stay intact.
        assert!(html.contains("https://tracker.example/prose.png"));
        assert!(html.contains("https://tracker.example/code.png"));
        assert!(html.contains(&format!("{origin}/rel/ok.png")));
    }

    #[test]
    fn test_sanitize_svg_data_uri_handles_gt_inside_quoted_attr() {
        let svg =
            r#"<svg viewBox="0 0 10 10" aria-label="a > b />"><circle cx="5" cy="5" r="4"/></svg>"#;
        let cleaned = String::from_utf8(
            sanitize_svg_for_data_uri(svg.as_bytes()).expect("valid svg with quoted >"),
        )
        .unwrap();
        assert!(cleaned.starts_with("<svg"));
        assert!(cleaned.contains("xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(cleaned.contains("<circle"));
        assert!(cleaned.ends_with("</svg>"));
    }

    #[test]
    fn test_sanitize_svg_export_bytes_preserves_mermaid_style_and_strips_active_payloads() {
        let svg = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50" onload="alert(1)">"#,
            r#"<style>#m .node rect { fill: #fff; } @import url(https://evil.example/a.css); .x { background: \75 rl(https://evil.example/b.png); }</style>"#,
            r#"<defs><marker id="arrow" viewBox="0 0 10 10"><path d="M0 0 L10 5 L0 10 z"/></marker></defs>"#,
            r#"<script>alert(2)</script>"#,
            r#"<foreignObject><div>bad</div></foreignObject>"#,
            r#"<rect width="10" height="10" fill="url(https://evil.example/f.svg#g)" cursor="url(https://evil.example/c.cur), auto" marker-end="url(#arrow)"/>"#,
            r#"</svg>"#
        );
        let cleaned = String::from_utf8(
            sanitize_svg_export_bytes(svg.as_bytes()).expect("sanitized export svg"),
        )
        .unwrap();
        assert!(cleaned.contains("<style>"));
        assert!(cleaned.contains(".node rect"));
        assert!(cleaned.contains("<marker"));
        assert!(cleaned.contains("marker-end=\"url(#arrow)\""));
        for forbidden in [
            "<script",
            "alert(",
            "foreignObject",
            "foreignobject",
            "@import",
            "evil.example",
            "onload",
        ] {
            assert!(
                !cleaned.contains(forbidden),
                "export SVG sanitizer leaked `{forbidden}` in: {cleaned}"
            );
        }

        // Regression test: post-ammonia CSS escape decoding must NEVER synthesize `</style><script>`
        // and HTML5 foreign-content nested `<style>` must not bypass `@import` sanitization.
        let hostile_style = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#,
            r#"<style>\3c /style\3e \3c script\3e alert(1)\3c /script\3e \3c style\3e</style>"#,
            r#"<style><style></style>@import url(https://evil.example/nested.css); .ok > rect { fill: #000; }</style>"#,
            r#"<rect aria-label="</svg><bad" width="5" height="5"/></svg>"#
        );
        let cleaned_hostile = String::from_utf8(
            sanitize_svg_export_bytes(hostile_style.as_bytes())
                .expect("sanitized hostile style svg"),
        )
        .unwrap();
        assert!(!cleaned_hostile.contains("<script"));
        assert!(!cleaned_hostile.contains("@import"));
        assert!(!cleaned_hostile.contains("evil.example"));
        assert!(cleaned_hostile.contains("<rect"));
        assert!(cleaned_hostile.contains("&lt;bad"));
        assert!(cleaned_hostile.ends_with("</svg>"));

        // Regression test: attribute value containing `<img alt='` must not break quote tracking
        // or skip subsequent `<img>` inlining / remote-URL stripping during portable export.
        let dir = tempfile::TempDir::new().unwrap();
        let img = dir.path().join("ok.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let spoof_md = "<span title=\"<img alt='\">hi</span>\n\n![local](ok.png)\n![tracker](https://tracker.example/after.png)\n";
        let spoof_doc = markdown::render_markdown(spoof_md);
        let spoof_html = export_portable_html(
            "Spoof",
            "light",
            "",
            "",
            &spoof_doc,
            false,
            true,
            Some(dir.path()),
            None,
        );
        assert!(spoof_html.contains("src=\"data:image/png;base64,"));
        assert!(!spoof_html.contains("https://tracker.example/after.png"));
    }

    #[test]
    fn test_dual_dir_precedence_warnings_and_export_roundtrip() {
        let root = TempDir::new().unwrap();
        let shared = root.path().join("Cael").join("themes");
        let app = root.path().join("Cael").join("CaelMark").join("themes");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        std::fs::write(
            shared.join("duo.css"),
            "/* @name: Shared Duo */\nhtml[data-theme=\"light\"] { --bg: #111111; }\n",
        )
        .unwrap();
        std::fs::write(
            app.join("duo.css"),
            "/* @name: App \u{202E}Duo */\nhtml[data-theme=\"light\"] { --bg: #222222; }\n",
        )
        .unwrap();
        std::fs::write(shared.join("bad\u{202E}file.txt"), "nope").unwrap();

        let catalog = load_themes_with_dirs(&app, &shared);
        let duo = catalog.themes.iter().find(|t| t.id == "duo").unwrap();
        assert_eq!(duo.name, "App Duo");
        assert!(duo.is_user);

        let resolved = resolve_theme_css_with_dirs("duo", &app, &shared);
        assert!(resolved.contains("#222222"));

        assert!(!catalog.warnings.is_empty());
        assert!(catalog
            .warnings
            .iter()
            .all(|w| !w.file.contains('\u{202E}') && !w.file.contains('\\')));

        let (suggested, exported) = build_export_theme_css("nord");
        assert_eq!(suggested, "nord-custom.css");
        let out_path = app.join(&suggested);
        write_exported_theme_atomic(&out_path, &exported).unwrap();
        let reloaded = load_themes_with_dirs(&app, &shared);
        let exported_info = reloaded
            .themes
            .iter()
            .find(|t| t.id == "nord-custom")
            .expect("exported theme should load");
        assert!(exported_info.is_user);
        assert!(exported_info.name.contains("(Custom)"));
    }

    #[test]
    fn test_accent_override_css_order_omission_and_hostile_neutralization() {
        let base = "/* base-theme */\nhtml[data-theme=\"light\"] { --accent: #0969da; }";
        let custom = "/* custom-css */\nhtml[data-theme=\"light\"] { --accent: #112233; }";

        // Both default: omits accent override block completely.
        let omitted = compose_theme_with_accent_css(base, "default", "default");
        assert_eq!(omitted, base);
        assert!(!omitted.contains("/* accent overrides */"));

        // Hostile payloads neutralize to default and emit nothing.
        let hostile = compose_theme_with_accent_css(
            base,
            "</style><script>alert(1)</script>",
            "#fff; background:url(https://evil.example)",
        );
        assert_eq!(hostile, base);
        assert!(!hostile.contains("<script"));
        assert!(!hostile.contains("evil.example"));

        // Valid light/dark overrides sit strictly between base theme CSS and custom.css.
        let doc = render_markdown("# Accent Export");
        let with_accent = compose_theme_with_accent_css(base, "emerald", "#f5b83d");
        let html = export_standalone_html("Accent Doc", "light", &with_accent, custom, &doc, false);
        let base_pos = html.find("/* base-theme */").expect("base theme missing");
        let accent_pos = html
            .find("/* accent overrides */")
            .expect("accent overrides missing");
        let custom_pos = html.find("/* custom-css */").expect("custom css missing");
        assert!(base_pos < accent_pos, "base must precede accent");
        assert!(accent_pos < custom_pos, "accent must precede custom.css");
        assert!(html.contains("--accent: #0d7a52;"));
        assert!(html.contains("--accent: #f5b83d;"));
    }
}
