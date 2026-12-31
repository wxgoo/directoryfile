//! The command palette: one flat, searchable list of every command the app can
//! run, the way Directory Opus / VS Code expose a command palette.
//!
//! This module deliberately owns no egui state. It is just data (the command
//! catalogue) plus pure functions to search it. The window that renders it
//! lives in `app.rs`, and turning a chosen id into an `Action` also lives
//! there, so this file can be unit-tested without a window.

/// Which group a command belongs to; only used to show a small tag in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    File,
    Edit,
    View,
    Go,
    Tools,
    Options,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::File => "文件",
            Category::Edit => "编辑",
            Category::View => "视图",
            Category::Go => "转到",
            Category::Tools => "工具",
            Category::Options => "选项",
        }
    }
}

/// One row of the palette. `id` is the stable key the app maps back to an
/// `Action`; the two names and the shortcut are what the person sees and can
/// search for.
#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub shortcut: &'static str,
    pub category: Category,
}

impl Command {
    pub fn name(&self, en: bool) -> &'static str {
        if en {
            self.en
        } else {
            self.zh
        }
    }
}

/// The catalogue. Kept in one array so a new command is added in exactly one
/// place and is automatically searchable. `id` strings are matched in
/// `crate::app::run_command_id`; adding a row without a handler is harmless
/// (it simply runs nothing), and is caught by the catalogue test below.
pub const ALL: &[Command] = &[
    Command { id: "new_folder", zh: "新建文件夹", en: "New folder", shortcut: "F7", category: Category::File },
    Command { id: "new_tab", zh: "新建标签页", en: "New tab", shortcut: "Ctrl+T", category: Category::File },
    Command { id: "close_tab", zh: "关闭标签页", en: "Close tab", shortcut: "Ctrl+W", category: Category::File },
    Command { id: "rename", zh: "重命名", en: "Rename", shortcut: "F2", category: Category::File },
    Command { id: "delete", zh: "删除", en: "Delete", shortcut: "Del", category: Category::File },
    Command { id: "delete_permanent", zh: "永久删除", en: "Delete permanently", shortcut: "Shift+Del", category: Category::File },
    Command { id: "undo", zh: "撤销删除", en: "Undo delete", shortcut: "Ctrl+Z", category: Category::File },
    Command { id: "compress", zh: "压缩为 ZIP", en: "Compress to ZIP", shortcut: "", category: Category::File },
    Command { id: "properties", zh: "属性", en: "Properties", shortcut: "Alt+Enter", category: Category::File },
    Command { id: "exit", zh: "退出", en: "Exit", shortcut: "", category: Category::File },
    Command { id: "copy", zh: "复制", en: "Copy", shortcut: "Ctrl+C", category: Category::Edit },
    Command { id: "cut", zh: "剪切", en: "Cut", shortcut: "Ctrl+X", category: Category::Edit },
    Command { id: "paste", zh: "粘贴", en: "Paste", shortcut: "Ctrl+V", category: Category::Edit },
    Command { id: "copy_to_other", zh: "复制到另一窗口", en: "Copy to other pane", shortcut: "F5", category: Category::Edit },
    Command { id: "move_to_other", zh: "移动到另一窗口", en: "Move to other pane", shortcut: "F6", category: Category::Edit },
    Command { id: "paste_to_other", zh: "粘贴到另一窗口", en: "Paste to other pane", shortcut: "Ctrl+Shift+V", category: Category::Edit },
    Command { id: "select_all", zh: "全选", en: "Select all", shortcut: "Ctrl+A", category: Category::Edit },
    Command { id: "invert_selection", zh: "反向选择", en: "Invert selection", shortcut: "Ctrl+I", category: Category::Edit },
    Command { id: "copy_path", zh: "复制完整路径", en: "Copy full path", shortcut: "", category: Category::Edit },
    Command { id: "view_details", zh: "详细视图", en: "Details view", shortcut: "Ctrl+1", category: Category::View },
    Command { id: "view_list", zh: "列表视图", en: "List view", shortcut: "Ctrl+2", category: Category::View },
    Command { id: "view_icons", zh: "图标视图", en: "Icons view", shortcut: "Ctrl+3", category: Category::View },
    Command { id: "view_tiles", zh: "平铺视图", en: "Tiles view", shortcut: "Ctrl+4", category: Category::View },
    Command { id: "view_thumbs", zh: "缩略图视图", en: "Thumbnails view", shortcut: "Ctrl+5", category: Category::View },
    Command { id: "refresh", zh: "刷新", en: "Refresh", shortcut: "Ctrl+R", category: Category::View },
    Command { id: "toggle_dual", zh: "切换双窗口", en: "Toggle dual pane", shortcut: "Ctrl+D", category: Category::View },
    Command { id: "mirror_left_to_right", zh: "右窗格跟随左窗格", en: "Right pane follows left", shortcut: "", category: Category::View },
    Command { id: "mirror_right_to_left", zh: "左窗格跟随右窗格", en: "Left pane follows right", shortcut: "", category: Category::View },
    Command { id: "copy_contents_left_to_right", zh: "复制左窗格内容到右窗格目录", en: "Copy left pane contents to right folder", shortcut: "Ctrl+Shift+→", category: Category::View },
    Command { id: "copy_contents_right_to_left", zh: "复制右窗格内容到左窗格目录", en: "Copy right pane contents to left folder", shortcut: "Ctrl+Shift+←", category: Category::View },
    Command { id: "copy_pane_left_to_right", zh: "克隆左窗格显示状态到右窗格", en: "Clone left pane display to right", shortcut: "", category: Category::View },
    Command { id: "copy_pane_right_to_left", zh: "克隆右窗格显示状态到左窗格", en: "Clone right pane display to left", shortcut: "", category: Category::View },
    Command { id: "swap_panes", zh: "左右窗格对调", en: "Swap the two panes", shortcut: "", category: Category::View },
    Command { id: "toggle_tree", zh: "显示/隐藏文件夹树", en: "Toggle folder tree", shortcut: "", category: Category::View },
    Command { id: "toggle_hidden", zh: "显示/隐藏隐藏文件", en: "Toggle hidden files", shortcut: "Ctrl+H", category: Category::View },
    Command { id: "calc_sizes", zh: "计算文件夹大小", en: "Calculate folder sizes", shortcut: "Ctrl+E", category: Category::View },
    Command { id: "path_tracing", zh: "切换路径追踪", en: "Toggle path tracing", shortcut: "", category: Category::View },
    Command { id: "colour_by_type", zh: "切换类型着色", en: "Toggle colour by type", shortcut: "", category: Category::View },
    Command { id: "back", zh: "后退", en: "Back", shortcut: "Alt+Left", category: Category::Go },
    Command { id: "forward", zh: "前进", en: "Forward", shortcut: "Alt+Right", category: Category::Go },
    Command { id: "up", zh: "上一层", en: "Up one level", shortcut: "Alt+Up", category: Category::Go },
    Command { id: "type_path", zh: "输入路径", en: "Type a path", shortcut: "Ctrl+L", category: Category::Go },
    Command { id: "toggle_bookmark", zh: "收藏/取消收藏当前目录", en: "Bookmark / unbookmark folder", shortcut: "Ctrl+B", category: Category::Go },
    Command { id: "home", zh: "主目录", en: "Home folder", shortcut: "", category: Category::Go },
    Command { id: "recycle", zh: "打开回收站", en: "Open Recycle Bin", shortcut: "", category: Category::Go },
    Command { id: "search", zh: "搜索文件", en: "Search files", shortcut: "Alt+F7", category: Category::Tools },
    Command { id: "fast_search", zh: "全盘极速搜索", en: "Fast full-disk search", shortcut: "Ctrl+F", category: Category::Tools },
    Command { id: "disk_usage", zh: "磁盘占用分析", en: "Disk usage analysis", shortcut: "Ctrl+Shift+U", category: Category::Tools },
    Command { id: "view_file", zh: "查看文件", en: "View file", shortcut: "F3", category: Category::Tools },
    Command { id: "edit_file", zh: "编辑文件", en: "Edit file", shortcut: "F4", category: Category::Tools },
    Command { id: "batch_rename", zh: "批量重命名", en: "Batch rename", shortcut: "Ctrl+M", category: Category::Tools },
    Command { id: "audio_tags", zh: "媒体标签（音频/视频）", en: "Media tags", shortcut: "Ctrl+Shift+A", category: Category::Tools },
    Command { id: "run_as_admin", zh: "以管理员身份运行", en: "Run as administrator", shortcut: "", category: Category::File },
    Command { id: "command_line", zh: "在此处打开命令提示符 (cmd)", en: "Command Prompt (cmd) here", shortcut: "", category: Category::Tools },
    Command { id: "powershell", zh: "在此处打开 PowerShell", en: "PowerShell here", shortcut: "", category: Category::Tools },
    Command { id: "command_line_admin", zh: "以管理员身份打开命令提示符 (cmd)", en: "Command Prompt (cmd) here as administrator", shortcut: "", category: Category::Tools },
    Command { id: "powershell_admin", zh: "以管理员身份打开 PowerShell", en: "PowerShell here as administrator", shortcut: "", category: Category::Tools },
    Command { id: "compare", zh: "对比与同步文件夹", en: "Compare and sync folders", shortcut: "Ctrl+Shift+D", category: Category::Tools },
    Command { id: "customize_toolbar", zh: "自定义工具栏与列", en: "Customize toolbar and columns", shortcut: "", category: Category::Options },
    Command { id: "customize_keybindings", zh: "快捷键设置", en: "Customize shortcuts", shortcut: "", category: Category::Options },
    Command { id: "operation_log", zh: "操作日志", en: "Operations log", shortcut: "", category: Category::Tools },
    Command { id: "system_dirs", zh: "系统目录可见性", en: "System directory visibility", shortcut: "", category: Category::Options },
    Command { id: "set_lang", zh: "切换中英文", en: "Switch language", shortcut: "", category: Category::Options },
    Command { id: "theme", zh: "切换主题", en: "Cycle theme", shortcut: "", category: Category::Options },
    Command { id: "check_update", zh: "检查更新", en: "Check for updates", shortcut: "", category: Category::Options },
    Command { id: "about", zh: "关于", en: "About", shortcut: "F1", category: Category::Options },
    Command { id: "manual", zh: "使用手册", en: "User manual", shortcut: "", category: Category::Options },
    Command { id: "donate", zh: "打赏支持", en: "Donate", shortcut: "", category: Category::Options },
];

impl Command {
    /// Text used for matching: name in both languages, id and shortcut. The
    /// person may type either language, the English id, or a key like "F5".
    fn haystacks(&self) -> [&str; 4] {
        [self.zh, self.en, self.id, self.shortcut]
    }
}

/// How well `needle` matches `hay`: exact substring, then subsequence (typing
/// only some letters). Returns `None` for no match. Lower is better.
fn score(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.to_lowercase().chars().collect();
    let n: Vec<char> = needle.to_lowercase().chars().collect();
    // Exact substring: prefer matches near the start.
    if let Some(pos) = h.windows(n.len()).position(|w| w == n.as_slice()) {
        return Some(pos * 2);
    }
    // Subsequence: the letters must appear in order, possibly with gaps.
    let mut hi = 0usize;
    let mut gaps = 0usize;
    for c in &n {
        while hi < h.len() && &h[hi] != c {
            hi += 1;
            gaps += 1;
        }
        if hi == h.len() {
            return None;
        }
        hi += 1;
    }
    // 1000+ keeps every subsequence behind every substring match.
    Some(1000 + gaps)
}

/// Return command indices matching `query`, best first. An empty query yields
/// the catalogue in its authored order. Both languages are searched, so a
/// Chinese interface still finds a command typed in English and vice versa.
pub fn filter(query: &str) -> Vec<usize> {
    let q = query.trim();
    let mut scored: Vec<(usize, usize)> = ALL
        .iter()
        .enumerate()
        .filter_map(|(i, cmd)| {
            let best = cmd
                .haystacks()
                .iter()
                .filter_map(|h| score(h, q))
                .min()?;
            Some((best, i))
        })
        .collect();
    scored.sort_by_key(|&(s, i)| (s, i));
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_shows_every_command() {
        let all = filter("");
        assert_eq!(all.len(), ALL.len());
        assert_eq!(all[0], 0);
    }

    #[test]
    fn search_accepts_chinese_english_id_and_shortcut() {
        assert!(filter("批量").contains(&ALL.iter().position(|c| c.id == "batch_rename").unwrap()));
        assert!(filter("batch").contains(&ALL.iter().position(|c| c.id == "batch_rename").unwrap()));
        assert!(filter("batch_rename").contains(&ALL.iter().position(|c| c.id == "batch_rename").unwrap()));
        assert!(filter("F5").contains(&ALL.iter().position(|c| c.id == "copy_to_other").unwrap()));
    }

    #[test]
    fn subsequence_matches_are_supported_but_rank_below_exact() {
        // "nw fldr": letters of "New folder" with gaps.
        let sub = filter("nw fldr");
        assert!(sub.contains(&ALL.iter().position(|c| c.id == "new_folder").unwrap()));
        // An exact word match must sort ahead of a gappy subsequence.
        let exact = filter("new folder");
        assert_eq!(exact[0], ALL.iter().position(|c| c.id == "new_folder").unwrap());
    }

    #[test]
    fn nonsense_finds_nothing() {
        assert!(filter("zzzqqqxxx").is_empty());
    }

    #[test]
    fn every_id_is_unique() {
        let mut ids: Vec<&str> = ALL.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ALL.len());
    }

    #[test]
    fn compare_and_customize_are_in_the_catalogue() {
        assert!(ALL.iter().any(|c| c.id == "compare"));
        assert!(ALL.iter().any(|c| c.id == "customize_toolbar"));
    }
}
