use std::borrow::Cow;
use std::collections::HashSet;

pub const MAX_PASTE_HTML_BYTES: usize = 2 * 1024 * 1024;

const MAX_NESTING_DEPTH: usize = 64;
const MAX_NODES: usize = 100_000;
const MAX_TABLE_CELLS: usize = 20_000;
const MAX_LANG_LEN: usize = 64;

/// Converts untrusted clipboard HTML into sanitized GitHub Flavored Markdown.
///
/// Security & complexity guarantees:
/// - Rejects inputs exceeding [`MAX_PASTE_HTML_BYTES`].
/// - Sanitizes HTML first via `ammonia` (`html5ever`) with a strict tag/attribute/URL allowlist
///   and `clean_content_tags` for active/embedded content (`<script>`, `<style>`, `<iframe>`,
///   `<svg>`, `<math>`, `<object>`, `<embed>`, etc.).
/// - Runs a single-pass, non-recursive, regex-free `O(N)` token and entity scanner with explicit
///   nesting, node, and table-cell bounds.
/// - Strips Unicode BiDi formatting controls from URLs and final output.
pub fn html_to_markdown(raw_html: &str) -> Result<String, String> {
    if raw_html.len() > MAX_PASTE_HTML_BYTES {
        return Err(format!(
            "Pasted HTML exceeds maximum supported size ({} MB).",
            MAX_PASTE_HTML_BYTES / (1024 * 1024)
        ));
    }
    if raw_html.trim().is_empty() {
        return Ok(String::new());
    }

    let sanitized = sanitize_html(raw_html);
    if sanitized.trim().is_empty() {
        return Ok(String::new());
    }

    let mut conv = Converter::new();
    conv.process(&sanitized);
    let raw_md = conv.finish();
    let cleaned = crate::util::strip_bidi_controls(&raw_md);
    Ok(collapse_blank_lines(&cleaned))
}

fn sanitize_html(raw_html: &str) -> String {
    let mut builder = ammonia::Builder::empty();

    let allowed_tags: HashSet<&str> = [
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "p",
        "div",
        "section",
        "article",
        "main",
        "header",
        "footer",
        "nav",
        "aside",
        "blockquote",
        "pre",
        "code",
        "hr",
        "br",
        "ul",
        "ol",
        "li",
        "dl",
        "dt",
        "dd",
        "strong",
        "b",
        "em",
        "i",
        "del",
        "s",
        "strike",
        "a",
        "img",
        "table",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "input",
        "kbd",
        "sup",
        "sub",
        "span",
        "figure",
        "figcaption",
    ]
    .into_iter()
    .collect();
    builder.tags(allowed_tags);

    let drop_content_tags: HashSet<&str> = [
        "script", "style", "iframe", "object", "embed", "noscript", "template", "svg", "math",
        "head", "title", "noframes", "noembed", "xmp", "textarea", "select", "option", "applet",
        "canvas", "audio", "video", "form",
    ]
    .into_iter()
    .collect();
    builder.clean_content_tags(drop_content_tags);

    builder.add_tag_attributes("a", ["href", "title"]);
    builder.add_tag_attributes("img", ["src", "alt", "title", "width", "height"]);
    builder.add_tag_attributes("code", ["class"]);
    builder.add_tag_attributes("pre", ["class"]);
    builder.add_tag_attributes("ol", ["start"]);
    builder.add_tag_attributes("th", ["align", "style"]);
    builder.add_tag_attributes("td", ["align", "style"]);
    builder.add_tag_attributes("input", ["type", "checked"]);

    let schemes: HashSet<&str> = ["http", "https", "mailto"].into_iter().collect();
    builder.url_schemes(schemes);
    builder.url_relative(ammonia::UrlRelative::PassThrough);
    builder.link_rel(None);

    let safe_styles: HashSet<&str> = ["text-align"].into_iter().collect();
    builder.filter_style_properties(safe_styles);

    builder.attribute_filter(|element, attribute, value| match (element, attribute) {
        ("a", "href") | ("img", "src") => sanitize_url_attr(value).map(Cow::Owned),
        ("code", "class") | ("pre", "class") => {
            extract_code_language(value).map(|lang| Cow::Owned(format!("language-{lang}")))
        }
        ("input", "type") => {
            if value.trim().eq_ignore_ascii_case("checkbox") {
                Some(Cow::Borrowed("checkbox"))
            } else {
                None
            }
        }
        ("th", "align") | ("td", "align") => normalize_align(value).map(Cow::Borrowed),
        ("th", "style") | ("td", "style") => {
            extract_style_text_align(value).map(|align| Cow::Owned(format!("text-align:{align}")))
        }
        ("ol", "start") => {
            let t = value.trim();
            if !t.is_empty() && t.len() <= 9 && t.bytes().all(|b| b.is_ascii_digit()) {
                Some(Cow::Borrowed(t))
            } else {
                None
            }
        }
        _ => Some(Cow::Borrowed(value)),
    });

    builder.clean(raw_html).to_string()
}

fn sanitize_url_attr(raw: &str) -> Option<String> {
    if raw.chars().any(|c| c.is_control()) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('\\') || crate::protocol::is_unc_path_str(trimmed) {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
        .collect();
    if compact.starts_with('\\') || crate::protocol::is_unc_path_str(&compact) {
        return None;
    }
    let lower = compact.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
        || lower.starts_with("file:")
    {
        return None;
    }
    let clean = crate::util::strip_bidi_controls(trimmed);
    if clean.is_empty() {
        return None;
    }
    Some(clean)
}

fn extract_code_language(class_attr: &str) -> Option<String> {
    for token in class_attr.split_ascii_whitespace() {
        let candidate = token
            .strip_prefix("language-")
            .or_else(|| token.strip_prefix("lang-"));
        if let Some(lang) = candidate {
            if !lang.is_empty()
                && lang.len() <= MAX_LANG_LEN
                && lang
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'+' || b == b'-')
            {
                return Some(lang.to_string());
            }
        }
    }
    None
}

fn normalize_align(raw: &str) -> Option<&'static str> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("left") {
        Some("left")
    } else if t.eq_ignore_ascii_case("center") {
        Some("center")
    } else if t.eq_ignore_ascii_case("right") {
        Some("right")
    } else {
        None
    }
}

fn extract_style_text_align(style_attr: &str) -> Option<&'static str> {
    let mut found = None;
    for decl in style_attr.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        if prop.trim().eq_ignore_ascii_case("text-align") {
            let v = val.trim();
            let v = v
                .strip_suffix("!important")
                .or_else(|| {
                    // Case-insensitive `!important` suffix check using raw bytes (UTF-8 safe).
                    let vb = v.as_bytes();
                    if vb.len() >= 10 && vb[vb.len() - 10..].eq_ignore_ascii_case(b"!important") {
                        Some(&v[..v.len() - 10])
                    } else {
                        None
                    }
                })
                .unwrap_or(v);
            if let Some(norm) = normalize_align(v) {
                found = Some(norm);
            }
        }
    }
    found
}

fn is_tracking_pixel_dim(raw: &str) -> bool {
    let mut t = raw.trim();
    if t.is_empty() {
        return false;
    }
    let tb = t.as_bytes();
    if tb.len() >= 2 && tb[tb.len() - 2..].eq_ignore_ascii_case(b"px") {
        t = t[..t.len() - 2].trim();
    }
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => v <= 1.0,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColAlign {
    None,
    Left,
    Center,
    Right,
}

impl ColAlign {
    fn from_attr(raw: &str) -> Self {
        match normalize_align(raw) {
            Some("left") => Self::Left,
            Some("center") => Self::Center,
            Some("right") => Self::Right,
            _ => Self::None,
        }
    }

    fn as_delim(self) -> &'static str {
        match self {
            Self::None => "---",
            Self::Left => ":---",
            Self::Center => ":---:",
            Self::Right => "---:",
        }
    }
}

struct TableCell {
    text: String,
    is_header: bool,
    align: ColAlign,
}

struct TableState {
    in_thead: bool,
    in_row: bool,
    in_cell: bool,
    current_cell_is_header: bool,
    current_cell_align: ColAlign,
    current_cell_buf: String,
    current_cell_pending_ws: bool,
    current_cell_has_content: bool,
    current_row: Vec<TableCell>,
    rows: Vec<Vec<TableCell>>,
    header_row_idx: Option<usize>,
    cell_count: usize,
    truncated: bool,
}

impl TableState {
    fn new() -> Self {
        Self {
            in_thead: false,
            in_row: false,
            in_cell: false,
            current_cell_is_header: false,
            current_cell_align: ColAlign::None,
            current_cell_buf: String::new(),
            current_cell_pending_ws: false,
            current_cell_has_content: false,
            current_row: Vec::new(),
            rows: Vec::new(),
            header_row_idx: None,
            cell_count: 0,
            truncated: false,
        }
    }
}

#[derive(Clone, Copy)]
enum ListKind {
    Unordered,
    Ordered { next_index: usize },
}

struct ListState {
    kind: ListKind,
    cont_indent: usize,
    li_open: bool,
    li_awaiting_checkbox: bool,
    li_has_content: bool,
}

struct LinkState {
    href: String,
    title: String,
    emitted_open: bool,
    has_content: bool,
}

enum OpenTag {
    Block(String),
    Heading(String),
    InlineMarker {
        tag: String,
        marker: &'static str,
        emitted: bool,
    },
    Link {
        state: LinkState,
    },
    Blockquote,
    List {
        tag: String,
    },
    ListItem,
    Pre,
    Code,
    Table,
    TableSection(String),
    TableRow,
    TableCell(String),
    Passthrough(String),
}

impl OpenTag {
    fn matches_close(&self, close_tag: &str) -> bool {
        match self {
            Self::Block(t) => t == close_tag,
            Self::Heading(t) => t == close_tag,
            Self::InlineMarker { tag, .. } => tag == close_tag,
            Self::Link { .. } => close_tag == "a",
            Self::Blockquote => close_tag == "blockquote",
            Self::List { tag } => tag == close_tag,
            Self::ListItem => close_tag == "li",
            Self::Pre => close_tag == "pre",
            Self::Code => close_tag == "code",
            Self::Table => close_tag == "table",
            Self::TableSection(t) => t == close_tag,
            Self::TableRow => close_tag == "tr",
            Self::TableCell(t) => t == close_tag,
            Self::Passthrough(t) => t == close_tag,
        }
    }
}

struct Attr<'a> {
    name: &'a str,
    raw_value: &'a str,
}

struct Converter {
    out: String,
    open_stack: Vec<OpenTag>,
    overflow_depth: usize,
    node_count: usize,

    // Line / block formatting state for main output buffer
    at_line_start: bool,
    pending_blank_line: bool,
    pending_ws: bool,
    suppress_next_ws: bool,
    line_has_content: bool,

    // Active structures
    quote_depth: usize,
    list_stack: Vec<ListState>,
    heading_depth: usize,

    // Preformatted & inline code capture
    pre_depth: usize,
    pre_lang: Option<String>,
    pre_buf: String,
    inline_code_depth: usize,
    inline_code_buf: String,

    // Table capture (only outermost table at table_depth == 1 buffers structured GFM)
    table_depth: usize,
    table: Option<TableState>,
}

impl Converter {
    fn new() -> Self {
        Self {
            out: String::new(),
            open_stack: Vec::with_capacity(16),
            overflow_depth: 0,
            node_count: 0,
            at_line_start: true,
            pending_blank_line: false,
            pending_ws: false,
            suppress_next_ws: false,
            line_has_content: false,
            quote_depth: 0,
            list_stack: Vec::new(),
            heading_depth: 0,
            pre_depth: 0,
            pre_lang: None,
            pre_buf: String::new(),
            inline_code_depth: 0,
            inline_code_buf: String::new(),
            table_depth: 0,
            table: None,
        }
    }

    fn in_table_cell(&self) -> bool {
        self.table_depth > 0 && self.table.as_ref().is_some_and(|t| t.in_cell)
    }

    fn process(&mut self, html: &str) {
        let bytes = html.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;

        while i < len {
            if bytes[i] == b'<' {
                if i + 1 < len && bytes[i + 1] == b'!' {
                    if bytes[i..].starts_with(b"<!--") {
                        if let Some(rel) = find_subslice(&bytes[i + 4..], b"-->") {
                            i = i + 4 + rel + 3;
                        } else {
                            break;
                        }
                        continue;
                    }
                    // Skip DOCTYPE / declaration
                    if let Some(rel) = find_byte(&bytes[i + 2..], b'>') {
                        i = i + 2 + rel + 1;
                    } else {
                        break;
                    }
                    continue;
                }
                if i + 1 < len && bytes[i + 1] == b'?' {
                    if let Some(rel) = find_subslice(&bytes[i + 2..], b"?>") {
                        i = i + 2 + rel + 2;
                    } else {
                        break;
                    }
                    continue;
                }

                // Closing tag
                if i + 1 < len && bytes[i + 1] == b'/' {
                    let name_start = i + 2;
                    let mut p = name_start;
                    while p < len && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    let tag_start = p;
                    while p < len && is_tag_name_byte(bytes[p]) {
                        p += 1;
                    }
                    let tag_name = html[tag_start..p].to_ascii_lowercase();
                    while p < len && bytes[p] != b'>' {
                        p += 1;
                    }
                    i = if p < len { p + 1 } else { len };
                    if !tag_name.is_empty() {
                        self.handle_close_tag(&tag_name);
                    }
                    continue;
                }

                // Opening tag
                if i + 1 < len && bytes[i + 1].is_ascii_alphabetic() {
                    let mut p = i + 1;
                    while p < len && is_tag_name_byte(bytes[p]) {
                        p += 1;
                    }
                    let tag_name = html[i + 1..p].to_ascii_lowercase();
                    let (attrs, next_pos) = parse_tag_attrs(html, p);
                    i = next_pos;

                    self.node_count += 1;
                    if self.node_count > MAX_NODES {
                        break;
                    }
                    self.handle_open_tag(&tag_name, &attrs);
                    continue;
                }

                // Stray '<' not starting a tag: treat as literal character
                self.handle_text("<");
                i += 1;
            } else {
                let start = i;
                while i < len && bytes[i] != b'<' {
                    i += 1;
                }
                self.handle_text(&html[start..i]);
            }
        }
    }

    fn finish(mut self) -> String {
        while let Some(frame) = self.open_stack.pop() {
            self.close_frame(frame);
        }
        self.out
    }

    fn handle_open_tag(&mut self, tag: &str, attrs: &[Attr<'_>]) {
        // Void tags never push onto the open stack or affect overflow_depth.
        match tag {
            "br" => {
                if self.pre_depth > 0 {
                    self.pre_buf.push('\n');
                } else if self.inline_code_depth > 0 {
                    self.inline_code_buf.push(' ');
                } else if self.in_table_cell() {
                    self.flush_cell_pending_ws_clear();
                    self.flush_pending_inline_opens();
                    self.push_cell_raw("<br>");
                } else if self.heading_depth > 0 {
                    self.pending_ws = true;
                } else {
                    self.emit_soft_newline();
                }
                return;
            }
            "hr" => {
                if self.pre_depth > 0 || self.inline_code_depth > 0 {
                    return;
                }
                if self.in_table_cell() {
                    self.push_cell_raw(" ");
                    return;
                }
                self.flush_pending_inline_opens();
                self.ensure_block_break();
                self.write_line_prefix(false);
                self.out.push_str("---");
                self.line_has_content = true;
                self.at_line_start = false;
                self.finish_block();
                return;
            }
            "img" => {
                if self.pre_depth > 0 || self.inline_code_depth > 0 {
                    return;
                }
                self.emit_image(attrs);
                return;
            }
            "input" => {
                if self.pre_depth > 0 || self.inline_code_depth > 0 {
                    return;
                }
                let is_checkbox = attrs
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("type"))
                    .is_some_and(|a| {
                        decode_entities(a.raw_value)
                            .trim()
                            .eq_ignore_ascii_case("checkbox")
                    });
                if is_checkbox {
                    let checked = attrs.iter().any(|a| a.name.eq_ignore_ascii_case("checked"));
                    let marker = if checked { "[x] " } else { "[ ] " };
                    if let Some(list) = self.list_stack.last_mut() {
                        if list.li_open && list.li_awaiting_checkbox {
                            list.li_awaiting_checkbox = false;
                            list.li_has_content = true;
                            self.pending_ws = false;
                            self.suppress_next_ws = true;
                            self.write_line_prefix(false);
                            self.out.push_str(marker);
                            self.line_has_content = true;
                            self.at_line_start = false;
                            return;
                        }
                    }
                    self.flush_pending_inline_opens();
                    self.emit_raw_inline(marker);
                }
                return;
            }
            _ => {}
        }

        // Enforce strict nesting bound without recursion.
        if self.open_stack.len() >= MAX_NESTING_DEPTH {
            self.overflow_depth += 1;
            return;
        }

        // Inside <pre>, capture language if inner <code> has class; ignore other formatting tags.
        if self.pre_depth > 0 {
            if tag == "code" && self.pre_lang.is_none() {
                if let Some(cls) = attrs.iter().find(|a| a.name.eq_ignore_ascii_case("class")) {
                    let decoded = decode_entities(cls.raw_value);
                    self.pre_lang = extract_code_language(&decoded);
                }
            }
            self.open_stack.push(OpenTag::Passthrough(tag.to_string()));
            return;
        }

        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = (tag.as_bytes()[1] - b'0') as usize;
                self.heading_depth += 1;
                if self.in_table_cell() {
                    if self
                        .table
                        .as_ref()
                        .is_some_and(|t| t.current_cell_has_content)
                    {
                        self.push_cell_raw("<br>");
                    }
                } else {
                    self.ensure_block_break();
                    self.write_line_prefix(false);
                    for _ in 0..level {
                        self.out.push('#');
                    }
                    self.out.push(' ');
                    self.at_line_start = false;
                    self.pending_ws = false;
                    self.line_has_content = false;
                }
                self.open_stack.push(OpenTag::Heading(tag.to_string()));
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "nav"
            | "aside" | "figure" | "figcaption" | "dl" | "dt" | "dd" => {
                if self.in_table_cell() {
                    if tag == "p"
                        && self.table.as_ref().is_some_and(|t| {
                            t.current_cell_has_content && !t.current_cell_buf.ends_with("<br>")
                        })
                    {
                        self.flush_cell_pending_ws_clear();
                        self.push_cell_raw("<br>");
                    }
                } else if self.heading_depth == 0 {
                    // Do not inject blank lines at the very start of a list item (e.g. `<li><p>text</p></li>`).
                    let suppress_break = tag == "p"
                        && self
                            .list_stack
                            .last()
                            .is_some_and(|l| l.li_open && !l.li_has_content);
                    if !suppress_break {
                        self.ensure_block_break();
                    }
                }
                self.open_stack.push(OpenTag::Block(tag.to_string()));
            }
            "blockquote" => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    self.ensure_block_break();
                    self.flush_pending_blank_line();
                    self.quote_depth += 1;
                }
                self.open_stack.push(OpenTag::Blockquote);
            }
            "ul" => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    if self.list_stack.is_empty() {
                        self.ensure_block_break();
                    } else if !self.at_line_start {
                        self.emit_soft_newline();
                    }
                    self.list_stack.push(ListState {
                        kind: ListKind::Unordered,
                        cont_indent: 2,
                        li_open: false,
                        li_awaiting_checkbox: false,
                        li_has_content: false,
                    });
                }
                self.open_stack.push(OpenTag::List {
                    tag: "ul".to_string(),
                });
            }
            "ol" => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    let start_idx = attrs
                        .iter()
                        .find(|a| a.name.eq_ignore_ascii_case("start"))
                        .and_then(|a| decode_entities(a.raw_value).trim().parse::<usize>().ok())
                        .unwrap_or(1);
                    if self.list_stack.is_empty() {
                        self.ensure_block_break();
                    } else if !self.at_line_start {
                        self.emit_soft_newline();
                    }
                    self.list_stack.push(ListState {
                        kind: ListKind::Ordered {
                            next_index: start_idx,
                        },
                        cont_indent: 3,
                        li_open: false,
                        li_awaiting_checkbox: false,
                        li_has_content: false,
                    });
                }
                self.open_stack.push(OpenTag::List {
                    tag: "ol".to_string(),
                });
            }
            "li" => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    if !self.at_line_start {
                        self.emit_soft_newline();
                    }
                    self.pending_ws = false;
                    self.suppress_next_ws = false;
                    // Write blockquote + ancestor list continuation indent before marker.
                    self.write_list_item_prefix();
                    let marker = if let Some(list) = self.list_stack.last_mut() {
                        list.li_open = true;
                        list.li_awaiting_checkbox = true;
                        list.li_has_content = false;
                        match &mut list.kind {
                            ListKind::Unordered => {
                                list.cont_indent = 2;
                                "- ".to_string()
                            }
                            ListKind::Ordered { next_index } => {
                                let m = format!("{}. ", *next_index);
                                list.cont_indent = m.len();
                                *next_index = next_index.saturating_add(1);
                                m
                            }
                        }
                    } else {
                        "- ".to_string()
                    };
                    self.out.push_str(&marker);
                    self.at_line_start = false;
                    self.line_has_content = true;
                } else if self.in_table_cell()
                    && self
                        .table
                        .as_ref()
                        .is_some_and(|t| t.current_cell_has_content)
                {
                    self.push_cell_raw("<br>• ");
                }
                self.open_stack.push(OpenTag::ListItem);
            }
            "strong" | "b" => {
                self.open_stack.push(OpenTag::InlineMarker {
                    tag: tag.to_string(),
                    marker: "**",
                    emitted: false,
                });
            }
            "em" | "i" => {
                self.open_stack.push(OpenTag::InlineMarker {
                    tag: tag.to_string(),
                    marker: "*",
                    emitted: false,
                });
            }
            "del" | "s" | "strike" => {
                self.open_stack.push(OpenTag::InlineMarker {
                    tag: tag.to_string(),
                    marker: "~~",
                    emitted: false,
                });
            }
            "a" => {
                let raw_href = attrs
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("href"))
                    .map(|a| decode_entities(a.raw_value))
                    .unwrap_or_default();
                let clean_href = sanitize_url_attr(&raw_href).unwrap_or_default();
                let title = attrs
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("title"))
                    .map(|a| decode_entities(a.raw_value).trim().to_string())
                    .unwrap_or_default();
                if clean_href.is_empty() {
                    self.open_stack.push(OpenTag::Passthrough("a".to_string()));
                } else {
                    self.open_stack.push(OpenTag::Link {
                        state: LinkState {
                            href: clean_href,
                            title,
                            emitted_open: false,
                            has_content: false,
                        },
                    });
                }
            }
            "pre" => {
                self.pre_depth = 1;
                self.pre_buf.clear();
                self.pre_lang = attrs
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("class"))
                    .and_then(|a| extract_code_language(&decode_entities(a.raw_value)));
                self.open_stack.push(OpenTag::Pre);
            }
            "code" => {
                self.inline_code_depth += 1;
                if self.inline_code_depth == 1 {
                    self.inline_code_buf.clear();
                }
                self.open_stack.push(OpenTag::Code);
            }
            "table" => {
                self.table_depth += 1;
                if self.table_depth == 1 {
                    self.ensure_block_break();
                    self.table = Some(TableState::new());
                }
                self.open_stack.push(OpenTag::Table);
            }
            "thead" | "tbody" | "tfoot" => {
                if self.table_depth == 1 && tag == "thead" {
                    if let Some(t) = self.table.as_mut() {
                        t.in_thead = true;
                    }
                }
                self.open_stack.push(OpenTag::TableSection(tag.to_string()));
            }
            "tr" => {
                if self.table_depth == 1 {
                    if let Some(t) = self.table.as_mut() {
                        if t.in_row && !t.current_row.is_empty() {
                            finalize_table_row(t);
                        }
                        t.in_row = true;
                        t.current_row.clear();
                    }
                } else if self.table_depth > 1 && self.in_table_cell() {
                    self.push_cell_raw("<br>");
                }
                self.open_stack.push(OpenTag::TableRow);
            }
            "th" | "td" => {
                if self.table_depth == 1 {
                    if let Some(t) = self.table.as_mut() {
                        if t.in_cell {
                            finalize_table_cell(t);
                        }
                        t.in_cell = true;
                        t.current_cell_is_header = tag == "th";
                        t.current_cell_align = extract_cell_align(attrs);
                        t.current_cell_buf.clear();
                        t.current_cell_pending_ws = false;
                        t.current_cell_has_content = false;
                    }
                } else if self.table_depth > 1 && self.in_table_cell() {
                    self.push_cell_raw(" ");
                }
                self.open_stack.push(OpenTag::TableCell(tag.to_string()));
            }
            _ => {
                self.open_stack.push(OpenTag::Passthrough(tag.to_string()));
            }
        }
    }

    fn handle_close_tag(&mut self, tag: &str) {
        if is_void_tag(tag) {
            return;
        }
        // Only treat excess closing tags as overflow when matching above MAX_NESTING_DEPTH.
        if self.overflow_depth > 0 {
            self.overflow_depth -= 1;
            return;
        }
        let Some(pos) = self.open_stack.iter().rposition(|f| f.matches_close(tag)) else {
            return;
        };
        while self.open_stack.len() > pos {
            if let Some(frame) = self.open_stack.pop() {
                self.close_frame(frame);
            }
        }
    }

    fn close_frame(&mut self, frame: OpenTag) {
        match frame {
            OpenTag::Block(_) => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    self.finish_block();
                }
            }
            OpenTag::Heading(_) => {
                self.heading_depth = self.heading_depth.saturating_sub(1);
                if !self.in_table_cell() {
                    self.trim_trailing_spaces_on_line();
                    self.finish_block();
                }
            }
            OpenTag::InlineMarker {
                marker, emitted, ..
            } => {
                if emitted {
                    if self.in_table_cell() {
                        self.push_cell_raw(marker);
                    } else {
                        self.out.push_str(marker);
                        self.line_has_content = true;
                        self.at_line_start = false;
                    }
                }
            }
            OpenTag::Link { state } => {
                if state.emitted_open {
                    let close = format_link_close(&state.href, &state.title);
                    if self.in_table_cell() {
                        self.push_cell_raw(&close);
                    } else {
                        self.out.push_str(&close);
                        self.line_has_content = true;
                        self.at_line_start = false;
                    }
                } else if !state.has_content {
                    // Empty link text with valid href: emit autolink `<url>`.
                    self.flush_pending_inline_opens();
                    let autolink = format_empty_link(&state.href);
                    if self.in_table_cell() {
                        self.flush_cell_pending_ws();
                        self.push_cell_raw(&autolink);
                    } else {
                        self.flush_pending_ws();
                        self.write_line_prefix(false);
                        self.out.push_str(&autolink);
                        self.line_has_content = true;
                        self.at_line_start = false;
                        if let Some(list) = self.list_stack.last_mut() {
                            if list.li_open {
                                list.li_has_content = true;
                                list.li_awaiting_checkbox = false;
                            }
                        }
                    }
                }
            }
            OpenTag::Blockquote => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    self.trim_trailing_spaces_on_line();
                    self.quote_depth = self.quote_depth.saturating_sub(1);
                    self.finish_block();
                }
            }
            OpenTag::List { .. } => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    self.list_stack.pop();
                    if self.list_stack.is_empty() {
                        self.finish_block();
                    } else {
                        self.emit_soft_newline();
                    }
                }
            }
            OpenTag::ListItem => {
                if !self.in_table_cell() && self.heading_depth == 0 {
                    if let Some(list) = self.list_stack.last_mut() {
                        list.li_open = false;
                        list.li_awaiting_checkbox = false;
                    }
                    self.trim_trailing_spaces_on_line();
                    if !self.at_line_start {
                        self.emit_soft_newline();
                    }
                }
            }
            OpenTag::Pre => {
                self.pre_depth = 0;
                let lang = self.pre_lang.take();
                let content = std::mem::take(&mut self.pre_buf);
                self.emit_pre_block(lang.as_deref(), &content);
            }
            OpenTag::Code => {
                self.inline_code_depth = self.inline_code_depth.saturating_sub(1);
                if self.inline_code_depth == 0 {
                    let content = std::mem::take(&mut self.inline_code_buf);
                    self.emit_inline_code(&content);
                }
            }
            OpenTag::Table => {
                if self.table_depth == 1 {
                    self.table_depth = 0;
                    if let Some(mut table) = self.table.take() {
                        if table.in_cell {
                            finalize_table_cell(&mut table);
                        }
                        if table.in_row && !table.current_row.is_empty() {
                            finalize_table_row(&mut table);
                        }
                        self.emit_table(table);
                    }
                } else {
                    self.table_depth = self.table_depth.saturating_sub(1);
                }
            }
            OpenTag::TableSection(t) => {
                if self.table_depth == 1 && t == "thead" {
                    if let Some(table) = self.table.as_mut() {
                        table.in_thead = false;
                    }
                }
            }
            OpenTag::TableRow => {
                if self.table_depth == 1 {
                    if let Some(table) = self.table.as_mut() {
                        if table.in_cell {
                            finalize_table_cell(table);
                        }
                        if table.in_row && !table.current_row.is_empty() {
                            finalize_table_row(table);
                        }
                        table.in_row = false;
                    }
                }
            }
            OpenTag::TableCell(_) => {
                if self.table_depth == 1 {
                    if let Some(table) = self.table.as_mut() {
                        if table.in_cell {
                            finalize_table_cell(table);
                        }
                    }
                }
            }
            OpenTag::Passthrough(_) => {}
        }
    }

    fn handle_text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        if decoded.is_empty() {
            return;
        }

        if self.pre_depth > 0 {
            push_normalized_newlines(&mut self.pre_buf, &decoded);
            return;
        }
        if self.inline_code_depth > 0 {
            self.inline_code_buf.push_str(&decoded);
            return;
        }
        // Ignore text sitting directly between <table>/<tr>/<td> structural tags.
        if self.table_depth > 0 && !self.in_table_cell() {
            return;
        }

        if self.in_table_cell() {
            self.handle_cell_text(&decoded);
            return;
        }

        let in_link = self
            .open_stack
            .iter()
            .any(|f| matches!(f, OpenTag::Link { .. }));

        for ch in decoded.chars() {
            if ch.is_ascii_whitespace() {
                if self.suppress_next_ws {
                    continue;
                }
                if self.line_has_content || !self.at_line_start {
                    self.pending_ws = true;
                }
                continue;
            }
            // Non-whitespace character
            self.suppress_next_ws = false;
            if let Some(list) = self.list_stack.last_mut() {
                if list.li_open {
                    list.li_has_content = true;
                    list.li_awaiting_checkbox = false;
                }
            }
            self.flush_pending_ws();
            self.write_line_prefix(false);
            self.flush_pending_inline_opens();
            if in_link && (ch == '[' || ch == ']') {
                self.out.push('\\');
            }
            self.out.push(ch);
            self.line_has_content = true;
            self.at_line_start = false;
        }
    }

    fn handle_cell_text(&mut self, decoded: &str) {
        let in_link = self
            .open_stack
            .iter()
            .any(|f| matches!(f, OpenTag::Link { .. }));

        for ch in decoded.chars() {
            if ch.is_ascii_whitespace() {
                if self
                    .table
                    .as_ref()
                    .is_some_and(|t| t.current_cell_has_content)
                {
                    if let Some(t) = self.table.as_mut() {
                        t.current_cell_pending_ws = true;
                    }
                }
                continue;
            }
            self.flush_cell_pending_ws();
            self.flush_pending_inline_opens();
            if let Some(t) = self.table.as_mut() {
                if ch == '|' || (in_link && (ch == '[' || ch == ']')) {
                    t.current_cell_buf.push('\\');
                }
                t.current_cell_buf.push(ch);
                t.current_cell_has_content = true;
            }
        }
    }

    fn emit_image(&mut self, attrs: &[Attr<'_>]) {
        let raw_src = attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("src"))
            .map(|a| decode_entities(a.raw_value))
            .unwrap_or_default();
        let Some(src) = sanitize_url_attr(&raw_src) else {
            return;
        };

        let width_is_pixel = attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("width"))
            .is_some_and(|a| is_tracking_pixel_dim(&decode_entities(a.raw_value)));
        let height_is_pixel = attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("height"))
            .is_some_and(|a| is_tracking_pixel_dim(&decode_entities(a.raw_value)));
        if width_is_pixel || height_is_pixel {
            return;
        }

        let raw_alt = attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("alt"))
            .map(|a| decode_entities(a.raw_value))
            .unwrap_or_default();
        let alt = escape_label(&raw_alt, self.in_table_cell());
        let title = attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("title"))
            .map(|a| decode_entities(a.raw_value).trim().to_string())
            .unwrap_or_default();

        let dest_close = format_link_close(&src, &title);
        let md = format!("![{alt}{dest_close}");
        self.emit_raw_inline(&md);
    }

    fn emit_inline_code(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let mut normalized = String::with_capacity(raw.len());
        for ch in raw.chars() {
            match ch {
                '\r' | '\n' => {
                    if !normalized.ends_with(' ') {
                        normalized.push(' ');
                    }
                }
                '|' if self.in_table_cell() => normalized.push_str("\\|"),
                other => normalized.push(other),
            }
        }
        if normalized.is_empty() {
            return;
        }
        let fence_len = longest_backtick_run(&normalized) + 1;
        let starts_or_ends_bt = normalized.starts_with('`') || normalized.ends_with('`');
        let padded_space = normalized.starts_with(' ')
            && normalized.ends_with(' ')
            && normalized.bytes().any(|b| b != b' ');
        let need_pad = starts_or_ends_bt || padded_space;

        let mut span = String::with_capacity(normalized.len() + fence_len * 2 + 2);
        for _ in 0..fence_len {
            span.push('`');
        }
        if need_pad {
            span.push(' ');
        }
        span.push_str(&normalized);
        if need_pad {
            span.push(' ');
        }
        for _ in 0..fence_len {
            span.push('`');
        }
        self.emit_raw_inline(&span);
    }

    fn emit_pre_block(&mut self, lang: Option<&str>, raw: &str) {
        let mut body = raw;
        if let Some(stripped) = body.strip_suffix('\n') {
            body = stripped;
        }
        if body.is_empty() {
            return;
        }
        if self.in_table_cell() {
            // GFM table cells cannot contain multi-line fenced code blocks.
            let mut first = true;
            for line in body.split('\n') {
                if !first {
                    self.push_cell_raw("<br>");
                }
                first = false;
                if !line.is_empty() {
                    self.emit_inline_code(line);
                }
            }
            return;
        }

        let fence_len = longest_backtick_run(body).max(2) + 1;
        let fence: String = std::iter::repeat_n('`', fence_len).collect();

        self.ensure_block_break();
        self.write_line_prefix(false);
        self.out.push_str(&fence);
        if let Some(l) = lang {
            self.out.push_str(l);
        }
        self.out.push('\n');
        self.at_line_start = true;
        self.line_has_content = false;

        for line in body.split('\n') {
            self.write_line_prefix(line.is_empty());
            self.out.push_str(line);
            self.out.push('\n');
            self.at_line_start = true;
            self.line_has_content = false;
        }

        self.write_line_prefix(false);
        self.out.push_str(&fence);
        self.at_line_start = false;
        self.line_has_content = true;
        self.finish_block();
    }

    fn emit_table(&mut self, mut table: TableState) {
        if table.rows.is_empty() {
            return;
        }
        // Promote header row to index 0 if <thead> appeared after body rows.
        if let Some(h_idx) = table.header_row_idx {
            if h_idx > 0 && h_idx < table.rows.len() {
                let header = table.rows.remove(h_idx);
                table.rows.insert(0, header);
            }
        }
        let col_count = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if col_count == 0 {
            return;
        }

        let mut aligns = vec![ColAlign::None; col_count];
        for (c, slot) in aligns.iter_mut().enumerate() {
            // Prefer header row alignment, then first non-None alignment in that column.
            if let Some(cell) = table.rows[0].get(c) {
                if cell.align != ColAlign::None {
                    *slot = cell.align;
                    continue;
                }
            }
            for row in &table.rows[1..] {
                if let Some(cell) = row.get(c) {
                    if cell.align != ColAlign::None {
                        *slot = cell.align;
                        break;
                    }
                }
            }
        }

        self.ensure_block_break();

        // Header row (row 0 — handles missing <thead> gracefully)
        self.write_table_row(&table.rows[0], col_count);

        // Alignment delimiter row
        self.write_line_prefix(false);
        self.out.push('|');
        for align in &aligns {
            self.out.push(' ');
            self.out.push_str(align.as_delim());
            self.out.push_str(" |");
        }
        self.out.push('\n');
        self.at_line_start = true;
        self.line_has_content = false;

        // Body rows
        for row in &table.rows[1..] {
            self.write_table_row(row, col_count);
        }

        self.pending_blank_line = true;
        self.at_line_start = true;
        self.line_has_content = false;
        self.pending_ws = false;
    }

    fn write_table_row(&mut self, row: &[TableCell], col_count: usize) {
        self.write_line_prefix(false);
        self.out.push('|');
        for c in 0..col_count {
            self.out.push(' ');
            if let Some(cell) = row.get(c) {
                self.out.push_str(&cell.text);
            }
            self.out.push_str(" |");
        }
        self.out.push('\n');
        self.at_line_start = true;
        self.line_has_content = false;
    }

    fn emit_raw_inline(&mut self, s: &str) {
        if self.in_table_cell() {
            self.flush_cell_pending_ws();
            self.flush_pending_inline_opens();
            self.push_cell_raw(s);
            return;
        }
        if let Some(list) = self.list_stack.last_mut() {
            if list.li_open {
                list.li_has_content = true;
                list.li_awaiting_checkbox = false;
            }
        }
        self.suppress_next_ws = false;
        self.flush_pending_ws();
        self.write_line_prefix(false);
        self.flush_pending_inline_opens();
        self.out.push_str(s);
        self.line_has_content = true;
        self.at_line_start = false;
    }

    fn push_cell_raw(&mut self, s: &str) {
        if let Some(t) = self.table.as_mut() {
            t.current_cell_buf.push_str(s);
            if !s.is_empty() {
                t.current_cell_has_content = true;
            }
        }
    }

    fn flush_pending_inline_opens(&mut self) {
        let mut emitted_buf = String::new();
        for frame in &mut self.open_stack {
            match frame {
                OpenTag::InlineMarker {
                    marker, emitted, ..
                } if !*emitted => {
                    emitted_buf.push_str(marker);
                    *emitted = true;
                }
                OpenTag::Link { state } if !state.emitted_open => {
                    emitted_buf.push('[');
                    state.emitted_open = true;
                    state.has_content = true;
                }
                _ => {}
            }
        }
        if !emitted_buf.is_empty() {
            if self.in_table_cell() {
                self.push_cell_raw(&emitted_buf);
            } else {
                self.out.push_str(&emitted_buf);
                self.line_has_content = true;
                self.at_line_start = false;
            }
        }
    }

    fn flush_pending_ws(&mut self) {
        if self.pending_ws {
            self.pending_ws = false;
            if !self.at_line_start && self.line_has_content {
                self.out.push(' ');
            }
        }
    }

    fn flush_cell_pending_ws(&mut self) {
        if let Some(t) = self.table.as_mut() {
            if t.current_cell_pending_ws {
                t.current_cell_pending_ws = false;
                if t.current_cell_has_content && !t.current_cell_buf.ends_with(' ') {
                    t.current_cell_buf.push(' ');
                }
            }
        }
    }

    fn flush_cell_pending_ws_clear(&mut self) {
        if let Some(t) = self.table.as_mut() {
            t.current_cell_pending_ws = false;
        }
    }

    fn flush_pending_blank_line(&mut self) {
        if self.pending_blank_line {
            self.pending_blank_line = false;
            if !self.out.is_empty() {
                self.write_raw_prefix(true);
                self.out.push('\n');
            }
        }
    }

    fn write_line_prefix(&mut self, is_blank_line: bool) {
        if !self.at_line_start {
            return;
        }
        self.flush_pending_blank_line();
        self.write_raw_prefix(is_blank_line);
        self.at_line_start = false;
    }

    fn write_list_item_prefix(&mut self) {
        if !self.at_line_start {
            return;
        }
        self.flush_pending_blank_line();
        if self.quote_depth > 0 {
            for _ in 0..self.quote_depth {
                self.out.push_str("> ");
            }
        }
        // Indent by all ancestor lists (excluding the innermost list owning this <li>).
        if self.list_stack.len() > 1 {
            let spaces: usize = self.list_stack[..self.list_stack.len() - 1]
                .iter()
                .map(|l| l.cont_indent)
                .sum();
            for _ in 0..spaces {
                self.out.push(' ');
            }
        }
        self.at_line_start = false;
    }

    fn write_raw_prefix(&mut self, is_blank_line: bool) {
        if self.quote_depth > 0 {
            if is_blank_line {
                for idx in 0..self.quote_depth {
                    self.out.push('>');
                    if idx + 1 < self.quote_depth {
                        self.out.push(' ');
                    }
                }
                return;
            }
            for _ in 0..self.quote_depth {
                self.out.push_str("> ");
            }
        }
        if !is_blank_line && !self.list_stack.is_empty() {
            let spaces: usize = self.list_stack.iter().map(|l| l.cont_indent).sum();
            for _ in 0..spaces {
                self.out.push(' ');
            }
        }
    }

    fn ensure_block_break(&mut self) {
        self.pending_ws = false;
        if !self.at_line_start {
            self.trim_trailing_spaces_on_line();
            self.out.push('\n');
            self.at_line_start = true;
            self.line_has_content = false;
        }
        if !self.out.is_empty() {
            self.pending_blank_line = true;
        }
    }

    fn finish_block(&mut self) {
        self.pending_ws = false;
        if !self.at_line_start {
            self.trim_trailing_spaces_on_line();
            self.out.push('\n');
            self.at_line_start = true;
            self.line_has_content = false;
        }
        if !self.out.is_empty() {
            self.pending_blank_line = true;
        }
    }

    fn emit_soft_newline(&mut self) {
        self.pending_ws = false;
        if !self.at_line_start {
            self.trim_trailing_spaces_on_line();
            self.out.push('\n');
            self.at_line_start = true;
            self.line_has_content = false;
        }
    }

    fn trim_trailing_spaces_on_line(&mut self) {
        let line_start = self.out.rfind('\n').map_or(0, |idx| idx + 1);
        let suffix = &self.out[line_start..];
        let trimmed_len = suffix.trim_end_matches([' ', '\t']).len();
        if trimmed_len < suffix.len() {
            // Preserve a single trailing space for pure blockquote prefix (`> `)?
            // Actually trimming trailing spaces before `\n` is strictly cleaner in GFM.
            self.out.truncate(line_start + trimmed_len);
        }
    }
}

fn finalize_table_cell(table: &mut TableState) {
    table.in_cell = false;
    table.current_cell_pending_ws = false;
    if table.truncated {
        table.current_cell_buf.clear();
        return;
    }
    if table.cell_count >= MAX_TABLE_CELLS {
        table.truncated = true;
        table.current_cell_buf.clear();
        return;
    }
    table.cell_count += 1;
    let raw = std::mem::take(&mut table.current_cell_buf);
    let cleaned = normalize_table_cell_text(&raw);
    table.current_row.push(TableCell {
        text: cleaned,
        is_header: table.current_cell_is_header,
        align: table.current_cell_align,
    });
}

fn finalize_table_row(table: &mut TableState) {
    let row = std::mem::take(&mut table.current_row);
    let has_th = row.iter().any(|c| c.is_header);
    if table.header_row_idx.is_none() && (table.in_thead || has_th) {
        table.header_row_idx = Some(table.rows.len());
    }
    table.rows.push(row);
}

fn normalize_table_cell_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len());
    for part in trimmed.split("<br>") {
        let seg = part.trim();
        if !out.is_empty() {
            out.push_str("<br>");
        }
        out.push_str(seg);
    }
    out
}

fn extract_cell_align(attrs: &[Attr<'_>]) -> ColAlign {
    if let Some(a) = attrs.iter().find(|a| a.name.eq_ignore_ascii_case("align")) {
        let align = ColAlign::from_attr(&decode_entities(a.raw_value));
        if align != ColAlign::None {
            return align;
        }
    }
    if let Some(s) = attrs.iter().find(|a| a.name.eq_ignore_ascii_case("style")) {
        let decoded = decode_entities(s.raw_value);
        if let Some(align) = extract_style_text_align(&decoded) {
            return ColAlign::from_attr(align);
        }
    }
    ColAlign::None
}

fn is_void_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "input")
}

fn is_tag_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':'
}

fn parse_tag_attrs<'a>(html: &'a str, mut p: usize) -> (Vec<Attr<'a>>, usize) {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut attrs = Vec::new();

    while p < len {
        while p < len && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= len {
            break;
        }
        if bytes[p] == b'>' {
            p += 1;
            break;
        }
        if bytes[p] == b'/' {
            p += 1;
            if p < len && bytes[p] == b'>' {
                p += 1;
                break;
            }
            continue;
        }
        let name_start = p;
        while p < len
            && !bytes[p].is_ascii_whitespace()
            && bytes[p] != b'='
            && bytes[p] != b'>'
            && bytes[p] != b'/'
        {
            p += 1;
        }
        let name = &html[name_start..p];
        if name.is_empty() {
            p += 1;
            continue;
        }
        while p < len && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        let raw_value = if p < len && bytes[p] == b'=' {
            p += 1;
            while p < len && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            if p < len && (bytes[p] == b'"' || bytes[p] == b'\'') {
                let quote = bytes[p];
                p += 1;
                let val_start = p;
                while p < len && bytes[p] != quote {
                    p += 1;
                }
                let val = &html[val_start..p];
                if p < len {
                    p += 1;
                }
                val
            } else {
                let val_start = p;
                while p < len && !bytes[p].is_ascii_whitespace() && bytes[p] != b'>' {
                    p += 1;
                }
                &html[val_start..p]
            }
        } else {
            ""
        };
        attrs.push(Attr { name, raw_value });
    }

    (attrs, p)
}

fn find_byte(haystack: &[u8], needle: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == needle)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn decode_entities(raw: &str) -> Cow<'_, str> {
    if !raw.as_bytes().contains(&b'&') {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = bytes[i + 1..len.min(i + 16)]
                .iter()
                .position(|&b| b == b';')
            {
                let entity = &raw[i + 1..i + 1 + semi_rel];
                if let Some(decoded) = resolve_entity(entity) {
                    if let Some(s) = decoded {
                        out.push_str(s);
                    }
                    i += semi_rel + 2;
                    continue;
                }
                if let Some(ch_opt) = resolve_numeric_entity(entity) {
                    if let Some(ch) = ch_opt {
                        out.push(ch);
                    }
                    i += semi_rel + 2;
                    continue;
                }
            }
            out.push('&');
            i += 1;
        } else {
            let start = i;
            while i < len && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&raw[start..i]);
        }
    }

    Cow::Owned(out)
}

fn resolve_entity(name: &str) -> Option<Option<&'static str>> {
    let val = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "times" => "×",
        "divide" => "÷",
        "plusmn" => "±",
        "deg" => "°",
        "middot" => "·",
        _ => return None,
    };
    Some(Some(val))
}

/// Returns `Some(Some(ch))` for valid numeric entities, `Some(None)` for invalid/null/surrogate
/// numeric entities that should be stripped cleanly, and `None` when not a numeric entity.
fn resolve_numeric_entity(entity: &str) -> Option<Option<char>> {
    let rest = entity.strip_prefix('#')?;
    let code = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(None);
        }
        u32::from_str_radix(hex, 16).ok()?
    } else {
        if rest.is_empty() || rest.len() > 8 || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return Some(None);
        }
        rest.parse::<u32>().ok()?
    };
    if code == 0 {
        return Some(None);
    }
    Some(char::from_u32(code))
}

fn escape_label(raw: &str, escape_pipe: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '[' | ']' => {
                out.push('\\');
                out.push(ch);
            }
            '|' if escape_pipe => out.push_str("\\|"),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out.trim().to_string()
}

fn format_link_close(href: &str, title: &str) -> String {
    let dest = format_dest(href);
    if title.is_empty() {
        format!("]({dest})")
    } else {
        let mut clean_title = String::with_capacity(title.len());
        for ch in title.chars() {
            match ch {
                '\\' | '"' => {
                    clean_title.push('\\');
                    clean_title.push(ch);
                }
                '\r' | '\n' => clean_title.push(' '),
                other => clean_title.push(other),
            }
        }
        format!("]({dest} \"{clean_title}\")")
    }
}

fn format_dest(href: &str) -> String {
    let needs_angles = href
        .bytes()
        .any(|b| b.is_ascii_whitespace() || b == b'(' || b == b')' || b == b'<' || b == b'>');
    if !needs_angles {
        return href.to_string();
    }
    let mut out = String::with_capacity(href.len() + 2);
    out.push('<');
    for ch in href.chars() {
        match ch {
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\r' | '\n' | '\t' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push('>');
    out
}

fn format_empty_link(href: &str) -> String {
    if href
        .bytes()
        .any(|b| b.is_ascii_whitespace() || b == b'<' || b == b'>')
    {
        format!("[{}]({})", href, format_dest(href))
    } else {
        format!("<{href}>")
    }
}

fn longest_backtick_run(s: &str) -> usize {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for b in s.bytes() {
        if b == b'`' {
            cur += 1;
            if cur > max_run {
                max_run = cur;
            }
        } else {
            cur = 0;
        }
    }
    max_run
}

fn push_normalized_newlines(out: &mut String, s: &str) {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            out.push('\n');
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\r' {
                i += 1;
            }
            out.push_str(&s[start..i]);
        }
    }
}

fn collapse_blank_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut fence_len: Option<usize> = None;
    let mut blank_run = 0usize;

    for raw_line in input.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let stripped_quotes = strip_quote_prefix(line);
        let trimmed = stripped_quotes.trim_start();

        if let Some(open_len) = fence_len {
            out.push_str(line);
            out.push('\n');
            blank_run = 0;
            if is_closing_fence(trimmed, open_len) {
                fence_len = None;
            }
            continue;
        }

        if let Some(open_len) = opening_fence_len(trimmed) {
            blank_run = 0;
            fence_len = Some(open_len);
            out.push_str(line);
            out.push('\n');
            continue;
        }

        let is_blank = stripped_quotes.trim().is_empty();
        if is_blank {
            if out.is_empty() {
                continue;
            }
            blank_run += 1;
            if blank_run <= 1 {
                // Keep quote markers without trailing spaces on blank quote lines.
                if line.trim_start().starts_with('>') {
                    out.push_str(line.trim_end());
                }
                out.push('\n');
            }
        } else {
            blank_run = 0;
            out.push_str(line.trim_end_matches([' ', '\t']));
            out.push('\n');
        }
    }

    // Trim trailing blank lines cleanly.
    while out.ends_with('\n') || out.ends_with(' ') || out.ends_with('\t') {
        let last_line_start = out
            .trim_end_matches('\n')
            .rfind('\n')
            .map_or(0, |idx| idx + 1);
        let tail = &out[last_line_start..];
        if tail.trim_end_matches('\n').trim().is_empty()
            || strip_quote_prefix(tail.trim_end_matches('\n'))
                .trim()
                .is_empty()
        {
            out.truncate(last_line_start);
        } else {
            while out.ends_with(['\n', ' ', '\t']) {
                out.pop();
            }
            break;
        }
    }

    out
}

fn strip_quote_prefix(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start_matches([' ', '\t']);
        if let Some(after) = trimmed.strip_prefix('>') {
            s = after.strip_prefix(' ').unwrap_or(after);
        } else {
            return s;
        }
    }
}

fn opening_fence_len(trimmed: &str) -> Option<usize> {
    let bytes = trimmed.as_bytes();
    let mut n = 0usize;
    while n < bytes.len() && bytes[n] == b'`' {
        n += 1;
    }
    if n >= 3 {
        // Info string in a backtick fence cannot contain backticks.
        if !bytes[n..].contains(&b'`') {
            return Some(n);
        }
    }
    None
}

fn is_closing_fence(trimmed: &str, open_len: usize) -> bool {
    let bytes = trimmed.as_bytes();
    let mut n = 0usize;
    while n < bytes.len() && bytes[n] == b'`' {
        n += 1;
    }
    n >= open_len && trimmed[n..].trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_and_whitespace() {
        assert_eq!(html_to_markdown("").unwrap(), "");
        assert_eq!(html_to_markdown("   \n\t  ").unwrap(), "");
    }

    #[test]
    fn test_oversized_input_rejected() {
        let big = "a".repeat(MAX_PASTE_HTML_BYTES + 1);
        let err = html_to_markdown(&big).expect_err("oversized HTML must fail");
        assert!(err.contains("maximum"));
    }

    #[test]
    fn test_headings_and_inline_formatting() {
        let html = "\
            <h1>Title</h1>\
            <h2>Sub <em>Heading</em></h2>\
            <p>Hello <strong>bold</strong>, <b>b</b>, <em>italic</em>, <i>i</i>, \
            <del>del</del>, <s>s</s>, <strike>strike</strike>.</p>\
            <p>Spaces: <strong> padded </strong> and empty: <strong></strong><em>   </em>.</p>\
            <hr>\
            <p>Line 1<br>Line 2</p>";
        let md = html_to_markdown(html).unwrap();
        assert_eq!(
            md,
            "# Title\n\n## Sub *Heading*\n\nHello **bold**, **b**, *italic*, *i*, ~~del~~, ~~s~~, ~~strike~~.\n\nSpaces: **padded** and empty: .\n\n---\n\nLine 1\nLine 2"
        );
    }

    #[test]
    fn test_inline_code_and_fenced_code_blocks() {
        let html = "\
            <p>Use <code>foo</code> and <code>`bar`</code> and <code>  spaced  </code>.</p>\
            <pre><code class=\"hljs language-rs\">fn main() {\n    println!(\"hi\");\n}\n</code></pre>\
            <pre><code>```md\nhello\n```</code></pre>";
        let md = html_to_markdown(html).unwrap();
        assert!(md.contains("`foo`"), "md was:\n{md}");
        assert!(md.contains("`` `bar` ``"), "md was:\n{md}");
        assert!(
            md.contains("`   spaced   `") || md.contains("`  spaced  `"),
            "md was:\n{md}"
        );
        assert!(
            md.contains("```rs\nfn main() {\n    println!(\"hi\");\n}\n```"),
            "md was:\n{md}"
        );
        assert!(
            md.contains("````\n```md\nhello\n```\n````"),
            "md was:\n{md}"
        );
    }

    #[test]
    fn test_lists_nested_ordered_start_and_task_lists() {
        let html = "\
            <ul>\
              <li>One</li>\
              <li>Two<ul><li>Two A</li><li>Two B</li></ul></li>\
            </ul>\
            <ol start=\"5\">\
              <li>Fifth</li>\
              <li>Sixth</li>\
            </ol>\
            <ul>\
              <li><input type=\"checkbox\" checked> Done task</li>\
              <li><input type=\"checkbox\"> Todo task</li>\
            </ul>";
        let md = html_to_markdown(html).unwrap();
        assert!(
            md.contains("- One\n- Two\n  - Two A\n  - Two B"),
            "md was:\n{md}"
        );
        assert!(md.contains("5. Fifth\n6. Sixth"), "md was:\n{md}");
        assert!(
            md.contains("- [x] Done task\n- [ ] Todo task"),
            "md was:\n{md}"
        );
    }

    #[test]
    fn test_blockquotes_and_nested() {
        let html = "\
            <blockquote>\
              <p>Outer one</p>\
              <blockquote><p>Inner</p></blockquote>\
              <p>Outer two</p>\
            </blockquote>";
        let md = html_to_markdown(html).unwrap();
        assert_eq!(md, "> Outer one\n>\n> > Inner\n>\n> Outer two");
    }

    #[test]
    fn test_links_and_images() {
        let html = "\
            <p><a href=\"https://example.com\">Example</a></p>\
            <p><a href=\"https://example.com/a (1)/b c\">Space [link]</a></p>\
            <p><a href=\"https://example.com/titled\" title=\"My Title\">Titled</a></p>\
            <p><a href=\"https://example.com/empty\"></a></p>\
            <p><img src=\"https://example.com/pic.png\" alt=\"Logo [v2]\" width=\"200\" height=\"100\"></p>\
            <p><img src=\"https://evil.com/px.gif\" width=\"1\" height=\"1\" alt=\"tracker\"></p>\
            <p><img src=\"https://evil.com/zero.gif\" width=\"0\" alt=\"zero\"></p>\
            <p><img src=\"https://evil.com/onepx.gif\" height=\"1px\" alt=\"onepx\"></p>\
            <p><img src=\"\" alt=\"empty\"></p>";
        let md = html_to_markdown(html).unwrap();
        assert!(
            md.contains("[Example](https://example.com)"),
            "md was:\n{md}"
        );
        assert!(
            md.contains("[Space \\[link\\]](<https://example.com/a (1)/b c>)"),
            "md was:\n{md}"
        );
        assert!(
            md.contains("[Titled](https://example.com/titled \"My Title\")"),
            "md was:\n{md}"
        );
        assert!(md.contains("<https://example.com/empty>"), "md was:\n{md}");
        assert!(
            md.contains("![Logo \\[v2\\]](https://example.com/pic.png)"),
            "md was:\n{md}"
        );
        assert!(!md.contains("px.gif"), "tracking pixel leaked:\n{md}");
        assert!(!md.contains("zero.gif"), "0px tracking pixel leaked:\n{md}");
        assert!(
            !md.contains("onepx.gif"),
            "1px tracking pixel leaked:\n{md}"
        );
        assert!(!md.contains("![empty]"), "empty src leaked:\n{md}");
    }

    #[test]
    fn test_tables_alignment_pipe_escape_missing_thead_and_br() {
        let html = "\
            <table>\
              <thead>\
                <tr><th align=\"left\">Name</th><th align=\"center\">Score</th><th style=\"text-align: right; color: red\">Notes</th></tr>\
              </thead>\
              <tbody>\
                <tr><td>a | b</td><td>10</td><td>line1<br>line2</td></tr>\
              </tbody>\
            </table>\
            <table>\
              <tr><td>Col1</td><td>Col2</td></tr>\
              <tr><td>V1</td><td>V2</td></tr>\
            </table>";
        let md = html_to_markdown(html).unwrap();
        assert!(
            md.contains("| Name | Score | Notes |\n| :--- | :---: | ---: |\n| a \\| b | 10 | line1<br>line2 |"),
            "md was:\n{md}"
        );
        assert!(
            md.contains("| Col1 | Col2 |\n| --- | --- |\n| V1 | V2 |"),
            "md was:\n{md}"
        );
    }

    #[test]
    fn test_xss_and_dangerous_schemes_neutralized() {
        let payloads = [
            "<script>alert(1)</script><p>safe</p>",
            "<style>body{display:none}</style><p>safe</p>",
            "<iframe src=\"https://evil.com\"></iframe><p>safe</p>",
            "<svg onload=alert(1)><script>alert(2)</script></svg><p>safe</p>",
            "<math><mtext>bad</mtext></math><p>safe</p>",
            "<object data=\"evil.swf\">obj</object><p>safe</p>",
            "<embed src=\"evil.swf\"><p>safe</p>",
            "<img src=x onerror=alert(1)><p>safe</p>",
            "<a href=\"javascript:alert(1)\">click</a>",
            "<a href=\"java\tscript:alert(1)\">click2</a>",
            "<a href=\"vbscript:msgbox(1)\">vb</a>",
            "<img src=\"data:text/html,<script>alert(1)</script>\"><p>safe</p>",
            "<img src=\"\\\\server\\share\\x.png\"><p>safe</p>",
            "<img src=\"//server/share/x.png\"><p>safe</p>",
            "<a href=\"file://server/share\">net</a>",
            "<a href=\"file:///C:/Windows/System32\">local</a>",
        ];

        for payload in payloads {
            let md = html_to_markdown(payload).unwrap();
            let lower = md.to_ascii_lowercase();
            assert!(
                !lower.contains("<script"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("alert("),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("msgbox("),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("onerror"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("onload"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("javascript:"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("vbscript:"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("data:text"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("display:none"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("evil.com"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("evil.swf"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("\\\\server"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("//server"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("file://"),
                "payload leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("obj"),
                "object content leaked: {payload} -> {md}"
            );
            assert!(
                !lower.contains("bad"),
                "math content leaked: {payload} -> {md}"
            );
        }
    }

    #[test]
    fn test_deep_nesting_no_overflow() {
        let divs = format!("{}deep{}", "<div>".repeat(500), "</div>".repeat(500));
        let md_div = html_to_markdown(&divs).unwrap();
        assert_eq!(md_div, "deep");

        let quotes = format!(
            "{}nested{}",
            "<blockquote>".repeat(500),
            "</blockquote>".repeat(500)
        );
        let md_quote = html_to_markdown(&quotes).unwrap();
        assert!(md_quote.contains("nested"));
        assert!(md_quote.starts_with('>'));
    }

    #[test]
    fn test_malformed_and_unclosed_tags() {
        let html = "<div><p><strong>Bold and <em>italic</p><a href=\"https://example.com\">open";
        let md = html_to_markdown(html).unwrap();
        assert!(
            md.contains("**Bold and *italic***") || md.contains("Bold and"),
            "md was:\n{md}"
        );
        assert!(md.contains("[open](https://example.com)"), "md was:\n{md}");
    }

    #[test]
    fn test_large_500_row_table() {
        let mut html = String::from("<table><thead><tr><th>#</th><th>Val</th></tr></thead><tbody>");
        for i in 0..500 {
            html.push_str(&format!("<tr><td>{i}</td><td>row {i}</td></tr>"));
        }
        html.push_str("</tbody></table>");

        let md = html_to_markdown(&html).unwrap();
        let line_count = md.lines().count();
        assert_eq!(line_count, 502, "expected header + delim + 500 rows");
        assert!(md.contains("| 499 | row 499 |"));
    }

    #[test]
    fn test_multibyte_utf8_and_bidi_stripped() {
        let html = concat!(
            "<p>日本語 🚀 café\u{0301} \u{202E}spoof\u{2066}end\u{200F}</p>",
            "<table><tr><th style=\"text-align: 🚀🚀🚀\">h</th></tr>",
            "<tr><td><img src=\"https://example.com/a.png\" width=\"🚀\" alt=\"pic\"></td></tr></table>",
        );
        let md = html_to_markdown(html).unwrap();
        assert!(md.contains("日本語 🚀 café\u{0301}"));
        assert!(!md.contains('\u{202E}'));
        assert!(!md.contains('\u{2066}'));
        assert!(!md.contains('\u{200F}'));
        assert!(md.contains("spoofend"));
        assert!(md.contains("![pic](https://example.com/a.png)"));
    }

    #[test]
    fn test_html_entities_and_invalid_numeric() {
        let html = "<p>&amp; &lt; &gt; &quot; &#39; &apos; a&nbsp;b &#65; &#x1F600; &#0; &#xD800; &#99999999;</p>";
        let md = html_to_markdown(html).unwrap();
        assert!(md.contains("& < > \" ' ' a b A 😀"), "md was:\n{md}");
        assert!(!md.contains('\0'));
    }

    #[test]
    fn test_inline_code_inside_table_escapes_pipe() {
        let html = "<table><tr><th>Expr</th></tr><tr><td><code>a || b</code></td></tr></table>";
        let md = html_to_markdown(html).unwrap();
        assert!(md.contains("| `a \\|\\| b` |"), "md was:\n{md}");
    }

    #[test]
    fn test_inline_code_trailing_space_bug_regression() {
        // Ensures padded single-space code span keeps exact spacing.
        let md = html_to_markdown("<p><code> a </code></p>").unwrap();
        assert_eq!(md, "`  a  `");
    }

    #[test]
    fn test_heading_with_br_stays_single_line() {
        let md = html_to_markdown("<h1>Line One<br>Line Two</h1>").unwrap();
        assert_eq!(md, "# Line One Line Two");
    }

    #[test]
    fn test_pre_inside_blockquote() {
        let md = html_to_markdown(
            "<blockquote><pre><code class=\"language-py\">x = 1\ny = 2</code></pre></blockquote>",
        )
        .unwrap();
        assert_eq!(md, "> ```py\n> x = 1\n> y = 2\n> ```");
    }

    #[test]
    fn test_nested_table_does_not_panic() {
        let html = "<table><tr><th>Outer</th></tr><tr><td>A<table><tr><td>Inner</td></tr></table>B</td></tr></table>";
        let md = html_to_markdown(html).unwrap();
        assert!(md.contains("| Outer |"));
        assert!(md.contains("Inner"));
    }

    #[test]
    fn test_excess_nodes_capped_cleanly() {
        let html = "<b>x</b>".repeat(MAX_NODES + 50);
        let md = html_to_markdown(&html).unwrap();
        assert!(!md.is_empty());
    }
}
