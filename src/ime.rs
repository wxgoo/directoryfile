//! Input-method support for the native window.
//!
//! Two independent problems prevent a Chinese IME from working naturally in a
//! plain egui/winit window:
//!
//! 1. `winit` 0.30 answers `WM_KEYDOWN` / `WM_SYSKEYDOWN` with `0` and does not
//!    call `DefWindowProcW`. Windows normally routes Shift and Ctrl+Space
//!    through `DefWindowProcW`, so the IME never sees the keys that toggle
//!    Chinese/English mode or switch input methods.
//! 2. `egui-winit` calls `window.set_ime_allowed(false)` whenever no `TextEdit`
//!    has focus. `winit` implements that with
//!    `ImmAssociateContextEx(hwnd, 0, IACE_CHILDREN)`, which strips the window's
//!    input-method context. As a result the main window cannot switch IMEs at
//!    all until a text field happens to be focused.
//!
//! A Win32 window subclass restores the default IMC when it is missing and
//! forwards raw key messages to `ImmProcessKey` before `winit` swallows them.
//! The app's own keyboard events still reach egui unchanged, so Shift+Del and
//! the modifier state used by the file manager remain intact.

/// Track IME composition from egui events.
///
/// Returns `(composing, committed)`. While composing (or on the commit frame),
/// keyboard shortcuts must not be handled by the app: Enter confirms a Chinese
/// candidate, and stealing focus here disables the IME mid-sentence.
pub fn ime_state_from_events(events: &[egui::Event], mut composing: bool) -> (bool, bool) {
    let mut committed = false;
    for event in events {
        if let egui::Event::Ime(ime) = event {
            match ime {
                egui::ImeEvent::Enabled | egui::ImeEvent::Preedit(_) => composing = true,
                egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                    composing = false;
                    committed = true;
                }
            }
        }
    }
    (composing, committed)
}

/// A clipboard shortcut captured by the native Win32 subclass before
/// egui-winit can swallow it as `Event::Copy` / `Event::Cut` / `Event::Paste`.
///
/// egui-winit 0.31 returns early for those keys and never pushes an
/// `Event::Key`, so the app's file shortcuts (Ctrl+C/X/V) cannot see them.
/// Even worse, `Event::Paste` is only emitted when the clipboard holds text,
/// while this file manager uses the Windows file drop list (CF_HDROP).
/// Re-injecting the original key event makes every existing shortcut work
/// identically for files and for results in the fast-search window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardShortcut {
    pub key: egui::Key,
    pub ctrl: bool,
    pub shift: bool,
}

impl ClipboardShortcut {
    pub fn to_event(self) -> egui::Event {
        egui::Event::Key {
            key: self.key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                alt: false,
                ctrl: self.ctrl,
                shift: self.shift,
                mac_cmd: false,
                command: self.ctrl,
            },
        }
    }
}

#[cfg(windows)]
static SHORTCUTS: std::sync::Mutex<Vec<ClipboardShortcut>> = std::sync::Mutex::new(Vec::new());
#[cfg(windows)]
static TEXT_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static EGUI_CTX: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// Whether a text field owns the keyboard. While true, Ctrl+C/X/V are left to
/// egui-winit so `TextEdit` can copy, cut and paste selected text as usual.
pub fn set_text_focus(focused: bool) {
    #[cfg(windows)]
    TEXT_FOCUS.store(focused, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(windows))]
    let _ = focused;
}

#[cfg(windows)]
fn text_focus() -> bool {
    TEXT_FOCUS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
pub fn register_context(ctx: &egui::Context) {
    let _ = EGUI_CTX.set(ctx.clone());
}

#[cfg(not(windows))]
pub fn register_context(_ctx: &egui::Context) {}

/// Move shortcuts captured by the native subclass into this frame's egui
/// input. Call before the app's keyboard handler.
pub fn inject_shortcuts(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        let mut queue = SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner());
        if queue.is_empty() {
            return;
        }
        for sc in queue.drain(..) {
            ctx.input_mut(|i| i.events.push(sc.to_event()));
        }
        ctx.request_repaint();
    }
    #[cfg(not(windows))]
    let _ = ctx;
}

#[cfg(windows)]
pub fn install_for_window(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    unsafe { install(win32.hwnd.get() as *mut std::ffi::c_void) };
}

#[cfg(not(windows))]
pub fn install_for_window(_cc: &eframe::CreationContext<'_>) {}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Himc = *mut c_void;
    pub type Wparam = usize;
    pub type Lparam = isize;
    pub type Lresult = isize;
    pub type SubclassProc =
        unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam, usize, usize) -> Lresult;
    pub type EnumWindowsProc = Option<unsafe extern "system" fn(Hwnd, Lparam) -> i32>;

    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_KEYDOWN: u32 = 0x0100;
    pub const WM_KEYUP: u32 = 0x0101;
    pub const WM_SYSKEYDOWN: u32 = 0x0104;
    pub const WM_SYSKEYUP: u32 = 0x0105;
    pub const VK_SHIFT: usize = 0x10;
    pub const VK_CONTROL: usize = 0x11;
    pub const VK_CAPITAL: usize = 0x14;
    pub const VK_ESCAPE: usize = 0x1B;
    pub const VK_SPACE: usize = 0x20;
    pub const VK_SNAPSHOT: usize = 0x2C;
    pub const VK_INSERT: usize = 0x2D;
    pub const VK_LWIN: usize = 0x5B;
    pub const VK_RWIN: usize = 0x5C;
    pub const VK_C: usize = 0x43;
    pub const VK_V: usize = 0x56;
    pub const VK_X: usize = 0x58;
    pub const VK_LSHIFT: usize = 0xA0;
    pub const VK_RSHIFT: usize = 0xA1;
    pub const SM_IMMENABLED: i32 = 82;
    pub const IACE_DEFAULT: u32 = 0x0010;
    pub const SUBCLASS_ID: usize = 0x4446494d; // "DFIM"

    #[link(name = "user32")]
    extern "system" {
        pub fn GetSystemMetrics(index: i32) -> i32;
        pub fn GetKeyState(v_key: i32) -> i16;
        pub fn GetAsyncKeyState(v_key: i32) -> i16;
        pub fn GetForegroundWindow() -> Hwnd;
        pub fn GetClassNameW(hwnd: Hwnd, class_name: *mut u16, max_count: i32) -> i32;
        pub fn GetWindowTextW(hwnd: Hwnd, text: *mut u16, max_count: i32) -> i32;
        pub fn EnumWindows(callback: EnumWindowsProc, lparam: Lparam) -> i32;
        pub fn DefWindowProcW(
            hwnd: Hwnd,
            msg: u32,
            wparam: Wparam,
            lparam: Lparam,
        ) -> Lresult;
    }

    #[link(name = "comctl32")]
    extern "system" {
        pub fn SetWindowSubclass(
            hwnd: Hwnd,
            callback: SubclassProc,
            subclass_id: usize,
            reference_data: usize,
        ) -> i32;
        pub fn DefSubclassProc(
            hwnd: Hwnd,
            msg: u32,
            wparam: Wparam,
            lparam: Lparam,
        ) -> Lresult;
        pub fn RemoveWindowSubclass(
            hwnd: Hwnd,
            callback: SubclassProc,
            subclass_id: usize,
        ) -> i32;
    }

    #[link(name = "imm32")]
    extern "system" {
        pub fn ImmGetContext(hwnd: Hwnd) -> Himc;
        pub fn ImmReleaseContext(hwnd: Hwnd, himc: Himc) -> i32;
        pub fn ImmAssociateContextEx(hwnd: Hwnd, himc: Himc, flags: u32) -> i32;
    }

    /// Recognise the clipboard keys egui-winit turns into Cut/Copy/Paste.
    /// Shift+Delete is deliberately left alone: it already flows through
    /// `Event::Cut` and the app's permanent-delete handler.
    pub unsafe fn clipboard_shortcut(wparam: Wparam) -> Option<super::ClipboardShortcut> {
        let ctrl = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
        let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
        let key = match wparam {
            VK_C => egui::Key::C,
            VK_X => egui::Key::X,
            VK_V => egui::Key::V,
            VK_INSERT if ctrl => egui::Key::C,
            VK_INSERT if shift => egui::Key::V,
            _ => return None,
        };
        let valid = match key {
            egui::Key::C | egui::Key::X => ctrl,
            egui::Key::V => ctrl || shift,
            _ => false,
        };
        valid.then_some(super::ClipboardShortcut { key, ctrl, shift })
    }
}

#[cfg(windows)]
pub unsafe fn install(hwnd: *mut std::ffi::c_void) {
    use win::*;
    // Runs on the window's own thread (from the eframe app creator), so
    // ImmAssociateContextEx can attach the default IMC to this window.
    if GetSystemMetrics(SM_IMMENABLED) == 0 {
        return;
    }
    ImmAssociateContextEx(hwnd, std::ptr::null_mut(), IACE_DEFAULT);
    SetWindowSubclass(hwnd, ime_subclass, SUBCLASS_ID, 0);
}

/// True while Windows' Snipping Tool / screen-capture overlay is active.
///
/// The overlay has two relevant windows: an invisible Win32 root named
/// `SnipOverlayRootWindow` and a visible XAML foreground window titled
/// `截图工具覆盖` / `Snipping Tool overlay` (class `XamlWindow`). Checking
/// only the foreground window's class misses the real overlay, so enumerate
/// top-level windows for the root as well. While the overlay exists, this
/// app's window subclass must stay completely passive: no ICM changes, no
/// `DefWindowProcW` forwarding, no clipboard shortcut capture.
#[cfg(windows)]
unsafe fn screenshot_overlay_active() -> bool {
    use win::*;
    let fg = GetForegroundWindow();
    if !fg.is_null() {
        let mut class = [0u16; 128];
        let n = GetClassNameW(fg, class.as_mut_ptr(), class.len() as i32);
        if n > 0 {
            let cls = String::from_utf16_lossy(&class[..n as usize]);
            if cls.eq_ignore_ascii_case("SnipOverlayRootWindow") {
                return true;
            }
            if cls.eq_ignore_ascii_case("XamlWindow") {
                let mut title = [0u16; 256];
                let t = GetWindowTextW(fg, title.as_mut_ptr(), title.len() as i32);
                let text = String::from_utf16_lossy(&title[..t.max(0) as usize]);
                if text.contains("截图工具覆盖")
                    || text.to_ascii_lowercase().contains("snip")
                {
                    return true;
                }
            }
        }
    }
    unsafe extern "system" fn find_overlay(
        hwnd: Hwnd,
        _lparam: Lparam,
    ) -> i32 {
        let mut class = [0u16; 128];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        if n > 0 && String::from_utf16_lossy(&class[..n as usize])
            .eq_ignore_ascii_case("SnipOverlayRootWindow")
        {
            return 0; // stop enumeration
        }
        1
    }
    EnumWindows(Some(find_overlay), 0) == 0
}

#[cfg(windows)]
unsafe extern "system" fn ime_subclass(
    hwnd: win::Hwnd,
    msg: u32,
    wparam: win::Wparam,
    lparam: win::Lparam,
    _id: usize,
    _data: usize,
) -> win::Lresult {
    use win::*;

    // While Windows' screenshot overlay exists, stay completely passive: the
    // overlay owns all keyboard and mouse input for rectangle selection, and
    // any IMC / DefWindowProcW intervention here can disturb it.
    if screenshot_overlay_active() {
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }

    // Windows' own screenshot shortcuts (Win+Shift+S, PrtSc, Esc) must pass
    // through completely untouched. Calling DefWindowProcW for VK_SHIFT while
    // the Win key is held sends the key to the IME, which can leave Snipping
    // Tool unable to enter rectangle selection and make it capture the full
    // screen instead.
    let win_down = (GetAsyncKeyState(VK_LWIN as i32) as u16) & 0x8000 != 0
        || (GetAsyncKeyState(VK_RWIN as i32) as u16) & 0x8000 != 0;
    if win_down || matches!(wparam, VK_SNAPSHOT | VK_LWIN | VK_RWIN | VK_ESCAPE) {
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }

    match msg {
        WM_DESTROY => {
            RemoveWindowSubclass(hwnd, ime_subclass, SUBCLASS_ID);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            // egui-winit returns early on Ctrl+C/X/V and emits only
            // Cut/Copy/Paste, which the file manager cannot use (and Paste
            // never arrives for a CF_HDROP file clipboard). Capture the key
            // before winit sees it and replay it as a normal Key event.
            // While a text field is focused, leave it alone so TextEdit keeps
            // its native copy/cut/paste behaviour.
            if msg == WM_KEYDOWN
                && !text_focus()
                && !screenshot_overlay_active()
                && (lparam & (1isize << 30)) == 0
            {
                if let Some(sc) = clipboard_shortcut(wparam) {
                    if let Ok(mut q) = SHORTCUTS.lock() {
                        q.push(sc);
                    }
                    if let Some(ctx) = EGUI_CTX.get() {
                        ctx.request_repaint();
                    }
                    return 0;
                }
            }
            if GetSystemMetrics(SM_IMMENABLED) != 0 {
                let mut himc = ImmGetContext(hwnd);
                if himc.is_null() {
                    // egui-winit disabled the IME because no text field is
                    // focused; restore it so the IME toggle keys work here.
                    ImmAssociateContextEx(hwnd, std::ptr::null_mut(), IACE_DEFAULT);
                    himc = ImmGetContext(hwnd);
                }
                if !himc.is_null() {
                    // Only forward the keys that switch IMEs / Chinese-English
                    // mode. Regular characters are already translated by
                    // TranslateMessage before DispatchMessageW; feeding them
                    // to ImmProcessKey again would duplicate input.
                    let ctrl_down = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
                    let toggle = matches!(
                        wparam,
                        VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_CAPITAL
                    ) || (wparam == VK_SPACE && ctrl_down);
                    let is_toggle_key_down =
                        toggle && matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                    ImmReleaseContext(hwnd, himc);
                    // DefWindowProcW is what winit skips for WM_KEYDOWN. Calling
                    // it for the IME switch keys lets Windows deliver Shift and
                    // Ctrl+Space to the IME without affecting normal typing.
                    if is_toggle_key_down {
                        DefWindowProcW(hwnd, msg, wparam, lparam);
                    }
                    // Ctrl+Space switches IMEs: consume it so egui does not
                    // treat the Space as an activation key. Shift must still
                    // flow to winit so Shift+Del and other shortcuts work.
                    if is_toggle_key_down && wparam == VK_SPACE && ctrl_down {
                        return 0;
                    }
                }
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::ime_state_from_events;

    /// 这些 Win32 子类测试共用全局 SHORTCUTS / 文本焦点状态，还会用
    /// keybd_event 注入真实按键；并行运行会互相抢状态，因此串行执行。
    #[cfg(windows)]
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn ime_composition_blocks_shortcuts_until_commit() {
        let (composing, committed) = ime_state_from_events(
            &[egui::Event::Ime(egui::ImeEvent::Enabled)],
            false,
        );
        assert!(composing);
        assert!(!committed);

        let (composing, committed) = ime_state_from_events(
            &[egui::Event::Ime(egui::ImeEvent::Preedit("xiao".into()))],
            composing,
        );
        assert!(composing);
        assert!(!committed);

        let (composing, committed) = ime_state_from_events(
            &[egui::Event::Ime(egui::ImeEvent::Commit("小星星".into()))],
            composing,
        );
        assert!(!composing);
        assert!(committed);
    }

    #[cfg(windows)]
    #[test]
    fn win32_subclass_attaches_default_ime_context() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};
        use super::win::*;

        #[repr(C)]
        struct WndClassExW {
            cb_size: u32,
            style: u32,
            lpfn_wnd_proc: usize,
            cb_cls_extra: i32,
            cb_wnd_extra: i32,
            h_instance: *mut c_void,
            h_icon: *mut c_void,
            h_cursor: *mut c_void,
            hbr_background: *mut c_void,
            lpsz_menu_name: *const u16,
            lpsz_class_name: *const u16,
            h_icon_sm: *mut c_void,
        }

        #[link(name = "user32")]
        extern "system" {
            fn RegisterClassExW(wcx: *const WndClassExW) -> u16;
            fn CreateWindowExW(
                ex_style: u32,
                class_name: *const u16,
                window_name: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: Hwnd,
                menu: *mut c_void,
                instance: *mut c_void,
                param: *mut c_void,
            ) -> Hwnd;
            fn DestroyWindow(hwnd: Hwnd) -> i32;
            fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
        }

        unsafe extern "system" fn test_wndproc(
            hwnd: Hwnd,
            msg: u32,
            wparam: Wparam,
            lparam: Lparam,
        ) -> Lresult {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        let class: Vec<u16> = "DFImeGuardTest\0".encode_utf16().collect();
        let wcx = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: test_wndproc as usize,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: null_mut(),
            h_icon: null_mut(),
            h_cursor: null_mut(),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: class.as_ptr(),
            h_icon_sm: null_mut(),
        };
        unsafe {
            let atom = RegisterClassExW(&wcx);
            assert_ne!(atom, 0, "RegisterClassExW failed");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                16,
                16,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null_mut(),
            );
            assert!(!hwnd.is_null(), "CreateWindowExW failed");
            super::install(hwnd);
            let himc = ImmGetContext(hwnd);
            assert!(!himc.is_null(), "default IMC was not attached");
            ImmReleaseContext(hwnd, himc);
            DestroyWindow(hwnd);
        }
    }

    #[cfg(windows)]
    #[test]
    fn win32_subclass_captures_ctrl_c_when_not_typing() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};
        use super::win::*;

        #[repr(C)]
        struct WndClassExW {
            cb_size: u32,
            style: u32,
            lpfn_wnd_proc: usize,
            cb_cls_extra: i32,
            cb_wnd_extra: i32,
            h_instance: *mut c_void,
            h_icon: *mut c_void,
            h_cursor: *mut c_void,
            hbr_background: *mut c_void,
            lpsz_menu_name: *const u16,
            lpsz_class_name: *const u16,
            h_icon_sm: *mut c_void,
        }

        #[repr(C)]
        struct Msg {
            hwnd: Hwnd,
            message: u32,
            w_param: Wparam,
            l_param: Lparam,
            time: u32,
            pt_x: i32,
            pt_y: i32,
            l_private: usize,
        }

        #[link(name = "user32")]
        extern "system" {
            fn RegisterClassExW(wcx: *const WndClassExW) -> u16;
            fn CreateWindowExW(
                ex_style: u32,
                class_name: *const u16,
                window_name: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: Hwnd,
                menu: *mut c_void,
                instance: *mut c_void,
                param: *mut c_void,
            ) -> Hwnd;
            fn DestroyWindow(hwnd: Hwnd) -> i32;
            fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
            fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
            fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> i32;
            fn TranslateMessage(msg: *const Msg) -> i32;
            fn DispatchMessageW(msg: *const Msg) -> Lresult;
            fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
        }

        unsafe extern "system" fn test_wndproc(
            hwnd: Hwnd,
            msg: u32,
            wparam: Wparam,
            lparam: Lparam,
        ) -> Lresult {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        unsafe fn pump(hwnd: Hwnd) {
            let mut msg: Msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let class: Vec<u16> = "DFClipboardGuardTest\0".encode_utf16().collect();
        let wcx = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: test_wndproc as usize,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: null_mut(),
            h_icon: null_mut(),
            h_cursor: null_mut(),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: class.as_ptr(),
            h_icon_sm: null_mut(),
        };
        super::set_text_focus(false);
        if let Ok(mut q) = super::SHORTCUTS.lock() {
            q.clear();
        }
        unsafe {
            let atom = RegisterClassExW(&wcx);
            assert_ne!(atom, 0, "RegisterClassExW failed");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                16,
                16,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null_mut(),
            );
            assert!(!hwnd.is_null(), "CreateWindowExW failed");
            super::install(hwnd);

            keybd_event(VK_CONTROL as u8, 0, 0, 0);
            pump(null_mut());
            let ctrl_held = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
            if ctrl_held {
                PostMessageW(hwnd, WM_KEYDOWN, VK_C, 1);
                pump(hwnd);
                let captured = super::SHORTCUTS
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|s| s.key == egui::Key::C && s.ctrl);
                assert!(captured, "Ctrl+C was not captured by the subclass");

                // While a text field has focus, the key is left to egui-winit.
                super::set_text_focus(true);
                PostMessageW(hwnd, WM_KEYDOWN, VK_C, 1);
                pump(hwnd);
                assert_eq!(
                    super::SHORTCUTS.lock().unwrap().len(),
                    1,
                    "Ctrl+C must not be captured while typing"
                );
            }
            keybd_event(VK_CONTROL as u8, 0, 2, 0);
            pump(null_mut());
            if let Ok(mut q) = super::SHORTCUTS.lock() {
                q.clear();
            }
            super::set_text_focus(false);
            DestroyWindow(hwnd);
        }
    }

    #[cfg(windows)]
    #[test]
    fn win_held_shift_leaves_ime_untouched_for_snipping_tool() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};
        use super::win::*;

        #[repr(C)]
        struct WndClassExW {
            cb_size: u32,
            style: u32,
            lpfn_wnd_proc: usize,
            cb_cls_extra: i32,
            cb_wnd_extra: i32,
            h_instance: *mut c_void,
            h_icon: *mut c_void,
            h_cursor: *mut c_void,
            hbr_background: *mut c_void,
            lpsz_menu_name: *const u16,
            lpsz_class_name: *const u16,
            h_icon_sm: *mut c_void,
        }

        #[repr(C)]
        struct Msg {
            hwnd: Hwnd,
            message: u32,
            w_param: Wparam,
            l_param: Lparam,
            time: u32,
            pt_x: i32,
            pt_y: i32,
            l_private: usize,
        }

        #[link(name = "user32")]
        extern "system" {
            fn RegisterClassExW(wcx: *const WndClassExW) -> u16;
            fn CreateWindowExW(
                ex_style: u32,
                class_name: *const u16,
                window_name: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: Hwnd,
                menu: *mut c_void,
                instance: *mut c_void,
                param: *mut c_void,
            ) -> Hwnd;
            fn DestroyWindow(hwnd: Hwnd) -> i32;
            fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
            fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
            fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> i32;
            fn TranslateMessage(msg: *const Msg) -> i32;
            fn DispatchMessageW(msg: *const Msg) -> Lresult;
            fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
        }

        unsafe extern "system" fn test_wndproc(
            hwnd: Hwnd,
            msg: u32,
            wparam: Wparam,
            lparam: Lparam,
        ) -> Lresult {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        unsafe fn pump(hwnd: Hwnd) {
            let mut msg: Msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let class: Vec<u16> = "DFSnipGuardTest\0".encode_utf16().collect();
        let wcx = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: test_wndproc as usize,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: null_mut(),
            h_icon: null_mut(),
            h_cursor: null_mut(),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: class.as_ptr(),
            h_icon_sm: null_mut(),
        };
        unsafe {
            assert_ne!(RegisterClassExW(&wcx), 0);
            let hwnd = CreateWindowExW(
                0, class.as_ptr(), null(), 0, 0, 0, 16, 16,
                null_mut(), null_mut(), GetModuleHandleW(null()), null_mut(),
            );
            assert!(!hwnd.is_null());
            super::install(hwnd);
            // Strip the IMC the way egui-winit does when no text field is focused.
            ImmAssociateContextEx(hwnd, null_mut(), 0x0002); // IACE_CHILDREN
            assert!(ImmGetContext(hwnd).is_null());

            // Win+Shift+S: Win is held, so Shift must pass through untouched.
            keybd_event(VK_LWIN as u8, 0, 0, 0);
            pump(null_mut());
            PostMessageW(hwnd, WM_KEYDOWN, VK_SHIFT, 1);
            pump(hwnd);
            assert!(
                ImmGetContext(hwnd).is_null(),
                "Win+Shift must not attach an IMC or call DefWindowProcW"
            );
            keybd_event(VK_LWIN as u8, 0, 2, 0);
            pump(null_mut());

            // Ordinary Shift (no Win) still restores the IMC for IME switching.
            PostMessageW(hwnd, WM_KEYDOWN, VK_SHIFT, 1);
            pump(hwnd);
            let himc = ImmGetContext(hwnd);
            assert!(!himc.is_null(), "plain Shift must restore the default IMC");
            ImmReleaseContext(hwnd, himc);
            DestroyWindow(hwnd);
        }
    }

    #[cfg(windows)]
    #[test]
    fn snipping_overlay_presence_disables_all_subclass_intervention() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};
        use super::win::*;

        #[repr(C)]
        struct WndClassExW {
            cb_size: u32,
            style: u32,
            lpfn_wnd_proc: usize,
            cb_cls_extra: i32,
            cb_wnd_extra: i32,
            h_instance: *mut c_void,
            h_icon: *mut c_void,
            h_cursor: *mut c_void,
            hbr_background: *mut c_void,
            lpsz_menu_name: *const u16,
            lpsz_class_name: *const u16,
            h_icon_sm: *mut c_void,
        }
        #[repr(C)]
        struct Msg {
            hwnd: Hwnd,
            message: u32,
            w_param: Wparam,
            l_param: Lparam,
            time: u32,
            pt_x: i32,
            pt_y: i32,
            l_private: usize,
        }
        #[link(name = "user32")]
        extern "system" {
            fn RegisterClassExW(wcx: *const WndClassExW) -> u16;
            fn CreateWindowExW(
                ex_style: u32, class_name: *const u16, window_name: *const u16,
                style: u32, x: i32, y: i32, width: i32, height: i32,
                parent: Hwnd, menu: *mut c_void, instance: *mut c_void, param: *mut c_void,
            ) -> Hwnd;
            fn DestroyWindow(hwnd: Hwnd) -> i32;
            fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
            fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
            fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> i32;
            fn TranslateMessage(msg: *const Msg) -> i32;
            fn DispatchMessageW(msg: *const Msg) -> Lresult;
        }
        unsafe extern "system" fn test_wndproc(
            hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam,
        ) -> Lresult {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        unsafe fn pump(hwnd: Hwnd) {
            let mut msg: Msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        unsafe fn make_window(class: &str) -> Hwnd {
            let name: Vec<u16> = format!("{class}\0").encode_utf16().collect();
            let wcx = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: test_wndproc as usize,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: null_mut(),
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: name.as_ptr(),
                h_icon_sm: null_mut(),
            };
            RegisterClassExW(&wcx);
            CreateWindowExW(
                0, name.as_ptr(), null(), 0, 0, 0, 16, 16,
                null_mut(), null_mut(), GetModuleHandleW(null()), null_mut(),
            )
        }

        unsafe {
            let hwnd = make_window("DFOverlayPassiveTest");
            assert!(!hwnd.is_null());
            super::install(hwnd);
            ImmAssociateContextEx(hwnd, null_mut(), 0x0002); // strip IMC
            assert!(ImmGetContext(hwnd).is_null());

            // Create a real SnipOverlayRootWindow to simulate Windows'
            // screenshot overlay. The subclass must now be fully passive.
            let overlay = make_window("SnipOverlayRootWindow");
            assert!(!overlay.is_null());
            assert!(super::screenshot_overlay_active(), "overlay was not detected");

            PostMessageW(hwnd, WM_KEYDOWN, VK_SHIFT, 1);
            pump(hwnd);
            assert!(
                ImmGetContext(hwnd).is_null(),
                "subclass must not attach an IMC while the screenshot overlay exists"
            );

            DestroyWindow(overlay);
            DestroyWindow(hwnd);
        }
    }
}
