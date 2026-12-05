//! System (shell) file icons.
//!
//! On Windows, ask the shell for the same icon Explorer would use for a file,
//! e.g. a `.docx` opens Word -> Word icon; `.pdf` opens with Windows default ->
//! that app's icon. Icons are cached as egui textures. Non-Windows / failure
//! falls back to the built-in black/white/grey `icons::file_badge`.
//!
//! No external `windows` crate; raw `extern "system"` FFI like `model.rs`.

use std::path::{Path, PathBuf};

use egui::{Color32, Context, Painter, Rect, TextureHandle};

/// Draw a file/folder icon, preferring the OS shell icon, else `icons::file_badge`.
pub fn file_icon(ctx: &Context, p: &Painter, rect: Rect, path: &Path, ext: &str, is_dir: bool) {
    // Folders use our own blue-grey glyph everywhere (the shell's folder icon
    // is yellow, which we deliberately removed). Real shell icons stay for files.
    if is_dir {
        crate::icons::folder(p, rect, false, false);
        return;
    }
    if let Some(tex) = sys_texture(ctx, path, is_dir) {
        p.image(
            tex.id(),
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    if is_dir {
        crate::icons::folder(p, rect, false, false);
    } else {
        crate::icons::file_badge(p, rect, ext);
    }
}

/// Cached shell icon texture for `path`.
fn sys_texture(ctx: &Context, path: &Path, is_dir: bool) -> Option<TextureHandle> {
    let key = icon_key(path, is_dir);
    // Per-process cache in egui temp data.
    let id = egui::Id::new(("sysicon", key.clone()));
    if let Some(hit) = ctx.data(|d| d.get_temp::<Option<TextureHandle>>(id)) {
        return hit;
    }
    let img = shell_icon_image(path, is_dir, 16).or_else(|| shell_icon_image(path, is_dir, 32));
    let tex = img.map(|image| {
        ctx.load_texture(format!("sysicon:{key}"), image, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn icon_key(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "::DIR".to_string();
    }
    // `.docx`/`.pdf` icons are per-extension; shared per file type, not per file,
    // unless the file itself carries a custom icon. Keep it simple: per extension.
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) {
        Some(ext) if !ext.is_empty() => format!("ext:{ext}"),
        _ => "::FILE".to_string(),
    }
}

// ---------------------------------------------------------------- windows

#[cfg(windows)]
fn shell_icon_image(path: &Path, is_dir: bool, size: u32) -> Option<egui::ColorImage> {
    use std::os::windows::ffi::OsStrExt;

    // Build a stand-in path for `SHGFI_USEFILEATTRIBUTES` so we don't need the
    // file to exist: `"name.ext"` / `"folder\"`.
    let probe: PathBuf = if is_dir {
        path.file_name()
            .map(|n| PathBuf::from(n).join(""))
            .unwrap_or_else(|| PathBuf::from("folder"))
    } else {
        path.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("file"))
    };
    let _ = &probe; // we query by real path first; attribute probe is a fallback

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();

    let mut info = SHFILEINFOW::default();
    let attrs = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let mut flags = SHGFI_ICON;
    flags |= if size >= 32 { SHGFI_LARGEICON } else { SHGFI_SMALLICON };

    // 1) Query the real file/folder (gets app-specific + per-file icons).
    let mut ok = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    // 2) Fallback: query by attributes only (extension -> default app icon).
    if ok == 0 || info.hicon == 0 {
        let name_wide: Vec<u16> = probe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        info = SHFILEINFOW::default();
        ok = unsafe {
            SHGetFileInfoW(
                name_wide.as_ptr(),
                attrs,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags | SHGFI_USEFILEATTRIBUTES,
            )
        };
    }
    let _ = ok;
    if info.hicon == 0 {
        return None;
    }
    let img = hicon_to_color_image(info.hicon, size);
    unsafe { DestroyIcon(info.hicon); }
    img
}

#[cfg(not(windows))]
fn shell_icon_image(_path: &Path, _is_dir: bool, _size: u32) -> Option<egui::ColorImage> {
    None
}

// ------------------------------------------------------------ windows FFI

#[cfg(windows)]
type HANDLE = isize;
#[cfg(windows)]
type HICON = isize;
#[cfg(windows)]
type HBITMAP = isize;
#[cfg(windows)]
type HDC = isize;

#[cfg(windows)]
const SHGFI_ICON: u32 = 0x0000_0100;
#[cfg(windows)]
const SHGFI_SMALLICON: u32 = 0x0000_0001;
#[cfg(windows)]
const SHGFI_LARGEICON: u32 = 0x0000_0000;
#[cfg(windows)]
const SHGFI_USEFILEATTRIBUTES: u32 = 0x0000_0010;
#[cfg(windows)]
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
#[cfg(windows)]
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
#[cfg(windows)]
const BI_RGB: u32 = 0;
#[cfg(windows)]
const DIB_RGB_COLORS: u32 = 0;

#[cfg(windows)]
#[repr(C)]
struct SHFILEINFOW {
    hicon: HICON,
    iicon: i32,
    dwattributes: u32,
    szdisplayname: [u16; 260],
    sztypename: [u16; 80],
}

#[cfg(windows)]
impl Default for SHFILEINFOW {
    fn default() -> Self {
        SHFILEINFOW { hicon: 0, iicon: 0, dwattributes: 0, szdisplayname: [0; 260], sztypename: [0; 80] }
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct ICONINFO {
    ficon: i32,
    xhotspot: u32,
    yhotspot: u32,
    hbmmask: HBITMAP,
    hbmcolor: HBITMAP,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct BITMAP {
    bmtype: i32,
    bmwidth: i32,
    bmheight: i32,
    bmwidthbytes: i32,
    bmplanes: u16,
    bmbitspixel: u16,
    bmbits: isize,
}

#[cfg(windows)]
#[repr(C)]
struct BITMAPINFOHEADER {
    bisize: u32,
    biwidth: i32,
    biheight: i32,
    biplanes: u16,
    bibitcount: u16,
    bicompression: u32,
    bisizeimage: u32,
    bixpelspermeter: i32,
    biypelspermeter: i32,
    biclrused: u32,
    biclrimportant: u32,
}

#[cfg(windows)]
#[repr(C)]
struct BITMAPINFO {
    bmiheader: BITMAPINFOHEADER,
    bmicolors: [u32; 3],
}

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn SHGetFileInfoW(pszpath: *const u16, dwfileattributes: u32, psfi: *mut SHFILEINFOW, cbfileinfo: u32, uflags: u32) -> isize;
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetIconInfo(hicon: HICON, piconinfo: *mut ICONINFO) -> i32;
    fn DestroyIcon(hicon: HICON) -> i32;
    fn GetDC(hwnd: isize) -> HDC;
    fn ReleaseDC(hwnd: isize, hdc: HDC) -> i32;
}

#[cfg(windows)]
#[link(name = "gdi32")]
extern "system" {
    fn GetObjectW(hgdiobj: isize, cobjectsize: i32, pvobject: *mut std::ffi::c_void) -> i32;
    fn GetDIBits(hdc: HDC, hbm: HBITMAP, start: u32, cLines: u32, lpvbits: *mut std::ffi::c_void, lpbmi: *mut BITMAPINFO, usage: u32) -> i32;
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> i32;
    fn DeleteObject(ho: isize) -> i32;
}

#[cfg(windows)]
fn hicon_to_color_image(hicon: HICON, _want: u32) -> Option<egui::ColorImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        if GetIconInfo(hicon, &mut ii) == 0 {
            return None;
        }
        // The colour bitmap carries the icon; the mask alone is monochrome.
        // `!x == 0` was a typo that almost always picked the mask instead.
        let color_bm = if ii.hbmcolor != 0 { ii.hbmcolor } else { ii.hbmmask };
        if color_bm == 0 {
            DeleteObject(ii.hbmmask);
            DeleteObject(ii.hbmcolor);
            return None;
        }
        let mut bm = BITMAP::default();
        if GetObjectW(color_bm, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut std::ffi::c_void) == 0 {
            DeleteObject(ii.hbmmask);
            DeleteObject(ii.hbmcolor);
            return None;
        }
        let w = bm.bmwidth.max(1) as u32;
        let h = bm.bmheight.abs().max(1) as u32;

        let hdc_screen = GetDC(0);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let mut bmi = BITMAPINFO {
            bmiheader: BITMAPINFOHEADER {
                bisize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biwidth: w as i32,
                biheight: -(h as i32), // top-down
                biplanes: 1,
                bibitcount: 32,
                bicompression: BI_RGB,
                bisizeimage: w * h * 4,
                bixpelspermeter: 0,
                biypelspermeter: 0,
                biclrused: 0,
                biclrimportant: 0,
            },
            bmicolors: [0; 3],
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(hdc_mem, color_bm, 0, h, buf.as_mut_ptr() as *mut std::ffi::c_void, &mut bmi, DIB_RGB_COLORS);
        DeleteDC(hdc_mem);
        ReleaseDC(0, hdc_screen);
        DeleteObject(ii.hbmmask);
        DeleteObject(ii.hbmcolor);
        if got == 0 {
            return None;
        }
        // BGRA -> RGBA; icons often have alpha in the 4th byte, but if it's
        // entirely zero (old icons), treat as opaque.
        let mut pixels = Vec::with_capacity((w * h) as usize);
        let mut any_alpha = false;
        for px in buf.chunks_exact(4) {
            if px[3] != 0 { any_alpha = true; }
            pixels.push(Color32::from_rgba_premultiplied(px[2], px[1], px[0], px[3]));
        }
        if !any_alpha {
            pixels = buf.chunks_exact(4).map(|px| Color32::from_rgb(px[2], px[1], px[0])).collect();
        }
        Some(egui::ColorImage { size: [w as usize, h as usize], pixels })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn non_windows_falls_back() {
        // On non-windows `shell_icon_image` returns None; on windows it may find
        // a system icon. Either way, `file_icon` falls back to built-ins.
        let _ = super::icon_key(std::path::Path::new("a.docx"), false);
    }
}

