//! Configurable visibility of system / special directories.
//!
//! Two independent groups of switches, stored in
//! `state_dir()/system_dirs.txt` as plain UTF-8 lines so the file can also be
//! edited by hand:
//!
//! * `special:` folders shown under "This PC" in the navigation tree
//!   (Desktop, Documents, Downloads, Pictures, Music, Videos, drives,
//!   Recycle Bin, Network). Unchecking hides that node and its subtree.
//! * `system:` directory names (case-insensitive) that the OS uses, plus
//!   `custom:` absolute paths, checked in file lists and in the tree.
//!
//! **Recursive rule:** a checked directory is visible together with all of its
//! subdirectories; an unchecked directory hides its whole subtree. For custom
//! absolute paths the deepest matching ancestor decides, so an exception can
//! be carved out inside a hidden system directory.

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub const FILE_NAME: &str = "system_dirs.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecialDir {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemDir {
    pub name: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomDir {
    pub path: PathBuf,
    pub visible: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub special: Vec<SpecialDir>,
    pub system: Vec<SystemDir>,
    pub custom: Vec<CustomDir>,
}

pub fn special_defaults() -> Vec<SpecialDir> {
    vec![
        SpecialDir { id: "desktop", zh: "桌面", en: "Desktop", visible: true },
        SpecialDir { id: "documents", zh: "我的文档", en: "Documents", visible: true },
        SpecialDir { id: "downloads", zh: "下载", en: "Downloads", visible: true },
        SpecialDir { id: "pictures", zh: "图片", en: "Pictures", visible: true },
        SpecialDir { id: "music", zh: "音乐", en: "Music", visible: false },
        SpecialDir { id: "videos", zh: "视频", en: "Videos", visible: false },
        SpecialDir { id: "drives", zh: "本地磁盘", en: "Local disks", visible: true },
        SpecialDir { id: "recycle_bin", zh: "回收站", en: "Recycle Bin", visible: true },
        SpecialDir { id: "network", zh: "网络", en: "Network", visible: true },
    ]
}

pub fn system_defaults() -> Vec<SystemDir> {
    vec![
        // Hidden by default: OS internals that also used to be filtered out
        // unconditionally by `model::is_system_folder`.
        SystemDir { name: "$Recycle.Bin", zh: "回收站数据 ($Recycle.Bin)", en: "Recycle Bin data ($Recycle.Bin)", visible: false },
        SystemDir { name: "System Volume Information", zh: "系统卷信息", en: "System Volume Information", visible: false },
        SystemDir { name: "Recovery", zh: "恢复分区 (Recovery)", en: "Recovery", visible: false },
        SystemDir { name: ".Trash", zh: "Unix 回收站 (.Trash)", en: "Unix Trash (.Trash)", visible: false },
        // Visible by default: can be unchecked to hide the whole subtree
        // (e.g. hide C:\Windows and everything under it).
        SystemDir { name: "Windows", zh: "Windows 系统目录", en: "Windows system directory", visible: true },
        SystemDir { name: "Program Files", zh: "Program Files", en: "Program Files", visible: true },
        SystemDir { name: "Program Files (x86)", zh: "Program Files (x86)", en: "Program Files (x86)", visible: true },
        SystemDir { name: "ProgramData", zh: "ProgramData", en: "ProgramData", visible: true },
        SystemDir { name: "AppData", zh: "AppData", en: "AppData", visible: true },
        SystemDir { name: "Config.Msi", zh: "Config.Msi", en: "Config.Msi", visible: true },
        SystemDir { name: "PerfLogs", zh: "PerfLogs", en: "PerfLogs", visible: true },
        SystemDir { name: "$WinREAgent", zh: "$WinREAgent", en: "$WinREAgent", visible: true },
        SystemDir { name: "System", zh: "System (Unix)", en: "System (Unix)", visible: true },
        SystemDir { name: "usr", zh: "usr (Unix)", en: "usr (Unix)", visible: true },
        SystemDir { name: "etc", zh: "etc (Unix)", en: "etc (Unix)", visible: true },
        SystemDir { name: "var", zh: "var (Unix)", en: "var (Unix)", visible: true },
        SystemDir { name: "bin", zh: "bin (Unix)", en: "bin (Unix)", visible: true },
        SystemDir { name: "sbin", zh: "sbin (Unix)", en: "sbin (Unix)", visible: true },
        SystemDir { name: "boot", zh: "boot (Unix)", en: "boot (Unix)", visible: true },
        SystemDir { name: "opt", zh: "opt (Unix)", en: "opt (Unix)", visible: true },
        SystemDir { name: "proc", zh: "proc (Unix)", en: "proc (Unix)", visible: true },
        SystemDir { name: "sys", zh: "sys (Unix)", en: "sys (Unix)", visible: true },
        SystemDir { name: "dev", zh: "dev (Unix)", en: "dev (Unix)", visible: true },
        SystemDir { name: "lib", zh: "lib (Unix)", en: "lib (Unix)", visible: true },
        SystemDir { name: "lib64", zh: "lib64 (Unix)", en: "lib64 (Unix)", visible: true },
        SystemDir { name: "run", zh: "run (Unix)", en: "run (Unix)", visible: true },
        SystemDir { name: "srv", zh: "srv (Unix)", en: "srv (Unix)", visible: true },
        SystemDir { name: "tmp", zh: "tmp (Unix)", en: "tmp (Unix)", visible: true },
        SystemDir { name: "Library", zh: "Library (macOS)", en: "Library (macOS)", visible: true },
        SystemDir { name: "Applications", zh: "Applications (macOS)", en: "Applications (macOS)", visible: true },
        SystemDir { name: "Volumes", zh: "Volumes (macOS)", en: "Volumes (macOS)", visible: true },
    ]
}

impl Config {
    pub fn default_config() -> Self {
        Self {
            special: special_defaults(),
            system: system_defaults(),
            custom: Vec::new(),
        }
    }

    pub fn file() -> PathBuf {
        std::env::var_os("DIRECTORYFILE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(crate::model::state_dir)
            .join(FILE_NAME)
    }

    pub fn load() -> Self {
        let mut cfg = Self::default_config();
        let Ok(text) = std::fs::read_to_string(Self::file()) else {
            return cfg;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((kind, value)) = line.split_once('=') else { continue };
            let visible = value.trim() != "0";
            let key = kind.trim();
            if let Some(id) = key.strip_prefix("special:") {
                if let Some(s) = cfg.special.iter_mut().find(|s| s.id == id) {
                    s.visible = visible;
                }
            } else if let Some(name) = key.strip_prefix("system:") {
                // Update defaults or add a name that was introduced by a newer
                // version of this program.
                if let Some(s) = cfg.system.iter_mut().find(|s| s.name.eq_ignore_ascii_case(name)) {
                    s.visible = visible;
                } else {
                    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
                    cfg.system.push(SystemDir {
                        name: leaked,
                        zh: leaked,
                        en: leaked,
                        visible,
                    });
                }
            } else if let Some(path) = key.strip_prefix("custom:") {
                if !path.is_empty() {
                    cfg.custom.push(CustomDir { path: PathBuf::from(path), visible });
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        let path = Self::file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut out = String::from("# Directory File system directory visibility (0=hidden, 1=visible)\n");
        for s in &self.special {
            out.push_str(&format!("special:{}={}\n", s.id, if s.visible { 1 } else { 0 }));
        }
        for s in &self.system {
            out.push_str(&format!("system:{}={}\n", s.name, if s.visible { 1 } else { 0 }));
        }
        for c in &self.custom {
            out.push_str(&format!("custom:{}={}\n", c.path.display(), if c.visible { 1 } else { 0 }));
        }
        let _ = std::fs::write(path, out);
    }

    pub fn set_special(&mut self, id: &str, visible: bool) {
        if let Some(s) = self.special.iter_mut().find(|s| s.id == id) {
            s.visible = visible;
        }
        self.save();
    }

    pub fn set_system(&mut self, name: &str, visible: bool) {
        if let Some(s) = self.system.iter_mut().find(|s| s.name.eq_ignore_ascii_case(name)) {
            s.visible = visible;
        }
        self.save();
    }

    pub fn add_custom(&mut self, raw: &str) -> bool {
        let p = PathBuf::from(raw.trim());
        if raw.trim().is_empty() || self.custom.iter().any(|c| c.path == p) {
            return false;
        }
        self.custom.push(CustomDir { path: p, visible: true });
        self.save();
        true
    }

    pub fn set_custom(&mut self, path: &Path, visible: bool) {
        if let Some(c) = self.custom.iter_mut().find(|c| c.path == path) {
            c.visible = visible;
        }
        self.save();
    }

    pub fn remove_custom(&mut self, path: &Path) {
        self.custom.retain(|c| c.path != path);
        self.save();
    }

    pub fn set_all_special(&mut self, visible: bool) {
        for s in &mut self.special { s.visible = visible; }
        self.save();
    }

    pub fn set_all_system(&mut self, visible: bool) {
        for s in &mut self.system { s.visible = visible; }
        self.save();
    }

    pub fn reset(&mut self) {
        *self = Self::default_config();
        self.save();
    }
}

fn global() -> &'static RwLock<Config> {
    static CONFIG: OnceLock<RwLock<Config>> = OnceLock::new();
    CONFIG.get_or_init(|| RwLock::new(Config::load()))
}

pub fn config() -> RwLockReadGuard<'static, Config> {
    global().read().unwrap_or_else(|e| e.into_inner())
}

pub fn config_mut() -> RwLockWriteGuard<'static, Config> {
    global().write().unwrap_or_else(|e| e.into_inner())
}

/// Whether a special folder under "This PC" is shown in the navigation tree.
pub fn special_visible(id: &str) -> bool {
    config().special.iter().find(|s| s.id == id).map(|s| s.visible).unwrap_or(true)
}

/// Whether a directory name is hidden by the system-directory rules.
pub fn hidden_name(name: &str) -> bool {
    let cfg = config();
    cfg.system
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .is_some_and(|s| !s.visible)
}

/// Recursive visibility check for a real path.
///
/// A checked directory is visible together with all of its subdirectories; an
/// unchecked directory hides its entire subtree. Custom absolute-path rules
/// take precedence over name rules for that subtree, with the deepest matching
/// ancestor winning.
pub fn visible_in_list(path: &Path) -> bool {
    let cfg = config();
    let low = path.to_string_lossy().to_lowercase();
    let trimmed = low.trim_end_matches(['/', '\\']).to_string();

    let mut best: Option<(usize, bool)> = None;
    for c in &cfg.custom {
        let rule = c.path.to_string_lossy().to_lowercase();
        let rule = rule.trim_end_matches(['/', '\\']).to_string();
        let matches = low == rule
            || trimmed.starts_with(&format!("{rule}/"))
            || trimmed.starts_with(&format!("{rule}\\"));
        if matches {
            let depth = c.path.components().count();
            if best.map(|(d, _)| depth >= d).unwrap_or(true) {
                best = Some((depth, c.visible));
            }
        }
    }
    if let Some((_, visible)) = best {
        return visible;
    }

    for comp in path.components() {
        let name = comp.as_os_str().to_string_lossy();
        if cfg.system.iter().any(|s| s.name.eq_ignore_ascii_case(&name) && !s.visible) {
            return false;
        }
    }
    true
}

/// Re-read the configuration file (used after external edits and in tests).
pub fn reload() {
    *config_mut() = Config::load();
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn with_test_dir(f: impl FnOnce()) {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "directoryfile-system-dirs-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let prev = std::env::var_os("DIRECTORYFILE_CONFIG_DIR");
        std::env::set_var("DIRECTORYFILE_CONFIG_DIR", &dir);
        *config_mut() = Config::default_config();
        f();
        let _ = std::fs::remove_dir_all(&dir);
        *config_mut() = Config::default_config();
        match prev {
            Some(v) => std::env::set_var("DIRECTORYFILE_CONFIG_DIR", v),
            None => std::env::remove_var("DIRECTORYFILE_CONFIG_DIR"),
        }
    }

    #[test]
    fn checked_directory_includes_subdirectories() {
        with_test_dir(|| {
            let mut cfg = config_mut();
            assert!(cfg.system.iter().find(|s| s.name == "Windows").unwrap().visible);
            cfg.set_system("Windows", false);
            drop(cfg);
            let win = Path::new("C:").join("Windows");
            let deep = win.join("System32").join("drivers").join("etc").join("hosts");
            let docs = Path::new("C:").join("Users").join("anan").join("Documents");
            assert!(!visible_in_list(&win));
            assert!(!visible_in_list(&deep));
            assert!(visible_in_list(&docs));
            config_mut().set_system("Windows", true);
            assert!(visible_in_list(&win.join("System32")));
        });
    }

    #[test]
    fn unchecked_default_hides_its_subtree() {
        with_test_dir(|| {
            assert!(!visible_in_list(&Path::new("C:").join("$Recycle.Bin").join("S-1-5-21")));
            assert!(!visible_in_list(
                &Path::new("D:").join("System Volume Information").join("IndexerVolumeGuid")
            ));
            assert!(visible_in_list(&Path::new("D:").join("Books").join("2026")));
        });
    }

    #[test]
    fn custom_rule_can_hide_or_reallow_a_subtree() {
        with_test_dir(|| {
            let private = Path::new("D:").join("Work").join("Private");
            let inside = private.join("sub").join("a.txt");
            let public = Path::new("D:").join("Work").join("Public");
            let allowed = private.join("Allowed");
            let mut cfg = config_mut();
            cfg.add_custom(&private.to_string_lossy());
            drop(cfg);
            assert!(visible_in_list(&inside));
            config_mut().set_custom(&private, false);
            assert!(!visible_in_list(&private));
            assert!(!visible_in_list(&inside));
            assert!(visible_in_list(&public));
            let mut cfg = config_mut();
            cfg.add_custom(&allowed.to_string_lossy());
            drop(cfg);
            assert!(visible_in_list(&allowed.join("ok.txt")));
            let mut cfg = config_mut();
            cfg.remove_custom(&private);
            cfg.remove_custom(&allowed);
        });
    }

    #[test]
    fn config_persists_as_utf8() {
        with_test_dir(|| {
            Config::default_config().set_special("documents", false);
            let text = std::fs::read_to_string(Config::file()).unwrap_or_default();
            assert!(text.contains("special:documents=0"));
            let cfg2 = Config::load();
            assert!(!cfg2.special.iter().find(|s| s.id == "documents").unwrap().visible);
        });
    }
}
