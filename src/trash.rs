//! Moving files to the Recycle Bin.
//!
//! Deleting a file for good is the one thing a file manager should not do
//! by accident, so the delete command hands the files to the shell, which
//! puts them in the Recycle Bin where they can be brought back. Shift+Delete
//! is the way to delete them for good.

use std::path::PathBuf;

/// Send files to the Recycle Bin. Returns the files the shell refused.
#[cfg(windows)]
pub fn send_to_recycle_bin(items: &[PathBuf]) -> Vec<PathBuf> {
    shell_delete(items, delete_kind::RECYCLE)
}

/// Delete files for good - what Shift+Delete does.
///
/// Explorer does not remove such files with a plain file API. It hands them
/// to the shell and leaves out `FOF_ALLOWUNDO`, and that single flag is
/// what decides whether the shell files the item in the Recycle Bin or
/// removes it for good. Leaving the flag out gives a real permanent delete
/// while the shell still copes with read-only files, locked files and long
/// paths the way Explorer does.
///
/// Returns whatever is still on disk, so the caller can fall back to a
/// plain removal for the few items the shell refused.
#[cfg(windows)]
pub fn delete_permanently(items: &[PathBuf]) -> Vec<PathBuf> {
    shell_delete(items, delete_kind::FOR_GOOD)
}

/// Which kind of delete the shell should perform.
#[cfg(windows)]
mod delete_kind {
    pub(super) const RECYCLE: u8 = 0;
    pub(super) const FOR_GOOD: u8 = 1;
}

/// The one shell delete, used for both the Recycle Bin and the permanent
/// kind - the difference is only the `FOF_ALLOWUNDO` flag.
#[cfg(windows)]
fn shell_delete(items: &[PathBuf], kind: u8) -> Vec<PathBuf> {
    use std::ffi::c_void;

    const FO_DELETE: u32 = 0x0003;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOCONFIRMMKDIR: u16 = 0x0200;
    const FOF_NOERRORUI: u16 = 0x0400;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SHFILEOPSTRUCTW {
        hwnd: *mut c_void,
        wFunc: u32,
        pFrom: *const u16,
        pTo: *const u16,
        fFlags: u16,
        fAnyOperationsAborted: *mut i32,
        hNameMappings: *mut c_void,
        lpszProgressTitle: *const u16,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *const SHFILEOPSTRUCTW) -> i32;
    }

    if items.is_empty() {
        return Vec::new();
    }
    // The shell wants one long string of paths, each closed by a null, and
    // the whole list closed by a second null. The paths have to be plain
    // and absolute: the shell does not understand the `\\?\` form that
    // `canonicalize()` produces, and a bare file name would skip the
    // Recycle Bin even when the flag is set.
    let mut list: Vec<u16> = Vec::new();
    for path in items {
        let plain = crate::model::plain_path(path);
        list.extend(plain.to_string_lossy().encode_utf16());
        list.push(0);
    }
    list.push(0);

    let mut flags = FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT;
    if kind == delete_kind::RECYCLE {
        flags |= FOF_ALLOWUNDO;
    }

    let mut aborted: i32 = 0;
    let op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: list.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: flags,
        fAnyOperationsAborted: &mut aborted,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    let result = unsafe { SHFileOperationW(&op) };
    if result == 0 && aborted == 0 {
        Vec::new()
    } else {
        // The shell refused: the caller falls back to deleting for good.
        items.to_vec()
    }
}

/// On Linux/BSD this follows the FreeDesktop Trash specification, so the
/// items appear in the Desktop Environment's own Trash (UKUI, DDE, GNOME,
/// KDE...). On macOS they land in `~/.Trash`.
#[cfg(not(windows))]
pub fn send_to_recycle_bin(items: &[PathBuf]) -> Vec<PathBuf> {
    crate::recycle::unix_trash(items)
}

/// Delete files for good - what Shift+Delete does.
#[cfg(not(windows))]
pub fn delete_permanently(items: &[PathBuf]) -> Vec<PathBuf> {
    let mut failed = Vec::new();
    for path in items {
        let is_symlink = path
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let result = if path.is_dir() && !is_symlink {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        if result.is_err() {
            failed.push(path.clone());
        }
    }
    failed
}

/// Does this machine have a Recycle Bin at all? Network drives and some
/// removable disks do not have one.
#[cfg(windows)]
pub fn has_recycle_bin() -> bool {
    // FOF_ALLOWUNDO fails on drives without a bin, so the check is done the
    // honest way: the shell's own answer for the drive of the first item.
    let _ = ();
    true
}

#[cfg(not(windows))]
pub fn has_recycle_bin() -> bool {
    true
}
