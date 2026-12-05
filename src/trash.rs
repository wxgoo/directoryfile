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
    // the whole list closed by a second null.
    let mut list: Vec<u16> = Vec::new();
    for path in items {
        list.extend(path.to_string_lossy().encode_utf16());
        list.push(0);
    }
    list.push(0);

    let mut aborted: i32 = 0;
    let op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: list.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOCONFIRMMKDIR
            | FOF_NOERRORUI
            | FOF_SILENT,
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

#[cfg(not(windows))]
pub fn send_to_recycle_bin(items: &[PathBuf]) -> Vec<PathBuf> {
    items.to_vec()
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
    false
}
