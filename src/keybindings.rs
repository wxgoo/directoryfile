//! Customizable keyboard shortcuts (Oxide Explorer / Double Commander).
//!
//! Stored as plain text in `%APPDATA%/DirectoryFile/keybindings.txt`:
//! ```text
//! vim=false
//! toggle_dual=Ctrl+E
//! !fast_search
//! ```
//! `action=combo` overrides the built-in shortcut; `!action` disables it;
//! an empty combo (`action=`) also disables it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Bindable command, its label, and its built-in shortcut ("" if none).
#[derive(Clone, Copy, Debug)]
pub struct Bindable {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub default: &'static str,
}

pub const BINDABLE: &[Bindable] = &[
    Bindable { id: "toggle_dual", zh: "切换双窗口", en: "Toggle dual pane", default: "Ctrl+D" },
    Bindable { id: "compare_folders", zh: "目录对比", en: "Compare folders", default: "Ctrl+Shift+D" },
    Bindable { id: "toggle_bookmark", zh: "收藏/取消收藏当前目录", en: "Bookmark folder", default: "Ctrl+B" },
    Bindable { id: "fast_search", zh: "全盘极速搜索", en: "Fast full-disk search", default: "Ctrl+F" },
    Bindable { id: "search", zh: "搜索文件", en: "Search files", default: "Alt+F7" },
    Bindable { id: "view_file", zh: "查看文件", en: "View file", default: "F3" },
    Bindable { id: "batch_rename", zh: "批量重命名", en: "Batch rename", default: "Ctrl+M" },
    Bindable { id: "refresh", zh: "刷新", en: "Refresh", default: "Ctrl+R" },
    Bindable { id: "type_path", zh: "输入路径", en: "Type a path", default: "Ctrl+L" },
    Bindable { id: "toggle_hidden", zh: "显示/隐藏隐藏文件", en: "Toggle hidden files", default: "Ctrl+H" },
    Bindable { id: "command_palette", zh: "命令面板", en: "Command palette", default: "Ctrl+P" },
    Bindable { id: "new_folder", zh: "新建文件夹", en: "New folder", default: "F7" },
    Bindable { id: "copy_to_other", zh: "复制到另一窗格", en: "Copy to other pane", default: "F5" },
    Bindable { id: "move_to_other", zh: "移动到另一窗格", en: "Move to other pane", default: "F6" },
    Bindable { id: "swap_panes", zh: "左右路径交换", en: "Swap panes", default: "Ctrl+Shift+S" },
    Bindable { id: "select_all", zh: "全选", en: "Select all", default: "Ctrl+A" },
    Bindable { id: "invert_selection", zh: "反选", en: "Invert selection", default: "Ctrl+I" },
    Bindable { id: "undo", zh: "撤销删除", en: "Undo delete", default: "Ctrl+Z" },
];

pub fn default_for(id: &str) -> &'static str {
    BINDABLE
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.default)
        .unwrap_or("")
}

fn state_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DirectoryFile")
}

pub fn file() -> PathBuf {
    state_dir().join("keybindings.txt")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyCombo {
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Normalise key names so `Left` and `ArrowLeft`, `Del` and `Delete` match.
pub fn canonical_key(raw: &str) -> String {
    let k = raw.trim().to_ascii_lowercase();
    match k.as_str() {
        "left" | "arrowleft" => "arrowleft".into(),
        "right" | "arrowright" => "arrowright".into(),
        "up" | "arrowup" => "arrowup".into(),
        "down" | "arrowdown" => "arrowdown".into(),
        "del" | "delete" => "delete".into(),
        "ins" | "insert" => "insert".into(),
        "esc" | "escape" => "escape".into(),
        "return" | "enter" => "enter".into(),
        "space" | "spacebar" => "space".into(),
        "pgup" | "pageup" => "pageup".into(),
        "pgdn" | "pagedown" => "pagedown".into(),
        _ => k,
    }
}

pub fn parse_combo(text: &str) -> Option<KeyCombo> {
    let parts: Vec<&str> = text.split('+').map(|s| s.trim()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut key = None;
    for (i, part) in parts.iter().enumerate() {
        let low = part.to_ascii_lowercase();
        match low.as_str() {
            "ctrl" | "control" | "cmd" | "command" => ctrl = true,
            "shift" => shift = true,
            "alt" => alt = true,
            _ => {
                if i + 1 != parts.len() || key.is_some() {
                    return None;
                }
                key = Some(canonical_key(part));
            }
        }
    }
    let key = key?;
    if key.is_empty() {
        return None;
    }
    Some(KeyCombo { key, ctrl, shift, alt })
}

pub fn combo_matches(combo: &KeyCombo, key: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    combo.key == canonical_key(key)
        && combo.ctrl == ctrl
        && combo.shift == shift
        && combo.alt == alt
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyBindings {
    pub overrides: HashMap<String, String>,
    pub disabled: HashSet<String>,
    pub vim: bool,
}

impl KeyBindings {
    pub fn load() -> Self {
        let mut out = Self::default();
        let Ok(text) = std::fs::read_to_string(file()) else {
            return out;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('!') {
                let id = rest.trim();
                if BINDABLE.iter().any(|b| b.id == id) {
                    out.disabled.insert(id.to_string());
                    out.overrides.remove(id);
                }
                continue;
            }
            let Some((id, raw)) = line.split_once('=') else {
                continue;
            };
            let id = id.trim();
            let raw = raw.trim();
            if let Some(b) = BINDABLE.iter().find(|b| b.id == id) {
                if raw.is_empty() {
                    out.disabled.insert(id.to_string());
                    out.overrides.remove(id);
                } else if parse_combo(raw).is_some() {
                    out.overrides.insert(id.to_string(), raw.to_string());
                    out.disabled.remove(id);
                }
            } else if id.eq_ignore_ascii_case("vim") {
                out.vim = raw.eq_ignore_ascii_case("true") || raw == "1";
            }
        }
        out
    }

    pub fn save(&self) {
        let dir = state_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let mut text = String::from("# Custom shortcuts: action=Combo, !action to disable\n");
        text.push_str(&format!("vim={}\n", self.vim));
        let mut ids: Vec<&str> = self.overrides.keys().map(String::as_str).collect();
        ids.sort_unstable();
        for id in ids {
            text.push_str(&format!("{}={}\n", id, self.overrides[id]));
        }
        let mut disabled: Vec<&str> = self.disabled.iter().map(String::as_str).collect();
        disabled.sort_unstable();
        for id in disabled {
            text.push_str(&format!("!{}\n", id));
        }
        let _ = std::fs::write(file(), text);
    }

    pub fn effective(&self, id: &str) -> String {
        if let Some(combo) = self.overrides.get(id) {
            combo.clone()
        } else if self.disabled.contains(id) {
            String::new()
        } else {
            default_for(id).to_string()
        }
    }

    /// Set a custom combo; an empty or invalid combo disables the action.
    pub fn set(&mut self, id: &str, combo: &str) -> bool {
        if !BINDABLE.iter().any(|b| b.id == id) {
            return false;
        }
        let combo = combo.trim();
        if combo.is_empty() {
            self.disabled.insert(id.to_string());
            self.overrides.remove(id);
        } else if let Some(parsed) = parse_combo(combo) {
            self.disabled.remove(id);
            self.overrides.insert(id.to_string(), format_combo(&parsed));
        } else {
            return false;
        }
        true
    }

    pub fn reset(&mut self) {
        self.overrides.clear();
        self.disabled.clear();
        self.vim = false;
    }

    /// Resolve a user override (or disabled default) for this exact key press.
    /// Returns `Some(Some(action_id))` for an override, `Some(None)` when the
    /// key was explicitly disabled, and `None` when nothing custom applies.
    pub fn resolve(&self, key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Option<&str>> {
        for (id, combo) in &self.overrides {
            if let Some(c) = parse_combo(combo) {
                if combo_matches(&c, key, ctrl, shift, alt) {
                    return Some(Some(id.as_str()));
                }
            }
        }
        // An overridden action's built-in shortcut is replaced, not added.
        for b in BINDABLE {
            let off = self.disabled.contains(b.id) || self.overrides.contains_key(b.id);
            if !off || b.default.is_empty() {
                continue;
            }
            if let Some(c) = parse_combo(b.default) {
                if combo_matches(&c, key, ctrl, shift, alt) {
                    return Some(None);
                }
            }
        }
        None
    }
}

pub fn format_combo(c: &KeyCombo) -> String {
    let mut out = String::new();
    if c.ctrl { out.push_str("Ctrl+"); }
    if c.alt { out.push_str("Alt+"); }
    if c.shift { out.push_str("Shift+"); }
    let key = match c.key.as_str() {
        "arrowleft" => "Left",
        "arrowright" => "Right",
        "arrowup" => "Up",
        "arrowdown" => "Down",
        "delete" => "Del",
        "escape" => "Esc",
        "enter" => "Enter",
        "space" => "Space",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        other => {
            if other.len() == 1 {
                let upper = other.to_ascii_uppercase();
                return format!("{out}{upper}");
            }
            if other.starts_with('f') && other.len() <= 3 && other[1..].bytes().all(|b| b.is_ascii_digit()) {
                return format!("{out}{}", other.to_ascii_uppercase());
            }
            other
        }
    };
    out.push_str(key);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_combos() {
        let c = parse_combo("ctrl+shift+d").unwrap();
        assert!(c.ctrl && c.shift && !c.alt);
        assert_eq!(c.key, "d");
        assert_eq!(format_combo(&c), "Ctrl+Shift+D");
        assert_eq!(parse_combo("Alt+F7").unwrap().key, "f7");
        assert_eq!(parse_combo("Left").unwrap().key, "arrowleft");
        assert!(parse_combo("Ctrl+").is_none());
        assert!(parse_combo("Shift+Ctrl+A").is_some());
    }

    #[test]
    fn resolve_override_and_disabled_default() {
        let mut kb = KeyBindings::default();
        assert!(kb.set("toggle_dual", "Ctrl+E"));
        assert_eq!(kb.resolve("e", true, false, false), Some(Some("toggle_dual")));
        assert_eq!(kb.resolve("d", true, false, false), Some(None));
        assert!(kb.set("fast_search", ""));
        assert_eq!(kb.resolve("f", true, false, false), Some(None));
        assert_eq!(kb.effective("fast_search"), "");
        kb.reset();
        assert_eq!(kb.effective("toggle_dual"), "Ctrl+D");
    }
}
