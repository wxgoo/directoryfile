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

    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_KEYDOWN: u32 = 0x0100;
    pub const WM_KEYUP: u32 = 0x0101;
    pub const WM_SYSKEYDOWN: u32 = 0x0104;
    pub const WM_SYSKEYUP: u32 = 0x0105;
    pub const VK_SHIFT: usize = 0x10;
    pub const VK_CONTROL: usize = 0x11;
    pub const VK_CAPITAL: usize = 0x14;
    pub const VK_SPACE: usize = 0x20;
    pub const VK_LSHIFT: usize = 0xA0;
    pub const VK_RSHIFT: usize = 0xA1;
    pub const SM_IMMENABLED: i32 = 82;
    pub const IACE_DEFAULT: u32 = 0x0010;
    pub const SUBCLASS_ID: usize = 0x4446494d; // "DFIM"

    #[link(name = "user32")]
    extern "system" {
        pub fn GetSystemMetrics(index: i32) -> i32;
        pub fn GetKeyState(v_key: i32) -> i16;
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

    match msg {
        WM_DESTROY => {
            RemoveWindowSubclass(hwnd, ime_subclass, SUBCLASS_ID);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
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
}
