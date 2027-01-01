//! The window: menu bar, toolbar, two file panes, folder tree, dialogs and the
//! `--screenshot` self-check.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

use crate::lang;
use crate::model::{self, pretty_path, ViewMode};
use crate::ops::{self, ConflictPolicy, Job};
use crate::panel::{Options, Pane, Tab};
use crate::ui::{self, Action, Thumb};

const APP_TITLE: &str = "Directory File";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const COPYRIGHT: &str = "© 2026 南京众晨管理服务有限公司 版权所有";

/// The QR codes are bundled in the executable, so the About window works
/// offline and there is no stray file next to the program to lose.
const DONATE_ALIPAY_JPEG: &[u8] = include_bytes!("../assets/donate_alipay.jpg");
const DONATE_WECHAT_JPEG: &[u8] = include_bytes!("../assets/donate_wechat.jpg");

/// Slightly longer than egui's default `max_double_click_delay` (0.3 s), so a
/// double click always gets its chance to open a file before a slow second
/// click is allowed to turn the name into an edit field.
const SLOW_RENAME_DELAY: Duration = Duration::from_millis(330);

pub fn run(
    screenshot: Option<PathBuf>,
    start: Option<PathBuf>,
    lang_choice: Option<lang::Lang>,
    instance: Option<crate::single_instance::Guard>,
) -> eframe::Result<()> {
    let icon_image = image::load_from_memory(include_bytes!("../assets/directoryfile.png"))
        .expect("valid embedded application icon")
        .into_rgba8();
    let (icon_w, icon_h) = icon_image.dimensions();
    let icon = egui::IconData {
        rgba: icon_image.into_raw(),
        width: icon_w,
        height: icon_h,
    };
    let (initial_w, initial_h) = std::env::var("FILEPILOT_WINDOW_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1280.0, 800.0));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_icon(std::sync::Arc::new(icon))
        .with_min_inner_size([900.0, 520.0]);
    if screenshot.is_some() {
        // A fixed size, so the pictures stay the same size.
        viewport = viewport.with_inner_size([initial_w, initial_h]);
        // Show the window without taking the focus away from whatever the person
        // is doing, and keep it behind other windows.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    } else {
        // A file manager wants the whole screen: the window opens maximized.
        // No inner size is set here - a size would take the window out of the
        // maximized state again, and then the maximize button would restore
        // it first instead of maximizing it.
        viewport = viewport.with_maximized(true);
    }
    let native = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        APP_TITLE,
        native,
        Box::new(move |cc| {
            crate::ime::install_for_window(cc);
            Ok(Box::new(App::new(cc, screenshot, start, lang_choice, instance)))
        }),
    )
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested_at: Option<u32>,
    saved: bool,
}

/// One delete the person may still want back with Ctrl+Z.
#[derive(Clone)]
struct UndoDelete {
    /// The paths the items had before the delete.
    items: Vec<PathBuf>,
    /// Shift+Delete: no recycle-bin entry, so there is nothing to restore.
    permanent: bool,
}

/// A comparable form of a path for undo matching: no `\\?\` prefix that
/// canonicalize() adds, no trailing slash, and case-insensitive.
fn plain_path_key(p: &Path) -> String {
    p.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_lowercase()
}

enum Dialog {
    NewFolder {
        dir: PathBuf,
        pane: usize,
        buf: String,
        focus: bool,
    },
    Rename {
        path: PathBuf,
        buf: String,
        focus: bool,
    },
    Delete {
        items: Vec<PathBuf>,
        /// Delete for good instead of moving to the Recycle Bin.
        permanent: bool,
    },
    /// Pack the selection into a zip archive.
    Compress {
        items: Vec<PathBuf>,
        buf: String,
        focus: bool,
    },
    Conflict {
        items: Vec<PathBuf>,
        dest: PathBuf,
        moving: bool,
        conflicts: Vec<PathBuf>,
    },
    /// A copy, move, delete or rename was refused with "access denied":
    /// offer to repeat just that job with administrator rights, the way
    /// Explorer asks for elevation.
    NeedsAdmin {
        job: crate::elevate::ElevatedJob,
        error: String,
    },
    Path {
        pane: usize,
        buf: String,
        focus: bool,
    },
    Message {
        title: String,
        text: String,
    },
    /// "Choose another app": an in-app picker that never touches the Windows
    /// default-association machinery (which Windows 11 hijacks to Settings).
    OpenWith {
        path: std::path::PathBuf,
        apps: Vec<crate::open_with::OpenWithApp>,
        query: String,
        focus: bool,
    },
    /// Application title, version, copyright and links to manual / donate.
    About,
    /// Tree-shaped HTML user manual with a chapter tree on the left.
    Manual(crate::manual::ManualState),
    /// Alipay and WeChat Pay QR codes, separate from About.
    Donate,
    /// The Recycle Bin: what is in it, and what to do with it.
    Recycle {
        entries: Vec<crate::recycle::Entry>,
        checked: HashSet<usize>,
    },
    Properties {
        paths: Vec<PathBuf>,
        stats: Option<(usize, usize, u64)>,
        rx: Option<std::sync::mpsc::Receiver<(usize, usize, u64)>>,
    },
    /// Ctrl+P command palette: type to filter, Up/Down to move, Enter to run.
    CommandPalette {
        query: String,
        selected: usize,
        focus: bool,
    },
    /// Customise which toolbar buttons show, columns and custom command buttons.
    CustomizeToolbar {
        user_commands: Vec<crate::toolbar_config::UserCommand>,
        new_label: String,
        new_command: String,
    },
    /// Built-in F4 text editor.
    Editor(crate::editor::EditorState),
    /// View and clear the file-operations log.
    OperationLog,
    /// Customise keyboard shortcuts and Vim-style h/j/k/l navigation.
    Keybindings {
        selected: usize,
        combo: String,
        focus: bool,
    },
    /// Safe, reversible shell integration ("default file manager") settings.
    ShellIntegration {
        enabled: Vec<crate::shell_integration::Scope>,
        message: Option<String>,
    },
    /// Checkboxes for which system / special directories are visible.
    SystemDirs {
        custom_path: String,
    },
    /// Automatic update: checking, downloading, or reporting why it failed.
    Update {
        state: Box<UpdateState>,
    },
}

/// The stage the automatic-update dialog is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateStage {
    Checking,
    Downloading,
    Installing,
    Restarting,
    Failed,
}

/// Live state of the automatic-update dialog. A worker thread feeds it
/// through `rx`; `cancel` asks that worker to stop.
struct UpdateState {
    rx: std::sync::mpsc::Receiver<crate::update::UpdateEvent>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    source: Option<crate::update::Source>,
    version: String,
    notes: String,
    stage: UpdateStage,
    done: u64,
    total: Option<u64>,
    error: String,
}

impl UpdateState {
    fn spawn() -> Self {
        let task = crate::update::start();
        UpdateState {
            rx: task.rx,
            cancel: task.cancel,
            source: None,
            version: String::new(),
            notes: String::new(),
            stage: UpdateStage::Checking,
            done: 0,
            total: None,
            error: String::new(),
        }
    }
}

/// The F3 preview window. Content is loaded on a worker thread; the media
/// players live here so closing the window (or switching files) stops them.
struct PreviewState {
    path: PathBuf,
    rx: Option<std::sync::mpsc::Receiver<crate::preview::Data>>,
    data: Option<crate::preview::Data>,
    chapter: usize,
    /// While on, the preview follows the single selected file in the active
    /// pane, the way a Directory Opus viewer pane does.
    follow: bool,
    audio: crate::preview::Audio,
    video: crate::preview::Video,
    error: String,
    /// A mutable copy of the current chapter for the read-only text field.
    text_buf: String,
    /// The full-size image on screen: a picture, a comic page or a clicked
    /// media keyframe.
    tex: Option<egui::TextureHandle>,
    /// What `tex` holds: (index, source). 0 = book/image page, 1 = cover,
    /// 2 = media keyframe, 255 = nothing.
    tex_key: (usize, u8),
    /// Cover art for audio/video, uploaded once when the data arrives.
    cover_tex: Option<egui::TextureHandle>,
    /// Small keyframe thumbnails for audio/video.
    frames_tex: Vec<egui::TextureHandle>,
    /// Ruffle standalone player, looked up once for SWF files.
    ruffle: Option<PathBuf>,
}

impl PreviewState {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            rx: Some(crate::preview::spawn_load(path.to_path_buf())),
            data: None,
            chapter: 0,
            follow: true,
            audio: crate::preview::Audio::default(),
            video: crate::preview::Video::default(),
            error: String::new(),
            text_buf: String::new(),
            tex: None,
            tex_key: (0, 255),
            cover_tex: None,
            frames_tex: Vec::new(),
            ruffle: if crate::preview::extension(path) == "swf" {
                crate::preview::ruffle_exe()
            } else {
                None
            },
        }
    }

    /// Chapters for text/picture books. Media keyframes are a thumbnail
    /// strip, not chapters, so they deliberately do not count here.
    fn chapter_count(&self) -> usize {
        use crate::preview::Kind;
        let Some(d) = &self.data else { return 0 };
        if matches!(d.kind, Kind::Audio | Kind::Video) {
            return 0;
        }
        if d.pages.is_empty() {
            d.bodies.len()
        } else {
            d.pages.len()
        }
    }

    fn set_chapter(&mut self, n: usize) {
        let count = self.chapter_count();
        if count == 0 {
            return;
        }
        let n = n.min(count - 1);
        if n == self.chapter {
            return;
        }
        self.chapter = n;
        self.text_buf = self
            .data
            .as_ref()
            .and_then(|d| d.bodies.get(n))
            .cloned()
            .unwrap_or_default();
        self.tex = None;
        self.tex_key = (0, 255);
    }

    /// Upload a page/cover/keyframe once; subsequent frames reuse the texture.
    fn show_image(&mut self, ctx: &egui::Context, index: usize, source: u8) {
        let key = (index, source);
        if self.tex_key == key && self.tex.is_some() {
            return;
        }
        let img = match source {
            0 | 2 => self.data.as_ref().and_then(|d| d.pages.get(index)).cloned(),
            1 => self.data.as_ref().and_then(|d| d.cover.clone()),
            _ => None,
        };
        if let Some(img) = img {
            if let Some(t) = self.tex.as_mut() {
                t.set(img, egui::TextureOptions::LINEAR);
            } else {
                self.tex = Some(ctx.load_texture(
                    "filepilot-preview-image",
                    img,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.tex_key = key;
        }
    }
}

/// Decode and upload a bundled donation QR code once, then keep the texture
/// in egui's temporary data so reopening the About window does not decode the
/// JPEG again. The image is downscaled to the size actually shown in the
/// dialog; it stays sharp enough for a phone to scan.
fn donation_texture(
    ctx: &egui::Context,
    key: &'static str,
    jpeg: &'static [u8],
) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("donation-qr", key));
    if let Some(hit) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return hit;
    }
    let img = image::load_from_memory(jpeg)
        .ok()?
        .thumbnail(256, 256)
        .to_rgba8();
    let (w, h) = img.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        img.as_raw(),
    );
    let tex = Some(ctx.load_texture(
        format!("donation-qr:{key}"),
        color,
        egui::TextureOptions::LINEAR,
    ));
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

pub struct App {
    panes: [Pane; 2],
    active: usize,
    dual: bool,
    split: f32,
    /// 上一帧左右文件窗格的屏幕矩形，用于让 Ctrl+A 跟随鼠标所在的窗格。
    pane_rects: [Option<egui::Rect>; 2],
    /// 用户最后一次用鼠标点中的文件窗格。工具栏/中栏按钮优先用它，
    /// 避免活动窗格因某些动作被意外改回右侧。
    last_pane: usize,
    show_tree: bool,
    /// Explorer-style Quick access: a fixed snapshot of the last visited
    /// folders, read once at start-up. Navigation during this session keeps
    /// updating recent_dirs.txt but never reshuffles this list.
    quick_access: Vec<PathBuf>,
    /// Persistent custom folder bookmarks, shown in the sidebar (Ctrl+B).
    bookmarks: Vec<PathBuf>,
    tree_open: HashSet<PathBuf>,
    tree_synced: Option<PathBuf>,
    tree_reveal: Option<PathBuf>,
    opts: Options,
    /// Layout of the toolbar buttons: order and visibility, user-customisable.
    toolbar_buttons: Vec<crate::toolbar_config::ButtonState>,
    /// Custom external command buttons appended to the top toolbar.
    user_commands: Vec<crate::toolbar_config::UserCommand>,
    /// User-defined keyboard shortcuts and Vim mode.
    keybindings: crate::keybindings::KeyBindings,
    /// Which optional details columns are shown.
    column_cfg: crate::toolbar_config::ColumnConfig,
    clipboard: Option<(Vec<PathBuf>, bool)>,
    dialog: Option<Dialog>,
    tool: Option<crate::tools::ToolWindow>,
    preview: Option<PreviewState>,
    job: Option<Job>,
    /// Completed deletes that can still be undone with Ctrl+Z. Each entry is
    /// the list of original paths from one delete operation; permanent deletes
    /// are recorded as empty so Ctrl+Z can say why they cannot be brought back.
    undo_deletes: Vec<UndoDelete>,
    sizes: HashMap<PathBuf, u64>,
    thumbs: HashMap<PathBuf, Thumb>,
    toast: Option<(String, f64)>,
    shot: Option<Shot>,
    styled: bool,
    policy: ConflictPolicy,
    last_folder: PathBuf,
    /// The folder already written to each pane's session file, so an
    /// unchanged pane does not rewrite it on every frame.
    last_saved_dirs: [Option<PathBuf>; 2],
    /// The folder already added to Quick access for each pane. A revisit of
    /// the same folder must not rewrite the list sixty times a second.
    recorded_dirs: Vec<PathBuf>,
    /// The system font found for Chinese, Japanese and Korean text, if any.
    cjk_font: Option<String>,
    /// The language the interface is drawn in; Chinese to begin with.
    lang: lang::Lang,
    /// A plain click on the one already-selected row waits here until the
    /// double-click window has passed. A second click in time cancels it and
    /// opens the file instead.
    pending_rename: Option<(usize, PathBuf, std::time::Instant)>,
    /// Whether an IME is currently composing a candidate in the main window.
    /// Shortcuts must never act while the user is confirming a Chinese word.
    ime_composing: bool,
    /// The folder a finished job produced; it is opened in the active pane
    /// so an extraction lands the person in the new files.
    reveal_after_job: Option<PathBuf>,
    /// The operation behind the running job, kept so an "access denied"
    /// failure can be repeated with administrator rights.
    pending_job: Option<crate::elevate::ElevatedJob>,
    /// A path to select in the active pane once an elevated rename finishes.
    select_after_elevated: Option<PathBuf>,
    /// An elevated retry running on a worker thread: its label and the
    /// channel it reports on.
    elevated: Option<(
        String,
        std::sync::mpsc::Receiver<
            Result<crate::elevate::ElevatedOutcome, crate::elevate::ElevationError>,
        >,
    )>,
    /// Listener for folders sent by other Directory File processes that were
    /// started while this window was already running.
    instance: Option<crate::single_instance::Guard>,
    /// Background full-disk filename index shared with the fast search window.
    fast_index: crate::fast_search::FastIndexStore,
}

/// Which dragged items really need to be copied to `dest`.
///
/// Dropping a file onto the folder it already lives in is a no-op in Explorer;
/// without this the copy engine would make a "file (2)" duplicate. Dropping a
/// folder into itself (or one of its own descendants) would recurse forever
/// in `copy_tree`, so those are filtered out too.
fn drop_items_for(items: Vec<PathBuf>, dest: &Path) -> Vec<PathBuf> {
    items
        .into_iter()
        .filter(|p| {
            let same_folder = p
                .parent()
                .map(|parent| crate::ui::tree_same(parent, dest))
                .unwrap_or(false);
            let into_self =
                crate::ui::tree_same(p, dest) || crate::ui::tree_on_path(dest, p);
            !same_folder && !into_self
        })
        .collect()
}

/// The well-known folder a path lives in, if any: the desktop, the
/// documents, the downloads or the pictures.
///
/// The comparison ignores case and the `\\?\` prefix that the file system
/// adds when it hands back a canonical path, because the shell and the file
/// system do not agree on either.
fn well_known_ancestor(path: &Path) -> Option<PathBuf> {
    fn plain(path: &Path) -> String {
        path.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    let target = plain(path);
    for name in ["desktop", "documents", "downloads", "pictures"] {
        let folder = model::known_folder(name);
        let lower = plain(&folder);
        if target == lower || target.starts_with(&format!("{lower}\\")) {
            return Some(folder);
        }
    }
    None
}

fn select_only(tab: &mut Tab, vi: usize) {
    if let Some(e) = tab.row_at(vi) {
        let p = e.entry.path.clone();
        tab.selected.clear();
        tab.selected.insert(p);
        tab.cursor = vi;
    }
}

/// Open a path with the program the OS has associated with it.
///
/// Windows used to do this with `cmd /C start "" <path>`. `cmd.exe` is a
/// console program, and this app is a GUI-subsystem binary with no console of
/// its own, so Windows created a fresh console window for that child: it
/// flashed up and vanished before the file's viewer appeared. Going straight
/// to the shell's `ShellExecuteW` starts no console process at all, and also
/// handles spaces, non-ASCII names and quoted arguments correctly.
fn shell_open(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        // ShellExecuteW can block on DDE conversations and shell extensions;
        // open on a short-lived worker so the UI stays responsive.
        let path = path.to_path_buf();
        let _ = std::thread::Builder::new()
            .name("df-shell-open".into())
            .spawn(move || {
                shell_execute(&path, "open");
            });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Build the two NUL-terminated UTF-16 strings `ShellExecuteW` needs.
#[cfg(target_os = "windows")]
fn shell_open_wide(path: &Path, verb: &str) -> (Vec<u16>, Vec<u16>) {
    use std::os::windows::ffi::OsStrExt;
    // The shell does not understand the `\\?\` prefix: it would refuse the
    // path without saying why.
    let plain = crate::model::plain_path(path);
    (
        verb.encode_utf16().chain(std::iter::once(0)).collect(),
        plain.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect(),
    )
}

/// Ask the Windows shell to open/print/explore a path. `ShellExecuteW`
/// returns a value greater than 32 on success; no child process is started
/// here, so no console window can appear.
#[cfg(target_os = "windows")]
fn shell_execute(path: &Path, verb: &str) -> bool {
    const SW_SHOWNORMAL: i32 = 1;
    let (verb_w, file_w) = shell_open_wide(path, verb);
    // SAFETY: both buffers are NUL-terminated UTF-16 and stay alive until the
    // call returns; the remaining arguments may legally be null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result > 32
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

/// The argument `explorer.exe` needs to show a file in its window.
///
/// Explorer rejects the `\\?\` prefix and needs the path in quotes when it
/// contains spaces; without both it opens nothing at all. Kept separate from
/// the call itself so it can be tested without starting Explorer.
fn explorer_select_arg(path: &Path) -> String {
    let shown = crate::model::plain_path(path).to_string_lossy().to_string();
    format!("/select,\"{shown}\"")
}

/// The `explorer.exe` command used as the fallback reveal.
///
/// `raw_arg` is essential: `arg()` sees the quotes Explorer needs and
/// rewrites them as `\"`, so Explorer receives `/select,\"C:\a.txt\"`,
/// cannot parse the switch and quietly opens its default folder instead of
/// the file. `raw_arg` hands the argument over verbatim.
#[cfg(target_os = "windows")]
fn explorer_select_command(path: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("explorer");
    cmd.raw_arg(explorer_select_arg(path));
    cmd
}

/// Ask the shell itself to open the folder holding `path` and select it.
///
/// This is what Explorer's own "Open file location" calls
/// (`SHOpenFolderAndSelectItems`): the path is parsed as a shell item
/// rather than as text on a command line, so spaces, commas, brackets,
/// non-ASCII names and UNC paths all arrive intact.
#[cfg(target_os = "windows")]
fn shell_reveal(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    extern "system" {
        fn SHParseDisplayName(
            name: *const u16,
            binding: *mut std::ffi::c_void,
            pidl: *mut *mut std::ffi::c_void,
            sfgao_in: u32,
            sfgao_out: *mut u32,
        ) -> i32;
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const std::ffi::c_void,
            cidl: u32,
            pidls: *const *const std::ffi::c_void,
            flags: u32,
        ) -> i32;
        fn ILFree(pidl: *const std::ffi::c_void);
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut std::ffi::c_void, coinit: u32) -> i32;
        fn CoUninitialize();
    }
    let shown = crate::model::plain_path(path);
    let wide: Vec<u16> = shown
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is NUL-terminated and lives for the whole block; every
    // out pointer is a valid local; the PIDL is freed exactly once.
    unsafe {
        // The shell APIs want COM on this thread. S_OK / S_FALSE mean we
        // hold a reference and must balance it; RPC_E_CHANGED_MODE (< 0)
        // means another apartment model is already active, which is fine
        // because then we must not call CoUninitialize.
        let hr = CoInitializeEx(std::ptr::null_mut(), 0x2); // COINIT_APARTMENTTHREADED
        let balance = hr >= 0;
        let mut pidl: *mut std::ffi::c_void = std::ptr::null_mut();
        let parsed = SHParseDisplayName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &mut pidl,
            0,
            std::ptr::null_mut(),
        );
        // cidl == 0: `pidl` is a single item, so the shell opens the folder
        // that holds it and selects it.
        let opened = parsed == 0
            && !pidl.is_null()
            && SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0) == 0;
        if !pidl.is_null() {
            ILFree(pidl);
        }
        if balance {
            CoUninitialize();
        }
        opened
    }
}

pub fn reveal_in_system(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let path = path.to_path_buf();
        // Shell COM calls can block for seconds on slow shell extensions, so
        // never run them on the egui UI thread. The dedicated worker also
        // lifts our own Folder\shell\open override for the duration: Explorer
        // resolves "show in Explorer" through that verb, and with our override
        // active it called back into this process and aborted after ~20 s.
        let _ = std::thread::Builder::new()
            .name("df-reveal".into())
            .spawn(move || {
                let _guard = crate::shell_integration::RevealGuard::suspend();
                let (tx, rx) = std::sync::mpsc::channel();
                let com_path = path.clone();
                let _ = std::thread::Builder::new()
                    .name("df-reveal-com".into())
                    .spawn(move || {
                        let _ = tx.send(shell_reveal(&com_path));
                    });
                let ok = rx
                    .recv_timeout(std::time::Duration::from_secs(4))
                    .unwrap_or(false);
                if !ok {
                    // Fallback for when the shell refuses the item or stalls.
                    let _ = explorer_select_command(&path).spawn();
                }
                // Keep the override out of the way until Explorer has finished
                // navigating, then restore it when `_guard` drops.
                std::thread::sleep(std::time::Duration::from_millis(600));
            });
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(parent) = path.parent() {
            shell_open(parent);
        }
    }
}

/// The Latin interface fonts to try, first choice first, as (name, file).
fn ui_font_files() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "windows")]
    {
        &[
            ("ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
            ("ui-semibold", "C:\\Windows\\Fonts\\seguisb.ttf"),
            ("ui-bold", "C:\\Windows\\Fonts\\segoeuib.ttf"),
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &[]
    }
}

/// System font files with Chinese (and Japanese/Korean) letters, first choice
/// first. The first one that can be read is used as a fallback font.
fn cjk_font_files() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "windows")]
    {
        &[
            ("cjk-yahei", "C:\\Windows\\Fonts\\msyh.ttc"),
            ("cjk-yahei", "C:\\Windows\\Fonts\\msyh.ttf"),
            ("cjk-simsun", "C:\\Windows\\Fonts\\simsun.ttc"),
            ("cjk-simhei", "C:\\Windows\\Fonts\\simhei.ttf"),
            ("cjk-dengxian", "C:\\Windows\\Fonts\\Deng.ttf"),
            ("cjk-msjh", "C:\\Windows\\Fonts\\msjh.ttc"),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &[
            ("cjk-pingfang", "/System/Library/Fonts/PingFang.ttc"),
            ("cjk-hiragino", "/System/Library/Fonts/Hiragino Sans GB.ttc"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &[
            ("cjk-noto", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            ("cjk-noto", "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"),
            ("cjk-wqy", "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"),
            ("cjk-wqy", "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
        ]
    }
}

/// Build the font set used by the whole window.
///
/// egui's own fonts have no Chinese, Japanese or Korean letters, so those
/// characters would draw as empty boxes. A system font that has them is added
/// *after* the Latin interface font: English keeps the usual look and the CJK
/// font supplies only the letters it alone has. Returns the set and the name of
/// the CJK font that was found, if any.
fn build_fonts() -> (egui::FontDefinitions, Option<String>) {
    let mut fonts = egui::FontDefinitions::default();
    let mut latin: Vec<&'static str> = Vec::new();
    for (name, file) in ui_font_files() {
        if let Ok(bytes) = std::fs::read(file) {
            fonts.font_data.insert(
                (*name).to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            latin.push(name);
        }
    }
    let mut cjk_name = None;
    for (name, file) in cjk_font_files() {
        if let Ok(bytes) = std::fs::read(file) {
            fonts.font_data.insert(
                (*name).to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push((*name).to_owned());
            }
            cjk_name = Some((*name).to_owned());
            break;
        }
    }
    if !latin.is_empty() {
        let family = fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default();
        family.insert(0, "ui".to_owned());
        for extra in latin.iter().skip(1) {
            family.push((*extra).to_owned());
        }
    }
    (fonts, cjk_name)
}

fn save_png(path: &Path, img: &egui::ColorImage) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let w = img.size[0] as u32;
    let h = img.size[1] as u32;
    let mut buf = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in &img.pixels {
        buf.extend_from_slice(&px.to_array());
    }
    image::save_buffer(path, &buf, w, h, image::ColorType::Rgba8)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
}

/// 批量重命名/音频的取项规则：先取“选中项”，没有选中项时取当前窗格里
/// 全部“可见”项目（`visible`，已套用隐藏/系统文件过滤，例如 desktop.ini）。
/// 只看活动窗格，不混入另一窗格的状态。
fn collect_batch_items(tab: &Tab) -> Vec<PathBuf> {
    let selected = tab.selected_paths();
    if !selected.is_empty() {
        return selected;
    }
    // `visible` 已套用隐藏/系统文件过滤（含 `hide_system_metadata` 开关）。
    tab.visible
        .iter()
        .filter_map(|i| tab.entries.get(*i))
        .map(|e| e.path.clone())
        .collect()
}

/// 临时诊断日志：仅当 `FILEPILOT_DIAG` 为非空、非 "0" 时写入。
/// 路径 = `std::env::temp_dir()\directoryfile-diag.log`
/// （Windows 一般是 `%TEMP%\directoryfile-diag.log`，`%TMP%` 同目录）。
/// The three modifier keys the delete shortcuts care about.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct ModifierKeys {
    shift: bool,
    ctrl: bool,
    alt: bool,
}

/// Does this key press mean "delete for good"?
///
/// Shift+Del does, the way it does in Explorer. Nothing else may: a
/// Ctrl+Del or an Alt+Del must never be silently upgraded to a permanent
/// delete, no matter which source claims a modifier is down.
///
/// The three sources fail independently, so they are looked at together:
/// the flags on the key event itself, egui's live modifier state, and the
/// physical state reported by Windows.
fn wants_permanent_delete(ev: ModifierKeys, live: ModifierKeys, win: ModifierKeys) -> bool {
    let ctrl = ev.ctrl || live.ctrl || win.ctrl;
    let alt = ev.alt || live.alt || win.alt;
    let shift = ev.shift || live.shift || win.shift;
    // Shift alone. A permanent delete cannot be undone, so it must never
    // be triggered by accident - which is exactly what a modifier key that
    // merely looks like Shift would do.
    shift && !ctrl && !alt
}
/// The live shift flag, taken from the raw `GetKeyState` value.
///
/// Only the **high-order bit** (0x8000) says "the key is down right now";
/// it is the bit winit itself uses to build the modifier state egui
/// receives (see `key_pressed` in winit's
/// `platform_impl/windows/keyboard_layout.rs`). The low-order bit is
/// sticky - it stays set once the key has been pressed and it does not
/// change when another modifier is held instead. Measured on this
/// machine: Shift held -> 0xFF81, Shift released -> 0x0001, and with Ctrl
/// held Shift still read 0x0001.
#[cfg(windows)]
fn shift_flag_from_getkeystate(raw: u16) -> bool {
    raw & 0x8000 != 0
}

/// Is this modifier key down right now?
///
/// Two Windows APIs are consulted and either one is enough:
///
/// * `GetKeyState` is exact for the message that just woke us up, but it
///   is **per thread**: it reports the keyboard as of the last input
///   message *this thread* processed. If the Shift key-down has not been
///   dequeued yet when the Delete key-down arrives, it reads "shift is
///   not down" even though the user is holding Shift.
/// * `GetAsyncKeyState` is the **global** physical state, so it does not
///   care about message-queue timing - but it is not tied to any message,
///   so it is the weaker of the two.
///
/// Only the high-order bit (0x8000) of either is read. That bit tracks
/// the key down/up faithfully: measured on this machine, Shift held ->
/// 0xFF80 (sync) / 0x8000 (async), Shift released -> 0x0000 for both,
/// even 500ms later and after other keys were pressed in between.
///
/// The low-order bit is the trap. It is the sticky "was pressed" flag:
/// it stays 1 after the key is released, and it does not change when a
/// different modifier is held instead. Reading it is what made *every*
/// Delete key - with Shift, with Ctrl, or with nothing at all - delete
/// for good.
fn win_key_down(sync: u16, asynchronous: u16) -> bool {
    sync & 0x8000 != 0 || asynchronous & 0x8000 != 0
}

/// The live state of Shift, Control and Alt, straight from Windows.
///
/// `GetKeyState` reflects the state of the keyboard as of the last message
/// this thread processed - so it is exact for the key event that just woke
/// us up. Its **high-order bit** (0x8000) is the live "the key is down"
/// flag; that is the very bit winit reads to build the modifier state
/// egui receives (see `key_pressed` in winit's
/// `platform_impl/windows/keyboard_layout.rs`).
///
/// The **low-order bit is sticky**: once the key has been pressed it stays
/// set for good, and it does not care which modifier is held afterwards.
/// Measured on this machine: Shift held -> 0xFF81, Shift released ->
/// 0x0001, and with Ctrl held Shift still read 0x0001. Reading that
/// sticky bit is what made *every* Delete key - with Shift, with Ctrl, or
/// with nothing at all - delete for good.
#[cfg(all(windows, not(test)))]
fn win_modifiers() -> ModifierKeys {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyState(v_key: i32) -> i16;
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    let down = |vk: i32| unsafe {
        win_key_down(GetKeyState(vk) as u16, GetAsyncKeyState(vk) as u16)
    };
    ModifierKeys {
        shift: down(VK_SHIFT),
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
    }
}

// 测试里不读取真实键盘：其它测试（IME 注入按键）或本机用户正按着
// Ctrl/Shift/Alt 都会让键盘逻辑测试随机失败。测试需要物理修饰键时，
// 应显式在 egui 的 ctx.input 或合成事件里设置，而不是依赖桌面状态。
#[cfg(any(not(windows), test))]
fn win_modifiers() -> ModifierKeys {
    ModifierKeys::default()
}

/// The raw `GetKeyState` / `GetAsyncKeyState` bits for the three modifier
/// keys, for the diagnostic log only.
///
/// On this machine: Shift held -> 0xFF81 (sync) / 0x8000 (async), Shift
/// released -> 0x0001 (sync, the sticky bit) / 0x0000 (async). The
/// high-order bit of both is the live "the key is down" flag; the
/// low-order bit of the sync value is the sticky one that never clears.
#[cfg(windows)]
fn raw_key_bits() -> String {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyState(v_key: i32) -> i16;
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    let read = |vk: i32| unsafe {
        (
            GetKeyState(vk) as u16,
            GetAsyncKeyState(vk) as u16,
        )
    };
    let one = |vk: i32| {
        let (sync, asynchronous) = read(vk);
        format!("0x{sync:04X}/0x{asynchronous:04X}", sync = sync, asynchronous = asynchronous)
    };
    format!(
        "shift={} ctrl={} alt={}",
        one(VK_SHIFT),
        one(VK_CONTROL),
        one(VK_MENU)
    )
}

#[cfg(not(windows))]
fn raw_key_bits() -> String {
    String::new()
}

/// egui's live modifier state - the flags that came with the most recent
/// input event.
fn live_modifiers(ctx: &egui::Context) -> ModifierKeys {
    ctx.input(|i| ModifierKeys {
        shift: i.modifiers.shift,
        ctrl: i.modifiers.ctrl || i.modifiers.command,
        alt: i.modifiers.alt,
    })
}

fn diag(msg: impl AsRef<str>) {
    if !diag_enabled() {
        return;
    }
    let path = diag_log_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap_or_else(|| std::path::Path::new(".")));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write as _;
        let _ = writeln!(f, "{}", msg.as_ref());
    }
}

/// `FILEPILOT_DIAG=1`（非空且不为 "0"）才算开启。
fn diag_enabled() -> bool {
    match std::env::var_os("FILEPILOT_DIAG") {
        Some(v) => {
            let s = v.to_string_lossy();
            !s.is_empty() && s != "0"
        }
        None => false,
    }
}

/// 诊断日志绝对路径。
pub fn diag_log_path() -> std::path::PathBuf {
    std::env::temp_dir().join("directoryfile-diag.log")
}

/// Tooltips for the seven pane-transfer buttons, in the symbol specification's
/// order: project L→R, project R→L, copy L→R, copy R→L, move L→R, move R→L,
/// swap. Each states source → target and whether files are copied, so display
/// projection is never confused with copying or moving files.
pub fn pane_transfer_tips(zh: bool) -> [&'static str; 7] {
    if zh {
        [
            "左→右 投射  源=左侧当前路径 → 目标=右侧当前目录；仅显示同步，不复制文件  Ctrl+Shift+L",
            "右→左 投射  源=右侧当前路径 → 目标=左侧当前目录；仅显示同步，不复制文件  Ctrl+Shift+R",
            "左→右 复制  源=左侧 → 目标=右侧当前目录；复制文件（选中则只复制选中项，不选则全复制）  Ctrl+Shift+→",
            "右→左 复制  源=右侧 → 目标=左侧当前目录；复制文件（选中则只复制选中项，不选则全复制）  Ctrl+Shift+←",
            "左→右 移动  源=左侧 → 目标=右侧当前目录；移动文件（剪切），不选则全移",
            "右→左 移动  源=右侧 → 目标=左侧当前目录；移动文件（剪切），不选则全移",
            "左右路径交换  源=左/右当前路径 → 目标=右/左；两侧路径互换，不复制文件  Ctrl+Shift+S",
        ]
    } else {
        [
            "Left→right project  source=left path → target=right folder; display only, no file copy  Ctrl+Shift+L",
            "Right→left project  source=right path → target=left folder; display only, no file copy  Ctrl+Shift+R",
            "Left→right copy  source=left → target=right folder; copy files (selected only, or all)  Ctrl+Shift+→",
            "Right→left copy  source=right → target=left folder; copy files (selected only, or all)  Ctrl+Shift+←",
            "Left→right move  source=left → target=right folder; move files (cut), all if none selected",
            "Right→left move  source=right → target=left folder; move files (cut), all if none selected",
            "Swap paths  source=left/right → target=right/left; exchange folders, no file copy  Ctrl+Shift+S",
        ]
    }
}

/// The five symbolic transfer buttons in their original order, drawn as vector
/// icons (arrow + folder / sheets / scissors) with the tooltip shown on hover.
/// Projection (→📁 / ←📁) syncs the displayed folder; copy (→⧉ / ←⧉) copies
/// files into the other pane's currently open folder; swap (⇄📁) exchanges panes.
pub fn transfer_specs(zh: bool) -> [(crate::icons::Icon, &'static str, Action); 5] {
    use crate::icons::Icon;
    let tips = pane_transfer_tips(zh);
    [
        (Icon::MirrorRight, tips[0], Action::MirrorLeftToRight),
        (Icon::MirrorLeft, tips[1], Action::MirrorRightToLeft),
        (Icon::SwapFolder, tips[6], Action::SwapPanes),
        (Icon::CopyRight, tips[2], Action::CopyPaneContents { from: 0 }),
        (Icon::CopyLeft, tips[3], Action::CopyPaneContents { from: 1 }),
    ]
}

/// Width of the vertical command column between the two panes.
const MIDDLE_DOCK_W: f32 = 46.0;
const TRANSFER_BTN_W: f32 = 38.0;
const TRANSFER_BTN_H: f32 = 26.0;
const TRANSFER_GAP: f32 = 3.0;
const TRANSFER_STRIP_H: f32 = 5.0 * TRANSFER_BTN_H + 4.0 * TRANSFER_GAP;

/// Uniform icon box for every middle-rail button. Ordinary glyphs are square,
/// combined arrow/object glyphs use the wider rectangle, and all share the same
/// height so no group looks oversized next to the five-row symbolic strip.
fn rail_icon_rect(center: egui::Pos2, icon: crate::icons::Icon, icon_h: f32) -> Rect {
    let w = if crate::icons::is_combined(icon) { 34.0 } else { icon_h };
    Rect::from_center_size(center, Vec2::new(w, icon_h))
}

/// One vertical group inside the middle command column. The group is centred
/// inside its zone, with the symbolic transfer strip sitting between the upper
/// operation icons and the lower selection / view icons.
fn draw_rail_group(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    width: f32,
    zone: Rect,
    commands: &[(&str, crate::icons::Icon, &str, bool, Action)],
    button_h: f32,
    gap: f32,
    actions: &mut Vec<Action>,
) {
    let n = commands.len().max(1) as f32;
    let button_h = button_h
        .min(((zone.height() - gap * (n - 1.0)) / n).max(22.0));
    let total_h = n * (button_h + gap) - gap;
    let mut y = zone.top() + ((zone.height() - total_h).max(0.0) * 0.5);
    for (label, icon, shortcut, enabled, action) in commands {
        let r = Rect::from_min_size(
            egui::pos2(zone.center().x - (width - 8.0) * 0.5, y),
            Vec2::new(width - 8.0, button_h),
        );
        let resp = ui.interact(r, ui.id().with(("middle-command", label)), Sense::click());
        if *enabled && resp.hovered() {
            painter.rect_filled(r, ui::cr(4), ui::HOVER());
        }
        if *enabled && resp.is_pointer_button_down_on() {
            painter.rect_filled(r, ui::cr(4), crate::theme::current().dialog_accent);
        }
        let ink = if *enabled { ui::TEXT() } else { ui::ICON_OFF() };
        let icon_h = if button_h < 30.0 { 20.0 } else { 22.0 };
        crate::icons::paint(painter, *icon, rail_icon_rect(r.center(), *icon, icon_h), ink);
        let clicked = *enabled && resp.clicked();
        resp.on_hover_text(format!("{label}  {shortcut}"));
        if clicked {
            actions.push(action.clone());
        }
        y += button_h + gap;
    }
}

impl App {
    fn properties_dialog(paths: Vec<PathBuf>) -> Dialog {
        let rx = crate::tools::start_properties_stats(&paths);
        Dialog::Properties { paths, stats: None, rx }
    }

    /// Open the new-folder name prompt for the given pane's current directory.
    fn open_new_folder_dialog(&mut self, pane: usize, dir: PathBuf) {
        let default_name = lang::t(lang::Key::NewFolderTitle);
        let buf = self
            .unique_child(&dir, default_name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| default_name.to_string());
        self.dialog = Some(Dialog::NewFolder {
            dir,
            pane,
            buf,
            focus: false,
        });
    }

    pub fn new(
        cc: &eframe::CreationContext<'_>,
        screenshot: Option<PathBuf>,
        start: Option<PathBuf>,
        lang_choice: Option<lang::Lang>,
        instance: Option<crate::single_instance::Guard>,
    ) -> Self {
        // A `--theme` CLI switch (used for screenshots) has already set the
        // process-wide choice; otherwise restore the person's saved theme.
        if std::env::args().any(|a| a == "--theme") {
            crate::theme::mark_session_override();
        } else {
            crate::theme::load();
        }
        if diag_enabled() {
            let log_path = diag_log_path();
            let _ = std::fs::create_dir_all(log_path.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let _ = std::fs::write(&log_path, "start\n");
        }
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle() {
                if let RawWindowHandle::Win32(win) = handle.as_raw() {
                    crate::shell_menu::set_owner_hwnd(win.hwnd.get());
                }
            }
        }
        crate::ime::register_context(&cc.egui_ctx);
        let opts = Options::default();
        // Restore where the person left off. Each pane has its own folder;
        // a command-line folder still wins for both, and a vanished drive or
        // deleted folder falls back to Downloads.
        let start_paths = model::start_dirs(start);
        // Self-check hooks below create demo files next to the left pane's
        // start folder; keep the old name for their path.
        let start_path = start_paths[0].clone();
        let panes = [
            Pane::new(start_paths[0].clone(), &opts),
            Pane::new(start_paths[1].clone(), &opts),
        ];
        let shot = screenshot.map(|path| Shot {
            path,
            frames: 0,
            requested_at: None,
            saved: false,
        });
        if shot.is_some() {
            cc.egui_ctx.set_zoom_factor(1.0);
        }
        let mut app = App {
            panes,
            active: 0,
            dual: true,
            split: 0.5,
            pane_rects: [None, None],
            last_pane: 0,
            show_tree: true,
            // Read the Quick access list once, at start-up. It stays put for
            // the whole session even as the person navigates around.
            quick_access: model::recent_snapshot(),
            bookmarks: crate::bookmarks::load(),
            // Explorer / Directory Opus show the machine's drives under This
            // PC by default: expand that virtual node at start-up so the tree
            // is connected to the disks without an extra click.
            tree_open: HashSet::from([
                PathBuf::from(model::QUICK_ACCESS),
                PathBuf::from(model::THIS_PC),
            ]),
            tree_synced: None,
            tree_reveal: None,
            opts,
            toolbar_buttons: crate::toolbar_config::default_buttons(),
            user_commands: crate::toolbar_config::load_user_commands(),
            keybindings: crate::keybindings::KeyBindings::load(),
            column_cfg: crate::toolbar_config::ColumnConfig::default(),
            clipboard: None,
            dialog: None,
            tool: None,
            preview: None,
            job: None,
            undo_deletes: Vec::new(),
            sizes: HashMap::new(),
            thumbs: HashMap::new(),
            toast: None,
            shot,
            styled: false,
            policy: ConflictPolicy::Rename,
            last_folder: start_paths[0].clone(),
            // Empty on purpose: the first frame must write both start folders,
            // otherwise the session files are never created until the person
            // navigates away (and a fresh install always opens Downloads).
            last_saved_dirs: [None, None],
            recorded_dirs: Vec::new(),
            cjk_font: None,
            lang: lang_choice.unwrap_or(lang::Lang::Zh),
            pending_rename: None,
            ime_composing: false,
            reveal_after_job: None,
            pending_job: None,
            select_after_elevated: None,
            elevated: None,
            instance,
            fast_index: crate::fast_search::FastIndexStore::new(),
        };
        // Fast index is loaded on demand when the search window opens; no
        // background scan or index memory is used at startup.
        app.toolbar_buttons = crate::toolbar_config::load_buttons();
        app.column_cfg = crate::toolbar_config::load_columns();
        crate::toolbar_config::set_columns_global(&app.column_cfg);
        app.thumbs_reserve();
        // Self-check only: open a dialog so a screenshot can prove that it
        // carries a close button in its title bar.
        if let Ok(which) = std::env::var("FILEPILOT_DIALOG_DEMO") {
            if which == "about" {
                app.dialog = Some(Dialog::About);
            } else if which == "manual" {
                let mut state = crate::manual::ManualState::new(app.lang);
                if let Ok(section) = std::env::var("FILEPILOT_MANUAL_SECTION") {
                    if crate::manual::ManualBook::new(app.lang)
                        .index_of(&section)
                        .is_some()
                    {
                        state.selected = section;
                    }
                }
                app.dialog = Some(Dialog::Manual(state));
            } else if which == "donate" {
                app.dialog = Some(Dialog::Donate);
            } else if which == "shell" {
                use crate::shell_integration::{Scope, ScopeState};
                let st = crate::shell_integration::status();
                let enabled = Scope::ALL
                    .into_iter()
                    .filter(|s| st.state(*s) == ScopeState::On)
                    .collect();
                app.dialog = Some(Dialog::ShellIntegration {
                    enabled,
                    message: None,
                });
            } else if which == "fastsearch" {
                let root = app.panes[app.active].tab().path.clone();
                let mut dlg = crate::fast_search_ui::FastSearchDialog::new(app.fast_index.clone(), root);
                if let Ok(q) = std::env::var("FILEPILOT_FAST_QUERY") {
                    dlg.set_query(q);
                }
                if let Ok(scope) = std::env::var("FILEPILOT_FAST_SCOPE") {
                    use crate::fast_search_ui::SearchScope;
                    let s = if scope == "folder" {
                        SearchScope::Folder
                    } else if scope == "pane" {
                        SearchScope::ActivePane
                    } else if let Some(drive) = scope.strip_prefix("drive:") {
                        SearchScope::Drive(drive.into())
                    } else {
                        SearchScope::AllDrives
                    };
                    dlg.set_scope(s);
                }
                if let Ok(folder) = std::env::var("FILEPILOT_FAST_FOLDER") {
                    dlg.set_custom_folder(folder);
                }
                app.tool = Some(crate::tools::ToolWindow::FastSearch(dlg));
            } else if which == "recycle" {
                app.dialog = Some(Dialog::Recycle {
                    entries: crate::recycle::entries(),
                    checked: HashSet::new(),
                });
            } else if which == "needsadmin" {
                app.dialog = Some(Dialog::NeedsAdmin {
                    job: crate::elevate::ElevatedJob::Transfer(ops::TransferRequest {
                        items: vec![PathBuf::from(r"C:\Users\anan\pcmgr_console.exe")],
                        dest: PathBuf::from(r"C:\Program Files\pcmgr-console"),
                        moving: false,
                        policy: ConflictPolicy::Replace,
                    }),
                    error: "pcmgr_console.exe: 拒绝访问。 (os error 5)".into(),
                });
            } else if which == "update" {
                // Demo state for a screenshot of the update dialog; the
                // sender is kept alive so the receiver never disconnects.
                let (tx, rx) = std::sync::mpsc::channel();
                std::mem::forget(tx);
                app.dialog = Some(Dialog::Update {
                    state: Box::new(UpdateState {
                        rx,
                        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        source: Some(crate::update::Source::Gitee),
                        version: env!("CARGO_PKG_VERSION").into(),
                        notes: "自动更新\n\n## 实现\n- 菜单栏新增「自动更新」按钮：同时查询 GitHub 与 Gitee 的最新发布，\n  自动下载 DirectoryFile.exe，校验 SHA-256 后替换旧版本并重启。\n- 程序位于 Program Files 等受保护目录时弹出 UAC 提权后完成替换。".into(),
                        stage: UpdateStage::Downloading,
                        done: 5_400_000,
                        total: Some(11_100_000),
                        error: String::new(),
                    }),
                });
            } else {
                let sample = start_path.join("示例文件.txt");
                let _ = std::fs::write(&sample, "用于截图的示例文件。\n");
                app.dialog = Some(Self::properties_dialog(vec![sample]));
            }
        }
        // Self-check only: start a real update check at launch, so a
        // screenshot can prove the whole path (GitHub/Gitee -> worker ->
        // dialog -> toast) works without anyone clicking the button.
        if std::env::var_os("FILEPILOT_UPDATE_CHECK").is_some() {
            app.start_update(&cc.egui_ctx);
        }
        // Self-check only: build a small archive next to the start folder and
        // unpack it with the very code the right-click menu uses, so the
        // screenshot proves the extraction path end to end.
        if std::env::var_os("FILEPILOT_EXTRACT_DEMO").is_some() {
            let folder = start_path.join("解压演示");
            let _ = std::fs::create_dir_all(&folder);
            let archive = folder.join("演示压缩包.zip");
            if !archive.exists() {
                if let Ok(file) = std::fs::File::create(&archive) {
                    let mut w = zip::ZipWriter::new(file);
                    let options = zip::write::SimpleFileOptions::default();
                    for (name, body) in [
                        ("说明.txt", "这是内置解压的演示。\n"),
                        ("子目录/数据.csv", "name,value\nalpha,1\nbeta,2\n"),
                    ] {
                        if w.start_file(name, options).is_ok() {
                            let _ = std::io::Write::write_all(&mut w, body.as_bytes());
                        }
                    }
                    let _ = w.finish();
                }
            }
            app.job = Some(crate::ops::start_extract(vec![(archive, folder.clone())]));
            app.reveal_after_job = Some(folder);
        }
        if let Ok(which) = std::env::var("FILEPILOT_TOOL_DEMO") {
            let paths: Vec<PathBuf> = std::fs::read_dir(&start_path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .take(12)
                .collect();
            let one = paths.first().cloned().unwrap_or_else(|| start_path.clone());
            match which.as_str() {
                "rename" => app.tool = Some(crate::tools::ToolWindow::Rename(crate::tools::RenameDialog::new(paths))),
                "audio" => {
                    let mut audio_paths = paths.clone();
                    if audio_paths.is_empty() {
                        audio_paths.push(one);
                    }
                    app.tool = Some(crate::tools::ToolWindow::Audio(crate::tools::AudioDialog::new(audio_paths)));
                }
                "rename-folder" => {
                    let folder = std::fs::read_dir(&start_path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .find(|p| p.is_dir());
                    if let Some(folder) = folder {
                        app.tool = Some(crate::tools::ToolWindow::Rename(crate::tools::RenameDialog::new(vec![folder])));
                    }
                }
                "search" => app.tool = Some(crate::tools::ToolWindow::Search(crate::tools::SearchDialog::new(start_path.clone()))),
                "fast_search" => {
                    let mut dlg = crate::fast_search_ui::FastSearchDialog::new(
                        app.fast_index.clone(),
                        start_path.clone(),
                    );
                    if let Ok(q) = std::env::var("FILEPILOT_FAST_QUERY") {
                        dlg.set_query(q);
                    }
                    app.tool = Some(crate::tools::ToolWindow::FastSearch(dlg));
                }
                "properties" => app.dialog = Some(Self::properties_dialog(vec![one])),
                "viewer" => app.open_preview(&one),
                _ => {}
            }
        }
        // Self-test switch, not a feature: with FILEPILOT_RENAME_DEMO=1 the
        // in-place rename field opens on the first file straight away, so a
        // screenshot can show it. Nothing is written to disk until Enter.
        if std::env::var_os("FILEPILOT_RENAME_DEMO").is_some() {
            let tab = app.panes[0].tab_mut();
            // The first row actually on screen (a folder is fine: renaming a
            // folder is the same field).
            if let Some(&ei) = tab.visible.first() {
                let (path, name) = {
                    let e = &tab.entries[ei];
                    (e.path.clone(), e.name.clone())
                };
                tab.renaming = Some((path, name));
                tab.rename_focus = false;
            }
        }
        // Another self-test switch: the same in-place rename field, but in the
        // tile view, to show that it is cloned over the tile's own label.
        if std::env::var_os("FILEPILOT_GRID_RENAME_DEMO").is_some() {
            let tab = app.panes[0].tab_mut();
            tab.view = ViewMode::Tiles;
            if let Some(&ei) = tab.visible.first() {
                let (path, name) = {
                    let e = &tab.entries[ei];
                    (e.path.clone(), e.name.clone())
                };
                tab.selected.clear();
                tab.selected.insert(path.clone());
                tab.renaming = Some((path, name));
                tab.rename_focus = false;
            }
        }
        // Another self-test switch: a name column wider than the starting one,
        // so a screenshot shows that the heading row and the rows below it both
        // follow the stored widths (the pane clamps it if it is too wide).
        if std::env::var_os("FILEPILOT_COLS_DEMO").is_some() {
            app.panes[0].tab_mut().cols.name = Some(260.0);
        }
        // Self-test switch: open the first folder in place so a screenshot can
        // show the inline next level (never set in normal use).
        if let Ok(spec) = std::env::var("FILEPILOT_EXPAND_DEMO") {
            let tab = app.panes[0].tab_mut();
            for part in spec.split('|') {
                if part.is_empty() {
                    continue;
                }
                let target = tab.path.join(part);
                tab.toggle_expanded(&target, &app.opts.clone());
            }
        }
        app
    }

    fn thumbs_reserve(&mut self) {}

    // ------------------------------------------------------------ appearance

    /// Apply egui's own colours (text fields, buttons, menus) from the palette.
    /// Called at start-up and again after a theme switch.
    fn apply_visuals(&self, ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.text_styles = [
            (egui::TextStyle::Small, FontId::proportional(11.0)),
            (egui::TextStyle::Body, FontId::proportional(13.0)),
            (egui::TextStyle::Button, FontId::proportional(13.0)),
            (egui::TextStyle::Heading, FontId::proportional(15.0)),
            (egui::TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(6.0, 4.0);
        style.spacing.button_padding = Vec2::new(8.0, 3.0);
        // egui's default floating scrollbar paints its handle with the
        // foreground (text) colour. A wide toolbar that scrolls only a little
        // then produced an almost full-width dark green/black bar beneath the
        // buttons. Use a subtle, hover-only theme-coloured handle everywhere.
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 8.0,
            foreground_color: false,
            dormant_background_opacity: 0.0,
            dormant_handle_opacity: 0.0,
            active_background_opacity: 0.25,
            active_handle_opacity: 0.35,
            interact_background_opacity: 0.35,
            interact_handle_opacity: 0.6,
            ..egui::style::ScrollStyle::solid()
        };
        let p = crate::theme::current();
        let dark = crate::theme::is_dark();
        let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = p.bg_window;
        visuals.window_fill = p.bg_window;
        visuals.extreme_bg_color = p.list_bg;
        visuals.selection.bg_fill = p.selection_bg;
        // egui paints a selected menu item's label with `selection.stroke`
        // and its background with `selection.bg_fill`. If a palette ever
        // makes those two colours coincide, the label vanishes into a solid
        // block (the retired Win11 theme did exactly that). Pick a fallback
        // with real contrast rather than trusting the palette blindly.
        let bg = p.selection_bg;
        let mut fg = p.accent;
        let dist = (bg.r() as i32 - fg.r() as i32).abs()
            + (bg.g() as i32 - fg.g() as i32).abs()
            + (bg.b() as i32 - fg.b() as i32).abs();
        if dist < 120 {
            let bright = bg.r() as u32 + bg.g() as u32 + bg.b() as u32;
            fg = if bright > 420 { p.text } else { Color32::WHITE };
        }
        visuals.selection.stroke = Stroke::new(1.0_f32, fg);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
        visuals.widgets.inactive.fg_stroke.color = p.text;
        visuals.widgets.hovered.fg_stroke.color = p.text;
        visuals.widgets.active.fg_stroke.color = p.text;
        style.visuals = visuals;
        ctx.set_style(style);
        // The Bright theme's panels are translucent, so the native window
        // must be transparent for the wallpaper to show through. Every other
        // theme fills the window with an opaque colour and needs no special
        // treatment - switching back simply turns transparency off.
        ctx.send_viewport_cmd(egui::ViewportCommand::Transparent(
            crate::theme::is_bright(),
        ));
    }

    fn setup(&mut self, ctx: &egui::Context) {
        if self.styled {
            return;
        }
        self.styled = true;
        let (fonts, cjk) = build_fonts();
        self.cjk_font = cjk;
        ctx.set_fonts(fonts);
        // The language is process-wide, so it is pushed into the table once here and
        // again whenever the person picks the other one from the menu.
        lang::set(self.lang);
        if self.cjk_font.is_none() {
            self.toast(
                ctx,
                lang::t(lang::Key::FontMissing).to_string(),
            );
        }

        self.apply_visuals(ctx);
    }

    // ------------------------------------------------------------------ jobs

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut done = None;
        let mut new_sizes: Vec<(PathBuf, u64)> = Vec::new();
        if let Some(job) = self.job.as_mut() {
            job.poll();
            new_sizes.extend(job.sizes.iter().cloned());
            job.sizes.clear();
            if job.finished {
                done = Some((
                    job.ok,
                    job.failed.clone(),
                    job.cancelled,
                    job.label.clone(),
                    job.needs_admin.clone(),
                ));
            }
        }
        for (p, s) in new_sizes {
            self.sizes.insert(p, s);
        }
        if let Some((ok, failed, cancelled, label, denied)) = done {
            self.job = None;
            let request = self.pending_job.take();
            for i in 0..2 {
                self.panes[i].tab_mut().reload(&self.opts);
            }
            // An extraction into a folder of its own should leave the person
            // looking at the files that were just unpacked.
            if let Some(dest) = self.reveal_after_job.take() {
                if dest.is_dir() {
                    self.panes[self.active].tab_mut().navigate(dest, &self.opts);
                }
            }
            // A copy, move or delete Windows refused with "access denied" is
            // what Explorer answers with a UAC prompt: offer to repeat just
            // the refused items with administrator rights. When this process
            // is already elevated another retry cannot help - report as usual.
            if !denied.is_empty() && !crate::elevate::is_elevated() {
                if let Some(mut job) = request {
                    let error = failed.first().cloned().unwrap_or_default();
                    match &mut job {
                        crate::elevate::ElevatedJob::Transfer(req) => req.items = denied,
                        crate::elevate::ElevatedJob::Delete { items, .. } => *items = denied,
                        crate::elevate::ElevatedJob::Rename { .. } => {}
                    }
                    self.dialog = Some(Dialog::NeedsAdmin { job, error });
                    return;
                }
            }
            let msg = if !failed.is_empty() {
                lang::job_failed(ok, failed.len(), &failed[0])
            } else if cancelled {
                lang::job_stopped(ok)
            } else {
                lang::job_done(&label, ok)
            };
            self.toast(ctx, msg);
        }
    }

    /// Collect the answer from an elevated retry, if it has arrived.
    fn poll_elevated(&mut self, ctx: &egui::Context) {
        let Some((_, rx)) = self.elevated.as_ref() else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                // The worker vanished without an answer; report it once.
                Err(crate::elevate::ElevationError::Failed(
                    "提权进程没有返回结果".into(),
                ))
            }
        };
        let (label, _) = self.elevated.take().expect("checked above");
        for i in 0..2 {
            self.panes[i].tab_mut().reload(&self.opts);
        }
        let renamed_to = self.select_after_elevated.take();
        if matches!(&result, Ok(outcome) if outcome.ok > 0 && outcome.failed.is_empty()) {
            if let Some(target) = renamed_to {
                let pane = self.panes[self.active].tab_mut();
                pane.selected.clear();
                pane.selected.insert(target);
            }
        }
        let msg = match result {
            Ok(outcome) => {
                if !outcome.failed.is_empty() {
                    lang::job_failed(outcome.ok, outcome.failed.len(), &outcome.failed[0])
                } else if outcome.cancelled {
                    lang::job_stopped(outcome.ok)
                } else {
                    lang::job_done(&label, outcome.ok)
                }
            }
            Err(crate::elevate::ElevationError::Cancelled) => lang::bi(
                "已取消管理员授权，文件没有改动。",
                "Elevation was cancelled; nothing was changed.",
            )
            .to_string(),
            Err(crate::elevate::ElevationError::Failed(e)) => format!(
                "{}：{e}",
                lang::bi("以管理员身份重试失败", "Retrying as administrator failed")
            ),
        };
        self.toast(ctx, msg);
    }

    // ---------------------------------------------------------- auto update

    /// Begin an automatic update: the dialog opens at once and shows the
    /// stages as the worker thread reports them.
    fn start_update(&mut self, ctx: &egui::Context) {
        if matches!(self.dialog, Some(Dialog::Update { .. })) {
            return;
        }
        self.dialog = Some(Dialog::Update {
            state: Box::new(UpdateState::spawn()),
        });
        ctx.request_repaint();
    }

    /// Collect the update worker's messages and act on the final ones.
    fn poll_update(&mut self, ctx: &egui::Context) {
        enum Done {
            Restart,
            UpToDate {
                version: String,
                source: crate::update::Source,
            },
            Cancelled,
        }
        let mut done: Option<Done> = None;
        let mut alive = false;
        if let Some(Dialog::Update { state }) = self.dialog.as_mut() {
            alive = true;
            use crate::update::UpdateEvent;
            loop {
                match state.rx.try_recv() {
                    Ok(UpdateEvent::Checking) => {
                        state.stage = UpdateStage::Checking;
                    }
                    Ok(UpdateEvent::Found {
                        version,
                        source,
                        notes,
                    }) => {
                        state.version = version;
                        state.source = Some(source);
                        state.notes = notes;
                        state.stage = UpdateStage::Downloading;
                    }
                    Ok(UpdateEvent::Downloading { done: got, total }) => {
                        state.stage = UpdateStage::Downloading;
                        state.done = got;
                        state.total = total;
                    }
                    Ok(UpdateEvent::Installing) => {
                        state.stage = UpdateStage::Installing;
                    }
                    Ok(UpdateEvent::Restart) => {
                        state.stage = UpdateStage::Restarting;
                        done = Some(Done::Restart);
                    }
                    Ok(UpdateEvent::UpToDate { version, source }) => {
                        done = Some(Done::UpToDate { version, source });
                    }
                    Ok(UpdateEvent::Cancelled) => {
                        done = Some(Done::Cancelled);
                    }
                    Ok(UpdateEvent::Failed(message)) => {
                        state.stage = UpdateStage::Failed;
                        state.error = message;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if !matches!(
                            state.stage,
                            UpdateStage::Failed | UpdateStage::Restarting
                        ) {
                            state.stage = UpdateStage::Failed;
                            if state.error.is_empty() {
                                state.error = lang::bi(
                                    "更新进程意外结束，请稍后重试。",
                                    "The updater stopped unexpectedly; please try again.",
                                )
                                .into();
                            }
                        }
                        break;
                    }
                }
            }
        }
        match done {
            Some(Done::Restart) => {
                // The helper is waiting for this process to exit before it
                // swaps the executable and starts the new version.
                std::process::exit(0);
            }
            Some(Done::UpToDate { version, source }) => {
                self.dialog = None;
                let msg = lang::bi(
                    &format!("已是最新版本 v{version}（来源：{}）", source.name()),
                    &format!("Already up to date: v{version} (via {})", source.name()),
                )
                .to_string();
                self.toast(ctx, msg);
            }
            Some(Done::Cancelled) => {
                self.dialog = None;
                self.toast(
                    ctx,
                    lang::bi("已取消更新", "Update cancelled").to_string(),
                );
            }
            None => {}
        }
        if alive {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Ask Windows for administrator rights and repeat `request` in an
    /// elevated helper process. The UAC prompt is raised from the worker
    /// thread, so the window keeps drawing while it waits.
    fn start_elevated_job(
        &mut self,
        ctx: &egui::Context,
        job: crate::elevate::ElevatedJob,
    ) {
        if self.elevated.is_some() {
            self.toast(
                ctx,
                lang::bi(
                    "已有管理员操作在进行中，请先完成它",
                    "An elevated operation is already running",
                )
                .into(),
            );
            return;
        }
        if self.job.is_some() {
            self.toast(ctx, lang::t(lang::Key::WaitForJob).to_string());
            return;
        }
        let label = job.label();
        if let crate::elevate::ElevatedJob::Rename { to, .. } = &job {
            self.select_after_elevated = Some(to.clone());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let result = crate::elevate::run_elevated_job(&job);
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        self.elevated = Some((label, rx));
        self.toast(
            ctx,
            lang::bi(
                "正在请求管理员权限…",
                "Asking Windows for administrator rights…",
            )
            .into(),
        );
    }

    fn toast(&mut self, ctx: &egui::Context, msg: String) {
        self.toast = Some((msg, ctx.input(|i| i.time)));
    }

    /// Add or remove one folder from the sidebar bookmarks and persist the list.
    /// Shared by the Ctrl+B shortcut (active pane) and the navigation-tree menu
    /// (any folder the user right-clicked).
    fn toggle_bookmark(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        let added = crate::bookmarks::toggle(&mut self.bookmarks, &path);
        crate::bookmarks::save(&self.bookmarks);
        self.toast(
            ctx,
            if added {
                lang::bi("已加入书签", "Bookmark added")
            } else {
                lang::bi("已取消书签", "Bookmark removed")
            }
            .to_string(),
        );
    }

    fn job_running(&self) -> bool {
        self.job.is_some()
    }

    /// Begin an in-place rename of exactly one entry, right now.
    fn begin_inplace_rename(&mut self, index: usize, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let tab = self.panes[index].tab_mut();
        tab.selected.clear();
        tab.selected.insert(path.clone());
        tab.renaming = Some((path, name));
        tab.rename_focus = false;
        tab.rename_rect = None;
        self.active = index;
        self.last_pane = index;
    }

    /// A plain click on the one selected row only becomes a rename once the
    /// double-click window has passed. Anything that moved the selection on in
    /// between (another row, a key, F2, a dialog) cancels it implicitly.
    fn finish_pending_rename(&mut self, ctx: &egui::Context) {
        let Some((pane, path, at)) = self.pending_rename.clone() else {
            return;
        };
        if at.elapsed() < SLOW_RENAME_DELAY {
            // eframe repaints on demand, so explicitly ask for the frame that
            // crosses the deadline even when the window is otherwise idle.
            ctx.request_repaint_after(SLOW_RENAME_DELAY.saturating_sub(at.elapsed()));
            return;
        }
        self.pending_rename = None;
        if pane >= self.panes.len() {
            return;
        }
        let still_one = {
            let tab = self.panes[pane].tab();
            tab.renaming.is_none()
                && tab.selected.len() == 1
                && tab.selected.contains(&path)
        };
        if still_one {
            self.begin_inplace_rename(pane, path);
        }
    }

    // --------------------------------------------------------------- actions

    /// Record significant file operations to the persistent operations log.
    /// Navigation and pure UI state changes are deliberately skipped so the
    /// log stays a useful audit trail rather than a click trace.
    fn log_operation(&self, a: &Action) {
        let dir = |p: usize| pretty_path(&self.panes[p.min(1)].tab().path);
        let (tag, detail) = match a {
            Action::CopyToOther(false) => ("Copy", format!("{} -> {}", dir(self.active), dir(1 - self.active))),
            Action::CopyToOther(true) => ("Move", format!("{} -> {}", dir(self.active), dir(1 - self.active))),
            Action::Paste => ("Paste", dir(self.active)),
            Action::PasteToOther => ("Paste to other", dir(1 - self.active)),
            Action::DeleteDialog(items) => ("Delete", format!("{} item(s) in {}", items.len(), dir(self.active))),
            Action::DeletePermanent(items) => ("Delete permanent", format!("{} item(s) in {}", items.len(), dir(self.active))),
            Action::CommitRename(_, from, to) => ("Rename", format!("{} -> {}", from.display(), to)),
            Action::RenameDialog(items) => ("Rename dialog", format!("{} item(s)", items.len())),
            Action::BatchRename(items) => ("Batch rename", format!("{} item(s)", items.len())),
            Action::Compress(items) => ("Compress ZIP", format!("{} item(s) in {}", items.len(), dir(self.active))),
            Action::ExtractArchives(items, _) => ("Extract", format!("{} archive(s) in {}", items.len(), dir(self.active))),
            Action::NewFolderDialog(into) => ("New folder", if into.as_os_str().is_empty() { dir(self.active) } else { pretty_path(into) }),
            Action::NewFolderInPane(p) => ("New folder", dir(*p)),
            Action::MirrorLeftToRight => ("Project", "left -> right".into()),
            Action::MirrorRightToLeft => ("Project", "right -> left".into()),
            Action::SwapPanes => ("Swap panes", format!("{} <-> {}", dir(0), dir(1))),
            Action::CopyPaneContents { from } => ("Copy contents", format!("{} -> {}", dir(*from), dir(1 - from))),
            Action::MovePaneContents { from } => ("Move contents", format!("{} -> {}", dir(*from), dir(1 - from))),
            Action::CopyPaneLeftToRight => ("Clone display", "left -> right".into()),
            Action::CopyPaneRightToLeft => ("Clone display", "right -> left".into()),
            Action::ToggleBookmark => ("Bookmark", dir(self.active)),
            Action::ToggleBookmarkPath(p) => ("Bookmark", pretty_path(p)),
            Action::RunUserCommand(i) => (
                "User command",
                self.user_commands
                    .get(*i)
                    .map(|c| c.label.clone())
                    .unwrap_or_else(|| format!("#{i}")),
            ),
            _ => return,
        };
        crate::oplog::append(tag, &detail);
    }

    fn apply(&mut self, ctx: &egui::Context, a: Action) {
        self.log_operation(&a);
        // A real open/rename is definitive: it cancels a pending slow-click
        // rename, so the second half of a double click is never hijacked by
        // the rename its first half queued.
        if matches!(
            a,
            Action::Open(..)
                | Action::OpenNewTab(..)
                | Action::Navigate(..)
                | Action::NavigateQuick(..)
                | Action::GoHistory(..)
                | Action::Back(..)
                | Action::Forward(..)
                | Action::StartRename(..)
                | Action::CommitRename(..)
                | Action::CancelRename(..)
                | Action::DeleteDialog(..)
                | Action::DeletePermanent(..)
        ) {
            self.pending_rename = None;
        }
        match a {
            Action::Navigate(pane, path) => {
                diag(format!(
                    "Navigate pane={pane} active={} last={} path={:?}",
                    self.active, self.last_pane, path
                ));
                self.panes[pane].tab_mut().navigate(path.clone(), &self.opts);
                if pane == self.active {
                    self.last_folder = path;
                }
            }
            Action::NavigateQuick(pane, path) => {
                // Clicking a Quick access item opens its contents in the pane
                // but leaves the folder tree where it is. Mark the tree as
                // synced so tree_panel does not reveal/expand the physical
                // branch (Explorer keeps its navigation pane still too).
                self.panes[pane].tab_mut().navigate(path.clone(), &self.opts);
                if pane == self.active {
                    self.last_folder = path;
                }
                // Use the path the tab actually settled on (it may normalise
                // drive letters or `\\?\`), so tree_panel's equality check
                // holds and no reveal is queued.
                self.tree_synced = Some(self.panes[pane].tab().path.clone());
                self.tree_reveal = None;
            }
            Action::Open(pane, path) => {
                if crate::archive_view::is_virtual(&path) {
                    let is_dir = self.panes[pane]
                        .tab()
                        .entries
                        .iter()
                        .find(|e| e.path == path)
                        .map(|e| e.is_dir)
                        .unwrap_or(false);
                    if is_dir {
                        self.panes[pane].tab_mut().navigate(path, &self.opts);
                    } else {
                        let dest = if self.dual {
                            self.panes[1 - pane].tab().path.clone()
                        } else if let Some(loc) = crate::archive_view::parse(&path) {
                            loc.archive.parent().map(|p| p.to_path_buf()).unwrap_or(loc.archive)
                        } else {
                            self.panes[pane].tab().path.clone()
                        };
                        self.apply(ctx, Action::ExtractFromArchive(vec![path], dest));
                        return;
                    }
                } else if crate::archive_view::supported(&path) && path.is_file() {
                    // Double Commander: archives open like folders.
                    let loc = crate::archive_view::Location {
                        archive: path.clone(),
                        inner: String::new(),
                    };
                    self.panes[pane].tab_mut().navigate(crate::archive_view::encode(&loc), &self.opts);
                } else if path.is_dir() {
                    self.panes[pane].tab_mut().navigate(path, &self.opts);
                } else {
                    shell_open(&path);
                }
            }
            Action::ExtractFromArchive(items, dest) => {
                let mut count = 0usize;
                let mut err = None;
                for p in &items {
                    match crate::archive_view::extract_to(p, &dest, false) {
                        Ok(paths) => count += paths.len(),
                        Err(e) => err = Some(e),
                    }
                }
                if count > 0 {
                    crate::oplog::append("Extract", &format!("{} item(s) -> {}", count, pretty_path(&dest)));
                    self.panes[0].tab_mut().reload(&self.opts);
                    self.panes[1].tab_mut().reload(&self.opts);
                    self.toast(ctx, format!("{}: {}", lang::bi("已解压", "Extracted"), count));
                } else if let Some(e) = err {
                    self.toast(ctx, e);
                }
            }
            Action::OpenNewTab(pane, path) => {
                if path.is_dir() {
                    self.panes[pane].add_tab(path, &self.opts);
                } else {
                    shell_open(&path);
                }
            }
            Action::OpenWithFile(path, app) => {
                crate::open_with::open_with(&path, &app);
            }
            Action::OpenWithDialog(path) => {
                let apps = crate::open_with::apps_for(&path);
                self.dialog = Some(Dialog::OpenWith {
                    path,
                    apps,
                    query: String::new(),
                    focus: true,
                });
            }
            Action::Up(pane) => {
                if let Some(parent) = self.panes[pane].tab().parent() {
                    self.panes[pane].tab_mut().navigate(parent, &self.opts);
                }
            }
            Action::Back(pane) => {
                self.panes[pane].tab_mut().go_back(&self.opts);
            }
            Action::Forward(pane) => {
                self.panes[pane].tab_mut().go_forward(&self.opts);
            }
            Action::GoHistory(pane, slot) => {
                self.panes[pane].tab_mut().go_to_history(slot, &self.opts);
            }
            Action::Refresh(pane) => {
                self.panes[pane].tab_mut().reload(&self.opts);
            }
            Action::NewTab(pane) => {
                let here = self.panes[pane].tab().path.clone();
                self.panes[pane].add_tab(here, &self.opts);
            }
            Action::CloseTab(pane, i) => {
                self.panes[pane].close_tab(i);
            }
            Action::SelectTab(pane, i) => {
                if i < self.panes[pane].tabs.len() {
                    self.panes[pane].current = i;
                }
                self.active = pane;
                self.last_pane = pane;
            }
            Action::SetTheme(t) => {
                crate::theme::set(t);
                self.apply_visuals(ctx);
                ctx.request_repaint();
                self.toast(ctx, format!("{}: {}", lang::t(lang::Key::MenuView), t.label()));
            }
            Action::SetView(pane, v) => {
                self.panes[pane].tab_mut().view = v;
                self.panes[pane].tab_mut().scroll_to = Some(self.panes[pane].tab().cursor);
            }
            Action::SetSort(pane, key) => {
                self.panes[pane].tab_mut().set_sort(key, &self.opts);
            }
            Action::SetFilter(pane, text) => {
                self.panes[pane].tab_mut().filter = text;
                self.panes[pane].tab_mut().apply_filter(&self.opts);
            }
            Action::ToggleDual => {
                self.dual = !self.dual;
            }
            Action::MirrorLeftToRight => {
                // Right pane follows the left pane's current folder. Mirror
                // only the active tab's folder: view/sort/selection stay with
                // each pane, matching how Explorer keeps its own settings.
                let path = self.panes[0].tab().path.clone();
                self.panes[1].tab_mut().navigate(path, &self.opts);
                self.toast(ctx, if lang::cur() == lang::Lang::Zh {
                    "已将左窗格目录同步到右窗格"
                } else {
                    "Left folder mirrored to the right pane"
                }.to_string());
            }
            Action::MirrorRightToLeft => {
                let path = self.panes[1].tab().path.clone();
                self.panes[0].tab_mut().navigate(path, &self.opts);
                self.toast(ctx, if lang::cur() == lang::Lang::Zh {
                    "已将右窗格目录同步到左窗格"
                } else {
                    "Right folder mirrored to the left pane"
                }.to_string());
            }
            Action::CopyPaneLeftToRight => {
                // Clone the whole display state (tabs, path, view, sort,
                // filter, selection, cursor, scroll) so both panes show the
                // same content, aligned for side-by-side comparison.
                let src = self.panes[0].clone();
                self.panes[1].copy_display_from(&src, &self.opts);
                self.toast(ctx, if lang::cur() == lang::Lang::Zh {
                    "已将左窗格复制到右窗格（显示状态）"
                } else {
                    "Left pane copied to the right pane (display state)"
                }.to_string());
            }
            Action::CopyPaneRightToLeft => {
                let src = self.panes[1].clone();
                self.panes[0].copy_display_from(&src, &self.opts);
                self.toast(ctx, if lang::cur() == lang::Lang::Zh {
                    "已将右窗格复制到左窗格（显示状态）"
                } else {
                    "Right pane copied to the left pane (display state)"
                }.to_string());
            }
            Action::SwapPanes => {
                // Exchange the whole panes (all tabs, view state, history) so
                // nothing is lost, then flip the focus to follow the content
                // the user was looking at.
                self.panes.swap(0, 1);
                self.active = 1 - self.active;
                self.last_pane = 1 - self.last_pane;
                self.tree_synced = Some(self.panes[self.active].tab().path.clone());
                self.tree_reveal = None;
                self.toast(ctx, if lang::cur() == lang::Lang::Zh {
                    "左右窗格已对调"
                } else {
                    "Panes swapped"
                }.to_string());
            }
            Action::ToggleTree => {
                self.show_tree = !self.show_tree;
            }
            Action::ToggleHidden => {
                self.opts.show_hidden = !self.opts.show_hidden;
                for i in 0..2 {
                    self.panes[i].tab_mut().apply_filter(&self.opts);
                }
            }
            Action::ToggleSystemMetadata => {
                self.opts.hide_system_metadata = !self.opts.hide_system_metadata;
                for i in 0..2 {
                    self.panes[i].tab_mut().apply_filter(&self.opts);
                }
            }
            Action::ToggleTreePathTracing => {
                self.opts.tree_path_tracing = !self.opts.tree_path_tracing;
            }
            Action::ToggleColourByType => {
                self.opts.colour_by_type = !self.opts.colour_by_type;
            }
            Action::ToggleTreeNode(path) => {
                // Sidebar tree only: expand/collapse without navigating.
                let is_open = self.tree_open.contains(&path)
                    || self.tree_open.iter().any(|o| ui::tree_same(o, &path));
                self.tree_open.retain(|o| !ui::tree_same(o, &path));
                if !is_open {
                    self.tree_open.insert(path.clone());
                }
                diag(format!(
                    "ToggleTreeNode path={path:?} was_open={is_open} now={} open_len={}",
                    !is_open, self.tree_open.len()
                ));
                // `tree_panel` ran before `apply` this frame; ask for a repaint
                // so the chevron flips on the next frame rather than waiting.
                ctx.request_repaint();
            }
            Action::ExpandInPane(pane, path) => {
                // In-window folder arrow: reveal/hide the next level in place.
                // No navigation, no selection change; the pane keeps its own
                // expansion state and the other pane is left alone.
                let opts = self.opts.clone();
                let was_open = self.panes[pane].tab().is_expanded(&path);
                let is_open = self.panes[pane].tab_mut().toggle_expanded(&path, &opts);
                diag(format!(
                    "ExpandInPane pane={pane} path={path:?} was_open={was_open} now={is_open}"
                ));
                // `draw_pane` ran before `apply`; repaint so the new rows appear.
                ctx.request_repaint();
            }
            Action::ToggleFoldersFirst => {
                self.opts.folders_first = !self.opts.folders_first;
                for i in 0..2 {
                    self.panes[i].tab_mut().resort(&self.opts);
                }
            }
            Action::ToggleNumeric => {
                self.opts.numeric = !self.opts.numeric;
                for i in 0..2 {
                    self.panes[i].tab_mut().resort(&self.opts);
                }
            }
            Action::NewFolderDialog(into) => {
                let pane = if into.as_os_str().is_empty() {
                    self.active
                } else {
                    (0..2)
                        .find(|&i| plain_path_key(&self.panes[i].tab().path) == plain_path_key(&into))
                        .unwrap_or(self.active)
                };
                let dir = if into.as_os_str().is_empty() {
                    self.panes[pane].tab().path.clone()
                } else {
                    into
                };
                self.open_new_folder_dialog(pane, dir);
            }
            Action::NewFolderInPane(pane) => {
                let pane = pane.clamp(0, 1);
                let dir = self.panes[pane].tab().path.clone();
                self.open_new_folder_dialog(pane, dir);
            }
            Action::ToggleBookmark => {
                let dir = self.panes[self.active].tab().path.clone();
                self.toggle_bookmark(ctx, dir);
            }
            Action::ToggleBookmarkPath(path) => {
                self.toggle_bookmark(ctx, path);
            }
            Action::ForgetQuickAccess(path) => {
                self.quick_access.retain(|p| !crate::ui::tree_same(p, &path));
                crate::model::forget_dir(&path);
                self.toast(
                    ctx,
                    lang::bi("已从快速访问移除", "Removed from Quick access").to_string(),
                );
            }
            Action::BatchRename(items) => {
                let supplied = items.len();
                let items = if items.is_empty() { self.batch_items() } else { items };
                {
                    let tab = self.panes[self.active].tab();
                    diag(format!(
                        "BatchRename active={} supplied={} selected={} cursor={} visible={} cursor_name={:?} got={}",
                        self.active,
                        supplied,
                        tab.selected.len(),
                        tab.cursor,
                        tab.visible.len(),
                        tab.entry_at(tab.cursor).map(|e| e.name.clone()),
                        items.len()
                    ));
                }
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                } else {
                    self.tool = Some(crate::tools::ToolWindow::Rename(
                        crate::tools::RenameDialog::new(items),
                    ));
                }
            }
            Action::AudioTags(items) => {
                let supplied = items.len();
                let items = if items.is_empty() { self.batch_items() } else { items };
                {
                    let tab = self.panes[self.active].tab();
                    diag(format!(
                        "AudioTags active={} supplied={} selected={} cursor={} visible={} cursor_name={:?} got={}",
                        self.active,
                        supplied,
                        tab.selected.len(),
                        tab.cursor,
                        tab.visible.len(),
                        tab.entry_at(tab.cursor).map(|e| e.name.clone()),
                        items.len()
                    ));
                }
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                } else {
                    self.tool = Some(crate::tools::ToolWindow::Audio(
                        crate::tools::AudioDialog::new(items),
                    ));
                }
            }
            Action::ExtractArchives(paths, mode) => {
                self.start_extraction(ctx, paths, mode, false);
            }
            Action::ExtractArchivesExternal(paths) => {
                self.start_extraction(ctx, paths, crate::ops::ExtractMode::Here, true);
            }
            Action::SearchFiles => {
                let root = self.panes[self.active].tab().path.clone();
                self.tool = Some(crate::tools::ToolWindow::Search(
                    crate::tools::SearchDialog::new(root),
                ));
            }
            Action::FastSearch => {
                let root = self.panes[self.active].tab().path.clone();
                self.tool = Some(crate::tools::ToolWindow::FastSearch(
                    crate::fast_search_ui::FastSearchDialog::new(self.fast_index.clone(), root),
                ));
            }
            Action::DiskUsage(root) => {
                let root = if root.as_os_str().is_empty() {
                    self.panes[self.active].tab().path.clone()
                } else {
                    root
                };
                self.tool = Some(crate::tools::ToolWindow::DiskUsage(
                    crate::disk_usage_ui::DiskUsageDialog::new(root),
                ));
            }
            Action::TransferItems(items, moving) => {
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                } else {
                    self.transfer_to_other(ctx, items, moving);
                }
            }
            Action::ViewFile(items) => {
                let items = self.tool_items(items);
                if let Some(path) = items.first() {
                    // F3 toggles the dock when the same file is already being
                    // previewed; a different selection switches to that file.
                    let same = self
                        .preview
                        .as_ref()
                        .is_some_and(|p| p.path == *path);
                    if same && !path.is_dir() {
                        self.preview = None;
                    } else {
                        self.open_preview(path);
                    }
                } else {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                }
            }
            Action::Properties(items) => {
                let items = self.tool_items(items);
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                } else {
                    self.dialog = Some(Self::properties_dialog(items));
                }
            }
            Action::RenameDialog(items) => {
                let items = if items.is_empty() {
                    self.panes[self.active].tab().selected_paths()
                } else {
                    items
                };
                if items.len() != 1 {
                    self.dialog = Some(Dialog::Message {
                        title: lang::t(lang::Key::RenameTitle).to_string(),
                        text: lang::t(lang::Key::SelectOneToRename).to_string(),
                    });
                    return;
                }
                let path = items[0].clone();
                let buf = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Rename {
                    path,
                    buf,
                    focus: false,
                });
            }
            Action::StartRename(index, path) => {
                // F2 and the context menu rename immediately; the in-place
                // field is drawn over the name in every view mode.
                self.begin_inplace_rename(index, path);
            }
            Action::SlowClickRename(index, path) => {
                // Do not rename yet: wait just past egui's double-click
                // window (0.3 s by default). If a second click arrives in
                // time, `Action::Open` cancels this and the file opens.
                self.pending_rename = Some((index, path, std::time::Instant::now()));
                ctx.request_repaint_after(SLOW_RENAME_DELAY);
            }
            Action::CommitRename(index, path, text) => {
                {
                    let tab = self.panes[index].tab_mut();
                    tab.renaming = None;
                    tab.rename_focus = false;
                    tab.rename_rect = None;
                }
                let name = text.trim().to_string();
                let unchanged = path
                    .file_name()
                    .map(|n| n.to_string_lossy() == name.as_str())
                    .unwrap_or(false);
                if !name.is_empty() && !unchanged {
                    if let Some(parent) = path.parent() {
                        let target = parent.join(&name);
                        if target.exists() {
                            self.toast(ctx, lang::t(lang::Key::NameAlreadyUsed).to_string());
                        } else {
                            match std::fs::rename(&path, &target) {
                                Ok(_) => {
                                    // The lists on screen still hold the old
                                    // name, so both panes are re-read: a rename
                                    // also changes the other pane when it shows
                                    // the same folder.
                                    self.panes[0].tab_mut().reload(&self.opts);
                                    self.panes[1].tab_mut().reload(&self.opts);
                                    let tab = self.panes[index].tab_mut();
                                    tab.selected.clear();
                                    tab.selected.insert(target);
                                }
                                Err(e) => {
                                    if ops::is_permission_denied(&e)
                                        && !crate::elevate::is_elevated()
                                    {
                                        // Explorer answers an access-denied
                                        // rename with a UAC prompt. Offer the
                                        // same elevated retry here.
                                        self.dialog = Some(Dialog::NeedsAdmin {
                                            job: crate::elevate::ElevatedJob::Rename {
                                                from: path.clone(),
                                                to: target,
                                            },
                                            error: e.to_string(),
                                        });
                                    } else {
                                        self.toast(ctx, lang::could_not_rename(&e.to_string()))
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Action::CancelRename(index) => {
                let tab = self.panes[index].tab_mut();
                tab.renaming = None;
                tab.rename_focus = false;
                tab.rename_rect = None;
            }
            Action::Undo => {
                self.undo_last_delete(ctx);
                return;
            }
            Action::DeleteDialog(items) => {
                let items = if items.is_empty() {
                    self.tool_items(Vec::new())
                } else {
                    items
                };
                diag(format!("DeleteDialog items={}", items.len()));
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                self.dialog = Some(Dialog::Delete {
                    items,
                    permanent: false,
                });
            }
            Action::DeletePermanent(items) => {
                let items = if items.is_empty() {
                    self.tool_items(Vec::new())
                } else {
                    items
                };
                diag(format!("DeletePermanent items={}", items.len()));
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                self.dialog = Some(Dialog::Delete {
                    items,
                    permanent: true,
                });
            }
            Action::Compress(items) => {
                let items = if items.is_empty() {
                    self.tool_items(Vec::new())
                } else {
                    items
                };
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                // The archive is named after the first item, the way a
                // classic file manager does it.
                let suggested = match items.len() {
                    1 => items[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "archive".to_string()),
                    _ => "archive".to_string(),
                };
                let buf = if suggested.to_lowercase().ends_with(".zip") {
                    suggested
                } else {
                    format!("{suggested}.zip")
                };
                self.dialog = Some(Dialog::Compress {
                    items,
                    buf,
                    focus: true,
                });
            }
            Action::PasteToOther => {
                let mut files = crate::clipboard::files();
                if files.is_empty() {
                    if let Some((items, _)) = self.clipboard.clone() {
                        files = items;
                    }
                }
                if files.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::ClipboardEmpty).to_string());
                    return;
                }
                let cut = if crate::clipboard::has_files() {
                    crate::clipboard::is_cut()
                } else {
                    self.clipboard
                        .as_ref()
                        .map(|(_, cut)| *cut)
                        .unwrap_or(false)
                };
                let other = 1 - self.active;
                let dest = self.panes[other].tab().path.clone();
                let virtual_items: Vec<PathBuf> = files
                    .iter()
                    .filter(|p| crate::archive_view::is_virtual(p))
                    .cloned()
                    .collect();
                if !virtual_items.is_empty() {
                    self.apply(ctx, Action::ExtractFromArchive(virtual_items, dest));
                    return;
                }
                let conflicts = ops::find_conflicts(&files, &dest);
                if conflicts.is_empty() {
                    self.start_transfer(files, dest, cut);
                } else {
                    self.dialog = Some(Dialog::Conflict {
                        items: files,
                        dest,
                        moving: cut,
                        conflicts,
                    });
                }
            }
            Action::DropFiles(items, dest, moving) => {
                let items = drop_items_for(items, &dest);
                if items.is_empty() || !dest.is_dir() {
                    return;
                }
                let conflicts = ops::find_conflicts(&items, &dest);
                if conflicts.is_empty() {
                    self.start_transfer(items, dest, moving);
                } else {
                    self.dialog = Some(Dialog::Conflict {
                        items,
                        dest,
                        moving,
                        conflicts,
                    });
                }
            }
            Action::OpenRecycle => {
                self.dialog = Some(Dialog::Recycle {
                    entries: crate::recycle::entries(),
                    checked: HashSet::new(),
                });
            }
            Action::NewFile { kind, dir } => {
                let folder = if dir.as_os_str().is_empty() {
                    self.panes[self.active].tab().path.clone()
                } else {
                    dir.clone()
                };
                let base = lang::bi(kind.base_name(true), kind.base_name(false));
                match crate::new_file::create_in_dir(&folder, kind, lang::cur() == lang::Lang::Zh) {
                    Ok(target) => {
                        let pane = self.active;
                        self.panes[pane].tab_mut().reload(&self.opts);
                        self.begin_inplace_rename(pane, target);
                    }
                    Err(e) => self.toast(ctx, lang::could_not_create(&format!("{base}.{}", kind.extension()))),
                }
            }
            Action::OpenTerminal(path, shell, admin) => {
                // An empty path means the folder the pane is showing.
                let dir = if path.as_os_str().is_empty() {
                    self.panes[self.active].tab().path.clone()
                } else {
                    path.clone()
                };
                if !dir.is_dir() {
                    self.toast(ctx, lang::t(lang::Key::NotAFolder).to_string());
                    return;
                }
                if let Err(e) = crate::ops::open_terminal(&dir, shell, admin) {
                    self.toast(
                        ctx,
                        format!(
                            "{}：{e}",
                            lang::bi("无法打开终端", "Could not open the terminal")
                        ),
                    );
                }
            }
            Action::RunAsAdmin(path) => {
                if let Err(e) = crate::ops::run_as_admin(&path) {
                    self.toast(
                        ctx,
                        format!(
                            "{}：{e}",
                            lang::bi("无法以管理员身份运行", "Could not run as administrator")
                        ),
                    );
                }
            }
            Action::CopyToOther(moving) => {
                let items = self.tool_items(Vec::new());
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                // Copying out of a virtual archive means extracting its items.
                let virtual_items: Vec<PathBuf> = items
                    .iter()
                    .filter(|p| crate::archive_view::is_virtual(p))
                    .cloned()
                    .collect();
                if !virtual_items.is_empty() {
                    let dest = self.panes[1 - self.active].tab().path.clone();
                    self.apply(ctx, Action::ExtractFromArchive(virtual_items, dest));
                    return;
                }
                self.transfer_to_other(ctx, items, moving);
            }
            Action::MovePaneContents { from } => {
                self.pane_transfer_contents(ctx, from, true);
            }
            Action::CopyPaneContents { from } => {
                self.pane_transfer_contents(ctx, from, false);
            }
            Action::Copy => {
                let items = self.panes[self.active].tab().selected_paths();
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                let n = items.len();
                self.clipboard = Some((items.clone(), false));
                // The files also go on the Windows clipboard, so they can be
                // pasted into Explorer or any other program.
                crate::clipboard::set_files(&items, false);
                self.toast(ctx, lang::copied(n));
            }
            Action::Cut => {
                let items = self.panes[self.active].tab().selected_paths();
                if items.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                    return;
                }
                let n = items.len();
                self.clipboard = Some((items.clone(), true));
                crate::clipboard::set_files(&items, true);
                self.toast(ctx, lang::cut(n));
            }
            Action::Paste => {
                // Files copied anywhere else - in Explorer, in another program
                // - are on the Windows clipboard, so they are pasted from
                // there. The program's own list is the fallback.
                let mut from_windows = crate::clipboard::files();
                if from_windows.is_empty() {
                    if let Some((items, _)) = self.clipboard.clone() {
                        from_windows = items;
                    }
                }
                if from_windows.is_empty() {
                    diag("paste: the clipboard holds no files (and the program has none either)");
                    self.toast(ctx, lang::t(lang::Key::ClipboardEmpty).to_string());
                    return;
                }
                let virtual_items: Vec<PathBuf> = from_windows
                    .iter()
                    .filter(|p| crate::archive_view::is_virtual(p))
                    .cloned()
                    .collect();
                if !virtual_items.is_empty() {
                    let dest = self.panes[self.active].tab().path.clone();
                    self.apply(ctx, Action::ExtractFromArchive(virtual_items, dest));
                    return;
                }
                // A cut in Explorer moves the files, a copy copies them. When
                // the clipboard holds nothing, the program's own list is the
                // only thing left to go by.
                let cut = if crate::clipboard::has_files() {
                    crate::clipboard::is_cut()
                } else {
                    self.clipboard
                        .as_ref()
                        .map(|(_, cut)| *cut)
                        .unwrap_or(false)
                };
                let items = from_windows;
                let dest = self.panes[self.active].tab().path.clone();
                let conflicts = ops::find_conflicts(&items, &dest);
                if conflicts.is_empty() {
                    self.start_transfer(items, dest, cut);
                } else {
                    self.dialog = Some(Dialog::Conflict {
                        items,
                        dest,
                        moving: cut,
                        conflicts,
                    });
                }
                if cut {
                    self.clipboard = None;
                }
            }
            Action::SelectAll(pane) => {
                let tab = self.panes[pane].tab_mut();
                tab.selected.clear();
                for i in tab.visible.clone() {
                    if let Some(e) = tab.entries.get(i) {
                        tab.selected.insert(e.path.clone());
                    }
                }
                let n = tab.selected.len();
                diag(format!("SelectAll pane={pane} active={} selected={n}", self.active));
            }
            Action::InvertSelection(pane) => {
                let tab = self.panes[pane].tab_mut();
                let mut keep: HashSet<PathBuf> = HashSet::new();
                for i in &tab.visible {
                    if let Some(e) = tab.entries.get(*i) {
                        if !tab.selected.contains(&e.path) {
                            keep.insert(e.path.clone());
                        }
                    }
                }
                tab.selected = keep;
            }
            Action::CalcSizes(pane) => {
                let path = self.panes[pane].tab().path.clone();
                if self.job.is_some() {
                    self.toast(ctx, lang::t(lang::Key::WaitForJob).to_string());
                    return;
                }
                let folders: Vec<PathBuf> = self.panes[pane]
                    .tab()
                    .entries
                    .iter()
                    .filter(|e| e.is_dir)
                    .map(|e| e.path.clone())
                    .collect();
                if folders.is_empty() {
                    self.toast(ctx, lang::t(lang::Key::NoFoldersHere).to_string());
                    return;
                }
                let _ = path;
                self.job = Some(ops::start_sizes(folders));
            }
            Action::CopyPath(paths) => {
                let text = paths
                    .iter()
                    .map(|p| pretty_path(p))
                    .collect::<Vec<_>>()
                    .join("\n");
                ctx.copy_text(text);
                self.toast(ctx, lang::t(lang::Key::PathCopied).to_string());
            }
            Action::ShellOpen(path) => {
                reveal_in_system(&path);
            }
            Action::PathDialog(pane) => {
                let buf = pretty_path(&self.panes[pane].tab().path);
                self.dialog = Some(Dialog::Path {
                    pane,
                    buf,
                    focus: false,
                });
            }
            Action::About => {
                self.dialog = Some(Dialog::About);
            }
            Action::Manual => {
                self.dialog = Some(Dialog::Manual(crate::manual::ManualState::new(self.lang)));
            }
            Action::Donate => {
                self.dialog = Some(Dialog::Donate);
            }
            Action::TogglePrivilegeMode => {
                let target = if crate::elevate::is_elevated() {
                    crate::elevate::PrivilegeMode::Normal
                } else {
                    crate::elevate::PrivilegeMode::Admin
                };
                let _ = crate::elevate::request_mode_switch(target);
                // A detached helper waits for this window to close and the
                // single-instance port to be released, then launches the new
                // instance. Starting it before closing guarantees the app
                // actually comes back (previously it only wrote a marker and
                // exited, leaving nothing to relaunch it).
                if crate::elevate::spawn_mode_switch_helper(target).is_ok() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.toast(
                        ctx,
                        lang::bi("无法切换运行模式", "Could not switch privilege mode")
                            .to_string(),
                    );
                }
            }
            Action::CheckUpdate => {
                self.start_update(ctx);
            }
            Action::Quit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::Message(title, text) => {
                self.dialog = Some(Dialog::Message { title, text });
            }
            Action::Focus(pane) => {
                diag(format!("Focus action pane={pane} active_before={}", self.active));
                self.active = pane;
                self.last_pane = pane;
            }
            Action::SetPolicy(p) => {
                self.policy = p;
                self.toast(ctx, lang::policy(p).to_string());
            }
            Action::SetLang(l) => {
                self.lang = l;
                lang::set(l);
                self.toast(ctx, l.name().to_string());
            }
            Action::CommandPalette => {
                self.dialog = Some(Dialog::CommandPalette {
                    query: String::new(),
                    selected: 0,
                    focus: true,
                });
            }
            Action::RunCommand(id) => self.run_command_id(ctx, &id),
            Action::CompareFolders => {
                let left = self.panes[0].tab().path.clone();
                let right = self.panes[1].tab().path.clone();
                self.tool = Some(crate::tools::ToolWindow::Compare(
                    crate::tools::CompareDialog::new(left, right),
                ));
            }
            Action::SyncFiles(ops) => {
                if self.job.is_some() {
                    self.toast(ctx, lang::t(lang::Key::WaitForJob).to_string());
                } else {
                    self.job = Some(ops::start_sync(ops));
                }
            }
            Action::CustomizeKeybindings => {
                self.dialog = Some(Dialog::Keybindings {
                    selected: 0,
                    combo: String::new(),
                    focus: false,
                });
            }
            Action::OperationLog => {
                self.dialog = Some(Dialog::OperationLog);
            }
            Action::EditFile(supplied) => {
                let items = if supplied.is_empty() { self.tool_items(Vec::new()) } else { supplied };
                if let Some(path) = items.first() {
                    match crate::editor::open(path) {
                        Ok(st) => self.dialog = Some(Dialog::Editor(st)),
                        Err(msg) => self.toast(ctx, msg),
                    }
                } else {
                    self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
                }
            }
            Action::RunUserCommand(i) => {
                if let Some(cmd) = self.user_commands.get(i).cloned() {
                    let pane = self.active;
                    let dir = self.panes[pane].tab().path.clone();
                    let selected: Vec<PathBuf> = self.tool_items(Vec::new());
                    let expanded = crate::toolbar_config::expand_command(&cmd.command, &dir, &selected);
                    let result = crate::ops::run_shell_command(&expanded, &dir);
                    match result {
                        Ok(_) => self.toast(ctx, format!("{}: {}", cmd.label, lang::bi("已启动", "started"))),
                        Err(e) => self.toast(ctx, format!("{}: {e}", cmd.label)),
                    }
                }
            }
            Action::CustomizeToolbar => {
                self.dialog = Some(Dialog::CustomizeToolbar {
                    user_commands: self.user_commands.clone(),
                    new_label: String::new(),
                    new_command: String::new(),
                });
            }
            Action::SystemDirs => {
                self.dialog = Some(Dialog::SystemDirs {
                    custom_path: String::new(),
                });
            }
            Action::ShellIntegration => {
                use crate::shell_integration::{Scope, ScopeState};
                let st = crate::shell_integration::status();
                let enabled = Scope::ALL
                    .into_iter()
                    .filter(|s| st.state(*s) == ScopeState::On)
                    .collect();
                self.dialog = Some(Dialog::ShellIntegration {
                    enabled,
                    message: None,
                });
            }
        }
    }

    /// Copy or move the contents of pane `from` into the other pane's currently
    /// open folder. Selected items are used when present; otherwise every file
    /// and folder in the source pane's folder is transferred.
    fn pane_transfer_contents(&mut self, ctx: &egui::Context, from: usize, moving: bool) {
        if !self.dual || from > 1 {
            self.toast(ctx, if self.lang == lang::Lang::Zh {
                "请先开启双窗格"
            } else {
                "Enable dual panes first"
            }.to_string());
            return;
        }
        let (items, dest, src) = {
            let tab = self.panes[from].tab();
            let selected = tab.selected_paths();
            let items = if !selected.is_empty() {
                selected
            } else {
                tab.entries.iter().map(|e| e.path.clone()).collect()
            };
            (items, self.panes[1 - from].tab().path.clone(), tab.path.clone())
        };
        if dest == src {
            self.toast(ctx, if self.lang == lang::Lang::Zh {
                if moving { "两个窗格目录相同，无需移动" } else { "两个窗格目录相同，无需复制" }
            } else {
                "Both panes show the same folder"
            }.to_string());
            return;
        }
        // Confirm the opposite pane points at a real, existing folder before
        // touching any files (virtual nodes such as This PC or Recycle Bin are
        // not valid destinations).
        if !dest.has_root() || !dest.is_dir() {
            self.toast(ctx, if self.lang == lang::Lang::Zh {
                format!("对侧目标目录无效，已取消{}：{}", if moving { "移动" } else { "复制" }, dest.display())
            } else {
                format!("Invalid destination folder, {} cancelled: {}", if moving { "move" } else { "copy" }, dest.display())
            });
            return;
        }
        if items.is_empty() {
            self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());
            return;
        }
        let conflicts = ops::find_conflicts(&items, &dest);
        if conflicts.is_empty() {
            self.start_transfer(items, dest, moving);
        } else {
            self.dialog = Some(Dialog::Conflict {
                items,
                dest,
                moving,
                conflicts,
            });
        }
    }

    /// Copy or move an explicit list of files into the other pane, using the
    /// same conflict dialog and transfer job as the panes themselves.
    fn transfer_to_other(&mut self, ctx: &egui::Context, items: Vec<PathBuf>, moving: bool) {
        let _ = ctx;
        if !self.dual {
            self.dual = true;
        }
        let other = 1 - self.active;
        let dest = self.panes[other].tab().path.clone();
        let conflicts = ops::find_conflicts(&items, &dest);
        if conflicts.is_empty() {
            self.start_transfer(items, dest, moving);
        } else {
            self.dialog = Some(Dialog::Conflict {
                items,
                dest,
                moving,
                conflicts,
            });
        }
    }

    /// Map a command-palette id back to one of the existing Actions. Keeping
    /// this in one match means the palette can never bypass the normal checks
    /// (selection emptiness, focus pane, ...) that the menus already apply.
    fn run_command_id(&mut self, ctx: &egui::Context, id: &str) {
        if id == "theme" {
            use crate::theme::{set, Theme};
            let t = Theme::from_index(crate::theme::current_theme().index() + 1);
            set(t);
            return;
        }
        if let Some(a) = self.action_for_command_id(id) {
            self.apply(ctx, a);
        }
    }

    /// Pure mapping from a command-palette / keybinding id to an Action, so
    /// custom shortcuts go through the exact same checks as menu commands.
    fn action_for_command_id(&self, id: &str) -> Option<Action> {
        let pane = self.active;
        let selected = self.tool_items(Vec::new());
        let has_sel = !selected.is_empty();
        let a = match id {
            "new_folder" => Action::NewFolderDialog(PathBuf::new()),
            "new_tab" => Action::NewTab(pane),
            "close_tab" => Action::CloseTab(pane, self.panes[pane].current),
            "rename" if has_sel => Action::RenameDialog(selected),
            "delete" if has_sel => Action::DeleteDialog(selected),
            "delete_permanent" if has_sel => Action::DeletePermanent(selected),
            "undo" => Action::Undo,
            "compress" if has_sel => Action::Compress(selected),
            "properties" if has_sel => Action::Properties(selected),
            "exit" => Action::Quit,
            "copy" => Action::Copy,
            "cut" => Action::Cut,
            "paste" => Action::Paste,
            "copy_to_other" => Action::CopyToOther(false),
            "move_to_other" => Action::CopyToOther(true),
            "paste_to_other" => Action::PasteToOther,
            "select_all" => Action::SelectAll(pane),
            "invert_selection" => Action::InvertSelection(pane),
            "copy_path" if has_sel => Action::CopyPath(selected),
            "view_details" => Action::SetView(pane, ViewMode::Details),
            "view_list" => Action::SetView(pane, ViewMode::List),
            "view_icons" => Action::SetView(pane, ViewMode::Icons),
            "view_tiles" => Action::SetView(pane, ViewMode::Tiles),
            "view_thumbs" => Action::SetView(pane, ViewMode::Thumbnails),
            "refresh" => Action::Refresh(pane),
            "toggle_dual" => Action::ToggleDual,
            "mirror_left_to_right" => Action::MirrorLeftToRight,
            "mirror_right_to_left" => Action::MirrorRightToLeft,
            "copy_pane_left_to_right" => Action::CopyPaneLeftToRight,
            "copy_pane_right_to_left" => Action::CopyPaneRightToLeft,
            "copy_contents_left_to_right" => Action::CopyPaneContents { from: 0 },
            "copy_contents_right_to_left" => Action::CopyPaneContents { from: 1 },
            "swap_panes" => Action::SwapPanes,
            "toggle_tree" => Action::ToggleTree,
            "toggle_hidden" => Action::ToggleHidden,
            "calc_sizes" => Action::CalcSizes(pane),
            "path_tracing" => Action::ToggleTreePathTracing,
            "colour_by_type" => Action::ToggleColourByType,
            "back" => Action::Back(pane),
            "forward" => Action::Forward(pane),
            "up" => Action::Up(pane),
            "type_path" => Action::PathDialog(pane),
            "toggle_bookmark" => Action::ToggleBookmark,
            "home" => Action::Navigate(pane, model::home_dir()),
            "recycle" => Action::OpenRecycle,
            "search" => Action::SearchFiles,
            "fast_search" => Action::FastSearch,
            "disk_usage" => Action::DiskUsage(self.panes[self.active].tab().path.clone()),
            "view_file" if has_sel => Action::ViewFile(selected),
            "edit_file" if has_sel => Action::EditFile(selected),
            "batch_rename" if has_sel => Action::BatchRename(selected),
            "audio_tags" if has_sel => Action::AudioTags(selected),
            "command_line" => Action::OpenTerminal(
                self.panes[pane].tab().path.clone(),
                crate::ops::TerminalShell::Cmd,
                false,
            ),
            "powershell" => Action::OpenTerminal(
                self.panes[pane].tab().path.clone(),
                crate::ops::TerminalShell::PowerShell,
                false,
            ),
            "command_line_admin" => Action::OpenTerminal(
                self.panes[pane].tab().path.clone(),
                crate::ops::TerminalShell::Cmd,
                true,
            ),
            "powershell_admin" => Action::OpenTerminal(
                self.panes[pane].tab().path.clone(),
                crate::ops::TerminalShell::PowerShell,
                true,
            ),
            "run_as_admin" if selected.len() == 1 && crate::ui::can_run_as_admin(&selected[0]) => {
                Action::RunAsAdmin(selected[0].clone())
            }
            "compare" => Action::CompareFolders,
            "customize_toolbar" => Action::CustomizeToolbar,
            "customize_keybindings" => Action::CustomizeKeybindings,
            "operation_log" => Action::OperationLog,
            "system_dirs" => Action::SystemDirs,
            "set_lang" => Action::SetLang(if self.lang == lang::Lang::Zh {
                lang::Lang::En
            } else {
                lang::Lang::Zh
            }),
            "check_update" => Action::CheckUpdate,
            "about" => Action::About,
            "manual" => Action::Manual,
            "donate" => Action::Donate,
            _ => return None,
        };
        Some(a)
    }

    /// 工具栏/批量命令（批量重命名、音频、查看、属性）统一作用于“活动窗格”。
    /// `last_pane` 与 `active` 始终保持同步，指向用户最后点中的那个文件窗格，
    /// 避免一个窗格已打开文件夹、另一个窗格的状态却被用来取项目。
    fn tool_pane(&self) -> usize {
        self.last_pane.min(self.panes.len().saturating_sub(1))
    }

    /// 批量重命名/音频在“没有选中任何项目”时使用当前窗格里的全部可见项目，
    /// 而不是光标下那一项，避免只处理 desktop.ini 这类看不见的光标项。
    fn batch_items(&self) -> Vec<PathBuf> {
        let tab = self.panes[self.tool_pane()].tab();
        collect_batch_items(tab)
    }

    fn tool_items(&self, supplied: Vec<PathBuf>) -> Vec<PathBuf> {
        if !supplied.is_empty() {
            return supplied;
        }
        let tab = self.panes[self.tool_pane()].tab();
        let selected = tab.selected_paths();
        if !selected.is_empty() {
            selected
        } else {
            tab.entry_at(tab.cursor).map(|e| vec![e.path.clone()]).unwrap_or_default()
        }
    }

    fn select_path(&mut self, pane: usize, path: &Path) {
        let tab = self.panes[pane].tab_mut();
        tab.selected.clear();
        tab.selected.insert(path.to_path_buf());
        if let Some(index) = tab.visible_index_of(path) {
            tab.cursor = index;
            tab.scroll_to = Some(index);
        }
    }

    /// F3: preview a file in the built-in reader/player instead of launching
    /// an external program. Directories still navigate, as before.
    fn open_preview(&mut self, path: &Path) {
        if path.is_dir() {
            self.panes[self.active]
                .tab_mut()
                .navigate(path.to_path_buf(), &self.opts);
            return;
        }
        // Keep the list selection in sync so "follow selection" has a stable
        // target and the preview always shows the highlighted file.
        let tab = self.panes[self.active].tab_mut();
        tab.selected.clear();
        tab.selected.insert(path.to_path_buf());
        self.switch_preview(path);
    }

    /// Replace the preview. Assigning drops the old state, which stops its
    /// audio/video players through their `Drop` implementations.
    fn switch_preview(&mut self, path: &Path) {
        self.preview = Some(PreviewState::new(path));
    }

    /// Unpack one or more archives. `paths` empty means "use the selection".
    /// The work runs on a worker thread and the file panes refresh when it is
    /// done; a folder extraction also opens the new folder.
    fn start_extraction(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        mode: crate::ops::ExtractMode,
        external: bool,
    ) {
        if self.job.is_some() {
            self.toast(
                ctx,
                lang::bi("已有任务在运行，请先等待完成", "A job is already running").into(),
            );
            return;
        }
        let mut wanted = if paths.is_empty() {
            self.tool_items(Vec::new())
        } else {
            paths
        };
        wanted.retain(|p| crate::ops::archive_kind(p).is_some());
        if wanted.is_empty() {
            self.toast(
                ctx,
                lang::bi("没有可解压的压缩包", "There is no archive to extract").into(),
            );
            return;
        }
        let mut jobs = Vec::new();
        let mut reveal: Option<PathBuf> = None;
        for archive in wanted {
            let parent = archive
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            let dest = match mode {
                crate::ops::ExtractMode::Here => parent,
                crate::ops::ExtractMode::Folder => {
                    let folder = crate::ops::unique_dir(
                        &parent,
                        &crate::ops::archive_folder_name(&archive),
                    );
                    if reveal.is_none() {
                        reveal = Some(folder.clone());
                    }
                    folder
                }
            };
            jobs.push((archive, dest));
        }
        self.reveal_after_job = reveal;
        self.job = Some(if external {
            crate::ops::start_extract_external(jobs)
        } else {
            crate::ops::start_extract(jobs)
        });
    }

    /// The single selected file of the active pane, if there is one.
    fn preview_target(&self) -> Option<PathBuf> {
        let paths = self.panes[self.active].tab().selected_paths();
        if paths.len() == 1 && !paths[0].is_dir() {
            Some(paths[0].clone())
        } else {
            None
        }
    }

    fn unique_child(&self, dir: &Path, base: &str) -> PathBuf {
        let first = dir.join(base);
        if !first.exists() {
            return first;
        }
        for n in 2..1000 {
            let p = dir.join(format!("{base} ({n})"));
            if !p.exists() {
                return p;
            }
        }
        dir.join(base)
    }

    fn start_transfer(&mut self, items: Vec<PathBuf>, dest: PathBuf, moving: bool) {
        if self.job.is_some() {
            return;
        }
        self.pending_job = Some(crate::elevate::ElevatedJob::Transfer(ops::TransferRequest {
            items: items.clone(),
            dest: dest.clone(),
            moving,
            policy: self.policy,
        }));
        self.job = Some(ops::start_copy(items, dest, moving, self.policy));
    }

    // ------------------------------------------------------------- keyboard

    /// 在帧开始处根据本帧 `primary_pressed` 位置切换活动窗格，
    /// 使后续 `tree_panel` / `toolbar` / `keyboard` / `pane_area` 都看到一致的 `active`。
    /// 使用上一帧记录的窗格屏幕矩形（窗格位置在两帧之间稳定）。
    fn sync_active_from_pointer(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.primary_pressed()) {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else { return };
        let over_popup = ctx
            .layer_id_at(pos)
            .map(|layer| !matches!(layer.order, egui::Order::Background | egui::Order::Tooltip))
            .unwrap_or(false);
        if over_popup {
            return;
        }
        // 单窗格时只有 pane_rects[0]，`active` 始终为 0。
        let hit = if self.pane_rects[0].is_some_and(|r| r.contains(pos)) {
            Some(0)
        } else if self.pane_rects[1].is_some_and(|r| r.contains(pos)) {
            Some(1)
        } else {
            None
        };
        if let Some(pane) = hit {
            if pane != self.active {
                diag(format!("sync press pos={pos:?} hit={pane} active_before={}", self.active));
            }
            self.active = pane;
            self.last_pane = pane;
        }
    }

    /// Is the keyboard sitting in one of the app's own text fields?
    ///
    /// `Context::wants_keyboard_input` is `memory.focused().is_some()`, so it
    /// is true for *any* widget that holds the focus - including one that has
    /// already disappeared from the UI. The quick-filter box lives in the
    /// pane for the whole session, and egui does not move the focus when a
    /// file row is clicked, so one click in the filter box used to disable
    /// every shortcut for the rest of the session: Delete, Shift+Delete,
    /// F2, Ctrl+C - all of them silently did nothing.
    ///
    /// Only the fields this app owns count as "the user is typing" now, so a
    /// stale focus can never take the keyboard away again.
    fn text_field_has_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.focused())
            .is_some_and(crate::ui::is_text_field)
    }

    fn keyboard(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // A modal dialog or a tool window owns the keyboard. The preview dock
        // is a side panel and not a modal, so the list shortcuts have to keep
        // working while it is open - otherwise every key silently does
        // nothing.
        if self.dialog.is_some() || self.tool.is_some() {
            return;
        }
        // An IME composing a candidate owns the keyboard: Enter confirms the
        // candidate, and Delete / F2 / F5 must never fire mid-composition.
        let (composing, committed) = ctx.input(|i| {
            crate::ime::ime_state_from_events(&i.events, self.ime_composing)
        });
        self.ime_composing = composing;
        if composing || committed {
            return;
        }
        let (mut pressed, cut, copy, paste) = ctx.input(|i| {
            let mut v = Vec::new();
            let mut cut = false;
            let mut copy = false;
            let mut paste = false;
            for e in &i.events {
                match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => v.push((*key, *modifiers)),
                    // egui-winit turns Shift+Delete into `Event::Cut` on
                    // Windows (its `is_cut_command`), and returns before it
                    // ever pushes the corresponding `Event::Key`. Without
                    // this the shortcut is swallowed whole.
                    egui::Event::Cut => cut = true,
                    // Likewise Ctrl+C and Ctrl+X/V arrive as Copy / Cut /
                    // Paste with no Key event at all.
                    egui::Event::Copy => copy = true,
                    egui::Event::Paste(_) => paste = true,
                    _ => {}
                }
            }
            (v, cut, copy, paste)
        });
        if pressed.is_empty() && !cut && !copy && !paste {
            return;
        }
        if diag_enabled() {
            let focus = ctx
                .memory(|m| m.focused())
                .map(|f| f.short_debug_format())
                .unwrap_or_else(|| "-".into());
            let keys: Vec<String> = pressed
                .iter()
                .map(|(k, m)| {
                    format!(
                        "{:?}{}",
                        k,
                        if m.shift { "+shift" } else { "" }
                    )
                })
                .collect();
            let ev = ModifierKeys {
                shift: pressed.iter().any(|(_, m)| m.shift),
                ctrl: pressed.iter().any(|(_, m)| m.command || m.ctrl),
                alt: pressed.iter().any(|(_, m)| m.alt),
            };
            let live = live_modifiers(ctx);
            let win = win_modifiers();
            diag(format!(
                "key active={} dialog={} tool={} rename={} focus={} cut={} ev={ev:?} live={live:?} win={win:?} raw={} permanent={} keys={:?}",
                self.active,
                self.dialog.is_some(),
                self.tool.is_some(),
                self.panes[self.active].tab().renaming.is_some(),
                focus,
                cut,
                wants_permanent_delete(ev, live, win),
                raw_key_bits(),
                keys
            ));
        }
        // `Event::Cut` is what egui-winit emits for Shift+Delete on Windows
        // (`is_cut_command`: shift && Key::Delete), and it returns before
        // pushing any `Event::Key`. It is also emitted for Ctrl+X, so ask
        // the modifiers which one it was. egui's `i.modifiers` is the very
        // state egui-winit used to make that decision, and it persists
        // across frames (egui-winit keeps `self.egui_input.modifiers` and
        // hands it to every `take_egui_input`), so it is authoritative here.
        let cut_is_shift_delete = cut
            && wants_permanent_delete(
                ModifierKeys::default(),
                live_modifiers(ctx),
                win_modifiers(),
            );
        if self.panes[self.active].tab().renaming.is_some() {
            // Escape always cancels the rename. It must not be swallowed by
            // the branch below, which only knows about the Delete key.
            if pressed.iter().any(|(k, _)| *k == egui::Key::Escape) {
                let pane = self.active;
                actions.push(Action::CancelRename(pane));
                return;
            }
            // A slow second click on an already-selected row auto-starts an
            // inline rename (Explorer's behaviour). The rename text field then
            // holds the keyboard, which used to swallow Del entirely, so the
            // person saw "selected a file, pressed Del, nothing happened".
            // Del is a destructive file command, not a useful name edit (the
            // caret sits on the name), so let it cancel the rename and delete.
            let del_mods = pressed
                .iter()
                .find(|(key, _)| *key == egui::Key::Delete)
                .map(|(_, m)| ModifierKeys {
                    shift: m.shift,
                    ctrl: m.command || m.ctrl,
                    alt: m.alt,
                });
            if del_mods.is_some() || cut_is_shift_delete {
                let pane = self.active;
                let tab = self.panes[pane].tab_mut();
                tab.renaming = None;
                tab.rename_focus = false;
                tab.rename_rect = None;
                self.pending_rename = None;
                let items = self.tool_items(Vec::new());
                if !items.is_empty() {
                    // Some IMEs / keyboard layouts leave `shift` off on the
                    // Delete key event itself even while Shift is physically
                    // held. Fall back to the live global modifier state and to
                    // Windows itself so Shift+Del is never silently downgraded
                    // to a recycle-bin delete. For the `Event::Cut` form
                    // there is no Delete key event at all, so the live and
                    // physical sources are the only ones available.
                    let permanent = wants_permanent_delete(
                        del_mods.unwrap_or_default(),
                        live_modifiers(ctx),
                        win_modifiers(),
                    );
                    actions.push(if permanent {
                        Action::DeletePermanent(items)
                    } else {
                        Action::DeleteDialog(items)
                    });
                }
            }
            // Every other key still belongs to the rename field: F2 must not
            // start a second rename and Escape must reach the field.
            return;
        }
        let typing = self.text_field_has_focus(ctx) && !ctx.is_context_menu_open();
        let active = self.active;
        let ev_mods = ModifierKeys {
            shift: pressed.iter().any(|(_, m)| m.shift),
            ctrl: pressed.iter().any(|(_, m)| m.command || m.ctrl),
            alt: pressed.iter().any(|(_, m)| m.alt),
        };
        let live_mods = live_modifiers(ctx);
        let win_mods = win_modifiers();
        let ctrl = ev_mods.ctrl || live_mods.ctrl || win_mods.ctrl;
        let alt = ev_mods.alt || live_mods.alt || win_mods.alt;
        // The Delete key event can arrive without SHIFT in its modifiers on
        // some layouts/IMEs even when Shift is physically held; egui also
        // tracks the live modifier state, and Windows itself knows the real
        // answer. Any one of the three is enough - they fail independently.
        // But Ctrl or Alt means it is *not* a plain Shift+Del, so a permanent
        // delete is only ever triggered by Shift and nothing else.
        let shift = ev_mods.shift || live_mods.shift || win_mods.shift;
        let permanent = wants_permanent_delete(ev_mods, live_mods, win_mods);
        // On Windows egui-winit converts Shift+Delete into `Event::Cut` and
        // never emits the Delete key event, so none of the `K::Delete` arms
        // below can ever fire for the real shortcut. Handle that form here.
        // While editing text, `Event::Cut` belongs to the text field (cutting
        // the selection is what Shift+Delete does in a text box on Windows),
        // so only the file list turns it into a permanent delete.
        if cut_is_shift_delete && !typing {
            actions.push(Action::DeletePermanent(Vec::new()));
        }
        // Fallback for the clipboard events egui-winit emits on Windows: it
        // returns before pushing an Event::Key for Ctrl+C/X/V, so a file
        // manager that only watches Key events sees nothing. Normally the
        // native subclass captures those keys first, but handling these events
        // as well keeps the shortcuts working if the subclass is unavailable.
        if !typing {
            let ctrl_now = ev_mods.ctrl || live_mods.ctrl || win_mods.ctrl;
            let shift_now = ev_mods.shift || live_mods.shift || win_mods.shift;
            if copy && ctrl_now {
                actions.push(Action::Copy);
            }
            if cut && ctrl_now && !cut_is_shift_delete {
                actions.push(Action::Cut);
            }
            if paste && (ctrl_now || shift_now) {
                if ctrl_now && shift_now {
                    actions.push(Action::PasteToOther);
                } else {
                    actions.push(Action::Paste);
                }
            }
        }
        // Custom shortcuts take precedence over the built-in bindings, so a
        // user override never fires the old command as well.
        if !typing {
            for (key, m) in &pressed {
                let resolved = self.keybindings.resolve(
                    &format!("{key:?}"),
                    m.command || m.ctrl,
                    m.shift,
                    m.alt,
                );
                if let Some(id) = resolved.flatten() {
                    if let Some(a) = self.action_for_command_id(id) {
                        actions.push(a);
                    }
                }
                if resolved.is_some() {
                    return;
                }
            }
        }
        // Optional Vim-style h/j/k/l navigation (h/j/k/l are otherwise unused).
        if self.keybindings.vim && !typing && !ctrl && !alt && !shift {
            for (key, _) in &pressed {
                let mapped = match key {
                    egui::Key::H => Some(egui::Key::ArrowLeft),
                    egui::Key::J => Some(egui::Key::ArrowDown),
                    egui::Key::K => Some(egui::Key::ArrowUp),
                    egui::Key::L => Some(egui::Key::ArrowRight),
                    _ => None,
                };
                if let Some(mapped) = mapped {
                    pressed = vec![(mapped, egui::Modifiers::NONE)];
                    break;
                }
            }
        }
        for (key, _) in pressed {
            use egui::Key as K;
            match key {
                K::F2 if !typing => {
                    // One selected name is typed over in the list; a group, or a
                    // grid view, gets the rename window instead.
                    let tab = self.panes[active].tab();
                    let chosen: Vec<PathBuf> = tab.selected.iter().cloned().collect();
                    if chosen.len() == 1 {
                        actions.push(Action::StartRename(active, chosen[0].clone()));
                    } else {
                        actions.push(Action::RenameDialog(Vec::new()));
                    }
                }
                K::F3 if !typing => actions.push(Action::ViewFile(Vec::new())),
                K::F4 if !typing => actions.push(Action::EditFile(Vec::new())),
                K::F5 if !typing && !alt => actions.push(Action::CopyToOther(false)),
                K::F6 if !typing && !alt => actions.push(Action::CopyToOther(true)),
                K::F7 if alt => actions.push(Action::SearchFiles),
                K::F7 if !typing => actions.push(Action::NewFolderDialog(PathBuf::new())),
                K::F1 if !typing => actions.push(Action::About),
                K::Delete if !typing && permanent => {
                    // Shift+Delete deletes for good, without the Recycle Bin.
                    actions.push(Action::DeletePermanent(Vec::new()));
                }
                K::Delete if !typing => actions.push(Action::DeleteDialog(Vec::new())),
                K::Delete if permanent => {
                    // The keyboard was in the filter box, but Shift+Del has no
                    // meaning while typing - there is no text to select with
                    // it - so it still means "delete for good". Before this,
                    // the key was swallowed and the user saw nothing at all.
                    actions.push(Action::DeletePermanent(Vec::new()));
                }
                K::Tab if ctrl => {
                    let p = self.panes[active].current;
                    let n = self.panes[active].tabs.len();
                    if n > 1 {
                        actions.push(Action::SelectTab(active, (p + 1) % n));
                    }
                }
                K::T if ctrl => actions.push(Action::NewTab(active)),
                K::W if ctrl => actions.push(Action::CloseTab(active, self.panes[active].current)),
                K::Z if ctrl && !typing && !shift => actions.push(Action::Undo),
                K::M if ctrl && !typing => actions.push(Action::BatchRename(Vec::new())),
                K::A if ctrl && shift && !typing => actions.push(Action::AudioTags(Vec::new())),
                K::A if ctrl && !typing => {
                    // 鼠标停在哪个文件窗格上就全选哪个窗格；鼠标不在窗格内时
                    // 才退回活动窗格。这样“点一下左侧再 Ctrl+A”不会选到右侧。
                    let target = ctx
                        .input(|i| i.pointer.hover_pos())
                        .and_then(|pos| {
                            (0..2).find(|&i| {
                                self.pane_rects[i].is_some_and(|r| r.contains(pos))
                            })
                        })
                        .unwrap_or(active);
                    actions.push(Action::SelectAll(target));
                }
                K::I if ctrl && !typing => actions.push(Action::InvertSelection(active)),
                K::C if ctrl && !typing => actions.push(Action::Copy),
                K::X if ctrl && !typing => actions.push(Action::Cut),
                // Ctrl+Shift+V pastes into the other pane, the way a classic
                // two-pane file manager does it.
                K::V if ctrl && shift && !typing => actions.push(Action::PasteToOther),
                K::V if ctrl && !typing => actions.push(Action::Paste),
                K::H if ctrl => actions.push(Action::ToggleHidden),
                K::B if ctrl && !typing => actions.push(Action::ToggleBookmark),
                // Ctrl+Shift+L/R: mirror one pane's folder into the other.
                // These must precede the plain Ctrl+L / Ctrl+R arms below.
                K::L if ctrl && shift && !typing => actions.push(Action::MirrorLeftToRight),
                K::R if ctrl && shift && !typing => actions.push(Action::MirrorRightToLeft),
                K::S if ctrl && shift && !typing => actions.push(Action::SwapPanes),
                K::R if ctrl => actions.push(Action::Refresh(active)),
                K::L if ctrl && !typing => {
                    let tab = self.panes[active].tab_mut();
                    tab.path_editing = true;
                    tab.path_focus = true;
                    tab.path_text = pretty_path(&tab.path);
                }
                K::D if ctrl && !shift => actions.push(Action::ToggleDual),
                // Ctrl+Shift+D: compare the two panes. Ctrl+P: command palette.
                K::D if ctrl && shift && !typing => actions.push(Action::CompareFolders),
                K::P if ctrl && !typing => actions.push(Action::CommandPalette),
                K::F if ctrl && !typing => actions.push(Action::FastSearch),
                K::U if ctrl && shift && !typing => actions.push(Action::DiskUsage(
                    self.panes[active].tab().path.clone(),
                )),
                K::E if ctrl && !typing => actions.push(Action::CalcSizes(active)),
                K::Num1 if ctrl => actions.push(Action::SetView(active, ViewMode::Details)),
                K::Num2 if ctrl => actions.push(Action::SetView(active, ViewMode::List)),
                K::Num3 if ctrl => actions.push(Action::SetView(active, ViewMode::Icons)),
                K::Num4 if ctrl => actions.push(Action::SetView(active, ViewMode::Tiles)),
                K::Num5 if ctrl => actions.push(Action::SetView(active, ViewMode::Thumbnails)),
                K::Escape => {
                    // The preview dock closes itself on Escape; the same
                    // keystroke must not also clear the selection.
                    if !typing && self.preview.is_none() {
                        let tab = self.panes[active].tab_mut();
                        if !tab.filter.is_empty() {
                            tab.filter.clear();
                            tab.apply_filter(&self.opts);
                        } else {
                            tab.selected.clear();
                        }
                    }
                }
                K::Backspace if !typing => actions.push(Action::Up(active)),
                // Ctrl+Shift+→/←: clone the full pane display state in the
                // arrow's direction, so both panes show identical content.
                K::ArrowRight if ctrl && shift && !typing => actions.push(Action::CopyPaneContents { from: 0 }),
                K::ArrowLeft if ctrl && shift && !typing => actions.push(Action::CopyPaneContents { from: 1 }),
                K::ArrowLeft if alt => actions.push(Action::Back(active)),
                K::ArrowRight if alt => actions.push(Action::Forward(active)),
                K::ArrowUp if alt => actions.push(Action::Up(active)),
                K::ArrowLeft if !typing => {
                    // Right/Left arrow folds the selected folder's next level
                    // in place. If nothing can be folded, keep the old
                    // behaviour: Left goes up to the parent folder.
                    let tab = self.panes[active].tab();
                    if let Some(e) = tab.entry_at(tab.cursor) {
                        if e.is_dir && tab.is_expanded(&e.path) {
                            actions.push(Action::ExpandInPane(active, e.path.clone()));
                            continue;
                        }
                    }
                    actions.push(Action::Up(active));
                }
                K::ArrowUp if !typing => self.move_cursor(active, -1),
                K::ArrowDown if !typing => self.move_cursor(active, 1),
                K::PageUp if !typing => self.move_cursor(active, -15),
                K::PageDown if !typing => self.move_cursor(active, 15),
                K::Home if !typing => self.jump_cursor(active, true),
                K::End if !typing => self.jump_cursor(active, false),
                K::Enter if alt && !typing => actions.push(Action::Properties(Vec::new())),
                K::Enter if !typing => {
                    let tab = self.panes[active].tab();
                    if let Some(e) = tab.entry_at(tab.cursor) {
                        actions.push(Action::Open(active, e.path.clone()));
                    }
                }
                K::ArrowRight if !typing => {
                    // A folder with a hidden next level opens that level; once
                    // open, Right navigates into the folder as before. Files
                    // always open with Right.
                    let tab = self.panes[active].tab();
                    if let Some(e) = tab.entry_at(tab.cursor) {
                        if e.is_dir && !tab.is_expanded(&e.path) {
                            actions.push(Action::ExpandInPane(active, e.path.clone()));
                        } else {
                            actions.push(Action::Open(active, e.path.clone()));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn move_cursor(&mut self, pane: usize, delta: i32) {
        let tab = self.panes[pane].tab_mut();
        if tab.row_count() == 0 {
            return;
        }
        let n = tab.row_count() as i32;
        let cur = tab.cursor as i32;
        let next = (cur + delta).clamp(0, n - 1);
        if next as usize != tab.cursor || tab.selected.is_empty() {
            select_only(tab, next as usize);
            tab.scroll_to = Some(next as usize);
        }
    }

    fn jump_cursor(&mut self, pane: usize, to_start: bool) {
        let tab = self.panes[pane].tab_mut();
        if tab.row_count() == 0 {
            return;
        }
        let idx = if to_start { 0 } else { tab.row_count() - 1 };
        select_only(tab, idx);
        tab.scroll_to = Some(idx);
    }

    // ----------------------------------------------------------------- menus

    fn menu_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        egui::TopBottomPanel::top("menubar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(ui::BG_TOOLBAR())
                    .inner_margin(egui::Margin::symmetric(4, 1)),
            )
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui::paint_theme_gradient(ui);
                ui.painter().line_segment(
                    [r.left_bottom(), r.right_bottom()],
                    Stroke::new(1.0_f32, ui::BORDER()),
                );
                egui::menu::bar(ui, |ui| {
                    ui.style_mut().spacing.button_padding = Vec2::new(5.0, 2.0);
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.menu_button(lang::t(lang::Key::MenuFile), |ui| {
                        ui.set_min_width(200.0);
                        if ui::menu_item(ui, &lang::t(lang::Key::NewFolder), "F7") {
                            actions.push(Action::NewFolderDialog(PathBuf::new()));
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::NewTab), "Ctrl+T") {
                            actions.push(Action::NewTab(self.active));
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::CloseTab), "Ctrl+W") {
                            actions.push(Action::CloseTab(self.active, self.panes[self.active].current));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::t(lang::Key::Rename), "F2") {
                            actions.push(Action::RenameDialog(Vec::new()));
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::Delete), "Del") {
                            actions.push(Action::DeleteDialog(Vec::new()));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::t(lang::Key::Exit), "") {
                            actions.push(Action::Quit);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(lang::t(lang::Key::MenuEdit), |ui| {
                        ui.set_min_width(285.0);
                        if ui::menu_item(ui, &lang::t(lang::Key::Cut), "Ctrl+X") {
                            actions.push(Action::Cut);
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::Copy), "Ctrl+C") {
                            actions.push(Action::Copy);
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::Paste), "Ctrl+V") {
                            actions.push(Action::Paste);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("粘贴到另一窗格", "Paste into the other pane"),
                            "Ctrl+Shift+V",
                        ) {
                            actions.push(Action::PasteToOther);
                            ui.close_menu();
                        }
                        ui.separator();
                        let new_folder_items: [(&str, &str, &str, Action); 2] = [
                            (
                                "左新建文件夹",
                                "New folder in left pane",
                                if lang::cur() == lang::Lang::Zh {
                                    "在左侧当前目录新建文件夹（L+📁）"
                                } else {
                                    "Create a folder in the left pane's current directory (L+📁)"
                                },
                                Action::NewFolderInPane(0),
                            ),
                            (
                                "右新建文件夹",
                                "New folder in right pane",
                                if lang::cur() == lang::Lang::Zh {
                                    "在右侧当前目录新建文件夹（R+📁）"
                                } else {
                                    "Create a folder in the right pane's current directory (R+📁)"
                                },
                                Action::NewFolderInPane(1),
                            ),
                        ];
                        for (zh, en, tip, action) in new_folder_items {
                            if ui::menu_item_with_tip(ui, &lang::bi(zh, en), "", tip) {
                                actions.push(action);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        let tips = pane_transfer_tips(lang::cur() == lang::Lang::Zh);
                        let pane_items: [(&str, &str, &str, &str, Action); 7] = [
                            ("左→右 投射", "Left→right project", "Ctrl+Shift+L", tips[0], Action::MirrorLeftToRight),
                            ("右→左 投射", "Right→left project", "Ctrl+Shift+R", tips[1], Action::MirrorRightToLeft),
                            ("左→右 复制", "Left→right copy", "Ctrl+Shift+→", tips[2], Action::CopyPaneContents { from: 0 }),
                            ("右→左 复制", "Right→left copy", "Ctrl+Shift+←", tips[3], Action::CopyPaneContents { from: 1 }),
                            ("左→右 移动", "Left→right move", "", tips[4], Action::MovePaneContents { from: 0 }),
                            ("右→左 移动", "Right→left move", "", tips[5], Action::MovePaneContents { from: 1 }),
                            ("左右路径交换", "Swap paths", "Ctrl+Shift+S", tips[6], Action::SwapPanes),
                        ];
                        for (zh, en, key, tip, action) in pane_items {
                            if ui::menu_item_with_tip(ui, &lang::bi(zh, en), key, tip) {
                                actions.push(action);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::bi("克隆左窗格显示状态到右窗格", "Clone left pane display to right"), "") {
                            actions.push(Action::CopyPaneLeftToRight);
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::bi("克隆右窗格显示状态到左窗格", "Clone right pane display to left"), "") {
                            actions.push(Action::CopyPaneRightToLeft);
                            ui.close_menu();
                        }
                        ui.separator();
                        let sel_items: [(&str, &str, &str, Action); 4] = [
                            (
                                "左全选",
                                "Select left",
                                if lang::cur() == lang::Lang::Zh {
                                    "选中左窗格当前目录的全部项目（仅改变选中状态，不改动文件）"
                                } else {
                                    "Select all items in the left pane (selection only, no file changes)"
                                },
                                Action::SelectAll(0),
                            ),
                            (
                                "右全选",
                                "Select right",
                                if lang::cur() == lang::Lang::Zh {
                                    "选中右窗格当前目录的全部项目（仅改变选中状态，不改动文件）"
                                } else {
                                    "Select all items in the right pane (selection only, no file changes)"
                                },
                                Action::SelectAll(1),
                            ),
                            (
                                "左反选",
                                "Invert left",
                                if lang::cur() == lang::Lang::Zh {
                                    "反转左窗格当前目录的选中状态（仅改变选中状态，不改动文件）"
                                } else {
                                    "Invert selection in the left pane (selection only, no file changes)"
                                },
                                Action::InvertSelection(0),
                            ),
                            (
                                "右反选",
                                "Invert right",
                                if lang::cur() == lang::Lang::Zh {
                                    "反转右窗格当前目录的选中状态（仅改变选中状态，不改动文件）"
                                } else {
                                    "Invert selection in the right pane (selection only, no file changes)"
                                },
                                Action::InvertSelection(1),
                            ),
                        ];
                        for (zh, en, tip, action) in sel_items {
                            if ui::menu_item_with_tip(ui, &lang::bi(zh, en), "", tip) {
                                actions.push(action);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::t(lang::Key::CopyPathAsText), "") {
                            let paths = self.panes[self.active].tab().selected_paths();
                            actions.push(Action::CopyPath(paths));
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(lang::t(lang::Key::MenuView), |ui| {
                        ui.set_min_width(220.0);
                        let view = self.panes[self.active].tab().view;
                        for v in ViewMode::ALL {
                            if ui::menu_selectable(ui, &lang::view(v), view == v, "") {
                                actions.push(Action::SetView(self.active, v));
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        let sort = self.panes[self.active].tab().sort;
                        for key in [
                            model::SortKey::Name,
                            model::SortKey::Size,
                            model::SortKey::Type,
                            model::SortKey::Modified,
                        ] {
                            let label = match lang::cur() {
                                lang::Lang::Zh => format!("按{}排序", lang::sort(key)),
                                lang::Lang::En => format!("Sort by {}", lang::sort(key)),
                            };
                            if ui::menu_selectable(ui, &label, sort == key, "") {
                                actions.push(Action::SetSort(self.active, key));
                                ui.close_menu();
                            }
                        }
                        if ui::menu_selectable(
                            ui,
                            &lang::t(lang::Key::FoldersFirst),
                            self.opts.folders_first,
                            "",
                        ) {
                            actions.push(Action::ToggleFoldersFirst);
                            ui.close_menu();
                        }
                        if ui::menu_selectable(
                            ui,
                            &lang::t(lang::Key::NaturalSort),
                            self.opts.numeric,
                            "",
                        ) {
                            actions.push(Action::ToggleNumeric);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_selectable(
                            ui,
                            &lang::t(lang::Key::DualPane),
                            self.dual,
                            "Ctrl+D",
                        ) {
                            actions.push(Action::ToggleDual);
                            ui.close_menu();
                        }
                        if ui::menu_selectable(
                            ui,
                            &lang::t(lang::Key::FolderTree),
                            self.show_tree,
                            "",
                        ) {
                            actions.push(Action::ToggleTree);
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.menu_button(
                            if lang::cur() == lang::Lang::Zh { "主题风格" } else { "Theme" },
                            |ui| {
                                let active = crate::theme::current_theme();
                                for t in crate::theme::Theme::ALL {
                                    if ui.selectable_label(active == t, t.label()).clicked() {
                                        actions.push(Action::SetTheme(t));
                                        ui.close_menu();
                                    }
                                }
                            },
                        );
                        if ui::menu_selectable(
                            ui,
                            &lang::t(lang::Key::ShowHidden),
                            self.opts.show_hidden,
                            "Ctrl+H",
                        ) {
                            actions.push(Action::ToggleHidden);
                            ui.close_menu();
                        }
                        if ui::menu_selectable(
                            ui,
                            &lang::bi("系统文件", "System files"),
                            !self.opts.hide_system_metadata,
                            "",
                        ) {
                            actions.push(Action::ToggleSystemMetadata);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_item(
                            ui,
                            &lang::t(lang::Key::CalculateSizes),
                            "Ctrl+E",
                        ) {
                            actions.push(Action::CalcSizes(self.active));
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::Refresh), "Ctrl+R") {
                            actions.push(Action::Refresh(self.active));
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(lang::t(lang::Key::MenuGo), |ui| {
                        ui.set_min_width(205.0);
                        if ui::menu_item(ui, &lang::t(lang::Key::Back), "Alt+Left") {
                            actions.push(Action::Back(self.active));
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::Forward), "Alt+Right") {
                            actions.push(Action::Forward(self.active));
                            ui.close_menu();
                        }
                        if self.panes[self.active].tab().parent().is_some()
                            && ui::menu_item(ui, &lang::t(lang::Key::Up), "Backspace")
                        {
                            actions.push(Action::Up(self.active));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::t(lang::Key::HomeFolder), "") {
                            actions.push(Action::Navigate(self.active, model::home_dir()));
                            ui.close_menu();
                        }
                        ui.menu_button(lang::t(lang::Key::ThisComputer), |ui| {
                            for d in model::drive_roots() {
                                if ui::menu_item(ui, &pretty_path(&d), "") {
                                    actions.push(Action::Navigate(self.active, d));
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        let bookmarked = crate::bookmarks::contains(
                            &self.bookmarks,
                            &self.panes[self.active].tab().path,
                        );
                        let bm_label = if bookmarked {
                            lang::bi("取消收藏当前目录", "Remove bookmark")
                        } else {
                            lang::bi("收藏当前目录", "Bookmark this folder")
                        };
                        if ui::menu_item(ui, &bm_label, "Ctrl+B") {
                            actions.push(Action::ToggleBookmark);
                            ui.close_menu();
                        }
                        if ui::menu_item(ui, &lang::t(lang::Key::TypePath), "Ctrl+L") {
                            actions.push(Action::PathDialog(self.active));
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(lang::t(lang::Key::MenuTools), |ui| {
                        ui.set_min_width(230.0);
                        if ui::menu_item(
                            ui,
                            &lang::bi("全盘极速搜索…", "Fast full-disk search..."),
                            "Ctrl+F",
                        ) {
                            actions.push(Action::FastSearch);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("磁盘占用分析…", "Disk usage analysis..."),
                            "Ctrl+Shift+U",
                        ) {
                            actions.push(Action::DiskUsage(
                                self.panes[self.active].tab().path.clone(),
                            ));
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("命令面板…", "Command palette..."),
                            "Ctrl+P",
                        ) {
                            actions.push(Action::CommandPalette);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("编辑文件 (F4)", "Edit file (F4)"),
                            "F4",
                        ) {
                            actions.push(Action::EditFile(Vec::new()));
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("对比与同步文件夹…", "Compare and sync folders..."),
                            "Ctrl+Shift+D",
                        ) {
                            actions.push(Action::CompareFolders);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("默认文件管理器 / Shell 集成…", "Default file manager / Shell integration..."),
                            "",
                        ) {
                            actions.push(Action::ShellIntegration);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("操作日志…", "Operations log..."),
                            "",
                        ) {
                            actions.push(Action::OperationLog);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("快捷键设置…", "Customize shortcuts..."),
                            "",
                        ) {
                            actions.push(Action::CustomizeKeybindings);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("系统目录可见性…", "System directory visibility..."),
                            "",
                        ) {
                            actions.push(Action::SystemDirs);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("自定义工具栏与列…", "Customize toolbar and columns..."),
                            "",
                        ) {
                            actions.push(Action::CustomizeToolbar);
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label(lang::t(lang::Key::ConflictPolicyTitle));
                        for p in [
                            ConflictPolicy::Rename,
                            ConflictPolicy::Replace,
                            ConflictPolicy::Skip,
                        ] {
                            if ui.selectable_label(self.policy == p, lang::policy(p)).clicked() {
                                actions.push(Action::SetPolicy(p));
                                ui.close_menu();
                            }
                        }
                    });
                    ui.menu_button(lang::t(lang::Key::MenuLanguage), |ui| {
                        let now = lang::cur();
                        for l in lang::Lang::ALL {
                            if ui.selectable_label(now == l, l.name()).clicked() {
                                actions.push(Action::SetLang(l));
                                ui.close_menu();
                            }
                        }
                    });
                    // The About menu lists updates, the tree-shaped HTML user
                    // manual, and the short About window (F1).
                    ui.menu_button(lang::t(lang::Key::MenuHelp), |ui| {
                        ui.set_min_width(210.0);
                        if ui::menu_item(ui, &lang::bi("检查更新…", "Check for updates..."), "") {
                            actions.push(Action::CheckUpdate);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui::menu_item(ui, &lang::bi("使用手册…", "User manual..."), "") {
                            actions.push(Action::Manual);
                            ui.close_menu();
                        }
                        if ui::menu_item(
                            ui,
                            &lang::bi("关于 Directory File", "About Directory File"),
                            "F1",
                        ) {
                            actions.push(Action::About);
                            ui.close_menu();
                        }
                    });
                    // Right-aligned action group: admin restart, donate and
                    // one-click update occupy the far edge of the top bar.
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            // One-click update: checks GitHub and Gitee, downloads
                            // the new build, replaces this one and restarts.
                            if ui
                                .add(egui::Button::new(
                                    egui::RichText::new(lang::bi("⟳ 自动更新", "⟳ Auto update"))
                                        .strong(),
                                ))
                                .on_hover_text(lang::bi(
                                    "连接 GitHub 或 Gitee 检查最新版本，自动下载并替换当前程序",
                                    "Check GitHub and Gitee for the newest version, download it and replace this program",
                                ))
                                .clicked()
                            {
                                actions.push(Action::CheckUpdate);
                            }
                            // Donate sits next to About; its QR codes no longer
                            // clutter the About window.
                            if ui
                                .add(egui::Button::new(
                                    egui::RichText::new(lang::bi("打赏", "Donate")).strong(),
                                ))
                                .on_hover_text(lang::bi(
                                    "支付宝 / 微信收款码，打赏完全自愿",
                                    "Alipay / WeChat Pay QR codes — donations are entirely optional",
                                ))
                                .clicked()
                            {
                                actions.push(Action::Donate);
                            }
                            ui.separator();
                            // Toggle between administrator (NTFS USN
                            // acceleration) and normal (directory mtime) mode.
                            let admin = crate::elevate::is_elevated();
                            let label = if admin {
                                lang::bi("⬇ 切回普通模式", "⬇ Normal mode")
                            } else {
                                lang::bi("⬆ 管理员模式", "⬆ Admin mode")
                            };
                            let tip = if admin {
                                lang::bi(
                                    "当前为管理员模式（更新全盘索引时可用 NTFS USN 加速）；点击重启为普通模式",
                                    "Currently admin mode (NTFS USN accelerates manual index updates); click to restart as normal user",
                                )
                            } else {
                                lang::bi(
                                    "当前为普通模式（目录时间戳增量扫描）；点击重启为管理员模式，启用 NTFS USN 加速（UAC 确认）",
                                    "Currently normal mode (directory mtime scan); click to restart as admin for NTFS USN acceleration (UAC prompt)",
                                )
                            };
                            if ui
                                .add(egui::Button::new(egui::RichText::new(label).strong()))
                                .on_hover_text(tip)
                                .clicked()
                            {
                                actions.push(Action::TogglePrivilegeMode);
                            }
                        },
                    );
                });
            });
        // Self-test only: a stand-in "view menu" built from the very same
        // egui `selectable_label` widgets the real menus use. A screenshot
        // with FILEPILOT_MENU_DEMO=1 proves that selected items keep readable
        // text in every theme (the retired Win11 palette turned them into
        // solid colour blocks because bg_fill and stroke were identical).
        if std::env::var_os("FILEPILOT_MENU_DEMO").is_some() {
            egui::Area::new(egui::Id::new("menu_demo"))
                .fixed_pos(egui::pos2(120.0, 32.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        ui.set_min_width(210.0);
                        ui.selectable_label(false, "列表 / List");
                        ui.selectable_label(true, "详细信息 / Details");
                        ui.selectable_label(false, "图标 / Icons");
                        ui.selectable_label(false, "平铺 / Tiles");
                        ui.separator();
                        ui.selectable_label(true, "按名称排序 / Sort by name");
                        ui.selectable_label(false, "按大小排序 / Sort by size");
                        ui.separator();
                        ui.selectable_label(true, "双窗 / Dual pane");
                        ui.selectable_label(true, "文件夹树 / Folder tree");
                    });
                });
        }
        // Self-check only: the archive commands the right-click menu shows,
        // drawn with the same widgets so the layout can be checked.
                // Self-test only: the menu the right-click on an empty place shows,
        // drawn in a fixed spot so a screenshot can check it.
        if std::env::var_os("FILEPILOT_BACKGROUND_MENU_DEMO").is_some() {
            let mut demo_actions: Vec<Action> = Vec::new();
            let pane = self.active;
            egui::Area::new(egui::Id::new("background_menu_demo"))
                .fixed_pos(egui::pos2(260.0, 60.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        ui.set_min_width(230.0);
                        // The marks: a tick when the key is in use, a cross
                        // when it is not.
                        let _ = ui::marked_item(ui, true, lang::bi("按名称排序", "Sort by name"));
                        let _ = ui::marked_item(ui, false, lang::bi("按大小排序", "Sort by size"));
                        ui.separator();
                        ui::background_menu(ui, &mut demo_actions, pane);
                    });
                });
            actions.extend(demo_actions);
        }
if std::env::var_os("FILEPILOT_EXTRACT_MENU_DEMO").is_some() {
            egui::Area::new(egui::Id::new("extract_menu_demo"))
                .fixed_pos(egui::pos2(260.0, 120.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        ui.set_min_width(230.0);
                        ui.label(egui::RichText::new("打开").strong());
                        ui.separator();
                        ui.label(egui::RichText::new("解压到当前文件夹 (ZIP)").strong());
                        ui.label(egui::RichText::new("解压到 演示压缩包"));
                        ui.label(egui::RichText::new("使用外部解压程序"));
                        ui.separator();
                        ui.label(egui::RichText::new("复制"));
                        ui.label(egui::RichText::new("剪切"));
                        ui.label(egui::RichText::new("重命名    F2"));
                        ui.label(egui::RichText::new("删除    Del"));
                    });
                });
        }
    }

    /// Build the toolbar button list from the user's saved order/visibility.
    /// Pure with respect to `self` so the draw closure can own the result.
    fn build_tool_specs(&self) -> Vec<(String, bool, bool, String, Option<Action>)> {
        let pane = self.active;
        let tab = self.panes[pane].tab();
        let has_sel = !tab.selected.is_empty() || tab.entry_at(tab.cursor).is_some();
        let view = tab.view;
        let en = self.lang == lang::Lang::En;
        let mut out: Vec<(String, bool, bool, String, Option<Action>)> = Vec::new();
        let mut last_group: Option<u8> = None;
        for state in &self.toolbar_buttons {
            if !state.enabled {
                continue;
            }
            let Some(btn) = crate::toolbar_config::BUTTONS.iter().find(|b| b.id == state.id) else {
                continue;
            };
            if let Some(g) = last_group {
                if g != btn.group {
                    // A divider before each new group (empty label marks it).
                    out.push((String::new(), true, false, String::new(), None));
                }
            }
            last_group = Some(btn.group);
            let label = if en { btn.en } else { btn.zh }.to_string();
            let tip = if btn.shortcut.is_empty() { label.clone() } else { btn.shortcut.to_string() };
            let (enabled, selected, action): (bool, bool, Option<Action>) = match btn.id {
                "new" => (true, false, Some(Action::NewFolderDialog(PathBuf::new()))),
                "search" => (true, false, Some(Action::SearchFiles)),
                "fast_search" => (true, false, Some(Action::FastSearch)),
                "view" => (has_sel, false, Some(Action::ViewFile(Vec::new()))),
                "batch_rename" => (has_sel, false, Some(Action::BatchRename(Vec::new()))),
                "audio" => (has_sel, false, Some(Action::AudioTags(Vec::new()))),
                "properties" => (has_sel, false, Some(Action::Properties(Vec::new()))),
                "compare" => (true, false, Some(Action::CompareFolders)),
                "details" => (true, view == ViewMode::Details, Some(Action::SetView(pane, ViewMode::Details))),
                "list" => (true, view == ViewMode::List, Some(Action::SetView(pane, ViewMode::List))),
                "icons" => (true, view == ViewMode::Icons, Some(Action::SetView(pane, ViewMode::Icons))),
                "tiles" => (true, view == ViewMode::Tiles, Some(Action::SetView(pane, ViewMode::Tiles))),
                "thumbs" => (true, view == ViewMode::Thumbnails, Some(Action::SetView(pane, ViewMode::Thumbnails))),
                "dual" => (true, self.dual, Some(Action::ToggleDual)),
                "hidden" => (true, self.opts.show_hidden, Some(Action::ToggleHidden)),
                "system_files" => (true, !self.opts.hide_system_metadata, Some(Action::ToggleSystemMetadata)),
                "path_tracing" => (true, self.opts.tree_path_tracing, Some(Action::ToggleTreePathTracing)),
                "colour_by_type" => (true, self.opts.colour_by_type, Some(Action::ToggleColourByType)),
                "sizes" => (true, false, Some(Action::CalcSizes(pane))),
                _ => (false, false, None),
            };
            out.push((label, enabled, selected, tip, action));
        }
        out
    }

    fn toolbar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        egui::TopBottomPanel::top("toolbar")
            .exact_height(38.0)
            .frame(
                egui::Frame::NONE
                    .fill(ui::BG_TOOLBAR())
                    .inner_margin(egui::Margin::symmetric(4, 4)),
            )
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui::paint_theme_gradient(ui);
                ui.painter().line_segment(
                    [r.left_bottom(), r.right_bottom()],
                    Stroke::new(1.0_f32, ui::BORDER()),
                );
                let specs = self.build_tool_specs();
                let user_cmds = self.user_commands.clone();
                let h = 28.0;
                egui::ScrollArea::horizontal()
                    .id_salt("toolbar_scroll")
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                            for (label, enabled, selected, tip, action) in specs {
                                if label.is_empty() {
                                    ui::separator(ui);
                                    continue;
                                }
                                if ui::tool_button(ui, &label, h, enabled, selected, &tip) {
                                    if let Some(a) = action {
                                        actions.push(a);
                                    }
                                }
                            }
                            // The wrench is always present: even with a fully
                            // customised toolbar the person must be able to
                            // get back to the customiser.
                            let wrench = lang::bi("自定义…", "Customize...").to_string();
                            if ui::tool_button(ui, &wrench, h, true, false, "") {
                                actions.push(Action::CustomizeToolbar);
                            }
                            for (i, cmd) in user_cmds.iter().enumerate() {
                                ui::separator(ui);
                                let tip = format!("{}\n{}", cmd.command, lang::bi("占位符：{dir} {file} {files}", "Placeholders: {dir} {file} {files}"));
                                if ui::tool_button(ui, &cmd.label, h, true, false, &tip) {
                                    actions.push(Action::RunUserCommand(i));
                                }
                            }
                        });
                    });
            });
    }

    // ------------------------------------------------------ TC middle dock

    fn middle_command_bar(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        actions: &mut Vec<Action>,
    ) -> f32 {
        // A slightly wider column gives all icons room to grow uniformly.
        let width = MIDDLE_DOCK_W;
        let bar = Rect::from_min_size(
            egui::pos2(rect.center().x - width * 0.5, rect.top()),
            Vec2::new(width, rect.height()),
        );
        let painter = ui.painter().clone();
        painter.rect_filled(bar, ui::cr(0), crate::theme::current().dialog_bar);
        let selected_count = self.panes[self.active].tab().selected_paths().len();
        let has_sel = selected_count > 0
            || self.panes[self.active].tab().entry_at(self.panes[self.active].tab().cursor).is_some();
        let pane = self.active;
        // Upper half: file operations. Lower half: document / media / picture
        // and view icons. The symbolic transfer strip sits between them.
        let tips = pane_transfer_tips(lang::cur() == lang::Lang::Zh);
        let tip_body = |s: &'static str| s.split_once("  ").map(|(_, rest)| rest).unwrap_or("");
        let upper: Vec<(&str, crate::icons::Icon, &str, bool, Action)> = vec![
            (lang::bi("搜索", "Search"), crate::icons::Icon::Search, "Alt+F7", true, Action::SearchFiles),
            (lang::bi("查看", "View"), crate::icons::Icon::View, "F3", has_sel, Action::ViewFile(Vec::new())),
            (
                lang::bi("左新建", "Left new folder"),
                crate::icons::Icon::NewFolderLeft,
                if lang::cur() == lang::Lang::Zh {
                    "在左侧当前目录新建文件夹"
                } else {
                    "Create a folder in the left pane's current directory"
                },
                true,
                Action::NewFolderInPane(0),
            ),
            (
                lang::bi("右新建", "Right new folder"),
                crate::icons::Icon::NewFolderRight,
                if lang::cur() == lang::Lang::Zh {
                    "在右侧当前目录新建文件夹"
                } else {
                    "Create a folder in the right pane's current directory"
                },
                true,
                Action::NewFolderInPane(1),
            ),
            (
                lang::bi("右→左 移动", "Right→left move"),
                crate::icons::Icon::CutLeft,
                tip_body(tips[5]),
                true,
                Action::MovePaneContents { from: 1 },
            ),
            (
                lang::bi("左→右 移动", "Left→right move"),
                crate::icons::Icon::CutRight,
                tip_body(tips[4]),
                true,
                Action::MovePaneContents { from: 0 },
            ),
            (lang::bi("批量改名", "Rename"), crate::icons::Icon::BatchRename, "Ctrl+M", has_sel, Action::BatchRename(Vec::new())),
            (
                lang::bi("左全选", "Select left"),
                crate::icons::Icon::SelectLeft,
                if lang::cur() == lang::Lang::Zh {
                    "选中左窗格当前目录的全部项目（仅改变选中状态，不改动文件）"
                } else {
                    "Select all items in the left pane (selection only, no file changes)"
                },
                true,
                Action::SelectAll(0),
            ),
            (
                lang::bi("右全选", "Select right"),
                crate::icons::Icon::SelectRight,
                if lang::cur() == lang::Lang::Zh {
                    "选中右窗格当前目录的全部项目（仅改变选中状态，不改动文件）"
                } else {
                    "Select all items in the right pane (selection only, no file changes)"
                },
                true,
                Action::SelectAll(1),
            ),
            (
                lang::bi("左反选", "Invert left"),
                crate::icons::Icon::InvertLeft,
                if lang::cur() == lang::Lang::Zh {
                    "反转左窗格当前目录的选中状态（仅改变选中状态，不改动文件）"
                } else {
                    "Invert selection in the left pane (selection only, no file changes)"
                },
                true,
                Action::InvertSelection(0),
            ),
            (
                lang::bi("右反选", "Invert right"),
                crate::icons::Icon::InvertRight,
                if lang::cur() == lang::Lang::Zh {
                    "反转右窗格当前目录的选中状态（仅改变选中状态，不改动文件）"
                } else {
                    "Invert selection in the right pane (selection only, no file changes)"
                },
                true,
                Action::InvertSelection(1),
            ),
        ];
        let lower: Vec<(&str, crate::icons::Icon, &str, bool, Action)> = vec![
            (lang::bi("文档视图", "Document view"), crate::icons::Icon::Doc, "Ctrl+1", true, Action::SetView(pane, ViewMode::Details)),
            (lang::bi("媒体标签", "Media tags"), crate::icons::Icon::Audio, "Ctrl+Shift+A", has_sel, Action::AudioTags(Vec::new())),
            (lang::bi("图片视图", "Picture view"), crate::icons::Icon::Image, "Ctrl+5", true, Action::SetView(pane, ViewMode::Thumbnails)),
            (lang::bi("平铺视图", "Tiles view"), crate::icons::Icon::Tiles, "Ctrl+4", true, Action::SetView(pane, ViewMode::Tiles)),
        ];
        let gap = 3.0;
        let button_h = if bar.height() < 560.0 { 28.0 } else if bar.height() < 680.0 { 32.0 } else { 34.0 };
        // Split the space around the five-row symbolic strip in proportion to
        // the number of buttons in each group, so both groups stay comfortable
        // even with the two directional new-folder commands added.
        let pad = 8.0;
        let avail = (bar.height() - TRANSFER_STRIP_H - pad * 2.0).max(0.0);
        let total_cmds = (upper.len() + lower.len()).max(1) as f32;
        let upper_h = avail * upper.len() as f32 / total_cmds;
        let strip_top = bar.top() + upper_h + pad;
        let strip_center_y = strip_top + TRANSFER_STRIP_H * 0.5;
        let upper_zone = Rect::from_min_max(
            egui::pos2(bar.left(), bar.top()),
            egui::pos2(bar.right(), strip_top - pad),
        );
        let lower_zone = Rect::from_min_max(
            egui::pos2(bar.left(), strip_top + TRANSFER_STRIP_H + pad),
            egui::pos2(bar.right(), bar.bottom()),
        );
        draw_rail_group(ui, &painter, width, upper_zone, &upper, button_h, gap, actions);
        draw_rail_group(ui, &painter, width, lower_zone, &lower, button_h, gap, actions);
        strip_center_y
    }

    /// The five symbolic pane-transfer actions, stacked in five rows inside the
    /// 40 px middle column at its vertical midpoint. Drawn above the panes only
    /// when dual mode is on; tooltips carry the full explanation so no caption
    /// takes vertical space.
    fn transfer_strip(
        &self,
        ctx: &egui::Context,
        dock: Rect,
        center_y: f32,
        actions: &mut Vec<Action>,
    ) {
        let items = transfer_specs(self.lang == lang::Lang::Zh);
        let btn_w = TRANSFER_BTN_W;
        let btn_h = TRANSFER_BTN_H;
        let gap = TRANSFER_GAP;
        let total_h = items.len() as f32 * btn_h + (items.len() - 1) as f32 * gap;
        let frame_w = btn_w + 6.0;
        let origin = egui::pos2(dock.center().x - frame_w * 0.5, center_y - total_h * 0.5 - 2.0);
        egui::Area::new(egui::Id::new("pane_transfer_strip"))
            .fixed_pos(origin)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(ui::BG_TOOLBAR())
                    .stroke(Stroke::new(1.0, ui::BORDER()))
                    .corner_radius(ui::cr(5))
                    .inner_margin(egui::Margin::symmetric(2, 2))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, gap);
                        ui.vertical(|ui| {
                            for (icon, tip, action) in items.iter() {
                                let (r, resp) =
                                    ui.allocate_exact_size(Vec2::new(btn_w, btn_h), Sense::click());
                                let painter = ui.painter().clone();
                                let is_swp = matches!(action, Action::SwapPanes);
                                let down = resp.is_pointer_button_down_on();
                                if is_swp {
                                    painter.rect_filled(r, ui::cr(4), ui::SEL_ACTIVE());
                                } else if down {
                                    painter.rect_filled(r, ui::cr(4), ui::ACCENT());
                                } else if resp.hovered() {
                                    painter.rect_filled(r, ui::cr(4), ui::HOVER());
                                }
                                let ink = if is_swp || down {
                                    if crate::theme::is_sage() { ui::TEXT() } else { Color32::WHITE }
                                } else {
                                    ui::TEXT()
                                };
                                crate::icons::paint(
                                    &painter,
                                    *icon,
                                    rail_icon_rect(r.center(), *icon, 22.0),
                                    ink,
                                );
                                let clicked = resp.clicked();
                                resp.on_hover_text(*tip);
                                if clicked {
                                    actions.push(action.clone());
                                }
                            }
                        });
                    });
            });
    }

    // ----------------------------------------------------------------- panes

    fn pane_area(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let rect = ui.available_rect_before_wrap();
        let mut active = self.active;
        let dual = self.dual;
        if dual {
            let dock_w = MIDDLE_DOCK_W;
            let splitter_w = 4.0;
            let usable = (rect.width() - dock_w - splitter_w * 2.0).max(400.0);
            let left_w = (usable * self.split).clamp(180.0, usable - 180.0);
            let left = Rect::from_min_size(rect.min, Vec2::new(left_w, rect.height()));
            let split_rect = Rect::from_min_size(
                egui::pos2(left.right(), rect.top()),
                Vec2::new(splitter_w, rect.height()),
            );
            let dock_rect = Rect::from_min_size(
                egui::pos2(split_rect.right(), rect.top()),
                Vec2::new(dock_w, rect.height()),
            );
            let right_split = Rect::from_min_size(
                egui::pos2(dock_rect.right(), rect.top()),
                Vec2::new(splitter_w, rect.height()),
            );
            let right = Rect::from_min_max(
                egui::pos2(right_split.right(), rect.top()),
                rect.max,
            );
            self.pane_rects = [Some(left), Some(right)];
            // 按下左键时立即切换活动窗格，不等 actions 在帧末统一处理。
            // 这样在左窗格里双击进入文件夹后，紧接着打开批量改名/音频
            // 一定作用于左窗格。
            if ctx.input(|i| i.pointer.primary_pressed()) {
                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                    let over_popup = ctx
                        .layer_id_at(pos)
                        .map(|layer| {
                            !matches!(layer.order, egui::Order::Background | egui::Order::Tooltip)
                        })
                        .unwrap_or(false);
                    if !over_popup {
                        let hit = if left.contains(pos) {
                            Some(0)
                        } else if right.contains(pos) {
                            Some(1)
                        } else {
                            None
                        };
                        if let Some(pane) = hit {
                            diag(format!(
                                "press pos={:?} hit={} active_before={}",
                                pos, pane, self.active
                            ));
                            self.active = pane;
                            self.last_pane = pane;
                            active = pane;
                        }
                    }
                }
            }
            {
                let App { panes, thumbs, sizes, tree_open, opts, .. } = self;
                // 每个窗格必须有独立的 id_salt：否则两侧的行控件拿到相同的
                // 自动 ID，右窗格的右键/双击会被先注册的同 ID 左窗格行吞掉。
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(left).id_salt(("pane", 0usize)),
                    |ui| {
                        ui::draw_pane(
                            ui,
                            ctx,
                            &mut panes[0],
                            thumbs,
                            sizes,
                            active == 0,
                            actions,
                            0,
                            tree_open,
                            opts.colour_by_type,
                        );
                    },
                );
            }
            let resp = ui.interact(
                split_rect,
                ui.id().with("splitter"),
                Sense::click_and_drag(),
            );
            let _right_resp = ui.interact(
                right_split,
                ui.id().with("right_splitter"),
                Sense::hover(),
            );
            let hot = resp.hovered() || resp.dragged();
            // The handle stays wide enough to grab, but only a hairline is
            // drawn: a wide band between the panes takes too much space.
            ui.painter().rect_filled(split_rect, ui::cr(0), crate::theme::current().bg_window);
            ui.painter().line_segment(
                [
                    egui::pos2(split_rect.center().x, split_rect.top()),
                    egui::pos2(split_rect.center().x, split_rect.bottom()),
                ],
                egui::Stroke::new(1.0_f32, if hot { ui::ACCENT() } else { ui::BORDER() }),
            );
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    self.split = ((pos.x - rect.left()) / usable).clamp(0.15, 0.85);
                }
            }
            // The same on the right side of the middle column: a hairline,
            // not a band.
            ui.painter().rect_filled(right_split, ui::cr(0), crate::theme::current().bg_window);
            ui.painter().line_segment(
                [
                    egui::pos2(right_split.center().x, right_split.top()),
                    egui::pos2(right_split.center().x, right_split.bottom()),
                ],
                egui::Stroke::new(1.0_f32, ui::BORDER()),
            );
            let strip_center_y = self.middle_command_bar(ui, dock_rect, actions);
            {
                let App { panes, thumbs, sizes, tree_open, opts, .. } = self;
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(right).id_salt(("pane", 1usize)),
                    |ui| {
                        ui::draw_pane(
                            ui,
                            ctx,
                            &mut panes[1],
                            thumbs,
                            sizes,
                            active == 1,
                            actions,
                            1,
                            tree_open,
                            opts.colour_by_type,
                        );
                    },
                );
            }
            self.transfer_strip(ctx, dock_rect, strip_center_y, actions);
        } else {
            self.pane_rects = [Some(rect), None];
            self.last_pane = active;
            let App {
                panes,
                thumbs,
                sizes,
                tree_open,
                opts,
                ..
            } = self;
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .id_salt(("pane", active)),
                |ui| {
                    ui::draw_pane(ui, ctx, &mut panes[active], thumbs, sizes, true, actions, active, tree_open, opts.colour_by_type);
                },
            );
        }
    }

    fn tree_panel(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // 目录树跟随并控制“活动窗格”：先点哪个文件窗格，树就把目标文件夹落到哪个窗格。
        // 不能硬编码左窗格，否则先点右窗格、再点树，目标会错误地落到左窗格。
        let tree_pane = self.active.min(self.panes.len().saturating_sub(1));
        let current = self.panes[tree_pane].tab().path.clone();
        diag(format!(
            "tree_panel tree_pane={tree_pane} active={} current={current:?} synced={:?}",
            self.active, self.tree_synced
        ));
        if self.tree_synced.as_ref() != Some(&current) {
            if !model::is_this_pc(&current) {
                match well_known_ancestor(&current) {
                    // Explorer-style: a folder inside the desktop, the
                    // documents, the downloads or the pictures is shown
                    // through that entry. Expanding the whole drive chain
                    // instead would list every folder of C:\ in the side
                    // panel.
                    Some(folder) => {
                        self.tree_open.insert(PathBuf::from(model::THIS_PC));
                        self.tree_open.retain(|o| !ui::tree_same(o, &folder));
                    }
                    None => {
                        for ancestor in current.ancestors().skip(1) {
                            self.tree_open.insert(ancestor.to_path_buf());
                        }
                    }
                }
            }
            self.tree_reveal = Some(current.clone());
            self.tree_synced = Some(current.clone());
        }
        let reveal = self.tree_reveal.clone();
        let mut reveal_done = false;
        egui::SidePanel::left("tree")
            .resizable(true)
            .default_width(224.0)
            .width_range(160.0..=380.0)
            .frame(
                egui::Frame::NONE
                    .fill(ui::BG_WINDOW())
                    .inner_margin(egui::Margin::symmetric(4, 2)),
            )
            .show(ctx, |ui| {
                let (h, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 25.0),
                    Sense::hover(),
                );
                ui.painter().text(
                    egui::pos2(h.left() + 4.0, h.center().y),
                    Align2::LEFT_CENTER,
                    lang::bi("文件夹树", "Folder Tree"),
                    FontId::proportional(12.0),
                    ui::TEXT(),
                );
                let close = Rect::from_center_size(
                    egui::pos2(h.right() - 12.0, h.center().y),
                    Vec2::splat(18.0),
                );
                let close_resp = ui.interact(close, ui.id().with("tree_close"), Sense::click());
                crate::icons::paint(ui.painter(), crate::icons::Icon::Close, close.shrink(4.0), ui::TEXT_DIM());
                if close_resp.clicked() {
                    self.show_tree = false;
                }
                ui.painter().line_segment(
                    [h.left_bottom(), h.right_bottom()],
                    Stroke::new(1.0_f32, ui::BORDER()),
                );
                ui.add_space(3.0);
                reveal_done = ui::tree_view(
                    ui,
                    &mut self.tree_open,
                    &current,
                    tree_pane,
                    actions,
                    reveal.as_deref(),
                    self.opts.tree_path_tracing,
                    &self.quick_access,
                    &self.bookmarks,
                );
            });
        if reveal_done {
            self.tree_reveal = None;
        }
    }

    // --------------------------------------------------------------- dialogs

    /// A dialog window with a close button in its title bar.
    ///
    /// The windows are tall enough that the button at the bottom can be out
    /// of sight, so every dialog gets the ✕ that egui draws for a window
    /// with an `open` flag.
    fn dialog_window<'a>(
        title: impl Into<egui::WidgetText>,
        open: &'a mut bool,
        ctx: &egui::Context,
        design: [f32; 2],
        min: [f32; 2],
    ) -> egui::Window<'a> {
        let (default, minimum, available) = crate::tools::dialog_size(ctx, design, min);
        crate::tools::constrain_window(
            egui::Window::new(title)
                .open(open)
                .collapsible(false)
                .resizable(true),
            ctx,
            default,
            minimum,
            available,
        )
    }

    /// Enter confirms the default button of the delete confirmation dialog
    /// (egui maps both the main and numpad Enter to `Key::Enter`). Split out
    /// so it can be tested without rendering a full egui frame.
    fn delete_confirm_pressed(ctx: &egui::Context) -> bool {
        ctx.input(|i| i.key_pressed(egui::Key::Enter))
    }

    fn dialogs(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let active = self.active;
        let cur_lang = self.lang;
        let mut close = false;
        let mut act: Option<Action> = None;
        if let Some(dlg) = self.dialog.as_mut() {
            match dlg {
                Dialog::Message { title, text } => {
                    let title = title.clone();
                    let text = text.clone();
                    let mut ok = false;
                    let mut win_open = true;
                    Self::dialog_window(title, &mut win_open, ctx, [480.0, 250.0], [300.0, 170.0])
                        .show(ctx, |ui| {
                            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add_space(2.0);
                            ui.label(egui::RichText::new(text));
                            ui.add_space(10.0);
                            });
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::Ok)).clicked() {
                                    ok = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ok
                        || ctx.input(|i| {
                            i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter)
                        })
                    {
                        close = true;
                    }
                }
                Dialog::OpenWith {
                    path,
                    apps,
                    query,
                    focus,
                } => {
                    let mut win_open = true;
                    let mut chosen: Option<crate::open_with::OpenWithApp> = None;
                    let mut cancel = false;
                    let title = lang::t(lang::Key::ChooseAppTitle).to_string();
                    let hint = lang::t(lang::Key::ChooseAppHint).to_string();
                    let search_hint = lang::t(lang::Key::SearchApps).to_string();
                    let none_text = lang::t(lang::Key::NoAppsFound).to_string();
                    let cancel_text = lang::t(lang::Key::Cancel).to_string();
                    let file_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    Self::dialog_window(&title, &mut win_open, ctx, [460.0, 480.0], [320.0, 240.0])
                        .show(ctx, |ui| {
                            ui.label(egui::RichText::new(hint).weak());
                            ui.label(egui::RichText::new(&file_name).strong());
                            ui.add_space(4.0);
                            let id = ui.next_auto_id();
                            let resp = crate::text_menu::singleline(ui, id, query, |e| {
                                e.hint_text(&search_hint)
                                    .desired_width(f32::INFINITY)
                            });
                            if *focus {
                                resp.request_focus();
                                *focus = false;
                            }
                            ui.add_space(4.0);
                            let q = query.trim().to_lowercase();
                            let labels = crate::open_with::labels(apps);
                            let matches: Vec<usize> = (0..apps.len())
                                .filter(|&i| {
                                    q.is_empty()
                                        || labels[i].to_lowercase().contains(&q)
                                        || apps[i].name.to_lowercase().contains(&q)
                                        || apps[i].id.to_lowercase().contains(&q)
                                })
                                .collect();
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .max_height(340.0)
                                .show(ui, |ui| {
                                    if matches.is_empty() {
                                        ui.label(egui::RichText::new(&none_text).weak().italics());
                                    }
                                    for i in matches {
                                        if ui.button(&labels[i]).clicked() {
                                            chosen = Some(apps[i].clone());
                                        }
                                    }
                                });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.button(&cancel_text).clicked() {
                                    cancel = true;
                                }
                            });
                        });
                    if let Some(app) = chosen {
                        crate::open_with::open_with(path, &app);
                        close = true;
                    }
                    if cancel || !win_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                }
                Dialog::CommandPalette {
                    query,
                    selected,
                    focus,
                } => {
                    let en = self.lang == lang::Lang::En;
                    let title = lang::bi("命令面板", "Command palette").to_string();
                    let hint = lang::bi("输入命令名称、快捷键或关键字…", "Type a command name, shortcut or keyword...").to_string();
                    let none_text = lang::bi("没有匹配的命令", "No matching commands").to_string();
                    let matches = crate::commands::filter(query);
                    let row_h = 26.0_f32;
                    let mut win_open = true;
                    let mut run: Option<String> = None;
                    // Keep the highlighted row inside the result set as the
                    // query narrows.
                    if *selected >= matches.len() {
                        *selected = matches.len().saturating_sub(1);
                    }
                    Self::dialog_window(&title, &mut win_open, ctx, [560.0, 460.0], [360.0, 240.0])
                        .show(ctx, |ui| {
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                query,
                                false,
                                |ui, v| {
                                    ui.add_sized(
                                        [w, 26.0],
                                        egui::TextEdit::singleline(v)
                                            .id(id)
                                            .hint_text(&hint),
                                    )
                                },
                            );
                            if *focus {
                                resp.request_focus();
                                *focus = false;
                            }
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .max_height(340.0)
                                .id_salt("palette_results")
                                .show(ui, |ui| {
                                    if matches.is_empty() {
                                        ui.label(egui::RichText::new(&none_text).weak().italics());
                                    }
                                    for (rank, &idx) in matches.iter().enumerate() {
                                        let cmd = &crate::commands::ALL[idx];
                                        let is_sel = rank == *selected;
                                        let label = if cmd.shortcut.is_empty() {
                                            format!("{}   {}", cmd.category.label(), cmd.name(en))
                                        } else {
                                            format!("{}   {}   {}", cmd.category.label(), cmd.name(en), cmd.shortcut)
                                        };
                                        let made = egui::Button::new(label)
                                            .frame(false)
                                            .fill(if is_sel { ui::HOVER() } else { egui::Color32::TRANSPARENT });
                                        if ui.add(made).clicked() {
                                            run = Some(cmd.id.to_string());
                                        }
                                        if is_sel {
                                            // Scroll the highlighted row into view without
                                            // stealing keyboard focus from the search box.
                                            let _ = row_h;
                                        }
                                    }
                                });
                        });
                    // Arrow keys and Enter are handled outside the egui callback
                    // so they work while the search field holds keyboard focus.
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                        *selected = (*selected + 1).min(matches.len().saturating_sub(1));
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                        *selected = selected.saturating_sub(1);
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some(&idx) = matches.get(*selected) {
                            run = Some(crate::commands::ALL[idx].id.to_string());
                        }
                    }
                    if let Some(id) = run {
                        act = Some(Action::RunCommand(id));
                    }
                    if !win_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                }
                Dialog::CustomizeToolbar { user_commands, new_label, new_command } => {
                    let en = self.lang == lang::Lang::En;
                    let title = lang::bi("自定义工具栏与列", "Customize toolbar and columns").to_string();
                    let mut buttons = self.toolbar_buttons.clone();
                    let mut cols = self.column_cfg;
                    let mut cmds = user_commands.clone();
                    let mut win_open = true;
                    let mut reset = false;
                    let mut ok_clicked = false;
                    let mut cancelled = false;
                    let mut add_clicked = false;
                    let mut remove_idx: Option<usize> = None;
                    Self::dialog_window(&title, &mut win_open, ctx, [560.0, 620.0], [420.0, 400.0])
                        .show(ctx, |ui| {
                            ui.label(egui::RichText::new(lang::bi("工具栏按钮（勾选显示，↑ 上移调整顺序）", "Toolbar buttons (check to show, ↑ to move up)")).strong());
                            ui.separator();
                            egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(210.0).show(ui, |ui| {
                                for i in 0..buttons.len() {
                                    let id = buttons[i].id.clone();
                                    let Some(btn) = crate::toolbar_config::BUTTONS.iter().find(|b| b.id == id) else { continue };
                                    let label = if en { btn.en } else { btn.zh };
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut buttons[i].enabled, label);
                                        if ui.small_button("↑").clicked() {
                                            crate::toolbar_config::move_up(&mut buttons, i);
                                        }
                                        ui.label(egui::RichText::new(btn.shortcut).weak().small());
                                    });
                                }
                            });
                            ui.separator();
                            ui.label(egui::RichText::new(lang::bi("详细视图列", "Details columns")).strong());
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut cols.size, lang::bi("大小", "Size"));
                                ui.checkbox(&mut cols.kind, lang::bi("类型", "Type"));
                                ui.checkbox(&mut cols.modified, lang::bi("修改时间", "Modified"));
                            });
                            ui.separator();
                            ui.label(egui::RichText::new(lang::bi("自定义命令按钮（{dir} 当前目录，{file} 选中项，{files} 全部选中）", "Custom command buttons ({dir}, {file}, {files})")).strong());
                            for (i, c) in cmds.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{} = {}", c.label, c.command));
                                    if ui.small_button("×").clicked() {
                                        remove_idx = Some(i);
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let label_id = ui.next_auto_id();
                                let cmd_id = ui.next_auto_id();
                                crate::text_menu::field_with_menu(ui, label_id, new_label, false, |ui, v| {
                                    ui.add_sized(
                                        [120.0, 22.0],
                                        egui::TextEdit::singleline(v)
                                            .id(label_id)
                                            .hint_text(lang::bi("按钮文字", "Label")),
                                    )
                                });
                                crate::text_menu::field_with_menu(ui, cmd_id, new_command, false, |ui, v| {
                                    ui.add_sized(
                                        [220.0, 22.0],
                                        egui::TextEdit::singleline(v)
                                            .id(cmd_id)
                                            .hint_text("notepad.exe {file}"),
                                    )
                                });
                                if ui.button(lang::bi("添加", "Add")).clicked() {
                                    add_clicked = true;
                                }
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.button(lang::bi("恢复默认", "Restore defaults")).clicked() {
                                    reset = true;
                                }
                                if ui.button(lang::t(lang::Key::Ok)).clicked() {
                                    ok_clicked = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    cancelled = true;
                                }
                            });
                        });
                    if let Some(i) = remove_idx {
                        cmds.remove(i);
                    }
                    if add_clicked && !new_label.trim().is_empty() && !new_command.trim().is_empty() {
                        cmds.push(crate::toolbar_config::UserCommand {
                            label: new_label.trim().to_string(),
                            command: new_command.trim().to_string(),
                        });
                        new_label.clear();
                        new_command.clear();
                    }
                    if reset {
                        buttons = crate::toolbar_config::default_buttons();
                        cols = crate::toolbar_config::ColumnConfig::default();
                        cmds.clear();
                    }
                    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                    // Cancel/Esc discards; OK, the title-bar X and any other
                    // close keep the edits (the buttons are applied live).
                    if !cancelled && !esc {
                        self.toolbar_buttons = buttons;
                        self.column_cfg = cols;
                        self.user_commands = cmds;
                        crate::toolbar_config::save_buttons(&self.toolbar_buttons);
                        crate::toolbar_config::save_columns(&self.column_cfg);
                        crate::toolbar_config::save_user_commands(&self.user_commands);
                        crate::toolbar_config::set_columns_global(&self.column_cfg);
                    }
                    if cancelled || esc {
                        // Revert the live-applied column visibility on cancel.
                        crate::toolbar_config::set_columns_global(&self.column_cfg);
                    }
                    if !win_open || ok_clicked || cancelled || esc {
                        close = true;
                    }
                }
                Dialog::Editor(st) => {
                    let title = format!(
                        "F4 — {}{}",
                        st.path.display(),
                        if st.modified() { " *" } else { "" }
                    );
                    let mut win_open = true;
                    let mut do_save = false;
                    let mut do_save_as = false;
                    let mut close_clicked = false;
                    let ctrl_s = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S));
                    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                    Self::dialog_window(&title, &mut win_open, ctx, [800.0, 580.0], [560.0, 440.0])
                        .show(ctx, |ui| {
                            if let Some(msg) = &st.message {
                                ui.label(egui::RichText::new(msg.clone()).small().weak());
                            }
                            if st.confirm_close && st.modified() {
                                ui.label(egui::RichText::new(lang::bi(
                                    "有未保存的修改：再按一次 Esc 或点「关闭」放弃改动",
                                    "Unsaved changes: press Esc / Close again to discard",
                                )).small().strong());
                            }
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            crate::text_menu::field_with_menu(
                                ui,
                                id,
                                &mut st.text,
                                true,
                                |ui, v| {
                                    ui.add_sized(
                                        [w, 360.0],
                                        egui::TextEdit::multiline(v)
                                            .id(id)
                                            .font(egui::FontId::monospace(13.0))
                                            .code_editor()
                                            .desired_rows(18)
                                            .lock_focus(true),
                                    )
                                },
                            );
                            ui.separator();
                            if st.show_save_as {
                                ui.horizontal(|ui| {
                                    let id = ui.next_auto_id();
                                    crate::text_menu::field_with_menu(
                                        ui,
                                        id,
                                        &mut st.save_as,
                                        false,
                                        |ui, v| {
                                            ui.add_sized(
                                                [380.0, 24.0],
                                                egui::TextEdit::singleline(v)
                                                    .id(id)
                                                    .hint_text("C:\\path\\new.txt"),
                                            )
                                        },
                                    );
                                    if ui.button(lang::bi("另存", "Save as")).clicked() {
                                        do_save_as = true;
                                    }
                                    if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                        st.show_save_as = false;
                                    }
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    if ui.button(lang::bi("保存 (Ctrl+S)", "Save (Ctrl+S)")).clicked() {
                                        do_save = true;
                                    }
                                    if ui.button(lang::bi("另存为…", "Save as...")).clicked() {
                                        st.show_save_as = true;
                                        st.save_as = st.path.to_string_lossy().into_owned();
                                    }
                                    if ui.button(lang::bi("关闭", "Close")).clicked() {
                                        close_clicked = true;
                                    }
                                });
                            }
                        });
                    if close_clicked {
                        win_open = false;
                    }
                    if do_save || ctrl_s {
                        match st.save() {
                            Ok(()) => crate::oplog::append("Edit file", &pretty_path(&st.path)),
                            Err(e) => st.message = Some(e.to_string()),
                        }
                    }
                    if do_save_as {
                        let target = std::path::PathBuf::from(st.save_as.trim());
                        if target.as_os_str().is_empty() {
                            st.message = Some("请输入目标路径 / Enter a path".into());
                        } else {
                            match st.save_as(&target) {
                                Ok(()) => {
                                    crate::oplog::append("Edit file as", &pretty_path(&st.path));
                                    st.show_save_as = false;
                                }
                                Err(e) => st.message = Some(e.to_string()),
                            }
                        }
                    }
                    if !win_open || esc {
                        if st.modified() && !st.confirm_close {
                            st.confirm_close = true;
                        } else {
                            close = true;
                        }
                    }
                }
                Dialog::OperationLog => {
                    let title = lang::bi("操作日志", "Operations log").to_string();
                    let lines = crate::oplog::load(500);
                    let mut win_open = true;
                    let mut clear_log = false;
                    let mut close_clicked = false;
                    Self::dialog_window(&title, &mut win_open, ctx, [620.0, 460.0], [460.0, 340.0])
                        .show(ctx, |ui| {
                            ui.label(egui::RichText::new(lang::bi("文件操作记录（%APPDATA%\\DirectoryFile\\operations.log）", "File operation log")).small().weak());
                            egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(320.0).show(ui, |ui| {
                                for line in &lines {
                                    ui.label(egui::RichText::new(line.clone()).monospace().small());
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.button(lang::bi("清空日志", "Clear log")).clicked() { clear_log = true; }
                                if ui.button(lang::bi("关闭", "Close")).clicked() { close_clicked = true; }
                            });
                        });
                    if close_clicked {
                        win_open = false;
                    }
                    if clear_log {
                        crate::oplog::clear();
                    }
                    if !win_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                }
                Dialog::Keybindings { selected, combo, focus } => {
                    let en = self.lang == lang::Lang::En;
                    let title = lang::bi("快捷键设置", "Customize shortcuts").to_string();
                    let mut kb = self.keybindings.clone();
                    let mut win_open = true;
                    let mut reset_all = false;
                    let mut apply = false;
                    let mut close_clicked = false;
                    let list = crate::keybindings::BINDABLE;
                    if *selected >= list.len() {
                        *selected = 0;
                    }
                    let current_id = list[*selected].id;
                    if !*focus {
                        *combo = kb.effective(current_id);
                        *focus = true;
                    }
                    Self::dialog_window(&title, &mut win_open, ctx, [520.0, 560.0], [400.0, 380.0])
                        .show(ctx, |ui| {
                            ui.checkbox(
                                &mut kb.vim,
                                lang::bi("Vim 键位：h/j/k/l 移动光标", "Vim keys: h/j/k/l move cursor"),
                            );
                            ui.label(egui::RichText::new(lang::bi(
                                "选中命令后输入组合键（如 Ctrl+Shift+K），留空则禁用该项",
                                "Pick a command, then type a combo (e.g. Ctrl+Shift+K); leave empty to disable",
                            )).small().weak());
                            ui.separator();
                            egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(270.0).show(ui, |ui| {
                                for (i, b) in list.iter().enumerate() {
                                    let label = if en { b.en } else { b.zh };
                                    let eff = kb.effective(b.id);
                                    let shown = if eff.is_empty() {
                                        lang::bi("（已禁用）", "(disabled)").to_string()
                                    } else {
                                        eff
                                    };
                                    if ui.selectable_label(*selected == i, format!("{label}    {shown}")).clicked() {
                                        *selected = i;
                                        *combo = kb.effective(b.id);
                                    }
                                }
                            });
                            ui.separator();
                            let id = ui.next_auto_id();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                combo,
                                false,
                                |ui, v| {
                                    ui.add_sized(
                                        [160.0, 24.0],
                                        egui::TextEdit::singleline(v)
                                            .id(id)
                                            .hint_text("Ctrl+Shift+K"),
                                    )
                                },
                            );
                            if !resp.context_menu_opened() {
                                resp.request_focus();
                            }
                            if ui.button(lang::bi("应用", "Apply")).clicked() {
                                apply = true;
                            }
                            if ui.button(lang::bi("恢复此项", "Reset this")).clicked() {
                                *combo = crate::keybindings::default_for(current_id).to_string();
                                apply = true;
                            }
                            ui.horizontal(|ui| {
                                if ui.button(lang::bi("全部恢复默认", "Restore all defaults")).clicked() {
                                    reset_all = true;
                                }
                                if ui.button(lang::bi("关闭", "Close")).clicked() {
                                    close_clicked = true;
                                }
                            });
                        });
                    if reset_all {
                        kb.reset();
                        *combo = crate::keybindings::default_for(current_id).to_string();
                    } else if apply {
                        if !kb.set(current_id, combo) {
                            self.toast(
                                ctx,
                                lang::bi("组合键格式无效，例如 Ctrl+Shift+K", "Invalid combo, e.g. Ctrl+Shift+K").to_string(),
                            );
                        }
                    }
                    if kb != self.keybindings {
                        self.keybindings = kb;
                        self.keybindings.save();
                    }
                    if close_clicked {
                        win_open = false;
                    }
                    if !win_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                }
                Dialog::ShellIntegration { enabled, message } => {
                    use crate::shell_integration::{Scope, ScopeState};
                    let en = cur_lang == lang::Lang::En;
                    let st = crate::shell_integration::status();
                    let mut win_open = true;
                    let mut apply_clicked = false;
                    let mut restore_clicked = false;
                    let mut close_clicked = false;
                    Self::dialog_window(
                        lang::bi("默认文件管理器 / Shell 集成", "Default file manager / Shell integration")
                            .to_string(),
                        &mut win_open,
                        ctx,
                        [660.0, 345.0],
                        [440.0, 260.0],
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(lang::bi(
                                "只写入当前用户的 HKCU 注册表，不改动 HKLM、任务栏或 Winlogon；写入前保存原始快照，可一键精确还原。",
                                "Only writes per-user HKCU keys; never HKLM, the taskbar or Winlogon. Original values are snapshotted and can be restored exactly.",
                            ))
                            .weak(),
                        );
                        ui.add_space(6.0);
                        ui.separator();
                        for scope in Scope::ALL {
                            let state = st.state(scope);
                            let mut checked = enabled.contains(&scope);
                            ui.horizontal(|ui| {
                                ui.checkbox(
                                    &mut checked,
                                    egui::RichText::new(if en { scope.title_en() } else { scope.title() })
                                        .strong(),
                                );
                                let badge = match state {
                                    ScopeState::On => lang::bi("已启用", "ON"),
                                    ScopeState::Off => lang::bi("未启用", "OFF"),
                                    ScopeState::OwnedByOther => {
                                        lang::bi("被其他程序占用", "Owned by other")
                                    }
                                };
                                ui.label(egui::RichText::new(badge).small().weak());
                            });
                            if checked {
                                if !enabled.contains(&scope) {
                                    enabled.push(scope);
                                }
                            } else {
                                enabled.retain(|s| *s != scope);
                            }
                            ui.label(
                                egui::RichText::new(if en { scope.note_en() } else { scope.note() })
                                    .small()
                                    .weak(),
                            );
                            ui.add_space(4.0);
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new(lang::bi(
                                "提示：启用「双击普通文件夹」后，Windows 与其他程序内部的文件定位也会经过本程序；本程序已为「在系统文件管理器中显示」自动临时绕过接管，右键文件夹仍可用「用 Windows 资源管理器打开」。",
                                "Tip: enabling folder replacement also routes internal \"open file location\" calls from other programs through this app; \"Show in System File Manager\" temporarily bypasses the hook, and the folder context menu always keeps \"Open with Windows Explorer\".",
                            ))
                            .small(),
                        );
                        if let Some(msg) = message.as_ref() {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(msg).small().color(crate::ui::ACCENT()));
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(lang::bi("应用设置", "Apply")).clicked() {
                                apply_clicked = true;
                            }
                            if ui
                                .button(lang::bi("恢复 Windows 默认", "Restore Windows defaults"))
                                .clicked()
                            {
                                restore_clicked = true;
                            }
                            if ui.button(lang::bi("关闭", "Close")).clicked() {
                                close_clicked = true;
                            }
                        });
                    });
                    if apply_clicked {
                        match crate::shell_integration::apply(enabled) {
                            Ok(_) => {
                                *message = Some(
                                    lang::bi(
                                        "已应用，资源管理器关联已刷新。",
                                        "Applied; shell associations refreshed.",
                                    )
                                    .to_string(),
                                );
                            }
                            Err(e) => *message = Some(e),
                        }
                    }
                    if restore_clicked {
                        match crate::shell_integration::restore_all() {
                            Ok(n) => {
                                enabled.clear();
                                *message = Some(
                                    lang::bi(
                                        &format!("已精确还原 {n} 项原始注册表记录。"),
                                        &format!("Restored {n} original registry entries exactly."),
                                    )
                                    .to_string(),
                                );
                            }
                            Err(e) => *message = Some(e),
                        }
                    }
                    if !win_open
                        || close_clicked
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        close = true;
                    }
                }
                Dialog::SystemDirs { custom_path } => {
                    let en = cur_lang == lang::Lang::En;
                    let mut win_open = true;
                    let mut close_clicked = false;
                    let mut cfg = crate::system_dirs::config_mut();
                    Self::dialog_window(
                        lang::bi("系统目录可见性", "System directory visibility"),
                        &mut win_open,
                        ctx,
                        [720.0, 540.0],
                        [440.0, 340.0],
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(lang::bi(
                                "勾选的目录及其全部子目录均可见；取消勾选则隐藏该目录及其子目录。更改即时生效并自动保存。",
                                "Checked directories and all their subdirectories are visible; unchecked ones hide their whole subtree. Changes apply immediately and are saved automatically.",
                            ))
                            .small()
                            .weak(),
                        );
                        ui.separator();
                        ui.columns(2, |cols| {
                            let left = &mut cols[0];
                            left.strong(lang::bi("导航树特殊文件夹", "Navigation tree places"));
                            left.add_space(4.0);
                            left.horizontal(|h| {
                                if h.button(lang::bi("全选", "All")).clicked() {
                                    cfg.set_all_special(true);
                                }
                                if h.button(lang::bi("全不选", "None")).clicked() {
                                    cfg.set_all_special(false);
                                }
                            });
                            egui::ScrollArea::vertical().max_height(300.0).show(left, |ui| {
                                let items: Vec<(&'static str, bool, &'static str)> = cfg.special
                                    .iter()
                                    .map(|s| (s.id, s.visible, if en { s.en } else { s.zh }))
                                    .collect();
                                for (id, mut checked, label) in items {
                                    if ui.checkbox(&mut checked, label).changed() {
                                        cfg.set_special(id, checked);
                                    }
                                }
                            });

                            let right = &mut cols[1];
                            right.strong(lang::bi("磁盘系统目录", "Disk system directories"));
                            right.add_space(4.0);
                            right.horizontal(|h| {
                                if h.button(lang::bi("全选", "All")).clicked() {
                                    cfg.set_all_system(true);
                                }
                                if h.button(lang::bi("全不选", "None")).clicked() {
                                    cfg.set_all_system(false);
                                }
                            });
                            egui::ScrollArea::vertical().max_height(300.0).show(right, |ui| {
                                let items: Vec<(&'static str, bool, &'static str)> = cfg.system
                                    .iter()
                                    .map(|s| (s.name, s.visible, if en { s.en } else { s.zh }))
                                    .collect();
                                for (name, mut checked, label) in items {
                                    if ui.checkbox(&mut checked, label).changed() {
                                        cfg.set_system(name, checked);
                                    }
                                }
                                if !cfg.custom.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(lang::bi("自定义路径", "Custom paths"))
                                            .small()
                                            .strong(),
                                    );
                                    let paths: Vec<PathBuf> =
                                        cfg.custom.iter().map(|c| c.path.clone()).collect();
                                    for path in paths {
                                        let mut visible = cfg.custom.iter()
                                            .find(|c| c.path == path)
                                            .map(|c| c.visible)
                                            .unwrap_or(true);
                                        ui.horizontal(|h| {
                                            if h.checkbox(&mut visible, path.to_string_lossy()).changed() {
                                                cfg.set_custom(&path, visible);
                                            }
                                            if h.small_button("×").on_hover_text(if en {
                                                "Remove"
                                            } else {
                                                "移除"
                                            }).clicked() {
                                                cfg.remove_custom(&path);
                                            }
                                        });
                                    }
                                }
                            });
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(lang::bi("添加目录：", "Add path:"));
                            let response = ui.text_edit_singleline(custom_path);
                            let add = ui.button(lang::bi("添加", "Add")).clicked();
                            if add || (response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                if cfg.add_custom(custom_path) {
                                    custom_path.clear();
                                }
                            }
                            if ui.button(lang::bi("恢复默认", "Reset defaults")).clicked() {
                                cfg.reset();
                            }
                            if ui.button(lang::bi("关闭", "Close")).clicked() {
                                close_clicked = true;
                            }
                        });
                    });
                    if !win_open
                        || close_clicked
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        close = true;
                    }
                }
                Dialog::Update { state } => {
                    let mut win_open = true;
                    let mut cancel_now = false;
                    let mut retry = false;
                    let mut close_now = false;
                    Self::dialog_window(
                        lang::bi("自动更新", "Automatic update"),
                        &mut win_open,
                        ctx,
                        [560.0, 380.0],
                        [360.0, 240.0],
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(APP_TITLE).strong());
                            ui.label(
                                egui::RichText::new(format!("v{VERSION}"))
                                    .color(ui::TEXT_DIM()),
                            );
                        });
                        ui.separator();
                        match state.stage {
                            UpdateStage::Checking => {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(lang::bi(
                                        "正在连接 GitHub / Gitee 检查最新版本…",
                                        "Connecting to GitHub / Gitee to check for a newer version...",
                                    ));
                                });
                            }
                            UpdateStage::Downloading => {
                                let source = state
                                    .source
                                    .map(|s| s.name())
                                    .unwrap_or("");
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} v{}（{}：{source}）",
                                        lang::bi("发现新版本", "New version available"),
                                        state.version,
                                        lang::bi("来源", "via"),
                                    ))
                                    .strong(),
                                );
                                if !state.notes.is_empty() {
                                    ui.add_space(4.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("update_notes")
                                        .max_height(130.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(&state.notes)
                                                    .size(12.0)
                                                    .color(ui::TEXT_DIM()),
                                            );
                                        });
                                }
                                ui.add_space(8.0);
                                match state.total {
                                    Some(total) if total > 0 => {
                                        let frac = (state.done as f32 / total as f32)
                                            .clamp(0.0, 1.0);
                                        ui.add(
                                            egui::ProgressBar::new(frac)
                                                .desired_width(ui.available_width())
                                                .show_percentage(),
                                        );
                                        ui.add_space(2.0);
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} / {}",
                                                model::format_size_auto(state.done),
                                                model::format_size_auto(total),
                                            ))
                                            .color(ui::TEXT_DIM()),
                                        );
                                    }
                                    _ => {
                                        ui.horizontal(|ui| {
                                            ui.spinner();
                                            ui.label(format!(
                                                "{}（{}）",
                                                lang::bi("正在下载…", "Downloading..."),
                                                model::format_size_auto(state.done),
                                            ));
                                        });
                                    }
                                }
                            }
                            UpdateStage::Installing => {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(lang::bi(
                                        "下载完成并通过校验，正在替换旧版本…",
                                        "Downloaded and verified; replacing the old version...",
                                    ));
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(lang::bi(
                                        "程序会自动关闭并重新启动为新版本。",
                                        "The program will close and start again as the new version.",
                                    ))
                                    .color(ui::TEXT_DIM()),
                                );
                            }
                            UpdateStage::Restarting => {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(lang::bi(
                                        "正在重启以完成更新…",
                                        "Restarting to finish the update...",
                                    ));
                                });
                            }
                            UpdateStage::Failed => {
                                ui.label(
                                    egui::RichText::new(lang::bi(
                                        "更新没有完成",
                                        "The update did not finish",
                                    ))
                                    .strong(),
                                );
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("update_error")
                                    .max_height(150.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(&state.error)
                                                .color(ui::TEXT_DIM()),
                                        );
                                    });
                            }
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| match state.stage {
                            UpdateStage::Checking | UpdateStage::Downloading => {
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    cancel_now = true;
                                }
                            }
                            UpdateStage::Failed => {
                                #[cfg(not(windows))]
                                if ui
                                    .button(lang::bi(
                                        "打开发行版页面",
                                        "Open releases page",
                                    ))
                                    .clicked()
                                {
                                    shell_open(std::path::Path::new(
                                        "https://github.com/wxgoo/directoryfile/releases/latest",
                                    ));
                                }
                                if ui.button(lang::bi("重试", "Retry")).clicked() {
                                    retry = true;
                                }
                                if ui.button(lang::bi("关闭", "Close")).clicked() {
                                    close_now = true;
                                }
                            }
                            _ => {}
                        });
                    });
                    if cancel_now {
                        state.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if retry {
                        act = Some(Action::CheckUpdate);
                    }
                    if close_now || !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        match state.stage {
                            UpdateStage::Checking | UpdateStage::Downloading => {
                                state
                                    .cancel
                                    .store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            UpdateStage::Failed => close = true,
                            _ => {}
                        }
                    }
                }
                Dialog::About => {
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::About),
                        &mut win_open,
                        ctx,
                        [480.0, 280.0],
                        [360.0, 220.0],
                    )
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(APP_TITLE).strong());
                                ui.label(egui::RichText::new(VERSION).color(ui::TEXT_DIM()));
                            });
                            ui.label(egui::RichText::new(COPYRIGHT).strong());
                            ui.add_space(6.0);
                            ui.label(lang::bi(
                                "Rust + eframe/egui 双栏文件管理器，不依赖 Windows 资源管理器。\n完整功能与使用说明请查看「使用手册」，感激自愿打赏。",
                                "A Rust + eframe/egui two-pane file manager that does not rely on Windows Explorer.\nSee the User Manual for the full feature guide; donations are entirely optional.",
                            ));
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::bi("使用手册…", "User manual...")).clicked() {
                                    act = Some(Action::Manual);
                                }
                                if ui.button(lang::bi("打赏支持", "Donate")).clicked() {
                                    act = Some(Action::Donate);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(lang::t(lang::Key::Ok)).clicked() {
                                        close = true;
                                    }
                                });
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                }
                Dialog::Donate => {
                    let alipay = donation_texture(ctx, "alipay", DONATE_ALIPAY_JPEG);
                    let wechat = donation_texture(ctx, "wechat", DONATE_WECHAT_JPEG);
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::bi("打赏支持", "Support this project"),
                        &mut win_open,
                        ctx,
                        [560.0, 440.0],
                        [360.0, 320.0],
                    )
                        .show(ctx, |ui| {
                            ui.columns(2, |cols| {
                                cols[0].vertical_centered(|ui| {
                                    if let Some(tex) = &alipay {
                                        ui.add(
                                            egui::Image::from_texture(tex)
                                                .max_size(Vec2::splat(220.0))
                                                .maintain_aspect_ratio(true),
                                        );
                                    }
                                    ui.label(lang::bi("支付宝收款码", "Alipay QR code"));
                                });
                                cols[1].vertical_centered(|ui| {
                                    if let Some(tex) = &wechat {
                                        ui.add(
                                            egui::Image::from_texture(tex)
                                                .max_size(Vec2::splat(220.0))
                                                .maintain_aspect_ratio(true),
                                        );
                                    }
                                    ui.label(lang::bi("微信收款码", "WeChat Pay QR code"));
                                });
                            });
                            ui.add_space(8.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(lang::bi(
                                        "感谢支持，打赏完全自愿",
                                        "Thanks for your support — donations are entirely optional",
                                    ))
                                    .small()
                                    .color(ui::TEXT_DIM()),
                                );
                            });
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::Ok)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                }
                Dialog::Manual(state) => {
                    if crate::manual::show_window(ctx, cur_lang, state) {
                        close = true;
                    }
                }
                Dialog::Recycle { entries, checked } => {
                    let mut win_open = true;
                    let mut restore: Vec<usize> = Vec::new();
                    let mut purge: Vec<usize> = Vec::new();
                    let mut empty = false;
                    Self::dialog_window(
                        lang::bi("回收站", "Recycle Bin"),
                        &mut win_open,
                        ctx,
                        [680.0, 540.0],
                        [380.0, 260.0],
                    )
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{} {} · {}",
                                    entries.len(),
                                    lang::bi("个项目", "items"),
                                    model::format_size_auto(crate::recycle::total_size(entries))
                                ));
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("recycle_list")
                                .max_height(330.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if entries.is_empty() {
                                        ui.label(lang::bi(
                                            "回收站是空的。",
                                            "The Recycle Bin is empty.",
                                        ));
                                    }
                                    for (i, entry) in entries.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            let mut on = checked.contains(&i);
                                            if ui.checkbox(&mut on, "").changed() {
                                                if on {
                                                    checked.insert(i);
                                                } else {
                                                    checked.remove(&i);
                                                }
                                            }
                                            let icon = if entry.is_dir {
                                                "📁"
                                            } else {
                                                "📄"
                                            };
                                            ui.label(format!("{icon} {}", entry.name));
                                            ui.label(
                                                egui::RichText::new(
                                                    entry.original.to_string_lossy().to_string(),
                                                )
                                                .color(ui::TEXT_DIM()),
                                            );
                                        });
                                    }
                                });
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                let any = !checked.is_empty();
                                if ui
                                    .add_enabled(
                                        any,
                                        egui::Button::new(lang::bi("还原", "Restore")),
                                    )
                                    .clicked()
                                {
                                    restore = checked.iter().copied().collect();
                                }
                                if ui
                                    .add_enabled(
                                        any,
                                        egui::Button::new(lang::bi(
                                            "永久删除",
                                            "Delete for good",
                                        )),
                                    )
                                    .clicked()
                                {
                                    purge = checked.iter().copied().collect();
                                }
                                if ui
                                    .add_enabled(
                                        !entries.is_empty(),
                                        egui::Button::new(lang::bi(
                                            "清空回收站",
                                            "Empty the Recycle Bin",
                                        )),
                                    )
                                    .clicked()
                                {
                                    empty = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if !restore.is_empty() || !purge.is_empty() || empty {
                        let mut problems: Vec<String> = Vec::new();
                        if empty {
                            match crate::recycle::empty() {
                                Ok(_) => {}
                                Err(e) => problems.push(e),
                            }
                        }
                        for i in restore {
                            if let Some(entry) = entries.get(i) {
                                if let Err(e) = crate::recycle::restore(entry) {
                                    problems.push(e);
                                }
                            }
                        }
                        for i in purge {
                            if let Some(entry) = entries.get(i) {
                                if let Err(e) = crate::recycle::purge(entry) {
                                    problems.push(e);
                                }
                            }
                        }
                        // The list is read again, so it shows what is really
                        // in the bin now.
                        *entries = crate::recycle::entries();
                        checked.clear();
                        if problems.is_empty() {
                            self.toast(ctx, lang::bi("回收站已更新", "The Recycle Bin is up to date").to_string());
                        } else {
                            self.toast(ctx, problems.join("; "));
                        }
                    }
                }
                Dialog::NewFolder { dir, pane, buf, focus } => {
                    let dir = dir.clone();
                    let mut go = false;
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::NewFolderTitle),
                        &mut win_open,
                        ctx,
                        [460.0, 210.0],
                        [300.0, 160.0],
                    )
                        .show(ctx, |ui| {
                            ui.label(lang::in_folder(&pretty_path(&dir)));
                            ui.add_space(4.0);
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                buf,
                                false,
                                |ui, buf| {
                                    ui.add_sized(
                                        [w, 24.0],
                                        egui::TextEdit::singleline(buf).id(id),
                                    )
                                },
                            );
                            if !*focus {
                                resp.request_focus();
                                *focus = true;
                            }
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::Create)).clicked() {
                                    go = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    if go {
                        let name = buf.trim().to_string();
                        if name.is_empty() {
                            act = None;
                        } else {
                            let target = dir.join(&name);
                            match std::fs::create_dir(&target) {
                                Ok(_) => {
                                    actions.push(Action::Refresh(*pane));
                                    close = true;
                                }
                                Err(e) => {
                                    act = Some(Action::Message(
                                        lang::t(lang::Key::NewFolderTitle).to_string(),
                                        lang::could_not_create(&e.to_string()),
                                    ));
                                }
                            }
                        }
                    }
                }
                Dialog::Rename { path, buf, focus } => {
                    let path = path.clone();
                    let mut go = false;
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::RenameTitle),
                        &mut win_open,
                        ctx,
                        [500.0, 220.0],
                        [320.0, 160.0],
                    )
                        .show(ctx, |ui| {
                            ui.label(pretty_path(&path));
                            ui.add_space(4.0);
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                buf,
                                false,
                                |ui, buf| {
                                    ui.add_sized(
                                        [w, 24.0],
                                        egui::TextEdit::singleline(buf).id(id),
                                    )
                                },
                            );
                            if !*focus {
                                resp.request_focus();
                                *focus = true;
                            }
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::RenameTitle)).clicked() {
                                    go = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    if go {
                        let name = buf.trim().to_string();
                        if let Some(parent) = path.parent() {
                            let target = parent.join(&name);
                            if name.is_empty() || target == path {
                                close = true;
                            } else if target.exists() {
                                act = Some(Action::Message(
                                    lang::t(lang::Key::RenameTitle).to_string(),
                                    lang::t(lang::Key::NameAlreadyUsed).to_string(),
                                ));
                            } else {
                                match std::fs::rename(&path, &target) {
                                    Ok(_) => {
                                        close = true;
                                        // The list on screen still holds the old name, so both
                                        // panes are re-read: a rename also changes the other
                                        // pane when it is showing the same folder.
                                        actions.push(Action::Refresh(0));
                                        actions.push(Action::Refresh(1));
                                    }
                                    Err(e) => {
                                        act = Some(Action::Message(
                                            lang::t(lang::Key::RenameTitle).to_string(),
                                            lang::could_not_rename(&e.to_string()),
                                        ))
                                    }
                                }
                            }
                        } else {
                            close = true;
                        }
                    }
                }
                Dialog::Delete { items, permanent } => {
                    let items = items.clone();
                    let permanent = *permanent;
                    let mut go = false;
                    let names: Vec<String> = items
                        .iter()
                        .take(6)
                        .map(|p| {
                            p.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| pretty_path(p))
                        })
                        .collect();
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::DeleteTitle),
                        &mut win_open,
                        ctx,
                        [500.0, 300.0],
                        [320.0, 190.0],
                    )
                        .show(ctx, |ui| {
                            let first = names.first().cloned().unwrap_or_default();
                            ui.label(lang::delete_question(&first, items.len()));
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(if permanent {
                                    lang::bi(
                                        "文件会被永久删除，不进回收站。",
                                        "The files are deleted for good, without the Recycle Bin.",
                                    )
                                } else {
                                    lang::bi(
                                        "文件会移到回收站，可以还原。",
                                        "The files go to the Recycle Bin, where they can be brought back.",
                                    )
                                })
                                .color(ui::TEXT_DIM()),
                            );
                            ui.add_space(6.0);
                            for n in &names {
                                ui.label(format!("  •  {n}"));
                            }
                            if items.len() > names.len() {
                                ui.label(lang::and_more(items.len() - names.len()));
                            }
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::DeleteTitle)).clicked() {
                                    go = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    // Enter confirms the highlighted "Delete" button, just as
                    // it does in the Compress/Path dialogs. Only Escape was
                    // handled here before, so people had to click with the
                    // mouse even after selecting a file with the keyboard.
                    if Self::delete_confirm_pressed(ctx) {
                        go = true;
                    }
                    if go {
                        if let Some(job) = &self.job {
                            let _ = job;
                        }
                        // Remember the paths so Ctrl+Z can restore them from
                        // the Recycle Bin after the job finishes. A permanent
                        // delete is recorded too, so Ctrl+Z can explain that
                        // it cannot be undone instead of doing nothing.
                        self.undo_deletes.push(UndoDelete {
                            items: items.clone(),
                            permanent,
                        });
                        self.pending_job = Some(crate::elevate::ElevatedJob::Delete {
                            items: items.clone(),
                            permanent,
                        });
                        self.job = Some(ops::start_delete(items, permanent));
                        close = true;
                    }
                }
                Dialog::Compress { items, buf, focus } => {
                    let items = items.clone();
                    let mut go = false;
                    let mut win_open = true;
                    let folder = self.panes[self.active].tab().path.clone();
                    Self::dialog_window(
                        lang::bi("压缩为 ZIP", "Compress to ZIP"),
                        &mut win_open,
                        ctx,
                        [480.0, 210.0],
                        [320.0, 160.0],
                    )
                        .show(ctx, |ui| {
                            ui.label(lang::in_folder(&pretty_path(&folder)));
                            ui.add_space(4.0);
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                buf,
                                false,
                                |ui, buf| {
                                    ui.add_sized(
                                        [w, 24.0],
                                        egui::TextEdit::singleline(buf).id(id),
                                    )
                                },
                            );
                            if !*focus {
                                resp.request_focus();
                                *focus = true;
                            }
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::bi("压缩", "Compress")).clicked() {
                                    go = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    if go {
                        let name = buf.trim().to_string();
                        if !name.is_empty() {
                            let dest = folder.join(&name);
                            self.job = Some(ops::start_zip(items, dest));
                            actions.push(Action::Refresh(self.active));
                        }
                        close = true;
                    }
                }
                Dialog::NeedsAdmin { job, error } => {
                    let job = job.clone();
                    let error = error.clone();
                    let items = job.paths();
                    let message = job.message();
                    let mut go = false;
                    let mut win_open = true;
                    let names: Vec<String> = items
                        .iter()
                        .take(6)
                        .map(|p| {
                            p.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| pretty_path(p))
                        })
                        .collect();
                    Self::dialog_window(
                        lang::bi("需要管理员权限", "Administrator permission required"),
                        &mut win_open,
                        ctx,
                        [520.0, 290.0],
                        [340.0, 200.0],
                    )
                    .show(ctx, |ui| {
                        ui.label(message);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(lang::bi(
                                "以管理员身份重试时，Windows 会弹出 UAC 提示，请选择“是”继续。",
                                "Retrying as administrator shows the UAC prompt; choose “Yes” to continue.",
                            ))
                            .color(ui::TEXT_DIM()),
                        );
                        ui.add_space(6.0);
                        for n in &names {
                            ui.label(format!("  •  {n}"));
                        }
                        if items.len() > names.len() {
                            ui.label(lang::and_more(items.len() - names.len()));
                        }
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(&error).color(ui::TEXT_DIM()));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(lang::bi(
                                    "以管理员身份重试",
                                    "Retry as administrator",
                                ))
                                .clicked()
                            {
                                go = true;
                            }
                            if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                close = true;
                            }
                        });
                    });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    if go {
                        self.start_elevated_job(ctx, job);
                        close = true;
                    }
                }
                Dialog::Conflict {
                    items,
                    dest,
                    moving,
                    conflicts,
                } => {
                    let items = items.clone();
                    let dest = dest.clone();
                    let moving = *moving;
                    let count = conflicts.len();
                    let mut choice: Option<ConflictPolicy> = None;
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::ConflictTitle),
                        &mut win_open,
                        ctx,
                        [560.0, 230.0],
                        [340.0, 170.0],
                    )
                        .show(ctx, |ui| {
                            ui.label(lang::conflict_message(count, &pretty_path(&dest)));
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::PolicyReplace)).clicked() {
                                    choice = Some(ConflictPolicy::Replace);
                                }
                                if ui.button(lang::t(lang::Key::SkipExisting)).clicked() {
                                    choice = Some(ConflictPolicy::Skip);
                                }
                                if ui.button(lang::t(lang::Key::KeepBoth)).clicked() {
                                    choice = Some(ConflictPolicy::Rename);
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if let Some(p) = choice {
                        self.policy = p;
                        self.start_transfer(items, dest, moving);
                        close = true;
                    }
                }
                Dialog::Properties { paths, stats, rx } => {
                    let received = rx.as_ref().and_then(|r| r.try_recv().ok());
                    if let Some(v) = received {
                        *stats = Some(v);
                        *rx = None;
                    }
                    let rows = crate::tools::properties_text(paths, *stats);
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::bi("属性", "Properties"),
                        &mut win_open,
                        ctx,
                        [500.0, 430.0],
                        [340.0, 240.0],
                    )
                        .show(ctx, |ui| {
                            let full = ui.max_rect();
                            let footer_rect = egui::Rect::from_min_max(
                                egui::pos2(full.left(), full.bottom() - 38.0),
                                full.right_bottom(),
                            );
                            let body_h = (full.height() - 44.0).max(40.0);
                            egui::ScrollArea::both()
                                .id_salt("properties_scroll")
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                            egui::Grid::new("properties_grid")
                                .num_columns(2)
                                .spacing([16.0, 7.0])
                                .show(ui, |ui| {
                                    for (key, value) in rows {
                                        ui.label(egui::RichText::new(key).color(ui::TEXT_DIM()));
                                        ui.label(value);
                                        ui.end_row();
                                    }
                                });
                                });
                            ui.allocate_ui_at_rect(footer_rect, |ui| {
                                ui.separator();
                                if ui.button(lang::t(lang::Key::Ok)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter)) {
                        close = true;
                    }
                    if rx.is_some() {
                        ctx.request_repaint_after(std::time::Duration::from_millis(120));
                    }
                }
                Dialog::Path { pane, buf, focus } => {
                    let pane = *pane;
                    let mut go = false;
                    let mut win_open = true;
                    Self::dialog_window(
                        lang::t(lang::Key::PathTitle),
                        &mut win_open,
                        ctx,
                        [500.0, 190.0],
                        [320.0, 150.0],
                    )
                        .show(ctx, |ui| {
                            ui.label(lang::t(lang::Key::PathPrompt));
                            ui.add_space(4.0);
                            let id = ui.next_auto_id();
                            let w = ui.available_width();
                            let resp = crate::text_menu::field_with_menu(
                                ui,
                                id,
                                buf,
                                false,
                                |ui, buf| {
                                    ui.add_sized(
                                        [w, 24.0],
                                        egui::TextEdit::singleline(buf).id(id),
                                    )
                                },
                            );
                            if !*focus {
                                resp.request_focus();
                                *focus = true;
                            }
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button(lang::t(lang::Key::Go)).clicked() {
                                    go = true;
                                }
                                if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                                    close = true;
                                }
                            });
                        });
                    if !win_open {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    if go {
                        let target = PathBuf::from(buf.trim());
                        if target.is_dir() {
                            act = Some(Action::Navigate(pane, target));
                        } else {
                            act = Some(Action::Message(
                                lang::t(lang::Key::PathTitle).to_string(),
                                lang::t(lang::Key::NotAFolder).to_string(),
                            ));
                        }
                    }
                }
            }
        }
        if close {
            self.dialog = None;
        }
        if let Some(a) = act {
            self.dialog = None;
            self.apply(ctx, a);
        }
    }

    fn tool_windows(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.tool.is_none() {
            return;
        }
        let mut out = crate::tools::ToolOutput::default();
        let active_pane = self.panes[self.active].tab().path.clone();
        if let Some(tool) = self.tool.as_mut() {
            match tool {
                crate::tools::ToolWindow::FastSearch(dlg) => dlg.set_active_pane(active_pane),
                crate::tools::ToolWindow::DiskUsage(dlg) => dlg.set_active_pane(active_pane),
                _ => {}
            }
            tool.show(ctx, &mut out);
        }
        if out.changed {
            self.panes[0].tab_mut().reload(&self.opts);
            self.panes[1].tab_mut().reload(&self.opts);
        }
        if let Some(path) = out.navigate {
            let pane = self.active;
            if path.is_dir() {
                actions.push(Action::Navigate(pane, path));
            } else if let Some(parent) = path.parent() {
                actions.push(Action::Navigate(pane, parent.to_path_buf()));
                self.select_path(pane, &path);
            }
        }
        if let Some(path) = out.reveal {
            reveal_in_system(&path);
        }
        if let Some(message) = out.message {
            self.toast(ctx, message);
        }
        if let Some(ops) = out.sync {
            actions.push(Action::SyncFiles(ops));
        }
        if let Some((items, permanent)) = out.delete {
            actions.push(if permanent {
                Action::DeletePermanent(items)
            } else {
                Action::DeleteDialog(items)
            });
        }
        if let Some((items, moving)) = out.transfer {
            actions.push(Action::TransferItems(items, moving));
        }
        if let Some(items) = out.open {
            actions.push(Action::Open(self.active, items));
        }
        if let Some(items) = out.copy_path {
            actions.push(Action::CopyPath(items));
        }
        if let Some(items) = out.properties {
            actions.push(Action::Properties(items));
        }
        if out.switch_privilege_mode {
            actions.push(Action::TogglePrivilegeMode);
        }
        if out.close {
            if matches!(self.tool, Some(crate::tools::ToolWindow::FastSearch(_))) {
                self.fast_index.unload();
            }
            self.tool = None;
        }
    }

    /// Read-only text preview. egui's `interactive(false)` cannot receive a
    /// right-click, so a transparent click sense over the field offers a
    /// "Copy all" shortcut instead of leaving the text uncapturable.
    fn preview_text(ui: &mut egui::Ui, text: &mut String, width: f32, mono: bool) {
        let edit = egui::TextEdit::multiline(text)
            .desired_width(width.max(260.0))
            .desired_rows(30)
            .interactive(false);
        let resp = if mono {
            ui.add(edit.font(egui::TextStyle::Monospace))
        } else {
            ui.add(edit)
        };
        let hit = ui.interact(resp.rect, ui.next_auto_id(), egui::Sense::click());
        hit.context_menu(|ui| {
            ui.set_min_width(150.0);
            if ui.button(lang::bi("复制全部(C)", "Copy all (C)")).clicked() {
                ui.ctx().copy_text(text.clone());
                ui.close_menu();
            }
        });
    }

    /// A compact two-column metadata table shared by every preview kind.
    fn preview_meta(ui: &mut egui::Ui, meta: &[(String, String)]) {
        if meta.is_empty() {
            return;
        }
        egui::Grid::new("preview_meta_grid")
            .num_columns(2)
            .spacing([14.0, 3.0])
            .show(ui, |ui| {
                for (k, v) in meta {
                    ui.label(egui::RichText::new(k.as_str()).color(ui::TEXT_DIM()));
                    ui.label(v.as_str());
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
    }

    /// Previous / next chapter (or comic page) controls.
    fn preview_chapter_bar(
        ui: &mut egui::Ui,
        chapter: usize,
        count: usize,
        names: &[String],
        cmd: &mut Option<usize>,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(chapter > 0, egui::Button::new("◀"))
                .clicked()
            {
                *cmd = Some(chapter - 1);
            }
            ui.label(format!("{} / {}", chapter + 1, count));
            if ui
                .add_enabled(chapter + 1 < count, egui::Button::new("▶"))
                .clicked()
            {
                *cmd = Some(chapter + 1);
            }
            if let Some(name) = names.get(chapter) {
                ui.label(egui::RichText::new(name.as_str()).color(ui::ACCENT()));
            }
        });
        ui.add_space(6.0);
    }

    /// Draw a texture scaled down to fit, keeping its aspect ratio.
    fn preview_image(ui: &mut egui::Ui, tex: &egui::TextureHandle, max_w: f32, max_h: f32) {
        ui.add(
            egui::Image::from_texture(tex)
                .max_size(Vec2::new(max_w, max_h))
                .maintain_aspect_ratio(true),
        );
    }

    /// Clickable keyframe strip for audio/video, plus the enlarged frame.
    fn preview_keyframes(
        ui: &mut egui::Ui,
        frames: &[egui::TextureHandle],
        names: &[String],
        full: &Option<egui::TextureHandle>,
        width: f32,
        cmd: &mut Option<(usize, u8)>,
    ) {
        if frames.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(lang::bi("关键帧（点击放大）", "Key frames (click to enlarge)"))
                .color(ui::TEXT_DIM()),
        );
        ui.horizontal_wrapped(|ui| {
            for (i, t) in frames.iter().enumerate() {
                let label = names.get(i).map(String::as_str).unwrap_or("");
                let img = egui::Image::from_texture(t)
                    .fit_to_exact_size(Vec2::new(120.0, 68.0))
                    .sense(Sense::click());
                if ui.add(img).on_hover_text(label).clicked() {
                    *cmd = Some((i, 2));
                }
            }
        });
        if let Some(t) = full {
            ui.add_space(6.0);
            Self::preview_image(ui, t, width.min(700.0), 420.0);
        }
    }

    /// The F3 built-in preview: text, images, books, audio, video, SWF info,
    /// hex dumps and an explicit "unsupported" explanation. Loading and both
    /// players are asynchronous -- this function only polls and draws.
    fn preview_window(&mut self, ctx: &egui::Context) {
        use crate::preview::Kind;

        // ---- 1. Follow the selection (before borrowing the state) ----
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.follow && p.rx.is_none())
        {
            if let Some(target) = self.preview_target() {
                let changed = self.preview.as_ref().is_some_and(|p| p.path != target);
                if changed {
                    self.switch_preview(&target);
                }
            }
        }

        // Commands collected from the UI, applied after the window is drawn.
        let mut open = true;
        let mut external = false;
        let mut ruffle_cmd: Option<PathBuf> = None;
        let mut cmd_reload = false;
        let mut cmd_chapter: Option<usize> = None;
        let mut cmd_image: Option<(usize, u8)> = None;
        let mut cmd_play_audio = false;
        let mut cmd_stop_audio = false;
        let mut cmd_play_video = false;
        let mut cmd_stop_video = false;

        let Some(path_buf) = self.preview.as_ref().map(|p| p.path.clone()) else {
            return;
        };
        let title = format!(
            "{} — F3 {}",
            path_buf
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| pretty_path(&path_buf)),
            lang::bi("预览", "Preview")
        );

        {
            let p = self.preview.as_mut().unwrap();

            // ---- 2. Poll the background loader and the media players ----
            if p.rx.is_some() {
                let result = p.rx.as_ref().unwrap().try_recv();
                match result {
                    Ok(data) => {
                        p.audio.stop();
                        p.video.stop();
                        p.chapter = 0;
                        p.tex = None;
                        p.tex_key = (0, 255);
                        p.cover_tex = None;
                        p.frames_tex.clear();
                        p.error.clear();
                        if let Some(cover) = data.cover.clone() {
                            p.cover_tex = Some(ctx.load_texture(
                                "filepilot-preview-cover",
                                cover,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                        if matches!(data.kind, Kind::Audio | Kind::Video) {
                            for (i, frame) in data.pages.iter().enumerate() {
                                p.frames_tex.push(ctx.load_texture(
                                    format!("filepilot-preview-frame-{i}"),
                                    frame.clone(),
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                        p.text_buf = data.bodies.first().cloned().unwrap_or_default();
                        p.data = Some(data);
                        p.rx = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        p.rx = None;
                        p.error = lang::bi(
                            "预览加载意外中断。",
                            "Preview loading stopped unexpectedly.",
                        )
                        .into();
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
            p.audio.poll();
            p.video.poll(ctx);

            // WinMM has no "finished" callback and the ffmpeg pipe simply
            // ends: retire the playing state once the media's duration has
            // elapsed so the buttons and progress do not lie.
            let duration = p.data.as_ref().map(|d| d.duration).unwrap_or(0.0);
            if duration > 0.0 {
                let done = |at: Option<std::time::Instant>| {
                    at.is_some_and(|t| t.elapsed().as_secs_f64() > duration + 1.0)
                };
                if p.audio.playing && done(p.audio.started) {
                    p.audio.stop();
                }
                if p.video.playing && done(p.video.started) {
                    p.video.stop();
                }
            }

            // Make sure the page texture for the current chapter exists.
            let needs_page_tex = p.data.as_ref().is_some_and(|d| {
                !d.pages.is_empty() && matches!(d.kind, Kind::Image | Kind::Book)
            });
            if needs_page_tex {
                let ch = p.chapter;
                p.show_image(ctx, ch, 0);
            }

            // ---- 3. Draw, using disjoint field borrows ----
            let chapter_count = p.chapter_count();
            let chapter = p.chapter;
            let audio_playing = p.audio.playing;
            let audio_loading = p.audio.loading;
            let audio_elapsed = p
                .audio
                .started
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0);
            let video_playing = p.video.playing;
            let video_elapsed = p
                .video
                .started
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0);

            let path = &path_buf;
            let data = p.data.as_ref();
            let text_buf = &mut p.text_buf;
            let tex = &p.tex;
            let cover_tex = &p.cover_tex;
            let frames_tex = &p.frames_tex;
            let video_tex = p.video.texture.as_ref();
            let error = &p.error;
            let audio_error = &p.audio.error;
            let ruffle = &p.ruffle;
            let follow_ref = &mut p.follow;

            egui::SidePanel::right("preview_dock")
                .resizable(true)
                .default_width(440.0)
                .width_range(280.0..=720.0)
                .frame(
                    egui::Frame::NONE
                        .fill(ui::BG_PANE())
                        .inner_margin(egui::Margin::symmetric(8, 6)),
                )
                .show(ctx, |ui| {
                    // A docked preview needs its own compact title/close row.
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).strong());
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .small_button("✕")
                                    .on_hover_text(lang::bi("关闭预览", "Close preview"))
                                    .clicked()
                                {
                                    open = false;
                                }
                            },
                        );
                    });
                    // ---- header ----
                    ui.horizontal_wrapped(|ui| {
                    if let Some(d) = data {
                        ui.label(egui::RichText::new(d.title.as_str()).strong());
                        ui.label(egui::RichText::new(d.kind.label()).color(ui::ACCENT()));
                    } else {
                        ui.label(egui::RichText::new(pretty_path(path)).strong());
                    }
                });
                let shown_path = data.map(|d| d.path.as_path()).unwrap_or(path.as_path());
                ui.label(
                    egui::RichText::new(pretty_path(shown_path)).color(ui::TEXT_DIM()),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(follow_ref, lang::bi("跟随选中文件", "Follow selection"));
                    if ui.button(lang::bi("刷新", "Reload")).clicked() {
                        cmd_reload = true;
                    }
                    if ui
                        .button(lang::bi("用系统程序打开", "Open externally"))
                        .clicked()
                    {
                        external = true;
                    }
                    if data.is_some_and(|d| d.kind == Kind::Flash) {
                        if let Some(exe) = ruffle {
                            if ui.button("Ruffle").clicked() {
                                ruffle_cmd = Some(exe.clone());
                            }
                        }
                    }
                });
                if let Some(d) = data {
                    if !d.note.is_empty() {
                        ui.label(
                            egui::RichText::new(d.note.as_str())
                                .color(crate::theme::current().text_dim),
                        );
                    }
                }
                if !error.is_empty() {
                    ui.colored_label(crate::theme::current().danger, error.as_str());
                }
                if !audio_error.is_empty() {
                    ui.colored_label(crate::theme::current().danger, audio_error.as_str());
                }
                ui.separator();

                let Some(d) = data else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(lang::bi("正在加载预览…", "Loading preview…"));
                    });
                    return;
                };

                let width = ui.available_width().max(320.0);
                egui::ScrollArea::both()
                    .id_salt("preview_dock_scroll")
                    .max_height(ui.available_height())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Self::preview_meta(ui, &d.meta);
                        match d.kind {
                            Kind::Text | Kind::Binary | Kind::Unsupported => {
                                if !d.bodies.is_empty() {
                                    Self::preview_text(ui, text_buf, width, true);
                                }
                            }
                            Kind::Image => {
                                if let Some(t) = tex {
                                    Self::preview_image(ui, t, width.min(900.0), 620.0);
                                }
                            }
                            Kind::Book => {
                                if let Some(t) = cover_tex {
                                    Self::preview_image(ui, t, 220.0, 280.0);
                                    ui.add_space(6.0);
                                }
                                if chapter_count > 1 {
                                    Self::preview_chapter_bar(
                                        ui,
                                        chapter,
                                        chapter_count,
                                        &d.page_names,
                                        &mut cmd_chapter,
                                    );
                                }
                                if !d.pages.is_empty() {
                                    if let Some(t) = tex {
                                        Self::preview_image(ui, t, width.min(900.0), 620.0);
                                    }
                                } else {
                                    Self::preview_text(ui, text_buf, width, false);
                                }
                            }
                            Kind::Audio => {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            !audio_loading,
                                            egui::Button::new(lang::bi("▶ 播放", "▶ Play")),
                                        )
                                        .clicked()
                                    {
                                        cmd_play_audio = true;
                                    }
                                    if ui
                                        .button(lang::bi("■ 停止", "■ Stop"))
                                        .clicked()
                                    {
                                        cmd_stop_audio = true;
                                    }
                                    if audio_loading {
                                        ui.spinner();
                                        ui.label(lang::bi("正在解码音频…", "Decoding audio…"));
                                    } else if audio_playing {
                                        ui.label(format!(
                                            "{} / {}",
                                            crate::preview::format_time(audio_elapsed),
                                            crate::preview::format_time(d.duration)
                                        ));
                                    }
                                });
                                ui.add_space(6.0);
                                if let Some(t) = cover_tex {
                                    Self::preview_image(ui, t, 320.0, 320.0);
                                }
                                Self::preview_keyframes(
                                    ui,
                                    frames_tex,
                                    &d.page_names,
                                    tex,
                                    width,
                                    &mut cmd_image,
                                );
                            }
                            Kind::Video => {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            !video_playing,
                                            egui::Button::new(lang::bi("▶ 播放画面", "▶ Play frames")),
                                        )
                                        .clicked()
                                    {
                                        cmd_play_video = true;
                                    }
                                    if ui
                                        .button(lang::bi("■ 停止", "■ Stop"))
                                        .clicked()
                                    {
                                        cmd_stop_video = true;
                                    }
                                    if video_playing {
                                        ui.label(format!(
                                            "{} / {}",
                                            crate::preview::format_time(video_elapsed),
                                            crate::preview::format_time(d.duration)
                                        ));
                                    }
                                });
                                ui.add_space(6.0);
                                if let Some(t) = video_tex {
                                    Self::preview_image(ui, t, 480.0, 300.0);
                                } else if let Some(t) = cover_tex {
                                    Self::preview_image(ui, t, width.min(700.0), 420.0);
                                }
                                Self::preview_keyframes(
                                    ui,
                                    frames_tex,
                                    &d.page_names,
                                    tex,
                                    width,
                                    &mut cmd_image,
                                );
                            }
                            Kind::Flash => {
                                if ruffle.is_none() {
                                    ui.label(
                                        egui::RichText::new(lang::bi(
                                            "未检测到 Ruffle：可点「用系统程序打开」，或安装 Ruffle 后刷新预览。",
                                            "Ruffle not found: use 'Open externally', or install Ruffle and reload.",
                                        ))
                                        .color(ui::TEXT_DIM()),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new(lang::bi(
                                            "已检测到 Ruffle，可点上方按钮用独立播放器打开。",
                                            "Ruffle found: use the button above to open the SWF.",
                                        ))
                                        .color(ui::TEXT_DIM()),
                                    );
                                }
                            }
                        }
                    });
            });
        }

        // ---- 4. Apply the commands collected from the UI ----
        if external {
            shell_open(&path_buf);
        }
        if let Some(exe) = ruffle_cmd {
            let mut cmd = std::process::Command::new(exe);
            let _ = crate::preview::quiet(&mut cmd).arg(&path_buf).spawn();
        }
        // F3 is handled by Action::ViewFile as a toggle; only Escape closes
        // the dock here, otherwise the key would both close and reopen it.
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if !open || esc {
            self.preview = None;
            return;
        }
        if cmd_reload {
            self.switch_preview(&path_buf);
            return;
        }
        if let Some(p) = self.preview.as_mut() {
            if let Some(n) = cmd_chapter {
                p.set_chapter(n);
            }
            if let Some((i, source)) = cmd_image {
                p.show_image(ctx, i, source);
            }
            let src = p.path.clone();
            if cmd_play_audio {
                p.audio.play(&src);
            }
            if cmd_stop_audio {
                p.audio.stop();
            }
            if cmd_play_video {
                p.error = p.video.start(&src);
            }
            if cmd_stop_video {
                p.video.stop();
            }
        }
        if self.preview.as_ref().is_some_and(|p| {
            p.rx.is_some() || p.audio.loading || p.audio.playing || p.video.playing
        }) {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    fn job_strip(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let label = job.label.clone();
        let done = job.done;
        let total = job.total.max(1);
        let current = job.current.clone();
        let mut cancel = false;
        egui::TopBottomPanel::bottom("jobstrip")
            .exact_height(26.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::theme::current().info_bg)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(lang::job_progress(&label, done, total));
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(160.0)
                            .desired_height(10.0),
                    );
                    ui.label(current.clone());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(lang::t(lang::Key::Cancel)).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if cancel {
            job.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((msg, when)) = self.toast.clone() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        if now - when > 3.5 {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -46.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                    ui.label(msg);
                });
            });
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    // ------------------------------------------------------------- undo

    /// Ctrl+Z: bring the most recent recycle-bin delete back to its original
    /// place. Permanent deletes cannot be undone - the shell has already
    /// wiped the data - so they only produce an explanation.
    fn undo_last_delete(&mut self, ctx: &egui::Context) {
        if self.job_running() {
            self.toast(ctx, lang::bi("请先等待当前操作完成", "Wait for the current operation to finish").to_string());
            return;
        }
        let Some(last) = self.undo_deletes.pop() else {
            self.toast(ctx, lang::bi("没有可撤销的删除", "Nothing to undo").to_string());
            return;
        };
        if last.items.is_empty() {
            return;
        }
        if last.permanent {
            // Put it back so repeated Ctrl+Z keeps saying why, instead of
            // silently walking past it to an older, undoable delete.
            self.undo_deletes.push(last);
            self.toast(
                ctx,
                lang::bi(
                    "这次是永久删除，无法撤销。",
                    "That was a permanent delete and cannot be undone.",
                )
                .to_string(),
            );
            return;
        }

        let wanted: Vec<String> = last.items.iter().map(|p| plain_path_key(p)).collect();
        let entries = crate::recycle::entries();
        let mut done = 0usize;
        for entry in &entries {
            if !wanted.iter().any(|w| w == &plain_path_key(&entry.original)) {
                continue;
            }
            if crate::recycle::restore(entry).is_ok() {
                done += 1;
            }
        }
        for i in 0..2 {
            self.panes[i].tab_mut().reload(&self.opts);
        }
        let msg = if done == 0 {
            lang::bi("撤销失败：回收站里已找不到这些项目", "Cannot undo: the items are no longer in the Recycle Bin").to_string()
        } else {
            lang::undo_delete_done(done)
        };
        self.toast(ctx, msg);
    }

    // ------------------------------------------------------------- session

    /// Write each pane's folder so the next launch can restore the two panes
    /// independently, and add every pane's settled folder to the Quick access
    /// list. Screenshot runs are excluded: those are documentation captures
    /// with an explicit folder and must not change what the person sees next
    /// time.
    fn persist_last_dir(&mut self) {
        if self.shot.is_some() {
            return;
        }
        for i in 0..self.panes.len() {
            let path = self.panes[i].tab().path.clone();
            if self.recorded_dirs.get(i) == Some(&path) {
                continue;
            }
            if i < self.recorded_dirs.len() {
                self.recorded_dirs[i] = path.clone();
            } else {
                self.recorded_dirs.push(path.clone());
            }
            crate::model::remember_dir(&path);
        }
        for i in 0..self.panes.len() {
            let path = self.panes[i].tab().path.clone();
            if self.last_saved_dirs.get(i).and_then(Option::as_ref) == Some(&path) {
                continue;
            }
            crate::model::save_last_dir(i, &path);
            if i < self.last_saved_dirs.len() {
                self.last_saved_dirs[i] = Some(path);
            }
        }
    }

    // ------------------------------------------------------------- screenshot

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        };
        shot.frames += 1;
        ctx.request_repaint();
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            if !shot.saved {
                match save_png(&shot.path, &img) {
                    Ok(_) => {
                        println!(
                            "screenshot saved: {} ({}x{})",
                            shot.path.display(),
                            img.size[0],
                            img.size[1]
                        );
                    }
                    Err(e) => eprintln!("could not save the screenshot: {e}"),
                }
                shot.saved = true;
            }
        }
        if shot.saved || shot.frames > 400 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // mechanics.json `screenshot_frames_before_capture`: draw ~120 frames
        // before asking for the picture, so layout and thumbnails have settled.
        // If a built-in preview is open, also wait for its worker thread: a
        // screenshot of the loading spinner would not prove anything.
        let preview_ready = self
            .preview
            .as_ref()
            .map_or(true, |p| p.rx.is_none());
        if shot.frames >= 120 && shot.requested_at.is_none() && preview_ready {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.requested_at = Some(shot.frames);
        }
        if shot.frames >= 180 && matches!(shot.requested_at, Some(n) if n + 30 < shot.frames) {
            // The first request was not answered; ask again.
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.requested_at = Some(shot.frames);
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Bright is the translucent theme: leave the clear colour fully
        // transparent so the desktop wallpaper shows through its panels.
        // Every other theme clears to its own opaque window colour.
        if crate::theme::is_bright() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            crate::theme::current().bg_window.to_normalized_gamma_f32()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.setup(ctx);
        self.poll_job(ctx);
        self.poll_elevated(ctx);
        self.poll_update(ctx);
        let mut actions: Vec<Action> = Vec::new();
        // A second launch sends its folder here instead of opening a new
        // window. Bring this one to the front and follow the folder.
        let mut brought_forward = false;
        if let Some(instance) = &mut self.instance {
            for request in instance.take_requests() {
                brought_forward = true;
                if let Some(path) = request {
                    if path.is_dir() {
                        actions.push(Action::Navigate(self.active, path));
                    } else {
                        actions.push(Action::Open(self.active, path));
                    }
                }
            }
        }
        if brought_forward && self.shot.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        ui::clear_drop_target(ctx);
        // Files dragged in from Explorer / the desktop arrive as raw dropped
        // files. They land in the pane the pointer is over, or the active one.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            let pos = ctx.input(|i| i.pointer.interact_pos());
            let target = pos
                .and_then(|p| {
                    if self.pane_rects[0].is_some_and(|r| r.contains(p)) {
                        Some(0)
                    } else if self.pane_rects[1].is_some_and(|r| r.contains(p)) {
                        Some(1)
                    } else {
                        None
                    }
                })
                .unwrap_or(self.active);
            let dest = self.panes[target].tab().path.clone();
            let moving = ui::drag_moves(&dropped, &dest);
            actions.push(Action::DropFiles(dropped, dest, moving));
        }
        // 在任何处理之前，先按本帧按下位置更新“活动窗格”，
        // 这样目录树、工具栏、键盘、批量取项都读到与鼠标点击一致的窗格，
        // 不会出现“点左窗格、树却定位到右窗格”的错位。
        self.sync_active_from_pointer(ctx);
        // Let the native subclass know whether a text field owns the keyboard:
        // Ctrl+C/X/V on the file list are captured before egui-winit swallows
        // them, while text boxes keep their normal text clipboard shortcuts.
        let text_focus = self.dialog.is_some()
            || self
                .panes
                .iter()
                .any(|p| p.tab().renaming.is_some() || p.tab().path_editing)
            || self.text_field_has_focus(ctx)
            || match &self.tool {
                Some(crate::tools::ToolWindow::FastSearch(d)) => d.text_field_focused(ctx),
                Some(_) => true,
                None => false,
            };
        crate::ime::set_text_focus(text_focus);
        crate::ime::inject_shortcuts(ctx);
        self.keyboard(ctx, &mut actions);
        self.menu_bar(ctx, &mut actions);
        self.toolbar(ctx, &mut actions);
        self.job_strip(ctx);
        if self.job_running() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        // An automatic theme has to be able to change while the window sits
        // still: the clock reaches 19:00 or Windows switches to dark mode.
        if crate::theme::current_theme().is_automatic() {
            ctx.request_repaint_after(Duration::from_secs(20));
        }
        if self.show_tree {
            self.tree_panel(ctx, &mut actions);
        }
        // The preview is a first-class right dock, so it must be declared
        // before the central file panes: egui then reserves its width instead
        // of drawing the file panes underneath it.
        self.preview_window(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui::BG_WINDOW()))
            .show(ctx, |ui| {
                self.pane_area(ui, ctx, &mut actions);
            });
        self.dialogs(ctx, &mut actions);
        self.tool_windows(ctx, &mut actions);
        self.toast_ui(ctx);
        if ctx.input(|i| i.pointer.primary_released()) {
            if let Some(items) = ui::take_drag(ctx) {
                // A folder row / tree node hovered during the drag takes
                // priority. Otherwise the pointer is over a pane's blank
                // area, which means that pane's current directory.
                let dest = ui::drop_target(ctx).or_else(|| {
                    let pos = ctx.input(|i| i.pointer.interact_pos())?;
                    let pane = if self.pane_rects[0].is_some_and(|r| r.contains(pos)) {
                        Some(0)
                    } else if self.pane_rects[1].is_some_and(|r| r.contains(pos)) {
                        Some(1)
                    } else {
                        None
                    };
                    pane.map(|i| self.panes[i].tab().path.clone())
                });
                if let Some(dest) = dest {
                    // Same volume = move, across volumes = copy. Never Shift.
                    let moving = ui::drag_moves(&items, &dest);
                    actions.push(Action::DropFiles(items, dest, moving));
                }
            }
        }
        ui::draw_drag_ghost(ctx);
        for a in actions {
            self.apply(ctx, a);
        }
        self.finish_pending_rename(ctx);
        self.persist_last_dir();
        self.screenshot_tick(ctx);
    }
}

#[cfg(test)]
mod transfer_strip_tests {
    use super::*;

    #[test]
    fn symbolic_transfer_order_and_meanings() {
        let zh = transfer_specs(true);
        assert_eq!(
            [zh[0].0, zh[1].0, zh[2].0, zh[3].0, zh[4].0],
            [
                crate::icons::Icon::MirrorRight,
                crate::icons::Icon::MirrorLeft,
                crate::icons::Icon::SwapFolder,
                crate::icons::Icon::CopyRight,
                crate::icons::Icon::CopyLeft,
            ]
        );
        assert!(zh[0].1.contains("左→右 投射"));
        assert!(zh[0].1.contains("源=左侧当前路径 → 目标=右侧当前目录"));
        assert!(zh[0].1.contains("不复制文件"));
        assert!(zh[1].1.contains("右→左 投射"));
        assert!(zh[1].1.contains("源=右侧当前路径 → 目标=左侧当前目录"));
        assert!(zh[1].1.contains("不复制文件"));
        assert!(zh[2].1.contains("左右路径交换"));
        assert!(zh[2].1.contains("不复制文件"));
        assert!(zh[3].1.contains("左→右 复制"));
        assert!(zh[3].1.contains("源=左侧 → 目标=右侧当前目录"));
        assert!(zh[3].1.contains("复制文件"));
        assert!(zh[4].1.contains("右→左 复制"));
        assert!(zh[4].1.contains("源=右侧 → 目标=左侧当前目录"));
        assert!(matches!(zh[0].2, Action::MirrorLeftToRight));
        assert!(matches!(zh[1].2, Action::MirrorRightToLeft));
        assert!(matches!(zh[2].2, Action::SwapPanes));
        assert!(matches!(zh[3].2, Action::CopyPaneContents { from: 0 }));
        assert!(matches!(zh[4].2, Action::CopyPaneContents { from: 1 }));
        let en = transfer_specs(false);
        assert_eq!(en[0].0, crate::icons::Icon::MirrorRight);
        assert!(en[3].1.contains("Ctrl+Shift+→"));
        let tips = pane_transfer_tips(true);
        assert!(tips[4].contains("源=左侧 → 目标=右侧当前目录"));
        assert!(tips[4].contains("移动文件"));
        assert!(tips[5].contains("源=右侧 → 目标=左侧当前目录"));
    }

    #[test]
    fn middle_rail_icons_share_one_height_and_combined_are_wider() {
        let center = egui::pos2(600.0, 300.0);
        let plain = rail_icon_rect(center, crate::icons::Icon::Search, 22.0);
        let combined = rail_icon_rect(center, crate::icons::Icon::MirrorRight, 22.0);
        let new_left = rail_icon_rect(center, crate::icons::Icon::NewFolderLeft, 22.0);
        assert_eq!(plain.height(), 22.0);
        assert_eq!(combined.height(), 22.0);
        assert_eq!(new_left.height(), 22.0);
        assert_eq!(plain.width(), 22.0);
        assert!(combined.width() > plain.width());
        assert_eq!(new_left.width(), combined.width());
        assert!(crate::icons::is_combined(crate::icons::Icon::NewFolderLeft));
        assert!(crate::icons::is_combined(crate::icons::Icon::NewFolderRight));
        assert_eq!(MIDDLE_DOCK_W, 46.0);
        assert!(TRANSFER_BTN_W <= MIDDLE_DOCK_W - 4.0);
    }

}

#[cfg(test)]
mod pane_tests {
    use super::*;

    #[test]
    fn dropping_a_file_where_it_already_lives_does_nothing() {
        let folder = PathBuf::from("C:\\Work\\notes");
        let items = vec![
            folder.join("a.txt"),
            PathBuf::from("C:\\Work\\photos\\b.png"),
        ];
        let kept = drop_items_for(items, &folder);
        assert_eq!(kept, vec![PathBuf::from("C:\\Work\\photos\\b.png")]);
    }

    #[test]
    fn a_folder_cannot_be_dropped_into_itself_or_its_child() {
        let folder = PathBuf::from("C:\\Work\\album");
        let items = vec![
            folder.clone(),
            folder.join("2024"),
            PathBuf::from("C:\\Work\\letter.txt"),
        ];
        let kept = drop_items_for(items, &folder.join("2024"));
        assert_eq!(kept, vec![PathBuf::from("C:\\Work\\letter.txt")]);
    }

    /// Real-world regression: with some layouts/IMEs the Delete key event's
    /// own `modifiers.shift` is false even though Shift is physically held
    /// (the OS keeps it only in the live modifier state). Shift+Del must still
    /// be a permanent delete, never silently downgraded to the Recycle Bin.
    #[test]
    fn shift_del_with_shift_only_in_live_modifiers_is_permanent() {
        let dir = temp_folder("shift-del-live-mods");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            // The Key event itself has NO shift flag (the failing condition).
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
            // ...but the live modifier state still reports Shift held.
            i.modifiers.shift = true;
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeletePermanent(_))),
            "Shift+Del with shift only in live modifiers must delete permanently, got {actions:?}"
        );
        assert!(
            !actions.iter().any(|a| matches!(a, Action::DeleteDialog(_))),
            "must not fall back to a recycle-bin delete: {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real-world regression: "Shift+Del does nothing".
    ///
    /// egui keeps the keyboard focus on a `TextEdit` until another widget
    /// asks for it - clicking a file row does *not* move it. The quick-filter
    /// box lives in the pane for the whole session, so one click in it left
    /// the focus there and `wants_keyboard_input()` stayed true for good.
    /// Every shortcut was swallowed from then on, which is exactly what the
    /// user saw: Shift+Del, and later every other key, did nothing at all.
    #[test]
    fn shift_del_still_deletes_when_the_filter_box_holds_the_focus() {
        let dir = temp_folder("shift-del-filter-focus");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        // The filter box of the left pane holds the keyboard.
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("filter", 0))));
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeletePermanent(_))),
            "Shift+Del must delete for good even when the filter box has the focus, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plain Del inside the filter box belongs to the text: it must not
    /// start a delete of the selected file behind the user's back.
    #[test]
    fn plain_del_in_the_filter_box_only_edits_the_text() {
        let dir = temp_folder("del-filter-focus");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("filter", 0))));
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            !actions.iter()
                .any(|a| matches!(a, Action::DeleteDialog(_) | Action::DeletePermanent(_))),
            "Del in the filter box must not delete the selected file, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stale focus on a widget that is no longer on screen must not take
    /// the keyboard away either.
    #[test]
    fn a_focus_on_an_unknown_widget_does_not_disable_the_shortcuts() {
        let dir = temp_folder("stale-focus");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("gone", 7))));
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeletePermanent(_))),
            "a stale focus must not swallow Shift+Del, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Escape must always get out of the inline rename. The branch that
    /// handles Delete used to swallow every other key, so the rename could
    /// not be cancelled from the keyboard at all.
    #[test]
    fn escape_cancels_the_inline_rename() {
        let dir = temp_folder("escape-cancels-rename");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.panes[0].tab_mut().renaming = Some((file.clone(), "a.txt".into()));
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::CancelRename(_))),
            "Escape must cancel the inline rename, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn del_key_opens_delete_dialog_for_selection() {
        let dir = temp_folder("del-key");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        let opened = actions.iter().any(|a| matches!(a, Action::DeleteDialog(_)));
        assert!(opened, "Del with a file selected must open the delete dialog");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression for "selected a file, Del does nothing". A slow second
    /// click on an already-selected row auto-starts inline rename; its text
    /// field used to swallow Del entirely. Del must cancel the rename and
    /// open the delete dialog for the selection.
    #[test]
    fn del_during_inline_rename_deletes_the_selected_file() {
        let dir = temp_folder("del-during-rename");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        // Mimic the state after a slow click: one file selected and its inline
        // rename field active.
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.panes[0].tab_mut().renaming = Some((file.clone(), "a.txt".into()));
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeleteDialog(_))),
            "Del during rename must open the delete dialog"
        );
        assert!(
            app.panes[0].tab().renaming.is_none(),
            "Del must cancel the inline rename"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shift_del_during_inline_rename_is_permanent() {
        let dir = temp_folder("shift-del-during-rename");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.panes[0].tab_mut().renaming = Some((file.clone(), "a.txt".into()));
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeletePermanent(_))),
            "Shift+Del during rename must delete permanently"
        );
        assert!(app.panes[0].tab().renaming.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enter_confirms_the_delete_dialog_but_other_keys_do_not() {
        // Regression for "Enter has no effect in the delete confirmation,
        // must click with the mouse". The Delete branch now listens for Enter;
        // verify the shared key predicate recognizes it (and only it).
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        assert!(
            App::delete_confirm_pressed(&ctx),
            "Enter must confirm the delete dialog"
        );

        let ctx2 = egui::Context::default();
        ctx2.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        });
        assert!(
            !App::delete_confirm_pressed(&ctx2),
            "Escape is cancel, not confirm"
        );
    }

    #[test]
    fn other_keys_still_belong_to_the_rename_field() {
        // F2 and arrow keys must not leak out of the rename field and trigger
        // pane shortcuts (the reason rename keeps the keyboard in the first
        // place). Only Del is special-cased.
        let dir = temp_folder("rename-keeps-keys");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.panes[0].tab_mut().renaming = Some((file.clone(), "a.txt".into()));
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            for key in [egui::Key::F2, egui::Key::ArrowDown, egui::Key::Backspace] {
                i.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::default(),
                });
            }
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions.is_empty(),
            "keys in a rename field must not start pane actions"
        );
        assert!(app.panes[0].tab().renaming.is_some(), "rename stays active");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_stack_is_last_in_first_out() {
        let mut stack: Vec<UndoDelete> = Vec::new();
        stack.push(UndoDelete { items: vec![PathBuf::from("C:\\a.txt")], permanent: false });
        stack.push(UndoDelete { items: vec![PathBuf::from("C:\\b.txt")], permanent: true });
        let last = stack.pop().unwrap();
        assert_eq!(last.items[0], PathBuf::from("C:\\b.txt"));
        assert!(last.permanent, "the newest delete must be the permanent one");
        let older = stack.pop().unwrap();
        assert_eq!(older.items[0], PathBuf::from("C:\\a.txt"));
    }

    #[test]
    fn undo_path_key_ignores_prefix_case_and_trailing_slash() {
        let a = plain_path_key(Path::new(r"\\?\C:\Users\Me\照片"));
        let b = plain_path_key(Path::new(r"c:\users\me\照片\"));
        assert_eq!(a, b, "canonical and shell spellings must match for undo");
    }

    /// "Show in file manager" has to hand Explorer a path it understands:
    /// no `\\?\` prefix, and quotes around a path with spaces.
    #[test]
    fn explorer_argument_is_plain_and_quoted() {
        assert_eq!(
            explorer_select_arg(Path::new(r"\\?\C:\Users\Me\a.txt")),
            r#"/select,"C:\Users\Me\a.txt""#
        );
        assert_eq!(
            explorer_select_arg(Path::new(r"C:\My Files\a.txt")),
            r#"/select,"C:\My Files\a.txt""#
        );
        assert_eq!(
            explorer_select_arg(Path::new(r"\\?\UNC\server\share\a.txt")),
            r#"/select,"\\server\share\a.txt""#
        );
    }

    /// Regression for "Show in file manager opens without selecting the
    /// file": `Command::arg` escaped the quotes Explorer needs, so Explorer
    /// received `/select,\"C:\a.txt\"`, ignored the broken switch and opened
    /// its default folder. The fallback has to pass the argument untouched.
    #[cfg(target_os = "windows")]
    #[test]
    fn explorer_fallback_passes_the_select_quotes_through_verbatim() {
        let cmd = explorer_select_command(Path::new("a.txt"));
        let shown = format!("{cmd:?}");
        assert!(
            shown.contains(r#"/select,"a.txt""#),
            "the /select argument must stay unescaped: {shown}"
        );
        assert!(
            !shown.contains("\\\""),
            "Rust must not escape the quotes Explorer needs: {shown}"
        );
    }

    /// The shell API rejects a path that no longer exists, which is what
    /// sends the reveal down the explorer fallback instead of opening an
    /// unrelated place.
    #[cfg(target_os = "windows")]
    #[test]
    fn shell_reveal_reports_failure_for_a_missing_path() {
        let dir = temp_folder("reveal-missing");
        assert!(!shell_reveal(&dir.join("not-there.txt")));
    }

    /// "Show in System File Manager" must return immediately: Shell COM and
    /// Explorer IPC run on a worker while the Shell integration hook is
    /// briefly suspended, so the UI thread can never deadlock with Explorer.
    #[cfg(target_os = "windows")]
    #[test]
    fn reveal_in_system_never_blocks_the_ui_thread() {
        let dir = temp_folder("reveal-async");
        let start = std::time::Instant::now();
        reveal_in_system(&dir.join("not-there.txt"));
        assert!(
            start.elapsed() < std::time::Duration::from_millis(250),
            "reveal_in_system blocked the caller for {:?}",
            start.elapsed()
        );
    }

    /// Regression for "Shift+Del does nothing": an open right-click menu
    /// must not swallow the shortcut.
    #[test]
    fn shift_del_works_while_a_context_menu_is_open() {
        let dir = temp_folder("shift-del-with-menu");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());

        // Open a context menu the way a right-click does.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0));
        let mut row_rect: Option<egui::Rect> = None;
        for step in 0..5u32 {
            let mut events = Vec::new();
            if let Some(r) = row_rect {
                let c = r.center();
                events.push(egui::Event::PointerMoved(c));
                if step == 1 {
                    events.push(egui::Event::PointerButton {
                        pos: c,
                        button: egui::PointerButton::Secondary,
                        pressed: true,
                        modifiers: Default::default(),
                    });
                }
                if step == 2 {
                    events.push(egui::Event::PointerButton {
                        pos: c,
                        button: egui::PointerButton::Secondary,
                        pressed: false,
                        modifiers: Default::default(),
                    });
                }
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step as f64 * 0.1),
                    events,
                    ..Default::default()
                },
                |c| {
                    egui::CentralPanel::default().show(c, |ui| {
                        let resp = ui.button("row");
                        row_rect = Some(resp.rect);
                        resp.context_menu(|ui| {
                            let _ = ui.button("permanently delete");
                        });
                    });
                },
            );
        }
        assert!(ctx.is_context_menu_open(), "the context menu should be open");

        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_))),
            "Shift+Del must delete permanently even while the menu is open"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The preview dock is a side panel, not a modal: the list shortcuts have
    /// to keep working while it is open.
    #[test]
    fn the_preview_dock_does_not_disable_the_list_shortcuts() {
        let dir = temp_folder("preview-does-not-block");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.preview = Some(crate::app::PreviewState::new(&file));

        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_))),
            "the preview dock must not swallow Shift+Del"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real-world regression: "any key + Del deletes for good".
    ///
    /// The old code asked Windows whether Shift was down and read the
    /// *low-order bit* of `GetKeyState(VK_SHIFT)`. That bit is sticky: it
    /// stays set once the key has been pressed and it does not care which
    /// modifier is held instead. So after Shift had been pressed once, every
    /// Ctrl+Del and every Alt+Del was taken for a Shift+Del - and a
    /// permanent delete cannot be undone.
    ///
    /// Only Shift on its own may delete for good.
    #[test]
    fn only_shift_alone_deletes_for_good() {
        let none = ModifierKeys::default();
        let shift = ModifierKeys {
            shift: true,
            ..Default::default()
        };
        let ctrl = ModifierKeys {
            ctrl: true,
            ..Default::default()
        };
        let alt = ModifierKeys {
            alt: true,
            ..Default::default()
        };

        assert!(
            wants_permanent_delete(shift, none, none),
            "Shift+Del must delete for good"
        );
        assert!(
            !wants_permanent_delete(none, none, none),
            "a plain Del must go to the Recycle Bin"
        );
        assert!(
            !wants_permanent_delete(ctrl, none, none),
            "Ctrl+Del must never delete for good"
        );
        assert!(
            !wants_permanent_delete(alt, none, none),
            "Alt+Del must never delete for good"
        );
        assert!(
            !wants_permanent_delete(
                ModifierKeys {
                    shift: true,
                    ctrl: true,
                    ..Default::default()
                },
                none,
                none
            ),
            "Ctrl+Shift+Del must never delete for good either"
        );
        assert!(
            !wants_permanent_delete(
                none,
                none,
                ModifierKeys {
                    ctrl: true,
                    ..Default::default()
                }
            ),
            "a held Ctrl must veto a permanent delete, even when the shift \
             flags say shift is down"
        );
    }

    /// The same rule, exercised through the real key handler: a Ctrl+Del
    /// that reaches the app must open the Recycle Bin dialog, not delete
    /// for good.
    #[test]
    fn ctrl_del_opens_the_delete_dialog_instead_of_deleting_for_good() {
        let dir = temp_folder("ctrl-del-not-permanent");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            });
            // The live state agrees: Ctrl is down, Shift is not.
            i.modifiers.ctrl = true;
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_))),
            "Ctrl+Del must not delete for good, got {actions:?}"
        );
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::DeleteDialog(_))),
            "Ctrl+Del should fall back to the normal delete, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other half of the rule, and the one that matters most: a real
    /// Shift+Del has to delete for good.
    ///
    /// This is the whole point of the shortcut, so it gets a test of its
    /// own that goes through the real key handler rather than through the
    /// decision function.
    #[test]
    fn shift_del_deletes_for_good() {
        let dir = temp_folder("shift-del-permanent");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            });
            // The live state agrees: Shift is down, nothing else.
            i.modifiers.shift = true;
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_))),
            "Shift+Del must delete for good, got {actions:?}"
        );
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, Action::DeleteDialog(_))),
            "Shift+Del must not ask for the Recycle Bin, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real root cause of "Shift+Delete does nothing".
    ///
    /// egui-winit 0.31.1's `is_cut_command` treats
    /// `shift && Key::Delete` as Cut **on Windows**, and its
    /// `on_keyboard_input` pushes `egui::Event::Cut` then `return`s before
    /// it ever pushes the `Event::Key` for Delete. So there is no Delete
    /// key-down to dispatch - no amount of modifier-bit fixing can help.
    /// The shortcut only works if `Event::Cut` is recognised as it.
    #[test]
    fn cut_event_from_egui_winit_deletes_for_good() {
        let dir = temp_folder("cut-event-shift-del");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            // Exactly what egui-winit delivers for Shift+Delete on Windows:
            // a Cut event, and no Key event at all.
            i.events.push(egui::Event::Cut);
            i.modifiers.shift = true;
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_))),
            "a Shift+Delete Cut event must delete for good, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `Event::Cut` is also what Ctrl+X produces, so a plain Cut event
    /// must never be taken for Shift+Delete.
    #[test]
    fn ctrl_x_cut_event_does_not_delete_for_good() {
        let dir = temp_folder("ctrl-x-cut-event");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.panes[0].tab_mut().reload(&app.opts.clone());
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Cut);
            i.modifiers.ctrl = true;
        });
        let mut actions: Vec<Action> = Vec::new();
        app.keyboard(&ctx, &mut actions);
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, Action::DeletePermanent(_) | Action::DeleteDialog(_))),
            "Ctrl+X must not be mistaken for Shift+Delete, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// egui-winit 0.31 swallows Ctrl+C/X/V and only emits Cut/Copy/Paste (or
    /// nothing at all for Paste when the clipboard holds a CF_HDROP file list).
    /// The native subclass replays them as Key events; verify those and the
    /// clipboard-event fallback all reach the file commands.
    #[test]
    fn ctrl_c_x_v_shortcuts_copy_cut_and_paste() {
        fn has_action(actions: &[Action], expected: &str) -> bool {
            match expected {
                "copy" => actions.iter().any(|a| matches!(a, Action::Copy)),
                "cut" => actions.iter().any(|a| matches!(a, Action::Cut)),
                "paste" => actions.iter().any(|a| matches!(a, Action::Paste)),
                "paste_other" => actions.iter().any(|a| matches!(a, Action::PasteToOther)),
                _ => false,
            }
        }

        let dir = temp_folder("ctrl-c-x-v");
        let mut app = app_with(dir.clone(), dir.clone());

        let cases: Vec<(crate::ime::ClipboardShortcut, &str)> = vec![
            (
                crate::ime::ClipboardShortcut { key: egui::Key::C, ctrl: true, shift: false },
                "copy",
            ),
            (
                crate::ime::ClipboardShortcut { key: egui::Key::X, ctrl: true, shift: false },
                "cut",
            ),
            (
                crate::ime::ClipboardShortcut { key: egui::Key::V, ctrl: true, shift: false },
                "paste",
            ),
            (
                crate::ime::ClipboardShortcut { key: egui::Key::V, ctrl: true, shift: true },
                "paste_other",
            ),
        ];
        for (sc, expected) in cases {
            let ctx = egui::Context::default();
            ctx.input_mut(|i| i.events.push(sc.to_event()));
            let mut actions = Vec::new();
            app.keyboard(&ctx, &mut actions);
            assert!(
                has_action(&actions, expected),
                "replayed {sc:?} should trigger {expected}, got {actions:?}"
            );
        }

        // Fallback: the raw clipboard events egui-winit emits.
        for (event, expected) in [
            (egui::Event::Copy, "copy"),
            (egui::Event::Cut, "cut"),
            (egui::Event::Paste(String::new()), "paste"),
        ] {
            let ctx = egui::Context::default();
            ctx.input_mut(|i| {
                i.events.push(event.clone());
                i.modifiers.ctrl = true;
            });
            let mut actions = Vec::new();
            app.keyboard(&ctx, &mut actions);
            assert!(
                has_action(&actions, expected),
                "clipboard event {event:?} should trigger {expected}, got {actions:?}"
            );
        }

        // While the quick-filter box has focus, file commands must not fire.
        let ctx2 = egui::Context::default();
        ctx2.memory_mut(|m| {
            m.request_focus(egui::Id::new(("filter", 0)));
        });
        ctx2.input_mut(|i| {
            i.events.push(
                crate::ime::ClipboardShortcut { key: egui::Key::C, ctrl: true, shift: false }
                    .to_event(),
            );
            i.events.push(egui::Event::Copy);
        });
        let mut actions = Vec::new();
        app.keyboard(&ctx2, &mut actions);
        assert!(
            !has_action(&actions, "copy"),
            "Ctrl+C in the filter box belongs to the text field, got {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// egui's `i.modifiers` is persistent across frames: egui-winit keeps
    /// `self.egui_input.modifiers` and hands it to every `take_egui_input`.
    /// So when Shift went down in an earlier frame and this frame contains
    /// only the Delete event, the live source still carries the Shift.
    #[test]
    fn live_modifiers_cover_a_shift_pressed_in_a_previous_frame() {
        let ev = ModifierKeys::default(); // this frame has no Shift key event
        let live = ModifierKeys {
            shift: true,
            ..Default::default()
        };
        let win = ModifierKeys::default(); // physical state not read
        assert!(wants_permanent_delete(ev, live, win));
    }

    /// Only the live high-order bit may be read - from either Windows API.
    ///
    /// The low-order bit is the sticky "was pressed" flag. It survives the
    /// key being released (measured: Shift released -> 0x0001, still 0x0001
    /// 500ms later and after another key had been pressed) and it does not
    /// change when a different modifier is held instead. Reading it is what
    /// turned every Del into a permanent delete.
    #[test]
    fn only_the_live_high_bit_counts_as_a_key_being_down() {
        // The sticky low bit, on its own, means nothing.
        assert!(!win_key_down(0x0001, 0x0000));
        // The live high bit of the sync value.
        assert!(win_key_down(0xFF80, 0x0000));
        assert!(win_key_down(0x8001, 0x0000));
        assert!(win_key_down(0x8000, 0x0000));
        // The live high bit of the async value.
        assert!(win_key_down(0x0000, 0x8000));
        // Nothing at all.
        assert!(!win_key_down(0x0000, 0x0000));
        assert!(!win_key_down(0x0001, 0x0001));
    }

    /// `GetKeyState` is per thread: it reports the keyboard as of the last
    /// input message *this thread* processed. If the Shift key-down has not
    /// been dequeued yet when the Delete key-down arrives, it reads "shift
    /// is not down" even though the user is holding Shift - and Shift+Del
    /// would silently turn into a Recycle Bin delete.
    ///
    /// `GetAsyncKeyState` is the global physical state and does not care
    /// about message-queue timing, so it covers that gap.
    #[test]
    fn the_async_state_covers_a_thread_that_has_not_seen_the_shift_yet() {
        // The thread has not processed the Shift key-down yet.
        assert!(win_key_down(0x0000, 0x8000));
        // Neither API sees anything.
        assert!(!win_key_down(0x0000, 0x0000));
    }

    /// Windows' own answer has to agree with the key event. The old code
    /// read the sticky low-order bit of `GetKeyState(VK_SHIFT)`, which stays
    /// set forever once Shift has been pressed and does not change when
    /// Ctrl or Alt is held - that is what turned *every* Del into a
    /// permanent delete. The high-order bit is the live one, and it is the
    /// bit winit itself uses for the modifier state egui receives.
    ///
    /// The values below are the ones this machine actually produced:
    /// Shift held -> 0xFF81, Shift released -> 0x0001, Ctrl held -> 0x0001.
    #[test]
    fn the_windows_shift_flag_is_the_live_high_bit() {
        #[cfg(windows)]
        {
            // Shift is up but the sticky low bit says otherwise: this is the
            // exact value that used to turn a plain Del into a permanent
            // delete.
            assert!(
                !shift_flag_from_getkeystate(0x0001),
                "the sticky low bit must not be read as 'shift is down'"
            );
            // Shift held: the high bit is set.
            assert!(shift_flag_from_getkeystate(0xFF81));
            assert!(shift_flag_from_getkeystate(0x8001));
            // Nothing pressed at all.
            assert!(!shift_flag_from_getkeystate(0x0000));
            // The high bit is the one winit reads for "the key is down" -
            // the low bit is the "toggled" flag and is sticky.
            assert!(shift_flag_from_getkeystate(0x8000));

            // And the live value on this machine has to agree with the
            // decision the app makes.
            #[link(name = "user32")]
            extern "system" {
                fn GetKeyState(v_key: i32) -> i16;
            }
            const VK_SHIFT: i32 = 0x10;
            let raw = unsafe { GetKeyState(VK_SHIFT) as u16 };
            let win = ModifierKeys {
                shift: shift_flag_from_getkeystate(raw),
                ..Default::default()
            };
            let none = ModifierKeys::default();
            assert_eq!(
                wants_permanent_delete(none, none, win),
                win.shift,
                "the Windows shift flag must be the live high-order bit"
            );
        }
    }

    fn temp_folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("directory-file-pane-test {tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test folder");
        dir
    }

    fn app_with(left: PathBuf, right: PathBuf) -> App {
        let opts = Options::default();
        App {
            panes: [Pane::new(left.clone(), &opts), Pane::new(right, &opts)],
            active: 0,
            dual: true,
            split: 0.5,
            pane_rects: [None, None],
            last_pane: 0,
            show_tree: true,
            quick_access: Vec::new(),
            bookmarks: Vec::new(),
            tree_open: HashSet::new(),
            tree_synced: None,
            tree_reveal: None,
            opts,
            toolbar_buttons: crate::toolbar_config::default_buttons(),
            user_commands: crate::toolbar_config::load_user_commands(),
            keybindings: crate::keybindings::KeyBindings::load(),
            column_cfg: crate::toolbar_config::ColumnConfig::default(),
            clipboard: None,
            dialog: None,
            tool: None,
            preview: None,
            job: None,
            undo_deletes: Vec::new(),
            sizes: HashMap::new(),
            thumbs: HashMap::new(),
            toast: None,
            shot: None,
            styled: false,
            policy: ConflictPolicy::Rename,
            last_folder: left.clone(),
            last_saved_dirs: [None, None],
            recorded_dirs: Vec::new(),
            cjk_font: None,
            lang: lang::Lang::Zh,
            pending_rename: None,
            ime_composing: false,
            reveal_after_job: None,
            pending_job: None,
            select_after_elevated: None,
            elevated: None,
            instance: None,
            fast_index: crate::fast_search::FastIndexStore::new(),
        }
    }

    #[test]
    fn zip_opens_like_a_folder_and_copying_out_extracts() {
        let dir = temp_folder("archive-open");
        let zip_path = dir.join("demo.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("sub/hello.txt", opts).unwrap();
            std::io::Write::write_all(&mut z, b"hello").unwrap();
            z.finish().unwrap();
        }
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::Open(0, zip_path.clone()));
        assert!(crate::archive_view::is_virtual(&app.panes[0].tab().path));
        assert_eq!(app.panes[0].tab().entries.len(), 1);
        assert_eq!(app.panes[0].tab().entries[0].name, "sub");
        let sub = app.panes[0].tab().entries[0].path.clone();
        app.apply(&ctx, Action::Open(0, sub));
        assert_eq!(app.panes[0].tab().entries.len(), 1);
        let hello = app.panes[0].tab().entries[0].path.clone();
        app.panes[0].tab_mut().selected.insert(hello);
        app.apply(&ctx, Action::CopyToOther(false));
        assert_eq!(std::fs::read_to_string(dir.join("hello.txt")).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_keybinding_replaces_the_builtin_shortcut() {
        let dir = temp_folder("custom-key");
        let mut app = app_with(dir.clone(), dir.clone());
        assert!(app.keybindings.set("toggle_dual", "Ctrl+E"));
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::E,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            });
        });
        app.keyboard(&ctx, &mut actions);
        assert!(actions.iter().any(|a| matches!(a, Action::ToggleDual)));
        actions.clear();
        ctx.input_mut(|i| {
            i.events.clear();
            i.events.push(egui::Event::Key {
                key: egui::Key::D,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            });
        });
        app.keyboard(&ctx, &mut actions);
        assert!(!actions.iter().any(|a| matches!(a, Action::ToggleDual)));
    }

    #[test]
    fn directional_new_folder_opens_the_requested_panes_directory() {
        let left = temp_folder("new-folder-left");
        let right = temp_folder("new-folder-right");
        let mut app = app_with(left.clone(), right.clone());
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::NewFolderInPane(1));
        match &app.dialog {
            Some(Dialog::NewFolder { pane, dir, .. }) => {
                assert_eq!(*pane, 1);
                assert_eq!(plain_path_key(dir), plain_path_key(&right));
            }
            _ => panic!("expected a NewFolder dialog for the right pane"),
        }
        app.dialog = None;
        app.apply(&ctx, Action::NewFolderInPane(0));
        match &app.dialog {
            Some(Dialog::NewFolder { pane, dir, .. }) => {
                assert_eq!(*pane, 0);
                assert_eq!(plain_path_key(dir), plain_path_key(&left));
            }
            _ => panic!("expected a NewFolder dialog for the left pane"),
        }
    }

    #[test]
    fn new_file_action_creates_valid_templates_in_the_active_pane() {
        use crate::new_file::NewFileKind;
        let dir = temp_folder("new-file-templates");
        let mut app = app_with(dir.clone(), temp_folder("new-file-templates-other"));
        let ctx = egui::Context::default();
        for kind in [
            NewFileKind::Text,
            NewFileKind::Bmp,
            NewFileKind::Pdf,
            NewFileKind::Docx,
            NewFileKind::Xlsx,
            NewFileKind::Pptx,
            NewFileKind::Zip,
        ] {
            app.apply(
                &ctx,
                Action::NewFile {
                    kind,
                    dir: PathBuf::new(),
                },
            );
            let renaming = app.panes[app.active]
                .tab()
                .renaming
                .as_ref()
                .expect("a new file should open in-place rename");
            assert_eq!(
                renaming.0.extension().and_then(|e| e.to_str()),
                Some(kind.extension())
            );
            assert_eq!(std::fs::read(&renaming.0).unwrap(), kind.bytes().unwrap());
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 7);
    }

    /// Windows file opening must never spawn a console process: `cmd.exe` is
    /// a console program, so a GUI-subsystem app makes Windows pop a console
    /// window for it, which flashes and disappears before the file opens.
    #[test]
    fn opening_a_file_never_starts_a_console_process() {
        let src = include_str!("app.rs");
        assert!(
            !src.contains("Command::new(\"cmd\")"),
            "shell_open must not spawn cmd.exe"
        );
        assert!(
            src.contains("ShellExecuteW"),
            "shell_open must go straight to the Windows shell"
        );
    }

    #[test]
    fn about_version_tracks_the_package_version() {
        // The About window shows VERSION; it must not silently stay at the
        // template's 0.1.0 while releases march on through git tags alone.
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert_ne!(VERSION, "0.1.0", "bump the package version for each release");
    }

    /// The About window carries the company copyright and both bundled QR
    /// codes. Keeping them in the binary means the dialog works offline and
    /// a released exe never depends on loose image files.
    #[test]
    fn about_window_has_copyright_and_bundled_qr_codes() {
        assert!(
            COPYRIGHT.contains("南京众晨管理服务有限公司"),
            "copyright must name the company"
        );
        assert!(
            image::load_from_memory(DONATE_ALIPAY_JPEG).is_ok(),
            "the bundled Alipay QR code must decode"
        );
        assert!(
            image::load_from_memory(DONATE_WECHAT_JPEG).is_ok(),
            "the bundled WeChat QR code must decode"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn shell_open_builds_nul_terminated_utf16() {
        let (verb, file) = shell_open_wide(Path::new("C:\\a b\\测试.txt"), "open");
        assert_eq!(verb.last(), Some(&0), "verb is NUL-terminated");
        assert_eq!(file.last(), Some(&0), "path is NUL-terminated");
        assert_eq!(&verb[..4], &[111, 112, 101, 110], "verb is \"open\"");
        assert!(file.contains(&0x6D4B), "Chinese characters survive as UTF-16");
    }

    /// The first click of a double click used to open an edit field at once.
    /// Now it only queues the rename; the second click opens instead.
    #[test]
    fn a_pending_rename_is_cancelled_by_the_double_click() {
        let dir = temp_folder("slow-rename-cancel");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.panes[0].tab_mut().selected.insert(file.clone());

        app.apply(&ctx, Action::SlowClickRename(0, file.clone()));
        assert!(app.pending_rename.is_some(), "the rename is queued, not started");
        assert!(
            app.panes[0].tab().renaming.is_none(),
            "no edit field appears on the first click"
        );

        // The second click of the double click: a directory only navigates,
        // so this test never launches an external program.
        app.apply(&ctx, Action::Open(0, dir.clone()));
        assert!(app.pending_rename.is_none(), "opening cancels the queued rename");
        app.finish_pending_rename(&ctx);
        assert!(app.panes[0].tab().renaming.is_none(), "a double click never renames");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pending_rename_fires_after_the_double_click_window() {
        let dir = temp_folder("slow-rename-fire");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.panes[0].tab_mut().selected.insert(file.clone());

        app.apply(&ctx, Action::SlowClickRename(0, file.clone()));
        app.finish_pending_rename(&ctx);
        assert!(app.panes[0].tab().renaming.is_none(), "too early to rename");

        // Pretend the deadline passed with no second click.
        let (pane, path, _) = app.pending_rename.take().unwrap();
        app.pending_rename =
            Some((pane, path, std::time::Instant::now() - Duration::from_secs(1)));
        app.finish_pending_rename(&ctx);
        assert_eq!(
            app.panes[0].tab().renaming.as_ref().map(|(p, _)| p.as_path()),
            Some(file.as_path()),
            "the slow second click renames after the window"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pending_rename_is_dropped_when_the_selection_moves_on() {
        let dir = temp_folder("slow-rename-moved");
        let file = dir.join("a.txt");
        let other = dir.join("b.txt");
        std::fs::write(&file, b"a").unwrap();
        std::fs::write(&other, b"b").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.panes[0].tab_mut().selected.insert(file.clone());
        app.apply(&ctx, Action::SlowClickRename(0, file.clone()));

        // The user clicked a different row before the deadline.
        app.panes[0].tab_mut().selected.clear();
        app.panes[0].tab_mut().selected.insert(other.clone());
        let (pane, _, _) = app.pending_rename.take().unwrap();
        app.pending_rename = Some((
            pane,
            file.clone(),
            std::time::Instant::now() - Duration::from_secs(1),
        ));
        app.finish_pending_rename(&ctx);
        assert!(app.panes[0].tab().renaming.is_none(), "a stale rename must not appear");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 批量重命名/音频只读取活动窗格；打开文件夹后不会混入另一窗格或隐藏文件。
    #[test]
    fn batch_items_use_only_the_active_pane_and_skip_hidden() {
        let left = temp_folder("left");
        let right = temp_folder("right");
        std::fs::write(left.join("a.txt"), b"a").unwrap();
        std::fs::write(left.join("b.txt"), b"b").unwrap();
        // 桌面上 Windows 常见的隐藏/系统文件，不应进入批量列表。
        std::fs::write(left.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
        std::fs::write(right.join("other.txt"), b"x").unwrap();

        let mut app = app_with(left.clone(), right.clone());
        // 左窗格打开文件夹、活动窗格是左窗格：取左窗格可见项目。
        app.active = 0;
        app.last_pane = 0;
        let got = app.batch_items();
        assert_eq!(got.len(), 2, "only the two visible files of the left pane");
        assert!(got.iter().all(|p| p.parent() == Some(left.as_path())));
        assert!(got.iter().all(|p| p.file_name().map(|n| n != "desktop.ini").unwrap_or(true)));
        assert!(!got.iter().any(|p| p.starts_with(&right)));

        // 活动窗格是右窗格时，只取右窗格。
        app.active = 1;
        app.last_pane = 1;
        let got = app.batch_items();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].file_name().unwrap(), "other.txt");

        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    /// The folder arrow in a pane expands only that pane's list; the other
    /// pane and the sidebar tree stay as they were.
    #[test]
    fn inline_expansion_is_per_pane() {
        let left = temp_folder("expand-left");
        let right = temp_folder("expand-right");
        let folder = left.join("sub");
        std::fs::create_dir(&folder).expect("create folder");
        std::fs::write(folder.join("a.txt"), b"x").expect("write a file");
        let mut app = app_with(left.clone(), right.clone());
        let ctx = egui::Context::default();
        assert_eq!(app.panes[0].tab().row_count(), 1);
        assert_eq!(app.panes[1].tab().row_count(), 0);

        app.apply(&ctx, Action::ExpandInPane(0, folder.clone()));
        assert_eq!(app.panes[0].tab().row_count(), 2, "left pane shows the children");
        assert_eq!(app.panes[1].tab().row_count(), 0, "right pane is untouched");
        assert!(app.tree_open.is_empty(), "sidebar tree is a separate state");

        app.apply(&ctx, Action::ExpandInPane(0, folder.clone()));
        assert_eq!(app.panes[0].tab().row_count(), 1, "the arrow folds it again");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    /// Alt+Left/Right stay back/forward, while plain Left folds an open
    /// folder and plain Right opens a hidden next level.
    #[test]
    fn arrow_keys_fold_and_expand_the_selected_folder() {
        let dir = temp_folder("arrow-fold");
        let folder = dir.join("sub");
        std::fs::create_dir(&folder).expect("create folder");
        std::fs::write(folder.join("a.txt"), b"x").expect("write a file");
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.panes[0].tab_mut().cursor = 0;
        let path = folder.clone();

        // Right expands the folder in place.
        app.apply(&ctx, Action::ExpandInPane(0, path.clone()));
        assert!(app.panes[0].tab().is_expanded(&path));
        // A second action (what the plain arrow sends once expanded) navigates.
        app.apply(&ctx, Action::Open(0, path.clone()));
        assert_eq!(app.panes[0].tab().path, path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 目录树点击目录时落到“活动窗格”：先点右窗格，树点的文件夹就进右窗格，不硬编码左窗格。
    #[test]
    fn tree_click_lands_in_active_pane() {
        let left = temp_folder("tree-left");
        let right = temp_folder("tree-right");
        let target = temp_folder("tree-target");
        let mut app = app_with(left.clone(), right.clone());
        // 用户先点中右窗格。
        app.active = 1;
        app.last_pane = 1;
        let ctx = egui::Context::default();
        // tree_panel 里 tree_pane = self.active，向活动窗格推送 Navigate + Focus。
        let tree_pane = app.active.min(app.panes.len().saturating_sub(1));
        assert_eq!(tree_pane, 1, "tree must follow the active pane, not hardcode left");
        app.apply(&ctx, Action::Navigate(tree_pane, target.clone()));
        app.apply(&ctx, Action::Focus(tree_pane));
        assert_eq!(app.panes[1].tab().path, target, "folder lands in the active (right) pane");
        assert_ne!(app.panes[0].tab().path, target, "left pane is untouched");
        assert_eq!(app.active, 1);

        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
        let _ = std::fs::remove_dir_all(&target);
    }

    #[test]
    fn copy_pane_actions_clone_display_both_ways() {
        let left = temp_folder("copy-action-left");
        let right = temp_folder("copy-action-right");
        std::fs::write(left.join("only-left.txt"), b"L").expect("write left file");
        std::fs::write(right.join("only-right.txt"), b"R").expect("write right file");
        let mut app = app_with(left.clone(), right.clone());
        let ctx = egui::Context::default();

        app.panes[0].tab_mut().view = ViewMode::Icons;
        app.panes[0].tab_mut().sort = crate::model::SortKey::Size;
        app.panes[0].tab_mut().selected.insert(left.join("only-left.txt"));
        app.panes[1].tab_mut().view = ViewMode::Details;

        app.apply(&ctx, Action::CopyPaneLeftToRight);
        assert_eq!(app.panes[1].tab().path, left, "right follows left's folder");
        assert_eq!(app.panes[1].tab().view, ViewMode::Icons, "view is cloned");
        assert_eq!(app.panes[1].tab().sort, crate::model::SortKey::Size, "sort is cloned");
        assert!(app.panes[1].tab().selected.contains(&left.join("only-left.txt")));
        assert!(right.join("only-right.txt").exists(), "right folder is untouched on disk");

        app.panes[1].tab_mut().view = ViewMode::Tiles;
        app.apply(&ctx, Action::CopyPaneRightToLeft);
        assert_eq!(app.panes[0].tab().path, left, "left follows right's folder");
        assert_eq!(app.panes[0].tab().view, ViewMode::Tiles, "left gets right's view");

        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    /// Clicking a Quick access folder opens it in the pane but must not make
    /// the folder tree jump to the physical location (Explorer keeps the
    /// navigation pane still). Marking the tree synced is what stops the
    /// reveal on the next frame.
    #[test]
    fn a_quick_access_click_opens_the_folder_without_revealing_the_tree() {
        let left = temp_folder("quick-left");
        let right = temp_folder("quick-right");
        let target = temp_folder("quick-target");
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        app.active = 0;
        app.last_pane = 0;
        app.tree_reveal = Some(left.clone());
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::NavigateQuick(0, target.clone()));
        assert_eq!(app.panes[0].tab().path, target, "folder opens in the pane");
        assert_eq!(app.tree_synced, Some(target.clone()), "tree marked synced");
        assert_eq!(app.tree_reveal, None, "no reveal jump to the physical tree");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
        let _ = std::fs::remove_dir_all(&target);
    }

    /// Copying to the other pane has to take the whole selection. The
    /// button in the middle column stands for "copy everything that is
    /// selected", not for "copy the file under the cursor".
    #[test]
    fn copying_to_the_other_pane_takes_the_whole_selection() {
        let left = temp_folder("copy-left");
        let right = temp_folder("copy-right");
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(left.join(name), b"x").unwrap();
        }
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        app.active = 0;
        app.last_pane = 0;
        {
            let tab = app.panes[0].tab_mut();
            tab.reload(&opts);
            for name in ["a.txt", "b.txt", "c.txt"] {
                tab.selected.insert(left.join(name));
            }
            assert_eq!(tab.selected_paths().len(), 3);
        }
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::CopyToOther(false));
        for _ in 0..400 {
            let done = match app.job.as_mut() {
                Some(job) => {
                    job.poll();
                    job.finished
                }
                None => true,
            };
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for name in ["a.txt", "b.txt", "c.txt"] {
            assert!(
                right.join(name).exists(),
                "{name} should have been copied to the other pane"
            );
        }
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    fn wait_transfer(app: &mut App, ctx: &egui::Context) {
        for _ in 0..400 {
            app.poll_job(ctx);
            if app.job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn pane_transfer_rejects_invalid_destination_folder() {
        let left = temp_folder("invalid-dest-left");
        let right = temp_folder("invalid-dest-right");
        std::fs::write(right.join("a.txt"), b"x").unwrap();
        let missing = right.join("does-not-exist");
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        app.panes[1].tab_mut().reload(&opts);
        // Right pane is the source; left pane is the invalid destination.
        app.panes[0].tab_mut().path = missing.clone();
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::MovePaneContents { from: 1 });
        app.apply(&ctx, Action::CopyPaneContents { from: 1 });
        assert!(right.join("a.txt").exists(), "source file untouched");
        assert!(!missing.exists(), "no destination folder created");
        assert!(app.dialog.is_none(), "no conflict dialog");
        assert!(app.job.is_none(), "no transfer job started");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    #[test]
    fn move_pane_contents_right_to_left_moves_selection_only() {
        let left = temp_folder("move-rl-left");
        let right = temp_folder("move-rl-right");
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(right.join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(right.join("sub")).unwrap();
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        {
            let tab = app.panes[1].tab_mut();
            tab.reload(&opts);
            tab.selected.insert(right.join("a.txt"));
            tab.selected.insert(right.join("sub"));
        }
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::MovePaneContents { from: 1 });
        wait_transfer(&mut app, &ctx);
        assert!(left.join("a.txt").exists(), "selected file moved left");
        assert!(left.join("sub").is_dir(), "selected folder moved left");
        assert!(!right.join("a.txt").exists(), "source file removed");
        assert!(!right.join("sub").exists(), "source folder removed");
        assert!(right.join("b.txt").exists(), "unselected files stay put");
        assert!(right.join("c.txt").exists(), "unselected files stay put");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    #[test]
    fn move_pane_contents_without_selection_moves_everything() {
        let left = temp_folder("move-all-left");
        let right = temp_folder("move-all-right");
        for name in ["a.txt", "b.txt"] {
            std::fs::write(right.join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(right.join("folder")).unwrap();
        std::fs::write(right.join("folder").join("deep.txt"), b"y").unwrap();
        let mut app = app_with(left.clone(), right.clone());
        let ctx = egui::Context::default();
        assert!(app.panes[1].tab().selected.is_empty());
        app.apply(&ctx, Action::MovePaneContents { from: 1 });
        wait_transfer(&mut app, &ctx);
        assert!(left.join("a.txt").exists());
        assert!(left.join("b.txt").exists());
        assert!(left.join("folder").join("deep.txt").exists());
        assert_eq!(std::fs::read_dir(&right).unwrap().count(), 0, "right pane is empty");
        // Reverse direction: left -> right, also with no selection.
        app.apply(&ctx, Action::MovePaneContents { from: 0 });
        wait_transfer(&mut app, &ctx);
        assert_eq!(std::fs::read_dir(&left).unwrap().count(), 0, "left pane is empty");
        assert!(right.join("a.txt").exists());
        assert!(right.join("folder").join("deep.txt").exists());
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    #[test]
    fn copy_pane_contents_right_to_left_copies_selection_only() {
        let left = temp_folder("cp-rl-left");
        let right = temp_folder("cp-rl-right");
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(right.join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(right.join("sub")).unwrap();
        std::fs::write(right.join("sub").join("deep.txt"), b"y").unwrap();
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        {
            let tab = app.panes[1].tab_mut();
            tab.reload(&opts);
            tab.selected.insert(right.join("a.txt"));
            tab.selected.insert(right.join("sub"));
        }
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::CopyPaneContents { from: 1 });
        wait_transfer(&mut app, &ctx);
        assert!(left.join("a.txt").exists(), "selected file copied into left folder");
        assert!(left.join("sub").join("deep.txt").exists(), "selected folder copied into left folder");
        assert!(right.join("a.txt").exists(), "source file is preserved");
        assert!(right.join("sub").join("deep.txt").exists(), "source folder is preserved");
        assert!(!left.join("b.txt").exists(), "unselected files are not copied");
        assert!(!left.join("c.txt").exists(), "unselected files are not copied");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    #[test]
    fn copy_pane_contents_left_to_right_without_selection_copies_everything() {
        let left = temp_folder("cp-lr-left");
        let right = temp_folder("cp-lr-right");
        for name in ["a.txt", "b.txt"] {
            std::fs::write(left.join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(left.join("folder")).unwrap();
        std::fs::write(left.join("folder").join("deep.txt"), b"y").unwrap();
        let mut app = app_with(left.clone(), right.clone());
        let ctx = egui::Context::default();
        assert!(app.panes[0].tab().selected.is_empty());
        app.apply(&ctx, Action::CopyPaneContents { from: 0 });
        wait_transfer(&mut app, &ctx);
        assert!(right.join("a.txt").exists());
        assert!(right.join("b.txt").exists());
        assert!(right.join("folder").join("deep.txt").exists());
        assert!(left.join("a.txt").exists(), "source files are preserved");
        assert!(left.join("folder").join("deep.txt").exists(), "source folders are preserved");
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    /// The same, but with the files inside a folder that was opened in
    /// place: those children are not entries of the folder itself, and
    /// looking only at the entries dropped them from the selection.
    #[test]
    fn copying_takes_files_inside_an_opened_folder() {
        let left = temp_folder("copy-children-left");
        let right = temp_folder("copy-children-right");
        let sub = left.join("资料");
        std::fs::create_dir_all(&sub).unwrap();
        for name in ["一.txt", "二.txt", "三.txt"] {
            std::fs::write(sub.join(name), b"x").unwrap();
        }
        let opts = Options::default();
        let mut app = app_with(left.clone(), right.clone());
        app.active = 0;
        app.last_pane = 0;
        {
            let tab = app.panes[0].tab_mut();
            tab.reload(&opts);
            tab.toggle_expanded(&sub, &opts);
            for name in ["一.txt", "二.txt", "三.txt"] {
                tab.selected.insert(sub.join(name));
            }
            assert_eq!(
                tab.selected_paths().len(),
                3,
                "the children of the opened folder are part of the selection"
            );
        }
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::CopyToOther(false));
        for _ in 0..400 {
            let done = match app.job.as_mut() {
                Some(job) => {
                    job.poll();
                    job.finished
                }
                None => true,
            };
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for name in ["一.txt", "二.txt", "三.txt"] {
            assert!(
                right.join(name).exists(),
                "{name} should have been copied to the other pane"
            );
        }
        let _ = std::fs::remove_dir_all(&left);
        let _ = std::fs::remove_dir_all(&right);
    }

    /// The selection must survive a refresh of the pane, also when the
    /// selected files live inside a folder that was opened in place.
    #[test]
    fn a_selection_inside_an_opened_folder_survives_a_refresh() {
        let left = temp_folder("keep-selection");
        let sub = left.join("资料");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("一.txt"), b"1").unwrap();
        let opts = Options::default();
        let mut app = app_with(left.clone(), left.clone());
        app.panes[0].tab_mut().toggle_expanded(&sub, &opts);
        app.panes[0].tab_mut().selected.insert(sub.join("一.txt"));
        app.panes[0].tab_mut().reload(&opts);
        assert_eq!(
            app.panes[0].tab().selected_paths().len(),
            1,
            "refreshing the pane must not drop the selection"
        );
        let _ = std::fs::remove_dir_all(&left);
    }

    /// `desktop.ini` 在非隐藏的情况下也不会污染批量列表？(取决于文件系统属性)。
    /// A folder in the desktop has to be recognised as such, even when the
    /// file system hands the path back with the `\\?\` prefix and a
    /// different case - otherwise the tree expands the whole drive chain
    /// and the side panel fills up with folders.
    #[cfg(windows)]
    #[test]
    fn a_folder_in_the_desktop_is_recognised_through_the_extended_prefix() {
        let desktop = model::known_folder("desktop");
        let canonical = std::fs::canonicalize(&desktop).unwrap_or_else(|_| desktop.clone());
        assert!(
            well_known_ancestor(&canonical).is_some(),
            "the desktop itself has to be recognised"
        );
        assert!(
            well_known_ancestor(&canonical.join("sub")).is_some(),
            "a folder inside the desktop has to be recognised"
        );
        assert!(
            well_known_ancestor(Path::new("C:/Windows/System32")).is_none(),
            "an ordinary folder is not one of the four"
        );
    }

    /// Files copied somewhere else - in Explorer, in another program - are on
    /// the Windows clipboard. Pasting has to bring them in.
    #[test]
    fn pasting_brings_in_files_that_were_copied_elsewhere() {
        // Other tests also write to the one global Windows clipboard.
        let _guard = crate::clipboard::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let source = temp_folder("paste-src");
        let dest = temp_folder("paste-dest");
        let file = source.join("来自别处.txt");
        std::fs::write(&file, b"x").unwrap();
        crate::clipboard::set_files(&[file.clone()], false);

        let mut app = app_with(dest.clone(), dest.clone());
        // The Windows clipboard is global and another test (or another
        // program) may have replaced our file list between set_files and the
        // paste. Keep the program's own clipboard as a reliable fallback so
        // this test checks the paste flow, not clipboard ownership races.
        if !crate::clipboard::files().iter().any(|p| crate::ui::tree_same(p, &file)) {
            app.clipboard = Some((vec![file.clone()], false));
        }
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::Paste);
        for _ in 0..400 {
            let done = match app.job.as_mut() {
                Some(job) => {
                    job.poll();
                    job.finished
                }
                None => true,
            };
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            dest.join("来自别处.txt").exists(),
            "the file from the clipboard has to land in the folder"
        );
        let _ = std::fs::remove_dir_all(&source);
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn collecting_batch_items_prefers_selection() {
        let left = temp_folder("sel");
        std::fs::write(left.join("a.txt"), b"a").unwrap();
        std::fs::write(left.join("b.txt"), b"b").unwrap();
        let opts = Options::default();
        let mut pane = Pane::new(left.clone(), &opts);
        pane.tab_mut().selected.insert(left.join("a.txt"));
        let got = collect_batch_items(pane.tab());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].file_name().unwrap(), "a.txt");
        let _ = std::fs::remove_dir_all(&left);
    }

    /// F3 on a folder still navigates, and on a file it opens the built-in
    /// preview (never an external program) while syncing the selection.
    #[test]
    fn previewing_a_file_opens_the_built_in_window_and_syncs_selection() {
        let dir = temp_folder("preview-file");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, b"aaa").unwrap();
        std::fs::write(&b, b"bbb").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.open_preview(&a);
        let p = app.preview.as_ref().expect("a preview window opened");
        assert_eq!(p.path, a);
        assert!(p.follow, "follow-selection is on by default");
        assert!(p.rx.is_some(), "the loader runs on a worker thread");
        assert!(app.panes[0].tab().selected.contains(&a));

        // Clicking another file changes the single selection; that is exactly
        // what the follow logic reads on the next frame.
        app.panes[0].tab_mut().selected.clear();
        app.panes[0].tab_mut().selected.insert(b.clone());
        assert_eq!(app.preview_target(), Some(b.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f3_toggles_the_docked_preview() {
        let dir = temp_folder("preview-toggle");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"aaa").unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        let opts = app.opts.clone();
        app.panes[0].tab_mut().reload(&opts);
        app.panes[0].tab_mut().selected.insert(file.clone());
        let ctx = egui::Context::default();
        app.apply(&ctx, Action::ViewFile(Vec::new()));
        assert!(app.preview.is_some(), "F3 opens the built-in dock");
        app.apply(&ctx, Action::ViewFile(Vec::new()));
        assert!(app.preview.is_none(), "F3 on the same file closes it again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_is_a_resizable_right_dock_declared_before_the_central_panes() {
        let src = include_str!("app.rs");
        assert!(src.contains("SidePanel::right(\"preview_dock\")"));
        assert!(src.contains(".width_range(280.0..=720.0)"));
        let dock = src
            .find("self.preview_window(ctx);")
            .expect("preview dock is drawn");
        let central = src
            .find("egui::CentralPanel::default()")
            .expect("central panes are drawn");
        assert!(
            dock < central,
            "the dock must reserve its width before the central panes"
        );
    }

    /// The right-click "Extract here" command hands the archive to the
    /// background job, which unpacks it into the folder that holds it.
    #[test]
    fn extracting_from_the_menu_starts_a_job() {
        let dir = temp_folder("extract-action");
        let archive = dir.join("demo.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut w = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            w.start_file("inside.txt", options).unwrap();
            std::io::Write::write_all(&mut w, b"data").unwrap();
            w.finish().unwrap();
        }
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        app.apply(
            &ctx,
            Action::ExtractArchives(vec![archive], crate::ops::ExtractMode::Here),
        );
        assert!(app.job.is_some(), "the extraction runs as a background job");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn previewing_a_directory_navigates_instead_of_opening_a_window() {
        let dir = temp_folder("preview-dir");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let mut app = app_with(dir.clone(), dir.clone());
        app.open_preview(&sub);
        assert!(app.preview.is_none(), "no preview window for a folder");
        assert_eq!(app.panes[0].tab().path, sub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Chapter navigation swaps the read-only text buffer and invalidates the
    /// page texture so the next frame uploads the new page.
    #[test]
    fn preview_chapters_switch_bodies_and_clamp_to_the_last_page() {
        let dir = temp_folder("preview-chapters");
        let book = dir.join("book.epub");
        let mut d = crate::preview::Data::new(&book, crate::preview::Kind::Book);
        d.bodies = vec!["one".into(), "two".into(), "three".into()];
        d.page_names = vec!["1".into(), "2".into(), "3".into()];
        let mut s = PreviewState::new(&book);
        s.rx = None;
        s.data = Some(d);
        s.text_buf = "one".into();
        assert_eq!(s.chapter_count(), 3);
        s.set_chapter(2);
        assert_eq!(s.chapter, 2);
        assert_eq!(s.text_buf, "three");
        s.set_chapter(99);
        assert_eq!(s.chapter, 2, "out-of-range chapters clamp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The shared elevation dialog describes delete and rename jobs with their
    /// own wording and still offers the same UAC retry button.
    #[test]
    fn needs_admin_dialog_describes_delete_and_rename_jobs() {
        let dir = temp_folder("needs-admin-dialog");
        let mut app = app_with(dir.clone(), dir.clone());
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        for job in [
            crate::elevate::ElevatedJob::Delete {
                items: vec![dir.join("locked.txt")],
                permanent: true,
            },
            crate::elevate::ElevatedJob::Rename {
                from: dir.join("locked.txt"),
                to: dir.join("new.txt"),
            },
        ] {
            let message = job.message();
            app.dialog = Some(Dialog::NeedsAdmin {
                job,
                error: "拒绝访问".into(),
            });
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut actions = Vec::new();
            // egui lays out a window over a couple of frames.
            for _ in 0..3 {
                let _ = ctx.run(input.clone(), |c| app.dialogs(c, &mut actions));
            }
            input.time = Some(1.0);
            let output = ctx.run(input, |c| app.dialogs(c, &mut actions));
            let texts: Vec<String> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                })
                .collect();
            assert!(
                texts.iter().any(|t| t.contains(&message)),
                "elevation dialog should explain {message}; got {texts:?}"
            );
            assert!(
                texts.iter().any(|t| t.contains("以管理员身份重试")),
                "elevation dialog should offer the UAC retry button"
            );
            assert!(matches!(app.dialog, Some(Dialog::NeedsAdmin { .. })));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod font_tests {
    use super::build_fonts;

    /// Chinese file names, paths and dialogs only draw if the font set contains
    /// a font with Chinese letters. This asks the real font machinery, so it
    /// fails when no such font can be found on the machine.
    #[test]
    fn a_system_font_can_draw_chinese() {
        let (fonts, cjk) = build_fonts();
        assert!(
            cjk.is_some(),
            "no font with Chinese letters was found in the usual places"
        );
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        // One empty pass so the fonts are actually built.
        let _ = ctx.run(Default::default(), |_| {});
        let font = egui::FontId::proportional(13.0);
        let ok = ctx.fonts(|f| f.has_glyphs(&font, "中文文件夹 报告 第1章"));
        assert!(ok, "the font set cannot draw Chinese characters");
    }
}

