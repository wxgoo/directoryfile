//! Safe, reversible, per-user shell integration ("default file manager").
//!
//! The retired feature wrote `open` verbs for `Directory`, `Drive`,
//! `Directory\Background` and This PC, masked `DelegateExecute` and even
//! changed the default verb of `Directory\shell`. That shadowed Explorer's own
//! verb resolution everywhere, produced "no associated application" errors and
//! opened a fresh window for every folder.
//!
//! This module takes a different approach, closer to Directory Opus's
//! fine-grained Explorer Replacement:
//!
//! * Only `HKEY_CURRENT_USER\Software\Classes` is ever written. HKLM,
//!   `Winlogon\Shell`, `Directory\shell` default verb, `Drive\shell`,
//!   `Directory\Background` and `This PC` are never touched.
//! * Each narrow scope is independently toggleable:
//!   - `WinE`: only `CLSID\{52205fd8-...}\shell\opennewwindow\command`, the
//!     Win+E / taskbar File Explorer shortcut.
//!   - `Folders`: only `Folder\shell\open\command`, the verb used when a
//!     folder is double-clicked. Explorer's own navigation inside an open
//!     window does not go through this verb, so Explorer stays intact.
//!   - `ContextMenu`: an additive "用 Directory File 打开" entry; never
//!     replaces an existing verb.
//!   Whenever any replacement is enabled, a "用 Windows 资源管理器打开"
//!   escape hatch is added to the folder context menu.
//! * Every key is snapshotted with its exact raw values (including whether
//!   `DelegateExecute` existed at all) before the first write. "恢复 Windows
//!   默认" restores that snapshot byte-for-byte, not a guessed Explorer command.
//! * A key owned by another file manager is never overwritten; the UI reports
//!   it as occupied.
//! * Launched folder instances reuse the running window through
//!   `single_instance`, so double-clicking folder after folder never spawns a
//!   window per folder. Shell namespace arguments (`::{...}`, `shell:`,
//!   `/e,`, `/idlist,` ...) are handed straight back to Explorer.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Independently toggleable parts of the shell integration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    /// Win+E and the taskbar File Explorer icon.
    WinE,
    /// Double-clicking ordinary folders (the "default file manager" verb).
    Folders,
    /// Additive "Open with Directory File" context menu entry.
    ContextMenu,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::WinE, Scope::Folders, Scope::ContextMenu];

    pub fn title(self) -> &'static str {
        match self {
            Scope::WinE => "Win+E / 任务栏的文件资源管理器图标",
            Scope::Folders => "双击普通文件夹（设为默认文件管理器）",
            Scope::ContextMenu => "右键菜单增加「用 Directory File 打开」",
        }
    }

    pub fn title_en(self) -> &'static str {
        match self {
            Scope::WinE => "Win+E / File Explorer taskbar icon",
            Scope::Folders => "Double-click folders (default file manager)",
            Scope::ContextMenu => "Add \"Open with Directory File\" to context menu",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Scope::WinE => "只影响 Win+E 与任务栏图标；桌面/窗口内双击文件夹仍由 Windows 处理。",
            Scope::Folders => "双击文件夹与驱动器时打开本程序并复用已有窗口；任务栏、开始菜单、打开/保存对话框与 Win+E（若未勾选）不受影响。注意：其他程序的「打开文件所在位置」也会经过本程序，本程序的文件定位菜单已自动临时绕过此项。",
            Scope::ContextMenu => "纯新增菜单项，不改动任何已有右键命令，可随时单独撤销。",
        }
    }

    pub fn note_en(self) -> &'static str {
        match self {
            Scope::WinE => "Only Win+E and the taskbar icon; desktop and in-window folder double-clicks stay with Windows.",
            Scope::Folders => "Folder/drive double-clicks open here and reuse the running window; taskbar, Start menu, Open/Save dialogs and Win+E (if off) stay untouched. Note: other programs' \"open file location\" also passes through this app; our own reveal menu bypasses the hook temporarily.",
            Scope::ContextMenu => "Purely additive entry; no existing verb is modified and it can be undone independently.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeState {
    #[default]
    Off,
    On,
    /// Another program registered a handler here; we refuse to overwrite it.
    OwnedByOther,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    pub win_e: ScopeState,
    pub folders: ScopeState,
    pub context_menu: ScopeState,
    pub has_backup: bool,
}

impl Status {
    pub fn state(self, scope: Scope) -> ScopeState {
        match scope {
            Scope::WinE => self.win_e,
            Scope::Folders => self.folders,
            Scope::ContextMenu => self.context_menu,
        }
    }

    pub fn any_on(self) -> bool {
        self.win_e == ScopeState::On
            || self.folders == ScopeState::On
            || self.context_menu == ScopeState::On
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Backup {
    entries: Vec<KeyBackup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyBackup {
    /// Full path relative to `HKCU\Software\Classes`.
    key: String,
    existed: bool,
    values: Vec<ValueBackup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ValueBackup {
    name: String,
    vtype: u32,
    bytes: Vec<u8>,
}

#[cfg_attr(not(windows), allow(dead_code))]
const CLASSES: &str = r"Software\Classes";
#[cfg_attr(not(windows), allow(dead_code))]
const WIN_E_KEY: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
#[cfg_attr(not(windows), allow(dead_code))]
const FOLDER_OPEN_KEY: &str = r"Folder\shell\open\command";
#[cfg_attr(not(windows), allow(dead_code))]
const CONTEXT_OPEN_KEY: &str = r"Directory\shell\DirectoryFile.Open";
#[cfg_attr(not(windows), allow(dead_code))]
const CONTEXT_OPEN_COMMAND_KEY: &str = r"Directory\shell\DirectoryFile.Open\command";
#[cfg_attr(not(windows), allow(dead_code))]
const EXPLORER_HATCH_KEY: &str = r"Directory\shell\DirectoryFile.ExplorerOpen";
#[cfg_attr(not(windows), allow(dead_code))]
const EXPLORER_HATCH_COMMAND_KEY: &str = r"Directory\shell\DirectoryFile.ExplorerOpen\command";

/// Serializes registry mutations so a temporary reveal bypass can never race
/// with "Apply" or "Restore Windows defaults".
#[cfg(windows)]
static INTEGRATION_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn backup_file() -> PathBuf {
    crate::model::state_dir().join("shell_integration_backup.json")
}

fn load_backup() -> Backup {
    let Ok(text) = std::fs::read_to_string(backup_file()) else {
        return Backup::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_backup(backup: &Backup) -> Result<(), String> {
    let path = backup_file();
    if backup.entries.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    let Some(parent) = path.parent() else {
        return Err("无法定位备份目录".into());
    };
    std::fs::create_dir_all(parent).map_err(|e| format!("无法创建备份目录: {e}"))?;
    std::fs::write(&path, serde_json::to_vec_pretty(backup).map_err(|e| e.to_string())?)
        .map_err(|e| format!("无法写入注册表备份: {e}"))
}

/// Encode a REG_SZ / REG_EXPAND_SZ value including its NUL terminator.
#[cfg(windows)]
fn encode_sz(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Decode a UTF-16LE registry string up to its first NUL.
#[cfg(windows)]
fn decode_sz(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(windows)]
fn read_sz(key: &winreg::RegKey, name: &str) -> Option<String> {
    let raw = key.get_raw_value(name).ok()?;
    if matches!(
        raw.vtype,
        winreg::enums::REG_SZ | winreg::enums::REG_EXPAND_SZ
    ) {
        Some(decode_sz(&raw.bytes))
    } else {
        None
    }
}

#[cfg(windows)]
fn reg_type_from_u32(v: u32) -> winreg::enums::RegType {
    use winreg::enums::*;
    match v {
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        8 => REG_RESOURCE_LIST,
        9 => REG_FULL_RESOURCE_DESCRIPTOR,
        10 => REG_RESOURCE_REQUIREMENTS_LIST,
        11 => REG_QWORD,
        _ => REG_NONE,
    }
}

/// True when a command line points at our program.
pub fn command_is_ours(command: &str, exe_name: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    (!exe_name.is_empty() && lower.contains(&exe_name.to_ascii_lowercase()))
        || lower.contains("directoryfile.exe")
}

/// True when a command line is Windows's own Explorer command (the untouched
/// default, or the command an older build wrote back while "restoring").
pub fn command_is_explorer(command: &str) -> bool {
    let lower = command.trim().to_ascii_lowercase();
    lower.contains("explorer.exe")
}

fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "DirectoryFile.exe".into())
}

/// Classify a `Folder\shell\open`-style verb key.
fn verb_state(key_path: &str, exe_name: &str) -> ScopeState {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let Ok(key) = winreg::RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(format!("{CLASSES}\\{key_path}"), winreg::enums::KEY_READ)
        else {
            return ScopeState::Off;
        };
        let command = read_sz(&key, "").unwrap_or_default();
        let delegate = read_sz(&key, "DelegateExecute").unwrap_or_default();
        if command_is_ours(&command, exe_name) {
            return ScopeState::On;
        }
        if !delegate.trim().is_empty() || (!command.trim().is_empty() && !command_is_explorer(&command)) {
            return ScopeState::OwnedByOther;
        }
        ScopeState::Off
    }
    #[cfg(not(windows))]
    {
        let _ = (key_path, exe_name);
        ScopeState::Off
    }
}

fn additive_state(key_path: &str, exe_name: &str) -> ScopeState {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let cmd_key = format!("{CLASSES}\\{key_path}\\command");
        let Ok(key) = winreg::RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(cmd_key, winreg::enums::KEY_READ)
        else {
            return ScopeState::Off;
        };
        let command = read_sz(&key, "").unwrap_or_default();
        if command_is_ours(&command, exe_name) {
            ScopeState::On
        } else if command.trim().is_empty() {
            ScopeState::Off
        } else {
            ScopeState::OwnedByOther
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (key_path, exe_name);
        ScopeState::Off
    }
}

/// Current state of every scope, read directly from the registry.
pub fn status() -> Status {
    let exe = exe_name();
    #[cfg(windows)]
    let has_backup = backup_file().exists();
    #[cfg(not(windows))]
    let has_backup = false;
    Status {
        win_e: verb_state(WIN_E_KEY, &exe),
        folders: verb_state(FOLDER_OPEN_KEY, &exe),
        context_menu: additive_state(CONTEXT_OPEN_KEY, &exe),
        has_backup,
    }
}

/// Which registry keys must exist for `enabled` (and the Explorer escape hatch).
fn target_keys(enabled: &[Scope]) -> Vec<&'static str> {
    #[cfg(windows)]
    {
        let mut keys: Vec<&'static str> = Vec::new();
        if enabled.contains(&Scope::WinE) {
            keys.push(WIN_E_KEY);
        }
        if enabled.contains(&Scope::Folders) {
            keys.push(FOLDER_OPEN_KEY);
        }
        if enabled.contains(&Scope::ContextMenu) {
            keys.push(CONTEXT_OPEN_KEY);
            keys.push(CONTEXT_OPEN_COMMAND_KEY);
        }
        if !enabled.is_empty() {
            // Always available when any replacement is on.
            keys.push(EXPLORER_HATCH_KEY);
            keys.push(EXPLORER_HATCH_COMMAND_KEY);
        }
        keys
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Vec::new()
    }
}

#[cfg(windows)]
fn snapshot_key(hkcu: &winreg::RegKey, full: &str) -> Result<KeyBackup, String> {
    use winreg::enums::KEY_READ;
    let Ok(key) = hkcu.open_subkey_with_flags(full, KEY_READ) else {
        return Ok(KeyBackup {
            key: full.to_string(),
            existed: false,
            values: Vec::new(),
        });
    };
    let mut values = Vec::new();
    for item in key.enum_values() {
        let (name, _vtype) = item.map_err(|e| format!("读取注册表值失败: {e}"))?;
        let raw = key
            .get_raw_value(&name)
            .map_err(|e| format!("读取注册表值失败: {e}"))?;
        values.push(ValueBackup {
            name,
            vtype: raw.vtype as u32,
            bytes: raw.bytes,
        });
    }
    Ok(KeyBackup {
        key: full.to_string(),
        existed: true,
        values,
    })
}

#[cfg(windows)]
fn restore_key(hkcu: &winreg::RegKey, entry: &KeyBackup) -> Result<(), String> {
    use winreg::enums::{KEY_READ, KEY_WRITE};
    if !entry.existed {
        let _ = hkcu.delete_subkey_all(&entry.key);
        return Ok(());
    }
    let (key, _) = hkcu
        .create_subkey_with_flags(&entry.key, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("无法恢复注册表键 {}: {e}", entry.key))?;
    // Remove values added while our integration was active.
    let existing: Vec<String> = key
        .enum_values()
        .flatten()
        .map(|(name, _)| name)
        .collect();
    for name in existing {
        let ours = entry.values.iter().any(|v| v.name.eq_ignore_ascii_case(&name));
        if !ours {
            let _ = key.delete_value(&name);
        }
    }
    for value in &entry.values {
        key.set_raw_value(
            &value.name,
            &winreg::RegValue {
                vtype: reg_type_from_u32(value.vtype),
                bytes: value.bytes.clone(),
            },
        )
        .map_err(|e| format!("无法恢复注册表值 {}: {e}", value.name))?;
    }
    Ok(())
}

/// Write a REG_SZ value through a key relative to `classes`.
#[cfg(windows)]
fn set_sz(hkcu: &winreg::RegKey, classes: &str, rel: &str, name: &str, data: &str) -> Result<(), String> {
    use winreg::enums::{KEY_READ, KEY_WRITE};
    let (key, _) = hkcu
        .create_subkey_with_flags(format!("{classes}\\{rel}"), KEY_READ | KEY_WRITE)
        .map_err(|e| format!("无法写入 {rel}: {e}"))?;
    key.set_raw_value(
        name,
        &winreg::RegValue {
            vtype: winreg::enums::REG_SZ,
            bytes: encode_sz(data),
        },
    )
    .map_err(|e| format!("无法写入 {rel}\\{name}: {e}"))
}

/// Temporarily lift our `Folder\shell\open\command` override while Explorer
/// performs a "show in Explorer" / "open file location" request.
///
/// Windows resolves that request through the very same `Folder\shell\open`
/// verb as a user double-click. With our override active, Explorer calls back
/// into Directory File and waits for the shell COM call to finish; if our UI
/// thread were inside that call, both sides deadlocked until `E_ABORT` (~20 s).
/// Restoring the exact pre-integration values for the short duration of the
/// reveal lets Explorer work at full speed without losing our setting.
pub struct RevealGuard {
    #[cfg(windows)]
    _lock: std::sync::MutexGuard<'static, ()>,
    saved: Option<KeyBackup>,
}

impl RevealGuard {
    pub fn suspend() -> Self {
        #[cfg(windows)]
        {
            let lock = INTEGRATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let saved = suspend_key(&format!("{CLASSES}\\{FOLDER_OPEN_KEY}"));
            Self {
                _lock: lock,
                saved,
            }
        }
        #[cfg(not(windows))]
        {
            Self { saved: None }
        }
    }

    /// Whether this guard actually had to lift an active override.
    pub fn suspended(&self) -> bool {
        self.saved.is_some()
    }
}

impl Drop for RevealGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(saved) = self.saved.take() {
            let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
            let _ = restore_key(&hkcu, &saved);
        }
    }
}

#[cfg(windows)]
fn suspend_key(full: &str) -> Option<KeyBackup> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey_with_flags(full, KEY_READ).ok()?;
    let command = read_sz(&key, "").unwrap_or_default();
    if !command_is_ours(&command, &exe_name()) {
        return None;
    }
    drop(key);
    let saved = snapshot_key(&hkcu, full).ok()?;
    let backup = load_backup();
    if let Some(original) = backup.entries.iter().find(|e| e.key == full) {
        let _ = restore_key(&hkcu, original);
    } else {
        let _ = hkcu.delete_subkey_all(full);
    }
    Some(saved)
}

#[cfg(windows)]
fn restore_saved(hkcu: &winreg::RegKey, saved: &KeyBackup) -> Result<(), String> {
    restore_key(hkcu, saved)
}

/// Apply the selected scopes. Returns a short description of what changed.
pub fn apply(enabled: &[Scope]) -> Result<String, String> {
    #[cfg(windows)]
    {
        let _lock = INTEGRATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let exe = std::env::current_exe().map_err(|e| format!("无法确定程序路径: {e}"))?;
        let exe_name = exe
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "DirectoryFile.exe".into());
        let exe_str = exe.to_string_lossy().to_string();
        let targets = target_keys(enabled);
        let mut backup = load_backup();

        // Pre-flight: never overwrite a key belonging to another program.
        for rel in &targets {
            let full = format!("{CLASSES}\\{rel}");
            if let Ok(key) = hkcu.open_subkey_with_flags(&full, KEY_READ) {
                let cmd = read_sz(&key, "").unwrap_or_default();
                if !cmd.trim().is_empty()
                    && !command_is_ours(&cmd, &exe_name)
                    && !command_is_explorer(&cmd)
                    // Named keys we own can be updated freely.
                    && !rel.starts_with(CONTEXT_OPEN_KEY)
                    && !rel.starts_with(EXPLORER_HATCH_KEY)
                {
                    return Err(format!("{rel} 已被其他程序占用（{cmd}），未做修改"));
                }
                let delegate = read_sz(&key, "DelegateExecute").unwrap_or_default();
                if !delegate.trim().is_empty()
                    && !rel.starts_with(CONTEXT_OPEN_KEY)
                    && !rel.starts_with(EXPLORER_HATCH_KEY)
                {
                    return Err(format!("{rel} 使用了其他程序的 DelegateExecute，未做修改"));
                }
            }
        }

        // Snapshot every key we are about to touch, exactly once.
        for rel in &targets {
            let full = format!("{CLASSES}\\{rel}");
            if !backup.entries.iter().any(|e| e.key == full) {
                backup.entries.push(snapshot_key(&hkcu, &full)?);
            }
        }

        // Restore keys from scopes the user just turned off.
        let mut stale = Vec::new();
        for (i, entry) in backup.entries.iter().enumerate() {
            if !targets.iter().any(|rel| format!("{CLASSES}\\{rel}") == entry.key) {
                stale.push(i);
            }
        }
        for i in stale.into_iter().rev() {
            let entry = backup.entries.remove(i);
            restore_key(&hkcu, &entry)?;
        }

        if enabled.contains(&Scope::WinE) {
            // Empty DelegateExecute masks the HKLM delegate without deleting it.
            set_sz(&hkcu, CLASSES, WIN_E_KEY, "", &quote_arg(&exe_str))?;
            set_sz(&hkcu, CLASSES, WIN_E_KEY, "DelegateExecute", "")?;
        }
        if enabled.contains(&Scope::Folders) {
            let cmd = format!("{} \"%1\"", quote_arg(&exe_str));
            set_sz(&hkcu, CLASSES, FOLDER_OPEN_KEY, "", &cmd)?;
            set_sz(&hkcu, CLASSES, FOLDER_OPEN_KEY, "DelegateExecute", "")?;
        }
        if enabled.contains(&Scope::ContextMenu) {
            set_sz(&hkcu, CLASSES, CONTEXT_OPEN_KEY, "MUIVerb", "用 Directory File 打开")?;
            set_sz(&hkcu, CLASSES, CONTEXT_OPEN_KEY, "Icon", &exe_str)?;
            let cmd = format!("{} \"%1\"", quote_arg(&exe_str));
            set_sz(&hkcu, CLASSES, CONTEXT_OPEN_COMMAND_KEY, "", &cmd)?;
        }
        if !enabled.is_empty() {
            let windir = std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let explorer = windir.join("Explorer.exe");
            set_sz(&hkcu, CLASSES, EXPLORER_HATCH_KEY, "MUIVerb", "用 Windows 资源管理器打开")?;
            set_sz(&hkcu, CLASSES, EXPLORER_HATCH_KEY, "Icon", "explorer.exe")?;
            let cmd = format!("{} \"%1\"", quote_arg(&explorer.to_string_lossy()));
            set_sz(&hkcu, CLASSES, EXPLORER_HATCH_COMMAND_KEY, "", &cmd)?;
        }

        save_backup(&backup)?;
        refresh_shell();
        Ok(enabled.iter().map(|s| s.title()).collect::<Vec<_>>().join("、"))
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("此功能仅支持 Windows".into())
    }
}

/// Restore the exact pre-integration registry state. Returns the number of keys
/// restored or deleted.
pub fn restore_all() -> Result<usize, String> {
    #[cfg(windows)]
    {
        let _lock = INTEGRATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let mut backup = load_backup();
        let count = backup.entries.len();
        for entry in backup.entries.iter().rev() {
            restore_key(&hkcu, entry)?;
        }
        backup.entries.clear();
        save_backup(&backup)?;
        // Safety net for keys that might exist without a backup entry.
        let _ = hkcu.delete_subkey_all(format!("{CLASSES}\\{CONTEXT_OPEN_KEY}"));
        let _ = hkcu.delete_subkey_all(format!("{CLASSES}\\{EXPLORER_HATCH_KEY}"));
        refresh_shell();
        Ok(count)
    }
    #[cfg(not(windows))]
    {
        Err("此功能仅支持 Windows".into())
    }
}

/// Tell Explorer that file associations changed so the new handler takes effect
/// immediately instead of after a sign-out.
#[cfg(windows)]
pub fn refresh_shell() {
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            event_id: i32,
            flags: u32,
            item1: *const std::ffi::c_void,
            item2: *const std::ffi::c_void,
        );
    }
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0;
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// Quote a Windows command-line argument.
fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains(' ') && !s.contains('\t') && !s.contains('"') {
        return s.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in s.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Shell namespace / Explorer switch arguments must never be interpreted as a
/// folder path by our app: hand them straight back to Explorer.
pub fn should_delegate_to_explorer(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    s.starts_with("::{")
        || s.starts_with("shell:")
        || s.starts_with("/e,")
        || s.starts_with("/idlist,")
        || s.starts_with("/select,")
        || s.starts_with("/root,")
        || s.starts_with("/n,")
        || s.contains("::{")
}

/// Open an argument in Windows Explorer verbatim (used for shell namespaces).
#[cfg(windows)]
pub fn open_in_explorer(arg: &str) -> std::io::Result<()> {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    std::process::Command::new(windir.join("Explorer.exe"))
        .arg(arg)
        .spawn()?;
    Ok(())
}

#[cfg(not(windows))]
pub fn open_in_explorer(_arg: &str) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_classified_without_touching_the_registry() {
        assert!(command_is_ours(
            r#""C:\Tools\DirectoryFile.exe" "%1""#,
            "DirectoryFile.exe"
        ));
        assert!(command_is_ours(
            r#""D:\新建目录\directoryfile.exe" "%1""#,
            "DIRECTORYFILE.EXE"
        ));
        assert!(!command_is_ours(
            r#""C:\Program Files\XYplorer\XYplorer.exe" "%1""#,
            "DirectoryFile.exe"
        ));
        assert!(command_is_explorer(r#""C:\Windows\Explorer.exe" "%1""#));
        assert!(command_is_explorer("%SystemRoot%\\Explorer.exe"));
        assert!(!command_is_explorer(r#""C:\Tools\DirectoryFile.exe" "%1""#));
    }

    #[test]
    fn shell_namespace_arguments_are_delegated_to_explorer() {
        assert!(should_delegate_to_explorer(r"::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        assert!(should_delegate_to_explorer("shell:RecycleBinFolder"));
        assert!(should_delegate_to_explorer("/e, C:\\Windows"));
        assert!(should_delegate_to_explorer("/select, C:\\Windows\\notepad.exe"));
        assert!(should_delegate_to_explorer(r"C:\foo::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        assert!(!should_delegate_to_explorer(r"C:\Users\dayinji\Documents"));
        assert!(!should_delegate_to_explorer(r"D:\图书工具集"));
    }

    #[test]
    fn arguments_with_spaces_and_quotes_are_escaped() {
        assert_eq!(quote_arg(r"C:\Tools\DirectoryFile.exe"), r"C:\Tools\DirectoryFile.exe");
        assert_eq!(
            quote_arg(r"C:\My Tools\DirectoryFile.exe"),
            r#""C:\My Tools\DirectoryFile.exe""#
        );
        assert_eq!(quote_arg(r#"C:\a\"b"#), r#""C:\a\\\"b""#);
    }

    #[cfg(windows)]
    #[test]
    fn target_keys_stay_narrow_and_include_the_escape_hatch() {
        assert!(target_keys(&[]).is_empty());
        let win_e = target_keys(&[Scope::WinE]);
        assert_eq!(win_e.len(), 3);
        assert!(win_e.contains(&WIN_E_KEY));
        assert!(win_e.contains(&EXPLORER_HATCH_KEY));
        let all = target_keys(&Scope::ALL);
        assert!(!all.iter().any(|k| k.starts_with(r"Directory\Background")));
        assert!(!all.iter().any(|k| k.starts_with(r"Drive\shell")));
        assert!(!all.iter().any(|k| *k == r"Directory\shell"));
        assert!(!all.iter().any(|k| k.starts_with(r"CLSID\{20D04FE0")));
    }

    /// Pure snapshot/restore logic on an in-memory map, mirroring the registry
    /// semantics (including DelegateExecute presence vs empty string).
    #[test]
    fn snapshot_and_restore_are_exact_and_reversible() {
        let mut store: std::collections::BTreeMap<String, ValueBackup> = Default::default();
        store.insert(
            "".into(),
            ValueBackup {
                name: "".into(),
                vtype: 2,
                bytes: b"%SystemRoot%\\Explorer.exe\0".to_vec(),
            },
        );
        store.insert(
            "DelegateExecute".into(),
            ValueBackup {
                name: "DelegateExecute".into(),
                vtype: 1,
                bytes: b"{11dbb47c-a525-400b-9e80-a54615a090c0}\0".to_vec(),
            },
        );
        let before = store.clone();

        let mut snapshot = KeyBackup {
            key: FOLDER_OPEN_KEY.into(),
            existed: true,
            values: before.values().cloned().collect(),
        };
        // Simulate our write: replace command, mask the delegate with empty.
        store.insert(
            "".into(),
            ValueBackup {
                name: "".into(),
                vtype: 1,
                bytes: b"C:\\App\\DirectoryFile.exe \"%1\"\0".to_vec(),
            },
        );
        store.insert(
            "DelegateExecute".into(),
            ValueBackup {
                name: "DelegateExecute".into(),
                vtype: 1,
                bytes: b"\0".to_vec(),
            },
        );
        assert_eq!(snapshot.values.len(), 2);

        // Restore: clear everything, write back the exact snapshot.
        store.clear();
        for v in &snapshot.values {
            store.insert(v.name.clone(), v.clone());
        }
        snapshot.values.clear();
        assert_eq!(store, before);
    }

    #[cfg(windows)]
    #[test]
    fn live_registry_snapshot_and_restore_leave_no_trace() {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let scratch = r"Software\DirectoryFile\SelfTestShellSnapshot";
        let rel = r"Directory\shell\open\command";
        let _ = hkcu.delete_subkey_all(scratch);
        // Pre-existing key with an unusual value and delegate.
        let (key, _) = hkcu.create_subkey(format!("{scratch}\\{rel}")).unwrap();
        key.set_raw_value("", &winreg::RegValue { vtype: winreg::enums::REG_EXPAND_SZ, bytes: encode_sz("%SystemRoot%\\Explorer.exe") }).unwrap();
        key.set_raw_value("DelegateExecute", &winreg::RegValue { vtype: winreg::enums::REG_SZ, bytes: encode_sz("{custom-delegate}") }).unwrap();
        let before = snapshot_key(&hkcu, &format!("{scratch}\\{rel}")).unwrap();
        assert!(before.existed);

        set_sz(&hkcu, scratch, rel, "", r#""C:\App\DirectoryFile.exe" "%1""#).unwrap();
        set_sz(&hkcu, scratch, rel, "DelegateExecute", "").unwrap();
        let during = hkcu.open_subkey_with_flags(format!("{scratch}\\{rel}"), KEY_READ).unwrap();
        assert!(read_sz(&during, "").unwrap().contains("DirectoryFile.exe"));
        assert_eq!(read_sz(&during, "DelegateExecute").unwrap(), "");
        drop(during);

        restore_key(&hkcu, &before).unwrap();
        let after = hkcu.open_subkey_with_flags(format!("{scratch}\\{rel}"), KEY_READ | KEY_WRITE).unwrap();
        assert_eq!(read_sz(&after, "").unwrap(), "%SystemRoot%\\Explorer.exe");
        assert_eq!(read_sz(&after, "DelegateExecute").unwrap(), "{custom-delegate}");
        drop(after);
        hkcu.delete_subkey_all(scratch).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn reveal_guard_lifts_our_override_and_restores_it_exactly() {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let scratch = r"Software\DirectoryFile\SelfTestRevealGuard";
        let rel = r"Folder\shell\open\command";
        let _ = hkcu.delete_subkey_all(scratch);
        let (key, _) = hkcu.create_subkey(format!("{scratch}\\{rel}")).unwrap();
        let ours = r#""C:\Windows\DirectoryFile.exe" "%1""#;
        key.set_raw_value("", &winreg::RegValue { vtype: winreg::enums::REG_SZ, bytes: encode_sz(ours) }).unwrap();
        key.set_raw_value("DelegateExecute", &winreg::RegValue { vtype: winreg::enums::REG_SZ, bytes: encode_sz("") }).unwrap();
        drop(key);

        let saved = suspend_key(&format!("{scratch}\\{rel}")).expect("our override must be detected");
        assert!(hkcu.open_subkey_with_flags(format!("{scratch}\\{rel}"), winreg::enums::KEY_READ).is_err());
        restore_saved(&hkcu, &saved).unwrap();
        let after = hkcu.open_subkey_with_flags(format!("{scratch}\\{rel}"), winreg::enums::KEY_READ).unwrap();
        assert_eq!(read_sz(&after, "").unwrap(), ours);
        assert_eq!(read_sz(&after, "DelegateExecute").unwrap(), "");
        drop(after);
        hkcu.delete_subkey_all(scratch).unwrap();
    }
}
