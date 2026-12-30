//! Data model: directory entries, sorting rules, and the text formats the
//! file list and status bar use. Values and rules are documented in
//! MECHANICS.md.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Details,
    List,
    Icons,
    Tiles,
    Thumbnails,
}

impl ViewMode {
    // The words for these five modes live in lang.rs, next to their Chinese
    // translations, so there is only one place to change a name.
    pub const ALL: [ViewMode; 5] = [
        ViewMode::Details,
        ViewMode::List,
        ViewMode::Icons,
        ViewMode::Tiles,
        ViewMode::Thumbnails,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Size,
    Type,
    Modified,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Size => "Size",
            SortKey::Type => "Type",
            SortKey::Modified => "Modified",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Lower-case extension without the dot ("" when the name has none).
    pub ext: String,
    /// Hidden or system file: what the "hide hidden/system files" rule uses.
    pub hidden: bool,
    /// Known OS-generated metadata / thumbnail-cache file (e.g. `desktop.ini`,
    /// `Thumbs.db`, `.DS_Store`); filtered by `hide_system_metadata`.
    pub system: bool,
    pub is_link: bool,
}

impl Entry {
    pub fn type_description(&self) -> String {
        if self.is_dir {
            return "Folder".to_string();
        }
        type_for_ext(&self.ext)
    }
}

pub fn type_for_ext(ext: &str) -> String {
    let t = match ext {
        "" => "File",
        "txt" | "log" | "md" | "ini" | "cfg" => "Text Document",
        "doc" | "docx" | "rtf" | "odt" => "Word Document",
        "xls" | "xlsx" | "csv" | "ods" => "Spreadsheet",
        "ppt" | "pptx" | "odp" => "Presentation",
        "pdf" => "PDF Document",
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" => "Image",
        "svg" => "SVG Image",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" => "Audio File",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" => "Video File",
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" => "Archive",
        "exe" | "com" | "bat" | "cmd" => "Application",
        "dll" | "sys" | "ocx" => "System File",
        "lnk" => "Shortcut",
        "json" => "JSON File",
        "xml" => "XML Document",
        "html" | "htm" => "Web Page",
        "css" => "Style Sheet",
        "js" => "JScript File",
        "py" => "Python File",
        "rs" => "Rust Source",
        "c" => "C Source",
        "h" => "C Header",
        "cpp" | "cc" | "cxx" => "C++ Source",
        "toml" => "TOML File",
        "yml" | "yaml" => "YAML File",
        "ttf" | "otf" | "woff" | "woff2" => "Font File",
        _ => "",
    };
    if t.is_empty() {
        format!("{} File", ext.to_ascii_uppercase())
    } else {
        t.to_string()
    }
}

#[cfg(windows)]
fn metadata_hidden(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    let a = meta.file_attributes();
    // FILE_ATTRIBUTE_HIDDEN = 0x2, FILE_ATTRIBUTE_SYSTEM = 0x4
    a & 0x2 != 0 || a & 0x4 != 0
}

#[cfg(not(windows))]
fn metadata_hidden(_meta: &fs::Metadata) -> bool {
    false
}

/// Read one folder: every child with the facts the list needs.
/// Unreadable children are skipped rather than failing the whole folder.
pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    if crate::archive_view::is_virtual(path) {
        return crate::archive_view::list(path);
    }
    if is_this_pc(path) {
        return Ok(crate::drives::drives()
            .into_iter()
            .map(|drive| {
                let name = if crate::lang::cur() == crate::lang::Lang::Zh {
                    format!("本地磁盘 ({})", drive.short())
                } else {
                    format!("Local Disk ({})", drive.short())
                };
                Entry {
                    name,
                    path: drive.root.clone(),
                    is_dir: true,
                    size: 0,
                    modified: None,
                    ext: String::new(),
                    hidden: false,
                    system: false,
                    is_link: false,
                }
            })
            .collect());
    }
    let rd = fs::read_dir(path).map_err(|e| friendly_io_error(path, &e))?;
    let mut out = Vec::new();
    for item in rd {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().to_string();
        // The parent folder may still carry the `\\?\` prefix; the entries
        // must not, or every path we hand to the shell would fail.
        let child = plain_path(&item.path());
        // metadata() follows links, symlink_metadata() does not; use the first
        // for facts and the second to notice links.
        let meta = match fs::metadata(&child) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let is_link = fs::symlink_metadata(&child)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let is_dir = meta.is_dir();
        let mut hidden = metadata_hidden(&meta);
        hidden = metadata_hidden_str(&name, hidden);
        let ext = if is_dir {
            String::new()
        } else {
            child
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let system = is_system_metadata_name(&name);
        out.push(Entry {
            name,
            path: child,
            is_dir,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            ext,
            hidden,
            system,
            is_link,
        });
    }
    Ok(out)
}

/// Hidden/system check combining the platform attribute with the name rule,
/// plus the known OS-metadata name rule. Used where no setting context exists
/// (e.g. recursive expansion for batch rename).
pub fn metadata_hidden_from_meta(name: &str, meta: &fs::Metadata) -> bool {
    metadata_hidden_str(name, metadata_hidden(meta)) || is_system_metadata_name(name)
}

/// The hidden rule on its own, without touching the file system: either the
/// platform's hidden attribute is set, or the name starts with a dot.
pub fn metadata_hidden_str(name: &str, attribute_hidden: bool) -> bool {
    attribute_hidden || name.starts_with('.')
}

/// Known operating-system metadata / thumbnail-cache file names (no dot-prefix
/// ones; those are already caught by `name.starts_with('.')`). Compared
/// case-insensitively, since Windows does not distinguish case.
pub fn is_system_metadata_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "desktop.ini"      // Windows folder-appearance metadata
        | "thumbs.db"      // Windows thumbnail cache
        | "ehthumbs.db"    // Windows thumbnail cache (older)
        | "ehthumbs_vista.db" // Windows thumbnail cache (Vista)
        | "thumbs.db:encryptable" // Windows thumbnail cache alternate stream
        | "iconcache.db"   // Windows icon cache
        | ".ds_store"      // macOS Finder metadata (also dot-prefixed)
        | ".spotlight-v100" // macOS Spotlight index
        | ".trashes"       // macOS trash on volumes
        | ".fseventsd"     // macOS file-system events
        | ".documentrevisions-v100" // macOS version store
        | ".temporaryitems" // macOS
    )
}

pub fn friendly_io_error(path: &Path, e: &std::io::Error) -> String {
    let p = pretty_path(path);
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("\"{p}\" no longer exists."),
        std::io::ErrorKind::PermissionDenied => {
            format!("Access to \"{p}\" is denied.")
        }
        _ => format!("Cannot open \"{p}\": {e}"),
    }
}

/// Paths from the Windows API sometimes carry the `\\?\` prefix, which is not
/// something people should read.
pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

/// The Recycle Bin in the folder tree. The path is not a real one - a colon
/// is not allowed in a Windows path - so it can never be mistaken for a
/// folder on disk.
pub const RECYCLE_BIN: &str = ":recycle:";

/// The Quick Access node at the top of the folder tree. Like the Recycle Bin,
/// this is a virtual path (a colon cannot appear in a Windows file name), so
/// it can never be confused with a folder on disk.
pub const QUICK_ACCESS: &str = ":quick:";

/// The Bookmarks node in the folder tree (persistent custom folders).
pub const BOOKMARKS: &str = ":bookmarks:";

/// Is this the Bookmarks root of the tree?
pub fn is_bookmarks(p: &Path) -> bool {
    p.to_string_lossy() == BOOKMARKS
}

/// Is this the Recycle Bin of the tree?
pub fn is_recycle_bin(p: &Path) -> bool {
    p.to_string_lossy() == RECYCLE_BIN
}

/// Is this the virtual Quick Access root of the tree?
pub fn is_quick_access(p: &Path) -> bool {
    p.to_string_lossy() == QUICK_ACCESS
}

/// Folders the shell keeps for itself. They are noise in a folder list, and
/// the Recycle Bin has its own entry in the tree.
pub fn is_system_folder(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "$recycle.bin" | "system volume information" | "recovery"
    )
}

pub fn is_this_pc(p: &Path) -> bool {
    p.to_string_lossy().trim_start_matches(r"\\?\") == THIS_PC
}

pub fn pretty_path(p: &Path) -> String {
    if let Some(loc) = crate::archive_view::parse(p) {
        let name = loc.archive.file_name().map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| loc.archive.display().to_string());
        return if loc.inner.is_empty() {
            name
        } else {
            format!("{}\\{}", name, loc.inner.replace('/', "\\"))
        };
    }
    if is_this_pc(p) {
        return if crate::lang::cur() == crate::lang::Lang::Zh {
            "此电脑".to_string()
        } else {
            "This PC".to_string()
        };
    }
    let s = p.display().to_string();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    if s.len() == 3 && s.ends_with(":\\") {
        s
    } else if s.len() > 3 && s.ends_with('\\') {
        s[..s.len() - 1].to_string()
    } else {
        s
    }
}

/// Drop the `\\?\` prefix that `canonicalize()` puts in front of Windows
/// paths.
///
/// The prefix is a Win32 "give me the exact bytes" form. The shell does not
/// understand it: `explorer /select,`, `cmd /k cd`, 7-Zip, WinRAR and
/// `ShellExecute` all fail on such a path, and most of them fail *silently*.
/// That is why "show in file manager", "open with" and "extract here" could
/// do nothing at all. Every path that leaves the app is therefore plain.
pub fn plain_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        // `\\?\UNC\server\share` is the verbatim form of `\\server\share`.
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_path_buf(),
    }
}

/// Numeric-aware comparison: "file2" sorts before "file10", and names that
/// differ only in case keep a stable order.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    loop {
        match (av.get(i), bv.get(j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let si = i;
                    while i < av.len() && av[i].is_ascii_digit() {
                        i += 1;
                    }
                    let sj = j;
                    while j < bv.len() && bv[j].is_ascii_digit() {
                        j += 1;
                    }
                    let na: String = av[si..i].iter().collect();
                    let nb: String = bv[sj..j].iter().collect();
                    let ta = na.trim_start_matches('0');
                    let tb = nb.trim_start_matches('0');
                    let ord = ta
                        .len()
                        .cmp(&tb.len())
                        .then_with(|| ta.cmp(tb))
                        .then_with(|| na.len().cmp(&nb.len()));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    let la = ca.to_lowercase().next().unwrap_or(ca);
                    let lb = cb.to_lowercase().next().unwrap_or(cb);
                    if la != lb {
                        return la.cmp(&lb);
                    }
                    i += 1;
                    j += 1;
                }
            }
        }
    }
}

fn plain_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

pub struct SortRules {
    pub key: SortKey,
    pub reverse: bool,
    /// Folders stay in their own block above the files, in either direction.
    pub folders_first: bool,
    pub numeric: bool,
}

pub fn sort_entries(entries: &mut [Entry], rules: &SortRules) {
    entries.sort_by(|a, b| {
        if rules.folders_first && a.is_dir != b.is_dir {
            // The folder block always comes first, whichever way the column sorts.
            return if a.is_dir {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let by_name = |x: &Entry, y: &Entry| -> Ordering {
            if rules.numeric {
                natural_cmp(&x.name, &y.name)
            } else {
                plain_cmp(&x.name, &y.name)
            }
        };
        let ord = match rules.key {
            SortKey::Name => by_name(a, b),
            SortKey::Size => a.size.cmp(&b.size).then_with(|| by_name(a, b)),
            SortKey::Type => a
                .type_description()
                .to_lowercase()
                .cmp(&b.type_description().to_lowercase())
                .then_with(|| by_name(a, b)),
            SortKey::Modified => match (a.modified, b.modified) {
                (Some(x), Some(y)) => x.cmp(&y).then_with(|| by_name(a, b)),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => by_name(a, b),
            },
        };
        if rules.reverse {
            ord.reverse()
        } else {
            ord
        }
    });
}

/// Does `name` pass the quick filter? Matching rules documented in MECHANICS.md.
pub fn matches_filter(name: &str, pattern: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return true;
    }
    let hay = name.to_lowercase();
    pat.split_whitespace().all(|word| {
        let w = word.to_lowercase();
        if w.contains('*') || w.contains('?') {
            wildcard_match(&hay, &w)
        } else {
            hay.contains(&w)
        }
    })
}

fn wildcard_match(text: &str, pat: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pat.chars().collect();
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Byte size as a plain number with thousands separators (the list's Size column).
pub fn format_size(b: u64) -> String {
    let s = b.to_string();
    let len = s.len();
    let mut out = String::with_capacity(len + len / 3);
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && (len - k) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Byte size with a unit, 1024-based (totals and status bars).
/// Rule from mechanics.json `size_decimals`: one decimal below 10 units,
/// two decimals from 10 upwards.
pub fn format_size_auto(b: u64) -> String {
    const KB: f64 = 1024.0;
    let f = b as f64;
    if b < 1024 {
        return format!("{b} bytes");
    }
    let (v, unit) = if f < KB * KB {
        (f / KB, "KB")
    } else if f < KB * KB * KB {
        (f / (KB * KB), "MB")
    } else if f < KB * KB * KB * KB {
        (f / (KB * KB * KB), "GB")
    } else {
        (f / (KB * KB * KB * KB), "TB")
    };
    let dp = if v < 10.0 { 1 } else { 2 };
    format!("{:.*} {}", dp, v, unit)
}

/// The same number in whole kilobytes, as the original's `sizekb` column does.
pub fn format_size_kb(b: u64) -> String {
    format!("{} KB", (b as f64 / 1024.0).round() as u64)
}

/// Which of the three size columns a pane is showing (`size`, `sizeauto`, `sizekb`).
pub fn format_size_column(b: u64, mode: u8) -> String {
    match mode {
        1 => format_size_auto(b),
        2 => format_size_kb(b),
        _ => format_size(b),
    }
}

pub fn format_time(t: Option<SystemTime>) -> String {
    match t {
        None => String::new(),
        Some(t) => {
            let dt: chrono::DateTime<chrono::Local> = t.into();
            dt.format("%Y-%m-%d %H:%M").to_string()
        }
    }
}

/// Same volume? Used to decide whether a move can be a plain rename.
pub fn same_volume(a: &Path, b: &Path) -> bool {
    let ra = a.components().next();
    let rb = b.components().next();
    match (ra, rb) {
        (Some(x), Some(y)) => x.as_os_str().eq_ignore_ascii_case(y.as_os_str()),
        _ => false,
    }
}

/// Available drive roots on this computer (A:\ .. Z:\), for the folder tree.
pub fn drive_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        for c in b'C'..=b'Z' {
            let root = format!("{}:\\", c as char);
            let p = PathBuf::from(&root);
            if p.exists() {
                out.push(p);
            }
        }
    }
    #[cfg(not(windows))]
    {
        out.push(PathBuf::from("/"));
    }
    out
}

pub fn known_folder(name: &str) -> PathBuf {
    let home = home_dir();
    #[cfg(windows)]
    {
        // FOLDERID_Desktop / Documents / Downloads / Pictures via
        // SHGetKnownFolderPath. The fallback below keeps portable systems and
        // non-Windows builds working.
        //
        // The GUIDs have to be exactly right: a scrambled one makes the call
        // fail, and the folder then falls back to the user profile - which is
        // why "Desktop" used to open C:\Users\<name> instead of the desktop.
        let id: Option<(u32, u16, u16, [u8; 8])> = match name {
            // {B4BFCC3A-1BA5-4DB2-87E5-399BA0F4DE0C}
            "desktop" => Some((0xB4BFCC3A, 0x1BA5, 0x4DB2, [0x87, 0xE5, 0x39, 0x9B, 0xA0, 0xF4, 0xDE, 0x0C])),
            // {FDD39AD0-238F-46AF-ADB4-6C85450348E7}
            "documents" => Some((0xFDD39AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x45, 0x03, 0x48, 0xE7])),
            // {374DE290-123F-4565-9164-39C4925E467B}
            "downloads" => Some((0x374DE290, 0x123F, 0x4565, [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B])),
            // {33E28130-4E3E-4676-835A-98395C3BC3BB}
            "pictures" => Some((0x33E28130, 0x4E3E, 0x4676, [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB])),
            // {4BD8D362-28D4-4DE9-840E-5CCA492C0C61}
            "music" => Some((0x4BD8D362, 0x28D4, 0x4DE9, [0x84, 0x0E, 0x5C, 0xCA, 0x49, 0x2C, 0x0C, 0x61])),
            // {18989B1D-99B5-455B-841C-AB7C74E4DDFC}
            "videos" => Some((0x18989B1D, 0x99B5, 0x455B, [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC])),
            _ => None,
        };
        if let Some(id) = id {
            if let Some(path) = windows_known_folder(&id) {
                return path;
            }
        }
        // Second chance: the shell keeps the real path in the registry, with
        // %USERPROFILE% standing in for the user folder.
        if let Some(path) = shell_folder_from_registry(name) {
            return path;
        }
    }
    let candidate = match name {
        "desktop" => home.join("Desktop"),
        "documents" => home.join("Documents"),
        "downloads" => home.join("Downloads"),
        "pictures" => home.join("Pictures"),
        "music" => home.join("Music"),
        "videos" => home.join("Videos"),
        _ => home.clone(),
    };
    if candidate.exists() { candidate } else { home }
}

#[cfg(windows)]
/// The folder the shell itself uses, read from the registry. This is the
/// place a redirected desktop (OneDrive and the like) is written down.
fn shell_folder_from_registry(name: &str) -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    let value_name = match name {
        "desktop" => "Desktop",
        "documents" => "Personal",
        "downloads" => "{374DE290-123F-4565-9164-39C4925E467B}",
        "pictures" => "My Pictures",
        "music" => "My Music",
        "videos" => "My Video",
        _ => return None,
    };
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let raw = hkcu
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .ok()?
        .get_value::<String, _>(value_name)
        .ok()?;
    let expanded = raw.replace("%USERPROFILE%", &home_dir().to_string_lossy());
    let path = PathBuf::from(expanded);
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

#[cfg(windows)]
fn windows_known_folder(id: &(u32, u16, u16, [u8; 8])) -> Option<PathBuf> {
    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: isize, path: *mut *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoTaskMemFree(ptr: *mut std::ffi::c_void);
    }
    let guid = Guid { data1: id.0, data2: id.1, data3: id.2, data4: id.3 };
    let mut ptr: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(&guid, 0, 0, &mut ptr) };
    if hr != 0 || ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe { while *ptr.add(len) != 0 { len += 1; } }
    let text = unsafe { std::slice::from_raw_parts(ptr, len) };
    let path = PathBuf::from(String::from_utf16_lossy(text));
    unsafe { CoTaskMemFree(ptr.cast()) };
    Some(path)
}

pub fn home_dir() -> PathBuf {
    if let Ok(p) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(p);
        if p.exists() {
            return p;
        }
    }
    if let Ok(p) = std::env::var("HOME") {
        let p = PathBuf::from(p);
        if p.exists() {
            return p;
        }
    }
    drive_roots()
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Total size of a folder's contents, counted recursively.
pub fn folder_size(path: &Path, cancel: &dyn Fn() -> bool) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut guard = 0usize;
    while let Some(dir) = stack.pop() {
        if cancel() {
            break;
        }
        guard += 1;
        if guard > 200_000 {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for item in rd.flatten() {
            let Ok(meta) = fs::symlink_metadata(item.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(item.path());
            } else {
                total += meta.len();
            }
        }
    }
    total
}

// ---------------------------------------------------------- session folder

/// Shared configuration directory for all persisted state (bookmarks, theme,
/// toolbars, keybindings, operation log, remembered folders, search index).
///
/// * Windows: `%APPDATA%\\DirectoryFile`
/// * Linux / macOS: `$XDG_CONFIG_HOME/DirectoryFile`, defaulting to
///   `~/.config/DirectoryFile`
pub fn state_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty() && Path::new(v).is_absolute())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("DirectoryFile")
}

/// Each pane remembers its own folder, just like two Explorer windows. The
/// old single `last_dir.txt` is still read as a migration fallback so an
/// upgrade from v0.1.23 opens both panes where that version left off.
fn last_dir_file(pane: usize) -> PathBuf {
    state_dir().join(if pane == 0 {
        "last_dir_left.txt"
    } else {
        "last_dir_right.txt"
    })
}

fn legacy_last_dir_file() -> PathBuf {
    state_dir().join("last_dir.txt")
}

/// A remembered path counts only while it is still a real directory. A
/// removed USB drive or a deleted folder must not leave the app starting in
/// a path it cannot show.
fn usable_dir(path: &Path) -> Option<PathBuf> {
    if !path.is_dir() {
        return None;
    }
    // `canonicalize()` returns the `\\?\` form on Windows; keep the plain one
    // so that every path derived from it can be handed to the shell.
    Some(plain_path(
        &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
    ))
}

/// Read one session file. A blank or unreadable file is treated as "nothing
/// remembered", which sends that pane to the normal fallback.
fn read_dir_file(file: &Path) -> Option<PathBuf> {
    let s = fs::read_to_string(file).ok()?;
    let s = s.trim();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

/// The folders remembered for the two panes. Old releases stored a single
/// folder for both; until a pane has been written to its own file, keep
/// using that value so upgrading does not reset the layout.
fn saved_dirs() -> [Option<PathBuf>; 2] {
    saved_dirs_from_files(
        &last_dir_file(0),
        &last_dir_file(1),
        &legacy_last_dir_file(),
    )
}

fn saved_dirs_from_files(left: &Path, right: &Path, legacy: &Path) -> [Option<PathBuf>; 2] {
    let old = read_dir_file(legacy);
    [
        read_dir_file(left).or_else(|| old.clone()),
        read_dir_file(right).or_else(|| old),
    ]
}

/// The folders to open at start-up, one per pane. An explicit command-line
/// folder wins for both; otherwise each pane restores its own last folder;
/// if one is gone, that pane falls back to Downloads - never the bare
/// `C:\Users\<name>`.
pub fn start_dirs(cli: Option<PathBuf>) -> [PathBuf; 2] {
    start_dirs_from(saved_dirs(), cli)
}

fn start_dirs_from(saved: [Option<PathBuf>; 2], cli: Option<PathBuf>) -> [PathBuf; 2] {
    std::array::from_fn(|i| start_dir_from(saved[i].clone(), cli.clone()))
}

/// The same decision with the saved value supplied, so it can be tested
/// without touching the person's profile.
fn start_dir_from(saved: Option<PathBuf>, cli: Option<PathBuf>) -> PathBuf {
    if let Some(p) = cli {
        let p = if p.is_absolute() {
            p
        } else {
            std::env::current_dir().unwrap_or_default().join(p)
        };
        if p.is_dir() {
            return usable_dir(&p).unwrap_or(p);
        }
    }
    if let Some(p) = saved {
        if let Some(p) = usable_dir(&p) {
            return p;
        }
    }
    let downloads = known_folder("downloads");
    if downloads.is_dir() {
        usable_dir(&downloads).unwrap_or(downloads)
    } else {
        home_dir()
    }
}

/// Remember the folder one pane is looking at. Failures are ignored: a
/// read-only profile must not stop the file manager from working.
pub fn save_last_dir(pane: usize, path: &Path) {
    write_dir_to(path, &last_dir_file(pane));
}

/// The actual write, separated so the two-pane rule can be tested without
/// touching the real profile.
fn write_dir_to(path: &Path, file: &Path) {
    if !path.is_dir() {
        return;
    }
    if let Some(parent) = file.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    // canonicalize() on Windows prefixes paths with `\\?\`. Keep the file
    // readable (and copy-pasteable) by storing the plain path instead.
    let plain = path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let _ = fs::write(file, plain.as_bytes());
}

// ------------------------------------------------------------ quick access

/// How many recently visited folders the address-bar menu keeps. Explorer
/// shows a short "Frequent places" list, not a complete navigation log.
pub const MAX_RECENT_DIRS: usize = 8;

fn recent_dir_file() -> PathBuf {
    state_dir().join("recent_dirs.txt")
}

/// Compare folders the way Windows does: `\\?\` prefixes, trailing slashes
/// and letter case are not meaningful for "have we already seen this folder?".
fn folder_key(path: &Path) -> String {
    let s = pretty_path(path)
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

/// Read the file at `file`, dropping folders that no longer exist and
/// duplicates (the newest occurrence wins). Newest first, one per line.
fn read_recent_from(file: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(file) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let path = PathBuf::from(line);
        if !path.is_dir() || is_this_pc(&path) {
            continue;
        }
        if seen.insert(folder_key(&path)) {
            out.push(path);
        }
        if out.len() == MAX_RECENT_DIRS {
            break;
        }
    }
    out
}

/// The folders shown under "Quick access" in the address-bar drop-down.
pub fn recent_dirs() -> Vec<PathBuf> {
    read_recent_from(&recent_dir_file())
}

/// How many folders the navigation pane shows under "Quick access".
///
/// Explorer keeps this list short and stable: it is a snapshot taken when the
/// program starts, not a live log that reshuffles on every click. The full
/// recent list is still written to disk so the next launch can pick the last
/// folders visited.
pub const QUICK_ACCESS_COUNT: usize = 4;

/// The startup snapshot for the navigation pane: at most `QUICK_ACCESS_COUNT`
/// most-recently visited folders. Call this once when the app is created; the
/// returned list stays fixed for the whole session.
pub fn recent_snapshot() -> Vec<PathBuf> {
    let mut dirs = recent_dirs();
    dirs.truncate(QUICK_ACCESS_COUNT);
    dirs
}

/// Write `dirs` to `file`, newest first. Exposed for tests so the persistence
/// rules can be checked without touching the real profile.
fn write_recent_to(dirs: &[PathBuf], file: &Path) {
    if let Some(parent) = file.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let text = dirs
        .iter()
        .map(|p| {
            p.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .trim_end_matches('\\')
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let _ = fs::write(file, if text.is_empty() { text } else { text + "\n" }.as_bytes());
}

/// Move `path` to the front of the recent list. Revisiting a folder refreshes
/// its position; a deleted folder is already skipped by `read_recent_from`.
fn remember_dir_to(path: &Path, file: &Path) {
    if !path.is_dir() || is_this_pc(path) {
        return;
    }
    let mut dirs = read_recent_from(file);
    dirs.retain(|p| folder_key(p) != folder_key(path));
    dirs.insert(0, path.to_path_buf());
    dirs.truncate(MAX_RECENT_DIRS);
    write_recent_to(&dirs, file);
}

/// Called whenever the active pane settles on a new folder.
pub fn remember_dir(path: &Path) {
    remember_dir_to(path, &recent_dir_file());
}

/// Forget one folder: Explorer's "Remove from Quick access" on a navigation
/// tree entry. Writes the remaining list back so it stays gone next launch.
pub fn forget_dir(path: &Path) {
    forget_dir_to(path, &recent_dir_file());
}

fn forget_dir_to(path: &Path, file: &Path) {
    let mut dirs = read_recent_from(file);
    let before = dirs.len();
    dirs.retain(|p| folder_key(p) != folder_key(path));
    if dirs.len() != before {
        write_recent_to(&dirs, file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `\\?\` prefix makes every shell call fail silently, so no path that
    /// leaves the app may carry it.
    #[test]
    fn plain_path_removes_the_verbatim_prefix() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\Users\Me\a.txt")),
            PathBuf::from(r"C:\Users\Me\a.txt")
        );
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\server\share\a.txt")),
            PathBuf::from(r"\\server\share\a.txt")
        );
        // A path that is already plain is left alone.
        assert_eq!(
            plain_path(Path::new(r"C:\Users\Me\a.txt")),
            PathBuf::from(r"C:\Users\Me\a.txt")
        );
    }

    /// The entries of a folder must be plain, even when the folder itself
    /// was reached through a canonicalized path.
    #[test]
    fn listed_entries_never_carry_the_verbatim_prefix() {
        let dir = std::env::temp_dir().join("directory-file-plain-entries");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"a").unwrap();
        let canonical = fs::canonicalize(&dir).unwrap();
        let entries = list_dir(&canonical).unwrap();
        assert!(!entries.is_empty());
        for e in &entries {
            assert!(
                !e.path.to_string_lossy().starts_with(r"\\?\"),
                "entry path must be plain: {:?}",
                e.path
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_folder_is_restored() {
        let dir = std::env::temp_dir().join("directory-file-last-folder");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let picked = start_dir_from(Some(dir.clone()), None);
        assert_eq!(picked, plain_path(&fs::canonicalize(&dir).unwrap()));
        assert!(
            !picked.to_string_lossy().starts_with(r"\\?\"),
            "the folder we open must be a plain path the shell understands"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn both_panes_restore_their_own_last_folder() {
        let left = std::env::temp_dir().join("directory-file-pane-left");
        let right = std::env::temp_dir().join("directory-file-pane-right");
        for dir in [&left, &right] {
            let _ = fs::remove_dir_all(dir);
            fs::create_dir_all(dir).unwrap();
        }
        let picked = start_dirs_from([Some(left.clone()), Some(right.clone())], None);
        assert_eq!(picked[0], plain_path(&fs::canonicalize(&left).unwrap()));
        assert_eq!(picked[1], plain_path(&fs::canonicalize(&right).unwrap()));
        assert_ne!(picked[0], picked[1], "the panes must not share a folder");
        let _ = fs::remove_dir_all(&left);
        let _ = fs::remove_dir_all(&right);
    }

    #[test]
    fn a_vanished_folder_only_sends_its_own_pane_to_downloads() {
        let gone = std::env::temp_dir().join("directory-file-pane-gone-4c19");
        let right = std::env::temp_dir().join("directory-file-pane-alive-4c19");
        let _ = fs::remove_dir_all(&gone);
        let _ = fs::remove_dir_all(&right);
        fs::create_dir_all(&right).unwrap();
        let picked = start_dirs_from([Some(gone), Some(right.clone())], None);
        let downloads = known_folder("downloads");
        let expected = if downloads.is_dir() {
            plain_path(&fs::canonicalize(&downloads).unwrap_or(downloads))
        } else {
            home_dir()
        };
        assert_eq!(picked[0], expected);
        assert_eq!(picked[1], plain_path(&fs::canonicalize(&right).unwrap()));
        let _ = fs::remove_dir_all(&right);
    }

    #[test]
    fn command_line_folder_wins_for_both_panes() {
        let cli = std::env::temp_dir().join("directory-file-cli-both-panes");
        let saved = std::env::temp_dir().join("directory-file-saved-left-pane");
        let _ = fs::remove_dir_all(&cli);
        let _ = fs::remove_dir_all(&saved);
        fs::create_dir_all(&cli).unwrap();
        fs::create_dir_all(&saved).unwrap();
        let picked = start_dirs_from([Some(saved.clone()), None], Some(cli.clone()));
        for path in picked {
            assert_eq!(path, plain_path(&fs::canonicalize(&cli).unwrap()));
        }
        let _ = fs::remove_dir_all(&cli);
        let _ = fs::remove_dir_all(&saved);
    }

    #[test]
    fn the_two_panes_write_separate_session_files() {
        let dir = std::env::temp_dir().join("directory-file-two-session-files");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let left = dir.join("left");
        let right = dir.join("right");
        fs::create_dir_all(&left).unwrap();
        fs::create_dir_all(&right).unwrap();
        let left_file = dir.join("last_dir_left.txt");
        let right_file = dir.join("last_dir_right.txt");
        write_dir_to(&left, &left_file);
        write_dir_to(&right, &right_file);
        assert_eq!(read_dir_file(&left_file), Some(left));
        assert_eq!(read_dir_file(&right_file), Some(right));
        assert_ne!(read_dir_file(&left_file), read_dir_file(&right_file));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_old_single_folder_is_used_until_each_pane_has_its_own() {
        let dir = std::env::temp_dir().join("directory-file-migrating-session");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old");
        let right = dir.join("right");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&right).unwrap();
        let left_file = dir.join("last_dir_left.txt");
        let right_file = dir.join("last_dir_right.txt");
        let legacy = dir.join("last_dir.txt");
        write_dir_to(&old, &legacy);

        let saved = saved_dirs_from_files(&left_file, &right_file, &legacy);
        assert_eq!(saved, [Some(old.clone()), Some(old.clone())]);

        // Once the right pane moves, only its value changes; the left pane
        // still falls back to the old file until it moves as well.
        write_dir_to(&right, &right_file);
        let saved = saved_dirs_from_files(&left_file, &right_file, &legacy);
        assert_eq!(saved, [Some(old), Some(right)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn missing_folder_falls_back_to_downloads_not_the_profile() {
        let gone = std::env::temp_dir().join("directory-file-no-such-folder-7f3a");
        let _ = fs::remove_dir_all(&gone);
        let picked = start_dir_from(Some(gone), None);
        let downloads = known_folder("downloads");
        if downloads.is_dir() {
            assert_eq!(
                picked,
                plain_path(&fs::canonicalize(&downloads).unwrap_or(downloads))
            );
        } else {
            assert!(picked.is_dir());
        }
        assert_ne!(picked, home_dir(), "must not start in the bare user folder");
    }

    #[test]
    fn command_line_folder_wins_over_saved_one() {
        let cli = std::env::temp_dir().join("directory-file-cli-folder");
        let saved = std::env::temp_dir().join("directory-file-saved-folder");
        let _ = fs::remove_dir_all(&cli);
        let _ = fs::remove_dir_all(&saved);
        fs::create_dir_all(&cli).unwrap();
        fs::create_dir_all(&saved).unwrap();
        let picked = start_dir_from(Some(saved.clone()), Some(cli.clone()));
        assert_eq!(picked, plain_path(&fs::canonicalize(&cli).unwrap()));
        let _ = fs::remove_dir_all(&cli);
        let _ = fs::remove_dir_all(&saved);
    }

    #[test]
    fn quick_access_is_a_virtual_root_not_a_real_folder() {
        let quick = PathBuf::from(QUICK_ACCESS);
        assert!(is_quick_access(&quick));
        assert!(!is_recycle_bin(&quick));
        assert!(!is_quick_access(Path::new(RECYCLE_BIN)));
        assert!(!is_quick_access(&std::env::temp_dir()));
        // A colon cannot appear in a Windows file name, so it can never
        // collide with the directory a person actually opened.
        assert!(!quick.exists());
    }

    #[test]
    fn recent_dirs_are_newest_first_and_revisiting_moves_them_up() {
        let root = std::env::temp_dir().join("directory-file-recent-order");
        let file = std::env::temp_dir().join("directory-file-recent-order.txt");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
        fs::create_dir_all(&root).unwrap();
        let a = root.join("a");
        let b = root.join("b");
        let c = root.join("c");
        for p in [&a, &b, &c] {
            fs::create_dir(p).unwrap();
        }
        remember_dir_to(&a, &file);
        remember_dir_to(&b, &file);
        remember_dir_to(&c, &file);
        remember_dir_to(&a, &file);
        let got = read_recent_from(&file);
        assert_eq!(got, vec![a.clone(), c.clone(), b.clone()]);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn recent_dirs_are_capped_and_deleted_folders_disappear() {
        let root = std::env::temp_dir().join("directory-file-recent-cap");
        let file = std::env::temp_dir().join("directory-file-recent-cap.txt");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
        fs::create_dir_all(&root).unwrap();
        for i in 0..MAX_RECENT_DIRS + 3 {
            let p = root.join(format!("d{i}"));
            fs::create_dir(&p).unwrap();
            remember_dir_to(&p, &file);
        }
        let got = read_recent_from(&file);
        assert_eq!(got.len(), MAX_RECENT_DIRS);
        assert_eq!(got[0], root.join(format!("d{}", MAX_RECENT_DIRS + 2)));
        let gone = got.last().unwrap().clone();
        fs::remove_dir(&gone).unwrap();
        assert!(!read_recent_from(&file).contains(&gone));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
    }

    /// The navigation pane shows at most four folders, and a snapshot is a
    /// copy of the newest ones - trimming must never touch the full history.
    #[test]
    fn quick_access_snapshot_is_capped_at_four() {
        let root = std::env::temp_dir().join("directory-file-snapshot-cap");
        let file = std::env::temp_dir().join("directory-file-snapshot-cap.txt");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
        fs::create_dir_all(&root).unwrap();
        for i in 0..6 {
            let p = root.join(format!("d{i}"));
            fs::create_dir(&p).unwrap();
            remember_dir_to(&p, &file);
        }
        let full = read_recent_from(&file);
        let mut snap = full.clone();
        snap.truncate(QUICK_ACCESS_COUNT);
        assert_eq!(QUICK_ACCESS_COUNT, 4);
        assert_eq!(snap.len(), 4);
        assert_eq!(snap[0], root.join("d5"));
        assert_eq!(full.len(), 6, "history must stay intact");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&file);
    }

    /// The tree's "桌面" entry has to open the desktop, not the user folder.
    /// A scrambled FOLDERID GUID made the shell call fail, and the folder
    /// fell back to the profile directory.
    #[cfg(windows)]
    #[test]
    fn the_known_folders_are_not_the_user_profile() {
        let home = home_dir();
        for (name, label) in [
            ("desktop", "desktop"),
            ("documents", "documents"),
            ("downloads", "downloads"),
            ("pictures", "pictures"),
        ] {
            let folder = known_folder(name);
            assert!(folder.exists(), "the {label} folder has to exist");
            assert_ne!(
                folder, home,
                "the {label} folder must not be the user profile folder"
            );
        }
    }

    fn entry(name: &str, is_dir: bool, size: u64) -> Entry {
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default();
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            is_dir,
            size,
            modified: None,
            ext,
            hidden: false,
            system: false,
            is_link: false,
        }
    }

    fn names(entries: &[Entry]) -> Vec<String> {
        entries.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn numbers_compare_by_value_not_by_text() {
        assert_eq!(natural_cmp("img2.txt", "img10.txt"), Ordering::Less);
        assert_eq!(natural_cmp("img10.txt", "img2.txt"), Ordering::Greater);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        // Case must not matter for the first character.
        assert_eq!(natural_cmp("Beta", "alpha"), Ordering::Greater);
    }

    #[test]
    fn sorting_by_name_honours_direction() {
        let mut v = vec![
            entry("b.txt", false, 3),
            entry("a.txt", false, 1),
            entry("c.txt", false, 2),
        ];
        let rules = SortRules {
            key: SortKey::Name,
            reverse: false,
            folders_first: true,
            numeric: true,
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v), vec!["a.txt", "b.txt", "c.txt"]);

        let rules = SortRules {
            reverse: true,
            ..rules
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v), vec!["c.txt", "b.txt", "a.txt"]);
    }

    #[test]
    fn folders_stay_on_top_even_when_reversed() {
        let mut v = vec![
            entry("b.txt", false, 3),
            entry("zzz", true, 0),
            entry("a.txt", false, 1),
        ];
        let rules = SortRules {
            key: SortKey::Name,
            reverse: true,
            folders_first: true,
            numeric: true,
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v)[0], "zzz");

        // With the option off, the folder sorts like any other row.
        let rules = SortRules {
            folders_first: false,
            ..rules
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v)[0], "zzz"); // "zzz" is last by name, so reversed it is first
    }

    #[test]
    fn sorting_by_size_puts_smallest_first() {
        let mut v = vec![
            entry("big.bin", false, 900),
            entry("small.bin", false, 9),
            entry("mid.bin", false, 90),
        ];
        let rules = SortRules {
            key: SortKey::Size,
            reverse: false,
            folders_first: true,
            numeric: true,
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v), vec!["small.bin", "mid.bin", "big.bin"]);
    }

    #[test]
    fn sizes_use_base_1024_and_a_thousands_separator() {
        assert!(format_size_auto(1536).contains("KB"));
        assert!(format_size_auto(1024 * 1024).contains("MB"));
        assert!(format_size_auto(3 * 1024 * 1024 * 1024).contains("GB"));
        assert!(format_size_auto(512).contains("byte"));
        assert_eq!(format_size(1234), "1,234");
        assert_eq!(format_size(7), "7");
    }

    #[test]
    fn file_types_are_described_not_named() {
        assert_eq!(type_for_ext("pdf"), "PDF Document");
        assert_eq!(type_for_ext("png"), "Image");
        assert_eq!(type_for_ext(""), "File");
    }

    #[test]
    fn quick_filter_words_all_have_to_match() {
        assert!(matches_filter("report.txt", ""));
        assert!(matches_filter("report.txt", "rep"));
        assert!(matches_filter("report.txt", "REPORT"));
        assert!(matches_filter("report.txt", "report txt"));
        assert!(!matches_filter("report.txt", "report xyz"));
        assert!(matches_filter("report.txt", "*.txt"));
        assert!(!matches_filter("report.txt", "*.png"));
        assert!(matches_filter("report.txt", "*port*"));
        assert!(matches_filter("report.txt", "re?ort*"));
    }

    #[test]
    fn hidden_names_start_with_a_dot_elsewhere() {
        // The attribute walk needs a real file, so this only proves the rule shape:
        // a dot name is hidden even when the attribute says otherwise.
        assert!(!metadata_hidden_str("notes.txt", false));
        assert!(metadata_hidden_str(".notes.txt", false));
        assert!(metadata_hidden_str("notes.txt", true));
    }

    #[test]
    fn os_metadata_files_are_known_system_names() {
        // Even with no hidden/system attribute, known OS metadata is detected.
        for name in [
            "desktop.ini", "Desktop.ini", "DESKTOP.INI",
            "Thumbs.db", "thumbs.db", "ehthumbs.db", "ehthumbs_vista.db", "IconCache.db",
            ".DS_Store", ".ds_store", ".Spotlight-V100", ".Trashes", ".fseventsd",
        ] {
            assert!(is_system_metadata_name(name), "{name} should be system metadata");
        }
        // Ordinary user files are not.
        for name in ["notes.txt", "thumbnail.png", "mydesktop.ini.txt", "thumbs.db.bak", "folder.gif"] {
            assert!(!is_system_metadata_name(name), "{name} should stay visible");
            assert!(!metadata_hidden_str(name, false), "{name} should stay visible");
        }
    }

    #[test]
    fn chinese_names_filter_and_sort_by_number() {
        // A quick filter must match Chinese words, several words at once, and
        // wildcards mixed with them.
        assert!(matches_filter("季度报告 2024.txt", "报告"));
        assert!(matches_filter("季度报告 2024.txt", "报告 2024"));
        assert!(matches_filter("季度报告 2024.txt", "*报告*"));
        assert!(!matches_filter("季度报告.txt", "年报"));

        // Numbers inside Chinese names still sort by value, not by text.
        let mut v = vec![
            entry("第10章.txt", false, 1),
            entry("第2章.txt", false, 1),
            entry("附录.txt", false, 1),
        ];
        let rules = SortRules {
            key: SortKey::Name,
            reverse: false,
            folders_first: true,
            numeric: true,
        };
        sort_entries(&mut v, &rules);
        assert_eq!(names(&v), vec!["第2章.txt", "第10章.txt", "附录.txt"]);
    }

    #[test]
    fn chinese_names_survive_a_real_folder() {
        // The file system layer must give the name back unchanged, in the same
        // characters it went in as.
        let dir = std::env::temp_dir().join("filepilot 中文测试");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("文件夹 一")).expect("create test folder");
        std::fs::write(dir.join("报告 第1章.txt"), b"x").expect("write test file");

        let list = list_dir(&dir).expect("list the test folder");
        let found: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert!(found.contains(&"文件夹 一"), "folder name was {found:?}");
        assert!(found.contains(&"报告 第1章.txt"), "file name was {found:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

