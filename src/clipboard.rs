//! The Windows clipboard, for files.
//!
//! Explorer keeps copied files in the clipboard as a "drop list"
//! (CF_HDROP) - the paths of the files, one after another. This module
//! reads that list, so files copied in Explorer can be pasted here, and
//! writes it, so files copied here can be pasted in Explorer.
//!
//! The "Preferred DropEffect" format tells the two apart: Explorer writes
//! DROPEFFECT_MOVE when the files were cut and DROPEFFECT_COPY when they
//! were copied.

use std::path::PathBuf;

/// The Windows clipboard is a single global thing: every test that writes to
/// it must hold this lock, or a parallel test overwrites the file list mid-test.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::path::PathBuf;

    const CF_HDROP: u32 = 0x000F;
    const CF_UNICODETEXT: u32 = 0x000D;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;
    const TYMED_HGLOBAL: u32 = 1;
    const DVASPECT_CONTENT: u32 = 1;

    /// The layout the shell expects for a format it is asked for.
    #[repr(C)]
    struct FormatEtc {
        cf_format: u16,
        ptd: *mut c_void,
        dw_aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    /// Where the data comes back. For CF_HDROP it is a handle to the block
    /// that holds the file list.
    #[repr(C)]
    struct StgMedium {
        tymed: u32,
        /// The union: hGlobal, pstm or pstg - the handle to the file list.
        data: *mut c_void,
        p_unk_for_release: *mut c_void,
        cb: u32,
        p_stg: *mut c_void,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn OleGetClipboard(data_object: *mut *mut c_void) -> i32;
        fn OleInitialize(reserved: *mut c_void) -> i32;
    }

    /// The OLE part of the clipboard needs the thread to know about OLE.
    /// It is done once, the first time the clipboard is read that way.
    fn ensure_ole() {
        use std::sync::OnceLock;
        static ONCE: OnceLock<()> = OnceLock::new();
        ONCE.get_or_init(|| unsafe {
            OleInitialize(std::ptr::null_mut());
        });
    }

    #[repr(C)]
    struct DROPFILES {
        /// Offset of the file list, in bytes, from the start of this
        /// structure.
        pFiles: u32,
        pt: i32,
        x: i32,
        fNC: u32,
        /// 1 when the paths are wide characters.
        fWide: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn SetClipboardData(format: u32, data: *mut c_void) -> *mut c_void;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
        fn DragQueryFileW(drop: *mut c_void, index: u32, file: *mut u16, len: u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(handle: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(handle: *mut c_void) -> i32;
    }

    /// The files inside a drop list handle.
    unsafe fn drag_query(drop: *mut c_void) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        let count = DragQueryFileW(drop, 0xFFFF_FFFF, std::ptr::null_mut(), 0);
        for index in 0..count {
            let len = DragQueryFileW(drop, index, std::ptr::null_mut(), 0);
            let mut buffer = vec![0u16; len as usize + 1];
            DragQueryFileW(drop, index, buffer.as_mut_ptr(), buffer.len() as u32);
            buffer.truncate(len as usize);
            let text = String::from_utf16_lossy(&buffer);
            if !text.is_empty() {
                out.push(PathBuf::from(text));
            }
        }
        out
    }

    /// The files the clipboard holds, in the order the shell put them there.
    pub fn files() -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return out;
            }
            let drop = GetClipboardData(CF_HDROP);
            if !drop.is_null() {
                out = drag_query(drop);
            }
            CloseClipboard();
        }
        if out.is_empty() {
            // Windows 11 does not always put the file list on the clipboard
            // as CF_HDROP: the shell hands out an OLE data object instead,
            // which can produce the list when it is asked for it. That is
            // the way a copy made in Explorer reaches other programs.
            out = files_from_data_object();
        }
        out
    }

    /// Ask the OLE data object on the clipboard for the file list.
    pub fn files_from_data_object() -> Vec<PathBuf> {
        unsafe {
            let mut data_object: *mut c_void = std::ptr::null_mut();
            if OleGetClipboard(&mut data_object) != 0 || data_object.is_null() {
                return Vec::new();
            }
            // The first field of the object is the pointer to its table of
            // functions: QueryInterface, AddRef, Release, GetData, ...
            let vtable = *(data_object as *const *const *const c_void);
            let get_data: extern "system" fn(
                *mut c_void,
                *const FormatEtc,
                *mut StgMedium,
            ) -> i32 = std::mem::transmute(*vtable.add(3));
            let release: extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*vtable.add(2));

            let etc = FormatEtc {
                cf_format: CF_HDROP as u16,
                ptd: std::ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            };
            let mut medium = StgMedium {
                tymed: 0,
                data: std::ptr::null_mut(),
                p_unk_for_release: std::ptr::null_mut(),
                cb: 0,
                p_stg: std::ptr::null_mut(),
            };
            let result = get_data(data_object, &etc, &mut medium);
            let mut out = Vec::new();
            if result == 0 && medium.tymed == TYMED_HGLOBAL && !medium.data.is_null() {
                out = drag_query(medium.data);
            }
            release(data_object);
            out
        }
    }

    /// Plain Unicode text on the clipboard (CF_UNICODETEXT). Used by the
    /// in-place rename editor's context menu, the way Explorer's rename box
    /// can paste text from any other application.
    pub fn text() -> Option<String> {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            let mut out = None;
            if !handle.is_null() {
                let ptr = GlobalLock(handle) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 {
                        len += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)));
                    GlobalUnlock(handle);
                }
            }
            CloseClipboard();
            out.filter(|s| !s.is_empty())
        }
    }

    /// Did the person cut (rather than copy) the files?
    pub fn is_cut() -> bool {
        unsafe {
            let mut wide = Vec::with_capacity("Preferred DropEffect".len() + 1);
            wide.extend("Preferred DropEffect".encode_utf16());
            wide.push(0);
            let format = RegisterClipboardFormatW(wide.as_ptr());
            if format == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            let handle = GetClipboardData(format);
            let mut cut = false;
            if !handle.is_null() {
                let effect = GlobalLock(handle) as *const u32;
                if !effect.is_null() {
                    cut = *effect == DROPEFFECT_MOVE;
                }
            }
            CloseClipboard();
            cut
        }
    }

    /// Put files on the clipboard, so they can be pasted into Explorer.
    pub fn set_files(items: &[PathBuf], cut: bool) -> bool {
        if items.is_empty() {
            return false;
        }
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            EmptyClipboard();

            // The file list: every path as wide characters, each closed by a
            // null, and the whole list closed by a second null.
            let mut text: Vec<u16> = Vec::new();
            for path in items {
                text.extend(path.to_string_lossy().encode_utf16());
                text.push(0);
            }
            text.push(0);

            let header = std::mem::size_of::<DROPFILES>();
            let bytes = header + text.len() * 2;
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if handle.is_null() {
                CloseClipboard();
                return false;
            }
            let base = GlobalLock(handle) as *mut u8;
            std::ptr::write_unaligned(
                base as *mut DROPFILES,
                DROPFILES {
                    pFiles: header as u32,
                    pt: 0,
                    x: 0,
                    fNC: 0,
                    fWide: 1,
                },
            );
            std::ptr::copy_nonoverlapping(text.as_ptr() as *const u8, base.add(header), text.len() * 2);
            GlobalUnlock(handle);
            SetClipboardData(CF_HDROP, handle);

            // Copy or move: the shell reads this to decide what a paste does.
            let mut name = Vec::with_capacity("Preferred DropEffect".len() + 1);
            name.extend("Preferred DropEffect".encode_utf16());
            name.push(0);
            let format = RegisterClipboardFormatW(name.as_ptr());
            if format != 0 {
                let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
                let effect_handle = GlobalAlloc(GMEM_MOVEABLE, 4);
                if !effect_handle.is_null() {
                    let ptr = GlobalLock(effect_handle) as *mut u32;
                    *ptr = effect;
                    GlobalUnlock(effect_handle);
                    SetClipboardData(format, effect_handle);
                }
            }
            CloseClipboard();
        }
        true
    }
}

/// Cached clipboard file list, keyed by the OS clipboard sequence number.
///
/// The right-click menu calls `has_files()` on every frame while it is open.
/// `OleGetClipboard` / `GetData` is cross-process IPC and can stall the UI
/// thread when another application owns a slow clipboard data object. Reading
/// the cheap sequence number first means we only touch OLE once per change.
#[cfg(windows)]
static FILE_CACHE: std::sync::Mutex<(u32, Option<Vec<PathBuf>>)> =
    std::sync::Mutex::new((0, None));

#[cfg(windows)]
fn clipboard_sequence() -> u32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    unsafe { GetClipboardSequenceNumber() }
}

/// The files the clipboard holds. Empty when it holds text or nothing.
pub fn files() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let seq = clipboard_sequence();
        if let Ok(cache) = FILE_CACHE.lock() {
            if cache.0 == seq {
                if let Some(list) = &cache.1 {
                    return list.clone();
                }
            }
        }
        let out = win::files();
        if let Ok(mut cache) = FILE_CACHE.lock() {
            *cache = (seq, Some(out.clone()));
        }
        out
    }
    #[cfg(not(windows))]
    {
        unix::files()
    }
}

/// Does the clipboard hold files at all?
pub fn has_files() -> bool {
    !files().is_empty()
}

/// Plain text on the clipboard, or `None` when it has no text.
pub fn text() -> Option<String> {
    #[cfg(windows)]
    {
        win::text()
    }
    #[cfg(not(windows))]
    {
        unix::text()
    }
}

/// Were the files on the clipboard cut rather than copied?
pub fn is_cut() -> bool {
    #[cfg(windows)]
    {
        win::is_cut()
    }
    #[cfg(not(windows))]
    {
        unix::is_cut()
    }
}

/// Put files on the clipboard (Windows CF_HDROP, or `text/uri-list` on Unix).
pub fn set_files(items: &[PathBuf], cut: bool) -> bool {
    #[cfg(windows)]
    {
        let ok = win::set_files(items, cut);
        if let Ok(mut cache) = FILE_CACHE.lock() {
            cache.1 = None;
        }
        ok
    }
    #[cfg(not(windows))]
    {
        unix::set_files(items, cut)
    }
}

/// X11 / Wayland `text/uri-list` interoperability with other file managers.
#[cfg(not(windows))]
mod unix {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static CUT: AtomicBool = AtomicBool::new(false);

    pub(super) fn is_cut() -> bool {
        CUT.load(Ordering::Relaxed)
    }

    /// Read the ordinary text target of the clipboard. On Wayland and X11 the
    /// same helper the file list uses is available; macOS has `pbpaste`.
    pub(super) fn text() -> Option<String> {
        #[cfg(target_os = "macos")]
        let output = std::process::Command::new("pbpaste").output().ok();
        #[cfg(not(target_os = "macos"))]
        let output = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::process::Command::new("wl-paste")
                .args(["--no-newline"])
                .output()
                .ok()
        } else {
            std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-o"])
                .output()
                .ok()
        };
        let out = output?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if text.is_empty() { None } else { Some(text) }
    }

    fn encode_path(path: &str) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::with_capacity(path.len());
        for &b in path.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
                out.push(b as char);
            } else {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0xf) as usize] as char);
            }
        }
        out
    }

    fn decode_uri(text: &str) -> Option<PathBuf> {
        let rest = text.trim().strip_prefix("file://")?;
        let bytes = rest.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn files() -> Vec<PathBuf> {
        // Finder puts a file URL on the clipboard as «class furl».
        let Ok(out) = std::process::Command::new("osascript")
            .args(["-e", "POSIX path of (the clipboard as «class furl»)"])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let path = text.trim();
        if path.is_empty() { Vec::new() } else { vec![PathBuf::from(path)] }
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn files() -> Vec<PathBuf> {
        let output = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::process::Command::new("wl-paste")
                .args(["--no-newline", "--type", "text/uri-list"])
                .output()
                .ok()
        } else {
            std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-o", "-t", "text/uri-list"])
                .output()
                .ok()
        };
        let Some(out) = output else { return Vec::new() };
        if !out.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(decode_uri)
            .collect()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn set_files(items: &[PathBuf], cut: bool) -> bool {
        let Some(first) = items.first() else { return false };
        let script = format!(
            "set the clipboard to (POSIX file \"{}\") as «class furl»",
            first.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
        );
        let ok = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        CUT.store(ok && cut, Ordering::Relaxed);
        ok
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn set_files(items: &[PathBuf], cut: bool) -> bool {
        if items.is_empty() {
            return false;
        }
        let mut payload = String::new();
        for item in items {
            let abs = if item.is_absolute() {
                item.clone()
            } else {
                std::env::current_dir().unwrap_or_default().join(item)
            };
            payload.push_str("file://");
            payload.push_str(&encode_path(&abs.to_string_lossy()));
            payload.push_str("\r\n");
        }
        let ok = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            use std::io::Write;
            std::process::Command::new("wl-copy")
                .args(["--type", "text/uri-list"])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut child| {
                    child.stdin.take().unwrap().write_all(payload.as_bytes())?;
                    child.wait()
                })
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            use std::io::Write;
            std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-t", "text/uri-list"])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut child| {
                    child.stdin.take().unwrap().write_all(payload.as_bytes())?;
                    child.wait()
                })
                .map(|s| s.success())
                .unwrap_or(false)
        };
        CUT.store(ok && cut, Ordering::Relaxed);
        ok
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// The clipboard has to carry the files both ways: the raw format and
    /// the OLE data object, which is the way Windows 11 hands a file list
    /// to other programs. Everything here happens in one test, because the
    /// clipboard is a single thing - two tests writing to it would fight.
    #[test]
    fn the_clipboard_carries_files_both_ways() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("filepilot-clip-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let one = dir.join("一.txt");
        let two = dir.join("二.txt");
        std::fs::write(&one, b"1").unwrap();
        std::fs::write(&two, b"2").unwrap();

        assert!(set_files(&[one.clone(), two.clone()], false));

        // The raw format.
        let back = files();
        assert_eq!(back.len(), 2, "both files must come back");
        assert!(back.iter().any(|p| p == &one));
        assert!(back.iter().any(|p| p == &two));
        assert!(!is_cut(), "a copy is not a cut");

        // The OLE data object: what Windows 11 offers.
        let ole = win::files_from_data_object();
        assert_eq!(ole.len(), 2, "the OLE path must find both files");
        assert!(ole.iter().any(|p| p == &one));
        assert!(ole.iter().any(|p| p == &two));

        // A cut has to be remembered as a cut.
        assert!(set_files(&[one.clone()], true));
        assert_eq!(files().len(), 1);
        assert!(is_cut(), "a cut has to be remembered as a cut");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
