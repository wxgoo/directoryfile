//! Undo the shell registry overrides left behind by the retired
//! "set as the default file manager" feature.
//!
//! An older version could register itself as the folder handler by writing
//! the `open` verbs for folders, drives and "This PC" under
//! `HKEY_CURRENT_USER\Software\Classes`. That feature is gone: the per-user
//! overrides shadowed Explorer's own handler and made Explorer open a fresh
//! window for every folder, even after the old "restore" step wrote Explorer's
//! command back into those same keys.
//!
//! This module only *removes* that leftover. It never writes a registry
//! value, and it only deletes a key or value while it still holds exactly
//! what the old feature put there: Explorer's own command, a command that
//! points at DirectoryFile.exe, or the "Directory File" menu label. Anything
//! else under those keys is left untouched.

/// The name of this program, used to recognise a handler command that points
/// at it.
#[cfg(windows)]
fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default()
}

/// What Windows itself uses to open a folder: Explorer with the clicked path
/// passed in as `%1`. This is also exactly what the old "restore" step wrote
/// into the per-user keys, which is why the cleanup can recognise it.
#[cfg(windows)]
fn explorer_command() -> String {
    let root = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    format!("\"{}\" \"%1\"", root.join("Explorer.exe").display())
}

/// Is `command` something the retired feature wrote? Either Explorer's own
/// command (the old restore step) or a command naming this program (the old
/// register step).
fn command_is_ours(command: &str, exe: &str, explorer_cmd: &str) -> bool {
    let c = command.trim();
    if c.is_empty() {
        return false;
    }
    if c.eq_ignore_ascii_case(explorer_cmd.trim()) {
        return true;
    }
    let lower = c.to_ascii_lowercase();
    (!exe.is_empty() && lower.contains(&exe.to_ascii_lowercase()))
        || lower.contains("directoryfile.exe")
}

/// Decide whether the `open` verb key is one the old feature wrote. Only the
/// values it left behind count: the Explorer command, a command naming this
/// program, or the "Directory File" menu label.
fn open_verb_is_ours(
    verb_default: Option<&str>,
    mui_verb: Option<&str>,
    command_default: Option<&str>,
    exe: &str,
    explorer_cmd: &str,
) -> bool {
    let matches = |v: Option<&str>| {
        v.map(|v| command_is_ours(v, exe, explorer_cmd))
            .unwrap_or(false)
    };
    mui_verb.map(|v| v.trim() == "Directory File").unwrap_or(false)
        || matches(verb_default)
        || matches(command_default)
}

#[cfg(windows)]
const CLASSES: &str = r"Software\Classes";
#[cfg(windows)]
const OPEN_VERBS: [&str; 3] = [
    r"Directory\shell\open",
    r"Directory\Background\shell\open",
    r"Drive\shell\open",
];
#[cfg(windows)]
const THIS_PC_OPEN: &str = r"CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\shell\open";
#[cfg(windows)]
const SHELL_DEFAULTS: [&str; 2] = [r"Directory\shell", r"Drive\shell"];

/// Remove the per-user shell overrides the retired feature wrote. Returns the
/// number of entries removed. Safe to call on every start: once the leftovers
/// are gone it finds nothing and changes nothing.
pub fn cleanup_legacy() -> usize {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let removed = cleanup_classes(&hkcu, CLASSES, &exe_name(), &explorer_command());
        if removed > 0 {
            refresh_shell();
        }
        removed
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Tell the running shell that folder associations changed, so Explorer stops
/// using the cached handler right away instead of after a restart.
#[cfg(windows)]
fn refresh_shell() {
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

/// The cleanup itself, rooted at `classes` (`Software\Classes` in production,
/// a scratch key in tests).
#[cfg(windows)]
fn cleanup_classes(
    hkcu: &winreg::RegKey,
    classes: &str,
    exe: &str,
    explorer_cmd: &str,
) -> usize {
    use winreg::enums::{KEY_READ, KEY_WRITE};
    let mut removed = 0usize;
    let path = |rel: &str| format!("{classes}\\{rel}");

    for rel in OPEN_VERBS {
        let verb = path(rel);
        let ours = {
            let Ok(key) = hkcu.open_subkey_with_flags(&verb, KEY_READ) else {
                continue;
            };
            let verb_default = key.get_value::<String, _>("").ok();
            let mui_verb = key.get_value::<String, _>("MUIVerb").ok();
            let command_default = key
                .open_subkey_with_flags("command", KEY_READ)
                .ok()
                .and_then(|c| c.get_value::<String, _>("").ok());
            open_verb_is_ours(
                verb_default.as_deref(),
                mui_verb.as_deref(),
                command_default.as_deref(),
                exe,
                explorer_cmd,
            )
        };
        if ours && hkcu.delete_subkey_all(&verb).is_ok() {
            removed += 1;
        }
    }

    // "This PC" only carries the command key the old feature wrote. The
    // `shell` key itself may hold other verbs, so only `open` is removed.
    let this_pc = path(THIS_PC_OPEN);
    let this_pc_command = hkcu
        .open_subkey_with_flags(&this_pc, KEY_READ)
        .ok()
        .and_then(|k| k.open_subkey_with_flags("command", KEY_READ).ok())
        .and_then(|c| c.get_value::<String, _>("").ok());
    if this_pc_command
        .as_deref()
        .map(|c| command_is_ours(c, exe, explorer_cmd))
        .unwrap_or(false)
        && hkcu.delete_subkey_all(&this_pc).is_ok()
    {
        removed += 1;
    }

    // The old register step set the default verb of these shell keys to
    // "open". Drop that value only - the keys and any other verbs stay.
    for rel in SHELL_DEFAULTS {
        let shell = path(rel);
        let Ok(key) = hkcu.open_subkey_with_flags(&shell, KEY_READ | KEY_WRITE) else {
            continue;
        };
        let default = key.get_value::<String, _>("").ok();
        if default.as_deref().map(str::trim) == Some("open") && key.delete_value("").is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_from_the_retired_feature_are_recognised() {
        let explorer = r#""C:\Windows\Explorer.exe" "%1""#;
        assert!(command_is_ours(explorer, "DirectoryFile.exe", explorer));
        assert!(command_is_ours(
            r#""C:\Tools\DirectoryFile.exe" "%1""#,
            "DirectoryFile.exe",
            explorer
        ));
        // Case differences must not matter.
        assert!(command_is_ours(
            r#""c:\tools\directoryfile.exe" "%1""#,
            "DIRECTORYFILE.EXE",
            explorer
        ));
        // Unrelated handlers (another file manager, a bare explorer.exe) are
        // not ours and are left alone.
        assert!(!command_is_ours(
            r#""C:\Program Files\Other\fm.exe" "%1""#,
            "DirectoryFile.exe",
            explorer
        ));
        assert!(!command_is_ours(
            r#""C:\Windows\explorer.exe""#,
            "DirectoryFile.exe",
            explorer
        ));
        assert!(!command_is_ours("", "DirectoryFile.exe", explorer));
    }

    #[test]
    fn only_the_open_verb_the_old_feature_wrote_is_claimed() {
        let explorer = r#""C:\Windows\Explorer.exe" "%1""#;
        let exe = "DirectoryFile.exe";
        // Left by the old "restore": Explorer's command written back into the
        // per-user open verb.
        assert!(open_verb_is_ours(
            Some(explorer),
            None,
            Some(explorer),
            exe,
            explorer
        ));
        // Left by the old "set as default": the program itself + its label.
        assert!(open_verb_is_ours(
            Some(r#""C:\Apps\DirectoryFile.exe" "%1""#),
            Some("Directory File"),
            Some(r#""C:\Apps\DirectoryFile.exe" "%1""#),
            exe,
            explorer
        ));
        // A verb someone else wrote must survive, even if it has a label.
        assert!(!open_verb_is_ours(
            Some(r#""C:\Windows\System32\notepad.exe" "%1""#),
            Some("Open in Notepad"),
            Some(r#""C:\Windows\System32\notepad.exe" "%1""#),
            exe,
            explorer
        ));
        assert!(!open_verb_is_ours(None, None, None, exe, explorer));
    }

    #[cfg(windows)]
    #[test]
    fn cleanup_removes_the_leftover_overrides_and_leaves_other_verbs_alone() {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let scratch = r"Software\DirectoryFile\SelfTestShellCleanup";
        let _ = hkcu.delete_subkey_all(scratch);
        let explorer = explorer_command();
        // Mimic what the old feature left behind: the three open verbs, the
        // This PC command, and the default verb on the shell keys.
        for rel in OPEN_VERBS {
            let verb = format!(r"{scratch}\{rel}");
            let (key, _) = hkcu.create_subkey(&verb).unwrap();
            key.set_value("", &explorer).unwrap();
            key.set_value("DelegateExecute", &"").unwrap();
            let (cmd, _) = hkcu.create_subkey(format!(r"{verb}\command")).unwrap();
            cmd.set_value("", &explorer).unwrap();
        }
        {
            let (cmd, _) = hkcu
                .create_subkey(format!(r"{scratch}\{THIS_PC_OPEN}\command"))
                .unwrap();
            cmd.set_value("", &explorer).unwrap();
        }
        for rel in SHELL_DEFAULTS {
            let (key, _) = hkcu.create_subkey(format!(r"{scratch}\{rel}")).unwrap();
            key.set_value("", &"open").unwrap();
        }
        // Another program's verb on the same shell keys must survive.
        let other = format!(r"{scratch}\Directory\shell\SomeOtherTool");
        {
            let (key, _) = hkcu.create_subkey(&other).unwrap();
            key.set_value("", &"Open with Other").unwrap();
        }
        let other_cmd = format!(r"{other}\command");
        {
            let (key, _) = hkcu.create_subkey(&other_cmd).unwrap();
            key.set_value("", &r#""C:\Program Files\Other\other.exe" "%1""#)
                .unwrap();
        }

        let removed = cleanup_classes(&hkcu, scratch, "DirectoryFile.exe", &explorer_command());
        assert_eq!(removed, OPEN_VERBS.len() + 1 + SHELL_DEFAULTS.len());
        for rel in OPEN_VERBS {
            assert!(
                hkcu.open_subkey(format!(r"{scratch}\{rel}")).is_err(),
                "{rel} should have been removed"
            );
        }
        assert!(hkcu
            .open_subkey(format!(r"{scratch}\{THIS_PC_OPEN}"))
            .is_err());
        for rel in SHELL_DEFAULTS {
            let key = hkcu
                .open_subkey_with_flags(format!(r"{scratch}\{rel}"), KEY_READ)
                .unwrap();
            // The default verb is gone; the key and its other verbs stay.
            assert!(key.get_value::<String, _>("").is_err());
        }
        let other_key = hkcu
            .open_subkey_with_flags(&other, KEY_READ | KEY_WRITE)
            .unwrap();
        assert_eq!(
            other_key.get_value::<String, _>("").unwrap(),
            "Open with Other"
        );
        assert!(hkcu.open_subkey(&other_cmd).is_ok());

        // A second run has nothing left to do.
        assert_eq!(
            cleanup_classes(&hkcu, scratch, "DirectoryFile.exe", &explorer_command()),
            0
        );
        hkcu.delete_subkey_all(scratch).unwrap();
    }
}
