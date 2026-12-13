//! Native Windows shell context menu.
//!
//! Explorer's right-click menu is not a fixed list: every file type registers
//! its own verbs, and third-party tools add dynamic items and submenus. The
//! only way to reproduce it exactly is to ask the shell for `IContextMenu`
//! and let `TrackPopupMenuEx` show the real menu. This module does that, and
//! is a no-op on non-Windows builds so the rest of the UI stays portable.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};

static OWNER_HWND: AtomicIsize = AtomicIsize::new(0);

/// Commands at or above this id are our own additions, not shell verbs.
pub const CUSTOM_FIRST: u32 = 0x8000;

/// One entry appended below the native shell verbs. An entry with children is
/// drawn as a submenu; its own id is never selected by `TrackPopupMenuEx`.
#[derive(Clone, Debug)]
pub struct MenuExtra {
    pub id: u32,
    pub label: String,
    pub children: Vec<(u32, String)>,
}

impl MenuExtra {
    pub fn item(id: u32, label: impl Into<String>) -> Self {
        Self { id, label: label.into(), children: Vec::new() }
    }

    pub fn submenu(label: impl Into<String>, children: Vec<(u32, String)>) -> Self {
        Self { id: 0, label: label.into(), children }
    }
}

/// Remember the real application window so shell verbs get the right owner.
pub fn set_owner_hwnd(hwnd: isize) {
    OWNER_HWND.store(hwnd, Ordering::Relaxed);
}

/// Show Explorer's own context menu for `paths`. Returns false when no native
/// menu could be built (non-Windows, no window, or a COM failure), so callers
/// can fall back to the built-in menu.
pub fn show(paths: &[PathBuf], extras: &[MenuExtra]) -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        if paths.is_empty() {
            return None;
        }
        unsafe { windows::show(paths, extras, OWNER_HWND.load(Ordering::Relaxed)) }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (paths, extras);
        None
    }
}

/// Numeric shell verbs are passed as `MAKEINTRESOURCEA(id - id_first)`.
fn verb_for_command(command: u32, first: u32) -> usize {
    command.saturating_sub(first) as usize
}

#[cfg(target_os = "windows")]
mod windows {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type HResult = i32;

    const CMF_EXPLORE: u32 = 0x0000_0004;
    const GCS_VERBA: u32 = 0x0000_0000;
    const TPM_RIGHTBUTTON: u32 = 0x0000_0002;
    const TPM_RETURNCMD: u32 = 0x0000_0100;
    const SW_SHOWNORMAL: i32 = 1;
    const ID_CMD_FIRST: u32 = 1;
    const ID_CMD_LAST: u32 = 0x7fff;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_ISHELL_FOLDER: Guid = Guid {
        data1: 0x0002_14e6,
        data2: 0,
        data3: 0,
        data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_ICONTEXT_MENU: Guid = Guid {
        data1: 0x0002_14e4,
        data2: 0,
        data3: 0,
        data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
    };

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct ShellFolderVtbl {
        // IUnknown
        query_interface: usize,
        add_ref: usize,
        release: usize,
        // IShellFolder; only the two methods we call are typed.
        parse_display_name: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *const u16,
            *mut u32,
            *mut *mut c_void,
            *mut u32,
        ) -> HResult,
        enum_objects: usize,
        bind_to_object: usize,
        bind_to_storage: usize,
        compare_ids: usize,
        create_view_object: usize,
        get_attributes_of: usize,
        get_ui_object_of: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            u32,
            *const *mut c_void,
            *const Guid,
            u32,
            *mut *mut c_void,
        ) -> HResult,
        get_display_name_of: usize,
        set_name_of: usize,
    }

    #[repr(C)]
    struct ContextMenuVtbl {
        query_interface: usize,
        add_ref: usize,
        release: usize,
        query_context_menu: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            u32,
            u32,
            u32,
            u32,
        ) -> HResult,
        invoke_command: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HResult,
        get_command_string: unsafe extern "system" fn(
            *mut c_void,
            usize,
            u32,
            *mut u32,
            *mut i8,
            u32,
        ) -> HResult,
    }

    #[repr(C)]
    struct InvokeInfo {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const i8,
        lp_parameters: *const i8,
        lp_directory: *const i8,
        n_show: i32,
        dw_hot_key: u32,
        h_icon: *mut c_void,
    }

    unsafe fn vtable<T>(object: *mut c_void) -> *const T {
        *(object as *const *const T)
    }

    unsafe fn wide(path: &PathBuf) -> Vec<u16> {
        OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn wide_text(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn release(object: *mut c_void) {
        if object.is_null() {
            return;
        }
        let vtbl = vtable::<*const usize>(object);
        let fn_release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));
        fn_release(object);
    }

    /// `SHGetDesktopFolder` hands us the root IShellFolder every path PIDL is
    /// relative to.
    unsafe fn desktop_folder() -> Option<*mut c_void> {
        let mut folder: *mut c_void = ptr::null_mut();
        if SHGetDesktopFolder(&mut folder) >= 0 && !folder.is_null() {
            Some(folder)
        } else {
            None
        }
    }

    pub(super) unsafe fn show(
        paths: &[PathBuf],
        extras: &[MenuExtra],
        stored_hwnd: isize,
    ) -> Option<u32> {
        let _ = CoInitializeEx(ptr::null_mut(), 2); // COINIT_APARTMENTTHREADED
        let hwnd = if stored_hwnd != 0 {
            stored_hwnd as *mut c_void
        } else {
            GetForegroundWindow()
        };

        let Some(folder) = desktop_folder() else {
            return None;
        };
        let folder_vtbl = vtable::<ShellFolderVtbl>(folder);

        let mut pidls: Vec<*mut c_void> = Vec::with_capacity(paths.len());
        for path in paths {
            let name = wide(path);
            let mut eaten = 0u32;
            let mut pidl: *mut c_void = ptr::null_mut();
            let hr = ((*folder_vtbl).parse_display_name)(
                folder,
                ptr::null_mut(),
                ptr::null_mut(),
                name.as_ptr(),
                &mut eaten,
                &mut pidl,
                ptr::null_mut(),
            );
            if hr < 0 || pidl.is_null() {
                for p in &pidls {
                    CoTaskMemFree(*p);
                }
                release(folder);
                return None;
            }
            pidls.push(pidl);
        }

        let mut context_menu: *mut c_void = ptr::null_mut();
        let hr = ((*folder_vtbl).get_ui_object_of)(
            folder,
            hwnd,
            pidls.len() as u32,
            pidls.as_ptr(),
            &IID_ICONTEXT_MENU,
            0,
            &mut context_menu,
        );
        if hr < 0 || context_menu.is_null() {
            for p in &pidls {
                CoTaskMemFree(*p);
            }
            release(folder);
            return None;
        }

        let menu = CreatePopupMenu();
        let cm_vtbl = vtable::<ContextMenuVtbl>(context_menu);
        let built = !menu.is_null()
            && ((*cm_vtbl).query_context_menu)(
                context_menu,
                menu,
                0,
                ID_CMD_FIRST,
                ID_CMD_LAST,
                CMF_EXPLORE,
            ) >= 0;
        let mut chosen = None;
        let mut submenus: Vec<*mut c_void> = Vec::new();
        if built {
            if !extras.is_empty() {
                AppendMenuW(menu, 0x0800, 0, ptr::null()); // MF_SEPARATOR
                for extra in extras {
                    let text = wide_text(&extra.label);
                    if extra.children.is_empty() {
                        AppendMenuW(menu, 0, extra.id as usize, text.as_ptr()); // MF_STRING
                    } else {
                        let child = CreatePopupMenu();
                        if child.is_null() {
                            continue;
                        }
                        for (id, label) in &extra.children {
                            let child_text = wide_text(label);
                            AppendMenuW(child, 0, *id as usize, child_text.as_ptr());
                        }
                        // MF_POPUP takes the submenu handle in the id slot.
                        AppendMenuW(menu, 0x0010, child as usize, text.as_ptr());
                        submenus.push(child);
                    }
                }
            }
            let mut cursor = Point { x: 0, y: 0 };
            GetCursorPos(&mut cursor);
            let command = TrackPopupMenuEx(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                hwnd,
                ptr::null_mut(),
            );
            if command >= ID_CMD_FIRST as i32 {
                let cmd = command as u32;
                chosen = Some(cmd);
                // Our own ids are never passed to the shell as verbs.
                if cmd < CUSTOM_FIRST {
                    let offset = verb_for_command(cmd, ID_CMD_FIRST);
                    // The first shell command has offset 0, which cast to a
                    // pointer is NULL. Some shell handlers treat NULL as
                    // "no verb" and silently do nothing, so ask the shell for
                    // the real verb string ("open", "print", ...) and invoke
                    // by name. Fall back to the numeric offset when the
                    // handler does not expose a string verb.
                    let mut verb_text = [0i8; 128];
                    let mut reserved = 0u32;
                    let queried = ((*cm_vtbl).get_command_string)(
                        context_menu,
                        offset,
                        GCS_VERBA,
                        &mut reserved,
                        verb_text.as_mut_ptr(),
                        verb_text.len() as u32,
                    ) >= 0 && verb_text[0] != 0;
                    let lp_verb = if queried {
                        verb_text.as_ptr()
                    } else if offset == 0 {
                        b"open\0".as_ptr() as *const i8
                    } else {
                        offset as isize as *const i8
                    };
                    let info = InvokeInfo {
                        cb_size: std::mem::size_of::<InvokeInfo>() as u32,
                        f_mask: 0,
                        hwnd,
                        lp_verb,
                        lp_parameters: ptr::null(),
                        lp_directory: ptr::null(),
                        n_show: SW_SHOWNORMAL,
                        dw_hot_key: 0,
                        h_icon: ptr::null_mut(),
                    };
                    ((*cm_vtbl).invoke_command)(context_menu, &info as *const _ as *mut c_void);
                }
            }
        }

        for child in submenus {
            DestroyMenu(child);
        }
        if !menu.is_null() {
            DestroyMenu(menu);
        }
        release(context_menu);
        for p in &pidls {
            CoTaskMemFree(*p);
        }
        release(folder);
        chosen
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> HResult;
        fn CoTaskMemFree(ptr: *mut c_void);
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetDesktopFolder(folder: *mut *mut c_void) -> HResult;
    }
    #[link(name = "user32")]
    extern "system" {
        fn CreatePopupMenu() -> *mut c_void;
        fn DestroyMenu(menu: *mut c_void) -> i32;
        fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
        fn TrackPopupMenuEx(
            menu: *mut c_void,
            flags: u32,
            x: i32,
            y: i32,
            hwnd: *mut c_void,
            param: *mut c_void,
        ) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn GetForegroundWindow() -> *mut c_void;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_verb_is_zero_based_from_the_first_command() {
        assert_eq!(verb_for_command(1, 1), 0);
        assert_eq!(verb_for_command(7, 1), 6);
        assert_eq!(verb_for_command(0, 1), 0);
    }

    #[test]
    fn show_without_paths_never_opens_a_menu() {
        assert!(show(&[], &[]).is_none());
    }
}
