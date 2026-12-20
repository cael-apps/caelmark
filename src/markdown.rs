use crate::protocol::is_unc_path_str;
use comrak::adapters::{SyntaxHighlightMeta, SyntaxHighlighterAdapter};
use comrak::nodes::{AstNode, NodeValue};
use comrak::options::Plugins;
use comrak::{parse_document, Anchorizer, Arena, Options};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::borrow::Cow;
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
    pub word_count: usize,
    pub reading_minutes: u32,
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

struct ClassedSyntectAdapter;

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
        if is_mermaid_lang(lang) {
            return write_html_escaped(output, highlight.code);
        }
        let ps = syntax_set();
        let syntax = find_syntax(ps, lang);
        let mut gen = ClassedHTMLGenerator::new_with_class_style(
            syntax,
            ps,
            ClassStyle::SpacedPrefixed { prefix: "sy-" },
        );
        for line in LinesWithEndings::from(highlight.code) {
            if gen
                .parse_html_for_line_which_includes_newline(line)
                .is_err()
            {
                return write_html_escaped(output, highlight.code);
            }
        }
        output.write_str(&gen.finalize())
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
    if is_unc_path_str(&decoded) || decoded.starts_with('\\') {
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
    for entry in raw.split(',') {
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

fn sanitize_html(raw_html: &str) -> String {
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
        "title",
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
        "data-math-style",
        "data-lang",
        "data-sourcepos",
        "data-footnote-ref",
        "data-footnote-backref",
        "style",
    ];
    builder.add_generic_attributes(generic_attrs);

    builder.add_tag_attributes("div", ["align"]);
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

    builder.attribute_filter(|element, attribute, value| match (element, attribute) {
        ("img", "src") => rewrite_img_src(value).map(Cow::Owned),
        ("source", "srcset") => rewrite_srcset(value).map(Cow::Owned),
        ("input", "type") => {
            if value.eq_ignore_ascii_case("checkbox") {
                Some(Cow::Borrowed("checkbox"))
            } else {
                None
            }
        }
        ("input", "disabled") => Some(Cow::Borrowed("")),
        (_, "data-sourcepos") => is_valid_sourcepos(value).then_some(Cow::Borrowed(value)),
        (_, "href") => {
            if is_unc_path_str(value) {
                None
            } else {
                Some(Cow::Borrowed(value))
            }
        }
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
    });

    builder.clean(raw_html).to_string()
}

fn inject_alert_icons(html: &str) -> String {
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

    let mut result = html.to_string();
    for (cls, svg) in ALERTS {
        let needle =
            format!("<div class=\"markdown-alert {cls}\">\n<p class=\"markdown-alert-title\">");
        let needle_compact =
            format!("<div class=\"markdown-alert {cls}\"><p class=\"markdown-alert-title\">");
        if result.contains(&needle) {
            result = result.replace(
                &needle,
                &format!(
                    "<div class=\"markdown-alert {cls}\">\n<p class=\"markdown-alert-title\">{svg}"
                ),
            );
        }
        if result.contains(&needle_compact) {
            result = result.replace(
                &needle_compact,
                &format!(
                    "<div class=\"markdown-alert {cls}\"><p class=\"markdown-alert-title\">{svg}"
                ),
            );
        }
    }
    result
}

pub fn render_markdown(raw: &str) -> RenderedDocument {
    render_markdown_with_sourcepos(raw, false)
}

pub fn render_markdown_with_sourcepos(raw: &str, sourcepos: bool) -> RenderedDocument {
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
    options.render.sourcepos = sourcepos;

    let arena = Arena::new();
    let root = parse_document(&arena, clean_raw, &options);

    let mut frontmatter = Vec::new();
    let mut raw_frontmatter = None;
    let mut toc = Vec::new();
    let mut has_math = false;
    let mut has_mermaid = false;
    let mut word_count: usize = 0;
    let mut anchorizer = Anchorizer::new();

    for node in root.descendants() {
        match &node.data.borrow().value {
            NodeValue::FrontMatter(fm) => {
                if raw_frontmatter.is_none() {
                    let (entries, raw_fm) = parse_yaml_frontmatter(fm);
                    frontmatter = entries;
                    raw_frontmatter = raw_fm;
                }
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
                let mut text = String::new();
                collect_heading_text(node, &mut text);
                let text_trimmed = text.trim().to_string();
                let id = anchorizer.anchorize(&text_trimmed);
                if h.level <= 4 && !text_trimmed.is_empty() {
                    toc.push(TocEntry {
                        level: h.level,
                        id,
                        text: text_trimmed,
                    });
                }
            }
            _ => {}
        }
    }

    let adapter = ClassedSyntectAdapter;
    let mut plugins = Plugins::default();
    plugins.render.codefence_syntax_highlighter = Some(&adapter);

    let mut raw_html = String::new();
    let _ = comrak::format_html_with_plugins(root, &options, &mut raw_html, &plugins);

    let sanitized = sanitize_html(&raw_html);
    let html_body = inject_alert_icons(&sanitized);

    let reading_minutes = if word_count == 0 {
        0
    } else {
        word_count.div_ceil(200) as u32
    };

    RenderedDocument {
        html_body,
        frontmatter,
        raw_frontmatter,
        toc,
        has_math,
        has_mermaid,
        word_count,
        reading_minutes,
    }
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
}
