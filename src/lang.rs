//! Interface wording, in Chinese and in English.
//!
//! Two things are separate here, and it is worth keeping them apart:
//!
//! * **What language the buttons and menus are written in.** This module. Every visible
//!   phrase is one entry in [`TABLE`], with its Chinese text and its English text side by
//!   side, so a missing translation is impossible to add by accident – the table would not
//!   compile. The person picks a language in the menu bar and the whole interface follows.
//! * **Which letter shapes are used to draw it.** That is `app::build_fonts`, which loads a
//!   Latin font and a Chinese-capable font from the operating system. Chinese words below are
//!   only text; the drawing is the font's job.
//!
//! The original program keeps the text of its interface in its own string tables and lets
//! people pick a font per area; FilePilot keeps this one table and one font fallback chain.
//!
//! The current language lives in one process-wide cell. That is deliberate: the alternative
//! is to pass a language argument through every drawing function, which buys nothing for a
//! single-window program.

use std::sync::atomic::{AtomicU8, Ordering};

/// The language the interface is drawn in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    /// 中文
    Zh,
    /// English
    En,
}

impl Lang {
    /// Both languages, in the order the menu offers them.
    pub const ALL: [Lang; 2] = [Lang::Zh, Lang::En];

    /// The language's own name, written in itself – never translated.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Zh => "中文",
            Lang::En => "English",
        }
    }

    fn code(self) -> u8 {
        match self {
            Lang::Zh => 0,
            Lang::En => 1,
        }
    }

    fn from_code(code: u8) -> Lang {
        if code == 1 {
            Lang::En
        } else {
            Lang::Zh
        }
    }
}

/// One phrase the interface can show.
///
/// The names are English because they are code; only the text in [`TABLE`] is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    // --- the menu bar itself
    MenuFile,
    MenuEdit,
    MenuView,
    MenuGo,
    MenuTools,
    MenuLanguage,
    MenuHelp,
    // --- File
    NewFolder,
    NewTab,
    CloseTab,
    Rename,
    Delete,
    Exit,
    // --- Edit
    Cut,
    Copy,
    Paste,
    CopyToOther,
    MoveToOther,
    SelectAll,
    InvertSelection,
    CopyPathAsText,
    // --- View
    SortBy,
    FoldersFirst,
    NaturalSort,
    Refresh,
    DualPane,
    FolderTree,
    ShowHidden,
    CalculateSizes,
    // --- Go
    Back,
    Forward,
    Up,
    HomeFolder,
    ThisComputer,
    TypePath,
    QuickAccess,
    NoRecentFolders,
    Subfolders,
    // --- Tools / Help
    ConflictPolicyTitle,
    PolicyRename,
    PolicyReplace,
    PolicySkip,
    About,
    AboutText,
    // --- the language menu
    Chinese,
    English,
    // --- buttons
    BtnNew,
    BtnCopy,
    BtnMove,
    BtnDelete,
    BtnDetails,
    BtnList,
    BtnIcons,
    BtnTiles,
    BtnThumbs,
    BtnDual,
    BtnHidden,
    BtnSizes,
    // --- header of the details list
    ColName,
    ColSize,
    ColType,
    ColModified,
    EmptyFolder,
    EmptyHint,
    NoMatch,
    NoMatchHint,
    // --- item menu
    Open,
    OpenFile,
    OpenInNewTab,
    OpenWith,
    ChooseAnotherApp,
    CopyFullPath,
    ShowInFileManager,
    // --- status strip
    FilterHint,
    // --- dialogs
    NewFolderTitle,
    RenameTitle,
    DeleteTitle,
    PathTitle,
    PathPrompt,
    Create,
    Go,
    SkipExisting,
    KeepBoth,
    ConflictTitle,
    Ok,
    Cancel,
    ChooseAppTitle,
    ChooseAppHint,
    SearchApps,
    NoAppsFound,
    NameAlreadyUsed,
    NotAFolder,
    // --- short messages (the toast at the bottom, and small dialogs)
    NothingSelected,
    ClipboardEmpty,
    WaitForJob,
    NoFoldersHere,
    PathCopied,
    SelectOneToRename,
    FoldersHeader,
    FontMissing,
    FontNoGlyphs,
    UnnamedDevice,
    /// Undo the most recent delete from the Recycle Bin.
    Undo,
}

/// The table: key, Chinese, English.
///
/// A phrase may contain `{}` where a number or a name goes; see the `format!` at the call site.
const TABLE: &[(Key, &str, &str)] = &[
    (Key::MenuFile, "文件", "File"),
    (Key::MenuEdit, "编辑", "Edit"),
    (Key::MenuView, "视图", "View"),
    (Key::MenuGo, "转到", "Go"),
    (Key::MenuTools, "工具", "Tools"),
    (Key::MenuLanguage, "语言", "Language"),
    (Key::MenuHelp, "关于", "About"),
    (Key::NewFolder, "新建文件夹…", "New Folder…"),
    (Key::NewTab, "新建标签页", "New Tab"),
    (Key::CloseTab, "关闭标签页", "Close Tab"),
    (Key::Rename, "重命名…", "Rename…"),
    (Key::Delete, "删除…", "Delete…"),
    (Key::Exit, "退出", "Exit"),
    (Key::Cut, "剪切", "Cut"),
    (Key::Copy, "复制", "Copy"),
    (Key::Paste, "粘贴", "Paste"),
    (Key::CopyToOther, "复制到另一个窗口", "Copy to Other Pane"),
    (Key::MoveToOther, "移动到另一个窗口", "Move to Other Pane"),
    (Key::SelectAll, "全选", "Select All"),
    (Key::InvertSelection, "反向选择", "Invert Selection"),
    (Key::CopyPathAsText, "复制路径为文本", "Copy Path as Text"),
    (Key::SortBy, "排序方式", "Sort By"),
    (Key::FoldersFirst, "文件夹排在前面", "Folders First"),
    (Key::NaturalSort, "按数字大小排序", "Natural Number Sort"),
    (Key::Refresh, "刷新", "Refresh"),
    (Key::DualPane, "双窗口", "Dual Pane"),
    (Key::FolderTree, "文件夹树", "Folder Tree"),
    (Key::ShowHidden, "显示隐藏和系统文件", "Show Hidden and System Files"),
    (Key::CalculateSizes, "计算文件夹大小", "Calculate Folder Sizes"),
    (Key::Back, "后退", "Back"),
    (Key::Forward, "前进", "Forward"),
    (Key::Up, "上一层", "Up"),
    (Key::HomeFolder, "主目录", "Home Folder"),
    (Key::ThisComputer, "此电脑", "This Computer"),
    (Key::TypePath, "输入路径…", "Type a Path…"),
    (Key::QuickAccess, "快速访问", "Quick access"),
    (Key::NoRecentFolders, "还没有访问记录", "No recent folders yet"),
    (Key::Subfolders, "子文件夹", "Subfolders"),
    (Key::ConflictPolicyTitle, "同名文件怎么处理", "When a File Name Already Exists"),
    (Key::PolicyRename, "两个都保留（新文件改名）", "Keep Both (rename the new file)"),
    (Key::PolicyReplace, "用新文件替换", "Replace the old file"),
    (Key::PolicySkip, "跳过", "Skip"),
    (Key::About, "关于 Directory File", "About Directory File"),
    (
        Key::AboutText,
        "Directory File – 一个用 Rust 写的双窗口文件管理器。\n字体和中文都来自操作系统的字体文件。",
        "Directory File – a dual-pane file manager written in Rust.\nFonts, including Chinese text, come from the operating system.",
    ),
    (Key::Chinese, "中文", "Chinese"),
    (Key::English, "English", "English"),
    (Key::BtnNew, "新建", "New"),
    (Key::BtnCopy, "复制", "Copy"),
    (Key::BtnMove, "移动", "Move"),
    (Key::BtnDelete, "删除", "Delete"),
    (Key::BtnDetails, "详细", "Details"),
    (Key::BtnList, "列表", "List"),
    (Key::BtnIcons, "图标", "Icons"),
    (Key::BtnTiles, "平铺", "Tiles"),
    (Key::BtnThumbs, "缩略图", "Thumbs"),
    (Key::BtnDual, "双窗", "Dual"),
    (Key::BtnHidden, "隐藏", "Hidden"),
    (Key::BtnSizes, "算大小", "Sizes"),
    (Key::ColName, "名称", "Name"),
    (Key::ColSize, "大小", "Size"),
    (Key::ColType, "类型", "Type"),
    (Key::ColModified, "修改时间", "Modified"),
    (Key::EmptyFolder, "这个文件夹是空的", "This folder is empty"),
    (Key::EmptyHint, "把文件拖到这里，或右键新建", "Drop files here, or right-click to create"),
    (Key::NoMatch, "没有符合筛选条件的项目", "No items match the filter"),
    (Key::NoMatchHint, "换个关键词，或清空上方筛选框", "Try another keyword, or clear the filter above"),
    (Key::Open, "打开", "Open"),
    (Key::OpenFile, "打开文件", "Open File"),
    (Key::OpenInNewTab, "在新标签页中打开", "Open in New Tab"),
    (Key::OpenWith, "打开方式", "Open with"),
    (Key::ChooseAnotherApp, "选择其他应用…", "Choose another app..."),
    (Key::CopyFullPath, "复制完整路径", "Copy Full Path"),
    (Key::ShowInFileManager, "在系统文件管理器中显示", "Show in System File Manager"),
    (Key::FilterHint, "筛选", "Filter"),
    (Key::NewFolderTitle, "新建文件夹", "New Folder"),
    (Key::RenameTitle, "重命名", "Rename"),
    (Key::DeleteTitle, "删除", "Delete"),
    (Key::PathTitle, "转到文件夹", "Go to Folder"),
    (Key::PathPrompt, "输入文件夹路径：", "Type a folder path:"),
    (Key::Create, "创建", "Create"),
    (Key::Go, "转到", "Go"),
    (Key::SkipExisting, "跳过已有的", "Skip Existing"),
    (Key::KeepBoth, "两个都保留", "Keep Both"),
    (Key::ConflictTitle, "已经有同名项目", "Items Already Exist"),
    (Key::Ok, "确定", "OK"),
    (Key::Cancel, "取消", "Cancel"),
    (Key::ChooseAppTitle, "选择应用", "Choose an app"),
    (Key::ChooseAppHint, "选择用于打开此文件的应用：", "Pick an app to open this file:"),
    (Key::SearchApps, "搜索应用…", "Search apps..."),
    (Key::NoAppsFound, "没有找到已注册的应用", "No registered apps found"),
    (Key::NameAlreadyUsed, "已经有同名项目了。", "An item with that name already exists."),
    (Key::NotAFolder, "这个文件夹打不开。", "That folder cannot be opened."),
    (
        Key::NothingSelected,
        "没有选中任何项目。",
        "Nothing is selected.",
    ),
    (Key::ClipboardEmpty, "剪贴板是空的。", "The clipboard is empty."),
    (
        Key::WaitForJob,
        "请等当前的任务完成。",
        "Wait for the current job to finish.",
    ),
    (Key::NoFoldersHere, "这里没有文件夹。", "There are no folders here."),
    (Key::PathCopied, "路径已复制成文本。", "Path copied as text."),
    (
        Key::SelectOneToRename,
        "请只选中一个项目再重命名。",
        "Select one item to rename.",
    ),
    (Key::FoldersHeader, "文件夹", "Folders"),
    (
        Key::FontMissing,
        "没有在常见位置找到能显示中文的字体",
        "no font with Chinese letters was found in the usual places",
    ),
    (
        Key::FontNoGlyphs,
        "这套字体画不出中文字",
        "the font set cannot draw Chinese characters",
    ),
    (Key::UnnamedDevice, "未命名设备", "Unnamed device"),
    (Key::Undo, "撤销删除", "Undo Delete"),
];

/// Look a phrase up in one language.
pub fn text(lang: Lang, key: Key) -> &'static str {
    for (k, zh, en) in TABLE {
        if *k == key {
            return if lang == Lang::Zh { zh } else { en };
        }
    }
    // Every Key has a row, so this is unreachable; an empty label is a safer answer than a panic.
    ""
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Set the language the whole interface is drawn in.
pub fn set(lang: Lang) {
    CURRENT.store(lang.code(), Ordering::Relaxed);
}

/// The language chosen now.
pub fn cur() -> Lang {
    Lang::from_code(CURRENT.load(Ordering::Relaxed))
}

/// The phrase in the language chosen now.
pub fn t(key: Key) -> &'static str {
    text(cur(), key)
}

/// Bilingual label for tools added outside the original static phrase table.
pub fn bi<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if cur() == Lang::Zh { zh } else { en }
}

/// The name of a view mode, e.g. 详细 / Details.
pub fn view(v: crate::model::ViewMode) -> &'static str {
    use crate::model::ViewMode::*;
    t(match v {
        Details => Key::BtnDetails,
        List => Key::BtnList,
        Icons => Key::BtnIcons,
        Tiles => Key::BtnTiles,
        Thumbnails => Key::BtnThumbs,
    })
}

/// The name of a sort column, e.g. 名称 / Name.
pub fn sort(k: crate::model::SortKey) -> &'static str {
    use crate::model::SortKey::*;
    t(match k {
        Name => Key::ColName,
        Size => Key::ColSize,
        Type => Key::ColType,
        Modified => Key::ColModified,
    })
}

/// The name of a conflict policy.
pub fn policy(p: crate::ops::ConflictPolicy) -> &'static str {
    use crate::ops::ConflictPolicy::*;
    t(match p {
        Rename => Key::PolicyRename,
        Replace => Key::PolicyReplace,
        Skip => Key::PolicySkip,
    })
}

/// "3 folders, 7 files" / "3 个文件夹，7 个文件".
pub fn folders_files(folders: usize, files: usize) -> String {
    match cur() {
        Lang::Zh => format!("{folders} 个文件夹，{files} 个文件"),
        Lang::En => format!("{folders} folders, {files} files"),
    }
}

/// "12 of 40 items shown" / "显示 40 项中的 12 项".
pub fn shown_of(shown: usize, total: usize) -> String {
    match cur() {
        Lang::Zh => format!("显示 {total} 项中的 {shown} 项"),
        Lang::En => format!("{shown} of {total} items shown"),
    }
}

/// "2 selected" / "已选 2 项".
pub fn selected(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("已选 {n} 项"),
        Lang::En => format!("{n} selected"),
    }
}

/// "In <folder>" / "在 <folder> 中".
pub fn in_folder(folder: &str) -> String {
    match cur() {
        Lang::Zh => format!("在 {folder} 中新建"),
        Lang::En => format!("In {folder}"),
    }
}

/// "… and 3 more" / "……另外 3 个".
pub fn and_more(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("……另外还有 {n} 个"),
        Lang::En => format!("… and {n} more"),
    }
}

/// "3 of these already exist in <folder>." / "其中 3 个在 <folder> 里已经有同名的了。"
pub fn conflict_message(count: usize, folder: &str) -> String {
    match cur() {
        Lang::Zh => format!("其中 {count} 个在 {folder} 里已经有同名的了。"),
        Lang::En => format!("{count} of these already exist in {folder}."),
    }
}

/// "Could not create the folder: <reason>".
pub fn could_not_create(reason: &str) -> String {
    match cur() {
        Lang::Zh => format!("无法创建文件夹：{reason}"),
        Lang::En => format!("Could not create the folder: {reason}"),
    }
}

/// "Could not rename: <reason>".
pub fn could_not_rename(reason: &str) -> String {
    match cur() {
        Lang::Zh => format!("无法重命名：{reason}"),
        Lang::En => format!("Could not rename: {reason}"),
    }
}

/// "Copied 3 item(s)" / "已复制 3 个项目".
pub fn copied(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("已复制 {n} 个项目"),
        Lang::En => format!("Copied {n} item(s)"),
    }
}

/// "Cut 3 item(s)" / "已剪切 3 个项目".
pub fn cut(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("已剪切 {n} 个项目"),
        Lang::En => format!("Cut {n} item(s)"),
    }
}

/// The name of a running job: "Copying 3 item(s)" / "正在复制 3 个项目".
pub fn copying(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("正在复制 {n} 个项目"),
        Lang::En => format!("Copying {n} item(s)"),
    }
}

pub fn moving(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("正在移动 {n} 个项目"),
        Lang::En => format!("Moving {n} item(s)"),
    }
}

pub fn deleting(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("正在删除 {n} 个项目"),
        Lang::En => format!("Deleting {n} item(s)"),
    }
}

pub fn extracting(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("正在解压 {n} 个压缩包"),
        Lang::En => format!("Extracting {n} archive(s)"),
    }
}

pub fn measuring(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("正在统计 {n} 个文件夹的大小"),
        Lang::En => format!("Measuring {n} folder(s)"),
    }
}

/// The line under a finished job: "Copied 3 item(s) - 3 done".
pub fn job_done(label: &str, ok: usize) -> String {
    match cur() {
        Lang::Zh => format!("{label}：完成 {ok} 个"),
        Lang::En => format!("{label} - {ok} item(s) done"),
    }
}

/// Ctrl+Z after a delete: "Restored 2 item(s)".
pub fn undo_delete_done(n: usize) -> String {
    match cur() {
        Lang::Zh => format!("已还原 {n} 个项目"),
        Lang::En => format!("Restored {n} item(s)"),
    }
}

pub fn job_stopped(ok: usize) -> String {
    match cur() {
        Lang::Zh => format!("已停止：完成 {ok} 个"),
        Lang::En => format!("Stopped - {ok} item(s) done"),
    }
}

pub fn job_failed(ok: usize, failed: usize, first: &str) -> String {
    match cur() {
        Lang::Zh => format!("完成 {ok} 个，{failed} 个失败（{first}）"),
        Lang::En => format!("{ok} done, {failed} failed ({first})"),
    }
}

/// The opening line of the "administrator rights required" dialog shown
/// after a copy or move was refused with "access denied".
pub fn needs_admin_message(moving: bool, dest: &str, items: usize) -> String {
    match (cur(), moving, items > 1) {
        (Lang::Zh, false, false) => format!("无法复制到「{dest}」：拒绝访问。"),
        (Lang::Zh, false, true) => format!("这 {items} 个项目无法复制到「{dest}」：拒绝访问。"),
        (Lang::Zh, true, false) => format!("无法移动到「{dest}」：拒绝访问。"),
        (Lang::Zh, true, true) => format!("这 {items} 个项目无法移动到「{dest}」：拒绝访问。"),
        (Lang::En, false, false) => format!("Cannot copy to “{dest}”: access is denied."),
        (Lang::En, false, true) => {
            format!("These {items} items cannot be copied to “{dest}”: access is denied.")
        }
        (Lang::En, true, false) => format!("Cannot move to “{dest}”: access is denied."),
        (Lang::En, true, true) => {
            format!("These {items} items cannot be moved to “{dest}”: access is denied.")
        }
    }
}

/// Opening line of the "administrator rights required" dialog after a delete
/// or permanent delete was refused with "access denied".
pub fn needs_admin_delete_message(permanent: bool, items: usize) -> String {
    match (cur(), permanent, items > 1) {
        (Lang::Zh, false, false) => "无法删除该项目：拒绝访问。".into(),
        (Lang::Zh, false, true) => format!("这 {items} 个项目无法删除：拒绝访问。"),
        (Lang::Zh, true, false) => "无法永久删除该项目：拒绝访问。".into(),
        (Lang::Zh, true, true) => format!("这 {items} 个项目无法永久删除：拒绝访问。"),
        (Lang::En, false, false) => "Cannot delete this item: access is denied.".into(),
        (Lang::En, false, true) => {
            format!("These {items} items cannot be deleted: access is denied.")
        }
        (Lang::En, true, false) => "Cannot permanently delete this item: access is denied.".into(),
        (Lang::En, true, true) => {
            format!("These {items} items cannot be permanently deleted: access is denied.")
        }
    }
}

/// Opening line of the "administrator rights required" dialog after a rename
/// was refused with "access denied".
pub fn needs_admin_rename_message(from: &str, to: &str) -> String {
    match cur() {
        Lang::Zh => format!("无法将「{from}」重命名为「{to}」：拒绝访问。"),
        Lang::En => format!("Cannot rename “{from}” to “{to}”: access is denied."),
    }
}

/// "Copying 3 item(s) 1/3" while a job runs.
pub fn job_progress(label: &str, done: usize, total: usize) -> String {
    match cur() {
        Lang::Zh => format!("{label}  {done}/{total}"),
        Lang::En => format!("{label}  {done}/{total}"),
    }
}

/// A delete question that names one item: "Delete 「报告 第1章.txt」?".
pub fn delete_question(name: &str, many: usize) -> String {
    match cur() {
        Lang::Zh => {
            if many > 1 {
                format!("要删除这 {many} 个项目吗？")
            } else {
                format!("要删除「{name}」吗？")
            }
        }
        Lang::En => {
            if many > 1 {
                format!("Delete these {many} items?")
            } else {
                format!("Delete “{name}”?")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every phrase has text in both languages, so switching can never blank a button.
    #[test]
    fn every_phrase_exists_in_both_languages() {
        let mut seen = Vec::new();
        for (key, zh, en) in TABLE {
            assert!(!zh.trim().is_empty(), "{key:?} has no Chinese text");
            assert!(!en.trim().is_empty(), "{key:?} has no English text");
            assert!(!seen.contains(key), "{key:?} appears twice in the table");
            seen.push(*key);
        }
    }

    /// Chinese and English really differ (no copy-paste left behind), apart from names that
    /// are the same word in both.
    #[test]
    fn the_two_languages_are_not_the_same_text() {
        let same_allowed = [Key::Chinese, Key::English];
        for (key, zh, en) in TABLE {
            if same_allowed.contains(key) {
                continue;
            }
            assert_ne!(zh, en, "{key:?} reads the same in both languages");
        }
    }

    /// Switching changes what `t` answers, and the Chinese text is real Chinese.
    #[test]
    fn switching_language_changes_the_words() {
        let before = cur();
        set(Lang::Zh);
        assert_eq!(t(Key::MenuFile), "文件");
        set(Lang::En);
        assert_eq!(t(Key::MenuFile), "File");
        set(before);
    }

    /// Counted phrases put the number in the sentence the way each language does.
    #[test]
    fn counted_phrases_read_naturally() {
        set(Lang::Zh);
        assert_eq!(folders_files(2, 5), "2 个文件夹，5 个文件");
        assert_eq!(shown_of(3, 9), "显示 9 项中的 3 项");
        set(Lang::En);
        assert_eq!(folders_files(2, 5), "2 folders, 5 files");
        assert_eq!(shown_of(3, 9), "3 of 9 items shown");
    }
}
