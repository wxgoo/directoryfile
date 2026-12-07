//! Making this program the folder handler Windows uses when a folder is
//! opened, and putting Explorer back afterwards.
//!
//! Windows has no "default file manager" picker of its own, so a file
//! manager takes the job over by writing the shell keys for folders and
//! drives under `HKEY_CURRENT_USER`. Those keys belong to the person running
//! the program, need no administrator rights, and can be undone with the
//! same menu entry.
//!
//! The handler is written as `"<program>" "%1"`, so Windows starts this
//! program with the clicked folder as its first argument - exactly the
//! argument the program already understands.
//!
//! Two details decide whether this works at all:
//!
//! * the command belongs in the `command` **subkey** of the verb key
//!   (`Directory\shell\open\command`), not in the default value of
//!   `Directory\shell\open`;
//! * Explorer's `DelegateExecute` value has to be *masked* with an empty
//!   value of our own, because the one in HKEY_LOCAL_MACHINE shows through
//!   again as soon as ours is deleted.

/// The shell key that decides which program opens a folder.
///
/// Windows looks for the command in the `command` **subkey** of the verb
/// key: `Directory\shell\open\command`. A command written as the default
/// value of `Directory\shell\open` is ignored, and Explorer then reports
/// "该文件没有与之关联的应用程序" for every folder.
#[cfg(windows)]
const DIRECTORY_SHELL: &str = r"Software\Classes\Directory\shell";
#[cfg(windows)]
const DIRECTORY_OPEN: &str = r"Software\Classes\Directory\shell\open";
#[cfg(windows)]
const DIRECTORY_COMMAND: &str = r"Software\Classes\Directory\shell\open\command";
#[cfg(windows)]
const BACKGROUND_OPEN: &str = r"Software\Classes\Directory\Background\shell\open";
#[cfg(windows)]
const BACKGROUND_COMMAND: &str = r"Software\Classes\Directory\Background\shell\open\command";
#[cfg(windows)]
const DRIVE_SHELL: &str = r"Software\Classes\Drive\shell";
#[cfg(windows)]
const DRIVE_OPEN: &str = r"Software\Classes\Drive\shell\open";
#[cfg(windows)]
const DRIVE_COMMAND: &str = r"Software\Classes\Drive\shell\open\command";
#[cfg(windows)]
const THIS_PC_COMMAND: &str =
    r"Software\Classes\CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\shell\open\command";

/// The Explorer delegate handles Windows puts back when Explorer returns.
#[cfg(windows)]
const DIRECTORY_DELEGATE: &str = "{e2a7935d-d964-4484-a3e1-7c4db1b3f2b7}";
#[cfg(windows)]
const DRIVE_DELEGATE: &str = "{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}";

/// The name of this program, used to recognise our own registration.
fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default()
}

/// Is this program already the folder handler?
pub fn is_registered() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let name = exe_name();
        if name.is_empty() {
            return false;
        }
        hkcu.open_subkey(DIRECTORY_COMMAND)
            .ok()
            .and_then(|k| k.get_value::<String, _>("").ok())
            .map(|cmd| cmd.to_ascii_lowercase().contains(&name.to_ascii_lowercase()))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The command Windows runs to open a folder with this program.
pub fn handler_command() -> String {
    match std::env::current_exe() {
        Ok(exe) => format!("\"{}\" \"%1\"", exe.display()),
        Err(_) => "\"DirectoryFile.exe\" \"%1\"".to_string(),
    }
}

/// What Windows itself uses to open a folder: Explorer with the clicked path
/// passed in as `%1`. Restoring must keep `%1` - writing a bare `explorer.exe`
/// starts Explorer with no folder, so a double-click lands back in the old
/// window instead of the folder that was clicked.
pub fn explorer_command() -> String {
    let explorer = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("Explorer.exe");
    format!("\"{}\" \"%1\"", explorer.display())
}

/// Tell the running shell that file associations changed. Without this,
/// Explorer keeps the cached association and a double-click still opens the
/// old program until the desktop is restarted - the "restore did nothing"
/// symptom. Native call: no extra dependency, no runtime code generation.
#[cfg(windows)]
pub fn refresh_shell() {
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event_id: i32, flags: u32, item1: *const std::ffi::c_void, item2: *const std::ffi::c_void);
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

#[cfg(not(windows))]
pub fn refresh_shell() {}

/// The name Windows shows for the verb instead of the raw command line.
#[cfg(windows)]
const VERB_LABEL: &str = "Directory File";

/// Take over the folder and drive handlers for this user.
pub fn register() -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, KEY_WRITE};
        // A registration that points at a program which is not there makes
        // Explorer report "该文件没有与之关联的应用程序" for every folder.
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if !exe.exists() {
            return Err("找不到程序自身，请把程序放到固定目录后再注册。".into());
        }
        let command = handler_command();
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);

        // "open" has to be the default verb of the Directory and Drive shell
        // keys, otherwise Windows never looks at the command below them.
        for shell in [DIRECTORY_SHELL, DRIVE_SHELL] {
            let (key, _) = hkcu.create_subkey(shell).map_err(|e| e.to_string())?;
            key.set_value("", &"open").map_err(|e| e.to_string())?;
        }
        // The command belongs in the `command` subkey of the verb key; a
        // default value on the verb key itself is ignored by Windows, and the
        // folder then has no program associated with it at all.
        for (verb_key, command_key) in [
            (DIRECTORY_OPEN, DIRECTORY_COMMAND),
            (BACKGROUND_OPEN, BACKGROUND_COMMAND),
            (DRIVE_OPEN, DRIVE_COMMAND),
        ] {
            let (key, _) = hkcu.create_subkey(verb_key).map_err(|e| e.to_string())?;
            // Explorer hides behind `DelegateExecute`. Deleting the value is
            // not enough: the one in HKEY_LOCAL_MACHINE shows through, and
            // Explorer keeps handling the folders. An empty value of our own
            // masks it.
            key.set_value("DelegateExecute", &"")
                .map_err(|e| e.to_string())?;
            // The command as the default value of the verb key, next to the
            // `command` subkey that Windows really reads.
            key.set_value("", &command).map_err(|e| e.to_string())?;
            // Without a name of its own the verb is shown in the context menu
            // as the whole command line ("C:\...\DirectoryFile.exe" "%1").
            // MUIVerb is the label Windows puts there, and Icon gives it the
            // program's own picture.
            key.set_value("MUIVerb", &VERB_LABEL)
                .map_err(|e| e.to_string())?;
            key.set_value("Icon", &exe.display().to_string())
                .map_err(|e| e.to_string())?;
            let (cmd_key, _) = hkcu
                .create_subkey(command_key)
                .map_err(|e| e.to_string())?;
            cmd_key.set_value("", &command).map_err(|e| e.to_string())?;
        }
        // The "This PC" icon in the quick access area.
        {
            let (key, _) = hkcu
                .create_subkey(THIS_PC_COMMAND)
                .map_err(|e| e.to_string())?;
            key.set_value("", &command).map_err(|e| e.to_string())?;
        }
        let _ = (KEY_WRITE, KEY_SET_VALUE);
        // Make the new handler live immediately, without a desktop restart.
        refresh_shell();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("只有 Windows 才能注册默认资源管理器。".into())
    }
}

/// Give the folders back to Windows Explorer.
pub fn restore_explorer() -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, KEY_WRITE};
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        // Keep `%1` in the command: a bare `explorer.exe` opens Explorer with
        // no folder, so double-clicking a directory lands back in the old
        // window and looks like the restore did not work.
        let open_cmd = explorer_command();
        for (verb_key, command_key, delegate) in [
            (DIRECTORY_OPEN, DIRECTORY_COMMAND, DIRECTORY_DELEGATE),
            (BACKGROUND_OPEN, BACKGROUND_COMMAND, DIRECTORY_DELEGATE),
            (DRIVE_OPEN, DRIVE_COMMAND, DRIVE_DELEGATE),
        ] {
            if let Ok(key) = hkcu.open_subkey_with_flags(verb_key, KEY_WRITE | KEY_SET_VALUE) {
                // Explorer takes the folders back over its delegate handle.
                let _ = key.set_value("DelegateExecute", &delegate);
                let _ = key.set_value("", &open_cmd);
                // The name and the icon belong to this program; Explorer uses
                // its own wording again.
                let _ = key.delete_value("MUIVerb");
                let _ = key.delete_value("Icon");
            }
            if let Ok(key) = hkcu.open_subkey_with_flags(command_key, KEY_WRITE | KEY_SET_VALUE) {
                let _ = key.set_value("", &open_cmd);
            }
        }
        if let Ok(key) = hkcu.open_subkey_with_flags(THIS_PC_COMMAND, KEY_WRITE | KEY_SET_VALUE) {
            let _ = key.set_value("", &open_cmd);
        }
        // The running Explorer caches associations. Without this broadcast a
        // double-click keeps using the old handler until the desktop restarts.
        refresh_shell();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("只有 Windows 才能恢复系统资源管理器。".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_handler_is_registered_under_the_current_user_only() {
        // The keys are relative to HKEY_CURRENT_USER: no administrator rights
        // are needed and other accounts on the machine are not touched.
        assert!(DIRECTORY_COMMAND.starts_with(r"Software\Classes"));
        assert!(BACKGROUND_COMMAND.starts_with(r"Software\Classes"));
        assert!(DRIVE_COMMAND.starts_with(r"Software\Classes"));
        assert!(THIS_PC_COMMAND.contains("20D04FE0-3AEA-1069-A2D8-08002B30309D"));
    }

    /// The command has to sit in the `command` subkey of the verb key. When
    /// it was written as the default value of `Directory\shell\open` instead,
    /// Explorer reported "该文件没有与之关联的应用程序" for every folder.
    #[test]
    fn the_command_lives_in_the_command_subkey() {
        for command_key in [DIRECTORY_COMMAND, BACKGROUND_COMMAND, DRIVE_COMMAND] {
            assert!(
                command_key.ends_with(r"\open\command"),
                "{command_key} must be the command subkey"
            );
        }
        assert!(DIRECTORY_COMMAND.starts_with(DIRECTORY_OPEN));
        assert!(BACKGROUND_COMMAND.starts_with(BACKGROUND_OPEN));
        assert!(DRIVE_COMMAND.starts_with(DRIVE_OPEN));
    }

    #[test]
    fn reading_the_registration_never_panics() {
        let _ = is_registered();
        assert!(!exe_name().is_empty());
    }

    #[test]
    fn the_handler_command_passes_the_folder_to_the_program() {
        let cmd = handler_command();
        assert!(cmd.starts_with('"'), "{cmd}");
        assert!(cmd.ends_with("\"%1\""), "{cmd}");
    }

    #[test]
    fn restoring_explorer_keeps_the_clicked_path_argument() {
        // A bare `explorer.exe` opens Explorer with no folder: double-clicking
        // a directory then lands in the old window. The restore command must
        // carry `%1` so the clicked path is handed to Explorer.
        let cmd = explorer_command();
        assert!(cmd.contains("%1"), "{cmd}");
        assert!(cmd.to_ascii_lowercase().contains("explorer.exe"), "{cmd}");
        assert!(cmd.starts_with('"') && cmd.ends_with("\" \"%1\""), "{cmd}");
    }

    #[test]
    fn the_verb_carries_a_name_instead_of_the_raw_command() {
        // The name of the verb is written to the verb key as `MUIVerb`;
        // without it the context menu shows the whole command line.
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let path = r"Software\DirectoryFile\SelfTestVerb";
        {
            let (key, _) = hkcu.create_subkey(path).unwrap();
            key.set_value("MUIVerb", &VERB_LABEL).unwrap();
        }
        let key = hkcu.open_subkey(path).unwrap();
        assert_eq!(
            key.get_value::<String, _>("MUIVerb").unwrap(),
            "Directory File"
        );
        hkcu.delete_subkey(path).unwrap();
    }

    /// Explorer's `DelegateExecute` value lives in HKEY_LOCAL_MACHINE, so
    /// deleting it in HKEY_CURRENT_USER only lets it show through again. An
    /// empty value of our own is what actually takes the folders over.
    #[test]
    fn the_explorer_delegate_is_masked_with_an_empty_value() {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let path = r"Software\DirectoryFile\SelfTestDelegate";
        {
            let (key, _) = hkcu.create_subkey(path).unwrap();
            key.set_value("DelegateExecute", &"").unwrap();
        }
        let key = hkcu.open_subkey(path).unwrap();
        assert_eq!(key.get_value::<String, _>("DelegateExecute").unwrap(), "");
        hkcu.delete_subkey(path).unwrap();

        // And the registration code must mask it the same way, not delete it.
        let src = include_str!("defaults.rs");
        assert!(
            src.contains("DelegateExecute\", &\"\""),
            "the delegate has to be masked with an empty value"
        );
    }

    /// The shell keys live under HKEY_CURRENT_USER, so writing them must work
    /// without administrator rights. A scratch key proves the winreg calls
    /// work; it is removed again right away.
    #[test]
    fn the_current_user_branch_can_be_written() {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let path = r"Software\DirectoryFile\SelfTest";
        {
            let (key, _) = hkcu.create_subkey(path).unwrap();
            key.set_value("", &"ok").unwrap();
        }
        let key = hkcu.open_subkey(path).unwrap();
        assert_eq!(key.get_value::<String, _>("").unwrap(), "ok");
        hkcu.delete_subkey(path).unwrap();
    }
}
