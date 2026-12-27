//! The "Open with" menu: list the programs Windows has registered for a file
//! type, and launch one of them. The in-app picker (in app.rs) uses `apps_for`
//! to show every choice; this module never calls the Shell "open with" dialog,
//! which on Windows 11 can hijack to Settings or vary with the foreground pane.
//!
//! Everything here degrades to an empty list / a plain shell open on non-
//! Windows builds, so the UI code can call it unconditionally.

use std::collections::HashMap;
use std::path::Path;

/// One program Windows offers for a given file type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWithApp {
    /// Human-readable name read from the registry ("PDF Document", ...).
    /// The menu label may differ; use [`labels`] to render it.
    pub name: String,
    /// ProgID / application key this entry came from. Used to launch it.
    pub id: String,
    /// Executable behind `shell\open\command`, when it could be resolved.
    /// Used to drop duplicate registrations of the same program and to give
    /// generic names like "PDF Document" a useful, distinct label.
    pub exe: Option<String>,
}

/// The last path component of an executable, without a trailing `.exe`.
/// Registry commands use Windows separators; accept both separators so the
/// helper also works in tests on other platforms.
pub fn exe_basename(exe: Option<&str>) -> Option<String> {
    let raw = exe?;
    let file = raw.rsplit(|c| c == '\\' || c == '/').next()?;
    let stem = match file.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => file,
    };
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

/// Generic type names ("PDF Document", "Text Document", ...) say nothing about
/// which program will open the file. When an executable is known, prefer its
/// name instead.
fn is_generic_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.is_empty()
        || n == "document"
        || n.ends_with(" document")
        || n == "application"
        || n.starts_with("open with")
}

/// Menu labels for a list of apps, in the same order.
///
/// Generic names are replaced by the executable name. If two remaining apps
/// still share a label, the executable name is added in parentheses so the
/// entries are distinguishable. No raw ProgID or `Applications\...` key is
/// shown to the user.
pub fn labels(apps: &[OpenWithApp]) -> Vec<String> {
    let mut out: Vec<String> = apps
        .iter()
        .map(|a| {
            let exe = exe_basename(a.exe.as_deref());
            if is_generic_name(&a.name) {
                exe.clone().unwrap_or_else(|| a.name.clone())
            } else {
                a.name.clone()
            }
        })
        .collect();

    let mut counts: HashMap<String, usize> = HashMap::new();
    for label in &out {
        *counts.entry(label.to_ascii_lowercase()).or_insert(0) += 1;
    }
    for (app, label) in apps.iter().zip(out.iter_mut()) {
        if counts.get(&label.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
            if let Some(exe) = exe_basename(app.exe.as_deref()) {
                if !exe.eq_ignore_ascii_case(label) {
                    *label = format!("{} ({})", label, exe);
                }
            }
        }
    }
    out
}

/// The lower-cased extension of a path, without the dot. Registrations are
/// case-insensitive on Windows, so normalising here keeps lookups and dedup
/// stable.
pub fn extension_key(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?;
    if ext.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// The value names under `.ext\OpenWithProgids` are ProgIDs. Windows stores
/// a zero-length REG_NONE for most of them; a few write REG_SZ. Both count.
/// Skip the old `OpenWithList` letter aliases and the extension key itself.
pub fn sane_progid(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Explorer's legacy OpenWithList entries are single letters; real ProgIDs
    // contain a dot or an application name and are never that short.
    if s.len() == 1 {
        return None;
    }
    Some(s.to_string())
}

/// Turn a registry display value into a short menu label. Registry values are
/// often resource indirection strings like `@shell32.dll,-123` or contain
/// `%SystemRoot%`; neither renders nicely in a menu, so fall back to the
/// ProgID in that case.
pub fn display_name(raw: Option<&str>, fallback: &str) -> String {
    let Some(s) = raw else {
        return fallback.to_string();
    };
    let s = s.trim();
    if s.is_empty() || s.starts_with('@') || s.starts_with('%') {
        return fallback.to_string();
    }
    // "Open with Notepad" style shells -> keep the compact name.
    s.to_string()
}

/// De-duplicate registrations that launch the same program, keep the first
/// occurrence, and sort by display name for a stable Explorer-like menu.
///
/// A file type can list several ProgIDs with the friendly name "PDF Document"
/// plus an `Applications\app.exe` entry for the very same executable. Matching
/// by executable (case-insensitively, by file name) collapses those duplicates
/// while still keeping distinct programs registered under similar names.
pub fn dedup_and_sort(mut apps: Vec<OpenWithApp>) -> Vec<OpenWithApp> {
    let mut seen: Vec<String> = Vec::new();
    apps.retain(|a| {
        let key = exe_basename(a.exe.as_deref())
            .unwrap_or_else(|| a.id.clone())
            .to_ascii_lowercase();
        if seen.iter().any(|s| s == &key) {
            return false;
        }
        seen.push(key);
        true
    });
    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.to_ascii_lowercase().cmp(&b.id.to_ascii_lowercase()))
    });
    apps
}

/// Programs registered for this file's extension, already de-duplicated and
/// sorted. Empty on non-Windows machines or when the extension is unknown.
pub fn apps_for(path: &Path) -> Vec<OpenWithApp> {
    #[cfg(target_os = "windows")]
    {
        windows::apps_for(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_apps_for(path)
    }
}

/// Open the file with a chosen registered program.
pub fn open_with(path: &Path, app: &OpenWithApp) {
    #[cfg(target_os = "windows")]
    {
        windows::open_with(path, app);
    }
    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        {
            if std::process::Command::new("open")
                .arg("-a")
                .arg(&app.name)
                .arg(path)
                .spawn()
                .is_ok()
            {
                return;
            }
            let _ = std::process::Command::new("open").arg(path).spawn();
        }
        #[cfg(not(target_os = "macos"))]
        {
            if app.id.ends_with(".desktop")
                && std::process::Command::new("gtk-launch")
                    .arg(&app.id)
                    .arg(path)
                    .spawn()
                    .is_ok()
            {
                return;
            }
            let _ = std::process::Command::new("xdg-open").arg(path).spawn();
        }
    }
}

/// Read MIME associations from the FreeDesktop `.desktop` files used by
/// UKUI / DDE / GNOME / KDE, so "Open with" offers real applications.
#[cfg(not(target_os = "windows"))]
fn unix_apps_for(path: &Path) -> Vec<OpenWithApp> {
    #[cfg(target_os = "macos")]
    {
        let _ = path;
        return Vec::new();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mime = std::process::Command::new("xdg-mime")
            .args(["query", "filetype"])
            .arg(path)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if mime.is_empty() {
            return Vec::new();
        }
        let default_id = std::process::Command::new("xdg-mime")
            .args(["query", "default", &mime])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let mut dirs: Vec<std::path::PathBuf> = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(std::path::PathBuf::from(home).join(".local/share/applications"));
        }
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            let p = std::path::PathBuf::from(data).join("applications");
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
        dirs.push(std::path::PathBuf::from("/usr/share/applications"));
        let mut out: Vec<OpenWithApp> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let id = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if seen.contains(&id) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&p) else { continue };
                let mut name = None;
                let mut exec = None;
                let mut mimes = String::new();
                for line in text.lines() {
                    if let Some(v) = line.strip_prefix("Name=") {
                        if name.is_none() {
                            name = Some(v.trim().to_string());
                        }
                    } else if let Some(v) = line.strip_prefix("Exec=") {
                        if exec.is_none() {
                            exec = Some(v.trim().to_string());
                        }
                    } else if let Some(v) = line.strip_prefix("MimeType=") {
                        mimes.push_str(v);
                    }
                }
                if name.is_none() || (!mimes.contains(&mime) && id != default_id) {
                    continue;
                }
                seen.push(id.clone());
                out.push(OpenWithApp {
                    name: name.unwrap_or_else(|| id.clone()),
                    id,
                    exe: exec,
                });
                if out.len() >= 24 {
                    break;
                }
            }
        }
        out.sort_by(|a, b| {
            let rank = |id: &str| if id == default_id { 0 } else { 1 };
            rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.name.cmp(&b.name))
        });
        out
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use super::*;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStrExt;
    use winreg::enums::HKEY_CLASSES_ROOT;
    use winreg::RegKey;

    const SEE_MASK_CLASSNAME: u32 = 0x0000_0008;
    const SEE_MASK_FLAG_NO_UI: u32 = 0x0000_0400;
    const SW_SHOWNORMAL: i32 = 1;

    /// Minimal `SHELLEXECUTEINFOW` for `ShellExecuteExW`. Letting the shell
    /// invoke a ProgID's "open" verb is the only reliable way to honour
    /// `DelegateExecute` (used by CompressedFolder) and `%1` quoting.
    #[repr(C)]
    pub(super) struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon: *mut c_void,
        h_process: *mut c_void,
    }

    fn wide(text: &str) -> Vec<u16> {
        OsString::from(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Expand `%SystemRoot%`-style references found in shell commands.
    fn expand_env(raw: &str) -> String {
        let input = wide(raw);
        let needed =
            unsafe { ExpandEnvironmentStringsW(input.as_ptr(), std::ptr::null_mut(), 0) };
        if needed == 0 {
            return raw.to_string();
        }
        let mut buf = vec![0u16; needed as usize];
        let written = unsafe {
            ExpandEnvironmentStringsW(input.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
        };
        if written == 0 || written as usize > buf.len() {
            return raw.to_string();
        }
        buf.truncate(written as usize - 1); // drop the terminating NUL
        String::from_utf16_lossy(&buf)
    }

    /// Quote a file path for use as `lpParameters`, so programs like HaoZip
    /// do not split a path with spaces into several arguments (which used to
    /// make it re-compress the archive into `D:.zip`).
    pub(super) fn quoted_file_wide(path: &Path) -> Vec<u16> {
        // The shell does not understand the `\\?\` prefix: it would fail
        // without a word.
        let plain = crate::model::plain_path(path);
        let chars: Vec<u16> = plain.as_os_str().encode_wide().collect();
        let quote = chars.iter().any(|&c| c == 0x20 || c == 0x09);
        let mut out = Vec::with_capacity(chars.len() + 3);
        if quote {
            out.push(b'"' as u16);
        }
        out.extend_from_slice(&chars);
        if quote {
            out.push(b'"' as u16);
        }
        out.push(0);
        out
    }

    /// Ask the shell to run `HKCR\<class>\shell\open` on this file. This keeps
    /// shell verbs, `DelegateExecute` and argument handling intact.
    fn open_with_class(path: &Path, class: &str) -> bool {
        let verb = wide("open");
        let file: Vec<u16> = crate::model::plain_path(path)
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let cls = wide(class);
        let mut info = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: SEE_MASK_CLASSNAME | SEE_MASK_FLAG_NO_UI,
            hwnd: std::ptr::null_mut(),
            lp_verb: verb.as_ptr(),
            lp_file: file.as_ptr(),
            lp_parameters: std::ptr::null(),
            lp_directory: std::ptr::null(),
            n_show: SW_SHOWNORMAL,
            h_inst_app: std::ptr::null_mut(),
            lp_id_list: std::ptr::null_mut(),
            lp_class: cls.as_ptr(),
            hkey_class: std::ptr::null_mut(),
            dw_hot_key: 0,
            h_icon: std::ptr::null_mut(),
            h_process: std::ptr::null_mut(),
        };
        unsafe { ShellExecuteExW(&mut info) != 0 }
    }

    /// Read a REG_SZ / REG_EXPAND_SZ as text. Registry display names sometimes
    /// arrive as OsString with embedded NULs; stop at the first one.
    fn reg_text(key: &RegKey, name: &str) -> Option<String> {
        let v: OsString = key.get_value(name).ok()?;
        let mut wide: Vec<u16> = v.encode_wide().collect();
        if let Some(pos) = wide.iter().position(|c| *c == 0) {
            wide.truncate(pos);
        }
        Some(String::from_utf16_lossy(&wide))
    }

    /// Parse an indirect registry string like `@shell32.dll,-123` into
    /// (module, resource id). A positive id and a `;` suffix (used by the
    /// shell for some entries) are also tolerated.
    pub(super) fn parse_resource_ref(raw: &str) -> Option<(String, u16)> {
        let s = raw.strip_prefix('@')?;
        let (module, id_part) = s.rsplit_once(',')?;
        let id_part = id_part.split(';').next()?;
        let id: i32 = id_part.trim().parse().ok()?;
        if module.is_empty() || id == 0 || id < i16::MIN as i32 || id > u16::MAX as i32 {
            return None;
        }
        Some((module.to_string(), id as u16))
    }

    /// Load an `@dll,-id` resource string with the Windows loader. Returns
    /// None for plain strings and for anything that fails to resolve.
    fn load_resource_string(raw: &str) -> Option<String> {
        let (module, id) = parse_resource_ref(raw)?;
        unsafe {
            let wide: Vec<u16> = std::ffi::OsString::from(&module)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let dll = LoadLibraryW(wide.as_ptr());
            if dll.is_null() || dll as usize <= 32 {
                return None;
            }
            let mut buf = [0u16; 512];
            // Negative ids are stored as their unsigned 16-bit two's
            // complement in the resource table; LoadStringW takes that value.
            let n = LoadStringW(dll, id, buf.as_mut_ptr(), buf.len() as i32);
            FreeLibrary(dll);
            if n <= 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..n as usize]))
        }
    }

    /// Turn an AppX package identity into a readable application name.
    ///
    /// Windows registers UWP handlers under opaque `AppX<hash>` ProgIDs with
    /// no `FriendlyTypeName`. The real identity is in
    /// `shell\open\AppUserModelID` (e.g.
    /// `Microsoft.Windows.Photos_8wekyb3d8bbwe!App`) and `PackageId`.
    pub(super) fn appx_display_name(
        app_user_model_id: &str,
        package_id: &str,
        relative_exe: &str,
    ) -> Option<String> {
        let raw = if !app_user_model_id.is_empty() {
            app_user_model_id.split('!').next().unwrap_or(app_user_model_id)
        } else {
            package_id
        };
        let family = raw.split('_').next().unwrap_or(raw).trim();
        if family.is_empty() {
            return None;
        }
        // Well-known Windows apps: use their localized Chinese display names
        // so the "Open with" menu never shows an opaque AppX hash.
        let known = match family {
            "Microsoft.Windows.Photos" => "照片",
            "Microsoft.Paint" => "画图",
            "Microsoft.ScreenSketch" => "截图工具",
            "Microsoft.Windows.Notepad" => "记事本",
            "Microsoft.Windows.Camera" => "相机",
            "Microsoft.WindowsCalculator" => "计算器",
            "Microsoft.WindowsTerminal" => "终端",
            "Microsoft.XboxGamingOverlay" => "Xbox 游戏栏",
            "Microsoft.Windows.FeedbackHub" => "反馈中心",
            "Microsoft.Windows.Search" => "搜索",
            "Microsoft.Windows.ShellExperienceHost" => "Windows 资源管理器",
            _ => "",
        };
        if !known.is_empty() {
            return Some(known.to_string());
        }
        // Unknown package: derive a readable name from the last dotted
        // segment of the family name, or from the packaged executable.
        if let Some(exe) = super::exe_basename(Some(relative_exe)) {
            return Some(exe);
        }
        let tail = family.rsplit('.').next().unwrap_or(family);
        if tail.len() >= 3 && !tail.eq_ignore_ascii_case("app") {
            return Some(tail.to_string());
        }
        None
    }

    /// Resolve a ProgID to a friendly menu name. Explorer prefers
    /// `FriendlyTypeName`, then the key's default value, then the ProgID.
    /// Resource-indirect names are expanded so users see "Text Document"
    /// rather than a raw `@shell32.dll,-123`. AppX ProgIDs are resolved
    /// through their package identity instead of showing `AppX<hash>`.
    fn friendly_name(classes: &RegKey, id: &str) -> String {
        if id.starts_with("AppX") {
            if let Ok(open) = classes.open_subkey(format!("{id}\\shell\\open")) {
                let aumid = reg_text(&open, "AppUserModelID").unwrap_or_default();
                let package = reg_text(&open, "PackageId").unwrap_or_default();
                let exe = reg_text(&open, "PackageRelativeExecutable").unwrap_or_default();
                if let Some(name) = appx_display_name(&aumid, &package, &exe) {
                    return name;
                }
            }
        }
        let Some(key) = classes.open_subkey(id).ok() else {
            return id.to_string();
        };
        let raw = reg_text(&key, "FriendlyTypeName")
            .or_else(|| reg_text(&key, ""));
        match raw {
            Some(name) => {
                if let Some(loaded) = load_resource_string(&name) {
                    return super::display_name(Some(&loaded), id);
                }
                super::display_name(Some(&name), id)
            }
            None => id.to_string(),
        }
    }

    /// The exe + argument template behind `...\shell\open\command`, e.g.
    /// `"C:\Program Files\App\app.exe" "%1"`. Returns (exe, has_arg).
    fn open_command(classes: &RegKey, id: &str) -> Option<(String, bool)> {
        let key = classes.open_subkey(format!("{id}\\shell\\open\\command")).ok()?;
        let raw = reg_text(&key, "")?;
        parse_command(&raw)
    }

    /// Resolve the executable used by a registration. `Applications` entries
    /// may omit `shell\open\command`; in that case the key name is the exe.
    fn exe_for(classes: &RegKey, id: &str) -> Option<String> {
        if let Some((exe, _)) = open_command(classes, id) {
            return Some(exe);
        }
        if id.starts_with("AppX") {
            if let Ok(open) = classes.open_subkey(format!("{id}\\shell\\open")) {
                if let Some(exe) = reg_text(&open, "PackageRelativeExecutable") {
                    return Some(exe);
                }
            }
        }
        id.strip_prefix("Applications\\")
            .map(|name| name.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// Split a Windows command line into the executable and whether it takes
    /// a `%1` file argument. Handles quoted paths with spaces.
    pub(super) fn parse_command(raw: &str) -> Option<(String, bool)> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let (exe, rest) = if raw.starts_with('"') {
            let end = raw[1..].find('"')? + 1;
            (raw[1..end].to_string(), raw[end + 1..].to_string())
        } else {
            match raw.find(' ') {
                Some(i) => (raw[..i].to_string(), raw[i + 1..].to_string()),
                None => (raw.to_string(), String::new()),
            }
        };
        if exe.is_empty() {
            return None;
        }
        let has_arg = rest.contains("%1") || rest.contains("%L") || !rest.trim().is_empty();
        Some((exe, has_arg))
    }

    pub(super) fn apps_for(path: &Path) -> Vec<OpenWithApp> {
        let Some(ext) = super::extension_key(path) else {
            return Vec::new();
        };
        let classes = RegKey::predef(HKEY_CLASSES_ROOT);
        let mut apps = Vec::new();

        // 1. ProgIDs explicitly registered under .ext\OpenWithProgids. These
        //    are exactly the entries Explorer puts at the top of "Open with".
        if let Ok(key) = classes.open_subkey(format!(".{ext}\\OpenWithProgids")) {
            for value in key.enum_values() {
                if let Ok((name, _)) = value {
                    if let Some(id) = super::sane_progid(&name) {
                        let exe = exe_for(&classes, &id);
                        apps.push(OpenWithApp {
                            name: friendly_name(&classes, &id),
                            id,
                            exe,
                        });
                    }
                }
            }
        }

        // 2. The default handler for the extension is also worth offering.
        if let Ok(key) = classes.open_subkey(format!(".{ext}")) {
            if let Some(id) = reg_text(&key, "").and_then(|s| super::sane_progid(&s)) {
                let exe = exe_for(&classes, &id);
                apps.push(OpenWithApp {
                    name: friendly_name(&classes, &id),
                    id,
                    exe,
                });
            }
        }

        // 3. Applications that advertise this extension under
        //    HKCR\Applications\app.exe\SupportedTypes (common for portable
        //    editors that never registered a ProgID).
        if let Ok(apps_key) = classes.open_subkey("Applications") {
            for entry in apps_key.enum_keys() {
                let Ok(exe_name) = entry else { continue };
                let Ok(sub) = apps_key.open_subkey(&exe_name) else { continue };
                let supports = sub
                    .open_subkey("SupportedTypes")
                    .ok()
                    .and_then(|st| reg_text(&st, &format!(".{ext}")))
                    .is_some();
                if !supports {
                    continue;
                }
                let id = format!("Applications\\{exe_name}");
                let label = exe_name.trim_end_matches(".exe").to_string();
                let exe = exe_for(&classes, &id).or_else(|| Some(exe_name.clone()));
                apps.push(OpenWithApp {
                    name: super::display_name(Some(&label), &id),
                    id,
                    exe,
                });
            }
        }

        super::dedup_and_sort(apps)
    }

    pub(super) fn open_with(path: &Path, app: &OpenWithApp) {
        // ProgID entries should be launched through the shell's own verb
        // handler. CompressedFolder uses DelegateExecute plus an `/idlist,%I`
        // command that cannot be replayed by ShellExecuteW; other ProgIDs
        // rely on the shell to quote `%1` correctly (HaoZip used to receive
        // an unquoted path and re-compress the archive into `D:.zip`).
        if !app.id.starts_with("Applications\\") && open_with_class(path, &app.id) {
            return;
        }

        let classes = RegKey::predef(HKEY_CLASSES_ROOT);
        let fallback = app.exe.clone().map(|exe| (exe, true));
        let Some((exe, has_arg)) = open_command(&classes, &app.id).or(fallback) else {
            // No explicit command: open via the file's own default association.
            // Never call the Shell "open with" dialog here: on Windows 11 it
            // can hijack to Settings or behave differently per foreground pane.
            open_default(path);
            return;
        };
        let exe = expand_env(&exe);
        let wide_exe = OsString::from(&exe)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let quoted_file = quoted_file_wide(path);
        // An empty string is a legal lpParameters pointer.
        let empty: Vec<u16> = vec![0];
        let params = if has_arg {
            quoted_file.as_ptr()
        } else {
            empty.as_ptr()
        };
        shell_execute_wide(wide_exe.as_ptr(), params);
    }

    /// Open with the file's own default association (ShellExecute with the
    /// default verb). Used only when a ProgID has no explicit open command.
    pub(super) fn open_default(path: &Path) {
        let wide: Vec<u16> = crate::model::plain_path(path)
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let empty: Vec<u16> = vec![0];
        unsafe {
            super::shell_execute_raw(std::ptr::null(), wide.as_ptr(), empty.as_ptr(), 1);
        }
    }

    fn shell_execute_wide(exe: *const u16, params: *const u16) {
        super::shell_execute_exe(exe, params);
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut std::ffi::c_void;
        fn FreeLibrary(h_module: *mut std::ffi::c_void) -> i32;
        fn LoadStringW(
            h_instance: *mut std::ffi::c_void,
            u_id: u16,
            lp_buffer: *mut u16,
            cch_buffer_max: i32,
        ) -> i32;
        fn ExpandEnvironmentStringsW(
            lp_src: *const u16,
            lp_dst: *mut u16,
            n_size: u32,
        ) -> u32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
}

/// Shared raw ShellExecuteW for an explicit executable + parameters.
#[cfg(target_os = "windows")]
pub(crate) fn shell_execute_exe(exe: *const u16, params: *const u16) {
    const SW_SHOWNORMAL: i32 = 1;
    unsafe {
        shell_execute_raw(std::ptr::null(), exe, params, SW_SHOWNORMAL);
    }
}

#[cfg(target_os = "windows")]
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> isize;
}

#[cfg(target_os = "windows")]
unsafe fn shell_execute_raw(
    verb: *const u16,
    file: *const u16,
    params: *const u16,
    show: i32,
) {
    let _ = ShellExecuteW(
        std::ptr::null_mut(),
        verb,
        file,
        params,
        std::ptr::null(),
        show,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_is_lowercased_without_dot() {
        assert_eq!(
            extension_key(&Path::new("C:").join("a").join("Photo.JPG")),
            Some("jpg".into())
        );
        assert_eq!(extension_key(Path::new("archive.tar.gz")), Some("gz".into()));
        assert_eq!(extension_key(&Path::new("C:").join("README")), None);
        assert_eq!(
            extension_key(&Path::new("C:").join("dir.name").join("file")),
            None
        );
    }

    #[test]
    fn progid_filters_junk() {
        assert_eq!(sane_progid("  ChromeHTML  "), Some("ChromeHTML".into()));
        assert_eq!(sane_progid(""), None);
        assert_eq!(sane_progid("   "), None);
        assert_eq!(sane_progid("a"), None); // legacy OpenWithList alias
    }

    #[test]
    fn display_name_falls_back_for_resource_and_env_strings() {
        assert_eq!(display_name(Some("Notepad"), "id"), "Notepad");
        assert_eq!(display_name(Some("  VS Code  "), "id"), "VS Code");
        assert_eq!(display_name(Some("@shell32.dll,-12"), "id"), "id");
        assert_eq!(display_name(Some("%SystemRoot%\\x"), "id"), "id");
        assert_eq!(display_name(None, "id"), "id");
        assert_eq!(display_name(Some("   "), "id"), "id");
    }

    #[test]
    fn dedup_and_sort_is_case_insensitive_and_stable() {
        let apps = vec![
            OpenWithApp { name: "zed".into(), id: "Z".into(), exe: None },
            OpenWithApp { name: "Alpha".into(), id: "a".into(), exe: None },
            OpenWithApp { name: "Duplicate".into(), id: "A".into(), exe: None },
            OpenWithApp { name: "beta".into(), id: "b".into(), exe: None },
        ];
        let out = dedup_and_sort(apps);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].name, "Alpha");
        assert_eq!(out[1].name, "beta");
        assert_eq!(out[2].name, "zed");
    }

    #[test]
    fn apps_for_unknown_extension_is_empty() {
        // Works on every platform; no registry access for a path with no ext.
        assert!(apps_for(Path::new("C:\\README")).is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parse_command_splits_quoted_and_plain_commands() {
        assert_eq!(
            windows::parse_command("\"C:\\Program Files\\App\\a.exe\" \"%1\""),
            Some(("C:\\Program Files\\App\\a.exe".into(), true))
        );
        assert_eq!(
            windows::parse_command("C:\\Windows\\notepad.exe %1"),
            Some(("C:\\Windows\\notepad.exe".into(), true))
        );
        assert_eq!(windows::parse_command(""), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parse_resource_ref_reads_shell_indirect_strings() {
        assert_eq!(
            windows::parse_resource_ref("@shell32.dll,-123"),
            Some(("shell32.dll".into(), (-123i16) as u16))
        );
        assert_eq!(
            windows::parse_resource_ref("@%SystemRoot%\\x.dll,-5"),
            Some(("%SystemRoot%\\x.dll".into(), (-5i16) as u16))
        );
        assert_eq!(windows::parse_resource_ref("@shell32.dll,0"), None);
        assert_eq!(windows::parse_resource_ref("Notepad"), None);
        assert_eq!(windows::parse_resource_ref("@dll,nope"), None);
    }

    fn app(name: &str, id: &str, exe: Option<&str>) -> OpenWithApp {
        OpenWithApp {
            name: name.into(),
            id: id.into(),
            exe: exe.map(|s| s.into()),
        }
    }

    #[test]
    fn exe_basename_strips_path_and_exe_suffix() {
        assert_eq!(
            exe_basename(Some(r"C:\Program Files\Acrobat\Acrobat.exe")),
            Some("Acrobat".into())
        );
        assert_eq!(exe_basename(Some("foo.EXE")), Some("foo".into()));
        assert_eq!(exe_basename(Some(r"C:\tools\reader")), Some("reader".into()));
        assert_eq!(exe_basename(None), None);
    }

    #[test]
    fn dedup_collapses_same_exe_from_progid_and_applications() {
        let apps = vec![
            app("PDF Document", "Prog.A", Some(r"C:\Program Files\Acrobat\Acrobat.exe")),
            app("PDF Document", "Prog.B", Some(r"C:\Program Files\Acrobat\Acrobat.exe")),
            app("Acrobat", "Applications\\Acrobat.exe", Some("Acrobat.exe")),
            app("NoCommand", "X", None),
            app("Other", "Y", None),
        ];
        let out = dedup_and_sort(apps);
        assert_eq!(out.len(), 3);
        assert!(out.iter().any(|a| a.id == "Prog.A"));
        assert!(!out.iter().any(|a| a.id == "Prog.B"));
        assert!(!out.iter().any(|a| a.id.starts_with("Applications\\")));
    }

    #[test]
    fn labels_use_program_names_and_only_disambiguate_real_collisions() {
        let apps = vec![
            app("PDF Document", "A", Some(r"C:\x\Acrobat.exe")),
            app("PDF Document", "B", Some(r"C:\y\msedge.exe")),
            app("Foxit PDF", "C", Some(r"C:\z\Foxit.exe")),
        ];
        assert_eq!(labels(&apps), ["Acrobat", "msedge", "Foxit PDF"]);

        let clash = vec![
            app("Reader", "A", Some(r"C:\x\One.exe")),
            app("Reader", "B", Some(r"C:\y\Two.exe")),
        ];
        assert_eq!(labels(&clash), ["Reader (One)", "Reader (Two)"]);

        let no_exe = vec![app("PDF Document", "A", None)];
        assert_eq!(labels(&no_exe), ["PDF Document"]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn quoted_parameters_keep_spaced_paths_in_one_argument() {
        let plain = windows::quoted_file_wide(Path::new(r"D:\archive.zip"));
        let plain = String::from_utf16_lossy(&plain);
        assert_eq!(plain.trim_end_matches('\0'), r"D:\archive.zip");
        let spaced = windows::quoted_file_wide(Path::new(r"D:\my archives\a b.zip"));
        let spaced = String::from_utf16_lossy(&spaced);
        assert_eq!(spaced.trim_end_matches('\0'), r#""D:\my archives\a b.zip""#);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn shellexecuteinfo_layout_matches_windows_x64() {
        assert_eq!(std::mem::size_of::<windows::ShellExecuteInfoW>(), 112);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn appx_progids_resolve_to_readable_names() {
        let apps = windows::apps_for(Path::new(r"C:\Users\test\a.png"));
        let labels = labels(&apps);
        // 不能依赖某台机器恰好安装了哪些应用（不同 Windows 版本/语言/精简版
        // 注册的 .png 处理程序都不同），只检查“不出现原始 AppX 哈希”与
        // “已注册的 AppX 包解析成可读名称”这两个稳定契约。
        assert!(
            !labels.iter().any(|l| l.starts_with("AppX")),
            "AppX hashes must not appear in the Open with menu: {labels:?}"
        );
        assert!(
            labels.iter().all(|l| !l.contains("_8wekyb3d8bbwe")),
            "raw AppX package names leaked into labels: {labels:?}"
        );
        assert!(
            labels.iter().all(|l| !l.trim().is_empty()),
            "empty labels in Open with menu: {labels:?}"
        );
        for (package, readable) in [
            ("Microsoft.Windows.Photos", "照片"),
            ("Microsoft.Paint", "画图"),
            ("Microsoft.ScreenSketch", "截图工具"),
        ] {
            if apps.iter().any(|a| a.id.contains(package)) {
                assert!(
                    labels.iter().any(|l| l == readable || l.to_ascii_lowercase().contains(readable)),
                    "{package} is registered but its readable name '{readable}' is missing: {labels:?}"
                );
            }
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn appx_display_name_maps_known_and_unknown_packages() {
        use windows::appx_display_name;
        assert_eq!(
            appx_display_name("Microsoft.Windows.Photos_8wekyb3d8bbwe!App", "", ""),
            Some("照片".into())
        );
        assert_eq!(
            appx_display_name("Microsoft.Paint_8wekyb3d8bbwe!App", "", ""),
            Some("画图".into())
        );
        assert_eq!(
            appx_display_name("", "Microsoft.ScreenSketch_11.2610.26.0_x64__8wekyb3d8bbwe", ""),
            Some("截图工具".into())
        );
        assert_eq!(
            appx_display_name("Contoso.SuperViewer_abcdef!App", "", ""),
            Some("SuperViewer".into())
        );
        assert_eq!(appx_display_name("", "", ""), None);
    }
}



