//! User-customisable toolbar buttons and details-list columns.
//!
//! The parsing / serialising is pure and unit-tested; the file I/O just reads
//! and writes a tiny text file next to the theme and session files under
//! `%APPDATA%/DirectoryFile`. Users can also edit it by hand: one `id=value`
//! per line, comments after `#`.

use std::path::PathBuf;

/// A button that can appear on the toolbar. `group` fixes where the separators
/// go: 0 = file operations, 1 = view modes, 2 = toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolButton {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub shortcut: &'static str,
    pub group: u8,
}

/// The complete set of buttons, in their default order. Adding a button here
/// makes it available to the customiser; existing configs that do not mention
/// it fall back to the default enabled state.
pub const BUTTONS: &[ToolButton] = &[
    ToolButton { id: "new", zh: "新建", en: "New", shortcut: "F7", group: 0 },
    ToolButton { id: "fast_search", zh: "全盘搜索", en: "Fast search", shortcut: "Ctrl+F", group: 0 },
    ToolButton { id: "search", zh: "搜索", en: "Search", shortcut: "Alt+F7", group: 0 },
    ToolButton { id: "view", zh: "查看", en: "View", shortcut: "F3", group: 0 },
    ToolButton { id: "batch_rename", zh: "批量改名", en: "Batch rename", shortcut: "Ctrl+M", group: 0 },
    ToolButton { id: "audio", zh: "媒体标签", en: "Media tags", shortcut: "Ctrl+Shift+A", group: 0 },
    ToolButton { id: "properties", zh: "属性", en: "Properties", shortcut: "Alt+Enter", group: 0 },
    ToolButton { id: "compare", zh: "对比", en: "Compare", shortcut: "Ctrl+Shift+D", group: 0 },
    ToolButton { id: "details", zh: "详细", en: "Details", shortcut: "Ctrl+1", group: 1 },
    ToolButton { id: "list", zh: "列表", en: "List", shortcut: "Ctrl+2", group: 1 },
    ToolButton { id: "icons", zh: "图标", en: "Icons", shortcut: "Ctrl+3", group: 1 },
    ToolButton { id: "tiles", zh: "平铺", en: "Tiles", shortcut: "Ctrl+4", group: 1 },
    ToolButton { id: "thumbs", zh: "缩略图", en: "Thumbs", shortcut: "Ctrl+5", group: 1 },
    ToolButton { id: "dual", zh: "双窗", en: "Dual", shortcut: "Ctrl+D", group: 2 },
    ToolButton { id: "hidden", zh: "隐藏", en: "Hidden", shortcut: "Ctrl+H", group: 2 },
    ToolButton { id: "system_files", zh: "系统文件", en: "System files", shortcut: "", group: 2 },
    ToolButton { id: "path_tracing", zh: "路径追踪", en: "Path tracing", shortcut: "", group: 2 },
    ToolButton { id: "colour_by_type", zh: "类型着色", en: "Colour by type", shortcut: "", group: 2 },
    ToolButton { id: "sizes", zh: "算大小", en: "Sizes", shortcut: "Ctrl+E", group: 2 },
];

/// One entry of the saved order/visibility list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonState {
    pub id: String,
    pub enabled: bool,
}

/// Default state: every button visible, in catalogue order.
pub fn default_buttons() -> Vec<ButtonState> {
    BUTTONS
        .iter()
        .map(|b| ButtonState { id: b.id.to_string(), enabled: true })
        .collect()
}

/// Parse a config file body. Unknown ids, duplicate ids and malformed lines
/// are ignored so a hand-edited file can never break start-up. The result is
/// normalised: known catalogued buttons first (in whatever order the file
/// lists them), then any catalogued buttons the file omitted, in default
/// order and enabled.
pub fn parse_buttons(text: &str) -> Vec<ButtonState> {
    let mut states: Vec<ButtonState> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (id, val) = match line.split_once('=') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => continue,
        };
        let known = BUTTONS.iter().any(|b| b.id == id);
        if !known || seen.contains(&id) {
            continue;
        }
        seen.push(id);
        // "0"/"false"/"no" disable; everything else enables.
        let enabled = !matches!(val.to_ascii_lowercase().as_str(), "0" | "false" | "no");
        states.push(ButtonState { id: id.to_string(), enabled });
    }
    for b in BUTTONS {
        if !seen.contains(&b.id) {
            states.push(ButtonState { id: b.id.to_string(), enabled: true });
        }
    }
    states
}

/// Serialise a state list to the on-disk format.
pub fn serialise_buttons(states: &[ButtonState]) -> String {
    let mut out = String::from("# Directory File toolbar layout: id=1 (show) or id=0 (hide)\n");
    for s in states {
        out.push_str(&format!("{}={}\n", s.id, if s.enabled { 1 } else { 0 }));
    }
    out
}

/// Rotation for one button: move it one step earlier in the order. Wraps at
/// the front, so repeated clicks walk it all the way to the left.
pub fn move_up(states: &mut [ButtonState], index: usize) -> bool {
    if index == 0 || index >= states.len() {
        return false;
    }
    states.swap(index, index - 1);
    true
}

// -------------------------------------------------------------- columns

/// Which optional details columns are shown. The name column is always shown
/// and always first, so it is not configurable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnConfig {
    pub size: bool,
    pub kind: bool,
    pub modified: bool,
}

impl Default for ColumnConfig {
    fn default() -> Self {
        Self { size: true, kind: true, modified: true }
    }
}

impl ColumnConfig {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, val)) = line.split_once('=') {
                let on = !matches!(val.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no");
                match key.trim() {
                    "size" => c.size = on,
                    "kind" => c.kind = on,
                    "modified" => c.modified = on,
                    _ => {}
                }
            }
        }
        c
    }

    pub fn serialise(&self) -> String {
        format!(
            "# Directory File details columns: 1=show, 0=hide\nsize={}\nkind={}\nmodified={}\n",
            b(self.size),
            b(self.kind),
            b(self.modified),
        )
    }
}

fn b(on: bool) -> u8 {
    if on { 1 } else { 0 }
}

// The column visibility is read by the list drawing code in `ui.rs` on every
// frame. Like `lang` and `theme`, a process-wide cell avoids threading one
// more argument through every draw call.
use std::sync::atomic::{AtomicU8, Ordering};

static COLUMN_BITS: AtomicU8 = AtomicU8::new(0b111);

pub fn set_columns_global(c: &ColumnConfig) {
    let bits = (if c.size { 1 } else { 0 })
        | (if c.kind { 1 << 1 } else { 0 })
        | (if c.modified { 1 << 2 } else { 0 });
    COLUMN_BITS.store(bits, Ordering::Relaxed);
}

pub fn columns_global() -> ColumnConfig {
    let bits = COLUMN_BITS.load(Ordering::Relaxed);
    ColumnConfig {
        size: bits & 1 != 0,
        kind: bits & 2 != 0,
        modified: bits & 4 != 0,
    }
}

fn state_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DirectoryFile")
}

pub fn toolbar_path() -> PathBuf {
    state_dir().join("toolbar.txt")
}

pub fn columns_path() -> PathBuf {
    state_dir().join("columns.txt")
}

/// A user-defined toolbar button that runs an external command (Double
/// Commander's custom button bar). Placeholders: `{dir}`, `{file}`, `{files}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserCommand {
    pub label: String,
    pub command: String,
}

pub fn user_commands_path() -> PathBuf {
    state_dir().join("user_commands.txt")
}

pub fn load_user_commands() -> Vec<UserCommand> {
    let Ok(text) = std::fs::read_to_string(user_commands_path()) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (label, command) = line.split_once('=')?;
            let label = label.trim();
            let command = command.trim();
            if label.is_empty() || command.is_empty() {
                return None;
            }
            Some(UserCommand { label: label.to_string(), command: command.to_string() })
        })
        .collect()
}

pub fn save_user_commands(list: &[UserCommand]) {
    let path = user_commands_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut text = String::from("# Custom command buttons: Label=command\n");
    for c in list {
        if !c.label.is_empty() && !c.command.is_empty() {
            text.push_str(&format!("{}={}\n", c.label, c.command));
        }
    }
    let _ = std::fs::write(path, text);
}

/// Quote a Windows path for use inside `cmd /C`.
pub fn quote_path(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    if s.contains(' ') || s.contains('&') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.into_owned()
    }
}

/// Expand `{dir}`, `{file}` and `{files}` in a user command.
pub fn expand_command(command: &str, dir: &std::path::Path, selected: &[std::path::PathBuf]) -> String {
    let files_joined = selected
        .iter()
        .map(|p| quote_path(p))
        .collect::<Vec<_>>()
        .join(" ");
    command
        .replace("{dir}", &quote_path(dir))
        .replace("{files}", &files_joined)
        .replace("{file}", &selected.first().map(|p| quote_path(p)).unwrap_or_default())
}

pub fn load_buttons() -> Vec<ButtonState> {
    std::fs::read_to_string(toolbar_path())
        .map(|s| parse_buttons(&s))
        .unwrap_or_else(|_| default_buttons())
}

pub fn save_buttons(states: &[ButtonState]) {
    let path = toolbar_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, serialise_buttons(states));
}

pub fn load_columns() -> ColumnConfig {
    std::fs::read_to_string(columns_path())
        .map(|s| ColumnConfig::parse(&s))
        .unwrap_or_default()
}

pub fn save_columns(c: &ColumnConfig) {
    let path = columns_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, c.serialise());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_command_expands_placeholders_with_quoted_paths() {
        let dir = std::path::PathBuf::from(r"C:\My Work");
        let files = vec![std::path::PathBuf::from(r"C:\My Work\a b.txt")];
        let cmd = expand_command("notepad.exe {file} && cd {dir}", &dir, &files);
        assert_eq!(cmd, r#"notepad.exe "C:\My Work\a b.txt" && cd "C:\My Work""#);
        assert_eq!(expand_command("echo {files}", &dir, &files), r#"echo "C:\My Work\a b.txt""#);
    }

    #[test]
    fn default_has_every_button_visible() {
        let d = default_buttons();
        assert_eq!(d.len(), BUTTONS.len());
        assert!(d.iter().all(|s| s.enabled));
    }

    #[test]
    fn transfer_actions_are_not_in_the_top_toolbar() {
        for id in ["mirror_lr", "mirror_rl", "swap", "copy_pane_lr", "copy_pane_rl"] {
            assert!(!BUTTONS.iter().any(|b| b.id == id), "{id} must stay in the middle strip");
        }
    }

    #[test]
    fn top_toolbar_excludes_copy_move_delete() {
        for id in ["copy", "move", "delete"] {
            assert!(!BUTTONS.iter().any(|b| b.id == id), "{id} must not be on the top toolbar");
        }
    }

    #[test]
    fn search_sits_next_to_fast_search() {
        let ids: Vec<&str> = BUTTONS.iter().map(|b| b.id).collect();
        let a = ids.iter().position(|x| *x == "search").unwrap();
        let b = ids.iter().position(|x| *x == "fast_search").unwrap();
        assert_eq!((a as isize - b as isize).abs(), 1);
    }

    #[test]
    fn round_trip_buttons_preserves_order_and_visibility() {
        let mut states = default_buttons();
        states[2].enabled = false; // hide Search
        states.swap(0, 1); // Fast search before New
        let text = serialise_buttons(&states);
        let back = parse_buttons(&text);
        assert_eq!(back, states);
    }

    #[test]
    fn parse_ignores_unknown_duplicates_and_garbage() {
        let text = "# comment\nnew=1\nunknown=1\nnew=0\nnot a line\nview=no\n";
        let s = parse_buttons(text);
        assert_eq!(s.iter().filter(|x| x.id == "new").count(), 1);
        // The first occurrence wins for duplicate ids.
        assert!(s.iter().find(|x| x.id == "new").unwrap().enabled);
        assert!(!s.iter().find(|x| x.id == "view").unwrap().enabled);
        // Every catalogued button is still present after normalisation.
        assert_eq!(s.len(), BUTTONS.len());
    }

    #[test]
    fn omitted_buttons_are_appended_enabled() {
        let s = parse_buttons("search=0\n");
        assert_eq!(s[0].id, "search");
        assert!(!s[0].enabled);
        assert_eq!(s[1].id, "new");
        assert!(s[1].enabled);
    }

    #[test]
    fn seven_symbol_spec_buttons_live_in_the_menu_not_top_toolbar() {
        for id in [
            "pane_project_lr",
            "pane_project_rl",
            "pane_copy_lr",
            "pane_copy_rl",
            "pane_move_lr",
            "pane_move_rl",
            "pane_swap",
        ] {
            assert!(!BUTTONS.iter().any(|b| b.id == id), "{id} must stay in the menu");
        }
    }

    #[test]
    fn move_up_reorders() {
        let mut s = default_buttons();
        assert!(move_up(&mut s, 2));
        assert_eq!(s[1].id, BUTTONS[2].id);
        assert!(!move_up(&mut s, 0));
    }

    #[test]
    fn columns_round_trip() {
        let c = ColumnConfig { size: true, kind: false, modified: true };
        let back = ColumnConfig::parse(&c.serialise());
        assert_eq!(back, c);
    }

    #[test]
    fn columns_parse_defaults_missing_keys() {
        let c = ColumnConfig::parse("kind=0\n");
        assert!(c.size);
        assert!(!c.kind);
        assert!(c.modified);
    }

    #[test]
    fn column_global_round_trips() {
        let c = ColumnConfig { size: false, kind: true, modified: false };
        set_columns_global(&c);
        assert_eq!(columns_global(), c);
        set_columns_global(&ColumnConfig::default());
    }
}
