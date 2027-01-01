//! Embedded HTML user manual with a tree-shaped table of contents.
//!
//! The manual is authored as two standalone HTML files (`docs/manual_zh.html`
//! and `docs/manual_en.html`) and compiled into the executable with
//! `include_str!`. The reader is a small, self-contained renderer for the
//! controlled HTML subset used by those files: headings, paragraphs, lists,
//! tables, code blocks, inline code / kbd / strong / em, links, blockquotes,
//! rules and embedded screenshots. No WebView is needed, so the manual opens
//! offline, follows the active egui theme, and stays in the same window.

use std::sync::OnceLock;

use crate::lang::{Lang, Lang as L};

const MANUAL_ZH: &str = include_str!("../docs/manual_zh.html");
const MANUAL_EN: &str = include_str!("../docs/manual_en.html");

/// Screenshots referenced by `<img src="...">` in the HTML manuals, compiled
/// into the executable so the manual stays self-contained and offline.
const IMAGES: &[(&str, &[u8])] = &[
    ("main.jpg", include_bytes!("../docs/manual_imgs/main.jpg")),
    ("fast-search.jpg", include_bytes!("../docs/manual_imgs/fast-search.jpg")),
    ("preview.jpg", include_bytes!("../docs/manual_imgs/preview.jpg")),
    ("theme.jpg", include_bytes!("../docs/manual_imgs/theme.jpg")),
    ("manual.jpg", include_bytes!("../docs/manual_imgs/manual.jpg")),
    ("donate.jpg", include_bytes!("../docs/manual_imgs/donate.jpg")),
    ("shell.jpg", include_bytes!("../docs/manual_imgs/shell.jpg")),
];

fn embedded_image(src: &str) -> Option<&'static [u8]> {
    let name = src.rsplit('/').next().unwrap_or(src);
    IMAGES
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, bytes)| *bytes)
}

#[derive(Clone, Debug)]
pub struct Section {
    pub id: String,
    pub title: String,
    /// 2 for a top-level chapter, 3 for a subsection.
    pub level: u8,
    /// Index of the parent chapter in `ManualBook::sections`, if any.
    pub parent: Option<usize>,
    /// Complete HTML fragment of this section, including its heading.
    pub html: String,
}

#[derive(Clone, Debug)]
pub struct ManualBook {
    #[allow(dead_code)]
    pub lang: Lang,
    pub sections: Vec<Section>,
}

impl ManualBook {
    pub fn new(lang: Lang) -> Self {
        let html = match lang {
            L::Zh => MANUAL_ZH,
            L::En => MANUAL_EN,
        };
        Self::parse(html, lang)
    }

    /// Split the HTML document into sections at `<h2 id="...">` and
    /// `<h3 id="...">` boundaries, preserving chapter/subsection hierarchy.
    pub fn parse(html: &str, lang: Lang) -> Self {
        static HEADING: OnceLock<regex::Regex> = OnceLock::new();
        let re = HEADING.get_or_init(|| {
            regex::Regex::new(r#"(?is)<h([23])\s+id="([^"]+)"[^>]*>(.*?)</h[23]>"#).unwrap()
        });
        let matches: Vec<_> = re.captures_iter(html).collect();
        let mut sections = Vec::with_capacity(matches.len());
        let mut last_top: Option<usize> = None;
        for (i, cap) in matches.iter().enumerate() {
            let level = cap[1].parse::<u8>().unwrap_or(2);
            let id = cap[2].to_string();
            let title = decode_entities(&strip_tags(&cap[3])).trim().to_string();
            let from = cap.get(0).unwrap().start();
            let to = matches
                .get(i + 1)
                .map(|c| c.get(0).unwrap().start())
                .unwrap_or(html.len());
            let parent = if level == 3 { last_top } else { None };
            if level == 2 {
                last_top = Some(i);
            }
            sections.push(Section {
                id,
                title,
                level,
                parent,
                html: html[from..to].to_string(),
            });
        }
        Self { lang, sections }
    }

    /// The id shown when the manual is first opened.
    pub fn first_id(&self) -> String {
        self.sections
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_default()
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.sections.iter().position(|s| s.id == id)
    }

    /// HTML blocks for a chapter: a top-level chapter shows its own content
    /// followed by all of its subsections, so clicking a chapter in the tree
    /// never lands on an empty heading.
    pub fn blocks_for(&self, id: &str) -> Vec<Block> {
        let Some(idx) = self.index_of(id) else {
            return Vec::new();
        };
        let mut html = self.sections[idx].html.clone();
        if self.sections[idx].level == 2 {
            for sub in &self.sections[idx + 1..] {
                if sub.level < 3 {
                    break;
                }
                html.push_str(&sub.html);
            }
        }
        parse_blocks(&html)
    }
}

// ---------------------------------------------------------------------------
// HTML tokenization
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Open(String, String),
    Close(String),
    Void(String, String),
    Text(String),
}

/// Turn a small HTML fragment into a flat token stream. Content inside
/// `<style>`, `<script>` and comments is dropped.
fn tokenize(html: &str) -> Vec<Token> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    let mut skip_tag: Option<String> = None;
    while i < bytes.len() {
        if bytes[i] != b'<' || i + 1 >= bytes.len() {
            i += 1;
            continue;
        }
        if bytes[i + 1] == b'!' && html[i..].starts_with("<!--") {
            let end = html[i..].find("-->").map(|p| i + p + 3).unwrap_or(bytes.len());
            if i > text_start {
                out.push(Token::Text(html[text_start..i].to_string()));
            }
            i = end;
            text_start = i;
            continue;
        }
        let gt = html[i..].find('>').map(|p| i + p).unwrap_or(bytes.len());
        let raw = html[i + 1..gt].trim();
        let lower = raw.to_ascii_lowercase();
        if let Some(tag) = &skip_tag {
            if lower == format!("/{tag}") {
                skip_tag = None;
                if gt + 1 > text_start {
                    text_start = gt + 1;
                }
                i = gt + 1;
                continue;
            }
            i = gt + 1;
            continue;
        }
        if lower == "style" || lower == "script" {
            if i > text_start {
                out.push(Token::Text(html[text_start..i].to_string()));
            }
            skip_tag = Some(lower);
            i = gt + 1;
            text_start = i;
            continue;
        }
        if i > text_start {
            out.push(Token::Text(html[text_start..i].to_string()));
        }
        if let Some(rest) = lower.strip_prefix('/') {
            let tag = rest.split_whitespace().next().unwrap_or("").to_string();
            out.push(Token::Close(tag));
        } else {
            let (tag, attrs) = match lower.find(|c: char| c.is_whitespace()) {
                Some(p) => (lower[..p].to_string(), raw[p..].to_string()),
                None => (lower.clone(), String::new()),
            };
            if matches!(tag.as_str(), "br" | "hr" | "img" | "meta" | "input") {
                out.push(Token::Void(tag, attrs));
            } else {
                out.push(Token::Open(tag, attrs));
            }
        }
        i = gt + 1;
        text_start = i;
    }
    if text_start < bytes.len() {
        out.push(Token::Text(html[text_start..].to_string()));
    }
    out
}

// ---------------------------------------------------------------------------
// Block-level parsed representation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub strong: bool,
    pub em: bool,
    pub code: bool,
    pub kbd: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph(Vec<Span>),
    List { ordered: bool, items: Vec<Vec<Span>> },
    Code(String),
    Table { header: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
    Quote(Vec<Vec<Span>>),
    Image {
        src: String,
        alt: String,
        caption: String,
    },
    Rule,
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Parse the token stream into blocks. Text inside `<pre>` keeps whitespace.
pub fn parse_blocks(html: &str) -> Vec<Block> {
    let tokens = tokenize(html);
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            Token::Open(tag, _attrs) => match tag.as_str() {
                "h1" | "h2" | "h3" | "h4" => {
                    let level = tag.as_bytes()[1] - b'0';
                    let (text, next) = collect_plain(&tokens, i + 1, tag);
                    blocks.push(Block::Heading {
                        level,
                        text: decode_entities(&text).trim().to_string(),
                    });
                    i = next;
                }
                "p" => {
                    let (spans, next) = collect_spans(&tokens, i + 1, tag);
                    if !spans.is_empty() {
                        blocks.push(Block::Paragraph(spans));
                    }
                    i = next;
                }
                "ul" | "ol" => {
                    let ordered = tag == "ol";
                    let mut items = Vec::new();
                    let mut j = i + 1;
                    let mut depth = 1usize;
                    while j < tokens.len() && depth > 0 {
                        match &tokens[j] {
                            Token::Open(t, _) if t == tag => depth += 1,
                            Token::Close(t) if t == tag => depth -= 1,
                            Token::Open(t, _) if t == "li" && depth == 1 => {
                                let (spans, next) = collect_spans(&tokens, j + 1, "li");
                                items.push(spans);
                                j = next;
                                continue;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    blocks.push(Block::List { ordered, items });
                    i = j;
                }
                "pre" => {
                    let mut text = String::new();
                    let mut j = i + 1;
                    let mut depth = 1usize;
                    while j < tokens.len() && depth > 0 {
                        match &tokens[j] {
                            Token::Open(t, _) if t == "pre" => depth += 1,
                            Token::Close(t) if t == "pre" => depth -= 1,
                            Token::Text(s) if depth == 1 => text.push_str(s),
                            Token::Void(t, _) if t == "br" && depth == 1 => text.push('\n'),
                            _ => {}
                        }
                        j += 1;
                    }
                    blocks.push(Block::Code(text.trim().to_string()));
                    i = j;
                }
                "table" => {
                    let (header, rows, next) = parse_table(&tokens, i + 1);
                    blocks.push(Block::Table { header, rows });
                    i = next;
                }
                "blockquote" => {
                    let mut paras = Vec::new();
                    let mut j = i + 1;
                    let mut depth = 1usize;
                    while j < tokens.len() && depth > 0 {
                        match &tokens[j] {
                            Token::Open(t, _) if t == "blockquote" => depth += 1,
                            Token::Close(t) if t == "blockquote" => depth -= 1,
                            Token::Open(t, _) if t == "p" && depth == 1 => {
                                let (spans, next) = collect_spans(&tokens, j + 1, "p");
                                paras.push(spans);
                                j = next;
                                continue;
                            }
                            Token::Text(s) if depth == 1 && !s.trim().is_empty() => {
                                paras.push(vec![Span {
                                    text: decode_entities(s).trim().to_string(),
                                    ..Span::default()
                                }]);
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    blocks.push(Block::Quote(paras));
                    i = j;
                }
                "figure" => {
                    let mut src = String::new();
                    let mut alt = String::new();
                    let mut caption = String::new();
                    let mut j = i + 1;
                    let mut depth = 1usize;
                    while j < tokens.len() && depth > 0 {
                        match &tokens[j] {
                            Token::Open(t, _) if t == "figure" => depth += 1,
                            Token::Close(t) if t == "figure" => depth -= 1,
                            Token::Void(t, attrs) if t == "img" && depth == 1 => {
                                src = extract_attr(attrs, "src").unwrap_or("").to_string();
                                alt = extract_attr(attrs, "alt").unwrap_or("").to_string();
                            }
                            Token::Open(t, _) if t == "figcaption" && depth == 1 => {
                                let (text, next) = collect_plain(&tokens, j + 1, "figcaption");
                                caption = decode_entities(&text).trim().to_string();
                                j = next;
                                continue;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    if !src.is_empty() {
                        blocks.push(Block::Image {
                            src,
                            alt,
                            caption,
                        });
                    }
                    i = j;
                }
                _ => i += 1,
            },
            Token::Void(tag, attrs) if tag == "img" => {
                if let Some(src) = extract_attr(attrs, "src") {
                    let alt = extract_attr(attrs, "alt").unwrap_or("").to_string();
                    blocks.push(Block::Image {
                        src: src.to_string(),
                        alt,
                        caption: String::new(),
                    });
                }
                i += 1;
            }
            Token::Void(tag, _) if tag == "hr" => {
                blocks.push(Block::Rule);
                i += 1;
            }
            Token::Text(s) if !s.trim().is_empty() => {
                blocks.push(Block::Paragraph(vec![Span {
                    text: collapse_ws(&decode_entities(s)).trim().to_string(),
                    ..Span::default()
                }]));
                i += 1;
            }
            _ => i += 1,
        }
    }
    blocks
}

/// Collapse whitespace outside `<pre>` and strip inline tags, stopping at the
/// matching close tag.
fn collect_plain(tokens: &[Token], start: usize, close: &str) -> (String, usize) {
    let mut out = String::new();
    let mut depth = 1usize;
    let mut j = start;
    while j < tokens.len() && depth > 0 {
        match &tokens[j] {
            Token::Open(t, _) if t == close => depth += 1,
            Token::Close(t) if t == close => depth -= 1,
            Token::Text(s) if depth == 1 => out.push_str(s),
            Token::Void(t, _) if t == "br" && depth == 1 => out.push(' '),
            _ => {}
        }
        j += 1;
    }
    (collapse_ws(&out), j)
}

/// Collect styled inline spans until the matching close tag.
fn collect_spans(tokens: &[Token], start: usize, close: &str) -> (Vec<Span>, usize) {
    let mut spans: Vec<Span> = Vec::new();
    let mut cur = Span::default();
    let mut bold = 0usize;
    let mut italic = 0usize;
    let mut code = 0usize;
    let mut kbd = 0usize;
    let mut link: Option<String> = None;
    let mut depth = 1usize;
    let mut j = start;
    let flush = |spans: &mut Vec<Span>, cur: &mut Span| {
        if !cur.text.is_empty() {
            spans.push(std::mem::take(cur));
        }
    };
    while j < tokens.len() && depth > 0 {
        match &tokens[j] {
            Token::Open(t, attrs) => {
                if t == close {
                    depth += 1;
                }
                match t.as_str() {
                    "strong" | "b" => bold += 1,
                    "em" | "i" => italic += 1,
                    "code" => code += 1,
                    "kbd" => kbd += 1,
                    "a" => {
                        flush(&mut spans, &mut cur);
                        link = extract_attr(attrs, "href").map(|s| s.to_string());
                    }
                    _ => {}
                }
            }
            Token::Close(t) => {
                if t == close {
                    depth -= 1;
                }
                match t.as_str() {
                    "strong" | "b" => bold = bold.saturating_sub(1),
                    "em" | "i" => italic = italic.saturating_sub(1),
                    "code" => code = code.saturating_sub(1),
                    "kbd" => kbd = kbd.saturating_sub(1),
                    "a" => {
                        flush(&mut spans, &mut cur);
                        link = None;
                    }
                    _ => {}
                }
            }
            Token::Void(t, _) if t == "br" && depth == 1 => {
                cur.text.push(' ');
            }
            Token::Text(s) if depth == 1 => {
                let text = collapse_ws(&decode_entities(s));
                if !text.is_empty() {
                    cur.strong = bold > 0;
                    cur.em = italic > 0;
                    cur.code = code > 0;
                    cur.kbd = kbd > 0;
                    cur.link = link.clone();
                    cur.text.push_str(&text);
                    flush(&mut spans, &mut cur);
                }
            }
            _ => {}
        }
        j += 1;
    }
    flush(&mut spans, &mut cur);
    (spans, j)
}

fn parse_table(tokens: &[Token], start: usize) -> (Vec<Vec<Span>>, Vec<Vec<Vec<Span>>>, usize) {
    let mut header: Vec<Vec<Span>> = Vec::new();
    let mut rows = Vec::new();
    let mut in_head = false;
    let mut depth = 1usize;
    let mut j = start;
    while j < tokens.len() && depth > 0 {
        match &tokens[j] {
            Token::Open(t, _) if t == "table" => depth += 1,
            Token::Close(t) if t == "table" => depth -= 1,
            Token::Open(t, _) if t == "thead" && depth == 1 => in_head = true,
            Token::Close(t) if t == "thead" && depth == 1 => in_head = false,
            Token::Open(t, _) if t == "tr" && depth == 1 => {
                let mut cells = Vec::new();
                let mut k = j + 1;
                let mut row_depth = 1usize;
                while k < tokens.len() && row_depth > 0 {
                    match &tokens[k] {
                        Token::Open(ct, _) if ct == "tr" => row_depth += 1,
                        Token::Close(ct) if ct == "tr" => row_depth -= 1,
                        Token::Open(ct, _) if (ct == "th" || ct == "td") && row_depth == 1 => {
                            let (spans, next) = collect_spans(tokens, k + 1, ct);
                            cells.push(spans);
                            k = next;
                            continue;
                        }
                        _ => {}
                    }
                    k += 1;
                }
                if in_head || header.is_empty() {
                    header = cells;
                } else {
                    rows.push(cells);
                }
                j = k;
                continue;
            }
            _ => {}
        }
        j += 1;
    }
    (header, rows, j)
}

fn extract_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = lower.find(&needle)?;
    let rest = attrs[pos + needle.len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return Some(rest.split_whitespace().next().unwrap_or(""));
    }
    let end = rest[1..].find(quote)?;
    Some(&rest[1..1 + end])
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        if let Some(semi) = s[i..].find(';') {
            let entity = &s[i + 1..i + semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "middot" => Some('·'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(c) = decoded {
                out.push(c);
                i += semi + 1;
                continue;
            }
        }
        out.push('&');
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// egui rendering
// ---------------------------------------------------------------------------

/// Render parsed blocks into `ui`. Returns the target id of the first clicked
/// internal anchor link, if any.
/// Load (and cache) an embedded manual screenshot as an egui texture.
fn manual_texture(ctx: &egui::Context, src: &str) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("manual-image", src));
    if let Some(hit) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return hit;
    }
    let tex = embedded_image(src).and_then(|bytes| {
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let color =
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
        Some(ctx.load_texture(
            format!("manual-image:{src}"),
            color,
            egui::TextureOptions::LINEAR,
        ))
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

pub fn render_blocks(ui: &mut egui::Ui, blocks: &[Block]) -> Option<String> {
    let mut clicked = None;
    let code_bg = crate::ui::ROW_ALT();
    let kbd_bg = crate::ui::HEADER_BG();
    let border = crate::ui::BORDER();
    let text = crate::ui::TEXT();
    let dim = crate::ui::TEXT_DIM();
    let accent = crate::ui::ACCENT();
    let mut table_no = 0usize;
    for block in blocks {
        match block {
            Block::Heading { level, text: title } => {
                let size = match level {
                    1 => 22.0,
                    2 => 19.0,
                    3 => 15.5,
                    _ => 14.0,
                };
                ui.add_space(if *level <= 2 { 12.0 } else { 9.0 });
                ui.label(
                    egui::RichText::new(title.as_str())
                        .font(egui::FontId::proportional(size))
                        .strong()
                        .color(if *level <= 2 { text } else { accent }),
                );
                if *level <= 2 {
                    ui.add_space(4.0);
                }
            }
            Block::Paragraph(spans) => {
                render_spans(
                    ui,
                    spans,
                    &mut clicked,
                    code_bg,
                    kbd_bg,
                    border,
                    text,
                    dim,
                    accent,
                );
                ui.add_space(7.0);
            }
            Block::List { ordered, items } => {
                for (n, item) in items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let prefix = if *ordered {
                            format!("{}. ", n + 1)
                        } else {
                            "• ".to_string()
                        };
                        ui.label(egui::RichText::new(prefix).color(accent).strong());
                        render_spans(
                            ui,
                            item,
                            &mut clicked,
                            code_bg,
                            kbd_bg,
                            border,
                            text,
                            dim,
                            accent,
                        );
                    });
                    ui.add_space(2.0);
                }
                ui.add_space(7.0);
            }
            Block::Code(code) => {
                let frame = egui::Frame::default()
                    .fill(code_bg)
                    .stroke(egui::Stroke::new(1.0_f32, border))
                    .corner_radius(crate::ui::cr(6))
                    .inner_margin(egui::Margin::symmetric(10, 8));
                frame.show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(code.as_str())
                            .font(egui::FontId::monospace(12.0))
                            .color(text),
                    );
                });
                ui.add_space(9.0);
            }
            Block::Table { header, rows } => {
                let ncols = header
                    .len()
                    .max(rows.iter().map(|r| r.len()).max().unwrap_or(0))
                    .max(1);
                table_no += 1;
                render_table(
                    ui,
                    header,
                    rows,
                    ncols,
                    &mut clicked,
                    code_bg,
                    kbd_bg,
                    border,
                    text,
                    dim,
                    accent,
                );
                ui.add_space(9.0);
            }
            Block::Quote(paras) => {
                egui::Frame::default()
                    .fill(code_bg)
                    .stroke(egui::Stroke::new(1.0_f32, border))
                    .corner_radius(crate::ui::cr(6))
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 10,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        for para in paras {
                            render_spans(
                                ui,
                                para,
                                &mut clicked,
                                code_bg,
                                kbd_bg,
                                border,
                                dim,
                                dim,
                                accent,
                            );
                        }
                    });
                ui.add_space(9.0);
            }
            Block::Image { src, alt, caption } => {
                let frame = egui::Frame::default()
                    .fill(code_bg)
                    .stroke(egui::Stroke::new(1.0_f32, border))
                    .corner_radius(crate::ui::cr(8))
                    .inner_margin(egui::Margin::symmetric(8, 8));
                frame.show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        if let Some(tex) = manual_texture(ui.ctx(), src) {
                            let [w, h] = tex.size();
                            let max_w = ui.available_width().min(700.0);
                            let scale = (max_w / w.max(1) as f32).min(1.0);
                            let size = egui::vec2(w as f32 * scale, h as f32 * scale);
                            ui.add(egui::Image::from_texture(&tex).fit_to_exact_size(size));
                        } else if !alt.is_empty() {
                            ui.label(egui::RichText::new(alt.as_str()).color(dim));
                        }
                        if !caption.is_empty() {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(caption.as_str()).small().color(dim));
                        }
                    });
                });
                ui.add_space(10.0);
            }
            Block::Rule => {
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
            }
        }
    }
    clicked
}

#[allow(clippy::too_many_arguments)]
fn render_spans(
    ui: &mut egui::Ui,
    spans: &[Span],
    clicked: &mut Option<String>,
    code_bg: egui::Color32,
    kbd_bg: egui::Color32,
    border: egui::Color32,
    text: egui::Color32,
    _dim: egui::Color32,
    accent: egui::Color32,
) {
    ui.horizontal_wrapped(|ui| {
        for span in spans {
            let mut rt = egui::RichText::new(span.text.as_str()).color(text);
            if span.strong {
                rt = rt.strong();
            }
            if span.em {
                rt = rt.italics();
            }
            if span.code {
                rt = rt
                    .font(egui::FontId::monospace(12.0))
                    .background_color(code_bg)
                    .color(accent);
            } else if span.kbd {
                rt = rt
                    .font(egui::FontId::proportional(11.5))
                    .strong()
                    .background_color(kbd_bg)
                    .color(text);
            }
            if let Some(href) = &span.link {
                if let Some(id) = href.strip_prefix('#') {
                    if ui.link(rt).clicked() && clicked.is_none() {
                        *clicked = Some(id.to_string());
                    }
                    continue;
                }
            }
            ui.label(rt);
        }
    });
    let _ = border;
}

/// Measure a table cell's natural single-line width and its widest unbreakable
/// token. Token breaks follow spaces and common Chinese / path separators so
/// a long cell can wrap without squeezing other columns to a single character.
fn cell_widths(ui: &egui::Ui, cell: &[Span]) -> (f32, f32) {
    let mut pref = 0.0_f32;
    let mut longest = 0.0_f32;
    let mut token = 0.0_f32;
    for span in cell {
        let font = if span.code {
            egui::FontId::monospace(12.0)
        } else {
            egui::FontId::proportional(13.0)
        };
        pref += ui.fonts(|f| {
            span.text
                .chars()
                .map(|c| f.glyph_width(&font, c))
                .sum::<f32>()
        });
        for ch in span.text.chars() {
            if ch.is_whitespace()
                || matches!(
                    ch,
                    '/' | '（' | '）' | '(' | ')' | '、' | '，' | ',' | '。' | '.'
                )
            {
                longest = longest.max(token);
                token = 0.0;
            } else {
                token += ui.fonts(|f| f.glyph_width(&font, ch));
            }
        }
    }
    longest = longest.max(token);
    (pref, longest)
}

/// Scale preferred column widths to fill `budget` while keeping every column
/// at least as wide as its readability minimum.
fn fit_column_widths(pref: &[f32], min: &[f32], budget: f32) -> Vec<f32> {
    let n = pref.len();
    if n == 0 {
        return Vec::new();
    }
    let total: f32 = pref.iter().sum();
    let min_total: f32 = min.iter().sum();
    let budget = budget.max(min_total);
    if total <= 0.0 {
        return vec![budget / n as f32; n];
    }
    let mut widths: Vec<f32> = pref.iter().map(|w| w * budget / total).collect();
    for c in 0..n {
        if widths[c] < min[c] {
            widths[c] = min[c];
        }
    }
    let mut sum: f32 = widths.iter().sum();
    if sum > budget + 0.01 {
        let mut over = sum - budget;
        loop {
            let widest = widths
                .iter()
                .enumerate()
                .filter(|(c, _)| widths[*c] > min[*c] + 0.01)
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(c, _)| c);
            let Some(c) = widest else { break };
            let cut = over.min(widths[c] - min[c]);
            widths[c] -= cut;
            over -= cut;
            if over <= 0.01 {
                break;
            }
        }
    } else {
        let extra = budget - sum;
        for c in 0..n {
            widths[c] += extra * pref[c] / total;
        }
    }
    sum = widths.iter().sum();
    if (sum - budget).abs() > 0.5 {
        widths[n - 1] += budget - sum;
    }
    widths
}

/// Render an HTML table with content-aware column widths that fit the manual
/// pane. Each cell wraps inside its own column, so long Linux / macOS notes
/// never overlap or force the table into a narrow left-hand strip.
#[allow(clippy::too_many_arguments)]
fn render_table(
    ui: &mut egui::Ui,
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    ncols: usize,
    clicked: &mut Option<String>,
    code_bg: egui::Color32,
    kbd_bg: egui::Color32,
    border: egui::Color32,
    text: egui::Color32,
    dim: egui::Color32,
    accent: egui::Color32,
) {
    let gap = 8.0_f32;
    let pad = 16.0_f32;
    let mut pref = vec![28.0 + pad; ncols];
    let mut min = vec![70.0 + pad; ncols];
    for row in std::iter::once(header).chain(rows.iter().map(|r| r.as_slice())) {
        for (c, cell) in row.iter().enumerate().take(ncols) {
            let (p, m) = cell_widths(ui, cell);
            pref[c] = pref[c].max(p + pad);
            min[c] = min[c].max(m.min(140.0) + pad);
        }
    }
    let avail = ui.available_width();
    let gaps = gap * ncols.saturating_sub(1) as f32;
    let budget = (avail - gaps).max(min.iter().sum::<f32>());
    let widths = fit_column_widths(&pref, &min, budget);
    let needed: f32 = widths.iter().sum::<f32>() + gaps;
    let mut paint = |ui: &mut egui::Ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in 0..ncols {
                let bold: Vec<Span> = header
                    .get(c)
                    .map(|cell| {
                        cell.iter()
                            .map(|s| {
                                let mut s = s.clone();
                                s.strong = true;
                                s
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                egui::Frame::default()
                    .fill(kbd_bg)
                    .stroke(egui::Stroke::new(1.0, border))
                    .corner_radius(crate::ui::cr(3))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width((widths[c] - pad).max(24.0));
                        render_spans(
                            ui, &bold, clicked, code_bg, kbd_bg, border, text, dim, accent,
                        );
                    });
            }
        });
        ui.add_space(2.0);
        for (i, row) in rows.iter().enumerate() {
            let fill = if i % 2 == 0 {
                code_bg
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for c in 0..ncols {
                    let cell = row.get(c).map(|v| v.as_slice()).unwrap_or(&[]);
                    egui::Frame::default()
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0, border))
                        .corner_radius(crate::ui::cr(3))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width((widths[c] - pad).max(24.0));
                            render_spans(
                                ui, cell, clicked, code_bg, kbd_bg, border, text, dim, accent,
                            );
                        });
                }
            });
            ui.add_space(2.0);
        }
    };
    if needed > avail + 1.0 {
        egui::ScrollArea::horizontal()
            .show(ui, &mut paint);
    } else {
        paint(ui);
    }
}

// ---------------------------------------------------------------------------
// Manual window
// ---------------------------------------------------------------------------

/// State of the tree-shaped manual dialog.
#[derive(Clone, Debug, Default)]
pub struct ManualState {
    pub selected: String,
    pub filter: String,
    /// Chapter ids whose subsections are collapsed in the tree.
    pub collapsed: std::collections::HashSet<String>,
}

impl ManualState {
    pub fn new(lang: Lang) -> Self {
        Self {
            selected: ManualBook::new(lang).first_id(),
            filter: String::new(),
            collapsed: std::collections::HashSet::new(),
        }
    }
}

/// Show the manual window. Returns `true` when the user closed it.
pub fn show_window(
    ctx: &egui::Context,
    lang: Lang,
    state: &mut ManualState,
) -> bool {
    let book = ManualBook::new(lang);
    let mut win_open = true;
    let mut close = false;
    let mut jump: Option<String> = None;
    let (default, minimum, available) =
        crate::tools::dialog_size(ctx, [980.0, 680.0], [640.0, 420.0]);
    crate::tools::constrain_window(
        egui::Window::new(crate::lang::bi("使用手册 · Directory File", "User Manual · Directory File"))
            .open(&mut win_open)
            .collapsible(false)
            .resizable(true),
        ctx,
        default,
        minimum,
        available,
    )
    .show(ctx, |ui| {
        let full = ui.max_rect();
        let body_rect = egui::Rect::from_min_max(
            full.min,
            egui::pos2(full.right(), full.bottom() - 38.0),
        );
        let footer_rect = egui::Rect::from_min_max(
            egui::pos2(full.left(), full.bottom() - 36.0),
            full.right_bottom(),
        );
        let toc_w = 236.0_f32.min(full.width() * 0.36);
        let toc_rect = egui::Rect::from_min_max(
            body_rect.min,
            egui::pos2(full.left() + toc_w, body_rect.bottom()),
        );
        let content_rect = egui::Rect::from_min_max(
            egui::pos2(toc_rect.right() + 1.0, body_rect.top()),
            body_rect.right_bottom(),
        );
        let filter = state.filter.to_lowercase();
        let mut selected = state.selected.clone();
        // Left: tree-shaped table of contents.
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(toc_rect), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("manual_toc")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // egui's default `selectable_labels` makes every label
                        // register a click-and-drag widget on top of the row
                        // hit area, so clicking the text itself never reaches
                        // the row's click response. Disable it for the tree.
                        ui.style_mut().interaction.selectable_labels = false;
                        ui.set_min_width(toc_w - 12.0);
                    let id = ui.next_auto_id();
                    let width = (toc_w - 18.0).max(120.0);
                    crate::text_menu::singleline(ui, id, &mut state.filter, |e| {
                        e.hint_text(crate::lang::bi("筛选目录…", "Filter contents..."))
                            .desired_width(width)
                    });
                    ui.add_space(6.0);
                    let row_w = (toc_w - 18.0).max(120.0);
                    let mut i = 0;
                    let mut first_chapter = true;
                    while i < book.sections.len() {
                        let sec = &book.sections[i];
                        if sec.level != 2 {
                            i += 1;
                            continue;
                        }
                        // Gather this chapter's subsections.
                        let mut sub_end = i + 1;
                        while sub_end < book.sections.len()
                            && book.sections[sub_end].level >= 3
                        {
                            sub_end += 1;
                        }
                        let chapter_visible = sec.title.to_lowercase().contains(&filter)
                            || book.sections[i + 1..sub_end]
                                .iter()
                                .any(|s| s.title.to_lowercase().contains(&filter));
                        if !chapter_visible {
                            i = sub_end;
                            continue;
                        }
                        if !first_chapter {
                            ui.add_space(7.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }
                        first_chapter = false;
                        let chapter_selected = selected == sec.id;
                        let chapter_active = book.sections[i + 1..sub_end]
                            .iter()
                            .any(|s| s.id == selected);
                        let is_collapsed = state.collapsed.contains(&sec.id);
                        // Chapter header: tinted bar, bold label, collapse arrow.
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(row_w, 26.0), egui::Sense::click());
                        let arrow_rect =
                            egui::Rect::from_min_size(rect.min, egui::vec2(20.0, rect.height()));
                        let arrow_resp = ui.interact(
                            arrow_rect,
                            egui::Id::new(("toc_arrow", sec.id.as_str())),
                            egui::Sense::click(),
                        );
                        if arrow_resp.clicked() {
                            if !state.collapsed.remove(&sec.id) {
                                state.collapsed.insert(sec.id.clone());
                            }
                        } else if resp.clicked() {
                            selected = sec.id.clone();
                        }
                        let header_bg = if chapter_selected || chapter_active {
                            crate::ui::HEADER_BG()
                                .lerp_to_gamma(crate::ui::ACCENT(), 0.18)
                        } else if resp.hovered() {
                            crate::ui::HOVER()
                        } else {
                            crate::ui::HEADER_BG()
                        };
                        ui.painter().rect_filled(rect, crate::ui::cr(5), header_bg);
                        if chapter_selected || chapter_active {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    rect.min,
                                    egui::vec2(3.0, rect.height()),
                                ),
                                egui::CornerRadius::same(0),
                                crate::ui::ACCENT(),
                            );
                        }
                        // Draw the disclosure triangle geometrically: the
                        // bundled font has no glyph for ▸ / ▾.
                        let tri = egui::pos2(rect.left() + 10.0, rect.center().y);
                        let pts = if is_collapsed {
                            vec![
                                egui::pos2(tri.x - 2.0, tri.y - 3.5),
                                egui::pos2(tri.x - 2.0, tri.y + 3.5),
                                egui::pos2(tri.x + 3.0, tri.y),
                            ]
                        } else {
                            vec![
                                egui::pos2(tri.x - 3.5, tri.y - 2.0),
                                egui::pos2(tri.x + 3.5, tri.y - 2.0),
                                egui::pos2(tri.x, tri.y + 3.0),
                            ]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(
                            pts,
                            crate::ui::TEXT_DIM(),
                            egui::Stroke::NONE,
                        ));
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.add_space(20.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(sec.title.as_str())
                                            .strong()
                                            .size(13.0)
                                            .color(if chapter_selected {
                                                crate::ui::ACCENT()
                                            } else {
                                                crate::ui::TEXT()
                                            }),
                                    )
                                    .selectable(false),
                                );
                            });
                        });
                        if !is_collapsed || !filter.is_empty() {
                            ui.add_space(2.0);
                            for sub in &book.sections[i + 1..sub_end] {
                                if !filter.is_empty()
                                    && !sub.title.to_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                let is_sel = selected == sub.id;
                                let (srect, sresp) = ui.allocate_exact_size(
                                    egui::vec2(row_w, 22.0),
                                    egui::Sense::click(),
                                );
                                if sresp.clicked() {
                                    selected = sub.id.clone();
                                }
                                if is_sel || sresp.hovered() {
                                    ui.painter().rect_filled(
                                        srect,
                                        crate::ui::cr(4),
                                        if is_sel {
                                            crate::ui::BG_PANE()
                                                .lerp_to_gamma(crate::ui::ACCENT(), 0.20)
                                        } else {
                                            crate::ui::HOVER()
                                        },
                                    );
                                }
                                let line_x = srect.left() + 15.0;
                                let mid_y = srect.center().y;
                                ui.painter().line_segment(
                                    [egui::pos2(line_x, srect.top()), egui::pos2(line_x, srect.bottom())],
                                    egui::Stroke::new(1.0_f32, crate::ui::BORDER()),
                                );
                                ui.painter().line_segment(
                                    [egui::pos2(line_x, mid_y), egui::pos2(line_x + 10.0, mid_y)],
                                    egui::Stroke::new(1.0_f32, crate::ui::BORDER()),
                                );
                                if is_sel {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            srect.min,
                                            egui::vec2(3.0, srect.height()),
                                        ),
                                        egui::CornerRadius::same(0),
                                        crate::ui::ACCENT(),
                                    );
                                }
                                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(srect), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        ui.add_space(31.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(sub.title.as_str())
                                                    .size(12.5)
                                                    .color(if is_sel {
                                                        crate::ui::ACCENT()
                                                    } else {
                                                        crate::ui::TEXT_DIM()
                                                    }),
                                            )
                                            .selectable(false),
                                        );
                                    });
                                });
                            }
                        }
                        i = sub_end;
                    }
                });
        });
        ui.painter().line_segment(
            [
                egui::pos2(toc_rect.right(), body_rect.top()),
                egui::pos2(toc_rect.right(), body_rect.bottom()),
            ],
            egui::Stroke::new(1.0_f32, crate::ui::BORDER()),
        );
        // Right: HTML content of the selected section.
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("manual_content")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(content_rect.width() - 40.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.vertical(|ui| {
                            ui.set_width(content_rect.width() - 48.0);
                            let blocks = book.blocks_for(&selected);
                            if let Some(target) = render_blocks(ui, &blocks) {
                                jump = Some(target);
                            }
                        });
                    });
                });
        });
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            ui.horizontal(|ui| {
            if let Some(idx) = book.index_of(&selected) {
                if idx > 0 && ui.button(crate::lang::bi("← 上一节", "← Previous")).clicked() {
                    jump = Some(book.sections[idx - 1].id.clone());
                }
                if idx + 1 < book.sections.len()
                    && ui.button(crate::lang::bi("下一节 →", "Next →")).clicked()
                {
                    jump = Some(book.sections[idx + 1].id.clone());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(crate::lang::bi("关闭", "Close")).clicked() {
                    close = true;
                }
            });
            });
        });
        if let Some(target) = jump {
            if let Some(idx) = book.index_of(&target) {
                if let Some(parent_idx) = book.sections[idx].parent {
                    state.collapsed.remove(&book.sections[parent_idx].id);
                }
                state.selected = target;
            }
        } else {
            state.selected = selected;
        }
    });
    if !win_open {
        close = true;
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<h2 id="a">Chapter &amp; One</h2>
<p>Hello <strong>world</strong>, press <kbd>Ctrl+F</kbd> and see <code>a.txt</code>.</p>
<ul><li>First <em>item</em></li><li>Second</li></ul>
<table><tr><th>Key</th><th>Action</th></tr><tr><td>F1</td><td>About</td></tr></table>
<blockquote class="note">A &lt;note&gt;</blockquote>
<h3 id="b">Sub &quot;Section&quot;</h3>
<pre>line 1
line 2</pre>
<hr>"#;

    #[test]
    fn both_embedded_manuals_have_matching_chapter_trees() {
        let zh = ManualBook::new(Lang::Zh);
        let en = ManualBook::new(Lang::En);
        assert!(zh.sections.len() >= 20, "Chinese manual has full chapters");
        assert_eq!(zh.sections.len(), en.sections.len());
        for (a, b) in zh.sections.iter().zip(en.sections.iter()) {
            assert_eq!(a.id, b.id, "chapter ids must match across languages");
            assert_eq!(a.level, b.level);
            assert!(!a.title.is_empty());
            assert!(!b.title.is_empty());
        }
        assert!(zh.sections.iter().any(|s| s.id == "fast-search"));
        assert!(zh.sections.iter().any(|s| s.level == 3 && s.parent.is_some()));
    }

    #[test]
    fn parser_extracts_all_block_kinds() {
        let book = ManualBook::parse(SAMPLE, Lang::Zh);
        assert_eq!(book.sections.len(), 2);
        assert_eq!(book.sections[0].title, "Chapter & One");
        assert_eq!(book.sections[1].title, "Sub \"Section\"");
        assert_eq!(book.sections[1].parent, Some(0));
        let blocks = book.blocks_for("a");
        assert!(matches!(blocks[0], Block::Heading { level: 2, .. }));
        assert!(matches!(blocks[1], Block::Paragraph(_)));
        assert!(matches!(blocks[2], Block::List { ordered: false, .. }));
        assert!(matches!(blocks[3], Block::Table { .. }));
        assert!(matches!(blocks[4], Block::Quote(_)));
        let sub = book.blocks_for("b");
        assert!(matches!(sub[0], Block::Heading { level: 3, .. }));
        assert!(matches!(sub[1], Block::Code(ref c) if c == "line 1\nline 2"));
        assert!(matches!(sub[2], Block::Rule));
    }

    #[test]
    fn inline_spans_keep_styles_and_entities() {
        let blocks = parse_blocks(SAMPLE);
        let Block::Paragraph(spans) = &blocks[1] else {
            panic!("expected paragraph");
        };
        assert!(spans.iter().any(|s| s.strong && s.text == "world"));
        assert!(spans.iter().any(|s| s.kbd && s.text == "Ctrl+F"));
        assert!(spans.iter().any(|s| s.code && s.text == "a.txt"));
    }

    #[test]
    fn style_and_script_tags_are_ignored() {
        let blocks = parse_blocks("<style>body{color:red}</style><p>Visible</p><script>alert(1)</script>");
        assert_eq!(blocks.len(), 1);
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(spans[0].text, "Visible");
    }

    #[test]
    fn figures_parse_and_reference_embedded_images() {
        let html = r#"<h2 id="s">S</h2><figure><img src="main.jpg" alt="App"><figcaption>Main &amp; view</figcaption></figure>"#;
        let book = ManualBook::parse(html, Lang::Zh);
        let blocks = book.blocks_for("s");
        assert!(
            matches!(&blocks[1], Block::Image { src, alt, caption }
                if src == "main.jpg" && alt == "App" && caption == "Main & view"),
            "figure was not parsed: {:?}",
            blocks
        );
        for (name, bytes) in IMAGES {
            assert_eq!(embedded_image(name), Some(*bytes));
            assert!(image::load_from_memory(bytes).is_ok(), "bad image: {name}");
        }
        // The HTML manuals are also opened standalone in a browser, so their
        // `src` must resolve relative to `docs/` as well as match an embedded
        // image by basename. A bare "main.jpg" used to break standalone viewing
        // while still passing the embedded-image check.
        for lang in [Lang::Zh, Lang::En] {
            let book = ManualBook::new(lang);
            for section in &book.sections {
                for block in parse_blocks(&section.html) {
                    if let Block::Image { src, .. } = block {
                        assert!(embedded_image(&src).is_some(), "missing image: {src}");
                        assert!(
                            std::path::Path::new("docs").join(&src).is_file(),
                            "HTML image path does not resolve from docs/: {src}"
                        );
                    }
                }
            }
        }
    }

    /// Regression: clicking on the text of a TOC entry (not just the blank
    /// area to its left) must select that section. egui's `selectable_labels`
    /// default makes a label register a click-and-drag widget on top of the
    /// row hit area, which previously swallowed the click.
    #[test]
    fn toc_click_on_text_selects_section() {
        let ctx = egui::Context::default();
        let mut state = ManualState::new(Lang::Zh);
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        ));
        for _ in 0..3 {
            ctx.run(input.clone(), |ctx| {
                show_window(ctx, Lang::Zh, &mut state);
            });
        }
        let output = ctx.run(input.clone(), |ctx| {
            show_window(ctx, Lang::Zh, &mut state);
        });
        let mut text_pos = None;
        for clipped in &output.shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                if t.galley.text() == "复制、移动与拖放" {
                    text_pos = Some(t.pos + egui::vec2(10.0, t.galley.size().y * 0.5));
                    break;
                }
            }
        }
        let pos = text_pos.expect("TOC entry text not found in painted shapes");
        let mut click = input.clone();
        click.events.push(egui::Event::PointerMoved(pos));
        click.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        click.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        ctx.run(click, |ctx| {
            show_window(ctx, Lang::Zh, &mut state);
        });
        assert_eq!(state.selected, "copy-move");
    }

    /// Regression: the "Unix 下的系统对接" table must use content-aware column
    /// widths that fill the manual pane, with complete headers and no overlap.
    #[test]
    fn unix_system_table_fits_pane_without_overlapping() {
        let ctx = egui::Context::default();
        let mut state = ManualState::new(Lang::Zh);
        state.selected = "platform-unix".to_string();
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        ));
        for _ in 0..3 {
            let _ = ctx.run(input.clone(), |ctx| {
                show_window(ctx, Lang::Zh, &mut state);
            });
        }
        let output = ctx.run(input.clone(), |ctx| {
            show_window(ctx, Lang::Zh, &mut state);
        });
        let mut cells = Vec::new();
        let mut windows_header = None;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::Shape::Rect(r) if r.stroke.width > 0.0 && r.rect.min.x >= 400.0 => {
                    cells.push(r.rect);
                }
                egui::Shape::Text(t) if t.galley.text() == "Windows" => {
                    windows_header = Some(t.galley.size().x);
                }
                _ => {}
            }
        }
        assert_eq!(cells.len(), 28, "4 columns x 7 rows of table cells");
        assert!(
            windows_header.is_some_and(|w| w > 40.0),
            "Windows header must stay on one line, not split into characters"
        );
        assert!(
            cells.iter().any(|r| r.max.x >= 1110.0),
            "table must reach near the right edge of the manual pane"
        );
        for (i, a) in cells.iter().enumerate() {
            for b in &cells[i + 1..] {
                let overlap = a.min.x < b.max.x
                    && b.min.x < a.max.x
                    && a.min.y < b.max.y
                    && b.min.y < a.max.y;
                assert!(!overlap, "table cells must not overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn table_columns_fill_available_width_without_collapsing() {
        let pref = [40.0, 70.0, 420.0, 80.0];
        let min = [86.0, 86.0, 86.0, 86.0];
        let widths = fit_column_widths(&pref, &min, 700.0);
        assert!((widths.iter().sum::<f32>() - 700.0).abs() < 1.0);
        assert!(widths.iter().all(|w| *w >= 86.0));
        assert!(widths[2] > widths[1] && widths[2] > widths[3]);

        let narrow = fit_column_widths(&[10.0, 10.0, 900.0], &[80.0, 80.0, 80.0], 300.0);
        assert!((narrow.iter().sum::<f32>() - 300.0).abs() < 1.0);
        assert!(narrow.iter().all(|w| *w >= 80.0));
    }
}
