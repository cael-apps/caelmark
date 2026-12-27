use crate::protocol::is_unc_path_str;
use comrak::adapters::{SyntaxHighlightMeta, SyntaxHighlighterAdapter};
use comrak::nodes::{Ast, AstNode, NodeLink, NodeValue};
use comrak::options::Plugins;
use comrak::{parse_document, Anchorizer, Arena, Options};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

pub const MAX_MARKDOWN_FILE_BYTES: u64 = 25 * 1024 * 1024;
use syntect::html::{css_for_theme_with_class_style, ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use two_face::theme::EmbeddedThemeName;

const MDFILE_PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'\\')
    .add(b'^')
    .add(b'|');

const WIKILINK_ENCODE_SET: &AsciiSet = &MDFILE_PATH_ENCODE_SET
    .add(b'(')
    .add(b')')
    .add(b'[')
    .add(b']')
    .add(b'\'')
    .add(b'&');

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FrontmatterEntry {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TocEntry {
    pub level: u8,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedDocument {
    pub html_body: String,
    pub frontmatter: Vec<FrontmatterEntry>,
    pub raw_frontmatter: Option<String>,
    pub toc: Vec<TocEntry>,
    pub has_math: bool,
    pub has_mermaid: bool,
    pub remote_image_count: usize,
    pub word_count: usize,
    pub reading_minutes: u32,
    pub render_time_us: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOptions {
    pub sourcepos: bool,
    pub enable_wikilinks: bool,
}

pub fn read_markdown_file(path: &Path) -> std::io::Result<String> {
    read_markdown_file_with_limit(path, MAX_MARKDOWN_FILE_BYTES)
}

pub fn read_markdown_file_with_limit(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let size_err = || {
        let label = if max_bytes >= 1024 * 1024 {
            format!("{} MB", max_bytes / (1024 * 1024))
        } else {
            format!("{max_bytes} bytes")
        };
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("File exceeds maximum supported size ({label})."),
        )
    };

    let file = std::fs::File::open(path)?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > max_bytes {
            return Err(size_err());
        }
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(size_err());
    }

    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string())
}

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(two_face::syntax::extra_newlines)
}

fn find_syntax<'a>(ps: &'a SyntaxSet, lang: Option<&str>) -> &'a SyntaxReference {
    let Some(raw) = lang.map(str::trim).filter(|s| !s.is_empty()) else {
        return ps.find_syntax_plain_text();
    };
    let token = raw.split([' ', '\t', ',']).next().unwrap_or(raw);
    if let Some(s) = ps.find_syntax_by_token(token) {
        return s;
    }
    let mapped = match token.to_ascii_lowercase().as_str() {
        "ts" => Some("TypeScript"),
        "tsx" => Some("TypeScriptReact"),
        "js" | "mjs" | "cjs" => Some("JavaScript"),
        "jsx" => Some("JavaScript (JSX)"),
        "ps1" | "powershell" | "pwsh" => Some("PowerShell"),
        "sh" | "bash" | "zsh" => Some("Bourne Again Shell (bash)"),
        "yml" => Some("YAML"),
        "py" => Some("Python"),
        "rs" => Some("Rust"),
        "cs" | "csharp" => Some("C#"),
        "cpp" | "cxx" | "cc" => Some("C++"),
        _ => None,
    };
    if let Some(name) = mapped {
        if let Some(s) = ps.find_syntax_by_name(name) {
            return s;
        }
    }
    ps.find_syntax_plain_text()
}

fn write_html_escaped(out: &mut dyn fmt::Write, text: &str) -> fmt::Result {
    for ch in text.chars() {
        match ch {
            '&' => out.write_str("&amp;")?,
            '<' => out.write_str("&lt;")?,
            '>' => out.write_str("&gt;")?,
            '"' => out.write_str("&quot;")?,
            '\'' => out.write_str("&#39;")?,
            c => out.write_char(c)?,
        }
    }
    Ok(())
}

const MAX_SYNTECT_BLOCK_BYTES: usize = 256 * 1024;
const MAX_SYNTECT_LINE_BYTES: usize = 4 * 1024;
const MAX_SYNTECT_DOC_BUDGET_BYTES: usize = 1_500_000;

struct ClassedSyntectAdapter {
    remaining_budget: std::sync::atomic::AtomicUsize,
}

impl ClassedSyntectAdapter {
    fn new() -> Self {
        Self {
            remaining_budget: std::sync::atomic::AtomicUsize::new(MAX_SYNTECT_DOC_BUDGET_BYTES),
        }
    }

    fn try_reserve_budget(&self, bytes: usize) -> bool {
        use std::sync::atomic::Ordering;
        let mut cur = self.remaining_budget.load(Ordering::Relaxed);
        loop {
            if bytes > cur {
                return false;
            }
            match self.remaining_budget.compare_exchange_weak(
                cur,
                cur - bytes,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }
}

fn is_mermaid_lang(lang: Option<&str>) -> bool {
    lang.map(str::trim)
        .and_then(|l| l.split([' ', '\t', ',']).next())
        .is_some_and(|tok| tok.eq_ignore_ascii_case("mermaid"))
}

impl SyntaxHighlighterAdapter for ClassedSyntectAdapter {
    fn write_highlighted(
        &self,
        output: &mut dyn fmt::Write,
        highlight: &SyntaxHighlightMeta<'_>,
    ) -> fmt::Result {
        let lang = (!highlight.lang.is_empty()).then_some(highlight.lang);
        if is_mermaid_lang(lang)
            || highlight.code.len() > MAX_SYNTECT_BLOCK_BYTES
            || !self.try_reserve_budget(highlight.code.len())
        {
            return write_html_escaped(output, highlight.code);
        }
        let ps = syntax_set();
        let syntax = find_syntax(ps, lang);
        let mut gen = ClassedHTMLGenerator::new_with_class_style(
            syntax,
            ps,
            ClassStyle::SpacedPrefixed { prefix: "sy-" },
        );
        let mut pending = false;
        let mut out_buf = String::with_capacity(highlight.code.len());
        for line in LinesWithEndings::from(highlight.code) {
            if line.len() > MAX_SYNTECT_LINE_BYTES {
                if pending {
                    out_buf.push_str(&gen.finalize());
                    gen = ClassedHTMLGenerator::new_with_class_style(
                        syntax,
                        ps,
                        ClassStyle::SpacedPrefixed { prefix: "sy-" },
                    );
                    pending = false;
                }
                write_html_escaped(&mut out_buf, line)?;
                continue;
            }
            if gen
                .parse_html_for_line_which_includes_newline(line)
                .is_err()
            {
                return write_html_escaped(output, highlight.code);
            }
            pending = true;
        }
        if pending {
            out_buf.push_str(&gen.finalize());
        }
        output.write_str(&out_buf)
    }

    fn write_pre_tag(
        &self,
        output: &mut dyn fmt::Write,
        highlight: &SyntaxHighlightMeta<'_>,
        mut attributes: BTreeMap<&str, Cow<'_, str>>,
    ) -> fmt::Result {
        let lang = attributes.remove("lang").or_else(|| {
            (!highlight.lang.is_empty()).then(|| Cow::Owned(highlight.lang.to_string()))
        });
        if is_mermaid_lang(lang.as_deref()) {
            attributes.insert("class", Cow::Borrowed("mermaid"));
        } else if let Some(l) = lang {
            if !l.is_empty() {
                attributes.insert("data-lang", l);
            }
        }
        comrak::html::write_opening_tag(output, "pre", attributes)
    }

    fn write_code_tag(
        &self,
        output: &mut dyn fmt::Write,
        _highlight: &SyntaxHighlightMeta<'_>,
        attributes: BTreeMap<&str, Cow<'_, str>>,
    ) -> fmt::Result {
        comrak::html::write_opening_tag(output, "code", attributes)
    }
}

fn scope_syntect_css(raw_css: &str, scope: &str) -> String {
    let mut out = String::with_capacity(raw_css.len() * 2);
    for line in raw_css.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((selectors, rest)) = trimmed.split_once('{') {
            if selectors.trim_start().starts_with('@') {
                out.push_str(trimmed);
                out.push('\n');
                continue;
            }
            let scoped_selectors: Vec<String> = selectors
                .split(',')
                .map(|s| {
                    let s = s.trim();
                    if s == ".sy-code" {
                        format!("{scope} pre code")
                    } else {
                        format!("{scope} {s}")
                    }
                })
                .collect();
            out.push_str(&scoped_selectors.join(", "));
            out.push_str(" {");
            out.push_str(rest);
            out.push('\n');
        } else {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

pub fn syntax_theme_css() -> &'static str {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let themes = two_face::theme::extra();
        let light = themes.get(EmbeddedThemeName::OneHalfLight);
        let dark = themes.get(EmbeddedThemeName::OneHalfDark);
        let class_style = ClassStyle::SpacedPrefixed { prefix: "sy-" };

        let light_raw = css_for_theme_with_class_style(light, class_style).unwrap_or_default();
        let dark_raw = css_for_theme_with_class_style(dark, class_style).unwrap_or_default();

        let mut combined = String::new();
        combined.push_str(&scope_syntect_css(&light_raw, "html[data-theme=\"light\"]"));
        combined.push('\n');
        combined.push_str(&scope_syntect_css(&dark_raw, "html[data-theme=\"dark\"]"));
        combined.push_str("\n@media print {\n");
        combined.push_str(&scope_syntect_css(
            &light_raw,
            "html[data-theme][data-print-force-light=\"true\"]",
        ));
        combined.push_str("}\n");
        combined
    })
}

fn parse_yaml_frontmatter(raw: &str) -> (Vec<FrontmatterEntry>, Option<String>) {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix("---").unwrap_or(trimmed).trim_end();
    let stripped = stripped.strip_suffix("---").unwrap_or(stripped).trim();
    if stripped.is_empty() {
        return (Vec::new(), None);
    }

    let mut entries: Vec<FrontmatterEntry> = Vec::new();
    for line in stripped.lines() {
        let line_trim = line.trim();
        if line_trim.is_empty() || line_trim.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some((k, v)) = line_trim.split_once(':') {
                let key = k.trim().to_string();
                let val = v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                if !key.is_empty() {
                    entries.push(FrontmatterEntry { key, value: val });
                }
            }
        } else if let Some(item) = line_trim.strip_prefix("- ") {
            if let Some(last) = entries.last_mut() {
                let clean = item.trim().trim_matches(|c| c == '"' || c == '\'');
                if last.value.is_empty() {
                    last.value.push_str(clean);
                } else {
                    last.value.push_str(", ");
                    last.value.push_str(clean);
                }
            }
        }
    }

    (entries, Some(stripped.to_string()))
}

fn collect_heading_text<'a>(node: &'a AstNode<'a>, out: &mut String) {
    match &node.data.borrow().value {
        NodeValue::Text(t) => {
            out.push_str(t.as_ref());
        }
        NodeValue::Code(comrak::nodes::NodeCode { literal, .. }) => {
            out.push_str(literal);
        }
        NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
        NodeValue::Math(m) => out.push_str(&m.literal),
        _ => {
            for child in node.children() {
                collect_heading_text(child, out);
            }
        }
    }
}

fn rewrite_img_src(raw_src: &str) -> Option<String> {
    let trimmed = raw_src.trim();
    if trimmed.is_empty() || is_unc_path_str(trimmed) || trimmed.starts_with('\\') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("http://")
        || lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
        || lower.starts_with("mdfile:")
        || lower.starts_with("mdapp:")
    {
        return None;
    }
    let decoded = percent_decode_str(trimmed)
        .decode_utf8()
        .map(Cow::into_owned)
        .unwrap_or_else(|_| trimmed.to_string());
    if is_unc_path_str(&decoded) || decoded.starts_with('\\') || decoded.contains(':') {
        return None;
    }
    let slash_norm = decoded.replace('\\', "/");
    let origin = crate::protocol::MDFILE_ORIGIN;
    if let Some(rest) = slash_norm.strip_prefix('/') {
        let mut parts: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            return None;
        }
        let normalized = parts.join("/");
        let encoded = utf8_percent_encode(&normalized, MDFILE_PATH_ENCODE_SET).to_string();
        Some(format!("{origin}/root/{encoded}"))
    } else {
        let mut up: usize = 0;
        let mut parts: Vec<&str> = Vec::new();
        for seg in slash_norm.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        up += 1;
                    }
                }
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            return None;
        }
        let normalized = parts.join("/");
        let encoded = utf8_percent_encode(&normalized, MDFILE_PATH_ENCODE_SET).to_string();
        if up == 0 {
            Some(format!("{origin}/rel/{encoded}"))
        } else {
            Some(format!("{origin}/up/{up}/{encoded}"))
        }
    }
}

fn is_srcset_descriptor(token: &str) -> bool {
    let t = token.trim();
    if let Some(num) = t.strip_suffix(['w', 'W']) {
        return !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit());
    }
    if let Some(num) = t.strip_suffix(['x', 'X']) {
        let mut dots = 0u8;
        let valid = !num.is_empty()
            && num.bytes().all(|b| {
                if b == b'.' {
                    dots += 1;
                    dots <= 1
                } else {
                    b.is_ascii_digit()
                }
            });
        return valid && !num.starts_with('.') && !num.ends_with('.');
    }
    false
}

fn rewrite_srcset(raw: &str) -> Option<String> {
    let mut out = Vec::new();
    for entry in crate::util::split_srcset_candidates(raw) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (url, desc) = match trimmed.rsplit_once(char::is_whitespace) {
            Some((head, tail)) if is_srcset_descriptor(tail) => (head.trim(), Some(tail.trim())),
            _ => (trimmed, None),
        };
        let Some(rewritten) = rewrite_img_src(url) else {
            continue;
        };
        match desc {
            Some(d) => out.push(format!("{rewritten} {d}")),
            None => out.push(rewritten),
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join(", "))
    }
}

/// Filters SVG paint server attributes (`fill` / `stroke`): blocks any external `url(...)`
/// reference while allowing normal colors and local `#id` fragment references (prefixed to match
/// `user-content-` ID rewriting).
pub(crate) fn sanitize_svg_paint_attr<'a>(
    value: &'a str,
    prefix_ids: bool,
) -> Option<Cow<'a, str>> {
    // Reject CSS backslash escapes and comments so tokens like `\75 rl(...)` or `u/**/rl(...)`
    // cannot bypass the `url(` check.
    if value.contains('\\') || value.contains("/*") {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("image(") || lower.contains("image-set(") || lower.contains("src(") {
        return None;
    }
    if !lower.contains("url(") {
        return Some(Cow::Borrowed(value));
    }
    let trimmed = value.trim();
    let rest = trimmed
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("url("))
        .map(|_| &trimmed[4..])?;
    let inner = rest.strip_suffix(')')?.trim();
    let inner = inner
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(inner)
        .trim();
    let frag = inner.strip_prefix('#')?;
    if frag.is_empty()
        || !frag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    if !prefix_ids || frag.starts_with("user-content-") {
        Some(Cow::Owned(format!("url(#{frag})")))
    } else {
        Some(Cow::Owned(format!("url(#user-content-{frag})")))
    }
}

fn is_valid_sourcepos(value: &str) -> bool {
    let Some((start, end)) = value.split_once('-') else {
        return false;
    };
    let parse_pair = |pair: &str| -> Option<(u32, u32)> {
        let (line_s, col_s) = pair.split_once(':')?;
        if line_s.is_empty()
            || line_s.len() > 7
            || !line_s.bytes().all(|b| b.is_ascii_digit())
            || col_s.is_empty()
            || col_s.len() > 7
            || !col_s.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let line = line_s.parse::<u32>().ok()?;
        let col = col_s.parse::<u32>().ok()?;
        if line == 0 || line > 1_000_000 || col == 0 || col > 1_000_000 {
            return None;
        }
        Some((line, col))
    };
    match (parse_pair(start), parse_pair(end)) {
        (Some((sl, _)), Some((el, _))) => el >= sl,
        _ => false,
    }
}

fn sanitize_html(raw_html: &str, task_nonce: Option<&str>) -> (String, usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let remote_images = Arc::new(AtomicUsize::new(0));
    let remote_images_cb = Arc::clone(&remote_images);
    let task_prefix = task_nonce.map(|n| format!("{n}:"));
    let mut builder = ammonia::Builder::default();

    let extra_tags = [
        "details",
        "summary",
        "table",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "colgroup",
        "col",
        "img",
        "picture",
        "source",
        "figure",
        "figcaption",
        "kbd",
        "sub",
        "sup",
        "mark",
        "del",
        "ins",
        "abbr",
        "input",
        "section",
        "div",
        "span",
        "hr",
        "br",
        "dl",
        "dt",
        "dd",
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
        "desc",
    ];
    builder.add_tags(extra_tags);

    let generic_attrs = [
        "class",
        "id",
        "dir",
        "lang",
        "title",
        "aria-hidden",
        "aria-label",
        "data-lang",
        "data-sourcepos",
        "data-footnote-ref",
        "data-footnote-backref",
        "style",
    ];
    builder.add_generic_attributes(generic_attrs);

    builder.add_tag_attributes("div", ["align", "data-math-style"]);
    builder.add_tag_attributes("span", ["data-math-style"]);
    builder.add_tag_attributes("code", ["data-math-style"]);
    builder.add_tag_attributes("p", ["align"]);
    builder.add_tag_attributes("h1", ["align"]);
    builder.add_tag_attributes("h2", ["align"]);
    builder.add_tag_attributes("h3", ["align"]);
    builder.add_tag_attributes("h4", ["align"]);
    builder.add_tag_attributes("details", ["open"]);
    builder.add_tag_attributes("ol", ["start", "reversed", "type"]);
    builder.add_tag_attributes("li", ["value"]);
    builder.add_tag_attributes("th", ["align", "valign", "colspan", "rowspan", "scope"]);
    builder.add_tag_attributes("td", ["align", "valign", "colspan", "rowspan"]);
    builder.add_tag_attributes(
        "img",
        ["src", "alt", "title", "width", "height", "align", "loading"],
    );
    builder.add_tag_attributes("source", ["srcset", "media", "type"]);
    builder.add_tag_attributes("input", ["type", "disabled", "checked"]);
    if task_prefix.is_some() {
        builder.add_tag_attributes("span", ["data-cm-task"]);
    }
    builder.add_tag_attributes(
        "svg",
        [
            "viewBox",
            "xmlns",
            "width",
            "height",
            "fill",
            "stroke",
            "aria-hidden",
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
                "points",
                "fill",
                "stroke",
                "stroke-width",
                "stroke-linecap",
                "stroke-linejoin",
                "transform",
                "opacity",
                "fill-rule",
                "clip-rule",
                "offset",
                "stop-color",
                "stop-opacity",
                "gradientUnits",
            ],
        );
    }

    let safe_styles: HashSet<&str> = [
        "color",
        "background-color",
        "text-align",
        "vertical-align",
        "font-weight",
        "font-style",
        "text-decoration",
        "width",
        "max-width",
        "height",
        "margin",
        "padding",
        "border",
        "display",
    ]
    .into_iter()
    .collect();
    builder.filter_style_properties(safe_styles);

    let mut schemes = HashSet::new();
    schemes.insert("http");
    schemes.insert("https");
    schemes.insert("mailto");
    builder.url_schemes(schemes);
    builder.url_relative(ammonia::UrlRelative::PassThrough);
    builder.link_rel(Some("noopener noreferrer"));

    builder.attribute_filter(
        move |element, attribute, value| match (element, attribute) {
            ("img", "src") => {
                let rewritten = rewrite_img_src(value);
                if let Some(ref url) = rewritten {
                    if url.to_ascii_lowercase().starts_with("https://") {
                        remote_images_cb.fetch_add(1, Ordering::Relaxed);
                    }
                }
                rewritten.map(Cow::Owned)
            }
            ("source", "srcset") => {
                let rewritten = rewrite_srcset(value);
                if let Some(ref val) = rewritten {
                    let count = crate::util::split_srcset_candidates(val)
                        .into_iter()
                        .filter(|part| part.trim().to_ascii_lowercase().starts_with("https://"))
                        .count();
                    if count > 0 {
                        remote_images_cb.fetch_add(count, Ordering::Relaxed);
                    }
                }
                rewritten.map(Cow::Owned)
            }
            ("input", "type") => {
                if value.eq_ignore_ascii_case("checkbox") {
                    Some(Cow::Borrowed("checkbox"))
                } else {
                    None
                }
            }
            ("input", "disabled") => Some(Cow::Borrowed("")),
            ("span", "data-cm-task") => {
                if let Some(ref prefix) = task_prefix {
                    if let Some(rest) = value.strip_prefix(prefix.as_str()) {
                        if !rest.is_empty()
                            && rest.len() <= 8
                            && rest.bytes().all(|b| b.is_ascii_digit())
                        {
                            return Some(Cow::Borrowed(value));
                        }
                    }
                }
                None
            }
            (_, "data-math-style") => {
                if value == "inline" || value == "display" {
                    Some(Cow::Borrowed(value))
                } else {
                    None
                }
            }
            (_, "data-sourcepos") => is_valid_sourcepos(value).then_some(Cow::Borrowed(value)),
            (_, "class") => filter_allowed_classes(value).map(Cow::Owned),
            (_, "href" | "cite") => {
                if is_unc_path_str(value) {
                    None
                } else {
                    Some(Cow::Borrowed(value))
                }
            }
            (_, "style") => {
                // Defense-in-depth: even though `filter_style_properties` restricts allowed
                // properties today, never allow URL-bearing functions inside inline styles.
                let lower = value.to_ascii_lowercase();
                let compact: String = lower
                    .chars()
                    .filter(|c| !c.is_ascii_whitespace() && *c != '\\')
                    .collect();
                if compact.contains("url(")
                    || compact.contains("image(")
                    || compact.contains("image-set(")
                    || compact.contains("src(")
                    || compact.contains("expression(")
                {
                    None
                } else {
                    Some(Cow::Borrowed(value))
                }
            }
            (_, "fill" | "stroke") => sanitize_svg_paint_attr(value, true),
            (_, "id") => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.starts_with("user-content-") {
                    Some(Cow::Borrowed(trimmed))
                } else {
                    Some(Cow::Owned(format!("user-content-{trimmed}")))
                }
            }
            _ => Some(Cow::Borrowed(value)),
        },
    );

    (
        builder.clean(raw_html).to_string(),
        remote_images.load(Ordering::Relaxed),
    )
}

fn is_allowed_class_token(tok: &str) -> bool {
    if tok.is_empty()
        || !tok
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return false;
    }
    matches!(
        tok,
        "markdown-alert"
            | "markdown-alert-title"
            | "markdown-alert-note"
            | "markdown-alert-tip"
            | "markdown-alert-important"
            | "markdown-alert-warning"
            | "markdown-alert-caution"
            | "mermaid"
            | "task-list-item"
            | "task-list-item-checkbox"
            | "footnotes"
            | "footnote-definition"
            | "footnote-ref"
            | "footnote-backref"
            | "anchor"
            | "math"
            | "math-inline"
            | "math-display"
            | "alert-icon"
    ) || tok.starts_with("sy-")
        || tok.starts_with("language-")
        || tok.starts_with("footnote-")
}

fn filter_allowed_classes(value: &str) -> Option<String> {
    let kept: Vec<&str> = value
        .split_ascii_whitespace()
        .filter(|tok| is_allowed_class_token(tok))
        .collect();
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(" "))
    }
}

fn inject_alert_icons(html: String) -> String {
    if !html.contains("markdown-alert") {
        return html;
    }
    const ALERTS: [(&str, &str); 5] = [
        (
            "markdown-alert-note",
            r#"<svg class="alert-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M0 8a8 8 0 1 1 16 0A8 8 0 0 1 0 8Zm8-6.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM6.5 7.75A.75.75 0 0 1 7.25 7h1a.75.75 0 0 1 .75.75v2.75h.25a.75.75 0 0 1 0 1.5h-2a.75.75 0 0 1 0-1.5h.25v-2h-.25a.75.75 0 0 1-.75-.75ZM8 6a1 1 0 1 1 0-2 1 1 0 0 1 0 2Z"></path></svg>"#,
        ),
        (
            "markdown-alert-tip",
            r#"<svg class="alert-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M8 1.5c-2.363 0-4 1.69-4 3.75 0 .984.424 1.625.984 2.304l.214.253c.223.264.47.556.673.848.284.411.537.896.621 1.49a.75.75 0 0 1-1.484.211c-.04-.282-.163-.547-.37-.847a8.456 8.456 0 0 0-.542-.68c-.084-.1-.173-.205-.268-.32C3.201 7.75 2.5 6.766 2.5 5.25 2.5 2.31 4.863 0 8 0s5.5 2.31 5.5 5.25c0 1.516-.701 2.5-1.328 3.259-.095.115-.184.22-.268.319-.207.245-.383.453-.541.681-.208.3-.33.565-.37.847a.751.751 0 0 1-1.485-.212c.084-.593.337-1.078.621-1.489.203-.292.45-.584.673-.848.075-.088.147-.173.213-.253.561-.679.985-1.32.985-2.304 0-2.06-1.637-3.75-4-3.75ZM5.75 12h4.5a.75.75 0 0 1 0 1.5h-4.5a.75.75 0 0 1 0-1.5ZM6 15.25a.75.75 0 0 1 .75-.75h2.5a.75.75 0 0 1 0 1.5h-2.5a.75.75 0 0 1-.75-.75Z"></path></svg>"#,
        ),
        (
            "markdown-alert-important",
            r#"<svg class="alert-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M0 1.75C0 .784.784 0 1.75 0h12.5C15.216 0 16 .784 16 1.75v9.5A1.75 1.75 0 0 1 14.25 13H8.06l-2.573 2.573A1.458 1.458 0 0 1 3 14.543V13H1.75A1.75 1.75 0 0 1 0 11.25Zm1.75-.25a.25.25 0 0 0-.25.25v9.5c0 .138.112.25.25.25h2a.75.75 0 0 1 .75.75v2.19l2.72-2.72a.749.749 0 0 1 .53-.22h6.5a.25.25 0 0 0 .25-.25v-9.5a.25.25 0 0 0-.25-.25Zm7 2.25v2.5a.75.75 0 0 1-1.5 0v-2.5a.75.75 0 0 1 1.5 0ZM9 9a1 1 0 1 1-2 0 1 1 0 0 1 2 0Z"></path></svg>"#,
        ),
        (
            "markdown-alert-warning",
            r#"<svg class="alert-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M6.457 1.047c.659-1.234 2.427-1.234 3.086 0l6.082 11.378A1.75 1.75 0 0 1 14.082 15H1.918a1.75 1.75 0 0 1-1.543-2.575Zm1.763.707a.25.25 0 0 0-.44 0L1.698 13.132a.25.25 0 0 0 .22.368h12.164a.25.25 0 0 0 .22-.368Zm.53 3.996v2.5a.75.75 0 0 1-1.5 0v-2.5a.75.75 0 0 1 1.5 0ZM9 11a1 1 0 1 1-2 0 1 1 0 0 1 2 0Z"></path></svg>"#,
        ),
        (
            "markdown-alert-caution",
            r#"<svg class="alert-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M4.47.22A.749.749 0 0 1 5 0h6c.199 0 .389.079.53.22l4.25 4.25c.141.14.22.331.22.53v6a.749.749 0 0 1-.22.53l-4.25 4.25A.749.749 0 0 1 11 16H5a.749.749 0 0 1-.53-.22L.22 11.53A.749.749 0 0 1 0 11V5c0-.199.079-.389.22-.53Zm.84 1.28L1.5 5.31v5.38l3.81 3.81h5.38l3.81-3.81V5.31L10.69 1.5ZM8 4a.75.75 0 0 1 .75.75v3.5a.75.75 0 0 1-1.5 0v-3.5A.75.75 0 0 1 8 4Zm0 8a1 1 0 1 1 0-2 1 1 0 0 1 0 2Z"></path></svg>"#,
        ),
    ];

    const PREFIX: &str = "<div class=\"markdown-alert ";
    const TITLE_TAG: &str = "<p class=\"markdown-alert-title\">";

    let mut out = String::with_capacity(html.len() + 512);
    let mut copied = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find(PREFIX) {
        let start = pos + rel;
        let after_prefix = start + PREFIX.len();
        let rest = &html[after_prefix..];
        let mut matched_svg: Option<(usize, &str)> = None;
        for (cls, svg) in ALERTS {
            if let Some(after_cls) = rest.strip_prefix(cls) {
                let tail_offset = after_prefix + cls.len();
                if let Some(after_quote) = after_cls.strip_prefix('"') {
                    if let Some(gt_rel) = after_quote.find('>') {
                        if !after_quote[..gt_rel].contains('<') {
                            let after_gt = &after_quote[gt_rel + 1..];
                            let ws_len = usize::from(after_gt.starts_with('\n'));
                            if after_gt[ws_len..].starts_with(TITLE_TAG) {
                                matched_svg = Some((
                                    tail_offset + 1 + gt_rel + 1 + ws_len + TITLE_TAG.len(),
                                    svg,
                                ));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if let Some((insert_at, svg)) = matched_svg {
            out.push_str(&html[copied..insert_at]);
            out.push_str(svg);
            copied = insert_at;
            pos = insert_at;
        } else {
            pos = after_prefix;
        }
    }
    if copied == 0 {
        return html;
    }
    out.push_str(&html[copied..]);
    out
}

fn encode_wikilink_href(file_part: &str, frag_part: Option<&str>) -> Option<String> {
    if file_part.is_empty()
        || is_unc_path_str(file_part)
        || file_part.contains(':')
        || file_part.chars().any(|c| c.is_control())
    {
        return None;
    }
    let normalized_file = file_part.replace('\\', "/");
    let lower = normalized_file.to_ascii_lowercase();
    let href_file = if lower.ends_with(".md")
        || lower.ends_with(".markdown")
        || lower.ends_with(".mdown")
        || lower.ends_with(".mkd")
    {
        normalized_file
    } else {
        format!("{normalized_file}.md")
    };
    let encoded_file = href_file
        .split('/')
        .map(|seg| utf8_percent_encode(seg, WIKILINK_ENCODE_SET).to_string())
        .collect::<Vec<_>>()
        .join("/");
    let href = match frag_part.filter(|h| !h.is_empty()) {
        Some(h) => {
            let slug = h.replace(' ', "-").to_ascii_lowercase();
            let encoded_frag = utf8_percent_encode(&slug, WIKILINK_ENCODE_SET).to_string();
            format!("{encoded_file}#{encoded_frag}")
        }
        None => encoded_file,
    };
    Some(href)
}

enum WikiSegment<'a> {
    Text(&'a str),
    Link { href: String, label: &'a str },
}

fn split_wikilink_segments(text: &str) -> Option<Vec<WikiSegment<'_>>> {
    if !text.contains("[[") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut plain_start = 0usize;
    let mut i = 0usize;
    let mut found_any = false;
    let mut cached_close: Option<usize> = None;

    while i + 1 < bytes.len() {
        if bytes[i] == b'[' && bytes[i + 1] == b'[' {
            let prev_is_bang = i > 0 && bytes[i - 1] == b'!';
            if !prev_is_bang {
                if cached_close.is_none_or(|c| c < i + 2) {
                    cached_close = text[i + 2..].find("]]").map(|rel| i + 2 + rel);
                }
                let Some(close_pos) = cached_close else {
                    break;
                };
                let inner = &text[i + 2..close_pos];
                if !inner.is_empty()
                    && !inner.contains('[')
                    && !inner.contains(']')
                    && !inner.contains('\n')
                    && !inner.contains('\r')
                {
                    let (raw_target, raw_label) = match inner.split_once('|') {
                        Some((t, l)) => (t.trim(), Some(l.trim())),
                        None => (inner.trim(), None),
                    };
                    let (file_part, frag_part) = match raw_target.split_once('#') {
                        Some((f, h)) => (f.trim(), Some(h.trim())),
                        None => (raw_target, None),
                    };
                    if let Some(href) = encode_wikilink_href(file_part, frag_part) {
                        if i > plain_start {
                            segments.push(WikiSegment::Text(&text[plain_start..i]));
                        }
                        let label = raw_label.filter(|l| !l.is_empty()).unwrap_or(raw_target);
                        segments.push(WikiSegment::Link { href, label });
                        found_any = true;
                        i = close_pos + 2;
                        plain_start = i;
                        cached_close = None;
                        continue;
                    }
                }
                // No valid wikilink starts at `i` for this `close_pos`: jump straight to the
                // rightmost `[[` strictly between `i` and `close_pos`, or past `close_pos + 2`.
                if let Some(next_open_rel) = text[i + 1..close_pos].rfind("[[") {
                    i = i + 1 + next_open_rel;
                } else {
                    i = close_pos + 2;
                    cached_close = None;
                }
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    if !found_any {
        return None;
    }
    if plain_start < text.len() {
        segments.push(WikiSegment::Text(&text[plain_start..]));
    }
    Some(segments)
}

/// Transforms `[[Target]]`, `[[Target|Label]]`, and `[[Target#Heading]]` inside Comrak
/// `NodeValue::Text` AST nodes so code blocks (fenced of any length or indented), inline code
/// spans, YAML frontmatter, HTML blocks, and existing links/images are automatically skipped.
fn transform_wikilinks_ast<'a>(arena: &'a Arena<'a>, root: &'a AstNode<'a>) {
    fn collect_text_nodes<'a>(node: &'a AstNode<'a>, out: &mut Vec<&'a AstNode<'a>>) {
        let data = node.data.borrow();
        match &data.value {
            NodeValue::Link(_)
            | NodeValue::Image(_)
            | NodeValue::Code(_)
            | NodeValue::CodeBlock(_)
            | NodeValue::Math(_)
            | NodeValue::HtmlBlock(_)
            | NodeValue::HtmlInline(_)
            | NodeValue::FrontMatter(_) => return,
            NodeValue::Text(t) if t.contains("[[") => {
                out.push(node);
                return;
            }
            _ => {}
        }
        drop(data);
        for child in node.children() {
            collect_text_nodes(child, out);
        }
    }

    let mut targets = Vec::new();
    collect_text_nodes(root, &mut targets);

    for node in targets {
        let (literal, start_pos) = {
            let data = node.data.borrow();
            match &data.value {
                NodeValue::Text(t) => (t.to_string(), data.sourcepos.start),
                _ => continue,
            }
        };
        let Some(segments) = split_wikilink_segments(&literal) else {
            continue;
        };
        for seg in segments {
            match seg {
                WikiSegment::Text(chunk) => {
                    let text_node = arena.alloc(comrak::arena_tree::Node::new(RefCell::new(
                        Ast::new(NodeValue::Text(chunk.to_string().into()), start_pos),
                    )));
                    node.insert_before(text_node);
                }
                WikiSegment::Link { href, label } => {
                    let mut link = NodeLink::default();
                    link.url = href;
                    let link_node = arena.alloc(comrak::arena_tree::Node::new(RefCell::new(
                        Ast::new(NodeValue::Link(Box::new(link)), start_pos),
                    )));
                    let label_node = arena.alloc(comrak::arena_tree::Node::new(RefCell::new(
                        Ast::new(NodeValue::Text(label.to_string().into()), start_pos),
                    )));
                    link_node.append(label_node);
                    node.insert_before(link_node);
                }
            }
        }
        node.detach();
    }
}

fn generate_task_nonce() -> String {
    let mut raw = [0u8; 16];
    if getrandom::fill(&mut raw).is_err() {
        static FALLBACK_CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let ctr = FALLBACK_CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = u64::from(std::process::id());
        let lo = (t as u64) ^ ctr.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let hi = ((t >> 64) as u64) ^ pid.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        raw[..8].copy_from_slice(&lo.to_le_bytes());
        raw[8..].copy_from_slice(&hi.to_le_bytes());
    }
    let mut hex = String::with_capacity(32);
    for b in raw {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn inject_task_lines(html: String, task_nonce: Option<&str>) -> String {
    let Some(nonce) = task_nonce else {
        return html;
    };
    let marker_prefix = format!("<span data-cm-task=\"{nonce}:");
    if !html.contains(&marker_prefix) {
        return html;
    }
    const MARKER_SUFFIX: &str = "\"></span>";
    let mut out = String::with_capacity(html.len() + 64);
    let mut cursor = 0usize;
    while let Some(rel) = html[cursor..].find(&marker_prefix) {
        let abs = cursor + rel;
        let line_start = abs + marker_prefix.len();
        let Some(end_rel) = html[line_start..].find(MARKER_SUFFIX) else {
            break;
        };
        let line_str = &html[line_start..line_start + end_rel];
        out.push_str(&html[cursor..abs]);

        // Attach `data-task-line` strictly to the immediately preceding Comrak checkbox `<input>`.
        if !line_str.is_empty() && line_str.bytes().all(|b| b.is_ascii_digit()) {
            let trimmed_len = out
                .trim_end_matches(|c: char| c.is_ascii_whitespace())
                .len();
            if trimmed_len > 0 && out.as_bytes()[trimmed_len - 1] == b'>' {
                let mut search_from = trimmed_len.saturating_sub(180);
                while search_from < trimmed_len && !out.is_char_boundary(search_from) {
                    search_from += 1;
                }
                if let Some(tag_rel) = out[search_from..trimmed_len].rfind("<input ") {
                    let tag_start = search_from + tag_rel;
                    let tag_slice = &out[tag_start..trimmed_len];
                    if tag_slice.contains("type=\"checkbox\"")
                        && !tag_slice.contains("data-task-line=")
                    {
                        let insert_at =
                            if trimmed_len >= 2 && out.as_bytes()[trimmed_len - 2] == b'/' {
                                trimmed_len - 2
                            } else {
                                trimmed_len - 1
                            };
                        let attr = format!(" data-task-line=\"{line_str}\"");
                        out.insert_str(insert_at, &attr);
                    }
                }
            }
        }

        cursor = line_start + end_rel + MARKER_SUFFIX.len();
    }
    out.push_str(&html[cursor..]);
    out
}

/// Toggles a GFM task-list checkbox (`[ ]` ↔ `[x]`) on the given 1-based line number.
/// Verifies via Comrak AST that the target line is a genuine GFM `TaskItem` (never inside
/// YAML frontmatter or fenced/indented code blocks), and preserves indentation, list markers,
/// and original line endings.
pub fn toggle_task_checkbox_line(raw_markdown: &str, one_based_line: usize) -> Option<String> {
    if one_based_line == 0 {
        return None;
    }
    let stripped = raw_markdown
        .strip_prefix('\u{FEFF}')
        .unwrap_or(raw_markdown);
    let mut options = Options::default();
    options.extension.tasklist = true;
    options.extension.front_matter_delimiter = Some("---".to_string());
    let arena = Arena::new();
    let root = parse_document(&arena, stripped, &options);
    let is_real_task = root.descendants().any(|n| {
        let d = n.data.borrow();
        matches!(d.value, NodeValue::TaskItem(_)) && d.sourcepos.start.line == one_based_line
    });
    if !is_real_task {
        return None;
    }

    let mut out = String::with_capacity(raw_markdown.len());
    let mut toggled = false;
    for (idx, line) in raw_markdown.split_inclusive('\n').enumerate() {
        if idx + 1 != one_based_line {
            out.push_str(line);
            continue;
        }
        let line_body = if idx == 0 {
            line.strip_prefix('\u{FEFF}').unwrap_or(line)
        } else {
            line
        };
        let bom_len = line.len() - line_body.len();
        let bytes = line_body.as_bytes();
        let mut pos = 0usize;
        // Skip leading whitespace and optional blockquote `>` markers.
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'>') {
            pos += 1;
        }
        // Match bullet marker (`-`, `*`, `+`) or ordered list marker (`1.` / `1)`).
        let after_marker = if pos < bytes.len() && matches!(bytes[pos], b'-' | b'*' | b'+') {
            pos + 1
        } else {
            let num_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos > num_start && pos < bytes.len() && matches!(bytes[pos], b'.' | b')') {
                pos + 1
            } else {
                return None;
            }
        };
        let mut cb = after_marker;
        if cb >= bytes.len() || !matches!(bytes[cb], b' ' | b'\t') {
            return None;
        }
        while cb < bytes.len() && matches!(bytes[cb], b' ' | b'\t') {
            cb += 1;
        }
        if cb + 2 >= bytes.len() || bytes[cb] != b'[' || bytes[cb + 2] != b']' {
            return None;
        }
        let replacement = match bytes[cb + 1] {
            b' ' => 'x',
            b'x' | b'X' => ' ',
            _ => return None,
        };
        out.push_str(&line[..bom_len + cb + 1]);
        out.push(replacement);
        out.push_str(&line[bom_len + cb + 2..]);
        toggled = true;
    }
    toggled.then_some(out)
}

pub fn render_markdown(raw: &str) -> RenderedDocument {
    render_markdown_with_options(raw, RenderOptions::default())
}

pub fn render_markdown_with_sourcepos(raw: &str, sourcepos: bool) -> RenderedDocument {
    render_markdown_with_options(
        raw,
        RenderOptions {
            sourcepos,
            enable_wikilinks: false,
        },
    )
}

pub fn render_markdown_with_options(raw: &str, render_opts: RenderOptions) -> RenderedDocument {
    let render_start = std::time::Instant::now();
    let clean_raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);

    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.superscript = true;
    options.extension.subscript = true;
    options.extension.footnotes = true;
    options.extension.description_lists = true;
    options.extension.front_matter_delimiter = Some("---".to_string());
    options.extension.header_id_prefix = Some(String::new());
    options.extension.header_id_prefix_in_href = true;
    options.extension.math_dollars = true;
    options.extension.math_code = true;
    options.extension.alerts = true;

    options.parse.smart = false;
    options.render.r#unsafe = true;
    options.render.github_pre_lang = true;
    options.render.sourcepos = render_opts.sourcepos;

    let mut frontmatter = Vec::new();
    let mut raw_frontmatter = None;
    let mut toc = Vec::new();
    let mut has_math = false;
    let mut has_mermaid = false;
    let mut word_count: usize = 0;
    let mut task_nonce = None;
    let mut raw_html = String::new();

    {
        let arena = Arena::new();
        let root = parse_document(&arena, clean_raw, &options);

        if render_opts.enable_wikilinks {
            transform_wikilinks_ast(&arena, root);
        }

        let mut task_nodes = Vec::new();
        let mut anchorizer = Anchorizer::new();

        for node in root.descendants() {
            let data = node.data.borrow();
            match &data.value {
                NodeValue::FrontMatter(fm) => {
                    if raw_frontmatter.is_none() {
                        let (entries, raw_fm) = parse_yaml_frontmatter(fm);
                        frontmatter = entries;
                        raw_frontmatter = raw_fm;
                    }
                }
                NodeValue::TaskItem(_) => {
                    task_nodes.push((node, data.sourcepos.start.line, data.sourcepos.start));
                }
                NodeValue::Text(t) => {
                    word_count += t.split_whitespace().count();
                }
                NodeValue::Code(c) => {
                    word_count += c.literal.split_whitespace().count();
                }
                NodeValue::Math(_) => {
                    has_math = true;
                }
                NodeValue::CodeBlock(cb) => {
                    let first_token = cb.info.split([' ', '\t', ',']).next().unwrap_or("");
                    if first_token.eq_ignore_ascii_case("mermaid") {
                        has_mermaid = true;
                    } else if first_token.eq_ignore_ascii_case("math") {
                        has_math = true;
                    } else {
                        word_count += cb.literal.split_whitespace().count();
                    }
                }
                NodeValue::Heading(h) => {
                    let level = h.level;
                    drop(data);
                    let mut text = String::new();
                    collect_heading_text(node, &mut text);
                    let text_trimmed = text.trim().to_string();
                    let id = anchorizer.anchorize(&text_trimmed);
                    if level <= 4 && !text_trimmed.is_empty() {
                        toc.push(TocEntry {
                            level,
                            id,
                            text: text_trimmed,
                        });
                    }
                }
                _ => {}
            }
        }

        if !task_nodes.is_empty() {
            let nonce = generate_task_nonce();
            for (node, line, start_pos) in task_nodes {
                let marker = arena.alloc(comrak::arena_tree::Node::new(RefCell::new(Ast::new(
                    NodeValue::HtmlInline(format!("<span data-cm-task=\"{nonce}:{line}\"></span>")),
                    start_pos,
                ))));
                let first_is_para = node
                    .first_child()
                    .is_some_and(|c| matches!(c.data.borrow().value, NodeValue::Paragraph));
                if first_is_para {
                    if let Some(first) = node.first_child() {
                        first.prepend(marker);
                    }
                } else {
                    node.prepend(marker);
                }
            }
            task_nonce = Some(nonce);
        }

        let adapter = ClassedSyntectAdapter::new();
        let mut plugins = Plugins::default();
        plugins.render.codefence_syntax_highlighter = Some(&adapter);

        let _ = comrak::format_html_with_plugins(root, &options, &mut raw_html, &plugins);
    }

    let (sanitized, remote_image_count) = sanitize_html(&raw_html, task_nonce.as_deref());
    drop(raw_html);
    let with_tasks = inject_task_lines(sanitized, task_nonce.as_deref());
    let html_body = inject_alert_icons(with_tasks);

    let reading_minutes = if word_count == 0 {
        0
    } else {
        word_count.div_ceil(200) as u32
    };

    let render_time_us = render_start.elapsed().as_micros().min(u64::MAX as u128) as u64;

    RenderedDocument {
        html_body,
        frontmatter,
        raw_frontmatter,
        toc,
        has_math,
        has_mermaid,
        remote_image_count,
        word_count,
        reading_minutes,
        render_time_us,
    }
}

/// Extracts plain speaker notes (`<!-- notes: ... -->`) per slide, split on top-level
/// `---` thematic breaks (`NodeValue::ThematicBreak`). Strips HTML comment delimiters and
/// Unicode BiDi controls so notes are safe plain text with zero HTML injection risk.
pub fn extract_slide_notes(raw_markdown: &str) -> Vec<String> {
    let clean_raw = raw_markdown
        .strip_prefix('\u{FEFF}')
        .unwrap_or(raw_markdown);
    let mut options = Options::default();
    options.extension.front_matter_delimiter = Some("---".to_string());
    let arena = Arena::new();
    let root = parse_document(&arena, clean_raw, &options);

    fn collect_notes_from_html(html: &str, out: &mut Vec<String>) {
        let mut cursor = 0usize;
        while let Some(rel_start) = html[cursor..].find("<!--") {
            let body_start = cursor + rel_start + 4;
            let Some(rel_end) = html[body_start..].find("-->") else {
                break;
            };
            let body = html[body_start..body_start + rel_end].trim();
            let bb = body.as_bytes();
            if bb.len() >= 6 && bb[..6].eq_ignore_ascii_case(b"notes:") {
                let note = crate::util::strip_bidi_controls(body[6..].trim());
                if !note.is_empty() {
                    out.push(note);
                }
            } else if bb.len() >= 5 && bb[..5].eq_ignore_ascii_case(b"note:") {
                let note = crate::util::strip_bidi_controls(body[5..].trim());
                if !note.is_empty() {
                    out.push(note);
                }
            }
            cursor = body_start + rel_end + 3;
        }
    }

    fn walk_slide_child<'a>(node: &'a AstNode<'a>, out: &mut Vec<String>) {
        let data = node.data.borrow();
        match &data.value {
            NodeValue::CodeBlock(_) | NodeValue::Code(_) | NodeValue::FrontMatter(_) => return,
            NodeValue::HtmlBlock(hb) => {
                collect_notes_from_html(&hb.literal, out);
                return;
            }
            NodeValue::HtmlInline(hi) => {
                collect_notes_from_html(hi, out);
                return;
            }
            _ => {}
        }
        drop(data);
        for c in node.children() {
            walk_slide_child(c, out);
        }
    }

    let mut slides: Vec<String> = Vec::new();
    let mut cur_notes: Vec<String> = Vec::new();
    let mut has_content = false;

    for child in root.children() {
        let is_fm = matches!(child.data.borrow().value, NodeValue::FrontMatter(_));
        if is_fm {
            continue;
        }
        let is_hr = matches!(child.data.borrow().value, NodeValue::ThematicBreak(_));
        if is_hr {
            if has_content {
                slides.push(cur_notes.join("\n\n"));
                cur_notes.clear();
                has_content = false;
            }
            continue;
        }
        has_content = true;
        walk_slide_child(child, &mut cur_notes);
    }
    if has_content || slides.is_empty() {
        slides.push(cur_notes.join("\n\n"));
    }
    slides
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_gfm_features_and_no_smart_punctuation() {
        let md = r#"# Title "Quotes" -- Test

| Name | Done |
| --- | --- |
| Task A | [x] |

- [x] Checked item
- [ ] Unchecked item

~~strike~~ H~2~O x^2^ https://example.com [^1]

[^1]: Footnote text
"#;
        let doc = render_markdown(md);
        assert!(doc.html_body.contains("\"Quotes\" -- Test"));
        assert!(!doc.html_body.contains('\u{201c}'));
        assert!(!doc.html_body.contains('\u{2013}'));
        assert!(doc.html_body.contains("<table>"));
        assert!(doc.html_body.contains("<del>strike</del>"));
        assert!(doc.html_body.contains("<sub>2</sub>"));
        assert!(doc.html_body.contains("<sup>2</sup>"));
        assert!(doc.html_body.contains("type=\"checkbox\""));
        assert!(doc.html_body.contains("disabled"));
        assert!(doc.html_body.contains("Footnote text"));
    }

    #[test]
    fn test_syntect_classed_tokens_and_extended_languages() {
        let md = r#"```rust
fn main() { let x = 42; }
```

```typescript
interface User { name: string; }
```

```toml
[package]
name = "caelmark"
```
"#;
        let doc = render_markdown(md);
        assert!(
            doc.html_body.contains("sy-"),
            "expected classed tokens: {}",
            doc.html_body
        );
        assert!(doc.html_body.contains("data-lang=\"rust\""));
        assert!(doc.html_body.contains("data-lang=\"typescript\""));
        assert!(doc.html_body.contains("data-lang=\"toml\""));

        let css = syntax_theme_css();
        assert!(css.contains("html[data-theme=\"light\"]"));
        assert!(css.contains("html[data-theme=\"dark\"]"));
        assert!(css.contains("html[data-theme][data-print-force-light=\"true\"]"));
        assert!(css.contains(".sy-"));
    }

    #[test]
    fn test_mermaid_and_math_detection_and_lazy_flags() {
        let plain = render_markdown("# Hello\n\nJust text.");
        assert!(!plain.has_math);
        assert!(!plain.has_mermaid);

        let math_only = render_markdown("Inline $a^2 + b^2 = c^2$ and:\n\n$$\nE = mc^2\n$$\n");
        assert!(math_only.has_math);
        assert!(!math_only.has_mermaid);
        assert!(math_only.html_body.contains("data-math-style=\"inline\""));
        assert!(math_only.html_body.contains("data-math-style=\"display\""));

        let mermaid_only = render_markdown("```mermaid\ngraph TD;\n  A-->B;\n```\n");
        assert!(!mermaid_only.has_math);
        assert!(mermaid_only.has_mermaid);
        assert!(mermaid_only.html_body.contains("class=\"mermaid\""));
    }

    #[test]
    fn test_github_alerts_all_five_with_svg_icons() {
        let md = r#"> [!NOTE]
> Note body

> [!TIP]
> Tip body

> [!IMPORTANT]
> Important body

> [!WARNING]
> Warning body

> [!CAUTION]
> Caution body
"#;
        let doc = render_markdown(md);
        for cls in [
            "markdown-alert-note",
            "markdown-alert-tip",
            "markdown-alert-important",
            "markdown-alert-warning",
            "markdown-alert-caution",
        ] {
            assert!(doc.html_body.contains(cls), "missing {cls}");
        }
        assert_eq!(
            doc.html_body.matches("<svg class=\"alert-icon\"").count(),
            5
        );
        let doc_sp = render_markdown_with_sourcepos(md, true);
        assert_eq!(
            doc_sp
                .html_body
                .matches("<svg class=\"alert-icon\"")
                .count(),
            5
        );
    }

    #[test]
    fn test_yaml_frontmatter_and_utf8_bom() {
        let md = "\u{FEFF}---\ntitle: CaelMark Guide\nauthor: Alice\ntags: [rust, markdown]\n---\n\n# Heading\n";
        let doc = render_markdown(md);
        assert_eq!(doc.frontmatter.len(), 3);
        assert_eq!(doc.frontmatter[0].key, "title");
        assert_eq!(doc.frontmatter[0].value, "CaelMark Guide");
        assert_eq!(doc.frontmatter[1].key, "author");
        assert_eq!(doc.frontmatter[2].key, "tags");
        assert!(doc.raw_frontmatter.is_some());
        assert!(!doc.html_body.contains("CaelMark Guide"));
        assert!(doc.html_body.contains("Heading"));
    }

    #[test]
    fn test_toc_extracts_h1_to_h4_only_with_matching_ids() {
        let md = "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\n## Two\n";
        let doc = render_markdown(md);
        assert_eq!(doc.toc.len(), 5);
        assert_eq!(
            doc.toc[0],
            TocEntry {
                level: 1,
                id: "one".into(),
                text: "One".into()
            }
        );
        assert_eq!(
            doc.toc[3],
            TocEntry {
                level: 4,
                id: "four".into(),
                text: "Four".into()
            }
        );
        assert_eq!(
            doc.toc[4],
            TocEntry {
                level: 2,
                id: "two-1".into(),
                text: "Two".into()
            }
        );
        for entry in &doc.toc {
            assert!(
                doc.html_body
                    .contains(&format!("id=\"user-content-{}\"", entry.id)),
                "html missing user-content id {} in:\n{}",
                entry.id,
                doc.html_body
            );
        }
    }

    #[test]
    fn test_html_sanitization_preserves_safe_and_strips_dangerous() {
        let md = r#"
<details open>
<summary>More</summary>

<div align="center">Centered <kbd>Ctrl</kbd> + <sub>2</sub> + <sup>3</sup></div>

<svg viewBox="0 0 10 10"><path d="M0 0h10"></path></svg>

</details>

<script>alert('xss')</script>
<iframe src="https://evil.test"></iframe>
<object data="x"></object>
<embed src="x">
<img src="ok.png" onerror="alert(1)">
<a href="javascript:alert(2)" onclick="evil()">bad</a>
"#;
        let doc = render_markdown(md);
        assert!(
            doc.html_body.contains("<details open=\"\">")
                || doc.html_body.contains("<details open>")
        );
        assert!(doc.html_body.contains("<summary>More</summary>"));
        assert!(doc.html_body.contains("<div align=\"center\">"));
        assert!(doc.html_body.contains("<kbd>Ctrl</kbd>"));
        assert!(doc.html_body.contains("<svg viewBox=\"0 0 10 10\">"));
        assert!(!doc.html_body.contains("<script"));
        assert!(!doc.html_body.contains("alert('xss')"));
        assert!(!doc.html_body.contains("<iframe"));
        assert!(!doc.html_body.contains("<object"));
        assert!(!doc.html_body.contains("<embed"));
        assert!(!doc.html_body.contains("onerror"));
        assert!(!doc.html_body.contains("onclick"));
        assert!(!doc.html_body.contains("javascript:"));
    }

    #[test]
    fn test_local_https_and_unc_image_rewriting() {
        let md = r#"
![rel](<images/my photo.png>)
![rel2](images/my%20photo%202.png)
<img src="images/raw html space.png" alt="raw">
![parent](../pic.svg)
![root](/assets/logo.webp)
![remote](https://example.com/banner.png)
![unc1](\\server\share\leak.png)
![unc2](//server/share/leak.png)
"#;
        let doc = render_markdown(md);
        let origin = crate::protocol::MDFILE_ORIGIN;
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/images/my%20photo.png")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/images/my%20photo%202.png")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/images/raw%20html%20space.png")));
        assert!(doc.html_body.contains(&format!("{origin}/up/1/pic.svg")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/root/assets/logo.webp")));
        assert!(doc.html_body.contains("https://example.com/banner.png"));
        assert!(
            !doc.html_body.contains("leak.png"),
            "unexpected leak.png in:\n{}",
            doc.html_body
        );
    }

    #[test]
    fn test_image_rewriting_normalizes_dot_segments_without_browser_collapse() {
        let md = r#"
![up1](../manual-test/sample-diagram.svg)
![up2](../../assets/logo.svg)
![mixed_up](sub/../../manual-test/sample-diagram.svg)
![mixed_rel](a/b/../c.png)
![cur_dir](./pic.png)
![root_internal](/fixtures/../fixtures/pic.svg)
![root_escape](/../escape.png)
![pct_dots](%2e%2e/pic.svg)
<picture>
  <source srcset="../pic.svg 2x">
  <img src="./fallback.png" alt="fallback">
</picture>
"#;
        let doc = render_markdown(md);
        let origin = crate::protocol::MDFILE_ORIGIN;
        assert!(doc
            .html_body
            .contains(&format!("{origin}/up/1/manual-test/sample-diagram.svg")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/up/2/assets/logo.svg")));
        assert!(doc.html_body.contains(&format!("{origin}/rel/a/c.png")));
        assert!(doc.html_body.contains(&format!("{origin}/rel/pic.png")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/root/fixtures/pic.svg")));
        assert!(!doc.html_body.contains("escape.png"));
        assert!(doc.html_body.contains(&format!("{origin}/up/1/pic.svg")));
        assert!(doc.html_body.contains(&format!("{origin}/up/1/pic.svg 2x")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/fallback.png")));
        assert!(!doc.html_body.contains("/../"));
        assert!(!doc.html_body.contains("/./"));
    }

    #[test]
    fn test_read_markdown_file_lossy_utf8_and_bom() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("mixed.md");
        let mut bytes = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM
        bytes.extend_from_slice(b"---\ntitle: Test\n---\n\nHello ");
        bytes.push(0xFF); // invalid UTF-8 byte
        std::fs::write(&path, bytes).unwrap();

        let text = read_markdown_file(&path).unwrap();
        assert!(text.starts_with("---\n"));
        assert!(text.contains('\u{FFFD}'));
    }

    #[test]
    fn test_picture_source_srcset_rewriting_and_unc_blocking() {
        let md = r#"
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="dark.png, assets/sample badge.png 2x, assets/my pic.png">
  <source srcset="\\fileserver\share\leak.png, https://example.com/ok.webp 1.5x">
  <img src="fallback.png" alt="pic">
</picture>
"#;
        let doc = render_markdown(md);
        let origin = crate::protocol::MDFILE_ORIGIN;
        assert!(doc.html_body.contains(&format!("{origin}/rel/dark.png")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/assets/sample%20badge.png 2x")));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/assets/my%20pic.png")));
        assert!(doc.html_body.contains("https://example.com/ok.webp 1.5x"));
        assert!(doc
            .html_body
            .contains(&format!("{origin}/rel/fallback.png")));
        assert!(!doc.html_body.contains("leak.png"));
    }

    #[test]
    fn test_mermaid_info_string_with_trailing_metadata() {
        let md = "```mermaid title=\"Architecture\"\ngraph LR\nA-->B\n```\n";
        let doc = render_markdown(md);
        assert!(doc.has_mermaid);
        assert!(doc.html_body.contains("<pre class=\"mermaid\">"));
        assert!(!doc.html_body.contains("sy-"));
    }

    #[test]
    fn test_http_external_image_blocked_while_https_allowed() {
        let origin = crate::protocol::MDFILE_ORIGIN;
        let md = format!(
            "\n![http](http://example.com/insecure.png)\n![spoof]({origin}/rel/spoof.png)\n![https](https://example.com/secure.png)\n"
        );
        let doc = render_markdown(&md);
        assert!(!doc.html_body.contains("insecure.png"));
        assert!(!doc.html_body.contains("spoof.png"));
        assert!(doc.html_body.contains("https://example.com/secure.png"));
    }

    #[test]
    fn test_word_count_and_reading_time() {
        let empty = render_markdown("---\ntitle: Ignored Metadata Words\n---\n");
        assert_eq!(empty.word_count, 0);
        assert_eq!(empty.reading_minutes, 0);

        let body = vec!["word"; 250].join(" ");
        let doc = render_markdown(&format!("---\ntitle: Test\n---\n\n{body}"));
        assert_eq!(doc.word_count, 250);
        assert_eq!(doc.reading_minutes, 2);
    }

    #[test]
    fn test_dom_clobbering_ids_prefixed_with_user_content() {
        let md = r#"
<div id="app-state">{"is_empty":true}</div>
<div id="prefs-modal">fake</div>
<div id="about-modal">fake</div>
<div id="popover-root">fake</div>
<div id="context-menu">fake</div>
<div id="lightbox">fake</div>
<div id="link-preview">fake</div>
"#;
        let doc = render_markdown(md);
        for reserved in [
            "app-state",
            "prefs-modal",
            "about-modal",
            "popover-root",
            "context-menu",
            "lightbox",
            "link-preview",
        ] {
            assert!(
                !doc.html_body.contains(&format!("id=\"{reserved}\"")),
                "reserved id {reserved} was not prefixed in:\n{}",
                doc.html_body
            );
            assert!(
                doc.html_body
                    .contains(&format!("id=\"user-content-{reserved}\"")),
                "missing user-content-{reserved} in:\n{}",
                doc.html_body
            );
        }
    }

    #[test]
    fn test_untrusted_chrome_classes_title_and_unknown_img_schemes_stripped() {
        let md = r#"
<div class="popover skip-link custom-spoof">fake overlay</div>
<svg><title>svg title</title><circle cx="5" cy="5" r="4"></circle></svg>
<img src="file:///C:/Windows/win.ini" alt="bad">
<img src="sub/C:/Windows/win.ini" alt="bad2">

> [!NOTE]
> Allowed alert class stays.
"#;
        let doc = render_markdown(md);
        assert!(!doc.html_body.contains("popover"));
        assert!(!doc.html_body.contains("skip-link"));
        assert!(!doc.html_body.contains("custom-spoof"));
        assert!(!doc.html_body.contains("<title>"));
        assert!(!doc.html_body.contains("win.ini"));
        assert!(doc.html_body.contains("markdown-alert-note"));
    }

    #[test]
    fn test_toggle_task_checkbox_line_and_task_line_attribute() {
        let md = "# Tasks\r\n\r\n<input type=\"checkbox\" class=\"task-list-item-checkbox\"> raw html\r\n\r\n- [ ] First task\r\n  * [x] Nested done\r\n1. [ ] Ordered task\r\n> - [ ] Quoted task\r\n\r\n````\r\n- [ ] Fenced fake task\r\n```\r\n- [ ] Still fenced\r\n````\r\n\r\n    - [ ] Indented code fake task\r\n";
        let doc = render_markdown(md);
        // Raw HTML checkbox must NOT receive data-task-line or shift GFM task lines.
        assert!(!doc.html_body.contains("data-task-line=\"3\""));
        assert!(doc.html_body.contains("data-task-line=\"5\""));
        assert!(doc.html_body.contains("data-task-line=\"6\""));
        assert!(doc.html_body.contains("data-task-line=\"7\""));
        assert!(doc.html_body.contains("data-task-line=\"8\""));
        assert!(!doc.html_body.contains("data-cm-task"));

        let t1 = toggle_task_checkbox_line(md, 5).unwrap();
        assert!(t1.contains("- [x] First task\r\n"));
        let t2 = toggle_task_checkbox_line(&t1, 6).unwrap();
        assert!(t2.contains("  * [ ] Nested done\r\n"));
        let t3 = toggle_task_checkbox_line(&t2, 7).unwrap();
        assert!(t3.contains("1. [x] Ordered task\r\n"));
        let t4 = toggle_task_checkbox_line(&t3, 8).unwrap();
        assert!(t4.contains("> - [x] Quoted task\r\n"));
        assert!(toggle_task_checkbox_line(md, 1).is_none());
        // Must refuse to toggle fake checkboxes inside code blocks.
        assert!(toggle_task_checkbox_line(md, 11).is_none());
        assert!(toggle_task_checkbox_line(md, 13).is_none());
        assert!(toggle_task_checkbox_line(md, 16).is_none());
    }

    #[test]
    fn test_preprocess_wikilinks_and_remote_image_count() {
        let md = "---\ntitle: [[IgnoredInFrontmatter]]\n---\n\nSee [[Architecture]] and [[Guide|Read Guide]] and [[Notes#Intro]] and [[foo (draft)]] plus `[[Inline\nCode]]`.\n\n````\n```\n[[StillInsideFourBacktickFence]]\n````\n\n    [[IndentedCodeBlock]]\n\n![one](https://example.com/1.png)\n![two](https://example.com/2.png)\n";
        let doc_off = render_markdown(md);
        assert_eq!(doc_off.remote_image_count, 2);
        assert!(!doc_off.html_body.contains("Architecture.md"));

        let doc_on = render_markdown_with_options(
            md,
            RenderOptions {
                sourcepos: false,
                enable_wikilinks: true,
            },
        );
        assert_eq!(doc_on.remote_image_count, 2);
        assert!(doc_on.html_body.contains("href=\"Architecture.md\""));
        assert!(doc_on.html_body.contains(">Read Guide</a>"));
        assert!(doc_on.html_body.contains("href=\"Notes.md#intro\""));
        assert!(doc_on.html_body.contains("href=\"foo%20%28draft%29.md\""));
        assert!(doc_on.html_body.contains("[[Inline"));
        assert!(doc_on
            .html_body
            .contains("[[StillInsideFourBacktickFence]]"));
        assert!(doc_on.html_body.contains("[[IndentedCodeBlock]]"));
    }

    #[test]
    fn test_read_markdown_file_enforces_size_limit() {
        let dir = TempDir::new().unwrap();
        let small = dir.path().join("small.md");
        let big = dir.path().join("big.md");
        std::fs::write(&small, "# Ok").unwrap();
        std::fs::write(&big, "0123456789abcdef0123").unwrap();

        assert_eq!(read_markdown_file_with_limit(&small, 16).unwrap(), "# Ok");
        let err = read_markdown_file_with_limit(&big, 16).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn test_sourcepos_emitted_only_when_requested() {
        let md = "# Heading\n\nParagraph text.\n\n- Item 1\n- Item 2\n";
        let read_doc = render_markdown(md);
        assert!(!read_doc.html_body.contains("data-sourcepos="));

        let preview_doc = render_markdown_with_sourcepos(md, true);
        assert!(preview_doc.html_body.contains("data-sourcepos=\"1:1-1:9\""));
        assert!(preview_doc
            .html_body
            .contains("data-sourcepos=\"3:1-3:15\""));
    }

    #[test]
    fn test_sourcepos_sanitizes_malicious_attributes_and_xss() {
        let md = r#"# Safe

<p data-sourcepos="javascript:alert(1)" onclick="evil()">bad attr</p>
<div id="app-state">{}</div>
<script>alert(1)</script>
<img src="ok.png" onerror="alert(2)">
<p data-sourcepos="9999999999999:1-1:1">huge</p>
"#;
        let doc = render_markdown_with_sourcepos(md, true);
        assert!(!doc.html_body.contains("javascript:"));
        assert!(!doc.html_body.contains("onclick"));
        assert!(!doc.html_body.contains("<script"));
        assert!(!doc.html_body.contains("onerror"));
        assert!(!doc.html_body.contains("id=\"app-state\""));
        assert!(doc.html_body.contains("id=\"user-content-app-state\""));
        assert!(!doc.html_body.contains("9999999999999:1-1:1"));
        assert!(doc.html_body.contains("data-sourcepos=\"1:1-1:6\""));
    }

    #[test]
    fn test_inject_task_lines_multibyte_utf8_no_panic() {
        for pad in 45..70 {
            let prefix = "日本語—🚀".repeat(pad);
            let md = format!("{prefix}\n\n- [ ] Multibyte task\n- [x] Done task\n");
            let doc = render_markdown(&md);
            assert!(doc.html_body.contains("data-task-line=\"3\""));
            assert!(doc.html_body.contains("data-task-line=\"4\""));
        }
    }

    #[test]
    fn test_wikilink_parser_linear_on_pathological_brackets_and_nested_open() {
        let pathological = "[[".repeat(100_000);
        let start = std::time::Instant::now();
        assert!(split_wikilink_segments(&pathological).is_none());
        let with_tail = format!("{pathological}]]");
        assert!(split_wikilink_segments(&with_tail).is_none());
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "wikilink parser should run in linear time"
        );

        let nested = split_wikilink_segments("See [[[Target]] now").expect("nested wikilink");
        assert!(nested.iter().any(|seg| matches!(
            seg,
            WikiSegment::Link {
                label: "Target",
                ..
            }
        )));
    }

    #[test]
    fn test_syntect_caps_long_lines_without_stalling() {
        let long_line = "const a = '<x>'; ".repeat(5_000);
        let md = format!("```js\nconst ok = 1;\n{long_line}\nconst ok2 = 2;\n```\n");
        let start = std::time::Instant::now();
        let doc = render_markdown(&md);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(doc.html_body.contains("sy-"));
        assert!(doc.html_body.contains("ok2"));
        assert!(doc.html_body.contains("const a = '&lt;x&gt;';"));
    }

    #[test]
    fn test_svg_paint_attr_strips_external_url_and_keeps_local_fragment() {
        let md = r#"<svg viewBox="0 0 10 10"><defs><linearGradient id="grad1"><stop offset="0%" stop-color="red"/></linearGradient></defs><rect width="10" height="10" fill="url(https://tracker.example/p.svg#g)" stroke="url(#grad1)"/><rect fill="\75 rl(https://tracker.example/esc.svg#g)" stroke="u/**/rl(https://tracker.example/c.svg#g)"/><rect fill="image-set(url(https://tracker.example/is.png) 1x)"/></svg>"#;
        let doc = render_markdown(md);
        assert!(!doc.html_body.contains("tracker.example"));
        assert!(!doc.html_body.contains("image-set"));
        assert!(doc
            .html_body
            .contains("stroke=\"url(#user-content-grad1)\""));
        assert!(doc.html_body.contains("id=\"user-content-grad1\""));
    }

    #[test]
    fn test_data_math_style_restricted_to_math_tags_and_valid_values() {
        let md = r#"
<p data-math-style="display">fake paragraph math</p>
<div data-math-style="evil">bad value</div>
<span data-math-style="javascript:alert(1)">bad span</span>

Inline $x + 1$ and display:

$$
E = mc^2
$$
"#;
        let doc = render_markdown(md);
        assert!(doc.has_math);
        assert!(!doc.html_body.contains("<p data-math-style="));
        assert!(!doc.html_body.contains("data-math-style=\"evil\""));
        assert!(!doc.html_body.contains("javascript:alert(1)"));
        assert!(doc.html_body.contains("data-math-style=\"inline\""));
        assert!(doc.html_body.contains("data-math-style=\"display\""));
    }

    #[test]
    fn test_cite_unc_and_style_url_defense_in_depth() {
        let md = concat!(
            r#"<blockquote cite="\\server\share\leak.md">quote</blockquote>"#,
            "\n",
            r#"<span style="color:red;background-color:url(https://evil.example/p.png)">s1</span>"#,
            "\n",
            r#"<span style="color:red">s2</span>"#,
        );
        let doc = render_markdown(md);
        assert!(!doc.html_body.contains("leak.md"));
        assert!(!doc.html_body.contains("evil.example"));
        assert!(doc.html_body.contains("style=\"color:red\""));
    }

    #[test]
    fn test_extract_slide_notes_splits_on_hr_and_skips_code() {
        let md = concat!(
            "---\ntitle: Deck\n---\n\n",
            "# Slide 1\nIntro text\n<!-- notes: Welcome everyone -->\n<!-- 🚀🚀 -->\n<!-- aééé -->\n\n",
            "```html\n<!-- notes: ignore inside code -->\n```\n\n",
            "---\n\n",
            "# Slide 2\nBody\n<!-- note: Second slide cue -->\n<!-- notes: Extra line\u{202E} -->\n\n",
            "---\n\n",
            "# Slide 3\nNo notes here.\n",
        );
        let notes = extract_slide_notes(md);
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0], "Welcome everyone");
        assert!(notes[1].contains("Second slide cue"));
        assert!(!notes[1].contains('\u{202E}'));
        assert_eq!(notes[2], "");
    }
}
