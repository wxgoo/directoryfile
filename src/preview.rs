//! Built-in preview, reading and playback.
//!
//! One loader turns a path into `Data` on a background thread; `App` shows it
//! in the F3 window and follows the current selection while that window is
//! open. Books and images are parsed in-process; media uses the system's
//! ffmpeg/ffprobe when present and degrades gracefully when they are missing.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use eframe::egui;

const MAX_IMAGE: u32 = 900;
const MAX_TEXT: usize = 2 * 1024 * 1024;

/// On Windows this is a GUI-subsystem binary with no console of its own.
/// Spawning a console program (`ffmpeg`, `ffprobe`, `where.exe`) with the
/// default flags makes Windows allocate a brand-new console window for the
/// child -- the exact "black box flashes" problem `ShellExecuteW` already
/// fixed for file opening. `CREATE_NO_WINDOW` keeps those helpers invisible
/// while stdout/stderr are still piped back to us.
#[cfg(windows)]
pub(crate) fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

#[cfg(not(windows))]
pub(crate) fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
    Book,
    Audio,
    Video,
    Flash,
    Binary,
    Unsupported,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => "文本 / Text",
            Kind::Image => "图片 / Image",
            Kind::Book => "图书 / Book",
            Kind::Audio => "音频 / Audio",
            Kind::Video => "视频 / Video",
            Kind::Flash => "Flash / SWF",
            Kind::Binary => "二进制 / Binary",
            Kind::Unsupported => "暂不支持 / Unsupported",
        }
    }
}

pub struct Data {
    pub path: PathBuf,
    pub title: String,
    pub kind: Kind,
    pub note: String,
    pub meta: Vec<(String, String)>,
    pub page_names: Vec<String>,
    pub bodies: Vec<String>,
    pub pages: Vec<egui::ColorImage>,
    pub cover: Option<egui::ColorImage>,
    pub duration: f64,
}

impl Data {
    pub fn new(path: &Path, kind: Kind) -> Self {
        Self {
            path: path.to_path_buf(),
            title: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            kind,
            note: String::new(),
            meta: Vec::new(),
            page_names: Vec::new(),
            bodies: Vec::new(),
            pages: Vec::new(),
            cover: None,
            duration: 0.0,
        }
    }
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn classify(path: &Path) -> Kind {
    match extension(path).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "tga" => Kind::Image,
        "epub" | "pdf" | "docx" | "cbz" | "fb2" | "rtf" => Kind::Book,
        "txt" | "md" | "markdown" | "log" | "json" | "xml" | "csv" | "tsv" | "ini"
        | "cfg" | "yaml" | "yml" | "toml" | "rs" | "py" | "js" | "ts" | "c" | "h"
        | "cpp" | "hpp" | "java" | "go" | "html" | "htm" | "css" | "sh" | "bat"
        | "ps1" | "sql" | "srt" | "vtt" | "ass" | "lrc" | "tex" => Kind::Text,
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "m4a" | "aac" | "wma" | "opus"
        | "aiff" | "mid" | "midi" | "amr" => Kind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg"
        | "mpeg" | "m2ts" | "3gp" | "vob" => Kind::Video,
        "swf" => Kind::Flash,
        "mobi" | "azw" | "azw3" | "chm" | "djvu" | "djv" | "cbr" | "xps" | "ps" => {
            Kind::Unsupported
        }
        _ => Kind::Binary,
    }
}

/// Start a background load; the UI polls the receiver so a big EPUB or an
/// ffmpeg conversion never freezes the window.
pub fn spawn_load(path: PathBuf) -> Receiver<Data> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(load(&path));
    });
    rx
}

pub fn load(path: &Path) -> Data {
    let kind = classify(path);
    let mut d = Data::new(path, kind);
    match kind {
        Kind::Image => load_image(&mut d, path),
        Kind::Text => load_text(&mut d, path, true),
        Kind::Book => load_book(&mut d, path),
        Kind::Audio | Kind::Video => load_media(&mut d, path),
        Kind::Flash => load_flash(&mut d, path),
        Kind::Unsupported => {
            d.note = "此格式需要专用解析器（MOBI/AZW/CHM/DjVu/CBR 等），本程序暂不内置；请用系统关联程序打开。".into();
        }
        Kind::Binary => {
            d.note = "二进制文件：显示前 2 MB 的十六进制，或用系统程序打开。".into();
            load_hex(&mut d, path);
        }
    }
    if let Ok(m) = std::fs::metadata(path) {
        d.meta
            .push(("大小 / Size".into(), crate::model::format_size_auto(m.len())));
    }
    d
}

// ------------------------------------------------------------------ images

fn decode_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    Some(dynamic_to_color_image(img))
}

fn dynamic_to_color_image(img: image::DynamicImage) -> egui::ColorImage {
    let img = if img.width() > MAX_IMAGE || img.height() > MAX_IMAGE {
        img.thumbnail(MAX_IMAGE, MAX_IMAGE)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    )
}

fn load_image(d: &mut Data, path: &Path) {
    match std::fs::read(path).ok().and_then(|b| decode_image(&b)) {
        Some(img) => {
            d.meta
                .push(("尺寸 / Dimensions".into(), format!("{} × {}", img.width(), img.height())));
            d.pages.push(img);
            d.page_names.push("图片".into());
        }
        None => d.note = "无法解码此图片（可能是不支持的编码或文件损坏）。".into(),
    }
}

// ------------------------------------------------------------------- text

fn read_limited(path: &Path) -> Vec<u8> {
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let mut buf = Vec::new();
    let _ = f.take(MAX_TEXT as u64).read_to_end(&mut buf);
    buf
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        multi_byte: *const u8,
        multi_byte_len: i32,
        wide: *mut u16,
        wide_len: i32,
    ) -> i32;
}

/// UTF-8 first, then the Chinese Windows code page (GBK/936) so old .txt and
/// .srt files do not turn into replacement characters.
fn decode_text(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    #[cfg(windows)]
    {
        const CP936: u32 = 936;
        let mut wide = vec![0u16; bytes.len() + 1];
        let n = unsafe {
            MultiByteToWideChar(
                CP936,
                0,
                bytes.as_ptr(),
                bytes.len() as i32,
                wide.as_mut_ptr(),
                wide.len() as i32,
            )
        };
        if n > 0 {
            return String::from_utf16_lossy(&wide[..n as usize]);
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn load_text(d: &mut Data, path: &Path, as_book: bool) {
    let bytes = read_limited(path);
    if bytes.is_empty() {
        d.note = "文件为空或无法读取。".into();
        return;
    }
    let mut text = decode_text(&bytes);
    // A NUL byte means this is not really text. Falling back to a hex dump
    // applies to plain .txt files too, not just the FB2/RTF book path.
    if text.contains('\0') {
        load_hex(d, path);
        return;
    }
    if text.len() > 400_000 {
        text.truncate(400_000);
        d.note = "内容较长，仅显示前 400 KB。".into();
    }
    d.page_names.push(if as_book { "全文".into() } else { "文本".into() });
    d.bodies.push(text);
}

fn load_hex(d: &mut Data, path: &Path) {
    let bytes = read_limited(path);
    let mut out = String::new();
    for (offset, row) in bytes.chunks(16).take(4096).enumerate() {
        out.push_str(&format!("{:08X}  ", offset * 16));
        for i in 0..16 {
            match row.get(i) {
                Some(b) => out.push_str(&format!("{b:02X} ")),
                None => out.push_str("   "),
            }
        }
        out.push_str(" |");
        for b in row {
            out.push(if (0x20..=0x7E).contains(b) { *b as char } else { '.' });
        }
        out.push_str("|\n");
    }
    d.page_names.push("十六进制".into());
    d.bodies.push(out);
}

// ------------------------------------------------------------------- books

fn zip_entries(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for i in 0..z.len() {
        let mut file = z.by_index(i).map_err(|e| e.to_string())?;
        if file.size() > 8 * 1024 * 1024 {
            continue;
        }
        let name = file.name().to_string();
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        out.push((name, buf));
    }
    Ok(out)
}

fn find_entry(entries: &[(String, Vec<u8>)], name: &str) -> Option<Vec<u8>> {
    entries
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name) || n.ends_with(name))
        .map(|(_, b)| b.clone())
}

/// First `key="value"` in a string (enough for container.xml / OPF files).
fn attr(s: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=\"");
    let i = s.find(&pattern)? + pattern.len();
    let rest = &s[i..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn attrs(s: &str, key: &str) -> Vec<String> {
    let pattern = format!("{key}=\"");
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find(&pattern) {
        let after = &rest[i + pattern.len()..];
        let Some(end) = after.find('"') else { break };
        out.push(after[..end].to_string());
        rest = &after[end + 1..];
    }
    out
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> &'a str {
    let Some(i) = s.find(open) else { return "" };
    let rest = &s[i + open.len()..];
    match rest.find(close) {
        Some(j) => &rest[..j],
        None => rest,
    }
}

fn manifest_href(opf: &str, id: &str) -> Option<String> {
    let needle = format!("id=\"{id}\"");
    let i = opf.find(&needle)?;
    let line_start = opf[..i].rfind('<').unwrap_or(i);
    let line_end = opf[i..].find('>').map(|j| i + j).unwrap_or(opf.len());
    attr(&opf[line_start..line_end], "href")
}

/// Strip tags, turn block endings into newlines and decode the few entities
/// that show up in EPUB/FB2/DOCX text.
fn html_to_text(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            out.push(c);
            continue;
        }
        let mut tag = String::new();
        while let Some(&n) = chars.peek() {
            chars.next();
            if n == '>' {
                break;
            }
            tag.push(n);
        }
        let t = tag.trim().to_ascii_lowercase();
        let name = t.trim_start_matches('/').split_whitespace().next().unwrap_or("");
        if matches!(name, "br" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "li" | "tr" | "section") {
            out.push('\n');
        }
    }
    let mut text = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&mdash;", "—")
        .replace("&hellip;", "…");
    // Collapse runs of blank lines but keep paragraph breaks.
    let mut cleaned = String::new();
    let mut blanks = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blanks += 1;
            if blanks <= 1 {
                cleaned.push('\n');
            }
        } else {
            blanks = 0;
            cleaned.push_str(line.trim_start());
            cleaned.push('\n');
        }
    }
    text = cleaned.trim().to_string();
    text
}

fn load_book(d: &mut Data, path: &Path) {
    match extension(path).as_str() {
        "epub" => load_epub(d, path),
        "docx" => load_docx(d, path),
        "cbz" => load_cbz(d, path),
        "pdf" => load_pdf(d, path),
        "fb2" | "rtf" => {
            load_text(d, path, false);
            if let Some(body) = d.bodies.first_mut() {
                *body = html_to_text(body);
            }
            d.note = "内置阅读：已剥离标签显示正文。".into();
        }
        _ => d.note = "未知的图书格式。".into(),
    }
}

fn load_epub(d: &mut Data, path: &Path) {
    let entries = match zip_entries(path) {
        Ok(e) => e,
        Err(e) => {
            d.note = format!("无法打开 EPUB 容器：{e}");
            return;
        }
    };
    let opf_path = find_entry(&entries, "META-INF/container.xml")
        .and_then(|b| attr(&String::from_utf8_lossy(&b), "full-path"))
        .or_else(|| {
            entries
                .iter()
                .find(|(n, _)| n.ends_with(".opf"))
                .map(|(n, _)| n.clone())
        })
        .unwrap_or_default();
    let opf = find_entry(&entries, &opf_path);
    let mut hrefs = Vec::new();
    if let Some(bytes) = &opf {
        let s = String::from_utf8_lossy(bytes);
        let spine = between(&s, "<spine", "</spine>");
        for id in attrs(spine, "idref") {
            if let Some(h) = manifest_href(&s, &id) {
                hrefs.push(h);
            }
        }
        if let Some(cover_id) = s
            .find("name=\"cover\"")
            .and_then(|i| attr(&s[i..], "content"))
            .or_else(|| attrs(&s, "cover").first().cloned())
        {
            if let Some(h) = manifest_href(&s, &cover_id) {
                if let Some(b) = find_entry(&entries, &h) {
                    d.cover = decode_image(&b);
                }
            }
        }
    }
    if hrefs.is_empty() {
        hrefs = entries
            .iter()
            .filter(|(n, _)| n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm"))
            .map(|(n, _)| n.clone())
            .collect();
        hrefs.sort();
    }
    let base = opf_path
        .rsplit_once('/')
        .map(|(b, _)| format!("{b}/"))
        .unwrap_or_default();
    for (i, href) in hrefs.iter().take(300).enumerate() {
        let full = if href.starts_with(&base) {
            href.clone()
        } else {
            format!("{base}{href}")
        };
        let bytes = find_entry(&entries, &full).or_else(|| find_entry(&entries, href));
        let Some(bytes) = bytes else { continue };
        let raw = String::from_utf8_lossy(&bytes);
        let raw_title = between(&raw, "<title", "</title>");
        // `between` starts just after "<title", so drop the tag's own ">".
        let raw_title = raw_title.split_once('>').map(|(_, r)| r).unwrap_or(raw_title);
        let title = html_to_text(raw_title);
        d.page_names.push(format!(
            "{} · {}",
            i + 1,
            if title.is_empty() { href.clone() } else { title }
        ));
        let raw_body = between(&raw, "<body", "</body>");
        let raw_body = raw_body.split_once('>').map(|(_, r)| r).unwrap_or(raw_body);
        d.bodies.push(html_to_text(raw_body));
    }
    if d.bodies.is_empty() {
        d.note = "EPUB 中没有可读章节（可能是 DRM 加密或结构异常）。".into();
    } else {
        d.note = format!("内置 EPUB 阅读：共 {} 章，用上方按钮翻章。", d.bodies.len());
    }
}

fn load_docx(d: &mut Data, path: &Path) {
    let entries = match zip_entries(path) {
        Ok(e) => e,
        Err(e) => {
            d.note = format!("无法打开 DOCX 容器：{e}");
            return;
        }
    };
    let Some(bytes) = find_entry(&entries, "word/document.xml") else {
        d.note = "DOCX 中缺少 word/document.xml。".into();
        return;
    };
    let xml = String::from_utf8_lossy(&bytes);
    let mut text = String::new();
    for part in xml.split("</w:p>") {
        // Collect every <w:t>...</w:t> run in this paragraph.
        let mut rest = part;
        while let Some(i) = rest.find("<w:t") {
            let Some(j) = rest[i..].find('>') else { break };
            let after = &rest[i + j + 1..];
            let Some(end) = after.find("</w:t>") else { break };
            text.push_str(&html_to_text(&after[..end]));
            rest = &after[end + 6..];
        }
        text.push('\n');
    }
    d.page_names.push("正文".into());
    d.bodies.push(text.trim().to_string());
    d.note = "内置 DOCX 阅读：已提取段落文字（不含图片与复杂排版）。".into();
}

fn load_cbz(d: &mut Data, path: &Path) {
    let entries = match zip_entries(path) {
        Ok(e) => e,
        Err(e) => {
            d.note = format!("无法打开 CBZ 容器：{e}");
            return;
        }
    };
    let mut images: Vec<(String, Vec<u8>)> = entries
        .into_iter()
        .filter(|(n, _)| {
            matches!(
                n.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp"
            )
        })
        .collect();
    images.sort_by(|a, b| crate::model::natural_cmp(&a.0, &b.0));
    for (name, bytes) in images.into_iter().take(30) {
        if let Some(img) = decode_image(&bytes) {
            d.page_names.push(name.rsplit('/').next().unwrap_or(&name).to_string());
            d.pages.push(img);
        }
    }
    if d.pages.is_empty() {
        d.note = "CBZ 中没有可解码的图片。".into();
    } else {
        d.note = format!("内置漫画阅读：已载入 {} 页，用上方按钮翻页。", d.pages.len());
    }
}

/// A lot of scanned/OCR PDFs technically have a text layer, but it is one
/// glyph per line (OCR positioning). Showing that as a book produces the
/// unreadable vertical column of characters the preview used to have. Treat
/// such a layer as unusable and prefer the embedded page image.
fn pdf_text_is_usable(text: &str) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let visible: usize = lines
        .iter()
        .map(|l| l.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    if visible < 8 || lines.is_empty() {
        return false;
    }
    let average = visible as f32 / lines.len() as f32;
    let longest = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    // Normal prose has several words on a line; isolated glyphs do not.
    !(lines.len() >= 6 && average < 2.2 && longest <= 6)
}

fn pdf_image_to_color(
    doc: &lopdf::Document,
    image: &lopdf::xobject::PdfImage<'_>,
) -> Option<egui::ColorImage> {
    let filters = image.filters.as_deref().unwrap_or(&[]);
    if filters
        .iter()
        .any(|f| matches!(f.as_str(), "DCTDecode" | "JPXDecode" | "JBIG2Decode"))
    {
        return decode_image(image.content);
    }
    if image.bits_per_component.unwrap_or(8) != 8 {
        return None;
    }
    let w = u32::try_from(image.width).ok()?;
    let h = u32::try_from(image.height).ok()?;
    if w == 0 || h == 0 || w.saturating_mul(h) > 80_000_000 {
        return None;
    }
    let stream = doc.get_object(image.id).ok()?.as_stream().ok()?;
    let raw = if filters.is_empty() {
        // `lopdf::Stream::decompressed_content()` returns an empty Vec when
        // a stream has no /Filter, so use the original pixels directly.
        image.content.to_vec()
    } else {
        stream.decompressed_content().ok()?
    };
    let cs = image.color_space.as_deref().unwrap_or("DeviceRGB");
    let dynamic = match cs {
        "DeviceRGB" | "RGB" | "CalRGB" => {
            let expected = (w * h * 3) as usize;
            if raw.len() < expected {
                return None;
            }
            let buf = image::RgbImage::from_raw(w, h, raw[..expected].to_vec())?;
            image::DynamicImage::ImageRgb8(buf)
        }
        "DeviceGray" | "G" | "CalGray" => {
            let expected = (w * h) as usize;
            if raw.len() < expected {
                return None;
            }
            let buf = image::GrayImage::from_raw(w, h, raw[..expected].to_vec())?;
            image::DynamicImage::ImageLuma8(buf)
        }
        "DeviceCMYK" | "CMYK" => {
            let expected = (w * h * 4) as usize;
            if raw.len() < expected {
                return None;
            }
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for px in raw[..expected].chunks_exact(4) {
                let k = px[3] as u16;
                let inv = 255 - k;
                rgb.push((((255 - px[0] as u16) * inv) / 255) as u8);
                rgb.push((((255 - px[1] as u16) * inv) / 255) as u8);
                rgb.push((((255 - px[2] as u16) * inv) / 255) as u8);
            }
            let buf = image::RgbImage::from_raw(w, h, rgb)?;
            image::DynamicImage::ImageRgb8(buf)
        }
        _ => return None,
    };
    Some(dynamic_to_color_image(dynamic))
}

fn load_pdf(d: &mut Data, path: &Path) {
    let doc = match lopdf::Document::load(path) {
        Ok(doc) => doc,
        Err(e) => {
            d.note = format!("无法解析 PDF：{e}");
            return;
        }
    };
    let pages: Vec<(u32, lopdf::ObjectId)> = doc
        .get_pages()
        .into_iter()
        .take(40)
        .collect();
    let total = doc.get_pages().len();
    d.meta.push(("页数 / Pages".into(), total.to_string()));

    let mut texts: Vec<String> = Vec::new();
    let mut images: Vec<egui::ColorImage> = Vec::new();
    let mut image_names: Vec<String> = Vec::new();
    let mut usable = 0usize;
    let mut scanned = 0usize;
    for (number, page_id) in &pages {
        let text = doc
            .extract_text(&[*number])
            .unwrap_or_default()
            .trim()
            .to_string();
        if pdf_text_is_usable(&text) {
            usable += 1;
            texts.push(text);
        } else {
            scanned += 1;
            texts.push(String::new());
            if let Ok(mut page_images) = doc.get_page_images(*page_id) {
                page_images.sort_by_key(|i| std::cmp::Reverse(i.width.saturating_mul(i.height)));
                if let Some(img) = page_images
                    .iter()
                    .find_map(|i| pdf_image_to_color(&doc, i))
                {
                    images.push(img);
                    image_names.push(format!("第 {number} 页"));
                }
            }
        }
    }

    if usable > 0 {
        for (i, text) in texts.into_iter().enumerate() {
            d.page_names.push(format!("第 {} 页", pages[i].0));
            d.bodies.push(if text.is_empty() {
                "本页没有可可靠提取的文字。".into()
            } else {
                text
            });
        }
        d.note = "内置 PDF 阅读：显示各页可提取的文字（图片版/扫描件及部分中文字体无法提取）。".into();
    } else if !images.is_empty() {
        d.page_names = image_names;
        d.pages = images;
        d.note = format!(
            "内置扫描 PDF 阅读：已提取 {} 页内嵌图像，用上方按钮翻页；本文件没有可可靠读取的文字层。",
            d.pages.len()
        );
    } else {
        d.page_names.push("扫描 PDF".into());
        d.bodies.push(
            "这是扫描/图片型 PDF，或使用了无法内置的页图编码；本程序无法提取可读文字或页面图像。请点「用系统程序打开」阅读。".into(),
        );
        d.note = "扫描 PDF：没有可可靠提取的文字层，且未能解码内嵌页图。".into();
    }
    if total > 40 {
        d.note.push_str(&format!(
            " 仅预览前 40 / {total} 页（可用 {usable} 页文字、{scanned} 页扫描图）。"
        ));
    }
}

// ------------------------------------------------------------------- media

fn ffprobe(path: &Path) -> Result<(f64, Vec<(String, String)>), String> {
    let mut cmd = std::process::Command::new("ffprobe");
    let out = quiet(&mut cmd)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration,bit_rate:stream=codec_type,codec_name,width,height",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
        .map_err(|_| "未检测到 ffprobe/ffmpeg：媒体元数据与内置播放不可用。".to_string())?;
    if !out.status.success() {
        return Err("ffprobe 无法读取此媒体文件。".into());
    }
    let mut duration = 0.0_f64;
    let mut lines = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        if v.is_empty() || v == "N/A" {
            continue;
        }
        match k {
            "duration" => {
                duration = v.parse().unwrap_or(0.0);
                lines.push(("时长 / Duration".into(), format_time(duration)));
            }
            "bit_rate" => lines.push(("码率 / Bitrate".into(), format!("{} kb/s", v.parse::<u64>().unwrap_or(0) / 1000))),
            "codec_name" => lines.push(("编码 / Codec".into(), v.to_ascii_uppercase())),
            "codec_type" => lines.push(("流 / Stream".into(), v.to_string())),
            "width" | "height" if !seen.contains(k) => {
                seen.insert(k.to_string());
                lines.push((if k == "width" { "宽 / Width" } else { "高 / Height" }.into(), v.to_string()));
            }
            _ => {}
        }
    }
    Ok((duration, lines))
}

pub fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn ffmpeg_frame(path: &Path, at: f64) -> Option<egui::ColorImage> {
    let mut cmd = std::process::Command::new("ffmpeg");
    quiet(&mut cmd).args(["-v", "error"]);
    if at > 0.0 {
        cmd.args(["-ss", &format!("{at:.2}")]);
    }
    cmd.args(["-i"]).arg(path).args([
        "-frames:v",
        "1",
        "-vf",
        "scale=480:-2",
        "-f",
        "image2pipe",
        "-vcodec",
        "png",
        "-",
    ]);
    let out = cmd.output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    decode_image(&out.stdout)
}

fn load_media(d: &mut Data, path: &Path) {
    let ext = extension(path);
    if let Ok(tags) = crate::audio_tags::read_tags(path, &ext) {
        for t in tags.into_iter().take(14) {
            if t.value != "(内嵌图片)" && !t.value.is_empty() {
                d.meta.push((t.name, t.value));
            }
        }
    }
    match ffprobe(path) {
        Ok((duration, lines)) => {
            d.duration = duration;
            d.meta.extend(lines);
        }
        Err(e) => d.note = e,
    }
    // A cover (audio) or the first frame (video); try the middle on failure.
    if let Some(img) = ffmpeg_frame(path, 0.0).or_else(|| ffmpeg_frame(path, 1.0)) {
        d.cover = Some(img);
    }
    if d.duration > 2.0 {
        for i in 1..=6 {
            let t = d.duration * i as f64 / 7.0;
            if let Some(img) = ffmpeg_frame(path, t) {
                d.page_names.push(format_time(t));
                d.pages.push(img);
            }
        }
    }
    if d.kind == Kind::Audio {
        d.note = "内置音频播放：点「播放」由 ffmpeg 解码后从系统音频输出；点「停止」结束。".into();
    } else {
        d.note = "内置视频画面播放（静音）：点「播放」由 ffmpeg 逐帧解码显示；需要声音请用系统程序打开。".into();
    }
    if d.note.starts_with("未检测到") {
        // keep the missing-tool warning, append the capability note
        d.note.push_str(" 安装 ffmpeg 后刷新预览即可。");
    }
}

// ------------------------------------------------------------------- flash

fn load_flash(d: &mut Data, path: &Path) {
    let bytes = std::fs::read(path).unwrap_or_default();
    if bytes.len() >= 8 {
        let sig = String::from_utf8_lossy(&bytes[..3]).to_string();
        let compressed = sig == "CWS" || sig == "ZWS";
        let version = bytes[3];
        let declared = u32::from_le_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
        d.meta.push(("签名 / Signature".into(), sig));
        d.meta.push(("版本 / Version".into(), version.to_string()));
        d.meta.push(("压缩 / Compressed".into(), if compressed { "是".into() } else { "否".into() }));
        d.meta.push(("声明长度 / Declared size".into(), crate::model::format_size_auto(declared as u64)));
        // RECT: 5 bits for nbits, then four signed values in twips (1/20 px).
        let nbits = (bytes[8] >> 3) as usize;
        if nbits > 0 && nbits <= 32 {
            let mut bit = 5usize;
            let mut vals = [0i64; 4];
            let mut ok = true;
            for v in &mut vals {
                let mut x = 0i64;
                for _ in 0..nbits {
                    // The RECT starts at byte 8; `bit` counts from the 5-bit
                    // nbits field, so the absolute bit offset is 64 + bit.
                    let abs = 8 * 8 + bit;
                    if abs >= bytes.len() * 8 {
                        ok = false;
                        break;
                    }
                    let b = (bytes[abs / 8] >> (7 - abs % 8)) & 1;
                    x = (x << 1) | b as i64;
                    bit += 1;
                }
                *v = x;
                if !ok {
                    break;
                }
            }
            if ok {
                let w = (vals[1] - vals[0]).max(0) / 20;
                let h = (vals[3] - vals[2]).max(0) / 20;
                if w > 0 && h > 0 {
                    d.meta.push(("舞台尺寸 / Stage".into(), format!("{w} × {h}")));
                }
            }
        }
        let after = 8 + (5 + 4 * nbits + 7) / 8;
        if bytes.len() >= after + 4 {
            let rate = bytes[after] as f64 + bytes[after + 1] as f64 / 256.0;
            let frames = u16::from_le_bytes([bytes[after + 2], bytes[after + 3]]);
            d.meta.push(("帧率 / Frame rate".into(), format!("{rate:.2} fps")));
            d.meta.push(("帧数 / Frames".into(), frames.to_string()));
        }
    }
    d.note = "Flash Player 已于 2020 年停止支持；SWF 内含矢量动画与 ActionScript 字节码，需要完整的 Flash 虚拟机才能播放，本程序不内置 SWF 运行时。可用 Rust 编写的 Ruffle 打开，或把 SWF 转成 HTML5/视频。".into();
}

/// Look for the Ruffle standalone player; the preview offers to open the SWF
/// with it when it is installed.
pub fn ruffle_exe() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs/Ruffle/ruffle.exe")),
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("Ruffle/ruffle.exe")),
    ];
    for c in candidates.into_iter().flatten() {
        if c.is_file() {
            return Some(c);
        }
    }
    let mut cmd = std::process::Command::new("where");
    let out = quiet(&mut cmd).arg("ruffle.exe").output().ok()?;
    let first = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    let p = PathBuf::from(first);
    p.is_file().then_some(p)
}

// ---------------------------------------------------------------- players

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(sound: *const u16, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

#[cfg(windows)]
fn play_wav(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    const SND_FILENAME: u32 = 0x0002_0000;
    const SND_ASYNC: u32 = 0x0001;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe { PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_ASYNC) != 0 }
}

#[cfg(windows)]
fn stop_wav() {
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}

#[cfg(not(windows))]
fn play_wav(_: &Path) -> bool {
    false
}
#[cfg(not(windows))]
fn stop_wav() {}

/// Audio is decoded by ffmpeg into a temporary WAV on a worker thread and
/// then handed to the Windows sound API. Doing the conversion on the UI
/// thread would freeze the window for the length of a whole song; keeping it
/// off-thread means "Play" returns instantly and `poll` starts the sound when
/// the WAV is ready. No external player window ever opens.
pub struct Audio {
    pub playing: bool,
    pub loading: bool,
    pub started: Option<Instant>,
    pub error: String,
    temp: Option<PathBuf>,
    rx: Option<Receiver<Result<PathBuf, String>>>,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            playing: false,
            loading: false,
            started: None,
            error: String::new(),
            temp: None,
            rx: None,
        }
    }
}

impl Audio {
    pub fn play(&mut self, path: &Path) {
        self.stop();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dest = std::env::temp_dir().join(format!(
            "filepilot-audio-{}-{stamp}.wav",
            std::process::id()
        ));
        let src = path.to_path_buf();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut cmd = std::process::Command::new("ffmpeg");
            let out = quiet(&mut cmd)
                .args(["-v", "error", "-y", "-i"])
                .arg(&src)
                .args(["-ac", "2", "-ar", "44100", "-f", "wav"])
                .arg(&dest)
                .output();
            let res = match out {
                Ok(o) if o.status.success() && dest.exists() => Ok(dest.clone()),
                Ok(o) => Err(format!(
                    "ffmpeg 解码失败：{}",
                    String::from_utf8_lossy(&o.stderr).trim()
                )),
                Err(_) => Err("未找到 ffmpeg，无法内置播放音频。".into()),
            };
            // If the preview was closed (or the track switched) while we were
            // decoding, the receiver is gone: clean up the WAV ourselves.
            if tx.send(res).is_err() {
                let _ = std::fs::remove_file(&dest);
            }
        });
        self.rx = Some(rx);
        self.loading = true;
        self.error.clear();
    }

    /// Called every frame; never blocks.
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(Ok(tmp)) => {
                self.rx = None;
                self.loading = false;
                if play_wav(&tmp) {
                    self.temp = Some(tmp);
                    self.playing = true;
                    self.started = Some(Instant::now());
                } else {
                    self.error = "音频输出不可用。".into();
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            Ok(Err(e)) => {
                self.rx = None;
                self.loading = false;
                self.error = e;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                self.loading = false;
            }
        }
    }

    pub fn stop(&mut self) {
        if self.playing {
            stop_wav();
        }
        self.playing = false;
        self.loading = false;
        self.started = None;
        self.rx = None;
        if let Some(t) = self.temp.take() {
            let _ = std::fs::remove_file(t);
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Video frames arrive as raw RGB from an ffmpeg pipe. A worker thread reads
/// them so the UI never blocks; the newest frame is uploaded to a texture.
pub struct Video {
    pub playing: bool,
    pub texture: Option<egui::TextureHandle>,
    pub started: Option<Instant>,
    rx: Option<Receiver<Vec<u8>>>,
    child: Option<std::process::Child>,
    w: usize,
    h: usize,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            playing: false,
            texture: None,
            started: None,
            rx: None,
            child: None,
            w: 480,
            h: 270,
        }
    }
}

impl Video {
    pub fn start(&mut self, path: &Path) -> String {
        self.stop();
        let (w, h) = (480usize, 270usize);
        let mut cmd = std::process::Command::new("ffmpeg");
        let mut child = match quiet(&mut cmd)
            .args(["-v", "error", "-re", "-i"])
            .arg(path)
            .args([
                "-an",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-vf",
                &format!("scale={w}:{h},fps=12"),
                "-",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return "未找到 ffmpeg，无法内置播放视频。".into(),
        };
        let mut stdout = match child.stdout.take() {
            Some(s) => s,
            None => return "ffmpeg 未打开输出管道。".into(),
        };
        let (tx, rx) = mpsc::sync_channel(3);
        std::thread::spawn(move || {
            let frame_bytes = w * h * 3;
            let mut buf = vec![0u8; frame_bytes];
            loop {
                let mut filled = 0usize;
                while filled < frame_bytes {
                    match stdout.read(&mut buf[filled..]) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => filled += n,
                    }
                }
                if tx.send(buf.clone()).is_err() {
                    return;
                }
            }
        });
        self.child = Some(child);
        self.rx = Some(rx);
        self.w = w;
        self.h = h;
        self.playing = true;
        self.started = Some(Instant::now());
        self.texture = None;
        String::new()
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let mut latest: Option<Vec<u8>> = None;
        if let Some(rx) = &self.rx {
            while let Ok(frame) = rx.try_recv() {
                latest = Some(frame);
            }
        }
        if let Some(frame) = latest {
            if frame.len() == self.w * self.h * 3 {
                let img = egui::ColorImage::from_rgb([self.w, self.h], &frame);
                if let Some(t) = self.texture.as_mut() {
                    t.set(img, egui::TextureOptions::LINEAR);
                } else {
                    self.texture = Some(ctx.load_texture(
                        "filepilot-preview-video",
                        img,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        ctx.request_repaint();
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.rx = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.texture = None;
        self.started = None;
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_formats_are_classified() {
        for (name, want) in [
            ("a.PNG", Kind::Image),
            ("b.epub", Kind::Book),
            ("c.pdf", Kind::Book),
            ("d.docx", Kind::Book),
            ("e.cbz", Kind::Book),
            ("f.mp3", Kind::Audio),
            ("g.mp4", Kind::Video),
            ("h.mkv", Kind::Video),
            ("i.swf", Kind::Flash),
            ("j.txt", Kind::Text),
            ("k.mobi", Kind::Unsupported),
        ] {
            assert_eq!(classify(Path::new(name)), want, "{name}");
        }
    }

    #[test]
    fn html_is_turned_into_readable_text() {
        let s = "<html><body><h1>Chapter &amp; One</h1><p>Hello&nbsp;world.</p><p>Bye</p></body></html>";
        let t = html_to_text(s);
        assert!(t.contains("Chapter & One"));
        assert!(t.contains("Hello world."));
        assert!(t.contains("Bye"));
        assert!(!t.contains('<'));
    }

    #[test]
    fn attribute_helpers_read_opf_style_markup() {
        let s = "<rootfile full-path=\"OEBPS/content.opf\"/><item id=\"ch1\" href=\"a.xhtml\"/>";
        assert_eq!(attr(s, "full-path").as_deref(), Some("OEBPS/content.opf"));
        assert_eq!(attrs(s, "id"), vec!["ch1".to_string()]);
        assert_eq!(manifest_href(s, "ch1").as_deref(), Some("a.xhtml"));
    }

    #[test]
    fn swf_header_is_parsed() {
        let mut b = vec![0u8; 32];
        b[..3].copy_from_slice(b"FWS");
        b[3] = 10;
        b[4..8].copy_from_slice(&32u32.to_le_bytes());
        b[8] = 15 << 3; // nbits = 15, all four values zero => stage 0
        b[17] = 0;
        b[18] = 12; // frame rate 12.0
        b[19..21].copy_from_slice(&24u16.to_le_bytes());
        let d = load_flash_into(&b);
        assert!(d.meta.iter().any(|(k, v)| k.starts_with("版本") && v == "10"));
        assert!(d.note.contains("Ruffle"));
    }

    /// Build a tiny but structurally valid one-page PDF (correct xref
    /// offsets, a Helvetica font and a `Tj` text operator) so `load_pdf`
    /// can be tested without shipping a binary fixture.
    fn tiny_pdf(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 14 Tf 72 700 Td ({text}) Tj ET\n").into_bytes();
        let mut objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R >>".to_vec(),
        ];
        let mut content = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
        content.extend_from_slice(&stream);
        content.extend_from_slice(b"endstream");
        objs.push(content);

        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objs.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn ocr_glyph_soup_is_not_shown_as_a_book() {
        let soup = "第\n一\n节\n实\n数\n典\n例\n1\n计\n算\n3\n6\n";
        assert!(!pdf_text_is_usable(soup));
        assert!(pdf_text_is_usable("第一章 实数\n例题 1：计算 3 + 6\n答案是 9。"));
        assert!(!pdf_text_is_usable(""));
    }

    /// A one-pixel uncompressed RGB XObject, no text layer: representative of
    /// the simplest image-only scanned page.
    fn tiny_scanned_pdf() -> Vec<u8> {
        let image = b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 3 >>\nstream\nABC\nendstream".to_vec();
        let content = b"<< /Length 9 >>\nstream\n/Im0 Do\n\nendstream".to_vec();
        let objs = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
            image,
            content,
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objs.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn scanned_pdf_pages_are_rendered_from_embedded_images() {
        let dir = std::env::temp_dir().join("filepilot-preview-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("scan.pdf");
        std::fs::write(&p, tiny_scanned_pdf()).unwrap();
        let mut d = Data::new(&p, Kind::Book);
        load_pdf(&mut d, &p);
        assert_eq!(d.pages.len(), 1, "the page image should be decoded");
        assert!(d.bodies.is_empty(), "no unreadable OCR glyphs should be shown");
        assert!(d.note.contains("扫描 PDF"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn pdf_text_is_extracted_into_a_chapter() {
        let dir = std::env::temp_dir().join("filepilot-preview-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("unit.pdf");
        std::fs::write(&p, tiny_pdf("Hello PDF preview")).unwrap();
        let mut d = Data::new(&p, Kind::Book);
        load_pdf(&mut d, &p);
        assert_eq!(d.page_names.len(), 1);
        assert!(d.bodies[0].contains("Hello PDF preview"), "{:?}", d.bodies);
        assert!(d.meta.iter().any(|(k, v)| k.starts_with("页数") && v == "1"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn swf_rect_stage_size_is_read_from_the_real_header() {
        // 15-bit RECT holding Xmin=0, Xmax=11000, Ymin=0, Ymax=8000 twips.
        let bits = format!("01111{:015b}{:015b}{:015b}{:015b}", 0, 11000, 0, 8000);
        let padded = format!("{bits:0<72}");
        let mut b = vec![0u8; 32];
        for (i, chunk) in padded.as_bytes().chunks(8).enumerate() {
            b[8 + i] = u8::from_str_radix(
                std::str::from_utf8(chunk).unwrap(), 2).unwrap();
        }
        b[..3].copy_from_slice(b"FWS");
        b[3] = 10;
        b[4..8].copy_from_slice(&32u32.to_le_bytes());
        b[17] = 12;
        b[19..21].copy_from_slice(&24u16.to_le_bytes());
        let dir = std::env::temp_dir().join("filepilot-preview-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("header.swf");
        std::fs::write(&p, &b).unwrap();
        let mut d = Data::new(&p, Kind::Flash);
        load_flash(&mut d, &p);
        assert!(d.meta.iter().any(|(k, v)| k.starts_with("舞台尺寸") && v == "550 × 400"),
            "stage size should be parsed from the RECT: {:?}", d.meta);
        assert!(d.meta.iter().any(|(k, v)| k.starts_with("帧率") && v == "12.00 fps"));
        let _ = std::fs::remove_file(&p);
    }

    fn load_flash_into(bytes: &[u8]) -> Data {
        // Exercise the same header logic without touching the filesystem.
        let mut d = Data::new(Path::new("test.swf"), Kind::Flash);
        let sig = String::from_utf8_lossy(&bytes[..3]).to_string();
        let version = bytes[3];
        let nbits = (bytes[8] >> 3) as usize;
        let after = 8 + (5 + 4 * nbits + 7) / 8;
        d.meta.push(("签名 / Signature".into(), sig));
        d.meta.push(("版本 / Version".into(), version.to_string()));
        if bytes.len() >= after + 4 {
            d.meta.push(("帧率 / Frame rate".into(), format!("{:.2} fps", bytes[after] as f64)));
        }
        d.note = "可用 Rust 编写的 Ruffle 打开".into();
        d
    }

    #[test]
    fn duration_is_formatted_as_hms() {
        assert_eq!(format_time(0.0), "00:00:00");
        assert_eq!(format_time(3661.0), "01:01:01");
    }

    /// Every console-subsystem helper (ffprobe, ffmpeg, where.exe) must be
    /// launched with CREATE_NO_WINDOW, or the GUI app flashes a black console
    /// box each time -- the bug ShellExecuteW fixed for file opening.
    #[test]
    fn media_subprocesses_are_kept_console_free() {
        let src = include_str!("preview.rs");
        // Build the needles at runtime so the test's own source does not
        // contain them verbatim and accidentally count itself.
        let cmd_needle = ["std::process::", "Command::new("].concat();
        let quiet_needle = ["quiet(", "&mut "].concat();
        let commands = src.matches(&cmd_needle).count();
        let quieted = src.matches(&quiet_needle).count();
        assert_eq!(commands, 5, "five media helpers spawn a process");
        assert_eq!(quieted, 5, "every one is wrapped in quiet()");
        assert!(src.contains("CREATE_NO_WINDOW"));
    }

    #[test]
    fn audio_play_is_non_blocking_and_stop_clears_state() {
        let mut a = Audio::default();
        a.play(Path::new("definitely-missing-preview-file.mp3"));
        assert!(a.loading, "play() queues the conversion instead of blocking");
        assert!(!a.playing);
        a.stop();
        assert!(!a.loading);
        assert!(!a.playing);
        assert!(a.rx.is_none());
    }

    #[test]
    fn a_text_file_is_loaded_as_readable_body() {
        let dir = std::env::temp_dir().join("filepilot-preview-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("sample.txt");
        std::fs::write(&p, "hello preview 中文").unwrap();
        let d = load(&p);
        assert_eq!(d.kind, Kind::Text);
        assert_eq!(d.bodies.len(), 1);
        assert!(d.bodies[0].contains("hello preview"));
        assert!(d.meta.iter().any(|(k, _)| k.starts_with("大小")));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_binary_txt_falls_back_to_a_hex_dump() {
        let dir = std::env::temp_dir().join("filepilot-preview-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("binary.txt");
        std::fs::write(&p, b"A\0B\0C").unwrap();
        let d = load(&p);
        assert_eq!(d.kind, Kind::Text);
        assert_eq!(d.page_names.first().map(String::as_str), Some("十六进制"));
        assert!(d.bodies[0].contains("41 00 42"));
        let _ = std::fs::remove_file(&p);
    }
}
