//! Native Directory File tools ported from MultiTool Office Next:
//! ordered batch renaming, audio tag editing/stripping and recursive search.
//!
//! The rename and audio format engines are the same rule/format implementations
//! used by MultiTool; this module only replaces the React/Tauri front end with
//! egui windows and removes the database/authorisation layers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;

use crate::lang;
use crate::model::{format_size_auto, format_time, pretty_path};
use crate::rename_engine::{
    self, apply_chain, group_key_for, RuleContext, RuleItem, RenameRule,
};

use crate::lang::bi;
use egui::Vec2;

/// Keep tool windows inside the actual monitor work area. Design sizes are
/// upper bounds, not minimum requirements: on a small laptop the same tools
/// shrink and their individual content areas scroll.
pub fn dialog_size(ctx: &egui::Context, design: [f32; 2], min: [f32; 2]) -> (Vec2, Vec2, egui::Rect) {
    let screen = ctx.screen_rect();
    let margin = 18.0;
    let available = egui::Rect::from_min_max(
        screen.min + Vec2::splat(margin),
        screen.max - Vec2::splat(margin),
    );
    let max_size = available.size();
    let default = Vec2::new(
        design[0].min(max_size.x).max(320.0),
        design[1].min(max_size.y).max(240.0),
    );
    let minimum = Vec2::new(
        min[0].min(max_size.x).min(default.x).max(280.0),
        min[1].min(max_size.y).min(default.y).max(210.0),
    );
    (default, minimum, available)
}

/// Opaque frame for tool/dialog windows so translucent themes never let the
/// main window's content bleed through.
pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::window(&ctx.style()).fill(crate::theme::current().bg_window.to_opaque())
}

pub fn constrain_window<'w>(
    window: egui::Window<'w>,
    ctx: &egui::Context,
    default: Vec2,
    minimum: Vec2,
    available: egui::Rect,
) -> egui::Window<'w> {
    window
        .frame(dialog_frame(ctx))
        .default_size(default)
        .min_size(minimum)
        .max_size(available.size())
        .scroll([false, true])
        .constrain(true)
        .constrain_to(available)
        .default_pos(available.center() - default * 0.5)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| pretty_path(path))
}

fn path_key(path: &Path) -> String {
    pretty_path(path).replace('/', "\\").to_lowercase()
}

fn ext_with_dot(path: &Path) -> String {
    path.extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default()
}

/// Run a zenity / kdialog / osascript picker and return the chosen path(s).
#[cfg(not(windows))]
fn unix_picker(program: &str, args: &[&str]) -> Option<Vec<PathBuf>> {
    let output = std::process::Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let separator = if program == "zenity" { '|' } else { '\n' };
    let paths: Vec<PathBuf> = text
        .split(separator)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() { None } else { Some(paths) }
}

#[cfg(not(windows))]
fn file_filter_args(filter_name: &str, filter_ext: &str) -> String {
    let patterns: Vec<String> = filter_ext
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| if s == "*" { "*".to_string() } else { format!("*.{}", s.trim_start_matches("*.")) })
        .collect();
    format!("{filter_name} | {}", patterns.join(" "))
}

/// 调用 Windows 原生打开/保存文件对话框（comdlg32），返回选中的路径。
/// Linux/BSD 用 zenity / kdialog，macOS 用 osascript。
pub fn pick_native_file(
    save: bool,
    title: &str,
    filter_name: &str,
    filter_ext: &str,
    default_name: &str,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[repr(C)]
        struct OpenFileNameW {
            l_struct_size: u32,
            hwnd_owner: *mut c_void,
            h_instance: *mut c_void,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: isize,
            lpfn_hook: usize,
            lpstr_template_name: *const u16,
            pv_reserved: *mut c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }
        #[link(name = "comdlg32")]
        extern "system" {
            fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
            fn GetSaveFileNameW(ofn: *mut OpenFileNameW) -> i32;
        }
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let title_w = wide(title);
        let exts: Vec<String> = filter_ext
            .split(|c| c == ',' || c == ';')
            .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let patterns = if exts.is_empty() {
            "*.*".to_string()
        } else {
            exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
        };
        let filter = format!("{filter_name} ({patterns})\0{patterns}\0All files (*.*)\0*.*\0\0");
        let filter_w: Vec<u16> = filter.encode_utf16().collect();
        let def_ext_w = wide(exts.first().map(|s| s.as_str()).unwrap_or(""));
        let mut file_buf = vec![0u16; 32768];
        for (i, ch) in default_name.encode_utf16().enumerate() {
            if i + 1 >= file_buf.len() {
                break;
            }
            file_buf[i] = ch;
        }
        let mut ofn: OpenFileNameW = unsafe { std::mem::zeroed() };
        ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.lpstr_filter = filter_w.as_ptr();
        ofn.n_filter_index = 1;
        ofn.lpstr_file = file_buf.as_mut_ptr();
        ofn.n_max_file = file_buf.len() as u32;
        ofn.lpstr_title = title_w.as_ptr();
        ofn.lpstr_def_ext = def_ext_w.as_ptr();
        // OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | (打开: FILEMUSTEXIST / 保存: OVERWRITEPROMPT|HIDEREADONLY)
        let base = 0x0008_0000u32 | 0x0000_0800u32 | 0x0000_0008u32;
        ofn.flags = base
            | if save {
                0x0000_0002u32 | 0x0000_0004u32
            } else {
                0x0000_1000u32
            };
        let ok = unsafe {
            if save {
                GetSaveFileNameW(&mut ofn)
            } else {
                GetOpenFileNameW(&mut ofn)
            }
        };
        if ok == 0 {
            return None;
        }
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let text = String::from_utf16_lossy(&file_buf[..len]);
        let text = text.trim();
        if text.is_empty() {
            None
        } else {
            Some(PathBuf::from(text))
        }
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        {
            let mut script = if save {
                format!("POSIX path of (choose file name with prompt \"{title}\"")
            } else {
                format!("POSIX path of (choose file with prompt \"{title}\"")
            };
            if !save && filter_ext != "*" {
                let types: Vec<String> = filter_ext
                    .split(',')
                    .filter(|s| !s.is_empty() && *s != "*")
                    .map(|s| format!("\"{}\"", s.trim()))
                    .collect();
                script.push_str(&format!(" of type {{{}}}", types.join(",")));
            }
            if save && !default_name.is_empty() {
                script.push_str(&format!(" default name \"{default_name}\""));
            }
            script.push(')');
            return unix_picker("osascript", &["-e", &script])
                .and_then(|mut v| v.pop());
        }
        #[cfg(not(target_os = "macos"))]
        {
            let filter = file_filter_args(filter_name, filter_ext);
            if let Some(paths) = unix_picker(
                "zenity",
                &[
                    "--file-selection",
                    &format!("--title={title}"),
                    &format!("--file-filter={filter}"),
                    &format!("--filename={default_name}"),
                    if save { "--save" } else { "--multiple" },
                ],
            ) {
                return paths.into_iter().next();
            }
            let mode = if save { "--getsavefilename" } else { "--getopenfilename" };
            let dialog = format!("{title} | {filter}");
            unix_picker("kdialog", &[mode, &dialog, default_name])
                .and_then(|mut v| v.pop())
        }
    }
}

/// Windows 多选文件对话框（OFN_ALLOWMULTISELECT）。
pub fn pick_native_files(title: &str, filter_name: &str, filter_ext: &str) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[repr(C)]
        struct OpenFileNameW {
            l_struct_size: u32,
            hwnd_owner: *mut c_void,
            h_instance: *mut c_void,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: isize,
            lpfn_hook: usize,
            lpstr_template_name: *const u16,
            pv_reserved: *mut c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }
        #[link(name = "comdlg32")]
        extern "system" {
            fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
        }
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let title_w = wide(title);
        let exts: Vec<String> = filter_ext
            .split(|c| c == ',' || c == ';')
            .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let patterns = if exts.is_empty() {
            "*.*".to_string()
        } else {
            exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
        };
        let filter = format!("{filter_name} ({patterns})\0{patterns}\0All files (*.*)\0*.*\0\0");
        let filter_w: Vec<u16> = filter.encode_utf16().collect();
        let def_ext_w = wide(exts.first().map(|s| s.as_str()).unwrap_or(""));
        let mut file_buf = vec![0u16; 65536];
        let mut ofn: OpenFileNameW = unsafe { std::mem::zeroed() };
        ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.lpstr_filter = filter_w.as_ptr();
        ofn.n_filter_index = 1;
        ofn.lpstr_file = file_buf.as_mut_ptr();
        ofn.n_max_file = file_buf.len() as u32;
        ofn.lpstr_title = title_w.as_ptr();
        ofn.lpstr_def_ext = def_ext_w.as_ptr();
        ofn.flags = 0x0008_0000u32 | 0x0000_0800u32 | 0x0000_0008u32 | 0x0000_1000u32 | 0x0000_0200u32;
        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return Vec::new();
        }
        let total = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
        if total == 0 {
            return Vec::new();
        }
        let first = String::from_utf16_lossy(&file_buf[..total]);
        // 多选时缓冲区格式：目录\0文件1\0文件2\0\0；单选时只有完整路径。
        let next_start = total + 1;
        if next_start >= file_buf.len() || file_buf[next_start] == 0 {
            return vec![PathBuf::from(first)];
        }
        let dir = PathBuf::from(first);
        let mut out = Vec::new();
        let mut pos = next_start;
        while pos < file_buf.len() {
            let Some(rel) = file_buf[pos..].iter().position(|&c| c == 0) else { break };
            if rel == 0 {
                break;
            }
            let name = String::from_utf16_lossy(&file_buf[pos..pos + rel]);
            out.push(dir.join(name));
            pos += rel + 1;
        }
        out
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        {
            let script = format!("POSIX path of (choose file with prompt \"{title}\" multiple selections allowed true)");
            unix_picker("osascript", &["-e", &script]).unwrap_or_default()
        }
        #[cfg(not(target_os = "macos"))]
        {
            let filter = file_filter_args(filter_name, filter_ext);
            unix_picker(
                "zenity",
                &["--file-selection", &format!("--title={title}"), &format!("--file-filter={filter}"), "--multiple"],
            )
            .or_else(|| {
                unix_picker("kdialog", &["--getopenfilename", &title, &filter, "--multiple"])
            })
            .unwrap_or_default()
        }
    }
}

/// Windows 选择文件夹对话框（SHBrowseForFolderW）。
pub fn pick_native_folder(title: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[repr(C)]
        struct BrowseInfoW {
            hwnd_owner: *mut c_void,
            pidl_root: *mut c_void,
            psz_display_name: *mut u16,
            lpsz_title: *const u16,
            ul_flags: u32,
            lpfn: usize,
            l_param: isize,
            i_image: i32,
        }
        #[link(name = "shell32")]
        extern "system" {
            fn SHBrowseForFolderW(bi: *mut BrowseInfoW) -> *mut c_void;
            fn SHGetPathFromIDListW(pidl: *mut c_void, path: *mut u16) -> i32;
        }
        #[link(name = "ole32")]
        extern "system" {
            fn CoTaskMemFree(pv: *mut c_void);
        }
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let mut bi: BrowseInfoW = unsafe { std::mem::zeroed() };
        bi.lpsz_title = title_w.as_ptr();
        bi.ul_flags = 0x0001 | 0x0010 | 0x0040; // RETURNONLYFSDIRS | EDITBOX | NEWDIALOGSTYLE
        let pidl = unsafe { SHBrowseForFolderW(&mut bi) };
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 32768];
        let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
        unsafe { CoTaskMemFree(pidl) };
        if ok == 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 {
            None
        } else {
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
        }
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        {
            let script = format!("POSIX path of (choose folder with prompt \"{title}\")");
            unix_picker("osascript", &["-e", &script]).and_then(|mut v| v.pop())
        }
        #[cfg(not(target_os = "macos"))]
        {
            unix_picker("zenity", &["--file-selection", "--directory", &format!("--title={title}")])
                .or_else(|| unix_picker("kdialog", &["--getexistingdirectory", &title]))
                .and_then(|mut v| v.pop())
        }
    }
}

// ===========================================================================
// Batch rename
// ===========================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RuleKind {
    Insert,
    Delete,
    Remove,
    Replace,
    Reorder,
    Extension,
    Clear,
    Case,
    Sequence,
    Randomize,
    Pad,
    Cleanup,
    Transliterate,
    DateFormat,
    Regex,
    Script,
    UserInput,
    Mapping,
}

impl RuleKind {
    pub const ALL: [RuleKind; 18] = [
        Self::Insert,
        Self::Delete,
        Self::Remove,
        Self::Replace,
        Self::Reorder,
        Self::Extension,
        Self::Clear,
        Self::Case,
        Self::Sequence,
        Self::Randomize,
        Self::Pad,
        Self::Cleanup,
        Self::Transliterate,
        Self::DateFormat,
        Self::Regex,
        Self::Script,
        Self::UserInput,
        Self::Mapping,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Insert => bi("插入", "Insert"),
            Self::Delete => bi("删除区间", "Delete range"),
            Self::Remove => bi("移除", "Remove"),
            Self::Replace => bi("替换", "Replace"),
            Self::Reorder => bi("重排分段", "Reorder"),
            Self::Extension => bi("扩展名", "Extension"),
            Self::Clear => bi("清除字符", "Clear"),
            Self::Case => bi("大小写", "Case"),
            Self::Sequence => bi("序列化", "Sequence"),
            Self::Randomize => bi("随机化", "Randomize"),
            Self::Pad => bi("填充", "Pad"),
            Self::Cleanup => bi("清理", "Cleanup"),
            Self::Transliterate => bi("音译", "Transliterate"),
            Self::DateFormat => bi("日期", "Date format"),
            Self::Regex => bi("正则替换", "Regex"),
            Self::Script => bi("模板", "Template"),
            Self::UserInput => bi("逐个输入", "User input"),
            Self::Mapping => bi("映射表", "Mapping"),
        }
    }

    /// 规则选择窗口里显示的一句话说明，风格参考 ReNamer 的 Add Rule 对话框。
    fn description(self) -> &'static str {
        match self {
            Self::Insert => bi(
                "在名称开头、结尾或指定位置插入文字。示例：IMG → IMG_2024",
                "Insert text at the start, end or a given position. e.g. IMG → IMG_2024",
            ),
            Self::Delete => bi(
                "删除两个标记之间的内容；开始留空=从开头，结束留空=到结尾。示例：[草稿]书名 → 书名",
                "Delete text between two markers; blank start = from beginning, blank end = to end.",
            ),
            Self::Remove => bi(
                "删除所有匹配的文字，可区分大小写或全字匹配。示例：广告_歌曲 → 歌曲",
                "Remove every matching part, optionally case-sensitive or whole-word.",
            ),
            Self::Replace => bi(
                "把找到的文字替换成新内容，支持正则和 {变量}。示例：旧名 → 新名",
                "Replace found text with new text; regex and {variables} supported.",
            ),
            Self::Reorder => bi(
                "按分隔符拆开后用模板重新排列。示例：姓-名 → $2 $1",
                "Split by a separator and reorder with a template, e.g. $2 $1.",
            ),
            Self::Extension => bi(
                "更改、删除或切换文件扩展名。示例：a.txt → a.md",
                "Change, remove or toggle file extensions. e.g. a.txt → a.md",
            ),
            Self::Clear => bi(
                "清除指定类别的字符（字母、数字、符号、括号等）。示例：a1b2 → ab",
                "Strip selected character classes (letters, digits, symbols, brackets...).",
            ),
            Self::Case => bi(
                "转换大小写：全大写、全小写、首字母大写、驼峰等。",
                "Convert letter case: UPPER, lower, Title Case, camelCase...",
            ),
            Self::Sequence => bi(
                "添加递增序号，可按扩展名、日期或目录分组。示例：a.jpg → 001 - a.jpg",
                "Add an incrementing number, optionally grouped by extension/date/folder.",
            ),
            Self::Randomize => bi(
                "生成固定长度的随机字符（预览与执行结果一致）。",
                "Add a fixed-length random token; preview and result match.",
            ),
            Self::Pad => bi(
                "把名称或其中的数字补到指定长度。示例：1.jpg → 001.jpg",
                "Pad the whole name or number segments to a given length.",
            ),
            Self::Cleanup => bi(
                "一键清理：去括号内容、去空格、去 emoji、空格转下划线等。",
                "One-click cleanup: bracket contents, spaces, emoji, underscores...",
            ),
            Self::Transliterate => bi(
                "把中文/日文/韩文转成拼音或罗马字。示例：中文 → zhong-wen",
                "Transliterate Chinese/Japanese/Korean into Pinyin or Romaji.",
            ),
            Self::DateFormat => bi(
                "按修改/创建/访问日期生成日期文本。示例：%Y-%m-%d → 2024-05-01",
                "Add a date from file timestamps, e.g. %Y-%m-%d → 2024-05-01",
            ),
            Self::Regex => bi(
                "用正则表达式做高级查找替换，支持 $1 捕获组。",
                "Advanced find & replace with regular expressions and $1 groups.",
            ),
            Self::Script => bi(
                "用模板和变量拼出新名称，如 {index:3}_{upper(stem)}。",
                "Build new names with a template, e.g. {index:3}_{upper(stem)}.",
            ),
            Self::UserInput => bi(
                "每行输入一个新名称，按预览顺序逐个替换。",
                "One new name per line, applied to files in preview order.",
            ),
            Self::Mapping => bi(
                "提供“原词 → 新词”对照表批量替换。",
                "Batch-replace with a list of old → new word pairs.",
            ),
        }
    }
}

pub fn default_rule(kind: RuleKind) -> RenameRule {
    use rename_engine::*;
    match kind {
        RuleKind::Insert => RenameRule::Insert(InsertRule {
            text: String::new(),
            position: "prefix".into(),
            at: 1,
            before_text: String::new(),
            after_text: String::new(),
            scope: "stem".into(),
        }),
        RuleKind::Delete => RenameRule::Delete(DeleteRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Remove => RenameRule::Remove(RemoveRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Replace => RenameRule::Replace(ReplaceRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Reorder => RenameRule::Reorder(ReorderRule {
            separator: " ".into(),
            template: "$1 $2".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Extension => RenameRule::Extension(ExtensionRule {
            action: "change".into(),
            value: String::new(),
        }),
        RuleKind::Clear => RenameRule::Clear(ClearRule {
            unicode_range: "10000-10FFFF".into(),
            position: "anywhere".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Case => RenameRule::Case(CaseRule {
            mode: "lower".into(),
            scope: "stem".into(),
        }),
        RuleKind::Sequence => RenameRule::Sequence(SequenceRule {
            start: 1,
            step: 1,
            digits: 3,
            position: "prefix".into(),
            separator: " - ".into(),
            group_by: String::new(),
            ..Default::default()
        }),
        RuleKind::Randomize => RenameRule::Randomize(RandomRule {
            length: 6,
            charset: "alnum".into(),
            position: "suffix".into(),
            ..Default::default()
        }),
        RuleKind::Pad => RenameRule::Pad(PadRule {
            length: 3,
            fill: "0".into(),
            mode: "left".into(),
            target: "whole".into(),
            ..Default::default()
        }),
        RuleKind::Cleanup => {
            RenameRule::Cleanup(CleanupRule { scope: "stem".into(), ..Default::default() })
        }
        RuleKind::Transliterate => RenameRule::Transliterate(TransliterateRule {
            mode: "pinyin".into(),
            separator: "-".into(),
            scope: "stem".into(),
        }),
        RuleKind::DateFormat => RenameRule::DateFormat(DateFormatRule {
            pattern: "%Y-%m-%d".into(),
            source: "modified".into(),
            position: "prefix".into(),
            scope: "stem".into(),
        }),
        RuleKind::Regex => RenameRule::Regex(RegexRule {
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Script => RenameRule::Script(ScriptRule {
            code: "{index} - {stem}".into(),
            scope: "stem".into(),
        }),
        RuleKind::UserInput => RenameRule::UserInput(UserInputRule::default()),
        RuleKind::Mapping => RenameRule::Mapping(MappingRule {
            scope: "stem".into(),
            ..Default::default()
        }),
    }
}

#[derive(Clone, Debug)]
struct BatchItem {
    path: PathBuf,
    original: String,
    proposed: String,
    status: &'static str,
    message: String,
    is_dir: bool,
    /// 内嵌媒体标签（供「效果示例」使用，避免每帧重新读盘）。
    meta: Vec<(String, String)>,
}

#[derive(Clone)]
struct RenameOptions {
    allow_extension_change: bool,
    include_directories: bool,
    skip_invalid: bool,
}

impl Default for RenameOptions {
    fn default() -> Self {
        Self {
            allow_extension_change: false,
            include_directories: false,
            skip_invalid: true,
        }
    }
}

const RENAME_EXPAND_LIMIT: usize = 20_000;

fn expand_rename_paths(roots: &[PathBuf], include_contents: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for root in roots {
        if seen.insert(path_key(root)) {
            out.push(root.clone());
        }
    }
    if !include_contents {
        return out;
    }
    let mut stack: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(dir) = stack.pop() {
        if out.len() >= RENAME_EXPAND_LIMIT {
            break;
        }
        if !visited.insert(path_key(&dir)) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let hidden = entry
                .metadata()
                .map(|m| crate::model::metadata_hidden_from_meta(&name, &m))
                .unwrap_or_else(|_| crate::model::metadata_hidden_str(&name, false));
            if hidden {
                continue;
            }
            if seen.insert(path_key(&path)) {
                out.push(path.clone());
            }
            if ft.is_dir() {
                stack.push(path);
            }
        }
    }
    out
}

pub struct RenameDialog {
    roots: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    rules: Vec<RuleItem>,
    active: usize,
    options: RenameOptions,
    include_folder_contents: bool,
    items: Vec<BatchItem>,
    dirty: bool,
    message: String,
    undo: Vec<(PathBuf, PathBuf)>,
    presets: Vec<crate::rename_presets::NamedPreset>,
    preset_name: String,
    preset_choice: usize,
    preset_msg: String,
    /// 预览里隐藏「名称未变化」的项目（默认隐藏，只关注会被改名的项）。
    hide_unchanged: bool,
    preview_filter: String,
    /// 正在拖动排序的规则下标。
    drag_from: Option<usize>,
    /// 内嵌标签缓存：编辑规则打字时只重新套用规则，不重复读盘。
    meta_cache: HashMap<PathBuf, Vec<(String, String)>>,
    /// 「添加/编辑规则」对话框（ReNamer 风格）：打开的规则类型 + 正在编辑的草稿。
    rule_dialog_kind: Option<RuleKind>,
    rule_dialog_rule: RenameRule,
    rule_dialog_editing: Option<usize>,
    /// 用户拖动文件列表排序后，保留 `paths` 里的自定义顺序不再按名称排序。
    order_locked: bool,
    /// 正在拖动排序的文件路径。
    file_drag: Option<PathBuf>,
}

impl RenameDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut roots = paths;
        roots.sort_by(|a, b| file_name(a).to_lowercase().cmp(&file_name(b).to_lowercase()));
        roots.dedup_by(|a, b| path_key(a) == path_key(b));
        let paths = expand_rename_paths(&roots, true);
        Self {
            roots,
            paths,
            rules: Vec::new(),
            active: 0,
            options: RenameOptions::default(),
            include_folder_contents: true,
            items: Vec::new(),
            dirty: true,
            message: String::new(),
            undo: Vec::new(),
            presets: crate::rename_presets::load(),
            preset_name: String::new(),
            preset_choice: 0,
            preset_msg: String::new(),
            // ReNamer 默认显示全部文件（包括名称暂时没变化的），否则刚添加文件、
            // 还没添加规则时列表会一片空白，看起来像文件没加进来。
            hide_unchanged: false,
            preview_filter: String::new(),
            drag_from: None,
            meta_cache: HashMap::new(),
            rule_dialog_kind: None,
            rule_dialog_rule: default_rule(RuleKind::Insert),
            rule_dialog_editing: None,
            order_locked: false,
            file_drag: None,
        }
    }

    fn open_rule_dialog(&mut self, kind: RuleKind) {
        if self.rule_dialog_kind.is_some() {
            return;
        }
        self.rule_dialog_kind = Some(kind);
        self.rule_dialog_rule = default_rule(kind);
        self.rule_dialog_editing = None;
    }

    fn edit_active_rule(&mut self) {
        let Some(item) = self.rules.get(self.active) else { return };
        self.rule_dialog_kind = Some(rule_kind(&item.rule));
        self.rule_dialog_rule = item.rule.clone();
        self.rule_dialog_editing = Some(self.active);
    }

    fn move_rule(&mut self, from: usize, to: usize) {
        if from == to || from >= self.rules.len() || to >= self.rules.len() {
            return;
        }
        let item = self.rules.remove(from);
        self.rules.insert(to, item);
        self.active = to;
        self.dirty = true;
    }

    /// 往批量列表追加文件或文件夹（去重，保持已有列表顺序）。
    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let mut added = false;
        for path in paths {
            if path.as_os_str().is_empty() {
                continue;
            }
            if !self.roots.iter().any(|p| path_key(p) == path_key(&path)) {
                self.roots.push(path);
                added = true;
            }
        }
        if added {
            self.paths = expand_rename_paths(&self.roots, self.include_folder_contents);
            self.dirty = true;
            self.message = format!(
                "{} {} {}",
                bi("已添加，共", "Added; total"),
                self.paths.len(),
                bi("项", "items")
            );
        }
    }

    /// 文件列表里拖拽排序：把 from 移到 to 的位置，并锁定自定义顺序。
    fn move_preview_path(&mut self, from: &Path, to: &Path) {
        if from == to || from.as_os_str().is_empty() || to.as_os_str().is_empty() {
            return;
        }
        let Some(from_idx) = self.paths.iter().position(|p| p == from) else { return };
        let Some(to_idx) = self.paths.iter().position(|p| p == to) else { return };
        let item = self.paths.remove(from_idx);
        let insert_at = to_idx.min(self.paths.len());
        self.paths.insert(insert_at, item);
        self.order_locked = true;
        self.dirty = true;
    }

    fn sample_items(&self) -> Vec<(PathBuf, String, Vec<(String, String)>)> {
        if self.items.is_empty() {
            vec![
                (PathBuf::from("示例文件.txt"), "示例文件.txt".to_string(), Vec::new()),
                (PathBuf::from("第二份文件.txt"), "第二份文件.txt".to_string(), Vec::new()),
            ]
        } else {
            self.items
                .iter()
                .take(2)
                .map(|it| (it.path.clone(), it.original.clone(), it.meta.clone()))
                .collect()
        }
    }

    fn examples_for_rule(&self, rule: &RenameRule) -> Vec<(String, String, bool)> {
        let samples = self.sample_items();
        compute_rule_examples(rule, &samples)
    }

    fn current_preset_data(&self) -> crate::rename_presets::PresetData {
        crate::rename_presets::PresetData {
            rules: self.rules.clone(),
            allow_extension_change: self.options.allow_extension_change,
            include_directories: self.options.include_directories,
            skip_invalid: self.options.skip_invalid,
            include_folder_contents: self.include_folder_contents,
        }
    }

    fn apply_preset_data(&mut self, data: crate::rename_presets::PresetData) {
        self.rules = if data.rules.is_empty() {
            vec![RuleItem { enabled: true, rule: default_rule(RuleKind::Replace) }]
        } else {
            data.rules
        };
        self.options.allow_extension_change = data.allow_extension_change;
        self.options.include_directories = data.include_directories;
        self.options.skip_invalid = data.skip_invalid;
        let contents_changed = self.include_folder_contents != data.include_folder_contents;
        self.include_folder_contents = data.include_folder_contents;
        self.active = 0;
        self.drag_from = None;
        if contents_changed {
            self.rebuild_paths();
        }
        self.dirty = true;
    }

    fn rebuild_paths(&mut self) {
        self.paths = expand_rename_paths(&self.roots, self.include_folder_contents);
        self.order_locked = false;
        self.dirty = true;
    }

    fn refresh_preview(&mut self) {
        self.items = plan_rename_cached(
            &self.paths,
            &self.rules,
            &self.options,
            &mut self.meta_cache,
            self.order_locked,
        );
        self.dirty = false;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        if self.dirty {
            self.refresh_preview();
        }
        let mut open = true;
        let modal_open = self.rule_dialog_kind.is_some();
        let (default, minimum, available) = dialog_size(ctx, [1180.0, 780.0], [820.0, 560.0]);
        constrain_window(
            egui::Window::new(bi("批量重命名 - ReNamer 风格", "Batch Rename - ReNamer style"))
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            // 添加/编辑规则窗口打开时，主窗口临时禁用（模态），
            // 避免再次点到后面的「添加规则」或其它按钮。
            ui.set_enabled(!modal_open);
            let full = ui.max_rect();
            let header_h = 104.0;
            let footer_h = 42.0;
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - footer_h),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), header_h));
            let body_top = header_rect.bottom() + 2.0;
            let body_bottom = footer_rect.top() - 2.0;
            let body_h = (body_bottom - body_top).max(180.0);
            let rules_h = (body_h * 0.34).clamp(110.0, 250.0);
            let rules_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), body_top),
                egui::pos2(full.right(), body_top + rules_h),
            );
            let files_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), rules_rect.bottom() + 5.0),
                egui::pos2(full.right(), body_bottom),
            );
            ui.allocate_ui_at_rect(header_rect, |ui| self.draw_top(ui, out));
            ui.allocate_ui_at_rect(rules_rect, |ui| self.draw_rules_pane(ui));
            ui.allocate_ui_at_rect(files_rect, |ui| self.draw_files_pane(ui));
            ui.allocate_ui_at_rect(footer_rect, |ui| self.draw_footer(ui, out));
        });
        if !open {
            out.close = true;
        }
        self.draw_rule_dialog(ctx);
    }

    fn draw_top(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        let p = crate::theme::current();
        let mut add_files = false;
        let mut add_folder = false;
        let mut clear_files = false;
        let mut close_req = false;
        let mut apply_builtin: Option<usize> = None;
        let mut load_preset: Option<usize> = None;
        let mut delete_preset: Option<usize> = None;
        let mut import_rnp = false;
        let mut export_rnp = false;
        let mut save_preset = false;
        let mut options_changed = false;
        let mut include_contents_changed = false;

        // 菜单栏（对应 ReNamer 的 文件 / 预设 / 设置 / 帮助）
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.menu_button(bi("文件", "File"), |ui| {
                if ui.button(bi("添加文件…", "Add files...")).clicked() {
                    add_files = true;
                    ui.close_menu();
                }
                if ui.button(bi("添加文件夹…", "Add folder...")).clicked() {
                    add_folder = true;
                    ui.close_menu();
                }
                if ui.button(bi("清空文件列表", "Clear files")).clicked() {
                    clear_files = true;
                    ui.close_menu();
                }
                ui.separator();
                if ui.button(bi("关闭", "Close")).clicked() {
                    close_req = true;
                    ui.close_menu();
                }
            });
            ui.menu_button(bi("预设", "Presets"), |ui| {
                ui.label(
                    egui::RichText::new(bi("常用模板", "Built-in templates"))
                        .strong()
                        .small(),
                );
                let builtins = crate::rename_presets::builtin_presets();
                for (i, preset) in builtins.iter().enumerate() {
                    if ui.button(preset.name.as_str()).clicked() {
                        apply_builtin = Some(i);
                        ui.close_menu();
                    }
                }
                ui.separator();
                if !self.presets.is_empty() {
                    ui.label(
                        egui::RichText::new(bi("已保存方案", "Saved presets"))
                            .strong()
                            .small(),
                    );
                    for (i, preset) in self.presets.iter().enumerate() {
                        if ui.button(preset.name.as_str()).clicked() {
                            load_preset = Some(i);
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                }
                if ui
                    .button(bi("导入方案 (.rnp)…", "Import preset (.rnp)..."))
                    .clicked()
                {
                    import_rnp = true;
                    ui.close_menu();
                }
                if ui
                    .button(bi("导出当前方案 (.rnp)…", "Export preset (.rnp)..."))
                    .clicked()
                {
                    export_rnp = true;
                    ui.close_menu();
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(bi("保存当前规则为新方案", "Save current rules as preset"))
                        .small(),
                );
                ui.horizontal(|ui| {
                    let id = ui.next_auto_id();
                    crate::text_menu::singleline(ui, id, &mut self.preset_name, |e| {
                        e.hint_text(bi("方案名称", "Preset name"))
                            .desired_width(130.0)
                    });
                    if ui.button(bi("保存", "Save")).clicked() {
                        save_preset = true;
                        ui.close_menu();
                    }
                });
            });
            ui.menu_button(bi("设置", "Options"), |ui| {
                if ui
                    .checkbox(
                        &mut self.options.allow_extension_change,
                        bi("允许修改扩展名", "Allow extension changes"),
                    )
                    .changed()
                {
                    options_changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.options.include_directories,
                        bi("包含文件夹", "Include folders"),
                    )
                    .changed()
                {
                    options_changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.include_folder_contents,
                        bi("列出文件夹里的文件", "Include files in folders"),
                    )
                    .on_hover_text(bi(
                        "选中文件夹时递归列出其中的文件；关闭则只处理所选项目本身",
                        "List files inside selected folders recursively",
                    ))
                    .changed()
                {
                    include_contents_changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.options.skip_invalid,
                        bi("跳过问题项（否则整批停止）", "Skip invalid items"),
                    )
                    .changed()
                {
                    options_changed = true;
                }
                ui.separator();
                let _ = ui.checkbox(
                    &mut self.hide_unchanged,
                    bi("隐藏未变化的文件", "Hide unchanged files"),
                );
            });
            ui.menu_button(bi("帮助", "Help"), |ui| {
                ui.label(bi(
                    "1. 点击「＋ 添加规则」选择规则类型并配置参数\n2. 规则从上到下依次执行，可拖动 # 排序\n3. 下方实时预览，可拖动 ≡ 调整文件顺序\n4. 点击「重命名」执行，可随时撤销上次批量改名",
                    "1. Click + Add rule, pick a type and configure it\n2. Rules run top to bottom; drag # to reorder\n3. Live preview below; drag ≡ to reorder files\n4. Click Rename to apply; Undo restores the last batch",
                ));
            });
        });
        ui.add_space(2.0);
        // 主工具栏（ReNamer：添加文件 / 添加文件夹 / 预览 / 重命名）
        ui.horizontal_wrapped(|ui| {
            if ui.button(format!("＋ {}", bi("添加文件", "Add files"))).clicked() {
                add_files = true;
            }
            if ui
                .button(format!("＋ {}", bi("添加文件夹", "Add folder")))
                .clicked()
            {
                add_folder = true;
            }
            if ui
                .button(bi("预览", "Preview"))
                .on_hover_text(bi("重新计算下方预览", "Reload the preview"))
                .clicked()
            {
                self.dirty = true;
            }
            let ok_count = self.items.iter().filter(|i| i.status == "ok").count();
            let rename_btn = egui::Button::new(
                egui::RichText::new(format!("{} ({})", bi("重命名", "Rename"), ok_count))
                    .strong()
                    .color(egui::Color32::WHITE),
            )
            .fill(p.accent);
            if ui.add_enabled(ok_count > 0, rename_btn).clicked() {
                self.apply(out);
            }
            if ui
                .add_enabled(!self.undo.is_empty(), egui::Button::new(bi("撤销", "Undo")))
                .clicked()
            {
                self.undo_last(out);
            }
            ui.separator();
            ui.label(egui::RichText::new(bi("方案：", "Preset:")).strong());
            if self.presets.is_empty() {
                ui.label(
                    egui::RichText::new(bi("（无已保存方案）", "(none saved)"))
                        .weak()
                        .small(),
                );
            } else {
                let names: Vec<String> = self.presets.iter().map(|p| p.name.clone()).collect();
                let current = self.preset_choice.min(names.len() - 1);
                let mut chosen = current;
                egui::ComboBox::from_id_salt("rename_preset")
                    .selected_text(&names[current])
                    .width(160.0)
                    .show_index(ui, &mut chosen, names.len(), |i| names[i].clone());
                self.preset_choice = chosen;
                if ui.button(bi("加载", "Load")).clicked() {
                    load_preset = Some(chosen);
                }
                if ui
                    .small_button("✕")
                    .on_hover_text(bi("删除此方案", "Delete preset"))
                    .clicked()
                {
                    delete_preset = Some(chosen);
                }
            }
            if !self.preset_msg.is_empty() {
                ui.label(egui::RichText::new(&self.preset_msg).weak().small());
            }
        });
        ui.add_space(2.0);
        // 规则工具栏（对应 ReNamer 的 添加 / 移除 / 上移 / 下移）
        ui.horizontal_wrapped(|ui| {
            let has_rules = !self.rules.is_empty();
            if ui
                .button(format!("＋ {}", bi("添加规则", "Add rule")))
                .on_hover_text(bi("打开「添加规则」窗口", "Open the Add Rule window"))
                .clicked()
            {
                self.open_rule_dialog(RuleKind::Insert);
            }
            if ui
                .add_enabled(
                    has_rules && self.active < self.rules.len(),
                    egui::Button::new(bi("编辑规则", "Edit rule")),
                )
                .clicked()
            {
                self.edit_active_rule();
            }
            if ui
                .add_enabled(
                    has_rules && self.active < self.rules.len(),
                    egui::Button::new(bi("移除", "Remove")),
                )
                .clicked()
            {
                self.rules.remove(self.active);
                self.active = self.active.min(self.rules.len().saturating_sub(1));
                self.dirty = true;
            }
            if ui
                .add_enabled(
                    self.active > 0 && self.active < self.rules.len(),
                    egui::Button::new(bi("上移", "Up")),
                )
                .clicked()
            {
                let i = self.active;
                self.move_rule(i, i - 1);
            }
            if ui
                .add_enabled(
                    self.active + 1 < self.rules.len(),
                    egui::Button::new(bi("下移", "Down")),
                )
                .clicked()
            {
                let i = self.active;
                self.move_rule(i, i + 1);
            }
            if ui
                .add_enabled(
                    has_rules && self.active < self.rules.len(),
                    egui::Button::new(bi("复制", "Duplicate")),
                )
                .clicked()
            {
                let idx = self.active.min(self.rules.len().saturating_sub(1));
                if let Some(item) = self.rules.get(idx).cloned() {
                    let at = idx + 1;
                    self.rules.insert(at, item);
                    self.active = at;
                    self.dirty = true;
                }
            }
            if ui
                .add_enabled(has_rules, egui::Button::new(bi("清空", "Clear")))
                .clicked()
            {
                self.rules.clear();
                self.active = 0;
                self.dirty = true;
            }
            ui.separator();
            ui.menu_button(bi("常用模板 ▾", "Templates ▾"), |ui| {
                let presets = crate::rename_presets::builtin_presets();
                for (i, preset) in presets.iter().enumerate() {
                    if ui.button(preset.name.as_str()).clicked() {
                        apply_builtin = Some(i);
                        ui.close_menu();
                    }
                }
            });
        });

        // 延迟处理菜单动作，避免闭包里同时可变借用 self
        if add_files {
            let files = pick_native_files(
                bi("添加文件", "Add files"),
                bi("所有文件", "All files"),
                "*",
            );
            self.add_paths(files);
        }
        if add_folder {
            if let Some(folder) = pick_native_folder(bi("添加文件夹", "Add folder")) {
                self.add_paths(vec![folder]);
            }
        }
        if clear_files {
            self.roots.clear();
            self.paths.clear();
            self.order_locked = false;
            self.dirty = true;
        }
        if close_req {
            out.close = true;
        }
        if include_contents_changed {
            self.rebuild_paths();
        } else if options_changed {
            self.dirty = true;
        }
        if let Some(i) = apply_builtin {
            let presets = crate::rename_presets::builtin_presets();
            if let Some(p) = presets.get(i) {
                self.apply_preset_data(p.data.clone());
                self.message = format!("{}：{}", bi("已套用模板", "Template loaded"), p.name);
            }
        }
        if let Some(i) = load_preset {
            if let Some(p) = self.presets.get(i) {
                self.apply_preset_data(p.data.clone());
                self.preset_msg = bi("已加载方案", "Preset loaded").to_string();
            }
        }
        if let Some(i) = delete_preset {
            if i < self.presets.len() {
                self.presets.remove(i);
                crate::rename_presets::save(&self.presets);
                self.preset_choice = self.preset_choice.saturating_sub(1);
                self.preset_msg = bi("已删除", "Deleted").to_string();
            }
        }
        if save_preset {
            let name = if self.preset_name.trim().is_empty() {
                bi("未命名方案", "Untitled preset").to_string()
            } else {
                self.preset_name.trim().to_string()
            };
            let data = self.current_preset_data();
            crate::rename_presets::upsert(
                &mut self.presets,
                crate::rename_presets::NamedPreset { name: name.clone(), data },
            );
            crate::rename_presets::save(&self.presets);
            self.preset_choice = self.presets.iter().position(|p| p.name == name).unwrap_or(0);
            self.preset_msg = bi("已保存", "Saved").to_string();
        }
        if import_rnp {
            if let Some(path) = pick_native_file(
                false,
                bi("导入改名方案 (.rnp)", "Import rename preset (.rnp)"),
                bi("ReNamer 方案", "ReNamer preset"),
                "rnp",
                "",
            ) {
                match crate::rename_presets::load_rnp_file(&path) {
                    Ok(mut preset) => {
                        if preset.name.trim().is_empty() || preset.name == "导入的方案" {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                preset.name = stem.to_string();
                            }
                        }
                        let data = preset.data.clone();
                        let name = preset.name.clone();
                        crate::rename_presets::upsert(&mut self.presets, preset);
                        crate::rename_presets::save(&self.presets);
                        self.preset_choice = self.presets.iter().position(|p| p.name == name).unwrap_or(0);
                        self.preset_name = name.clone();
                        self.apply_preset_data(data);
                        self.preset_msg = format!("{}：{}", bi("已导入方案", "Imported preset"), name);
                    }
                    Err(e) => self.preset_msg = e,
                }
            }
        }
        if export_rnp {
            let default_name = if self.preset_name.trim().is_empty() {
                "rename-scheme.rnp".to_string()
            } else {
                format!("{}.rnp", self.preset_name.trim())
            };
            if let Some(mut path) = pick_native_file(
                true,
                bi("导出改名方案 (.rnp)", "Export rename preset (.rnp)"),
                bi("ReNamer 方案", "ReNamer preset"),
                "rnp",
                &default_name,
            ) {
                if path.extension().map(|e| !e.eq_ignore_ascii_case("rnp")).unwrap_or(true) {
                    path.set_extension("rnp");
                }
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| bi("未命名方案", "Untitled preset").to_string());
                let preset = crate::rename_presets::NamedPreset {
                    name: name.clone(),
                    data: self.current_preset_data(),
                };
                match crate::rename_presets::save_rnp_file(&path, &preset) {
                    Ok(()) => {
                        self.preset_name = name;
                        self.preset_msg = format!(
                            "{}：{}",
                            bi("已导出方案", "Exported preset"),
                            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                        );
                    }
                    Err(e) => self.preset_msg = e,
                }
            }
        }
    }

    fn draw_rules_pane(&mut self, ui: &mut egui::Ui) {
        let p = crate::theme::current();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let full_w = ui.available_width();
            let (hdr, _) = ui.allocate_exact_size(Vec2::new(full_w, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(hdr, 0.0, p.header_bg);
            let font = egui::FontId::proportional(12.0);
            ui.painter().text(egui::pos2(hdr.left() + 20.0, hdr.center().y), egui::Align2::CENTER_CENTER, "#", font.clone(), p.text_dim);
            ui.painter().text(egui::pos2(hdr.left() + 48.0, hdr.center().y), egui::Align2::LEFT_CENTER, bi("规则", "Rule"), font.clone(), p.text_dim);
            ui.painter().text(egui::pos2(hdr.left() + 224.0, hdr.center().y), egui::Align2::LEFT_CENTER, bi("说明", "Description"), font, p.text_dim);
            ui.separator();
            if self.rules.is_empty() {
                let h = (ui.available_height() - 8.0).max(60.0);
                let (area, _) = ui.allocate_exact_size(Vec2::new(full_w, h), egui::Sense::hover());
                let resp = ui.interact(area, ui.id().with("add_first_rule"), egui::Sense::click());
                let ink = if resp.hovered() { p.accent } else { p.text_dim };
                ui.painter().text(
                    area.center(),
                    egui::Align2::CENTER_CENTER,
                    bi("点击此处来添加规则", "Click here to add a rule"),
                    egui::FontId::proportional(17.0),
                    ink,
                );
                if resp.clicked() {
                    self.open_rule_dialog(RuleKind::Insert);
                }
                return;
            }
            let mut toggle: Option<(usize, bool)> = None;
            let mut select: Option<usize> = None;
            let mut edit_req: Option<usize> = None;
            let mut drag_from = self.drag_from;
            let released = ui.input(|i| i.pointer.any_released());
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let mut drop_target: Option<usize> = None;
            egui::ScrollArea::vertical()
                .id_salt("rename_rule_list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_h = 26.0;
                    for i in 0..self.rules.len() {
                        let kind = rule_kind(&self.rules[i].rule);
                        let summary = rule_summary(&self.rules[i].rule);
                        let enabled = self.rules[i].enabled;
                        let active = i == self.active;
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), egui::Sense::hover());
                        let is_drop = drag_from.is_some() && pointer.map(|pos| rect.contains(pos)).unwrap_or(false);
                        if is_drop {
                            drop_target = Some(i);
                        }
                        let hovered = ui.rect_contains_pointer(rect);
                        let bg = if is_drop {
                            p.accent_soft
                        } else if active {
                            p.sel_inactive
                        } else if hovered {
                            p.hover_alt
                        } else {
                            p.row_alt
                        };
                        ui.painter().rect_filled(rect, 0.0, bg);
                        if active {
                            ui.painter().rect_stroke(
                                rect,
                                0.0,
                                egui::Stroke::new(1.0_f32, p.field_border_hover),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .id_salt(("rename_rule_row", i))
                                .max_rect(rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            |ui| {
                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                let num = ui
                                    .add_sized(
                                        [36.0, row_h - 2.0],
                                        egui::Label::new(
                                            egui::RichText::new(format!("{} ≡", i + 1))
                                                .small()
                                                .color(if active { p.accent } else { p.text_dim }),
                                        )
                                        .sense(egui::Sense::click_and_drag()),
                                    )
                                    .on_hover_text(bi(
                                        "拖动调整规则顺序；双击编辑",
                                        "Drag to reorder; double-click to edit",
                                    ));
                                if num.clicked() {
                                    select = Some(i);
                                }
                                if num.double_clicked() {
                                    select = Some(i);
                                    edit_req = Some(i);
                                }
                                if num.drag_started() {
                                    drag_from = Some(i);
                                }
                                let mut en = enabled;
                                if ui
                                    .add_sized(
                                        [22.0, row_h - 2.0],
                                        egui::Checkbox::new(&mut en, ""),
                                    )
                                    .on_hover_text(bi("启用/停用规则", "Enable/disable"))
                                    .changed()
                                {
                                    toggle = Some((i, en));
                                }
                                let title = ui
                                    .add_sized(
                                        [130.0, row_h - 2.0],
                                        egui::Label::new(
                                            egui::RichText::new(kind.label())
                                                .color(if enabled {
                                                    if active { p.accent } else { p.text }
                                                } else {
                                                    p.text_muted
                                                })
                                                .strong(),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    );
                                if title.clicked() {
                                    select = Some(i);
                                }
                                if title.double_clicked() {
                                    select = Some(i);
                                    edit_req = Some(i);
                                }
                                let sw = (ui.available_width() - 6.0).max(60.0);
                                let desc = ui
                                    .add_sized(
                                        [sw, row_h - 2.0],
                                        egui::Label::new(
                                            egui::RichText::new(&summary)
                                                .small()
                                                .color(if enabled { p.text_dim } else { p.text_muted }),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    )
                                    .on_hover_text(&summary);
                                if desc.clicked() {
                                    select = Some(i);
                                }
                                if desc.double_clicked() {
                                    select = Some(i);
                                    edit_req = Some(i);
                                }
                            },
                        );
                    }
                });
            if let Some((i, en)) = toggle {
                if let Some(item) = self.rules.get_mut(i) {
                    item.enabled = en;
                    self.dirty = true;
                }
            }
            if let Some(i) = select {
                self.active = i;
            }
            if let Some(i) = edit_req {
                self.active = i;
                self.edit_active_rule();
                self.drag_from = None;
                return;
            }
            if drag_from.is_some() {
                if released {
                    if let (Some(from), Some(to)) = (drag_from, drop_target) {
                        self.move_rule(from, to);
                    }
                    self.drag_from = None;
                } else {
                    self.drag_from = drag_from;
                }
            }
        });
    }

    fn draw_files_pane(&mut self, ui: &mut egui::Ui) {
        let p = crate::theme::current();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let ok_count = self.items.iter().filter(|i| i.status == "ok").count();
            let err_count = self.items.iter().filter(|i| i.status == "error").count();
            let skipped_count = self.items.len().saturating_sub(ok_count + err_count);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(bi("文件", "Files")).strong());
                ui.separator();
                ui.label(bi("筛选器:", "Filter:"));
                let id = ui.next_auto_id();
                crate::text_menu::singleline(ui, id, &mut self.preview_filter, |e| {
                    e.hint_text(bi("按名称筛选…", "Filter names…"))
                        .desired_width(140.0)
                });
                ui.checkbox(&mut self.hide_unchanged, bi("隐藏未变化", "Hide unchanged"));
                ui.label(
                    egui::RichText::new(bi(
                        &format!(
                            "可改名 {} · 未变化 {} · 问题 {}",
                            ok_count, skipped_count, err_count
                        ),
                        &format!(
                            "{} ready · {} unchanged · {} errors",
                            ok_count, skipped_count, err_count
                        ),
                    ))
                    .small()
                    .color(p.text_dim),
                );
                ui.label(
                    egui::RichText::new(bi(
                        "· 拖动 ≡ 调整文件顺序",
                        "· drag ≡ to reorder files",
                    ))
                    .small()
                    .weak(),
                );
            });
            let full_w = ui.available_width();
            let handle_w = 22.0;
            let status_w = 38.0;
            let (hdr, _) = ui.allocate_exact_size(Vec2::new(full_w, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(hdr, 0.0, p.header_bg);
            let hy = hdr.center().y;
            let font = egui::FontId::proportional(12.0);
            let mut hx = hdr.left() + 4.0;
            hx += handle_w;
            ui.painter().text(egui::pos2(hx + 4.0, hy), egui::Align2::LEFT_CENTER, bi("状态", "Status"), font.clone(), p.text_dim);
            hx += status_w;
            let name_w = ((full_w - handle_w - status_w) * 0.36).max(110.0);
            ui.painter().text(egui::pos2(hx + 4.0, hy), egui::Align2::LEFT_CENTER, bi("名称", "Name"), font.clone(), p.text_dim);
            hx += name_w;
            let new_w = ((full_w - handle_w - status_w) * 0.36).max(110.0);
            ui.painter().text(egui::pos2(hx + 4.0, hy), egui::Align2::LEFT_CENTER, bi("新名称", "New name"), font.clone(), p.text_dim);
            hx += new_w;
            ui.painter().text(egui::pos2(hx + 4.0, hy), egui::Align2::LEFT_CENTER, bi("错误信息", "Error"), font, p.text_dim);
            ui.separator();
            let filter = self.preview_filter.trim().to_lowercase();
            let visible: Vec<usize> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    if self.hide_unchanged && it.status == "skipped" {
                        return false;
                    }
                    if !filter.is_empty()
                        && !it.original.to_lowercase().contains(&filter)
                        && !it.proposed.to_lowercase().contains(&filter)
                    {
                        return false;
                    }
                    true
                })
                .map(|(i, _)| i)
                .collect();
            if visible.is_empty() {
                let h = (ui.available_height() - 8.0).max(50.0);
                let (area, _) = ui.allocate_exact_size(Vec2::new(full_w, h), egui::Sense::hover());
                let text = if self.items.is_empty() {
                    bi(
                        "拖拽文件到此处，或点击上方「添加文件 / 添加文件夹」",
                        "Drop files here, or use Add files / Add folder above",
                    )
                } else if ok_count == 0 && err_count == 0 {
                    if self.hide_unchanged {
                        bi(
                            "已勾选「隐藏未变化」：取消勾选可查看全部文件，或点击「添加规则」开始改名",
                            "Hide unchanged is checked – uncheck it to see every file, or add a rule to start renaming",
                        )
                    } else {
                        bi(
                            "所有名称都没有变化：点击「添加规则」开始指定改名方式",
                            "Names are unchanged – add a rule to start renaming",
                        )
                    }
                } else {
                    bi("当前筛选条件下没有文件", "No files match the current filter")
                };
                ui.painter().text(
                    area.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(16.0),
                    p.text_dim,
                );
                return;
            }
            let row_h = 24.0;
            let mut drag_start: Option<PathBuf> = None;
            let mut drop_path: Option<PathBuf> = None;
            let mut file_drag = self.file_drag.clone();
            let released = ui.input(|i| i.pointer.any_released());
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let old_spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing.y = 0.0;
            let scroll_h = (ui.available_height() - 4.0).max(50.0);
            egui::ScrollArea::vertical()
                .id_salt("rename_preview")
                .auto_shrink([false, false])
                .max_height(scroll_h)
                .show_rows(ui, row_h, visible.len(), |ui, range| {
                    let mut row_top = ui.max_rect().top();
                    let x0 = ui.max_rect().left();
                    let row_w = ui.available_width().min(full_w).max(200.0);
                    let hw = handle_w;
                    let sw = status_w;
                    let nw = ((row_w - hw - sw) * 0.36).max(100.0);
                    let nw2 = ((row_w - hw - sw) * 0.36).max(100.0);
                    let ew = (row_w - hw - sw - nw - nw2).max(50.0);
                    for line in range {
                        let item = &self.items[visible[line]];
                        let row_rect = egui::Rect::from_min_max(
                            egui::pos2(x0, row_top),
                            egui::pos2(x0 + row_w, row_top + row_h),
                        );
                        row_top += row_h;
                        let drop_hover = file_drag.is_some()
                            && pointer.map(|pos| row_rect.contains(pos)).unwrap_or(false);
                        if drop_hover {
                            drop_path = Some(item.path.clone());
                            ui.painter().rect_filled(row_rect, 0.0, p.accent_soft);
                        } else if line % 2 == 1 {
                            ui.painter().rect_filled(row_rect, 0.0, p.row_alt);
                        }
                        let (old_job, new_job, status_txt, status_color, err_txt) = match item.status {
                            "ok" => {
                                let (a, b) = diff_jobs(&item.original, &item.proposed);
                                (a, b, "✓", diff_add_color(), String::new())
                            }
                            "error" => (
                                plain_job(&item.original, p.text),
                                plain_job(&item.proposed, p.text_muted),
                                "✗",
                                p.error,
                                item.message.clone(),
                            ),
                            _ => (
                                plain_job(&item.original, p.text_muted),
                                plain_job(&item.proposed, p.text_muted),
                                "–",
                                p.text_muted,
                                String::new(),
                            ),
                        };
                        let path_text = pretty_path(&item.path);
                        ui.push_id(("rename_file_row", visible[line]), |ui| {
                            ui.allocate_ui_at_rect(row_rect, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                                    let handle = ui
                                        .add_sized(
                                            [hw, row_h],
                                            egui::Label::new(
                                                egui::RichText::new("≡").color(p.text_muted),
                                            )
                                            .sense(egui::Sense::drag()),
                                        )
                                        .on_hover_text(bi(
                                            "拖动调整文件顺序（会影响序号/逐个输入）",
                                            "Drag to reorder files (affects sequence/user input)",
                                        ));
                                    if handle.drag_started() {
                                        drag_start = Some(item.path.clone());
                                    }
                                    ui.add_sized(
                                        [sw, row_h],
                                        egui::Label::new(
                                            egui::RichText::new(status_txt).color(status_color),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&item.message);
                                    ui.add_sized([nw, row_h], egui::Label::new(old_job).truncate())
                                        .on_hover_text(&path_text);
                                    ui.add_sized([nw2, row_h], egui::Label::new(new_job).truncate())
                                        .on_hover_text(&path_text);
                                    ui.add_sized(
                                        [ew, row_h],
                                        egui::Label::new(
                                            egui::RichText::new(&err_txt).small().color(p.error),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&err_txt);
                                });
                            });
                        });
                    }
                });
            ui.spacing_mut().item_spacing = old_spacing;
            if let Some(from) = drag_start {
                file_drag = Some(from);
            }
            if file_drag.is_some() {
                if released {
                    if let (Some(from), Some(to)) = (file_drag.clone(), drop_path) {
                        self.move_preview_path(&from, &to);
                    }
                    self.file_drag = None;
                } else {
                    self.file_drag = file_drag;
                }
            }
        });
    }

    fn draw_footer(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        let p = crate::theme::current();
        let ok_count = self.items.iter().filter(|i| i.status == "ok").count();
        let err_count = self.items.iter().filter(|i| i.status == "error").count();
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(bi("关闭", "Close")).clicked() {
                out.close = true;
            }
            let rename_btn = egui::Button::new(
                egui::RichText::new(format!("{} ({})", bi("重命名", "Rename"), ok_count))
                    .strong()
                    .color(egui::Color32::WHITE),
            )
            .fill(p.accent)
            .min_size(Vec2::new(120.0, 30.0));
            if ui.add_enabled(ok_count > 0, rename_btn).clicked() {
                self.apply(out);
            }
            if ui
                .add_enabled(
                    !self.undo.is_empty(),
                    egui::Button::new(bi("撤销上次改名", "Undo last batch")),
                )
                .clicked()
            {
                self.undo_last(out);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let status = format!(
                    "{} {} · {} {} · {} {}",
                    self.items.len(),
                    bi("个文件", "files"),
                    ok_count,
                    bi("可改名", "ready"),
                    err_count,
                    bi("个问题", "errors")
                );
                ui.label(egui::RichText::new(status).small().color(p.text_dim));
                if !self.message.is_empty() {
                    ui.separator();
                    ui.add(egui::Label::new(egui::RichText::new(&self.message).color(p.text_dim)).truncate());
                }
            });
        });
    }

    fn draw_rule_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut kind) = self.rule_dialog_kind else { return };
        let p = crate::theme::current();
        let editing = self.rule_dialog_editing;
        let mut window_open = true;
        let mut close_clicked = false;
        let mut confirm = false;
        let examples = self.examples_for_rule(&self.rule_dialog_rule);
        egui::Window::new(if editing.is_some() {
            bi("编辑规则", "Edit Rule")
        } else {
            bi("添加规则", "Add Rule")
        })
        .open(&mut window_open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(824.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let panel_h = 430.0_f32;
            ui.set_width(804.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                // 左：规则类型列表。必须显式用 top_down 布局，否则 Frame 会继承外层
                // horizontal_top 的横向布局，把 18 个规则类型排成一行撑破窗口。
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(164.0, panel_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(164.0);
                            ui.set_max_width(164.0);
                            ui.set_min_height(panel_h);
                            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                            egui::ScrollArea::vertical()
                                .id_salt("rule_type_list")
                                .max_height(panel_h - 4.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    for k in RuleKind::ALL {
                                        let resp = ui.add_sized(
                                            [ui.available_width(), 24.0],
                                            egui::SelectableLabel::new(k == kind, k.label()),
                                        );
                                        if resp.clicked() && k != kind {
                                            kind = k;
                                            self.rule_dialog_rule = default_rule(k);
                                        }
                                    }
                                });
                        },
                    );
                });
                // 右：配置面板（同样用 top_down 布局固定尺寸）。
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(600.0, panel_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(600.0);
                            ui.set_max_width(600.0);
                            ui.set_min_height(panel_h);
                            ui.label(egui::RichText::new(bi("配置：", "Configuration:")).strong());
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("rule_config_scroll")
                                .max_height(panel_h - 44.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_min_width(576.0);
                                    let cur_kind = rule_kind(&self.rule_dialog_rule);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!(
                                                "{} — {}",
                                                cur_kind.label(),
                                                cur_kind.description()
                                            ))
                                            .small()
                                            .color(p.text_dim),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(4.0);
                                    let _ = rule_editor(ui, &mut self.rule_dialog_rule);
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(bi("效果示例：", "Examples:"))
                                            .strong()
                                            .small(),
                                    );
                                    for (old, new, ok) in &examples {
                                        ui.horizontal(|ui| {
                                            ui.add_sized(
                                                [150.0, 18.0],
                                                egui::Label::new(
                                                    egui::RichText::new(old)
                                                        .small()
                                                        .color(p.text_dim),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(old);
                                            ui.label(
                                                egui::RichText::new("→").small().color(p.text_muted),
                                            );
                                            let color = if *ok {
                                                if old == new {
                                                    p.text_muted
                                                } else {
                                                    diff_add_color()
                                                }
                                            } else {
                                                p.error
                                            };
                                            let w = ui.available_width().max(40.0);
                                            ui.add_sized(
                                                [w, 18.0],
                                                egui::Label::new(
                                                    egui::RichText::new(new)
                                                        .small()
                                                        .color(color),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(new);
                                        });
                                    }
                                });
                        },
                    );
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let btn_label = if editing.is_some() {
                    bi("保存修改", "Save changes")
                } else {
                    bi("＋ 添加规则", "＋ Add rule")
                };
                let bw = (ui.available_width() - 112.0).max(200.0);
                if ui
                    .add_sized(
                        [bw, 30.0],
                        egui::Button::new(egui::RichText::new(btn_label).strong()),
                    )
                    .clicked()
                {
                    confirm = true;
                }
                if ui
                    .add_sized([100.0, 30.0], egui::Button::new(bi("关闭", "Close")))
                    .clicked()
                {
                    close_clicked = true;
                }
            });
        });
        if confirm {
            let new_kind = rule_kind(&self.rule_dialog_rule);
            if new_kind == RuleKind::Extension {
                self.options.allow_extension_change = true;
            }
            if let Some(idx) = self.rule_dialog_editing {
                if let Some(item) = self.rules.get_mut(idx) {
                    item.rule = self.rule_dialog_rule.clone();
                }
                self.active = idx.min(self.rules.len().saturating_sub(1));
            } else {
                self.rules.push(RuleItem {
                    enabled: true,
                    rule: self.rule_dialog_rule.clone(),
                });
                self.active = self.rules.len() - 1;
            }
            self.dirty = true;
            self.message.clear();
            self.rule_dialog_kind = None;
            self.rule_dialog_editing = None;
            return;
        }
        if window_open && !close_clicked {
            self.rule_dialog_kind = Some(kind);
        } else {
            self.rule_dialog_kind = None;
            self.rule_dialog_editing = None;
        }
    }

    fn apply(&mut self, out: &mut ToolOutput) {
        let mut pairs = Vec::new();
        let mut applied_paths = Vec::new();
        for item in &self.items {
            if item.status != "ok" {
                if item.status == "error" && !self.options.skip_invalid {
                    self.message = format!("「{}」：{}", item.original, item.message);
                    return;
                }
                continue;
            }
            let Some(parent) = item.path.parent() else { continue };
            let target = parent.join(&item.proposed);
            pairs.push((item.path.clone(), target.clone()));
            applied_paths.push((item.path.clone(), target));
        }
        if pairs.is_empty() {
            self.message = bi("没有需要改名的项目。", "Nothing to rename.").into();
            return;
        }
        match perform_renames(&pairs) {
            Ok(()) => {
                let count = pairs.len();
                self.undo = applied_paths.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
                self.paths = self
                    .items
                    .iter()
                    .map(|item| {
                        applied_paths
                            .iter()
                            .find(|(from, _)| from == &item.path)
                            .map(|(_, to)| to.clone())
                            .unwrap_or_else(|| item.path.clone())
                    })
                    .collect();
                self.message = format!(
                    "{} {}",
                    if lang::cur() == lang::Lang::Zh { "已改名" } else { "Renamed" },
                    count
                );
                self.dirty = true;
                out.changed = true;
                out.message = Some(self.message.clone());
            }
            Err(e) => {
                self.message = e;
            }
        }
    }

    fn undo_last(&mut self, out: &mut ToolOutput) {
        let pairs: Vec<(PathBuf, PathBuf)> = self
            .undo
            .iter()
            .map(|(current, original)| (current.clone(), original.clone()))
            .collect();
        match perform_renames(&pairs) {
            Ok(()) => {
                let count = pairs.len();
                self.paths = self.undo.iter().map(|(_, original)| original.clone()).collect();
                self.undo.clear();
                self.message = format!(
                    "{} {}",
                    if lang::cur() == lang::Lang::Zh { "已撤销" } else { "Undone" },
                    count
                );
                self.dirty = true;
                out.changed = true;
            }
            Err(e) => self.message = e,
        }
    }
}

fn rule_kind(rule: &RenameRule) -> RuleKind {
    match rule {
        RenameRule::Insert(_) => RuleKind::Insert,
        RenameRule::Delete(_) => RuleKind::Delete,
        RenameRule::Remove(_) => RuleKind::Remove,
        RenameRule::Replace(_) => RuleKind::Replace,
        RenameRule::Reorder(_) => RuleKind::Reorder,
        RenameRule::Extension(_) => RuleKind::Extension,
        RenameRule::Clear(_) => RuleKind::Clear,
        RenameRule::Case(_) => RuleKind::Case,
        RenameRule::Sequence(_) => RuleKind::Sequence,
        RenameRule::Randomize(_) => RuleKind::Randomize,
        RenameRule::Pad(_) => RuleKind::Pad,
        RenameRule::Cleanup(_) => RuleKind::Cleanup,
        RenameRule::Transliterate(_) => RuleKind::Transliterate,
        RenameRule::DateFormat(_) => RuleKind::DateFormat,
        RenameRule::Regex(_) => RuleKind::Regex,
        RenameRule::Script(_) => RuleKind::Script,
        RenameRule::UserInput(_) => RuleKind::UserInput,
        RenameRule::Mapping(_) => RuleKind::Mapping,
    }
}

fn compute_rule_examples(
    rule: &RenameRule,
    samples: &[(PathBuf, String, Vec<(String, String)>)],
) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for (i, (path, original, meta)) in samples.iter().enumerate() {
        let mut ctx = RuleContext::from_file(path, original, i + 1);
        ctx.meta = meta.clone();
        let single = [RuleItem { enabled: true, rule: rule.clone() }];
        match apply_chain(&mut ctx, &single) {
            Ok(new_name) => out.push((original.clone(), new_name, true)),
            Err(e) => out.push((original.clone(), e, false)),
        }
    }
    out
}

fn rule_summary(rule: &RenameRule) -> String {
    let pos_label = |p: &str| -> String {
        match p {
            "prefix" => bi("前缀", "prefix").to_string(),
            "suffix" => bi("后缀", "suffix").to_string(),
            "at" => bi("指定位置", "at position").to_string(),
            "beforeText" => bi("文本前", "before text").to_string(),
            "afterText" => bi("文本后", "after text").to_string(),
            "replaceName" => bi("替换整个名称", "replace name").to_string(),
            other => other.to_string(),
        }
    };
    let text_or_empty = |s: &str| -> String {
        if s.trim().is_empty() {
            bi("（空）", "(empty)").to_string()
        } else {
            format!("\"{s}\"")
        }
    };
    match rule {
        RenameRule::Insert(r) => format!("{} · {}", text_or_empty(&r.text), pos_label(&r.position)),
        RenameRule::Delete(r) => format!("{} … {}", text_or_empty(&r.start), text_or_empty(&r.end)),
        RenameRule::Remove(r) => text_or_empty(&r.pattern),
        RenameRule::Replace(r) => format!("{} → {}", text_or_empty(&r.find), text_or_empty(&r.replace)),
        RenameRule::Reorder(r) => format!("{} → {}", text_or_empty(&r.separator), r.template),
        RenameRule::Extension(r) => {
            let action = match r.action.as_str() {
                "remove" => bi("删除", "remove"),
                "add" => bi("添加", "add"),
                "toggle" => bi("切换", "toggle"),
                _ => bi("改为", "change to"),
            };
            if r.action == "remove" {
                action.to_string()
            } else {
                format!("{action} .{}", r.value.trim().trim_start_matches('.'))
            }
        }
        RenameRule::Clear(r) => {
            if r.classes.is_empty() {
                bi("未选择类别", "no classes").to_string()
            } else {
                r.classes.join(", ")
            }
        }
        RenameRule::Case(r) => r.mode.clone(),
        RenameRule::Sequence(r) => format!(
            "{}{}{} · {}{}",
            r.start,
            if r.step >= 0 { "+" } else { "" },
            r.step,
            r.digits,
            bi(" 位", " digits")
        ),
        RenameRule::Randomize(r) => format!("{} · {}", r.length, r.charset),
        RenameRule::Pad(r) => format!("{} · {}", r.length, r.fill),
        RenameRule::Cleanup(r) => {
            let mut parts: Vec<&str> = Vec::new();
            if r.remove_brackets { parts.push(bi("括号", "brackets")); }
            if r.spaces_to_underscores { parts.push(bi("空格→_", "spaces→_")); }
            if r.trim_spaces { parts.push(bi("去首尾空格", "trim")); }
            if r.collapse_spaces { parts.push(bi("合并空格", "collapse")); }
            if r.remove_emoji { parts.push(bi("emoji", "emoji")); }
            if r.remove_combining { parts.push(bi("组合符", "combining")); }
            if r.space_before_caps { parts.push(bi("大写前加空格", "Caps")); }
            if r.share_point_safe { parts.push(bi("SharePoint", "SharePoint")); }
            if parts.is_empty() {
                bi("未选择清理项", "nothing selected").to_string()
            } else {
                parts.join(", ")
            }
        }
        RenameRule::Transliterate(r) => r.mode.clone(),
        RenameRule::DateFormat(r) => format!("{} · {}", r.pattern, r.source),
        RenameRule::Regex(r) => format!("/{}/ → {}", r.pattern, r.replacement),
        RenameRule::Script(r) => r.code.replace('\n', " "),
        RenameRule::UserInput(r) => format!("{} {}", r.values.len(), bi("行", "lines")),
        RenameRule::Mapping(r) => format!("{} {}", r.pairs.len(), bi("条映射", "mappings")),
    }
}

fn text_edit(ui: &mut egui::Ui, value: &mut String, width: f32) -> bool {
    let id = ui.next_auto_id();
    crate::text_menu::singleline(ui, id, value, |e| e.desired_width(width)).changed()
}

fn text_edit_hint(ui: &mut egui::Ui, value: &mut String, width: f32, hint: &str) -> bool {
    let id = ui.next_auto_id();
    crate::text_menu::singleline(ui, id, value, |e| {
        e.desired_width(width).hint_text(hint)
    })
    .changed()
}

fn multiline_edit(ui: &mut egui::Ui, value: &mut String, width: f32, rows: usize) -> bool {
    let id = ui.next_auto_id();
    crate::text_menu::field_with_menu(ui, id, value, true, |ui, value| {
        ui.add(
            egui::TextEdit::multiline(value)
                .id(id)
                .desired_width(width)
                .desired_rows(rows),
        )
    })
    .changed()
}

fn multiline_edit_hint(ui: &mut egui::Ui, value: &mut String, width: f32, rows: usize, hint: &str) -> bool {
    let id = ui.next_auto_id();
    crate::text_menu::field_with_menu(ui, id, value, true, |ui, value| {
        ui.add(
            egui::TextEdit::multiline(value)
                .id(id)
                .desired_width(width)
                .desired_rows(rows)
                .hint_text(hint),
        )
    })
    .changed()
}

fn choice(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(&str, &str)]) -> bool {
    let before = value.clone();
    let selected = options
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(_, label)| *label)
        .unwrap_or(value.as_str());
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(190.0)
        .show_ui(ui, |ui| {
            for (key, label) in options {
                ui.selectable_label(*key == value, *label).clicked().then(|| {
                    *value = (*key).to_string();
                    ui.close_menu();
                });
            }
        });
    before != *value
}

fn scope_choice(ui: &mut egui::Ui, value: &mut String) -> bool {
    choice(
        ui,
        "scope",
        value,
        &[
            ("stem", bi("仅名称", "Name only")),
            ("ext", bi("仅扩展名", "Extension only")),
            ("both", bi("名称与扩展名", "Name and extension")),
        ],
    )
}

/// 一排可点击的变量按钮，点一下把 `{变量}` 追加到文本框里。
fn variable_chips(ui: &mut egui::Ui, target: &mut String) -> bool {
    let p = crate::theme::current();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
        ui.label(
            egui::RichText::new(bi("插入变量：", "Insert variable:"))
                .small()
                .color(p.text_dim),
        );
        for (var, _desc) in rename_engine::variable_catalog() {
            let chip = format!("{{{var}}}");
            if ui
                .small_button(egui::RichText::new(&chip).small())
                .on_hover_text(_desc)
                .clicked()
            {
                target.push_str(&chip);
                changed = true;
            }
        }
    });
    changed
}

fn rule_editor(ui: &mut egui::Ui, rule: &mut RenameRule) -> bool {
    let mut changed = false;
    ui.add_space(2.0);
    egui::Grid::new("rename_params")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .min_col_width(92.0)
        .show(ui, |ui| {
            macro_rules! row_text_hint {
                ($label:expr, $value:expr, $hint:expr) => {
                    ui.label($label);
                    changed |= text_edit_hint(ui, $value, 250.0, $hint);
                    ui.end_row();
                };
            }
            macro_rules! row_num {
                ($label:expr, $value:expr) => {
                    ui.label($label);
                    changed |= ui.add(egui::DragValue::new($value).speed(1.0)).changed();
                    ui.end_row();
                };
            }
            macro_rules! row_scope {
                ($value:expr) => {
                    ui.label(bi("作用范围", "Scope"));
                    changed |= scope_choice(ui, $value);
                    ui.end_row();
                };
            }
            macro_rules! row_vars {
                ($value:expr) => {
                    ui.label("");
                    ui.vertical(|ui| {
                        changed |= variable_chips(ui, $value);
                    });
                    ui.end_row();
                };
            }
            macro_rules! row_hint {
                ($text:expr) => {
                    ui.label("");
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new($text)
                                .small()
                                .color(crate::theme::current().text_dim),
                        )
                        .wrap(),
                    );
                    ui.end_row();
                };
            }
            match rule {
                RenameRule::Insert(r) => {
                    row_text_hint!(
                        bi("插入文本", "Text"),
                        &mut r.text,
                        bi("支持 {index:3}、{date:%Y%m%d} 等变量", "{index:3}, {date:%Y%m%d}, ...")
                    );
                    row_vars!(&mut r.text);
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "insert_pos", &mut r.position, &[
                        ("prefix", bi("前缀（开头）", "Prefix")),
                        ("suffix", bi("后缀（结尾）", "Suffix")),
                        ("at", bi("指定字符前", "At position")),
                        ("beforeText", bi("到文本前", "Before text")),
                        ("afterText", bi("到文本后", "After text")),
                        ("replaceName", bi("替换整个名称", "Replace name")),
                    ]);
                    ui.end_row();
                    if r.position == "at" {
                        row_num!(bi("字符位置（从 1 开始）", "At"), &mut r.at);
                    }
                    if r.position == "beforeText" {
                        row_text_hint!(bi("之前文本", "Before"), &mut r.before_text, bi("定位文字", "anchor text"));
                    }
                    if r.position == "afterText" {
                        row_text_hint!(bi("之后文本", "After"), &mut r.after_text, bi("定位文字", "anchor text"));
                    }
                    row_scope!(&mut r.scope);
                }
                RenameRule::Delete(r) => {
                    row_text_hint!(
                        bi("开始标记（空=开头）", "Start (empty=beginning)"),
                        &mut r.start,
                        bi("留空表示从开头删", "leave blank to start at beginning")
                    );
                    row_text_hint!(
                        bi("结束标记（空=结尾）", "End (empty=end)"),
                        &mut r.end,
                        bi("留空表示删到结尾", "leave blank to delete to end")
                    );
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "delete_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    ui.label("");
                    changed |= ui
                        .checkbox(&mut r.use_regex, bi("按正则解释", "Regular expression"))
                        .changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Remove(r) => {
                    row_text_hint!(
                        bi("移除内容", "Pattern"),
                        &mut r.pattern,
                        bi("例如：广告、_tmp、\\d+", "e.g. ad, _tmp, \\d+")
                    );
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "remove_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        changed |= ui.checkbox(&mut r.use_regex, bi("正则", "Regex")).changed();
                        changed |= ui.checkbox(&mut r.ignore_case, bi("忽略大小写", "Ignore case")).changed();
                        changed |= ui.checkbox(&mut r.whole_word, bi("仅全字匹配", "Whole word")).changed();
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Replace(r) => {
                    row_text_hint!(
                        bi("查找", "Find"),
                        &mut r.find,
                        bi("要查找的文字或正则", "text or regex to find")
                    );
                    row_text_hint!(
                        bi("替换为", "Replace with"),
                        &mut r.replace,
                        bi("可用 $1 或 {index} 变量", "supports $1 and {index}")
                    );
                    row_vars!(&mut r.replace);
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "replace_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        changed |= ui
                            .checkbox(&mut r.use_regex, bi("正则（$1 为捕获组）", "Regex ($1)"))
                            .changed();
                        changed |= ui
                            .checkbox(&mut r.ignore_case, bi("忽略大小写", "Ignore case"))
                            .changed();
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Reorder(r) => {
                    row_text_hint!(
                        bi("分段分隔符", "Separator"),
                        &mut r.separator,
                        bi("例如：空格、-、_", "e.g. space, -, _")
                    );
                    row_text_hint!(
                        bi("新模板", "Template"),
                        &mut r.template,
                        bi("$1 $2 或 $2 - $1", "$1 $2 or $2 - $1")
                    );
                    row_hint!(bi(
                        "$1、$2… 引用拆分后的各段，$0 是整段原名，$_ 是扩展名。示例：01-张三-标题 → $2$3 得到 张三标题",
                        "$1, $2... are segments, $0 is the whole value, $_ is the extension."
                    ));
                    ui.label("");
                    changed |= ui
                        .checkbox(&mut r.right_to_left, bi("从右到左分段", "Right to left"))
                        .changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Extension(r) => {
                    ui.label(bi("操作", "Action"));
                    changed |= choice(ui, "ext_action", &mut r.action, &[
                        ("change", bi("更改扩展名", "Change")),
                        ("remove", bi("删除扩展名", "Remove")),
                        ("add", bi("添加扩展名", "Add")),
                        ("toggle", bi("有则删、无则加", "Toggle")),
                    ]);
                    ui.end_row();
                    if r.action != "remove" {
                        row_text_hint!(
                            bi("扩展名（不带点）", "Extension"),
                            &mut r.value,
                            bi("例如：jpg、mp3", "e.g. jpg, mp3")
                        );
                    }
                    row_hint!(bi(
                        "添加「扩展名」规则时会自动勾选“允许修改扩展名”。",
                        "Adding an Extension rule automatically enables extension changes."
                    ));
                }
                RenameRule::Clear(r) => {
                    ui.label(bi("清除类别", "Classes"));
                    ui.vertical(|ui| {
                        for (key, label) in [
                            ("latin", bi("英文字母", "Latin letters")),
                            ("digits", bi("数字", "Digits")),
                            ("symbols", bi("符号", "Symbols")),
                            ("brackets", bi("括号", "Brackets")),
                            ("custom", bi("自定义字符", "Custom")),
                            ("unicode", bi("Unicode 范围", "Unicode range")),
                        ] {
                            let mut on = r.classes.iter().any(|c| c == key);
                            if ui.checkbox(&mut on, label).changed() {
                                if on {
                                    if !r.classes.iter().any(|c| c == key) {
                                        r.classes.push(key.into());
                                    }
                                } else {
                                    r.classes.retain(|c| c != key);
                                }
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    if r.classes.iter().any(|c| c == "custom") {
                        row_text_hint!(bi("自定义字符", "Custom characters"), &mut r.custom, bi("这些字符都会被删掉", "any of these chars are removed"));
                    }
                    if r.classes.iter().any(|c| c == "unicode") {
                        row_text_hint!(
                            bi("十六进制范围", "Unicode range"),
                            &mut r.unicode_range,
                            bi("如 10000-10FFFF", "e.g. 10000-10FFFF")
                        );
                    }
                    ui.label(bi("清除位置", "Position"));
                    changed |= choice(ui, "clear_pos", &mut r.position, &[
                        ("anywhere", bi("任意位置", "Anywhere")),
                        ("start", bi("仅开头", "Start")),
                        ("trailing", bi("仅末尾", "Trailing")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Case(r) => {
                    ui.label(bi("转换方式", "Mode"));
                    changed |= choice(ui, "case_mode", &mut r.mode, &[
                        ("lower", bi("全部小写", "lower")),
                        ("upper", bi("全部大写", "UPPER")),
                        ("title", bi("每词首字母大写", "Title Case")),
                        ("camel", bi("驼峰", "camelCase")),
                        ("sentence", bi("句首大写", "Sentence")),
                        ("toggle", bi("大小写互换", "tOGGLE")),
                        ("alternating", bi("交替大小写", "aLtErNaTiNg")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Sequence(r) => {
                    row_num!(bi("起始数字", "Start"), &mut r.start);
                    row_num!(bi("步进", "Step"), &mut r.step);
                    row_num!(bi("位数（0=不补零）", "Digits"), &mut r.digits);
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "seq_pos", &mut r.position, &[
                        ("prefix", bi("前缀（序号在前）", "Prefix")),
                        ("suffix", bi("后缀（序号在后）", "Suffix")),
                    ]);
                    ui.end_row();
                    row_text_hint!(bi("分隔符", "Separator"), &mut r.separator, bi("例如：_ 或 -", "e.g. _ or -"));
                    ui.label(bi("分组", "Group by"));
                    changed |= choice(ui, "seq_group", &mut r.group_by, &[
                        ("", bi("整个批次连续编号", "Whole batch")),
                        ("ext", bi("按扩展名分别编号", "Extension")),
                        ("date", bi("按修改日期分别编号", "Date")),
                        ("parent", bi("按父目录分别编号", "Parent")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Randomize(r) => {
                    row_num!(bi("长度", "Length"), &mut r.length);
                    ui.label(bi("字符集", "Charset"));
                    changed |= choice(ui, "random_charset", &mut r.charset, &[
                        ("digits", bi("数字", "Digits")),
                        ("letters", bi("字母", "Letters")),
                        ("alnum", bi("字母与数字", "Alphanumeric")),
                        ("custom", bi("自定义", "Custom")),
                    ]);
                    ui.end_row();
                    if r.charset == "custom" {
                        row_text_hint!(bi("自定义字符", "Custom"), &mut r.custom, bi("可用字符集合", "characters to pick from"));
                    }
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "random_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Pad(r) => {
                    row_num!(bi("目标长度", "Length"), &mut r.length);
                    row_text_hint!(bi("填充字符", "Fill"), &mut r.fill, bi("例如 0 或 空格", "e.g. 0"));
                    ui.label(bi("方向", "Mode"));
                    changed |= choice(ui, "pad_mode", &mut r.mode, &[
                        ("left", bi("左侧填充", "Left")),
                        ("right", bi("右侧填充", "Right")),
                    ]);
                    ui.end_row();
                    ui.label(bi("作用对象", "Target"));
                    changed |= choice(ui, "pad_target", &mut r.target, &[
                        ("whole", bi("整体名称", "Whole name")),
                        ("number", bi("仅数字段", "Number segments")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Cleanup(r) => {
                    ui.label(bi("清理项", "Options"));
                    ui.vertical(|ui| {
                        for (value, label) in [
                            (&mut r.remove_brackets, bi("移除括号内容", "Remove bracket contents")),
                            (&mut r.spaces_to_underscores, bi("空格转下划线", "Spaces to underscores")),
                            (&mut r.trim_spaces, bi("去首尾空格", "Trim spaces")),
                            (&mut r.collapse_spaces, bi("合并连续空格", "Collapse spaces")),
                            (&mut r.remove_emoji, bi("移除表情符号", "Remove emoji")),
                            (&mut r.remove_combining, bi("移除组合字符", "Remove combining marks")),
                            (&mut r.space_before_caps, bi("大写字母前加空格", "Space before capitals")),
                            (&mut r.share_point_safe, bi("SharePoint 兼容字符", "SharePoint-safe")),
                        ] {
                            changed |= ui.checkbox(value, label).changed();
                        }
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Transliterate(r) => {
                    ui.label(bi("方式", "Mode"));
                    changed |= choice(ui, "trans_mode", &mut r.mode, &[
                        ("pinyin", bi("中文→拼音", "Chinese → Pinyin")),
                        ("romaji", bi("日文→罗马字", "Japanese → Romaji")),
                        ("korean", bi("韩文→罗马字", "Korean → Romanization")),
                        ("generic", bi("通用去音符", "Remove diacritics")),
                    ]);
                    ui.end_row();
                    row_text_hint!(bi("音节分隔符", "Syllable separator"), &mut r.separator, bi("例如：-", "e.g. -"));
                    row_scope!(&mut r.scope);
                }
                RenameRule::DateFormat(r) => {
                    row_text_hint!(bi("格式", "Format"), &mut r.pattern, bi("例如 %Y-%m-%d", "e.g. %Y-%m-%d"));
                    ui.label("");
                    ui.horizontal_wrapped(|ui| {
                        for preset in ["%Y-%m-%d", "%Y%m%d", "%Y-%m-%d_%H-%M-%S", "%Y%m%d_%H%M%S"] {
                            if ui
                                .small_button(egui::RichText::new(preset).small())
                                .on_hover_text(bi("点击套用这个日期格式", "Click to use this format"))
                                .clicked()
                            {
                                r.pattern = preset.to_string();
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(bi("日期来源", "Date source"));
                    changed |= choice(ui, "date_source", &mut r.source, &[
                        ("modified", bi("修改日期", "Modified")),
                        ("created", bi("创建日期", "Created")),
                        ("accessed", bi("访问日期", "Accessed")),
                    ]);
                    ui.end_row();
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "date_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                        ("replace", bi("替换整个名称", "Replace name")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Regex(r) => {
                    row_text_hint!(
                        bi("正则表达式", "Pattern"),
                        &mut r.pattern,
                        bi("例如：(\\d+)-(\\w+)", "e.g. (\\d+)-(\\w+)")
                    );
                    row_text_hint!(
                        bi("替换为", "Replacement"),
                        &mut r.replacement,
                        bi("可用 $1、$2 或 {index}", "$1, $2 or {index}")
                    );
                    row_vars!(&mut r.replacement);
                    row_scope!(&mut r.scope);
                }
                RenameRule::Script(r) => {
                    ui.label(bi("模板", "Template"));
                    changed |= multiline_edit_hint(
                        ui,
                        &mut r.code,
                        320.0,
                        4,
                        bi("{index:3} - {upper(stem)}", "{index:3} - {upper(stem)}"),
                    );
                    ui.end_row();
                    row_vars!(&mut r.code);
                    row_hint!(bi(
                        "函数：upper / lower / title / trim / left / right / mid / replace / reverse / padleft / pinyin / add。",
                        "Functions: upper, lower, title, trim, left, right, mid, replace, reverse, padleft, pinyin, add."
                    ));
                    row_scope!(&mut r.scope);
                }
                RenameRule::UserInput(r) => {
                    ui.label(bi("名称列表", "Names"));
                    let mut text = r.values.join("\n");
                    if multiline_edit_hint(
                        ui,
                        &mut text,
                        320.0,
                        6,
                        bi("每行一个名称，按预览顺序逐个套用", "One name per line, applied in preview order"),
                    ) {
                        r.values = text.split('\n').map(str::to_string).collect();
                        changed = true;
                    }
                    ui.end_row();
                    row_hint!(bi(
                        "第 1 行对应第 1 个文件，第 2 行对应第 2 个文件……",
                        "Line 1 goes to the first file, line 2 to the second..."
                    ));
                }
                RenameRule::Mapping(r) => {
                    ui.label(bi("对照表", "Pairs"));
                    ui.vertical(|ui| {
                        let mut remove = None;
                        ui.label(
                            egui::RichText::new(bi(
                                "原词 → 新词，最长匹配优先；下方“忽略大小写”逐条生效。",
                                "Old → new, longest match first.",
                            ))
                            .small()
                            .color(crate::theme::current().text_dim),
                        );
                        for (i, pair) in r.pairs.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                changed |= text_edit_hint(ui, &mut pair.from, 110.0, bi("原词", "old"));
                                ui.label("→");
                                changed |= text_edit_hint(ui, &mut pair.to, 110.0, bi("新词", "new"));
                                changed |= ui
                                    .checkbox(&mut pair.ignore_case, bi("忽略大小写", "Ignore case"))
                                    .changed();
                                if ui.button(bi("删除", "Delete")).clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            r.pairs.remove(i);
                            changed = true;
                        }
                        if ui.button(bi("＋ 添加映射", "＋ Add mapping")).clicked() {
                            r.pairs.push(rename_engine::MappingPair::default());
                            changed = true;
                        }
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
            }
        });
    changed
}

fn diff_add_color() -> egui::Color32 {
    let bg = crate::theme::current().list_bg;
    if crate::theme::is_dark() || (bg.r() as u16 + bg.g() as u16 + bg.b() as u16) < 380 {
        egui::Color32::from_rgb(0x7A, 0xE0, 0x9A)
    } else {
        egui::Color32::from_rgb(0x1B, 0x7F, 0x43)
    }
}

fn diff_remove_color() -> egui::Color32 {
    let p = crate::theme::current();
    if crate::theme::is_dark() {
        egui::Color32::from_rgb(0xFF, 0x9A, 0x94)
    } else {
        p.error
    }
}

fn plain_job(text: &str, color: egui::Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::proportional(13.0),
            color,
            ..Default::default()
        },
    );
    job
}

/// 给「原名称 → 新名称」生成带高亮的文本：删除部分标红，新增部分标绿，未变部分保持正文色。
fn diff_jobs(old: &str, new: &str) -> (egui::text::LayoutJob, egui::text::LayoutJob) {
    let p = crate::theme::current();
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let mut prefix = 0usize;
    while prefix < old_chars.len() && prefix < new_chars.len() && old_chars[prefix] == new_chars[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix + prefix < old_chars.len()
        && suffix + prefix < new_chars.len()
        && old_chars[old_chars.len() - 1 - suffix] == new_chars[new_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let base = egui::TextFormat {
        font_id: egui::FontId::proportional(13.0),
        color: p.text,
        ..Default::default()
    };
    let removed = egui::TextFormat {
        font_id: egui::FontId::proportional(13.0),
        color: diff_remove_color(),
        ..Default::default()
    };
    let added = egui::TextFormat {
        font_id: egui::FontId::proportional(13.0),
        color: diff_add_color(),
        ..Default::default()
    };
    let mut old_job = egui::text::LayoutJob::default();
    let old_prefix: String = old_chars[..prefix].iter().collect();
    let old_mid: String = old_chars[prefix..old_chars.len() - suffix].iter().collect();
    let old_suffix: String = old_chars[old_chars.len() - suffix..].iter().collect();
    old_job.append(&old_prefix, 0.0, base.clone());
    old_job.append(&old_mid, 0.0, removed);
    old_job.append(&old_suffix, 0.0, base.clone());

    let mut new_job = egui::text::LayoutJob::default();
    let new_prefix: String = new_chars[..prefix].iter().collect();
    let new_mid: String = new_chars[prefix..new_chars.len() - suffix].iter().collect();
    let new_suffix: String = new_chars[new_chars.len() - suffix..].iter().collect();
    new_job.append(&new_prefix, 0.0, base.clone());
    new_job.append(&new_mid, 0.0, added);
    new_job.append(&new_suffix, 0.0, base);
    (old_job, new_job)
}

fn occurrence_options() -> [(&'static str, &'static str); 3] {
    [
        ("all", bi("全部", "All")),
        ("first", bi("首个", "First")),
        ("last", bi("末个", "Last")),
    ]
}

#[allow(dead_code)]
fn plan_rename(paths: &[PathBuf], rules: &[RuleItem], options: &RenameOptions) -> Vec<BatchItem> {
    plan_rename_cached(paths, rules, options, &mut HashMap::new(), false)
}

fn plan_rename_cached(
    paths: &[PathBuf],
    rules: &[RuleItem],
    options: &RenameOptions,
    meta_cache: &mut HashMap<PathBuf, Vec<(String, String)>>,
    preserve_order: bool,
) -> Vec<BatchItem> {
    let mut entries: Vec<(PathBuf, String, bool)> = paths
        .iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            let is_dir = path.is_dir();
            if is_dir && !options.include_directories {
                return None;
            }
            Some((path.clone(), name, is_dir))
        })
        .collect();
    if !preserve_order {
        entries.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    }

    let group_by = rules
        .iter()
        .filter(|item| item.enabled)
        .find_map(|item| match &item.rule {
            RenameRule::Sequence(rule) => Some(rule.group_by.clone()),
            _ => None,
        })
        .unwrap_or_default();
    // 只有模板里真的出现 {meta:...} 时才读取内嵌标签，普通改名不碰磁盘。
    let needs_meta = rules.iter().any(|item| {
        if !item.enabled {
            return false;
        }
        match &item.rule {
            RenameRule::Script(r) => r.code.contains("meta:"),
            RenameRule::Insert(r) => r.text.contains("meta:"),
            RenameRule::Replace(r) => r.replace.contains("meta:"),
            _ => false,
        }
    });

    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut contexts: Vec<(usize, RuleContext, String)> = Vec::new();
    for (index, (path, name, _)) in entries.iter().enumerate() {
        let mut ctx = RuleContext::from_file(path, name, index + 1);
        let key = group_key_for(&ctx, &group_by);
        ctx.group_key = key.clone();
        let counter = counters.entry(key).or_insert(0);
        *counter += 1;
        ctx.group_seq = *counter;
        if needs_meta {
            if !meta_cache.contains_key(path) {
                let meta = read_audio_meta_for_rename(path);
                meta_cache.insert(path.clone(), meta);
            }
            ctx.meta = meta_cache.get(path).cloned().unwrap_or_default();
        }
        contexts.push((index, ctx, name.clone()));
    }

    let mut items = Vec::new();
    for (index, mut ctx, original) in contexts {
        let (path, _, is_dir) = &entries[index];
        let mut item = BatchItem {
            path: path.clone(),
            original: original.clone(),
            proposed: original.clone(),
            status: "ok",
            message: String::new(),
            is_dir: *is_dir,
            meta: ctx.meta.clone(),
        };
        match apply_chain(&mut ctx, rules) {
            Ok(new_name) => {
                if new_name == original {
                    item.status = "skipped";
                    item.message = bi("名称未变化", "unchanged").into();
                } else if let Err(e) = validate_new_name(&original, &new_name, options.allow_extension_change, *is_dir) {
                    item.status = "error";
                    item.message = e;
                } else {
                    item.proposed = new_name;
                }
            }
            Err(e) => {
                item.status = "error";
                item.message = e;
            }
        }
        items.push(item);
    }

    let source_keys: HashSet<String> = entries.iter().map(|(p, _, _)| path_key(p)).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for item in &mut items {
        if item.status != "ok" {
            continue;
        }
        let Some(parent) = item.path.parent() else { continue };
        let target = parent.join(&item.proposed);
        let key = path_key(&target);
        let count = seen.entry(key.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            item.status = "error";
            item.message = bi("批次内出现重名目标", "duplicate target in batch").into();
        } else if target.exists() && !source_keys.contains(&path_key(&target)) {
            item.status = "error";
            item.message = bi("目标位置已有同名项目", "target already exists").into();
        }
    }
    items
}

fn read_audio_meta_for_rename(path: &Path) -> Vec<(String, String)> {
    let ext = ext_with_dot(path);
    if !crate::audio_support::audio_supported(&ext) {
        return Vec::new();
    }
    crate::audio_tags::read_tags(path, &ext)
        .map(|tags| {
            tags.into_iter()
                .map(|tag| (tag.name.to_lowercase(), tag.value))
                .collect()
        })
        .unwrap_or_default()
}

fn validate_new_name(original: &str, new_name: &str, allow_extension_change: bool, is_dir: bool) -> Result<(), String> {
    if new_name.trim().is_empty() || new_name == "." || new_name == ".." {
        return Err(bi("名称不能为空或 . / ..", "invalid empty name").into());
    }
    if new_name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()) {
        return Err(bi("名称含有 Windows 不允许的字符", "name contains invalid characters").into());
    }
    if new_name.ends_with([' ', '.']) {
        return Err(bi("名称不能以空格或句点结尾", "name cannot end with space or dot").into());
    }
    let stem = new_name.split('.').next().unwrap_or("");
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
        "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
        "LPT8", "LPT9",
    ];
    if RESERVED.iter().any(|r| stem.eq_ignore_ascii_case(r)) {
        return Err(bi("这是 Windows 保留设备名", "reserved Windows device name").into());
    }
    // 文件夹名里的点不是扩展名，不受“允许修改扩展名”限制。
    if !allow_extension_change && !is_dir {
        let old_ext = Path::new(original).extension().map(|e| e.to_string_lossy().to_lowercase());
        let new_ext = Path::new(new_name).extension().map(|e| e.to_string_lossy().to_lowercase());
        if old_ext != new_ext {
            return Err(bi("扩展名发生变化；如确需修改请勾选对应选项", "extension change disabled").into());
        }
    }
    Ok(())
}

fn perform_renames(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    for (i, (from, target)) in pairs.iter().enumerate() {
        if from == target {
            continue;
        }
        let parent = from.parent().unwrap_or_else(|| Path::new("."));
        let temp = parent.join(format!(".filepilot-rename-{}-{stamp}-{i}.tmp", std::process::id()));
        if let Err(e) = std::fs::rename(from, &temp) {
            for (original, temp, _) in staged.iter().rev() {
                let _ = std::fs::rename(temp, original);
            }
            return Err(format!("{}: {e}", file_name(from)));
        }
        staged.push((from.clone(), temp, target.clone()));
    }
    for (i, (original, temp, target)) in staged.iter().enumerate() {
        if let Err(e) = std::fs::rename(temp, target) {
            for (j, (original, temp, target)) in staged.iter().enumerate().rev() {
                if j < i {
                    let _ = std::fs::rename(target, original);
                } else {
                    let _ = std::fs::rename(temp, original);
                }
            }
            return Err(format!("{}: {e}", file_name(original)));
        }
    }
    Ok(())
}

// ===========================================================================
// Audio tags
// ===========================================================================

const AUDIO_FIELDS: [(&str, &str); 10] = [
    ("title", "标题"),
    ("artist", "艺术家"),
    ("album", "专辑"),
    ("album_artist", "专辑艺术家"),
    ("year", "年份"),
    ("track", "音轨"),
    ("genre", "流派"),
    ("comment", "注释"),
    ("composer", "作曲"),
    ("disc", "光盘"),
];

#[derive(Clone)]
struct AudioFile {
    path: PathBuf,
    selected: bool,
    tags: Vec<crate::audio_tags::AudioTag>,
    has_cover: bool,
    error: String,
}

pub struct AudioDialog {
    files: Vec<AudioFile>,
    current: usize,
    drafts: [String; AUDIO_FIELDS.len()],
    remove: [bool; AUDIO_FIELDS.len()],
    /// 自定义字段（Mp3tag 风格：可写入固定列表之外的任意标签名）。
    custom_key: String,
    custom_value: String,
    custom_delete: bool,
    message: String,
    cover_dirty: bool,
    cover_tex: Option<egui::TextureHandle>,
}

impl AudioDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut files = Vec::new();
        for path in expand_rename_paths(&paths, true) {
            let ext = ext_with_dot(&path);
            if !crate::audio_support::audio_supported(&ext) {
                continue;
            }
            let (tags, error) = match crate::audio_tags::read_tags(&path, &ext) {
                Ok(tags) => (tags, String::new()),
                Err(e) => (Vec::new(), e),
            };
            let has_cover = crate::audio_tags::has_cover(&path, &ext);
            files.push(AudioFile { path, selected: true, tags, has_cover, error });
        }
        let mut dlg = Self {
            files,
            current: 0,
            drafts: std::array::from_fn(|_| String::new()),
            remove: std::array::from_fn(|_| false),
            custom_key: String::new(),
            custom_value: String::new(),
            custom_delete: false,
            message: String::new(),
            cover_dirty: true,
            cover_tex: None,
        };
        dlg.load_current();
        dlg
    }

    fn reload_cover_preview(&mut self, ctx: &egui::Context) {
        self.cover_tex = None;
        self.cover_dirty = false;
        let Some(file) = self.files.get(self.current) else { return };
        let ext = ext_with_dot(&file.path);
        if let Ok(Some((bytes, _mime))) = crate::audio_tags::read_cover(&file.path, &ext) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    rgba.as_raw(),
                );
                self.cover_tex = Some(ctx.load_texture(
                    "audio_cover_preview",
                    color,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }

    fn load_current(&mut self) {
        self.drafts = std::array::from_fn(|_| String::new());
        self.remove = std::array::from_fn(|_| false);
        self.custom_key.clear();
        self.custom_value.clear();
        self.custom_delete = false;
        self.cover_dirty = true;
        let Some(file) = self.files.get(self.current) else { return };
        for (i, (key, _)) in AUDIO_FIELDS.iter().enumerate() {
            if let Some(tag) = file.tags.iter().find(|t| t.name == *key) {
                self.drafts[i] = tag.value.clone();
            }
        }
    }

    /// 把「自定义字段」行并入待写入/待删除列表。
    fn merge_custom(&self, sets: &mut Vec<(String, String)>, deletes: &mut Vec<String>) {
        let key = self.custom_key.trim();
        if key.is_empty() {
            return;
        }
        if self.custom_delete {
            deletes.push(key.to_string());
        } else if !self.custom_value.trim().is_empty() {
            sets.push((key.to_string(), self.custom_value.trim().to_string()));
        }
    }

    fn original_value(file: &AudioFile, key: &str) -> String {
        file.tags.iter().find(|t| t.name == key).map(|t| t.value.clone()).unwrap_or_default()
    }

    fn reload_file(&mut self, index: usize) {
        let Some(file) = self.files.get_mut(index) else { return };
        let ext = ext_with_dot(&file.path);
        match crate::audio_tags::read_tags(&file.path, &ext) {
            Ok(tags) => {
                file.tags = tags;
                file.error.clear();
            }
            Err(e) => file.error = e,
        }
        file.has_cover = crate::audio_tags::has_cover(&file.path, &ext);
        self.cover_dirty = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        if self.cover_dirty {
            self.reload_cover_preview(ctx);
        }
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [880.0, 650.0], [540.0, 360.0]);
        constrain_window(
            egui::Window::new(bi("媒体标签处理（音频 / 视频）", "Media Tag Tools (Audio / Video)"))
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            let full = ui.max_rect();
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 38.0),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), 84.0));
            let body_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), header_rect.bottom() + 4.0),
                egui::pos2(full.right(), footer_rect.top() - 5.0),
            );
            ui.allocate_ui_at_rect(header_rect, |ui| {
                ui.add(
                    egui::Label::new(bi(
                        "音频：MP3 / WAV / M4A / M4B / FLAC；视频：MP4 / M4V / MOV / MKV / WEBM / MKA / AVI（OGG / OGA 仅读取）。修改前请备份重要文件。",
                        "Audio: MP3 / WAV / M4A / M4B / FLAC. Video: MP4 / M4V / MOV / MKV / WEBM / MKA / AVI (OGG / OGA read-only). Back up important files first.",
                    ))
                    .wrap(),
                );
                if self.files.is_empty() {
                    ui.add_space(8.0);
                    ui.label(bi(
                        "所选项目中没有支持的音频或视频文件。",
                        "No supported audio or video files selected.",
                    ));
                }
            });
            ui.allocate_ui_at_rect(body_rect, |ui| {
                let body_h = body_rect.height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(220.0, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("audio_file_list")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                            for i in 0..self.files.len() {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.files[i].selected, "");
                                    let name = file_name(&self.files[i].path);
                                    if ui.selectable_label(i == self.current, name).clicked() {
                                        self.current = i;
                                        self.load_current();
                                    }
                                });
                            }
                        });
                    });
                    ui.separator();
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("audio_fields_scroll")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                        if let Some(file) = self.files.get(self.current).cloned() {
                            ui.label(pretty_path(&file.path));
                            if !file.error.is_empty() {
                                ui.colored_label(egui::Color32::from_rgb(0xB0, 0x30, 0x30), &file.error);
                            }
                            ui.add_space(4.0);
                            egui::Grid::new("audio_tag_fields")
                                .num_columns(4)
                                .spacing([10.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label(bi("字段", "Field"));
                                    ui.label(bi("值（批量写入时应用到勾选文件）", "Value"));
                                    ui.label(bi("删除", "Delete"));
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.button(bi("全选", "Select all")).clicked() {
                                            for r in self.remove.iter_mut() { *r = true; }
                                        }
                                        if ui.button(bi("全不选", "Select none")).clicked() {
                                            for r in self.remove.iter_mut() { *r = false; }
                                        }
                                    });
                                    ui.end_row();
                                    for (i, (key, label_zh)) in AUDIO_FIELDS.iter().enumerate() {
                                        ui.label(bi(label_zh, key));
                                        let id = egui::Id::new(("tag_draft", i));
                                        crate::text_menu::singleline(
                                            ui,
                                            id,
                                            &mut self.drafts[i],
                                            |e| e.desired_width(280.0),
                                        );
                                        ui.checkbox(&mut self.remove[i], "");
                                        ui.end_row();
                                    }
                                    // 自定义字段：可以写固定列表之外的任意标签（如 lyrics、director、description）。
                                    ui.label(bi("自定义字段", "Custom field"));
                                    ui.horizontal(|ui| {
                                        let key_id = ui.next_auto_id();
                                        let value_id = ui.next_auto_id();
                                        crate::text_menu::singleline(
                                            ui,
                                            key_id,
                                            &mut self.custom_key,
                                            |e| {
                                                e.hint_text(bi("字段名，如 lyrics", "name, e.g. lyrics"))
                                                    .desired_width(110.0)
                                            },
                                        );
                                        crate::text_menu::singleline(
                                            ui,
                                            value_id,
                                            &mut self.custom_value,
                                            |e| e.hint_text(bi("字段值", "value")).desired_width(162.0),
                                        );
                                    });
                                    ui.checkbox(&mut self.custom_delete, "");
                                    ui.label("");
                                    ui.end_row();
                                });
                            ui.add_space(5.0);
                            let cover_tex_id = self.cover_tex.as_ref().map(|t| t.id());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bi("内嵌封面：", "Cover: "));
                                if let Some(tex_id) = cover_tex_id {
                                    ui.add(egui::Image::new((tex_id, Vec2::splat(96.0))));
                                } else {
                                    ui.label(if file.has_cover {
                                        bi("有（无法预览）", "yes (no preview)")
                                    } else {
                                        bi("无", "none")
                                    });
                                }
                                if ui
                                    .add_enabled(
                                        !self.files.is_empty(),
                                        egui::Button::new(bi("替换封面…", "Replace cover...")),
                                    )
                                    .clicked()
                                {
                                    if let Some(img_path) = pick_native_file(
                                        false,
                                        bi("选择封面图片", "Choose cover image"),
                                        bi("图片", "Images"),
                                        "png,jpg,jpeg,bmp,gif,webp",
                                        "",
                                    ) {
                                        match std::fs::read(&img_path) {
                                            Ok(bytes) if !bytes.is_empty() => {
                                                let mime = match img_path
                                                    .extension()
                                                    .and_then(|e| e.to_str())
                                                    .map(|s| s.to_ascii_lowercase())
                                                    .unwrap_or_default()
                                                    .as_str()
                                                {
                                                    "png" => "image/png",
                                                    "gif" => "image/gif",
                                                    "bmp" => "image/bmp",
                                                    "webp" => "image/webp",
                                                    _ => "image/jpeg",
                                                };
                                                let path = file.path.clone();
                                                let ext = ext_with_dot(&path);
                                                match crate::audio_tags::set_cover(&path, &ext, &bytes, mime) {
                                                    Ok(()) => {
                                                        self.message = bi("已替换封面", "Cover replaced").to_string();
                                                        self.reload_file(self.current);
                                                        self.load_current();
                                                        out.changed = true;
                                                    }
                                                    Err(e) => self.message = e,
                                                }
                                            }
                                            Ok(_) => {
                                                self.message = bi("图片文件是空的", "Image file is empty").to_string();
                                            }
                                            Err(e) => {
                                                self.message = format!("{}: {e}", bi("读取图片失败", "Failed to read image"));
                                            }
                                        }
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        file.has_cover,
                                        egui::Button::new(bi("删除封面", "Remove cover")),
                                    )
                                    .clicked()
                                {
                                    let path = file.path.clone();
                                    let ext = ext_with_dot(&path);
                                    match crate::audio_tags::remove_cover(&path, &ext) {
                                        Ok(n) => {
                                            self.message = format!("{}{n}", bi("已删除封面数：", "Covers removed: "));
                                            self.reload_file(self.current);
                                            self.load_current();
                                            if n > 0 {
                                                out.changed = true;
                                            }
                                        }
                                        Err(e) => self.message = e,
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !self.files.is_empty(),
                                        egui::Button::new(bi("删除勾选文件封面", "Remove cover from selected")),
                                    )
                                    .clicked()
                                {
                                    let targets: Vec<usize> = self.files.iter().enumerate()
                                        .filter(|(_, f)| f.selected && f.has_cover)
                                        .map(|(i, _)| i)
                                        .collect();
                                    let mut removed = 0usize;
                                    let mut failed = Vec::new();
                                    for i in &targets {
                                        let path = self.files[*i].path.clone();
                                        let ext = ext_with_dot(&path);
                                        match crate::audio_tags::remove_cover(&path, &ext) {
                                            Ok(n) => removed += n,
                                            Err(e) => failed.push(format!("{}: {e}", file_name(&path))),
                                        }
                                        self.reload_file(*i);
                                    }
                                    self.load_current();
                                    self.message = format!("{}{removed}", bi("已删除封面数：", "Covers removed: "));
                                    if let Some(first) = failed.first() {
                                        self.message.push_str(&format!(" — {first}"));
                                    }
                                    out.changed = removed > 0;
                                }
                            });
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(bi("保存当前文件", "Save current file")).clicked() {
                                    let mut sets = Vec::new();
                                    let mut deletes = Vec::new();
                                    for (i, (key, _)) in AUDIO_FIELDS.iter().enumerate() {
                                        if self.remove[i] {
                                            deletes.push((*key).to_string());
                                        } else if self.drafts[i] != Self::original_value(&file, key)
                                            && !self.drafts[i].trim().is_empty()
                                        {
                                            sets.push(((*key).to_string(), self.drafts[i].trim().to_string()));
                                        }
                                    }
                                    self.merge_custom(&mut sets, &mut deletes);
                                    let path = file.path.clone();
                                    let ext = ext_with_dot(&path);
                                    match crate::audio_tags::apply_tags(&path, &ext, &sets, &deletes) {
                                        Ok(n) => {
                                            self.message = format!("{} {n}", bi("已修改字段数：", "Fields changed: "));
                                            self.reload_file(self.current);
                                            self.load_current();
                                            out.changed = true;
                                        }
                                        Err(e) => self.message = e,
                                    }
                                }
                                if ui.button(bi("写入全部勾选文件", "Write to all selected")).clicked() {
                                    let mut ok = 0usize;
                                    let mut failed = Vec::new();
                                    let targets: Vec<usize> = self.files.iter().enumerate().filter(|(_, f)| f.selected).map(|(i, _)| i).collect();
                                    let mut base_sets: Vec<(String, String)> = AUDIO_FIELDS.iter().enumerate()
                                        .filter(|(idx, _)| !self.remove[*idx] && !self.drafts[*idx].trim().is_empty())
                                        .map(|(idx, (key, _))| ((*key).to_string(), self.drafts[idx].trim().to_string()))
                                        .collect();
                                    let mut base_deletes: Vec<String> = AUDIO_FIELDS.iter().enumerate()
                                        .filter(|(idx, _)| self.remove[*idx])
                                        .map(|(_, (key, _))| (*key).to_string())
                                        .collect();
                                    self.merge_custom(&mut base_sets, &mut base_deletes);
                                    for i in &targets {
                                        let path = self.files[*i].path.clone();
                                        let ext = ext_with_dot(&path);
                                        match crate::audio_tags::apply_tags(&path, &ext, &base_sets, &base_deletes) {
                                            Ok(_) => ok += 1,
                                            Err(e) => failed.push(format!("{}: {e}", file_name(&path))),
                                        }
                                    }
                                    for i in &targets { self.reload_file(*i); }
                                    self.load_current();
                                    self.message = format!("{} {ok}；{} {}", bi("成功", "ok"), failed.len(), bi("失败", "failed"));
                                    if let Some(first) = failed.first() { self.message.push_str(&format!(" — {first}")); }
                                    out.changed = ok > 0;
                                }
                            });
                            ui.label(bi(
                                "提示：留空且未勾选“删除”的字段不会改动；自定义字段可写任意标签名（如 lyrics、director、description）；“写入全部”会用上方非空值覆盖所选文件。",
                                "Blank fields are ignored unless Delete is checked. Custom field accepts any tag name (e.g. lyrics, director, description). 'Write to all' applies non-empty values to selected files.",
                            ));
                            ui.separator();
                            egui::ScrollArea::vertical().id_salt("audio_raw_tags").max_height(100.0).show(ui, |ui| {
                                for tag in &file.tags {
                                    ui.label(format!("{} = {}", tag.name, tag.value));
                                }
                                if file.tags.is_empty() {
                                    ui.label(bi("这个文件没有可读取的标签。", "No readable tags."));
                                }
                            });
                        } else {
                            ui.label(bi("没有可编辑文件。", "No file selected."));
                        }
                            });
                    });
                });
            });
            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(bi("关闭", "Close")).clicked() {
                        out.close = true;
                    }
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                });
            });
        });
        if !open {
            out.close = true;
        }
    }
}

// ===========================================================================
// Search
// ===========================================================================

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

enum SearchEvent {
    Found(SearchHit),
    Progress(usize),
    Done { scanned: usize, truncated: bool },
}

pub struct SearchDialog {
    root: String,
    pattern: String,
    content: String,
    recursive: bool,
    include_dirs: bool,
    case_sensitive: bool,
    hits: Vec<SearchHit>,
    selected: usize,
    scanning: bool,
    scanned: usize,
    truncated: bool,
    receiver: Option<Receiver<SearchEvent>>,
    cancel: Option<Arc<AtomicBool>>,
    focus: bool,
}

impl SearchDialog {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root: pretty_path(&root),
            pattern: "*".into(),
            content: String::new(),
            recursive: true,
            include_dirs: false,
            case_sensitive: false,
            hits: Vec::new(),
            selected: 0,
            scanning: false,
            scanned: 0,
            truncated: false,
            receiver: None,
            cancel: None,
            focus: true,
        }
    }

    fn poll(&mut self) {
        let Some(rx) = self.receiver.as_ref() else { return };
        let mut done = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                SearchEvent::Found(hit) => self.hits.push(hit),
                SearchEvent::Progress(n) => self.scanned = n,
                SearchEvent::Done { scanned, truncated } => {
                    self.scanned = scanned;
                    self.truncated = truncated;
                    done = true;
                }
            }
        }
        if done {
            self.scanning = false;
            self.receiver = None;
            self.cancel = None;
        }
    }

    fn start(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        self.hits.clear();
        self.selected = 0;
        self.scanned = 0;
        self.truncated = false;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = cancel.clone();
        let root = PathBuf::from(self.root.trim());
        let pattern = self.pattern.trim().to_string();
        let content = self.content.trim().to_string();
        let recursive = self.recursive;
        let include_dirs = self.include_dirs;
        let case_sensitive = self.case_sensitive;
        std::thread::spawn(move || {
            search_worker(root, pattern, content, recursive, include_dirs, case_sensitive, tx, thread_cancel);
        });
        self.receiver = Some(rx);
        self.cancel = Some(cancel);
        self.scanning = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        self.poll();
        if self.scanning {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [820.0, 570.0], [500.0, 340.0]);
        constrain_window(
            egui::Window::new(bi("搜索文件", "Search Files"))
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            let full = ui.max_rect();
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 42.0),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), 142.0));
            let summary_rect = egui::Rect::from_min_size(
                egui::pos2(full.left(), header_rect.bottom() + 2.0),
                Vec2::new(full.width(), 28.0),
            );
            let results_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), summary_rect.bottom() + 3.0),
                egui::pos2(full.right(), footer_rect.top() - 5.0),
            );
            ui.allocate_ui_at_rect(header_rect, |ui| {
            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut submit = false;
            egui::ScrollArea::horizontal()
                .id_salt("search_form_scroll")
                .max_height(92.0)
                .show(ui, |ui| {
                egui::Grid::new("search_form")
                    .num_columns(2)
                    .spacing([10.0, 7.0])
                    .show(ui, |ui| {
                        ui.label(bi("搜索位置", "Search in"));
                        let root_id = ui.next_auto_id();
                        let root_resp = crate::text_menu::singleline(ui, root_id, &mut self.root, |e| {
                            e.desired_width(520.0)
                        });
                        submit |= root_resp.has_focus() && enter_pressed;
                        ui.end_row();
                        ui.label(bi("文件名（输入部分文字或 * ?；多个用 ; 分隔）", "File name (partial text or * ?; use ; for more)"));
                        let pattern_id = ui.next_auto_id();
                        let resp = crate::text_menu::singleline(ui, pattern_id, &mut self.pattern, |e| {
                            e.desired_width(520.0)
                        });
                        if self.focus {
                            resp.request_focus();
                            self.focus = false;
                        }
                        submit |= resp.has_focus() && enter_pressed;
                        ui.end_row();
                        ui.label(bi("文件内容包含（可选）", "Containing text"));
                        let content_id = ui.next_auto_id();
                        let content_resp = crate::text_menu::singleline(ui, content_id, &mut self.content, |e| {
                            e.desired_width(520.0)
                        });
                        submit |= content_resp.has_focus() && enter_pressed;
                        ui.end_row();
                    });
                });
                if submit {
                    self.start();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.recursive, bi("包含子文件夹", "Subfolders"));
                    ui.checkbox(&mut self.include_dirs, bi("搜索文件夹名", "Include folders"));
                    ui.checkbox(&mut self.case_sensitive, bi("区分大小写", "Case sensitive"));
                    if ui.button(if self.scanning { bi("重新搜索", "Search again") } else { bi("开始搜索", "Search") }).clicked() {
                        self.start();
                    }
                    if ui.add_enabled(self.scanning, egui::Button::new(bi("停止", "Stop"))).clicked() {
                        if let Some(cancel) = &self.cancel {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                });
            });
            ui.allocate_ui_at_rect(summary_rect, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} {} · {} {}",
                        self.hits.len(),
                        bi("个结果", "results"),
                        self.scanned,
                        bi("项已检查", "scanned")
                    ));
                    if self.scanning {
                        ui.add(egui::Spinner::new());
                    }
                    if self.truncated {
                        ui.colored_label(
                            egui::Color32::from_rgb(0xB0, 0x60, 0x20),
                            bi("达到结果或检查上限，已提前停止。", "Result/scan limit reached."),
                        );
                    }
                });
            });
            ui.allocate_ui_at_rect(results_rect, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("search_results")
                        .max_height((results_rect.height() - 16.0).max(24.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Grid::new("search_result_grid")
                                .num_columns(3)
                                .striped(true)
                                .min_col_width(80.0)
                                .show(ui, |ui| {
                                    ui.label(bi("名称", "Name"));
                                    ui.label(bi("位置", "Location"));
                                    ui.label(bi("大小", "Size"));
                                    ui.end_row();
                                    for (i, hit) in self.hits.iter().enumerate() {
                                        let selected = i == self.selected;
                                        let resp = ui.selectable_label(selected, &hit.name);
                                        if resp.clicked() {
                                            self.selected = i;
                                        }
                                        if resp.double_clicked() {
                                            out.navigate = Some(hit.path.clone());
                                        }
                                        if let Some(parent) = hit.path.parent() {
                                            ui.label(pretty_path(parent));
                                        } else {
                                            ui.label("");
                                        }
                                        ui.label(if hit.is_dir {
                                            "<DIR>".to_string()
                                        } else {
                                            format_size_auto(hit.size)
                                        });
                                        ui.end_row();
                                    }
                                });
                        });
                });
            });
            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.hits.is_empty(), egui::Button::new(bi("定位到文件", "Reveal in pane"))).clicked() {
                        out.navigate = self.hits.get(self.selected).map(|h| h.path.clone());
                    }
                    if ui.add_enabled(!self.hits.is_empty(), egui::Button::new(bi("在系统资源管理器中显示", "Show in Explorer"))).clicked() {
                        if let Some(hit) = self.hits.get(self.selected) {
                            out.reveal = Some(hit.path.clone());
                        }
                    }
                    if ui.button(bi("关闭", "Close")).clicked() {
                        out.close = true;
                    }
                });
            });
        });
        if !open {
            out.close = true;
        }
        if out.close {
            if let Some(cancel) = &self.cancel {
                cancel.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn search_worker(
    root: PathBuf,
    pattern: String,
    content: String,
    recursive: bool,
    include_dirs: bool,
    case_sensitive: bool,
    tx: Sender<SearchEvent>,
    cancel: Arc<AtomicBool>,
) {
    let patterns = search_patterns(&pattern);
    let needle = if case_sensitive { content.clone() } else { content.to_lowercase() };
    let mut stack = vec![root];
    let mut scanned = 0usize;
    let mut found = 0usize;
    let mut truncated = false;
    'outer: while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) { break; }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if cancel.load(Ordering::Relaxed) { break 'outer; }
            scanned += 1;
            if scanned % 200 == 0 {
                let _ = tx.send(SearchEvent::Progress(scanned));
            }
            if scanned > 100_000 || found >= 5_000 {
                truncated = true;
                break 'outer;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let name_matches = patterns.iter().any(|p| wildcard_match(&name, p, case_sensitive));
            if is_dir {
                if recursive {
                    let is_link = std::fs::symlink_metadata(&path)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false);
                    if !is_link {
                        stack.push(path.clone());
                    }
                }
                if include_dirs && name_matches && needle.is_empty() {
                    let _ = tx.send(SearchEvent::Found(SearchHit {
                        path,
                        name,
                        is_dir: true,
                        size: 0,
                        modified: meta.and_then(|m| m.modified().ok()).or(None),
                    }));
                    found += 1;
                }
                continue;
            }
            if !name_matches {
                continue;
            }
            if !needle.is_empty() && !file_contains_text(&path, &needle, case_sensitive) {
                continue;
            }
            let _ = tx.send(SearchEvent::Found(SearchHit {
                path,
                name,
                is_dir: false,
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: meta.and_then(|m| m.modified().ok()).or(None),
            }));
            found += 1;
        }
    }
    let _ = tx.send(SearchEvent::Done { scanned, truncated });
}

fn file_contains_text(path: &Path, needle: &str, case_sensitive: bool) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if meta.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else { return false };
    if bytes.iter().take(4096).any(|b| *b == 0) {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes);
    if case_sensitive {
        text.contains(needle)
    } else {
        text.to_lowercase().contains(needle)
    }
}

fn search_patterns(pattern: &str) -> Vec<String> {
    let mut patterns: Vec<String> = pattern
        .split([';', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s == "*" || s == "*.*" {
                "*".to_string()
            } else if s.contains('*') || s.contains('?') {
                s.to_string()
            } else {
                format!("*{s}*")
            }
        })
        .collect();
    if patterns.is_empty() {
        patterns.push("*".to_string());
    }
    patterns
}

fn wildcard_match(name: &str, pattern: &str, case_sensitive: bool) -> bool {
    let name = if case_sensitive { name.to_string() } else { name.to_lowercase() };
    let pattern = if case_sensitive { pattern.to_string() } else { pattern.to_lowercase() };
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let mut dp = vec![false; n.len() + 1];
    dp[0] = true;
    for pc in p {
        let mut next = vec![false; n.len() + 1];
        if pc == '*' {
            next[0] = dp[0];
            for j in 1..=n.len() {
                next[j] = dp[j] || next[j - 1];
            }
        } else {
            for j in 1..=n.len() {
                next[j] = dp[j - 1] && (pc == '?' || pc == n[j - 1]);
            }
        }
        dp = next;
    }
    dp[n.len()]
}

// ===========================================================================
// Folder compare & sync
// ===========================================================================

pub struct CompareDialog {
    left: PathBuf,
    right: PathBuf,
    by: crate::compare::CompareBy,
    recursive: bool,
    rows: Vec<crate::compare::Row>,
    checked: HashSet<usize>,
    status: String,
    focus_new: bool,
}

impl CompareDialog {
    pub fn new(left: PathBuf, right: PathBuf) -> Self {
        let mut d = Self {
            left,
            right,
            by: crate::compare::CompareBy::SizeAndTime,
            recursive: true,
            rows: Vec::new(),
            checked: HashSet::new(),
            status: String::new(),
            focus_new: true,
        };
        d.rescan();
        d
    }

    fn rescan(&mut self) {
        self.rows = crate::compare::compare(&self.left, &self.right, self.by, self.recursive);
        self.checked = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.diff != crate::compare::Diff::Same)
            .map(|(i, _)| i)
            .collect();
        let (same, diff, lo, ro) = self.counts();
        self.status = bi(
            &format!("{same} 相同 · {diff} 不同 · {lo} 仅左 · {ro} 仅右"),
            &format!("{same} same · {diff} different · {lo} left only · {ro} right only"),
        )
        .to_string();
    }

    fn counts(&self) -> (usize, usize, usize, usize) {
        use crate::compare::Diff::*;
        let mut same = 0;
        let mut diff = 0;
        let mut lo = 0;
        let mut ro = 0;
        for r in &self.rows {
            match r.diff {
                Same => same += 1,
                Different => diff += 1,
                LeftOnly => lo += 1,
                RightOnly => ro += 1,
            }
        }
        (same, diff, lo, ro)
    }

    fn checked_rows(&self) -> Vec<crate::compare::Row> {
        let mut idx: Vec<usize> = self.checked.iter().copied().collect();
        idx.sort_unstable();
        idx.into_iter()
            .filter_map(|i| self.rows.get(i).cloned())
            .collect()
    }

    fn request_sync(&self, out: &mut ToolOutput, to_right: bool) {
        let rows = self.checked_rows();
        if rows.is_empty() {
            out.message = Some(bi("没有选中要同步的项目", "Nothing selected to sync").to_string());
            return;
        }
        let plan = crate::compare::sync_plan(&rows, &self.left, &self.right, to_right, false);
        if plan.is_empty() {
            out.message = Some(bi("选中的项目无需同步", "Selected items need no sync").to_string());
            return;
        }
        let n = plan.len();
        out.sync = Some(plan);
        out.message = Some(bi(
            &format!("已安排 {n} 项同步操作"),
            &format!("Queued {n} sync operations"),
        )
        .to_string());
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [1000.0, 680.0], [620.0, 420.0]);
        let title = bi("对比与同步文件夹", "Compare and sync folders").to_string();
        let mut close_clicked = false;
        constrain_window(
            egui::Window::new(&title)
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(bi("左侧：", "Left:")).strong());
                ui.label(pretty_path(&self.left));
                ui.label(egui::RichText::new("   ⇄   ").weak());
                ui.label(egui::RichText::new(bi("右侧：", "Right:")).strong());
                ui.label(pretty_path(&self.right));
            });
            ui.horizontal(|ui| {
                ui.label(bi("比较方式：", "Compare by:"));
                egui::ComboBox::from_id_salt("cmp_by")
                    .selected_text(if lang::cur() == lang::Lang::Zh {
                        self.by.label()
                    } else {
                        self.by.label_en()
                    })
                    .show_ui(ui, |ui| {
                        for b in crate::compare::CompareBy::ALL {
                            let name = if lang::cur() == lang::Lang::Zh { b.label() } else { b.label_en() };
                            if ui.selectable_label(self.by == b, name).clicked() {
                                self.by = b;
                                self.rescan();
                            }
                        }
                    });
                if ui.checkbox(&mut self.recursive, bi("包含子文件夹", "Include subfolders")).changed() {
                    self.rescan();
                }
                if ui.button(bi("重新对比", "Rescan")).clicked() {
                    self.rescan();
                }
                ui.label(egui::RichText::new(&self.status).weak().small());
            });
            ui.separator();

            let en = lang::cur() == lang::Lang::En;
            let all_checked = !self.rows.is_empty() && self.checked.len() == self.rows.len();
            let mut toggle_all = None;
            ui.horizontal(|ui| {
                let mut head = all_checked;
                if ui.checkbox(&mut head, bi("全选", "Select all")).clicked() {
                    toggle_all = Some(head);
                }
                ui.label(egui::RichText::new(bi("选择要同步的行，然后用下方按钮决定方向", "Select rows, then choose a sync direction below")).weak().small());
            });
            if let Some(on) = toggle_all {
                if on {
                    self.checked = (0..self.rows.len()).collect();
                } else {
                    self.checked.clear();
                }
            }

            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .id_salt("cmp_rows")
                .show(ui, |ui| {
                    for (i, row) in self.rows.iter().enumerate() {
                        let mut checked = self.checked.contains(&i);
                        let (badge, color) = {
                            let dark = crate::theme::is_dark();
                            let color = match row.diff {
                                crate::compare::Diff::LeftOnly => if dark {
                                    egui::Color32::from_rgb(0xFF, 0x69, 0x61)
                                } else {
                                    egui::Color32::from_rgb(0xD7, 0x00, 0x15)
                                },
                                crate::compare::Diff::RightOnly => if dark {
                                    egui::Color32::from_rgb(0x0A, 0x84, 0xFF)
                                } else {
                                    egui::Color32::from_rgb(0x00, 0x7A, 0xFF)
                                },
                                crate::compare::Diff::Different => if dark {
                                    egui::Color32::from_rgb(0xFF, 0x9F, 0x0A)
                                } else {
                                    egui::Color32::from_rgb(0xB0, 0x6A, 0x00)
                                },
                                crate::compare::Diff::Same => if dark {
                                    egui::Color32::from_rgb(0x98, 0x98, 0x9D)
                                } else {
                                    egui::Color32::from_rgb(0x6E, 0x6E, 0x73)
                                },
                            };
                            (row.diff.label(), color)
                        };
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").clicked() {
                                if checked {
                                    self.checked.insert(i);
                                } else {
                                    self.checked.remove(&i);
                                }
                            }
                            ui.label(egui::RichText::new(if en { badge } else { badge }).color(color).strong());
                            ui.label(&row.rel);
                            let ls = row.left.as_ref().map(|m| if m.is_dir { "<DIR>".to_string() } else { format_size_auto(m.size) }).unwrap_or_default();
                            let rs = row.right.as_ref().map(|m| if m.is_dir { "<DIR>".to_string() } else { format_size_auto(m.size) }).unwrap_or_default();
                            ui.label(egui::RichText::new(format!("{ls:>10}")).monospace().color(crate::theme::current().text_dim));
                            ui.label(egui::RichText::new(" | ").color(crate::theme::current().text_muted));
                            ui.label(egui::RichText::new(format!("{rs:>10}")).monospace().color(crate::theme::current().text_dim));
                        });
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(bi("⇢ 左 → 右：复制/删除", "⇢ Left → Right: copy/delete")).clicked() {
                    self.request_sync(out, true);
                }
                if ui.button(bi("⇠ 左 ← 右：复制/删除", "⇠ Left ← Right: copy/delete")).clicked() {
                    self.request_sync(out, false);
                }
                if ui.button(bi("取消", "Cancel")).clicked() {
                    close_clicked = true;
                }
            });
            let _ = &self.focus_new;
        });
        if !open || close_clicked {
            out.close = true;
        }
    }
}

// ===========================================================================
// Shared window result
// ===========================================================================

#[derive(Default)]
pub struct ToolOutput {
    pub changed: bool,
    pub close: bool,
    pub navigate: Option<PathBuf>,
    pub reveal: Option<PathBuf>,
    pub message: Option<String>,
    pub sync: Option<Vec<crate::compare::SyncOp>>,
    /// (items, permanent) — delete selected files through the app's dialogs.
    pub delete: Option<(Vec<PathBuf>, bool)>,
    /// (items, moving) — copy or move selected files to the other pane.
    pub transfer: Option<(Vec<PathBuf>, bool)>,
    pub copy_path: Option<Vec<PathBuf>>,
    pub open: Option<PathBuf>,
    pub properties: Option<Vec<PathBuf>>,
    /// The fast-search mode badge was clicked: toggle admin / normal mode.
    pub switch_privilege_mode: bool,
}

pub enum ToolWindow {
    Rename(RenameDialog),
    Audio(AudioDialog),
    Search(SearchDialog),
    Compare(CompareDialog),
    FastSearch(crate::fast_search_ui::FastSearchDialog),
    DiskUsage(crate::disk_usage_ui::DiskUsageDialog),
}

impl ToolWindow {
    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        match self {
            Self::Rename(d) => d.show(ctx, out),
            Self::Audio(d) => d.show(ctx, out),
            Self::Search(d) => d.show(ctx, out),
            Self::Compare(d) => d.show(ctx, out),
            Self::FastSearch(d) => d.show(ctx, out),
            Self::DiskUsage(d) => d.show(ctx, out),
        }
    }
}

pub fn start_properties_stats(
    paths: &[PathBuf],
) -> Option<std::sync::mpsc::Receiver<(usize, usize, u64)>> {
    if !paths.iter().any(|p| p.is_dir()) {
        return None;
    }
    let roots = paths.to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        let mut stack: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        while let Some(dir) = stack.pop() {
            if !seen.insert(dir.clone()) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    dirs += 1;
                    stack.push(entry.path());
                } else if ft.is_file() {
                    files += 1;
                    if let Ok(m) = entry.metadata() {
                        bytes += m.len();
                    }
                }
            }
        }
        for path in roots.iter().filter(|p| p.is_file()) {
            files += 1;
            bytes += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        }
        let _ = tx.send((files, dirs, bytes));
    });
    Some(rx)
}

pub fn properties_text(
    paths: &[PathBuf],
    stats: Option<(usize, usize, u64)>,
) -> Vec<(String, String)> {
    if paths.len() != 1 {
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        for path in paths {
            if path.is_dir() {
                dirs += 1;
            } else {
                files += 1;
                bytes += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            }
        }
        if let Some((f, d, b)) = stats {
            files = f;
            dirs += d;
            bytes = b;
        }
        let mut rows = vec![
            (bi("选中项目", "Selected items").into(), paths.len().to_string()),
            (bi("文件", "Files").into(), files.to_string()),
            (bi("文件夹", "Folders").into(), dirs.to_string()),
            (
                bi("文件总大小（含子文件夹）", "Total bytes (with subfolders)").into(),
                format_size_auto(bytes),
            ),
        ];
        if stats.is_none() && paths.iter().any(|p| p.is_dir()) {
            rows.push((bi("统计", "Scanning").into(), bi("正在统计子文件夹…", "Scanning subfolders…").into()));
        }
        return rows;
    }
    let path = &paths[0];
    let meta = std::fs::metadata(path);
    let mut rows = vec![
        (bi("名称", "Name").into(), file_name(path)),
        (bi("位置", "Location").into(), path.parent().map(|p| pretty_path(p)).unwrap_or_default()),
        (bi("完整路径", "Full path").into(), pretty_path(path)),
        (
            bi("类型", "Type").into(),
            if path.is_dir() {
                bi("文件夹", "Folder").into()
            } else {
                crate::model::type_for_ext(&path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default())
            },
        ),
    ];
    if let Ok(meta) = meta {
        if meta.is_dir() {
            match stats {
                Some((files, dirs, bytes)) => {
                    rows.push((
                        bi("大小（含子文件夹）", "Size (with subfolders)").into(),
                        format!("{} ({files} 个文件, {dirs} 个子文件夹)", format_size_auto(bytes)),
                    ));
                }
                None => rows.push((
                    bi("大小（含子文件夹）", "Size (with subfolders)").into(),
                    bi("正在统计…", "Scanning…").into(),
                )),
            }
        } else {
            rows.push((
                bi("大小", "Size").into(),
                format!("{} ({})", meta.len(), format_size_auto(meta.len())),
            ));
        }
        if let Ok(t) = meta.modified() {
            rows.push((bi("修改时间", "Modified").into(), format_time(Some(t))));
        }
        if let Ok(t) = meta.created() {
            rows.push((bi("创建时间", "Created").into(), format_time(Some(t))));
        }
        if let Ok(t) = meta.accessed() {
            rows.push((bi("访问时间", "Accessed").into(), format_time(Some(t))));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            let attrs = meta.file_attributes();
            let mut flags = Vec::new();
            if attrs & 0x1 != 0 { flags.push(bi("只读", "Read-only")); }
            if attrs & 0x2 != 0 { flags.push(bi("隐藏", "Hidden")); }
            if attrs & 0x4 != 0 { flags.push(bi("系统", "System")); }
            if attrs & 0x20 != 0 { flags.push(bi("存档", "Archive")); }
            if !flags.is_empty() {
                rows.push((bi("属性", "Attributes").into(), flags.join(", ")));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_patterns_cover_common_search_forms() {
        assert!(wildcard_match("report 2024.txt", "*.txt", false));
        assert!(wildcard_match("REPORT.TXT", "report.*", false));
        assert!(!wildcard_match("report.pdf", "*.txt", false));
        assert!(wildcard_match("a1.mp3", "a?.mp3", false));
        assert!(wildcard_match("中 文.txt", "*文*", false));
        assert!(!wildcard_match("A.txt", "a.txt", true));
    }

    #[test]
    fn same_new_name_in_different_folders_is_not_a_conflict() {
        let base = std::env::temp_dir().join(format!("df-rename-cross-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let a = base.join("A");
        let b = base.join("B");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("one.txt"), b"x").unwrap();
        std::fs::write(b.join("one.txt"), b"x").unwrap();
        let rules = vec![RuleItem {
            enabled: true,
            rule: RenameRule::Replace(crate::rename_engine::ReplaceRule {
                find: "one".into(),
                replace: "two".into(),
                ..Default::default()
            }),
        }];
        let items = plan_rename(
            &[a.join("one.txt"), b.join("one.txt")],
            &rules,
            &RenameOptions::default(),
        );
        assert_eq!(items.len(), 2);
        assert!(
            items.iter().all(|i| i.status == "ok"),
            "{:?}",
            items
                .iter()
                .map(|i| (i.original.clone(), i.message.clone()))
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn partial_file_names_become_contains_patterns() {
        assert_eq!(search_patterns("report"), vec!["*report*"]);
        assert_eq!(search_patterns("*.txt"), vec!["*.txt"]);
        assert_eq!(search_patterns("a;b|c"), vec!["*a*", "*b*", "*c*"]);
        assert_eq!(search_patterns("  "), vec!["*"]);
        assert!(wildcard_match("2024 report.txt", &search_patterns("report")[0], false));
    }

    #[test]
    fn rename_validation_protects_extensions_and_windows_names() {
        assert!(validate_new_name("a.txt", "b.txt", false, false).is_ok());
        assert!(validate_new_name("a.txt", "b.mp3", false, false).is_err());
        assert!(validate_new_name("a.txt", "b.mp3", true, false).is_ok());
        assert!(validate_new_name("a.txt", "bad:name.txt", true, false).is_err());
        assert!(validate_new_name("a.txt", "CON.txt", true, false).is_err());
        // 文件夹名带点不当作扩展名限制。
        assert!(validate_new_name("v1.2", "v2.0", false, true).is_ok());
    }

    #[test]
    fn expand_rename_paths_skips_os_metadata_but_keeps_roots() {
        let base = std::env::temp_dir().join(format!("df-rename-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(base.join("a.txt"), b"x").unwrap();
        std::fs::write(sub.join("b.txt"), b"x").unwrap();
        std::fs::write(sub.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
        std::fs::write(sub.join("Thumbs.db"), b"x").unwrap();
        std::fs::write(sub.join("ehthumbs.db"), b"x").unwrap();
        std::fs::write(sub.join(".DS_Store"), b"x").unwrap();

        let out = expand_rename_paths(&[base.clone()], true);
        let names: Vec<String> = out.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
        assert!(names.iter().any(|n| n == "a.txt"), "visible file kept: {names:?}");
        assert!(names.iter().any(|n| n == "b.txt"), "nested visible file kept: {names:?}");
        assert!(names.iter().any(|n| n == "sub"), "subfolder kept: {names:?}");
        for junk in ["desktop.ini", "Thumbs.db", "ehthumbs.db", ".DS_Store"] {
            assert!(!names.iter().any(|n| n.eq_ignore_ascii_case(junk)), "{junk} must be filtered: {names:?}");
        }

        let root_ini = base.join("desktop.ini");
        std::fs::write(&root_ini, b"x").unwrap();
        let out2 = expand_rename_paths(&[root_ini.clone()], true);
        assert!(out2.iter().any(|p| p == &root_ini), "explicitly chosen root kept: {out2:?}");

        let _ = std::fs::remove_dir_all(&base);
    }
}