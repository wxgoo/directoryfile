//! Everything the window draws: the tab strip, the path bar, the file list in
//! each view mode, the status bar and the folder tree.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

use crate::icons::{self, Icon};
use crate::lang;
use crate::model::{self, format_size_auto, format_time, pretty_path, SortKey, ViewMode};
use crate::ops::TerminalShell;
use crate::panel::{Pane, Tab};
use crate::text_menu::{apply_text_edit_command, rename_byte_offsets, rename_paste_text, rename_replace, text_edit_menu, TextEditCommand};

// Colours come from the active palette, so one menu switch restyles the whole
// window. The old names stay (as functions) to keep the call sites readable.
macro_rules! theme_colors {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(
            #[allow(non_snake_case)]
            pub fn $name() -> Color32 {
                crate::theme::current().$field
            }
        )*
    };
}

theme_colors! {
    BG_WINDOW => bg_window,
    BG_PANE => bg_pane,
    BG_TOOLBAR => bg_toolbar,
    BG_STRIP => bg_strip,
    BORDER => border,
    LIST_BG => list_bg,
    HEADER_BG => header_bg,
    TEXT => text,
    TEXT_DIM => text_dim,
    SEL_ACTIVE => sel_active,
    SEL_INACTIVE => sel_inactive,
    TRACE => trace,
    HOVER => hover,
    ACCENT => accent,
    ICON_OFF => icon_off,
    ROW_ALT => row_alt,
}

pub fn cr(n: u8) -> egui::CornerRadius {
    egui::CornerRadius::same(n)
}

/// Paint a three-stop horizontal gradient (pink -> cream -> pink, etc.) used
/// by the bright star-chart skins on the menu bar and toolbar.
pub fn paint_gradient(painter: &egui::Painter, rect: Rect, colors: [Color32; 3]) {
    use egui::epaint::{Mesh, Vertex};
    let mid = rect.center().x;
    for (x0, x1, c0, c1) in [
        (rect.left(), mid, colors[0], colors[1]),
        (mid, rect.right(), colors[1], colors[2]),
    ] {
        let mesh = Mesh {
            indices: vec![0, 1, 2, 0, 2, 3],
            vertices: vec![
                Vertex {
                    pos: egui::pos2(x0, rect.top()),
                    uv: egui::Pos2::ZERO,
                    color: c0,
                },
                Vertex {
                    pos: egui::pos2(x1, rect.top()),
                    uv: egui::Pos2::ZERO,
                    color: c1,
                },
                Vertex {
                    pos: egui::pos2(x1, rect.bottom()),
                    uv: egui::Pos2::ZERO,
                    color: c1,
                },
                Vertex {
                    pos: egui::pos2(x0, rect.bottom()),
                    uv: egui::Pos2::ZERO,
                    color: c0,
                },
            ],
            texture_id: egui::TextureId::default(),
        };
        painter.add(mesh);
    }
}

pub fn paint_theme_gradient(ui: &mut egui::Ui) {
    if let Some(colors) = crate::theme::gradient() {
        paint_gradient(ui.painter(), ui.max_rect(), colors);
    }
}

/// The card shown when a folder has no visible rows. A single 13px line in
/// the top-left corner looks like a rendering mistake; a centred card with a
/// folder glyph and a short hint reads as an intentional empty state.
///
/// This only paints - the underlying empty area keeps its own click handler,
/// so right-clicking anywhere still opens the folder menu.
fn empty_state(ui: &mut egui::Ui, area: Rect, title: &str, hint: &str) {
    if area.width() < 180.0 || area.height() < 100.0 {
        return;
    }
    let p = ui.painter().clone();
    let w = 360.0_f32.min(area.width() - 48.0).max(200.0);
    let h = 132.0_f32.min(area.height() - 32.0).max(96.0);
    let card = Rect::from_center_size(area.center(), Vec2::new(w, h));
    p.rect_filled(card, cr(12), ROW_ALT());
    p.rect_stroke(card, cr(12), Stroke::new(1.0_f32, BORDER()), egui::StrokeKind::Outside);
    let icon = Rect::from_center_size(
        egui::pos2(card.center().x, card.top() + 36.0),
        Vec2::splat(44.0),
    );
    icons::folder(&p, icon, false, false);
    p.text(
        egui::pos2(card.center().x, card.top() + 79.0),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(16.0),
        TEXT(),
    );
    p.text(
        egui::pos2(card.center().x, card.top() + 105.0),
        Align2::CENTER_CENTER,
        hint,
        FontId::proportional(12.0),
        TEXT_DIM(),
    );
}

/// Draw a file's icon: the shell's own icon when Windows supplies one, else
/// the built-in paper/folder glyph. Used by every view so the same file looks
/// the same everywhere.
fn entry_icon(
    ctx: &egui::Context,
    p: &egui::Painter,
    rect: Rect,
    path: &Path,
    ext: &str,
    is_dir: bool,
) {
    crate::sysicons::file_icon(ctx, p, rect, path, ext, is_dir);
}

/// 目录树路径追踪：`path` 是 `current` 本身或其祖先目录？
/// 归一化去掉 Windows `\\?\` 前缀与末尾分隔符后，做**组件级** `starts_with`，
/// 避免 `C:\UsersX` 被误判为 `C:\Users` 的子目录；大小写在 Windows 上不敏感。
pub fn tree_on_path(current: &Path, path: &Path) -> bool {
    let cur = model::pretty_path(current);
    let p = model::pretty_path(path);
    if cur.is_empty() || p.is_empty() {
        return false;
    }
    let (cur, p) = if cfg!(windows) {
        (cur.to_lowercase(), p.to_lowercase())
    } else {
        (cur, p)
    };
    let cur = Path::new(&cur);
    let p = Path::new(&p);
    cur.starts_with(p)
}

/// 目录树“选中”判定：归一化 `\\?\` 前缀/末尾分隔符/大小写后相等。
pub fn tree_same(a: &Path, b: &Path) -> bool {
    let mut x = model::pretty_path(a);
    let mut y = model::pretty_path(b);
    if cfg!(windows) {
        x = x.to_lowercase();
        y = y.to_lowercase();
    }
    x == y
}

#[derive(Clone, Debug)]
pub enum Action {
    Navigate(usize, PathBuf),
    /// Open a Quick access folder in a pane without scrolling the folder tree
    /// to its physical location - Explorer keeps the navigation pane still.
    NavigateQuick(usize, PathBuf),
    Open(usize, PathBuf),
    OpenNewTab(usize, PathBuf),
    /// Open a file with a specific program picked from the "Open with" menu.
    OpenWithFile(PathBuf, crate::open_with::OpenWithApp),
    /// Show the system's "choose an app" dialog for a file.
    OpenWithDialog(PathBuf),
    Up(usize),
    Back(usize),
    Forward(usize),
    /// Jump to a slot in the pane's existing navigation history.
    GoHistory(usize, usize),
    Refresh(usize),
    NewTab(usize),
    CloseTab(usize, usize),
    SelectTab(usize, usize),
    SetView(usize, ViewMode),
    SetSort(usize, SortKey),
    SetFilter(usize, String),
    ToggleDual,
    /// Copy the left pane's folder to the right pane (right follows left).
    MirrorLeftToRight,
    /// Copy the right pane's folder to the left pane (left follows right).
    MirrorRightToLeft,
    /// Clone the left pane's full display state into the right pane (menu / command palette).
    CopyPaneLeftToRight,
    /// Clone the right pane's full display state into the left pane (menu / command palette).
    CopyPaneRightToLeft,
    /// Copy files from one pane into the other pane's currently open folder.
    /// `from` is the source pane index (0 = left, 1 = right).
    CopyPaneContents { from: usize },
    /// Exchange the two panes' folders and active tab.
    SwapPanes,
    /// Switch the whole window to another colour theme.
    SetTheme(crate::theme::Theme),
    ToggleTree,
    ToggleHidden,
    ToggleSystemMetadata,
    /// XYplorer "Tree Path Tracing": highlight full ancestor path in folder tree.
    ToggleTreePathTracing,
    /// Q-Dir / XYplorer "Colour by type": tint file names by extension.
    ToggleColourByType,
    /// Collapse/expand a folder node in the sidebar tree.
    ToggleTreeNode(PathBuf),
    /// Collapse/expand the next level of a folder inside a pane's file list.
    ExpandInPane(usize, PathBuf),
    ToggleFoldersFirst,
    ToggleNumeric,
    NewFolderDialog(PathBuf),
    /// Open the new-folder dialog rooted at the given pane's current directory.
    NewFolderInPane(usize),
    /// Add or remove the active pane's current folder from the sidebar bookmarks.
    ToggleBookmark,
    /// Add or remove an arbitrary folder (a navigation-tree node) from the
    /// bookmarks, without changing which pane is active.
    ToggleBookmarkPath(PathBuf),
    /// Drop a folder from the Quick access snapshot and the on-disk recent
    /// list (Explorer's "Remove from Quick access").
    ForgetQuickAccess(PathBuf),
    /// Create a new file from a template in this folder.
    NewFile {
        kind: crate::new_file::NewFileKind,
        dir: PathBuf,
    },
    RenameDialog(Vec<PathBuf>),
    /// Start renaming one entry inside the list (F2 on a single selection).
    StartRename(usize, PathBuf),
    /// A plain click on the one already-selected row. The rename is queued
    /// until the double-click window has passed, so a fast double click
    /// opens the file instead of turning its name into an edit field.
    SlowClickRename(usize, PathBuf),
    /// The typed name is finished: write it to disk.
    CommitRename(usize, PathBuf, String),
    CancelRename(usize),
    DeleteDialog(Vec<PathBuf>),
    /// Delete for good (Shift+Delete), without the Recycle Bin.
    DeletePermanent(Vec<PathBuf>),
    /// Ctrl+Z: restore the most recent delete from the Recycle Bin.
    Undo,
    /// Pack the selection into a zip archive.
    Compress(Vec<PathBuf>),
    /// Paste the clipboard into the other pane.
    PasteToOther,
    /// Open a terminal (cmd or PowerShell, normal or elevated) in this folder.
    /// An empty path means the folder the pane is showing.
    OpenTerminal(PathBuf, TerminalShell, bool),
    /// Run an executable file as administrator (UAC prompt via the shell).
    RunAsAdmin(PathBuf),
    /// Open the Recycle Bin.
    OpenRecycle,
    /// Let a double-click on the desktop open this program.
    BatchRename(Vec<PathBuf>),
    AudioTags(Vec<PathBuf>),
    /// Unpack archives into the folder that holds them, or into a new folder
    /// of their own. An empty list means "use the current selection".
    ExtractArchives(Vec<PathBuf>, crate::ops::ExtractMode),
    /// Unpack archives with an outside program (7-Zip / WinRAR / tar).
    ExtractArchivesExternal(Vec<PathBuf>),
    SearchFiles,
    /// Ctrl+F: instant full-disk search with file-manager result operations.
    FastSearch,
    /// Ctrl+Shift+U: WizTree-inspired disk usage analysis window.
    DiskUsage(PathBuf),
    /// Copy or move an explicit list of paths to the other pane.
    TransferItems(Vec<PathBuf>, bool),
    /// Move selected files/folders from pane `from` to the other pane; when
    /// nothing is selected, move every entry of the source pane.
    MovePaneContents { from: usize },
    ViewFile(Vec<PathBuf>),
    Properties(Vec<PathBuf>),
    CopyToOther(bool),
    Copy,
    Cut,
    Paste,
    SelectAll(usize),
    InvertSelection(usize),
    CalcSizes(usize),
    CopyPath(Vec<PathBuf>),
    ShellOpen(PathBuf),
    PathDialog(usize),
    /// Connect to GitHub / Gitee, download a newer build and replace this one.
    CheckUpdate,
    About,
    /// Open the tree-shaped HTML user manual.
    Manual,
    /// Open the donation QR codes with the About button alongside.
    Donate,
    /// Switch between administrator and normal privilege modes (restarts app).
    TogglePrivilegeMode,
    Quit,
    Message(String, String),
    Focus(usize),
    SetPolicy(crate::ops::ConflictPolicy),
    SetLang(crate::lang::Lang),
    /// Files were dropped on a folder. The destination is always a real
    /// directory (the other pane, a tree node, or the active pane for files
    /// dropped in from Windows).
    DropFiles(Vec<PathBuf>, PathBuf, bool),
    /// Ctrl+P: open the searchable command palette.
    CommandPalette,
    /// Ctrl+Shift+D: compare and sync the two panes.
    CompareFolders,
    /// Open the toolbar / column customization dialog.
    CustomizeToolbar,
    /// Open the shortcut customisation dialog (custom combos + Vim mode).
    CustomizeKeybindings,
    /// Open the file-operations log dialog.
    OperationLog,
    /// Run a user-defined toolbar command by index.
    RunUserCommand(usize),
    /// Open the selected file in the built-in F4 text editor.
    EditFile(Vec<PathBuf>),
    /// Extract virtual archive items into a real destination folder.
    ExtractFromArchive(Vec<PathBuf>, PathBuf),
    /// Open the safe, reversible shell integration / default file manager dialog.
    ShellIntegration,
    /// Open the system / special directory visibility settings dialog.
    SystemDirs,
    /// Execute a folder-sync plan produced by the compare window.
    SyncFiles(Vec<crate::compare::SyncOp>),
    /// A command id chosen in the palette; `apply` maps it back to an Action.
    RunCommand(String),
}

pub struct Thumb {
    pub tex: Option<egui::TextureHandle>,
    pub size: Vec2,
}

fn menu_close(ui: &mut egui::Ui) {
    ui.close_menu();
}

// ---------------------------------------------------------------- tab strip

fn tab_strip(ui: &mut egui::Ui, pane: &mut Pane, actions: &mut Vec<Action>, index: usize) {
    let h = 27.0;
    let w = ui.available_width();
    let (strip, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(strip, cr(0), BG_STRIP());
    painter.line_segment(
        [strip.left_bottom(), strip.right_bottom()],
        Stroke::new(1.0_f32, BORDER()),
    );
    let font = FontId::proportional(13.0);
    let mut x = strip.left() + 3.0;
    let active_i = pane.current;
    for (i, tab) in pane.tabs.iter().enumerate() {
        let title = tab.title();
        let tw = ui
            .fonts(|f| f.layout_no_wrap(title.clone(), font.clone(), TEXT()).size().x);
        let tab_w = (tw + 44.0).clamp(92.0, 230.0);
        let rect = Rect::from_min_size(
            egui::pos2(x, strip.top() + 3.0),
            Vec2::new(tab_w, h - 4.0),
        );
        let resp = ui.interact(rect, ui.id().with(("tab", index, i)), Sense::click());
        let is_active = i == active_i;
        if is_active {
            painter.rect_filled(rect, cr(3), crate::theme::current().list_bg);
            painter.rect_filled(
                Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), 2.0)),
                cr(0),
                ACCENT(),
            );
        } else if resp.hovered() {
            painter.rect_filled(rect, cr(3), crate::theme::current().tab_bg);
        }
        icons::folder(
            &painter,
            Rect::from_min_size(
                egui::pos2(rect.left() + 8.0, rect.center().y - 6.0),
                Vec2::new(12.0, 12.0),
            ),
            false,
            false,
        );
        let color = if is_active { TEXT() } else { TEXT_DIM() };
        let galley = painter.layout(title, font.clone(), color, tab_w - 46.0);
        painter.galley(
            egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
        let close = Rect::from_center_size(
            egui::pos2(rect.right() - 11.0, rect.center().y),
            Vec2::new(15.0, 15.0),
        );
        if is_active || resp.hovered() {
            let cresp = ui.interact(close, ui.id().with(("tabclose", index, i)), Sense::click());
            if cresp.hovered() {
                painter.rect_filled(close, cr(2), crate::theme::current().tab_close);
            }
            icons::paint(&painter, Icon::Close, close.shrink(4.0), TEXT_DIM());
            if cresp.clicked() {
                actions.push(Action::CloseTab(index, i));
            }
        }
        if resp.clicked() {
            actions.push(Action::SelectTab(index, i));
        }
        x += tab_w + 1.0;
    }
    let plus = Rect::from_min_size(
        egui::pos2(x + 4.0, strip.center().y - 9.0),
        Vec2::new(18.0, 18.0),
    );
    let presp = ui.interact(plus, ui.id().with(("newtab", index)), Sense::click());
    if presp.hovered() {
        painter.rect_filled(plus, cr(3), crate::theme::current().tab_plus);
    }
    icons::paint(&painter, Icon::Plus, plus.shrink(3.0), TEXT_DIM());
    if presp.clicked() {
        actions.push(Action::NewTab(index));
    }
}

// ----------------------------------------------------------------- path bar

fn path_bar(ui: &mut egui::Ui, pane: &mut Pane, actions: &mut Vec<Action>, index: usize) {
    let row_h = 36.0;
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(row, cr(0), BG_PANE());

    // Each pane carries its own navigation buttons, its own filter box and
    // its own drive picker, so a pane can be sent somewhere without being
    // clicked first. The buttons are generous 32x32 plates with a 24px glyph:
    // the old 18px hairline arrows were hard to read, especially the up
    // arrow and the back/forward pair.
    let can_back = pane.tab().hist > 0;
    let can_fwd = pane.tab().hist + 1 < pane.tab().history.len();
    let can_up = pane.tab().parent().is_some();
    let history = pane.tab().history.clone();
    let hist = pane.tab().hist;
    let nav_w = 32.0;
    let nav_top = row.top() + 2.0;
    let nav_h = row.bottom() - 2.0 - nav_top;
    let mut nav_x = row.left() + 4.0;
    let nav_items: [(Icon, bool, String); 5] = [
        (Icon::Back, can_back, lang::bi("后退 — 右键查看历史", "Back — right-click for history").into()),
        (Icon::Forward, can_fwd, lang::bi("前进 — 右键查看历史", "Forward — right-click for history").into()),
        (Icon::Up, can_up, lang::bi("上级文件夹 (Backspace)", "Up one folder (Backspace)").into()),
        (Icon::Home, true, lang::bi("主文件夹 — 右键常用位置", "Home — right-click for locations").into()),
        (Icon::Refresh, true, lang::bi("刷新当前文件夹 (F5)", "Refresh current folder (F5)").into()),
    ];
    for (i, (icon, enabled, tip)) in nav_items.into_iter().enumerate() {
        let rect = Rect::from_min_size(egui::pos2(nav_x, nav_top), Vec2::new(nav_w, nav_h));
        nav_x += nav_w + 2.0;
        let resp = ui.interact(rect, ui.id().with(("nav", index, i)), Sense::click());
        let down = enabled && resp.is_pointer_button_down_on();
        // Each button has its own plate and frame, like the big Explorer /
        // Directory Opus buttons, instead of sharing one cramped grey strip.
        if enabled && (resp.hovered() || down) {
            painter.rect_filled(rect, cr(6), if down { ACCENT() } else { HOVER() });
        }
        painter.rect_stroke(
            rect,
            cr(6),
            Stroke::new(1.2_f32, crate::theme::current().border),
            egui::StrokeKind::Outside,
        );
        // A greyed arrow still has to be seen as a button that is there and
        // not available yet, so it keeps the picture's mid grey rather than
        // fading into the background.
        let ink = if !enabled {
            crate::theme::current().text_muted
        } else if down {
            Color32::WHITE
        } else {
            TEXT()
        };
        let glyph = Rect::from_center_size(rect.center(), Vec2::splat(24.0));
        icons::paint_weighted(&painter, icon, glyph, ink, 1.35);
        let resp = if enabled { resp.on_hover_text(tip) } else { resp };
        if enabled && i < 2 {
            let back = i == 0;
            resp.context_menu(|ui| {
                ui.set_min_width(240.0);
                ui.label(
                    egui::RichText::new(lang::bi("最近访问的位置", "Recent locations")).strong(),
                );
                ui.separator();
                let slots: Vec<usize> = if back {
                    (0..hist).rev().collect()
                } else {
                    (hist + 1..history.len()).collect()
                };
                for slot in slots {
                    let label = pretty_path(&history[slot]);
                    if ui.button(label).clicked() {
                        actions.push(Action::GoHistory(index, slot));
                        ui.close_menu();
                    }
                }
            });
        }
        if enabled && i == 3 {
            resp.context_menu(|ui| {
                ui.set_min_width(190.0);
                ui.label(egui::RichText::new(lang::bi("常用位置", "Locations")).strong());
                ui.separator();
                for (label, path) in [
                    (lang::bi("主目录", "Home").to_string(), model::home_dir()),
                    (lang::bi("桌面", "Desktop").to_string(), model::known_folder("desktop")),
                    (lang::bi("文档", "Documents").to_string(), model::known_folder("documents")),
                    (lang::bi("下载", "Downloads").to_string(), model::known_folder("downloads")),
                    (lang::t(lang::Key::ThisComputer).to_string(), PathBuf::from(model::THIS_PC)),
                ] {
                    if ui.button(label).clicked() {
                        actions.push(Action::Navigate(index, path));
                        ui.close_menu();
                    }
                }
            });
        }
        if enabled && resp.clicked() {
            actions.push(match i {
                0 => Action::Back(index),
                1 => Action::Forward(index),
                2 => Action::Up(index),
                3 => Action::Navigate(index, model::home_dir()),
                _ => Action::Refresh(index),
            });
        }
    }
    // Directory Opus-style location field: drive menu, current-path crumbs,
    // folder drop-down and inline path editing. It always reflects `tab.path`.
    let fx1 = row.right() - 4.0;
    let filter_w = if w < 560.0 { 84.0 } else { 116.0 };
    let fx0 = fx1 - filter_w;
    let path_rect = Rect::from_min_max(
        egui::pos2(nav_x + 5.0, nav_top),
        egui::pos2(fx0 - 7.0, row.bottom() - 3.0),
    );
    if path_rect.width() > 100.0 {
        path_field(ui, pane, actions, index, path_rect);
    }

    // Quick filter box.
    let tab = pane.tab_mut();
    let before = tab.filter.clone();
    let hint = if before.is_empty() {
        lang::t(lang::Key::FilterHint)
    } else {
        ""
    };
    let text_color = if before.is_empty() { TEXT_DIM() } else { TEXT() };
    ui.scope(|ui| {
        ui.visuals_mut().extreme_bg_color = crate::theme::current().list_bg;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0_f32, crate::theme::current().field_border);
        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::new(1.0_f32, crate::theme::current().field_border_hover);
        ui.visuals_mut().widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT());
        let filter_id = egui::Id::new(("filter", index));
        crate::text_menu::field_with_menu(
            ui,
            filter_id,
            &mut tab.filter,
            false,
            |ui, value| {
                ui.put(
                    Rect::from_min_max(egui::pos2(fx0, row.top() + 3.0), egui::pos2(fx1, row.bottom() - 3.0)),
                    egui::TextEdit::singleline(value)
                        .id(filter_id)
                        .hint_text(hint)
                        .text_color(text_color)
                        .font(FontId::proportional(12.0))
                        .margin(egui::Margin::symmetric(5, 3)),
                )
            },
        );
    });
    if tab.filter != before {
        actions.push(Action::SetFilter(index, tab.filter.clone()));
    }
}

/// The child folders shown by a breadcrumb's little drop-down arrow. This is
/// the Directory Opus detail: every path segment is both a button to navigate
/// and a menu of the directories directly beneath it.
fn folder_children(path: &Path) -> Vec<(String, PathBuf)> {
    if model::is_this_pc(path) {
        let zh = lang::cur() == lang::Lang::Zh;
        return crate::drives::drives()
            .into_iter()
            .map(|d| {
                let label = if zh {
                    format!("本地磁盘 ({})", d.short())
                } else {
                    format!("Local Disk ({})", d.short())
                };
                (label, d.root)
            })
            .collect();
    }
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(path) {
        for entry in rd.flatten() {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                out.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                ));
            }
        }
    }
    out.sort_by(|a, b| model::natural_cmp(&a.0, &b.0));
    out.truncate(100);
    out
}

/// One folder row inside the address-bar menu: a folder glyph, the short
/// name, and the full path on hover. Same shape as Explorer's menu entries.
fn menu_folder_row(ui: &mut egui::Ui, label: &str, full_path: &str) -> egui::Response {
    // The default Ui layout is vertical: without `horizontal` the icon and
    // the label would land on two separate lines.
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 20.0), Sense::hover());
        icons::folder(ui.painter(), icon_rect, false, false);
        ui.add(
            egui::Button::new(egui::RichText::new(label).size(12.5))
                .frame(false)
                .min_size(Vec2::new(0.0, 22.0)),
        )
        .on_hover_text(full_path)
    })
    .inner
}

/// Only the classic XP (Luna) address bar paints its drive crumb blue - that
/// deep blue link is the signature of the theme. Every other theme keeps the
/// drive in the same neutral text colour as the folder crumbs, so the
/// breadcrumb does not read as a wall of bright blue.
fn drive_crumb_is_accent(_theme: crate::theme::Theme) -> bool {
    false
}

/// One breadcrumb label: text only, with an underline on hover - never a
/// button plate around it.
fn crumb_text(
    ui: &mut egui::Ui,
    p: &egui::Painter,
    id: egui::Id,
    label: &str,
    x: &mut f32,
    cy: f32,
    ink: Color32,
) -> egui::Response {
    let font = FontId::proportional(12.5);
    let w = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), ink).size().x);
    let rect = Rect::from_min_size(egui::pos2(*x, cy - 11.0), Vec2::new(w, 22.0));
    *x += w;
    let resp = ui.interact(rect, id, Sense::click());
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    p.text(
        egui::pos2(rect.left(), cy),
        Align2::LEFT_CENTER,
        label,
        font,
        if hot { ACCENT() } else { ink },
    );
    if hot {
        p.line_segment(
            [
                egui::pos2(rect.left(), rect.bottom() - 1.0),
                egui::pos2(rect.right(), rect.bottom() - 1.0),
            ],
            Stroke::new(1.0_f32, ACCENT()),
        );
    }
    resp
}

/// Reserved width at the right end of the address bar for click-to-edit.
/// Keeping this non-zero is what lets a long breadcrumb chain still be copied.
const PATH_TAIL_W: f32 = 22.0;

/// The click-to-edit strip at the right end of the address bar.
///
/// Even when the breadcrumb dropdown is pushed hard against the right edge
/// (long paths), this strip stays at least `PATH_TAIL_W` wide so the user can
/// always click it to edit and copy the whole folder path, like Explorer.
fn path_tail_edit_rect(inner: Rect, child_right: f32, right_start: f32) -> Rect {
    let tail_left = (child_right + 4.0).min(right_start - PATH_TAIL_W);
    Rect::from_min_max(
        egui::pos2(tail_left, inner.top()),
        egui::pos2(right_start, inner.bottom()),
    )
}

/// The breadcrumb chain for a pane path: This PC → drive → each folder.
///
/// Kept as one list so a This PC path yields exactly one crumb. Building the
/// "This PC" and drive segments separately used to repeat the same label
/// three times and draw two stray `›` arrows.
fn breadcrumb_chain(current: &Path) -> Vec<(String, PathBuf)> {
    let this_pc = model::is_this_pc(current);
    let pc_label = lang::bi("此电脑", "This PC").to_string();
    let mut crumbs: Vec<(String, PathBuf)> =
        vec![(pc_label, PathBuf::from(model::THIS_PC))];
    if this_pc {
        return crumbs;
    }
    if let Some(loc) = crate::archive_view::parse(current) {
        let name = loc
            .archive
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| loc.archive.display().to_string());
        let parent = loc.archive.parent().unwrap_or(&loc.archive).to_path_buf();
        crumbs.push((name, parent));
        let mut inner = String::new();
        for seg in loc.inner.split('/').filter(|s| !s.is_empty()) {
            if !inner.is_empty() {
                inner.push('/');
            }
            inner.push_str(seg);
            let child = crate::archive_view::Location {
                archive: loc.archive.clone(),
                inner: inner.clone(),
            };
            crumbs.push((seg.to_string(), crate::archive_view::encode(&child)));
        }
        return crumbs;
    }
    let drive_label = crate::drives::drive_of(current)
        .map(|c| format!("{c}:"))
        .unwrap_or_else(|| "…".into());
    let drive_root = current
        .ancestors()
        .last()
        .unwrap_or(current)
        .to_path_buf();
    if !tree_same(&drive_root, Path::new(model::THIS_PC)) {
        crumbs.push((drive_label, drive_root));
    }
    for ancestor in current.ancestors().collect::<Vec<_>>().into_iter().rev().skip(1) {
        if tree_same(ancestor, Path::new(model::THIS_PC)) {
            continue;
        }
        let label = ancestor
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| pretty_path(ancestor));
        crumbs.push((label, ancestor.to_path_buf()));
    }
    crumbs
}

/// Interpret what the user typed or pasted into the address bar, including
/// opening an archive as a virtual folder.
fn path_entry_target(raw: &str) -> Option<PathBuf> {
    let target = PathBuf::from(raw.trim().trim_matches('"'));
    if target.as_os_str().is_empty() {
        return None;
    }
    Some(if crate::archive_view::supported(&target) && target.is_file() {
        let loc = crate::archive_view::Location {
            archive: target,
            inner: String::new(),
        };
        crate::archive_view::encode(&loc)
    } else {
        target
    })
}

/// Explorer's address-bar right-click menu (available anywhere on the
/// breadcrumb strip, not just inside the text box): copy the current path,
/// paste a path and go there, or switch to the editable path field.
fn path_menu_contents(
    ui: &mut egui::Ui,
    path: &Path,
    begin_edit: &mut bool,
    navigate: &mut Option<PathBuf>,
) {
    ui.set_min_width(210.0);
    if ui.button(lang::bi("复制地址(C)", "Copy address")).clicked() {
        ui.ctx().copy_text(crate::model::pretty_path(path));
        ui.memory_mut(|m| m.close_popup());
    }
    if ui.button(lang::bi("粘贴并转到(P)", "Paste and go")).clicked() {
        let mut target = crate::clipboard::text().and_then(|text| {
            path_entry_target(text.split(['\r', '\n']).next().unwrap_or_default())
        });
        // Explorer also navigates to a folder copied as a file (CF_HDROP).
        if target.is_none() {
            target = crate::clipboard::files().into_iter().next();
        }
        if let Some(target) = target {
            *navigate = Some(target);
        }
        ui.memory_mut(|m| m.close_popup());
    }
    ui.separator();
    if ui.button(lang::bi("编辑地址(E)", "Edit address")).clicked() {
        *begin_edit = true;
        ui.memory_mut(|m| m.close_popup());
    }
}

fn path_field(
    ui: &mut egui::Ui,
    pane: &mut Pane,
    actions: &mut Vec<Action>,
    index: usize,
    rect: Rect,
) {
    // The address strip is plain text on the toolbar, not a framed input:
    // only the editable path field (when active) draws its own box.
    let painter = ui.painter().clone();
    painter.rect_filled(rect, cr(3), BG_PANE());

    let mut navigate: Option<PathBuf> = None;
    let mut begin_edit = false;
    let tab = pane.tab_mut();
    if !tab.path_editing {
        tab.path_text = pretty_path(&tab.path);
    }
    if tab.path_editing {
        let edit_rect = rect.shrink2(Vec2::new(4.0, 2.0));
        let id = egui::Id::new(("inline_path", index));
        // egui's TextEdit collapses the selection on a right-click; remember
        // the range before the widget sees the event so the menu can Copy it.
        let before_click = egui::TextEdit::load_state(ui.ctx(), id)
            .and_then(|s| s.cursor.char_range());
        let secondary = ui.input(|i| i.pointer.secondary_pressed());
        let resp = ui.put(
            edit_rect,
            egui::TextEdit::singleline(&mut tab.path_text)
                .id(id)
                .font(FontId::proportional(12.5))
                .margin(egui::Margin::symmetric(4, 3)),
        );
        if secondary {
            if let Some(range) = before_click {
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), id);
            }
        }
        let command = text_edit_menu(ui, &resp, id, &tab.path_text);
        if let Some(cmd) = command {
            apply_text_edit_command(ui.ctx(), id, cmd, &mut tab.path_text, false);
        }
        let menu_open = resp.context_menu_opened();
        if tab.path_focus || command.is_some() || menu_open {
            resp.request_focus();
            tab.path_focus = false;
        }
        // Opening the text menu must not end path editing or navigate.
        if !menu_open && command.is_none() && resp.lost_focus() {
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(target) = path_entry_target(&tab.path_text) {
                    navigate = Some(target);
                }
            }
            tab.path_editing = false;
            tab.path_text = pretty_path(&tab.path);
        }
    } else {
        // Plain, box-free breadcrumb: labels and enlarged chevrons only.
        let inner = rect.shrink2(Vec2::new(4.0, 1.0));
        let cy = inner.center().y;
        let p = ui.painter().clone();
        let current = tab.path.clone();
        // One shared right-click menu for the whole address strip. egui's
        // `Response::context_menu` uses a single global menu state, so hooking
        // it onto every crumb makes the responses cancel each other out.
        let path_menu_id = ui.make_persistent_id(("path_context_menu", index));
        let strip = ui.interact(rect, ui.id().with(("path_strip", index)), Sense::hover());
        let right_clicked = ui.input(|i| {
            i.pointer.secondary_clicked()
                && i.pointer.interact_pos().is_some_and(|pos| rect.contains(pos))
        });
        if right_clicked {
            ui.memory_mut(|m| m.toggle_popup(path_menu_id));
        }
        let crumbs = breadcrumb_chain(&current);
        let all_crumbs = crumbs.clone();
        let font = FontId::proportional(12.5);
        let text_w = |s: &str| {
            ui.fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), TEXT()).size().x)
        };
        // Reserve a fixed tail for the click-to-edit strip so it never
        // collapses to zero width on long paths. Explorer always lets you
        // click the empty part of the address bar to edit/copy the whole path;
        // before this, a long breadcrumb chain pushed the editable tail to
        // width 0 and the address bar became impossible to copy from.
        let right_start = inner.right() - 24.0;
        // Crumbs stop before the reserved tail; the dropdown chevron sits in
        // the gap between the last crumb and that tail.
        let crumbs_right = right_start - PATH_TAIL_W;
        // Every crumb is measured the same way; the leading folder glyph is
        // the only fixed width. The last crumb keeps its own width so the
        // dropdown chevron always sits right after it.
        let fixed = 20.0;
        let budget = (crumbs_right - inner.left() - 6.0 - fixed).max(40.0);
        let mut shown: Vec<(String, PathBuf)> = Vec::new();
        let mut used = 0.0_f32;
        let mut omitted = false;
        for (label, path) in crumbs.iter().rev() {
            let w = text_w(label) + 17.0;
            if used + w > budget && !shown.is_empty() {
                omitted = true;
                break;
            }
            used += w;
            shown.push((label.clone(), path.clone()));
        }
        shown.reverse();

        let mut x = inner.left();
        // Explorer puts a folder glyph before the "This PC" crumb.
        let icon_rect = Rect::from_min_size(egui::pos2(x, cy - 10.0), Vec2::new(18.0, 20.0));
        x += 20.0;
        icons::folder(&p, icon_rect, false, false);

        // `…` joins the crumbs as a real (non-navigable) item so it gets the
        // same `›` separator as every other segment.
        let mut display: Vec<(String, Option<PathBuf>)> = Vec::new();
        if omitted {
            display.push(("…".to_string(), None));
        }
        display.extend(shown.into_iter().map(|(l, p)| (l, Some(p))));

        let last = display.len().saturating_sub(1);
        for (i, (label, path)) in display.iter().enumerate() {
            let is_last = i == last;
            let is_drive = label.len() == 2 && label.ends_with(':');
            let colour = if path.is_none() {
                TEXT_DIM()
            } else if is_drive && drive_crumb_is_accent(crate::theme::current_theme()) {
                ACCENT()
            } else {
                TEXT()
            };
            let resp = crumb_text(
                ui, &p, ui.id().with(("path_crumb", index, i)), label,
                &mut x, cy, colour,
            );
            match path {
                None => {
                    let menu_id = ui.make_persistent_id(("path_omitted_menu", index));
                    if resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(menu_id));
                    }
                    egui::popup::popup_below_widget(
                        ui,
                        menu_id,
                        &resp,
                        egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(220.0);
                            for (label, path) in &all_crumbs {
                                if ui.button(label.as_str()).clicked() {
                                    navigate = Some(path.clone());
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        },
                    );
                }
                Some(p) => {
                    if resp.clicked() {
                        navigate = Some(p.clone());
                    }
                }
            }
            if !is_last {
                // A separator only: Explorer has no per-crumb arrow plates.
                icons::paint_weighted(
                    &p,
                    Icon::ChevronRight,
                    Rect::from_center_size(egui::pos2(x + 7.0, cy), Vec2::splat(15.0)),
                    TEXT_DIM(),
                    1.5,
                );
                x += 17.0;
            }
        }

        // Explorer puts the one dropdown chevron right after the last crumb:
        // it lists the children of that folder, so it belongs beside its
        // name, not at the far right edge of the address strip.
        let child_rect = Rect::from_min_size(
            egui::pos2((x + 2.0).min(crumbs_right - 2.0), cy - 11.0),
            Vec2::new(18.0, 22.0),
        );
        let child = ui.interact(child_rect, ui.id().with(("path_children", index)), Sense::click());
        icons::paint_weighted(
            &p,
            Icon::ChevronDown,
            Rect::from_center_size(child_rect.center(), Vec2::splat(15.0)),
            if child.hovered() { ACCENT() } else { TEXT_DIM() },
            1.5,
        );
        let current_id = ui.make_persistent_id(("current_children", index));
        if child.clicked() {
            ui.memory_mut(|m| m.toggle_popup(current_id));
        }
        let current_for_menu = current.clone();
        egui::popup::popup_below_widget(
            ui,
            current_id,
            &child,
            egui::popup::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(280.0);
                if ui.button(lang::t(lang::Key::TypePath)).clicked() {
                    begin_edit = true;
                    ui.memory_mut(|m| m.close_popup());
                }
                ui.separator();

                // Quick access lives in the left navigation tree now, above
                // This PC - the same place Explorer puts it. This menu only
                // lists the folders directly inside the current folder.
                ui.label(
                    egui::RichText::new(lang::t(lang::Key::Subfolders))
                        .strong()
                        .size(12.0)
                        .color(TEXT_DIM()),
                );
                let children = folder_children(&current_for_menu);
                if children.is_empty() {
                    ui.label(
                        egui::RichText::new(lang::bi("没有子文件夹", "No subfolders"))
                            .color(TEXT_DIM()),
                    );
                }
                for (name, child_path) in children {
                    let hint = pretty_path(&child_path);
                    if menu_folder_row(ui, &name, &hint).clicked() {
                        navigate = Some(child_path);
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            },
        );

        // Clicking the empty tail of the address strip edits the path, the
        // way Explorer does - no pencil glyph needed. The tail starts after
        // the dropdown so the two never fight over the same pixels. It is
        // always at least TAIL_W wide (reserved above), even on long paths.
        let edit_rect = path_tail_edit_rect(inner, child_rect.right(), right_start);
        if edit_rect.width() > 8.0 {
            let resp = ui
                .interact(edit_rect, ui.id().with(("path_edit", index)), Sense::click())
                .on_hover_text(lang::t(lang::Key::TypePath));
            if resp.hovered() {
                p.line_segment(
                    [
                        egui::pos2(edit_rect.left(), edit_rect.bottom() - 1.0),
                        egui::pos2(edit_rect.right(), edit_rect.bottom() - 1.0),
                    ],
                    Stroke::new(1.0_f32, ACCENT()),
                );
            }
            if resp.clicked() {
                begin_edit = true;
            }
        }
        if ui.memory(|m| m.is_popup_open(path_menu_id)) {
            let path_for_menu = current.clone();
            egui::popup::popup_below_widget(
                ui,
                path_menu_id,
                &strip,
                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                |ui| path_menu_contents(ui, &path_for_menu, &mut begin_edit, &mut navigate),
            );
        }
    }
    if begin_edit {
        let tab = pane.tab_mut();
        tab.path_editing = true;
        tab.path_focus = true;
        tab.path_text = pretty_path(&tab.path);
        // Select the whole path on entry, like Explorer: one click then Ctrl+C
        // copies the entire folder path without the user dragging a selection.
        let id = egui::Id::new(("inline_path", index));
        let mut state = egui::widgets::text_edit::TextEditState::load(ui.ctx(), id)
            .unwrap_or_default();
        let end = tab.path_text.chars().count();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(end),
        )));
        state.store(ui.ctx(), id);
    }
    if let Some(path) = navigate {
        actions.push(Action::Navigate(index, path));
    }
}

/// The small `C:` button beside a pane's Refresh button. Clicking it lists
/// every drive with its free space, and picking one sends this pane there.
fn drive_picker(
    ui: &mut egui::Ui,
    pane: &Pane,
    actions: &mut Vec<Action>,
    index: usize,
    rect: Rect,
) {
    let here = pane.tab().path.clone();
    let current = crate::drives::drive_of(&here);
    let label = match current {
        Some(letter) => format!("{letter}:"),
        None => match here.components().next() {
            Some(_) => here
                .ancestors()
                .last()
                .map(|p| p.to_path_buf())
                .unwrap_or(here.clone())
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| pretty_path(&here)),
            None => pretty_path(&here),
        },
    };
    let mut picked: Option<PathBuf> = None;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.visuals_mut().widgets.inactive.weak_bg_fill = crate::theme::current().list_bg;
            ui.visuals_mut().widgets.inactive.bg_stroke =
                Stroke::new(1.0_f32, crate::theme::current().field_border);
            ui.visuals_mut().widgets.hovered.weak_bg_fill = HOVER();
            ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT());
            egui::ComboBox::from_id_salt(("drive", index))
                .selected_text(label)
                .width(rect.width())
                .show_ui(ui, |ui| {
                    for drive in crate::drives::drives() {
                        #[cfg(windows)]
                        let chosen = current == Some(drive.letter);
                        #[cfg(not(windows))]
                        let chosen = here.starts_with(&drive.root);
                        let row = ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter()
                                .circle_filled(dot.center(), 3.5, drive_colour(drive.kind));
                            ui.selectable_label(chosen, drive.detail())
                        });
                        if row.inner.clicked() {
                            picked = Some(drive.root.clone());
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button(lang::t(lang::Key::ThisComputer)).clicked() {
                        picked = Some(PathBuf::from("\\"));
                        ui.close_menu();
                    }
                });
        },
    );
    if let Some(path) = picked {
        actions.push(Action::Navigate(index, path));
    }
}

/// A small colour per kind of drive, so the list can be read at a glance.
fn drive_colour(kind: crate::drives::DriveKind) -> Color32 {
    use crate::drives::DriveKind;
    match kind {
        DriveKind::Fixed => Color32::from_rgb(0x30, 0x70, 0xB0),
        DriveKind::Removable => Color32::from_rgb(0x3C, 0x9E, 0x5A),
        DriveKind::Network => Color32::from_rgb(0x00, 0x8C, 0x9C),
        DriveKind::CdRom => Color32::from_rgb(0xC8, 0x8A, 0x2E),
        DriveKind::Ram => Color32::from_rgb(0x8B, 0x5C, 0xC4),
        DriveKind::Other => Color32::from_rgb(0x80, 0x80, 0x80),
    }
}

// ------------------------------------------------------------- status strip

/// The bottom status strip is anchored to the pane's bottom edge, never to the
/// running widget cursor, so both panes always align even if one body overflows.
fn pane_status_rect(full: Rect, h: f32) -> Rect {
    Rect::from_min_size(egui::pos2(full.left(), full.bottom() - h), Vec2::new(full.width(), h))
}

fn status_bar(ui: &mut egui::Ui, tab: &Tab, rect: Rect, active: bool) {
    let painter = ui.painter().clone();
    painter.rect_filled(rect, cr(0), crate::theme::current().status_bg);
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, BORDER()),
    );
    let (folders, files, bytes) = tab.counts();
    let filtering = !tab.filter.trim().is_empty();
    let left = if filtering {
        format!(
            "{}  •  {}",
            lang::shown_of(tab.row_count(), tab.entries.len()),
            lang::folders_files(folders, files)
        )
    } else {
        lang::folders_files(folders, files)
    };
    let (sf, sfi, sbytes) = tab.selection_size();
    let right = if sf + sfi > 0 {
        format!("{} ({})", lang::selected(sf + sfi), format_size_auto(sbytes))
    } else {
        format_size_auto(bytes)
    };
    // Oxide Explorer shows free disk space in the status bar. Derive it from
    // the drive that holds this pane's current directory.
    let drive_free = crate::drives::drive_for_path(&tab.path)
        .and_then(|d| {
            d.free.map(|free| {
                format!(
                    "{}  {} {}",
                    d.short(),
                    lang::bi("剩余", "free"),
                    format_size_auto(free)
                )
            })
        });
    let font = FontId::proportional(11.8);
    let right_w = ui.fonts(|f| f.layout_no_wrap(right.clone(), font.clone(), TEXT_DIM()).size().x);
    let left_full = match &drive_free {
        Some(free) => format!("{left}  •  {free}"),
        None => left.clone(),
    };
    let left_w = ui.fonts(|f| f.layout_no_wrap(left_full.clone(), font.clone(), TEXT_DIM()).size().x);
    let left = if left_w + right_w + 24.0 > rect.width() {
        left
    } else {
        left_full
    };
    if active {
        painter.circle_filled(
            egui::pos2(rect.left() + 6.0, rect.center().y),
            2.5,
            ACCENT(),
        );
    }
    painter.text(
        egui::pos2(rect.left() + (if active { 15.0 } else { 7.0 }), rect.center().y),
        Align2::LEFT_CENTER,
        left,
        FontId::proportional(11.8),
        if active { TEXT_DIM() } else { crate::theme::current().text_muted },
    );
    painter.text(
        egui::pos2(rect.right() - 7.0, rect.center().y),
        Align2::RIGHT_CENTER,
        right,
        FontId::proportional(11.8),
        TEXT_DIM(),
    );
}

// --------------------------------------------------------------- mouse menu

/// Archives get their own unpack commands instead. Windows' "open with"
/// entries for them are unreliable (CompressedFolder delegates through the
/// shell, HaoZip can re-compress the archive into `D:.zip`), so do not offer
/// the submenu for any recognised archive type.
#[allow(dead_code)] // fallback menu when the native shell menu is unavailable
fn open_with_applicable(path: &Path, is_dir: bool) -> bool {
    !is_dir && crate::ops::archive_kind(path).is_none()
}

/// A single archive should not be zipped into another archive. Keep the
/// command for multi-selections, which may mix archives with ordinary files.
#[allow(dead_code)] // fallback menu when the native shell menu is unavailable
fn compress_applicable(path: &Path, multi: bool) -> bool {
    multi || crate::ops::archive_kind(path).is_none()
}

/// Paths handed to the shell menu: the whole selection when the clicked row
/// is part of it, otherwise just that row (Explorer selects it first).
fn shell_menu_paths(tab: &Tab, clicked: &Path) -> Vec<PathBuf> {
    // A moved/deleted file can linger in the selection until the pane reloads.
    // Handing a dead path to IContextMenu makes the whole native menu fail,
    // so only pass paths that still exist and always include the clicked row.
    if tab.selected.contains(clicked) && tab.selected.len() > 1 {
        let mut paths: Vec<PathBuf> = tab
            .selected
            .iter()
            .filter(|p| p.exists())
            .cloned()
            .collect();
        if !paths.iter().any(|p| p == clicked) {
            paths.push(clicked.to_path_buf());
        }
        paths
    } else {
        vec![clicked.to_path_buf()]
    }
}

const NATIVE_OPEN_NEW_TAB: u32 = crate::shell_menu::CUSTOM_FIRST + 1;
const NATIVE_COPY_OTHER: u32 = crate::shell_menu::CUSTOM_FIRST + 2;
const NATIVE_MOVE_OTHER: u32 = crate::shell_menu::CUSTOM_FIRST + 3;
const NATIVE_EXTRACT_HERE: u32 = crate::shell_menu::CUSTOM_FIRST + 4;
const NATIVE_EXTRACT_FOLDER: u32 = crate::shell_menu::CUSTOM_FIRST + 5;
const NATIVE_EXTRACT_EXTERNAL: u32 = crate::shell_menu::CUSTOM_FIRST + 6;
const NATIVE_COMPRESS: u32 = crate::shell_menu::CUSTOM_FIRST + 7;
// The shell menu hides Explorer's "Open with" on many file types (Windows 11
// folds it behind "Show more options"), so append our own app list. Ids are
// reserved in separate ranges to keep them stable across folders.
const NATIVE_OPEN_WITH_FIRST: u32 = crate::shell_menu::CUSTOM_FIRST + 100;
const NATIVE_OPEN_WITH_OTHER: u32 = crate::shell_menu::CUSTOM_FIRST + 200;

/// Commands we add below the native shell verbs. These are the dual-pane and
/// archive features Explorer cannot offer, kept without hiding its own menu.
fn native_menu_extras(path: &Path, is_dir: bool, multi: bool) -> Vec<crate::shell_menu::MenuExtra> {
    use crate::shell_menu::MenuExtra;
    let mut extra = vec![MenuExtra::item(
        NATIVE_OPEN_NEW_TAB,
        lang::bi("在新标签打开", "Open in new tab"),
    )];
    // Windows 11 hides "Open with" for a lot of associations. Put the same
    // program list we had in the fallback menu back at the top of the native
    // menu; archives keep using their own extract commands instead.
    if !multi && open_with_applicable(path, is_dir) {
        let apps = crate::open_with::apps_for(path);
        let labels = crate::open_with::labels(&apps);
        let mut children: Vec<(u32, String)> = labels
            .into_iter()
            .take((NATIVE_OPEN_WITH_OTHER - NATIVE_OPEN_WITH_FIRST) as usize)
            .enumerate()
            .map(|(i, label)| (NATIVE_OPEN_WITH_FIRST + i as u32, label))
            .collect();
        children.push((
            NATIVE_OPEN_WITH_OTHER,
            lang::t(lang::Key::ChooseAnotherApp).to_string(),
        ));
        extra.push(MenuExtra::submenu(
            lang::t(lang::Key::OpenWith),
            children,
        ));
    }
    if !multi {
        extra.push(MenuExtra::item(
            NATIVE_COPY_OTHER,
            lang::bi("复制到另一窗格 (F5)", "Copy to other pane (F5)"),
        ));
        extra.push(MenuExtra::item(
            NATIVE_MOVE_OTHER,
            lang::bi("移动到另一窗格 (F6)", "Move to other pane (F6)"),
        ));
    }
    if crate::ops::archive_kind(path).is_some() {
        extra.push(MenuExtra::item(NATIVE_EXTRACT_HERE, lang::bi("解压到此处", "Extract here")));
        extra.push(MenuExtra::item(
            NATIVE_EXTRACT_FOLDER,
            lang::bi("解压到同名文件夹", "Extract to folder"),
        ));
        extra.push(MenuExtra::item(
            NATIVE_EXTRACT_EXTERNAL,
            lang::bi("使用外部解压程序", "Extract with external program"),
        ));
    } else if !is_dir && compress_applicable(path, multi) {
        extra.push(MenuExtra::item(NATIVE_COMPRESS, lang::bi("压缩为 ZIP…", "Compress to ZIP...")));
    }
    extra
}

fn native_menu_action(command: u32, pane: usize, clicked: &Path) -> Option<Action> {
    if command == NATIVE_OPEN_WITH_OTHER {
        return Some(Action::OpenWithDialog(clicked.to_path_buf()));
    }
    if (NATIVE_OPEN_WITH_FIRST..NATIVE_OPEN_WITH_OTHER).contains(&command) {
        let apps = crate::open_with::apps_for(clicked);
        let i = (command - NATIVE_OPEN_WITH_FIRST) as usize;
        return apps
            .get(i)
            .map(|app| Action::OpenWithFile(clicked.to_path_buf(), app.clone()));
    }
    Some(match command {
        NATIVE_OPEN_NEW_TAB => Action::OpenNewTab(pane, clicked.to_path_buf()),
        NATIVE_COPY_OTHER => Action::CopyToOther(false),
        NATIVE_MOVE_OTHER => Action::CopyToOther(true),
        NATIVE_EXTRACT_HERE => {
            Action::ExtractArchives(Vec::new(), crate::ops::ExtractMode::Here)
        }
        NATIVE_EXTRACT_FOLDER => {
            Action::ExtractArchives(Vec::new(), crate::ops::ExtractMode::Folder)
        }
        NATIVE_EXTRACT_EXTERNAL => Action::ExtractArchivesExternal(Vec::new()),
        NATIVE_COMPRESS => Action::Compress(Vec::new()),
        _ => return None,
    })
}

/// File types Windows offers "Run as administrator" for: executables, the
/// command scripts cmd.exe handles, and Windows Installer packages.
pub(crate) fn can_run_as_admin(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("exe" | "com" | "bat" | "cmd" | "msi")
    )
}

/// The "Open terminal" submenu: cmd and PowerShell, each as the current user
/// and as administrator. An empty `dir` means the folder the pane is showing.
fn terminal_menu(ui: &mut egui::Ui, actions: &mut Vec<Action>, dir: &Path) {
    ui.menu_button(
        format!("{}  >", lang::bi("打开终端", "Open terminal")),
        |ui| {
            if ui
                .button(lang::bi("命令提示符 (cmd)", "Command Prompt (cmd)"))
                .clicked()
            {
                actions.push(Action::OpenTerminal(
                    dir.to_path_buf(),
                    TerminalShell::Cmd,
                    false,
                ));
                menu_close(ui);
            }
            if ui.button("PowerShell").clicked() {
                actions.push(Action::OpenTerminal(
                    dir.to_path_buf(),
                    TerminalShell::PowerShell,
                    false,
                ));
                menu_close(ui);
            }
            ui.separator();
            if ui
                .button(lang::bi(
                    "以管理员身份打开命令提示符 (cmd)",
                    "Command Prompt (cmd) as administrator",
                ))
                .clicked()
            {
                actions.push(Action::OpenTerminal(
                    dir.to_path_buf(),
                    TerminalShell::Cmd,
                    true,
                ));
                menu_close(ui);
            }
            if ui
                .button(lang::bi(
                    "以管理员身份打开 PowerShell",
                    "PowerShell as administrator",
                ))
                .clicked()
            {
                actions.push(Action::OpenTerminal(
                    dir.to_path_buf(),
                    TerminalShell::PowerShell,
                    true,
                ));
                menu_close(ui);
            }
        },
    );
}

#[allow(dead_code)] // kept as a fallback for non-Windows builds
fn row_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    index: usize,
    path: &Path,
    is_dir: bool,
    multi: bool,
    sorted_by: SortKey,
) {
    if ui
        .button(if is_dir {
            lang::t(lang::Key::Open)
        } else {
            lang::t(lang::Key::OpenFile)
        })
        .clicked()
    {
        actions.push(Action::Open(index, path.to_path_buf()));
        menu_close(ui);
    }
    if is_dir && ui.button(lang::t(lang::Key::OpenInNewTab)).clicked() {
        actions.push(Action::OpenNewTab(index, path.to_path_buf()));
        menu_close(ui);
    }
    // Explorer offers "Run as administrator" for a single executable file.
    if !multi
        && !is_dir
        && can_run_as_admin(path)
        && ui
            .button(lang::bi("以管理员身份运行", "Run as administrator"))
            .clicked()
    {
        actions.push(Action::RunAsAdmin(path.to_path_buf()));
        menu_close(ui);
    }
    // "Open with": the registered programs for this file type, with the
    // system's own app picker at the end. Only files have an association.
    if open_with_applicable(path, is_dir) {
        let apps = crate::open_with::apps_for(path);
        let labels = crate::open_with::labels(&apps);
        ui.menu_button(format!("{}  >", lang::t(lang::Key::OpenWith)), |ui| {
            for (app, label) in apps.iter().zip(labels.iter()) {
                if ui.button(label).clicked() {
                    actions.push(Action::OpenWithFile(path.to_path_buf(), app.clone()));
                    menu_close(ui);
                }
            }
            if !apps.is_empty() {
                ui.separator();
            }
            if ui.button(lang::t(lang::Key::ChooseAnotherApp)).clicked() {
                actions.push(Action::OpenWithDialog(path.to_path_buf()));
                menu_close(ui);
            }
        });
    }
    // File properties: size, type, dates, attributes. Always available.
    if ui
        .button(format!("{}    Alt+Enter", lang::bi("属性", "Properties")))
        .clicked()
    {
        actions.push(Action::Properties(vec![path.to_path_buf()]));
        menu_close(ui);
    }
    // Undo the most recent delete from the Recycle Bin.
    if ui.button(lang::t(lang::Key::Undo)).clicked() {
        actions.push(Action::Undo);
        menu_close(ui);
    }
    // Archives get their own block of unpack commands, the way a classic
    // file manager does: unpack here, unpack into a folder of its own, or
    // hand the job to an outside program.
    if !is_dir {
        if let Some(kind) = crate::ops::archive_kind(path) {
            ui.separator();
            // An empty list means "use the current selection", which is what
            // a multi-selection needs; a single right-clicked file is taken
            // as it is.
            let wanted: Vec<PathBuf> = if multi {
                Vec::new()
            } else {
                vec![path.to_path_buf()]
            };
            let here_label = if multi {
                lang::bi("解压选中的压缩包到当前文件夹", "Extract the selected archives here")
                    .to_string()
            } else {
                format!(
                    "{} ({})",
                    lang::bi("解压到当前文件夹", "Extract here"),
                    kind.label()
                )
            };
            if ui.button(here_label).clicked() {
                actions.push(Action::ExtractArchives(
                    wanted.clone(),
                    crate::ops::ExtractMode::Here,
                ));
                menu_close(ui);
            }
            let folder_label = if multi {
                lang::bi(
                    "解压到各自的同名文件夹",
                    "Extract each into its own folder",
                )
                .to_string()
            } else {
                format!(
                    "{} {}",
                    lang::bi("解压到", "Extract to"),
                    crate::ops::archive_folder_name(path)
                )
            };
            if ui.button(folder_label).clicked() {
                actions.push(Action::ExtractArchives(
                    wanted.clone(),
                    crate::ops::ExtractMode::Folder,
                ));
                menu_close(ui);
            }
            if ui
                .button(lang::bi(
                    "使用外部解压程序",
                    "Extract with an external program",
                ))
                .clicked()
            {
                actions.push(Action::ExtractArchivesExternal(wanted));
                menu_close(ui);
            }
        }
    }
    // Sorting is here as well, so it can be reached in every view - the list
    // of files, the tiles and the thumbnails have no column headings to
    // click.
    ui.menu_button(format!("{}  >", lang::bi("排序方式", "Sort by")), |ui| {
        for key in [
            SortKey::Name,
            SortKey::Size,
            SortKey::Type,
            SortKey::Modified,
        ] {
            if marked_item(ui, sorted_by == key, lang::sort(key)).clicked() {
                actions.push(Action::SetSort(index, key));
                menu_close(ui);
            }
        }
    });
    ui.separator();
    if ui.button(lang::t(lang::Key::Copy)).clicked() {
        actions.push(Action::Copy);
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::Cut)).clicked() {
        actions.push(Action::Cut);
        menu_close(ui);
    }
    // Pasting goes into the folder the file sits in, so the entry is only
    // there when the clipboard really holds files.
    if crate::clipboard::has_files()
        && ui
            .button(format!("{}    Ctrl+V", lang::t(lang::Key::Paste)))
            .clicked()
    {
        actions.push(Action::Paste);
        menu_close(ui);
    }
    if ui
        .button(format!("{}    F5", lang::t(lang::Key::CopyToOther)))
        .clicked()
    {
        actions.push(Action::CopyToOther(false));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    F6", lang::t(lang::Key::MoveToOther)))
        .clicked()
    {
        actions.push(Action::CopyToOther(true));
        menu_close(ui);
    }
    ui.separator();
    if ui
        .button(format!("{}    F2", lang::t(lang::Key::Rename)))
        .clicked()
    {
        // Renaming happens in the list itself when there is one name to type;
        // the small window stays for a group or for the grid views.
        actions.push(Action::StartRename(index, path.to_path_buf()));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    Del", lang::t(lang::Key::Delete)))
        .clicked()
    {
        actions.push(Action::DeleteDialog(Vec::new()));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    Shift+Del", lang::bi("永久删除", "Delete Permanently")))
        .clicked()
    {
        // The whole selection goes, exactly like "Delete" above. Taking
        // only the row that was clicked made a multi-selection look like
        // the command had done nothing at all.
        actions.push(Action::DeletePermanent(Vec::new()));
        menu_close(ui);
    }
    if !multi && ui.button(lang::t(lang::Key::CopyFullPath)).clicked() {
        actions.push(Action::CopyPath(vec![path.to_path_buf()]));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::InvertSelection)).clicked() {
        actions.push(Action::InvertSelection(index));
        menu_close(ui);
    }
    ui.separator();
    // Packing is the other half of unpacking: a zip of the selection,
    // named after it. An archive itself is not zipped again.
    if compress_applicable(path, multi)
        && ui
            .button(lang::bi("压缩为 ZIP…", "Compress to ZIP..."))
            .clicked()
    {
        actions.push(Action::Compress(Vec::new()));
        menu_close(ui);
    }
    // A file row has no folder of its own: the terminal opens beside it.
    let terminal_dir = if is_dir {
        path.to_path_buf()
    } else {
        path.parent().map(|p| p.to_path_buf()).unwrap_or_default()
    };
    terminal_menu(ui, actions, &terminal_dir);
    ui.separator();
    if ui.button(lang::t(lang::Key::ShowInFileManager)).clicked() {
        actions.push(Action::ShellOpen(path.to_path_buf()));
        menu_close(ui);
    }
}

// ------------------------------------------------------------------ details

/// The widths and the x of each column boundary, from the stored widths.
fn header_cols(width: f32, cols: &crate::columns::ColWidths) -> (f32, f32, f32, f32, f32, f32) {
    let l = cols.layout(width);
    let cfg = crate::toolbar_config::columns_global();
    let mut name_w = l[0];
    let size_w = if cfg.size { l[1] } else { 0.0 };
    let kind_w = if cfg.kind { l[2] } else { 0.0 };
    let mut last_w = if cfg.modified { l[3] } else { 0.0 };
    // A hidden "modified" column gives its width back to the name column so
    // no dead space is left at the right edge.
    if !cfg.modified {
        name_w += last_w;
        last_w = 0.0;
    }
    let x_size = name_w;
    let x_type = x_size + size_w;
    let x_mod = x_type + kind_w;
    // Return modified width in the 6th slot's companion: callers use
    // `width - x_mod` for the last column, so only the x positions matter.
    let _ = last_w;
    (name_w, x_size, x_type, x_mod, size_w, kind_w)
}

#[derive(Clone, Default)]
struct MarqueeState {
    press: Option<egui::Pos2>,
    press_path: Option<PathBuf>,
    drag_start: Option<egui::Pos2>,
    additive: bool,
    blank: bool,
    base: Vec<PathBuf>,
}

// ---------------------------------------------------------------- file drag

/// A file drag that is in progress. It lives in egui's temporary data so the
/// list, the tile grid, the folder tree and the frame loop can all see it
/// without threading a parameter through every draw call.
#[derive(Clone, Default)]
struct DragState {
    paths: Vec<PathBuf>,
}

fn drag_id() -> egui::Id {
    egui::Id::new("directoryfile-file-drag")
}
fn drop_target_id() -> egui::Id {
    egui::Id::new("directoryfile-drop-target")
}

/// The volume a path lives on: the drive root (`C:`) or the UNC share
/// (`\\server\share`). Case-insensitive, so `c:` and `C:` match.
fn volume_key(path: &Path) -> String {
    path.ancestors()
        .last()
        .unwrap_or(path)
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_ascii_uppercase()
}

/// Explorer copies a drag across volumes and moves it within one volume.
/// Decided from the source paths and the drop destination, never from Shift.
pub fn drag_moves(items: &[PathBuf], dest: &Path) -> bool {
    if items.is_empty() {
        return false;
    }
    let dest_key = volume_key(dest);
    items.iter().all(|p| volume_key(p) == dest_key)
}

fn begin_drag(ctx: &egui::Context, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(drag_id(), DragState { paths }));
    ctx.request_repaint();
}

fn drag_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<DragState>(drag_id()).is_some())
}

/// Clear the folder under the pointer at the start of each frame. Each tree
/// node and each folder row writes itself here while it is hovered during a
/// drag; the frame loop reads the last one on release.
pub fn clear_drop_target(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<Option<PathBuf>>(drop_target_id()));
}

fn set_drop_target(ctx: &egui::Context, path: &Path) {
    ctx.data_mut(|d| d.insert_temp(drop_target_id(), Some(path.to_path_buf())));
}

pub fn drop_target(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|d| d.get_temp::<Option<PathBuf>>(drop_target_id()).flatten())
}

/// Consume a finished drag, once the mouse button has been released.
pub fn take_drag(ctx: &egui::Context) -> Option<Vec<PathBuf>> {
    let state = ctx.data_mut(|d| d.remove_temp::<DragState>(drag_id()))?;
    Some(state.paths)
}

/// A small label following the pointer so a drag reads as "N files" rather
/// than an invisible gesture. Drawn as a non-interactive overlay.
pub fn draw_drag_ghost(ctx: &egui::Context) {
    let Some(state) = ctx.data(|d| d.get_temp::<DragState>(drag_id())) else {
        return;
    };
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let zh = format!("{} 个项目", state.paths.len());
    let en = format!("{} items", state.paths.len());
    let label = lang::bi(&zh, &en);
    // The verb follows the folder currently under the pointer, the same way
    // Explorer switches between Move and Copy as you cross a volume boundary.
    let verb = match drop_target(ctx) {
        Some(dest) if drag_moves(&state.paths, &dest) => lang::bi("移动", "Move"),
        Some(_) => lang::bi("复制", "Copy"),
        None => lang::bi("拖动", "Drag"),
    };
    let text = format!("{label} · {verb}");
    egui::Area::new(egui::Id::new("directoryfile-drag-ghost"))
        .fixed_pos(pos + egui::vec2(16.0, 16.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(ACCENT())
                .inner_margin(egui::Margin::symmetric(9, 5))
                .corner_radius(egui::CornerRadius::same(5))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text.clone())
                            .color(egui::Color32::WHITE)
                            .size(12.5),
                    );
                });
        });
}

/// 鼠标左键拖框多选：按住左键移动超过 4px 后开始框选，Ctrl 按住时在原有选择上追加。
/// 在空白处单击则清空选择。状态保存在 egui 临时数据里，不进入 Tab。
fn marquee_select(
    ui: &egui::Ui,
    tab: &mut Tab,
    actions: &mut Vec<Action>,
    index: usize,
    area: Rect,
    items: &[(usize, Rect)],
) {
    let id = egui::Id::new(("marquee", index));
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<MarqueeState>(id))
        .unwrap_or_default();
    // 正在改名时，拖拽属于文本选择，不进入框选。
    if tab.renaming.is_some() {
        ui.ctx().data_mut(|d| d.insert_temp(id, MarqueeState::default()));
        return;
    }
    let (pointer, down, pressed, released, mods) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_down(),
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.modifiers,
        )
    });
    // 右侧留出滚动条，避免拖动滚动条时误触框选。
    let usable = Rect::from_min_max(
        area.min,
        egui::pos2((area.right() - 14.0).max(area.left()), area.bottom()),
    );
    if pressed {
        if let Some(pos) = pointer {
            let over_popup = ui
                .ctx()
                .layer_id_at(pos)
                .map(|layer| {
                    !matches!(layer.order, egui::Order::Background | egui::Order::Tooltip)
                })
                .unwrap_or(false);
            let over_row = items.iter().find(|(_, r)| r.contains(pos));
            if usable.contains(pos) && !over_popup {
                state = MarqueeState {
                    press: Some(pos),
                    press_path: over_row
                        .and_then(|(vi, _)| tab.row_at(*vi))
                        .map(|row| row.entry.path.clone()),
                    additive: mods.ctrl || mods.command,
                    blank: over_row.is_none(),
                    ..Default::default()
                };
            } else {
                state = MarqueeState::default();
            }
        }
    }
    if down {
        if let (Some(press), Some(pos)) = (state.press, pointer) {
            if state.drag_start.is_none() && (pos - press).length() > 4.0 {
                // Dragging a file row is a file drag (Explorer semantics);
                // dragging blank space keeps the rubber-band multi-select.
                // Copy vs. move is decided at drop time from the source and
                // destination volumes - the modifier key is not involved.
                if !state.blank {
                    if let Some(path) = state.press_path.clone() {
                        let paths = if tab.selected.contains(&path) {
                            tab.selected.iter().cloned().collect()
                        } else {
                            tab.selected.clear();
                            tab.selected.insert(path.clone());
                            vec![path]
                        };
                        begin_drag(ui.ctx(), paths);
                        // Suppress the click that would otherwise follow the
                        // drag and open the file or start an inline rename.
                        state = MarqueeState::default();
                        ui.ctx().data_mut(|d| d.insert_temp(id, state));
                        return;
                    }
                }
                state.drag_start = Some(press);
                state.base = if state.additive {
                    tab.selected.iter().cloned().collect()
                } else {
                    Vec::new()
                };
            }
            if let Some(start) = state.drag_start {
                let rect = Rect::from_two_pos(start, pos);
                let painter = ui.painter();
                painter.rect_filled(
                    rect,
                    cr(1),
                    crate::theme::current().guide_strong,
                );
                painter.rect_stroke(
                    rect,
                    cr(1),
                    Stroke::new(1.0_f32, ACCENT()),
                    egui::StrokeKind::Inside,
                );
                let mut selected: HashSet<PathBuf> = state.base.iter().cloned().collect();
                for (vi, r) in items {
                    if rect.intersects(*r) {
                        if let Some(e) = tab.row_at(*vi) {
                            selected.insert(e.entry.path.clone());
                            tab.cursor = *vi;
                        }
                    }
                }
                tab.selected = selected;
                ui.ctx().request_repaint();
            }
        }
    } else {
        // 框选清空仅在本窗格确实被按下时触发，且不再二次推送 Focus，
        // 活动窗格交给 `sync_active_from_pointer` + 行点击 `Focus` 决定，
        // 避免“点左窗格又被另一窗格的 Focus 翻回”。
        if released
            && state.press.is_some()
            && state.drag_start.is_none()
            && state.blank
            && !state.additive
        {
            tab.selected.clear();
        }
        state = MarqueeState::default();
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}

fn details_body(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    tab: &mut Tab,
    sizes: &HashMap<PathBuf, u64>,
    actions: &mut Vec<Action>,
    active: bool,
    index: usize,
    compact: bool,
    _tree_open: &std::collections::HashSet<PathBuf>,
    colour_by_type: bool,
) {
    let width = ui.available_width();
    let (mut name_w, x_size, x_type, x_mod, size_w, _type_w) = header_cols(width, &tab.cols);
    if compact {
        // 列表视图只有“图标 + 名称”，不再显示大小/类型/时间列。
        name_w = width;
    }
    let font_head = FontId::proportional(12.2);
    let font_row = FontId::proportional(13.2);
    let font_small = FontId::proportional(12.2);
    let painter = ui.painter().clone();

    if !compact {
    let (hrect, _) = ui.allocate_exact_size(Vec2::new(width, 25.0), Sense::hover());
    painter.rect_filled(hrect, cr(0), HEADER_BG());
    painter.line_segment(
        [hrect.left_bottom(), hrect.right_bottom()],
        Stroke::new(1.0_f32, BORDER()),
    );
    // Each heading stops 4 px short of the divider beside it, so dragging a
    // divider never doubles as a click on the heading.
    let cfg = crate::toolbar_config::columns_global();
    let mut cols = vec![(SortKey::Name, 0.0, x_size - 4.0, false)];
    if cfg.size {
        cols.push((SortKey::Size, x_size + 4.0, x_size + size_w - 4.0, true));
    }
    if cfg.kind {
        cols.push((SortKey::Type, x_type + 4.0, if cfg.modified { x_mod - 4.0 } else { width }, false));
    }
    if cfg.modified {
        cols.push((SortKey::Modified, x_mod + 4.0, width, false));
    }
    for (key, x0, x1, right) in cols {
        let r = Rect::from_min_max(
            egui::pos2(hrect.left() + x0, hrect.top()),
            egui::pos2(hrect.left() + x1, hrect.bottom()),
        );
        let resp = ui.interact(r, ui.id().with(("hdr", index, key.label())), Sense::click());
        if resp.hovered() {
            painter.rect_filled(r, cr(0), crate::theme::current().header_alt);
        }
        let (align, tx) = if right {
            (Align2::RIGHT_CENTER, r.right() - 8.0)
        } else {
            (Align2::LEFT_CENTER, r.left() + 8.0)
        };
        painter.text(
            egui::pos2(tx, r.center().y),
            align,
            lang::sort(key),
            font_head.clone(),
            TEXT_DIM(),
        );
        if tab.sort == key {
            let tw = painter
                .layout_no_wrap(
                    lang::sort(key).to_string(),
                    font_head.clone(),
                    TEXT_DIM(),
                )
                .size()
                .x;
            let ax = if right {
                r.right() - 8.0 - tw - 8.0
            } else {
                r.left() + 8.0 + tw + 6.0
            };
            icons::paint(
                &painter,
                if tab.reverse { Icon::Desc } else { Icon::Asc },
                Rect::from_center_size(egui::pos2(ax + 4.0, r.center().y), Vec2::new(12.0, 12.0)),
                ACCENT(),
            );
        }
        if resp.clicked() {
            // The original swaps one size column for the next when the Size
            // heading is clicked, so a second click on the sorted column steps
            // the number format instead of only flipping the direction.
            if key == SortKey::Size && tab.sort == SortKey::Size {
                tab.size_fmt = (tab.size_fmt + 1) % 3;
            } else {
                actions.push(Action::SetSort(index, key));
            }
        }
        // Directory Opus also offers a proper right-click Sort By menu instead
        // of making the user hunt for the right heading. Selecting the active
        // key toggles ascending/descending (see Tab::set_sort).
        resp.context_menu(|ui| {
            ui.label(egui::RichText::new(lang::bi("排序方式", "Sort by")).strong());
            ui.separator();
            for option in [
                SortKey::Name,
                SortKey::Size,
                SortKey::Type,
                SortKey::Modified,
            ] {
                if marked_item(ui, tab.sort == option, lang::sort(option)).clicked() {
                    actions.push(Action::SetSort(index, option));
                    ui.close_menu();
                }
            }
        });
    }
    // The dividers between the headings are grabbable. picture-4.png is that
    // heading row: light cells with a faint rule between them, which is what
    // FilePilot already drew - but the rule there can be dragged, and a
    // double-click puts one column back to its starting width.
    let divider_positions = [
        (0usize, x_size, cfg.size),
        (1usize, x_type, cfg.kind),
        (2usize, x_mod, cfg.modified),
    ];
    for (i, x, visible) in divider_positions {
        if !visible {
            continue;
        }
        let grip = Rect::from_min_max(
            egui::pos2(hrect.left() + x - 3.0, hrect.top()),
            egui::pos2(hrect.left() + x + 3.0, hrect.bottom()),
        );
        let g = ui.interact(
            grip,
            ui.id().with(("grip", index, i)),
            Sense::click_and_drag(),
        );
        let hot = g.hovered() || g.dragged();
        if hot {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        // The handle stays wide enough to grab, but only a hairline is
        // drawn: a wide band between the headings takes too much space.
        painter.rect_filled(grip, cr(0), HEADER_BG());
        painter.line_segment(
            [
                egui::pos2(hrect.left() + x, hrect.top() + 1.0),
                egui::pos2(hrect.left() + x, hrect.bottom() - 1.0),
            ],
            Stroke::new(
                1.0_f32,
                if g.dragged() {
                    ACCENT()
                } else if hot {
                    crate::theme::current().border_strong
                } else {
                    crate::theme::current().sep
                },
            ),
        );
        if g.dragged() {
            let dx = ui.input(|i| i.pointer.delta().x);
            if dx != 0.0 {
                tab.cols.drag(i, dx, width);
            }
        }
        if g.double_clicked() {
            tab.cols.reset(i);
        }
    }
    }

    if let Some(err) = &tab.error {
        painter.text(
            egui::pos2(ui.max_rect().left() + 14.0, ui.cursor().top() + 16.0),
            Align2::LEFT_TOP,
            err,
            FontId::proportional(13.0),
            crate::theme::current().error,
        );
        return;
    }

    let row_h = if compact { 20.0 } else { 22.5 };
    let n = tab.row_count();
    let mut scroll_target = tab.scroll_to.take();
    let body_w = ui.available_width();
    // The list takes only as much height as it needs; the space below it
    // belongs to the folder, and right-clicking there has to give the
    // folder menu - the way it does in Explorer. (When the menu was only
    // attached to the rows, a folder with files in it had no menu at all
    // below the last row.)
    let available_h = ui.available_height();
    let content_h = row_h * n.max(1) as f32;
    let list_h = content_h.min(available_h);
    // The rubber band may start in the empty space under the last row, so
    // it works over the whole body of the pane, not only over the rows.
    let body_rect = ui.available_rect_before_wrap();
    let mut row_rects: Vec<(usize, Rect)> = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt(("details", index, compact))
        .auto_shrink([false, false])
        .max_height(list_h)
        .show_rows(ui, row_h, n.max(1), |ui, range| {
            let bg_rect = Rect::from_min_size(
                ui.cursor().min,
                Vec2::new(body_w, row_h * (range.end - range.start) as f32),
            );
            let bg = ui.interact(bg_rect, ui.id().with(("listbg", index)), Sense::click());
            bg.context_menu(|ui| {
                background_menu(ui, actions, index);
            });
            row_rects.clear();
            for vi in range {
                if vi >= n {
                    // keep the row height consistent at the very end of the list
                    ui.allocate_exact_size(Vec2::new(body_w, row_h), Sense::hover());
                    continue;
                }
                let Some(row) = tab.row_at(vi).cloned() else {
                    continue;
                };
                let depth = row.depth;
                let e = &row.entry;
                let path = e.path.clone();
                let name = e.name.clone();
                let is_dir = e.is_dir;
                let is_link = e.is_link;
                let size = e.size;
                let ext = e.ext.clone();
                let modified = e.modified;
                let type_desc = if is_link {
                    format!("{} (link)", e.type_description())
                } else {
                    e.type_description()
                };
                let selected = tab.selected.contains(&path);
                let multi = tab.selected.len() > 1;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(body_w, row_h), Sense::click());
                row_rects.push((vi, rect));
                let painter = ui.painter().clone();
                if selected {
                    // Matcha draws the selection as an inset, rounded pill.
                    let r = if crate::theme::is_sage() {
                        rect.shrink2(egui::vec2(3.0, 1.0))
                    } else {
                        rect
                    };
                    painter.rect_filled(
                        r,
                        cr(crate::theme::selection_radius()),
                        if active { SEL_ACTIVE() } else { SEL_INACTIVE() },
                    );
                } else if resp.hovered() {
                    painter.rect_filled(rect, cr(0), if active { HOVER() } else { crate::theme::current().hover_alt });
                } else if vi % 2 == 1 {
                    painter.rect_filled(rect, cr(0), ROW_ALT());
                }
                // Matcha selects with a pale-green bar, so its text stays dark.
                // Otherwise a Q-Dir/XYplorer style type tint may colour the
                // name; selected rows keep the high-contrast selection ink.
                let ink = if selected && active && !crate::theme::is_sage() {
                    Color32::WHITE
                } else {
                    crate::colorize::tint(&ext, is_dir, crate::theme::is_dark(), colour_by_type)
                        .unwrap_or_else(TEXT)
                };
                let dim = if selected && active {
                    crate::theme::current().accent_soft
                } else {
                    TEXT_DIM()
                };
                // Each nested row is indented, with a guide line so the next
                // level reads as a child of the folder above it.
                let indent = depth as f32 * 15.0;
                if depth > 0 {
                    let guide_x = rect.left() + 9.0 + (depth as f32 - 1.0) * 15.0;
                    painter.line_segment(
                        [
                            egui::pos2(guide_x, rect.top()),
                            egui::pos2(guide_x, rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, crate::theme::current().guide),
                    );
                }
                // Every row reserves the same 18 px chevron column, so file
                // icons start at exactly the same x as folder icons. Only
                // folders draw (and react to) the arrow; file rows keep the
                // space empty, which is what Directory Opus does.
                let arrow = 18.0_f32;
                let arrow_w = arrow;
                let mut cresp_clicked = false;
                if is_dir {
                    let chev = Rect::from_min_size(
                        egui::pos2(rect.left() + 4.0 + indent, rect.center().y - arrow * 0.5),
                        Vec2::new(arrow, arrow),
                    );
                    let cresp = ui.interact(chev, ui.id().with(("pchev", index, vi)), Sense::click());
                    cresp_clicked = cresp.clicked();
                    let is_open = tab.is_expanded(&path);
                    if cresp.clicked() {
                        actions.push(Action::ExpandInPane(index, path.clone()));
                    }
                    icons::paint_weighted(
                        &painter,
                        if is_open { Icon::ChevronDown } else { Icon::ChevronRight },
                        chev.shrink(0.5),
                        dim,
                        1.35,
                    );
                }
                let irect = Rect::from_min_size(
                    egui::pos2(rect.left() + 4.0 + indent + arrow_w, rect.center().y - 8.0),
                    Vec2::new(16.0, 16.0),
                );
                entry_icon(ctx, &painter, irect, &path, &ext, is_dir);
                // The label starts just after the icon's right edge, whatever
                // the icon is (folder arrow+glyph, or a file's glyph). Keeping
                // this derived from `irect` avoids a glyph drawn over the text.
                let text_x = irect.right() + 4.0;
                let editing = match &tab.renaming {
                    Some((p, _)) => *p == path,
                    None => false,
                };
                if editing {
                    // The pane draws the text field over this spot once both
                    // list views have had their turn; the name itself is left
                    // out so the two do not show through each other.
                    tab.rename_rect = Some([
                        text_x,
                        rect.top() + 1.0,
                        text_x + (name_w - (text_x - rect.left()) - 6.0).max(90.0),
                        rect.bottom() - 1.0,
                    ]);
                } else {
                    let name_max_w = (name_w - (text_x - rect.left()) - 6.0).max(40.0);
                    let job = egui::text::LayoutJob::simple(
                        name.clone(),
                        font_row.clone(),
                        ink,
                        name_max_w,
                    );
                    let mut job = job;
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let galley = painter.layout_job(job);
                    if galley.elided {
                        // Show the full name on the row itself. A separate
                        // hover-only widget over the label used to sit between
                        // the pointer and the row, which made a double click
                        // on the name behave differently from one on the icon
                        // in front of it.
                        let _ = resp.clone().on_hover_text(&name);
                    }
                    painter.galley(
                        egui::pos2(text_x, rect.center().y - galley.size().y * 0.5),
                        galley,
                        ink,
                    );
                }
                if !compact {
                    let cfg = crate::toolbar_config::columns_global();
                    if cfg.size {
                        let size_text = if is_dir {
                            match sizes.get(&path) {
                                Some(b) => model::format_size_column(*b, tab.size_fmt),
                                None => String::new(),
                            }
                        } else {
                            model::format_size_column(size, tab.size_fmt)
                        };
                        painter.text(
                            egui::pos2(rect.left() + x_size + size_w - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            size_text,
                            font_small.clone(),
                            dim,
                        );
                    }
                    if cfg.kind {
                        painter.text(
                            egui::pos2(rect.left() + x_type + 8.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            type_desc,
                            font_small.clone(),
                            dim,
                        );
                    }
                    if cfg.modified {
                        painter.text(
                            egui::pos2(rect.right() - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            format_time(modified),
                            font_small.clone(),
                            dim,
                        );
                    }
                }
                if scroll_target == Some(vi) {
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    scroll_target = None;
                }
                let dragging = drag_active(ctx);
                if dragging && is_dir {
                    let over = ui.input(|i| {
                        i.pointer
                            .interact_pos()
                            .map(|p| rect.contains(p))
                            .unwrap_or(false)
                    });
                    if resp.hovered() || over {
                        set_drop_target(ctx, &path);
                    }
                }
                if resp.clicked() && !cresp_clicked && !dragging {
                    // The click lands on the list, so the list takes the
                    // keyboard back from the filter box.
                    release_text_focus(ctx);
                    let mods = ui.input(|i| i.modifiers);
                    if mods.shift {
                        let anchor = tab.cursor.min(n.saturating_sub(1));
                        let (lo, hi) = if anchor <= vi { (anchor, vi) } else { (vi, anchor) };
                        tab.selected.clear();
                        for k in lo..=hi {
                            if let Some(e) = tab.row_at(k) {
                                tab.selected.insert(e.entry.path.clone());
                            }
                        }
                    } else if mods.command || mods.ctrl {
                        if selected {
                            tab.selected.remove(&path);
                        } else {
                            tab.selected.insert(path.clone());
                        }
                        tab.cursor = vi;
                    } else {
                        // A second, slower single click on the one file that is
                        // already selected starts renaming it in place, the way
                        // the original does. It is only *queued*: the app waits
                        // past egui's double-click window, so a quick second
                        // click opens the file instead of being swallowed by an
                        // edit field that appeared on the first click.
                        let slow_click =
                            click_starts_rename(selected, tab.selected.len(), resp.double_clicked());
                        tab.selected.clear();
                        tab.selected.insert(path.clone());
                        tab.cursor = vi;
                        if slow_click {
                            actions.push(Action::SlowClickRename(index, path.clone()));
                        }
                    }
                    actions.push(Action::Focus(index));
                }
                if resp.double_clicked() && !cresp_clicked && !dragging {
                    actions.push(Action::Open(index, path.clone()));
                }
                if resp.secondary_clicked() {
                    if !selected {
                        tab.selected.clear();
                        tab.selected.insert(path.clone());
                        tab.cursor = vi;
                    }
                    // Right-clicking a row must make its pane active, just like
                    // a left click does. Otherwise Copy/Cut/Paste and other
                    // parameterless commands act on the *other* pane and look
                    // like they "do nothing".
                    actions.push(Action::Focus(index));
                }
                resp.context_menu(|ui| {
                    row_menu(ui, actions, index, &path, is_dir, multi, tab.sort);
                });
            }
        });
    marquee_select(ui, tab, actions, index, body_rect, &row_rects);
    // The space under the last row is the folder itself. Right-clicking it
    // opens our own egui menu (View, Sort, New, Paste, …), the same for every
    // pane. No native shell menu – that used to hang on some folders.
    let leftover = (available_h - list_h).max(0.0);
    if leftover > 2.0 {
        let (_, empty) = ui.allocate_exact_size(Vec2::new(body_w, leftover), Sense::click());
        if empty.secondary_clicked() {
            actions.push(Action::Focus(index));
        }
        empty.context_menu(|ui| {
            background_menu(ui, actions, index);
        });
    }
    if n == 0 && tab.error.is_none() {
        // In the details view the header row belongs to the caller, so the
        // card is centred in the space below it rather than in the whole body.
        let area = if compact {
            body_rect
        } else {
            Rect::from_min_max(
                egui::pos2(body_rect.left(), body_rect.top() + 25.0),
                body_rect.max,
            )
        };
        let (title, hint) = if tab.filter.trim().is_empty() {
            (lang::t(lang::Key::EmptyFolder), lang::t(lang::Key::EmptyHint))
        } else {
            (lang::t(lang::Key::NoMatch), lang::t(lang::Key::NoMatchHint))
        };
        empty_state(ui, area, title, hint);
    }
}


/// A menu line with a mark in front of the text: a tick when it is on, a
/// cross when it is off.
///
/// The mark is drawn with two strokes instead of a character, so it shows up
/// in every font - a tick from a font that does not have one is just an
/// empty box.
pub fn marked_item(ui: &mut egui::Ui, on: bool, label: &str) -> egui::Response {
    let height = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    if resp.hovered() {
        let fill = if resp.is_pointer_button_down_on() {
            ui.visuals().widgets.active.bg_fill
        } else {
            ui.visuals().widgets.hovered.bg_fill
        };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    let mark = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 13.0, rect.center().y),
        egui::vec2(12.0, 12.0),
    );
    let ink = if on {
        ui.visuals().selection.bg_fill
    } else {
        ui.visuals().weak_text_color()
    };
    crate::icons::paint(
        ui.painter(),
        if on {
            crate::icons::Icon::Check
        } else {
            crate::icons::Icon::Cross
        },
        mark,
        ink,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 25.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        ui.visuals().text_color(),
    );
    resp
}

/// The "New" submenu's file templates (the folder item is above it).
fn new_file_submenu(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    for (zh, en, kind) in crate::new_file::MENU_ITEMS {
        if ui.button(lang::bi(zh, en)).clicked() {
            actions.push(Action::NewFile {
                kind: *kind,
                dir: PathBuf::new(),
            });
            menu_close(ui);
        }
    }
}

pub fn background_menu(ui: &mut egui::Ui, actions: &mut Vec<Action>, index: usize) {
    // The same order as the Windows Explorer menu: view, sort, refresh, then
    // the commands that work on the folder itself.
    ui.menu_button(format!("{}  >", lang::bi("查看", "View")), |ui| {
        for (mode, label) in [
            (ViewMode::Details, lang::bi("详细信息", "Details")),
            (ViewMode::List, lang::bi("列表", "List")),
            (ViewMode::Icons, lang::bi("图标", "Icons")),
            (ViewMode::Tiles, lang::bi("平铺", "Tiles")),
            (ViewMode::Thumbnails, lang::bi("缩略图", "Thumbnails")),
        ] {
            if ui.button(label).clicked() {
                actions.push(Action::SetView(index, mode));
                menu_close(ui);
            }
        }
    });
    ui.menu_button(format!("{}  >", lang::bi("排序方式", "Sort by")), |ui| {
        for key in [
            SortKey::Name,
            SortKey::Size,
            SortKey::Type,
            SortKey::Modified,
        ] {
            if marked_item(ui, false, lang::sort(key)).clicked() {
                actions.push(Action::SetSort(index, key));
                menu_close(ui);
            }
        }
    });
    if ui
        .button(format!("{}    Ctrl+R", lang::t(lang::Key::Refresh)))
        .clicked()
    {
        actions.push(Action::Refresh(index));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::InvertSelection)).clicked() {
        actions.push(Action::InvertSelection(index));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::Undo)).clicked() {
        actions.push(Action::Undo);
        menu_close(ui);
    }
    ui.separator();
    // The paste entry is always there, like in Explorer: whether something
    // can be pasted is decided when it is used.
    if ui
        .button(format!("{}    Ctrl+V", lang::t(lang::Key::Paste)))
        .clicked()
    {
        actions.push(Action::Paste);
        menu_close(ui);
    }
    if ui
        .button(format!(
            "{}    Ctrl+Shift+V",
            lang::bi("粘贴到另一窗格", "Paste into the other pane")
        ))
        .clicked()
    {
        actions.push(Action::PasteToOther);
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::NewTab)).clicked() {
        actions.push(Action::NewTab(index));
        menu_close(ui);
    }
    if ui
        .button(lang::bi("压缩为 ZIP…", "Compress to ZIP..."))
        .clicked()
    {
        actions.push(Action::Compress(Vec::new()));
        menu_close(ui);
    }
    terminal_menu(ui, actions, Path::new(""));
    ui.separator();
    if ui
        .button(format!("{}    Ctrl+A", lang::t(lang::Key::SelectAll)))
        .clicked()
    {
        actions.push(Action::SelectAll(index));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::CalculateSizes)).clicked() {
        actions.push(Action::CalcSizes(index));
        menu_close(ui);
    }
    ui.separator();
    ui.menu_button(format!("{}  >", lang::bi("新建", "New")), |ui| {
        if ui.button(lang::t(lang::Key::NewFolder)).clicked() {
            actions.push(Action::NewFolderDialog(PathBuf::new()));
            menu_close(ui);
        }
        ui.separator();
        new_file_submenu(ui, actions);
    });
    if ui
        .button(format!(
            "{}    Alt+Enter",
            lang::bi("属性", "Properties")
        ))
        .clicked()
    {
        actions.push(Action::Properties(Vec::new()));
        menu_close(ui);
    }
    ui.separator();
    if ui.button(lang::t(lang::Key::ShowHidden)).clicked() {
        actions.push(Action::ToggleHidden);
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::DualPane)).clicked() {
        actions.push(Action::ToggleDual);
        menu_close(ui);
    }
    ui.menu_button(
        format!("{}  >", lang::bi("窗格操作", "Pane actions")),
        |ui| {
            if ui.button(lang::bi("左窗格跟随右窗格", "Left pane follows right")).clicked() {
                actions.push(Action::MirrorRightToLeft);
                menu_close(ui);
            }
            if ui.button(lang::bi("右窗格跟随左窗格", "Right pane follows left")).clicked() {
                actions.push(Action::MirrorLeftToRight);
                menu_close(ui);
            }
            ui.separator();
            if ui.button(lang::bi("复制左窗格内容到右窗格目录  (Ctrl+Shift+→)", "Copy left pane contents to right folder  (Ctrl+Shift+→)")).clicked() {
                actions.push(Action::CopyPaneContents { from: 0 });
                menu_close(ui);
            }
            if ui.button(lang::bi("复制右窗格内容到左窗格目录  (Ctrl+Shift+←)", "Copy right pane contents to left folder  (Ctrl+Shift+←)")).clicked() {
                actions.push(Action::CopyPaneContents { from: 1 });
                menu_close(ui);
            }
            ui.separator();
            if ui.button(lang::bi("克隆左窗格显示状态到右窗格", "Clone left pane display to right")).clicked() {
                actions.push(Action::CopyPaneLeftToRight);
                menu_close(ui);
            }
            if ui.button(lang::bi("克隆右窗格显示状态到左窗格", "Clone right pane display to left")).clicked() {
                actions.push(Action::CopyPaneRightToLeft);
                menu_close(ui);
            }
            ui.separator();
            if ui.button(lang::bi("左右窗格对调", "Swap the two panes")).clicked() {
                actions.push(Action::SwapPanes);
                menu_close(ui);
            }
        },
    );
    if ui.button(lang::t(lang::Key::FolderTree)).clicked() {
        actions.push(Action::ToggleTree);
        menu_close(ui);
    }
    ui.separator();
    if ui
        .button(format!("{}    Backspace", lang::t(lang::Key::Up)))
        .clicked()
    {
        actions.push(Action::Up(index));
        menu_close(ui);
    }
}

// -------------------------------------------------------------- icon grids

fn thumbnail_for(
    thumbs: &mut HashMap<PathBuf, Thumb>,
    ctx: &egui::Context,
    path: &Path,
    ext: &str,
) -> Option<(egui::TextureId, Vec2)> {
    if let Some(t) = thumbs.get(path) {
        return t.tex.as_ref().map(|h| (h.id(), t.size));
    }
    let decodable = matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "tif" | "tiff"
    );
    let mut tex = None;
    let mut size = Vec2::ZERO;
    if decodable {
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.len() <= 32 * 1024 * 1024 {
                if let Ok(img) = image::open(path) {
                    let small = img.thumbnail(160, 160);
                    let rgba = small.to_rgba8();
                    size = Vec2::new(rgba.width() as f32, rgba.height() as f32);
                    let dims = [rgba.width() as usize, rgba.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
                    let handle = ctx.load_texture(
                        format!("thumb:{}", path.display()),
                        color,
                        egui::TextureOptions::LINEAR,
                    );
                    tex = Some(handle);
                }
            }
        }
    }
    let id = tex.as_ref().map(|h| h.id());
    thumbs.insert(path.to_path_buf(), Thumb { tex, size });
    id.map(|i| (i, size))
}

fn grid_body(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    tab: &mut Tab,
    thumbs: &mut HashMap<PathBuf, Thumb>,
    sizes: &HashMap<PathBuf, u64>,
    actions: &mut Vec<Action>,
    active: bool,
    index: usize,
    colour_by_type: bool,
) {
    if let Some(err) = &tab.error {
        ui.painter().text(
            egui::pos2(ui.max_rect().left() + 14.0, ui.max_rect().top() + 16.0),
            Align2::LEFT_TOP,
            err,
            FontId::proportional(13.0),
            crate::theme::current().error,
        );
        return;
    }
    let view = tab.view;
    let (cell_w, cell_h, icon_s) = match view {
        ViewMode::Icons => (102.0, 88.0, 34.0),
        ViewMode::Tiles => (214.0, 54.0, 34.0),
        ViewMode::Thumbnails => (138.0, 156.0, 110.0),
        _ => (102.0, 88.0, 34.0),
    };
    let width = ui.available_width();
    let cols = ((width / cell_w).floor() as usize).max(1);
    let n = tab.row_count();
    let rows = (n + cols - 1) / cols.max(1);
    let mut scroll_target = tab.scroll_to.take();
    // As in the list view: the space under the tiles belongs to the folder.
    let available_h = ui.available_height();
    let content_h = cell_h * rows.max(1) as f32;
    let list_h = content_h.min(available_h);
    // As in the list view: the rubber band may start below the last row.
    let body_rect = ui.available_rect_before_wrap();
    let mut cell_rects: Vec<(usize, Rect)> = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt(("grid", index))
        .auto_shrink([false, false])
        .max_height(list_h)
        .show_rows(ui, cell_h, rows.max(1), |ui, range| {
            cell_rects.clear();
            for row in range {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(width, cell_h), Sense::hover());
                let painter = ui.painter().clone();
                for col in 0..cols {
                    let vi = row * cols + col;
                    if vi >= n {
                        break;
                    }
                    let Some(row) = tab.row_at(vi).cloned() else { continue };
                    let e = &row.entry;
                    let path = e.path.clone();
                    let name = e.name.clone();
                    let is_dir = e.is_dir;
                    let size = e.size;
                    let ext = e.ext.clone();
                    let selected = tab.selected.contains(&path);
                    let multi = tab.selected.len() > 1;
                    let cell = Rect::from_min_size(
                        egui::pos2(row_rect.left() + col as f32 * cell_w, row_rect.top()),
                        Vec2::new(cell_w, cell_h),
                    );
                    cell_rects.push((vi, cell.shrink(2.0)));
                    let resp = ui.interact(
                        cell.shrink(2.0),
                        ui.id().with(("cell", index, vi)),
                        Sense::click(),
                    );
                    if selected {
                        painter.rect_filled(
                            cell.shrink(2.0),
                            cr(if crate::theme::is_sage() { 8 } else { 3 }),
                            if active { SEL_ACTIVE() } else { SEL_INACTIVE() },
                        );
                    } else if resp.hovered() {
                        painter.rect_filled(cell.shrink(2.0), cr(3), HOVER());
                    }
                    // Matcha selects with a pale-green bar, so its text stays dark.
                    // Type tint applies to unselected cells only.
                let ink = if selected && active && !crate::theme::is_sage() {
                    Color32::WHITE
                } else {
                    crate::colorize::tint(&ext, is_dir, crate::theme::is_dark(), colour_by_type)
                        .unwrap_or_else(TEXT)
                };
                    let dim = if selected && active {
                        crate::theme::current().accent_soft
                    } else {
                        TEXT_DIM()
                    };
                    // Where this cell's name is drawn, so an in-place rename
                    // field can be put over it - the same field the list uses.
                    let editing_label = match &tab.renaming {
                        Some((p, _)) => *p == path,
                        None => false,
                    };
                    let label_rect;
                    match view {
                        ViewMode::Tiles => {
                            let irect = Rect::from_min_size(
                                egui::pos2(cell.left() + 8.0, cell.center().y - 16.0),
                                Vec2::new(32.0, 32.0),
                            );
                            entry_icon(ctx, &painter, irect, &path, &ext, is_dir);
                            label_rect = Rect::from_min_size(
                                egui::pos2(irect.right() + 6.0, cell.top() + 5.0),
                                Vec2::new(cell_w - 52.0, 20.0),
                            );
                            if !editing_label {
                                let mut job = egui::text::LayoutJob::simple(
                                    name.clone(),
                                    FontId::proportional(13.0),
                                    ink,
                                    cell_w - 52.0,
                                );
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let galley = painter.layout_job(job);
                                painter.galley(
                                    egui::pos2(irect.right() + 8.0, cell.top() + 8.0),
                                    galley,
                                    ink,
                                );
                            }
                            let sub = if is_dir {
                                sizes
                                    .get(&path)
                                    .map(|b| format!("Folder • {}", format_size_auto(*b)))
                                    .unwrap_or_else(|| "Folder".to_string())
                            } else {
                                format_size_auto(size)
                            };
                            painter.text(
                                egui::pos2(irect.right() + 8.0, cell.top() + 30.0),
                                Align2::LEFT_CENTER,
                                sub,
                                FontId::proportional(11.5),
                                dim,
                            );
                        }
                        ViewMode::Thumbnails => {
                            let box_side = icon_s;
                            let box_rect = Rect::from_min_size(
                                egui::pos2(cell.center().x - box_side * 0.5, cell.top() + 6.0),
                                Vec2::new(box_side, box_side),
                            );
                            painter.rect_filled(box_rect, cr(2), crate::theme::current().list_bg);
                            painter.add(egui::Shape::closed_line(
                                vec![
                                    box_rect.left_top(),
                                    box_rect.right_top(),
                                    box_rect.right_bottom(),
                                    box_rect.left_bottom(),
                                ],
                                Stroke::new(1.0_f32, BORDER()),
                            ));
                            let mut drew_image = false;
                            if !is_dir {
                                if let Some((id, dims)) = thumbnail_for(thumbs, ctx, &path, &ext) {
                                    let pw = dims.x.max(1.0);
                                    let ph = dims.y.max(1.0);
                                    let scale =
                                        (box_side / pw).min(box_side / ph).min(1.0) * 0.94;
                                    let draw = Vec2::new(pw * scale, ph * scale);
                                    let r = Rect::from_center_size(box_rect.center(), draw);
                                    painter.image(
                                        id,
                                        r,
                                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    drew_image = true;
                                }
                            }
                            if !drew_image {
                                let irect = Rect::from_center_size(
                                    box_rect.center(),
                                    Vec2::new(box_side * 0.55, box_side * 0.55),
                                );
                                entry_icon(ctx, &painter, irect, &path, &ext, is_dir);
                            }
                            label_rect = Rect::from_min_size(
                                egui::pos2(
                                    cell.center().x - (cell_w - 12.0) * 0.5,
                                    box_rect.bottom() + 4.0,
                                ),
                                Vec2::new(cell_w - 12.0, 20.0),
                            );
                            if !editing_label {
                                let mut job = egui::text::LayoutJob::simple(
                                    name.clone(),
                                    FontId::proportional(12.0),
                                    ink,
                                    cell_w - 12.0,
                                );
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let galley = painter.layout_job(job);
                                painter.galley(
                                    egui::pos2(
                                        cell.center().x - galley.size().x * 0.5,
                                        box_rect.bottom() + 6.0,
                                    ),
                                    galley,
                                    ink,
                                );
                            }
                        }
                        _ => {
                            let irect = Rect::from_min_size(
                                egui::pos2(cell.center().x - icon_s * 0.5, cell.top() + 8.0),
                                Vec2::new(icon_s, icon_s),
                            );
                            entry_icon(ctx, &painter, irect, &path, &ext, is_dir);
                            label_rect = Rect::from_min_size(
                                egui::pos2(
                                    cell.center().x - (cell_w - 12.0) * 0.5,
                                    irect.bottom() + 4.0,
                                ),
                                Vec2::new(cell_w - 12.0, 20.0),
                            );
                            if !editing_label {
                                let mut job = egui::text::LayoutJob::simple(
                                    name.clone(),
                                    FontId::proportional(12.0),
                                    ink,
                                    cell_w - 12.0,
                                );
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let galley = painter.layout_job(job);
                                painter.galley(
                                    egui::pos2(
                                        cell.center().x - galley.size().x * 0.5,
                                        irect.bottom() + 6.0,
                                    ),
                                    galley,
                                    ink,
                                );
                            }
                        }
                    }
                    if editing_label {
                        tab.rename_rect = Some([
                            label_rect.left(),
                            label_rect.top(),
                            label_rect.right(),
                            label_rect.bottom(),
                        ]);
                    }
                    if scroll_target == Some(vi) {
                        ui.scroll_to_rect(cell, Some(egui::Align::Center));
                        scroll_target = None;
                    }
                    let dragging = drag_active(ctx);
                    if dragging && is_dir {
                        let over = ui.input(|i| {
                            i.pointer
                                .interact_pos()
                                .map(|p| cell.contains(p))
                                .unwrap_or(false)
                        });
                        if resp.hovered() || over {
                            set_drop_target(ctx, &path);
                        }
                    }
                    if resp.clicked() && !dragging {
                        // The click lands on the tiles, so they take the
                        // keyboard back from the filter box.
                        release_text_focus(ctx);
                        let mods = ui.input(|i| i.modifiers);
                        if mods.shift {
                            let anchor = tab.cursor.min(n.saturating_sub(1));
                            let (lo, hi) = if anchor <= vi { (anchor, vi) } else { (vi, anchor) };
                            tab.selected.clear();
                            for k in lo..=hi {
                                if let Some(e) = tab.row_at(k) {
                                    tab.selected.insert(e.entry.path.clone());
                                }
                            }
                        } else if mods.command || mods.ctrl {
                            if selected {
                                tab.selected.remove(&path);
                            } else {
                                tab.selected.insert(path.clone());
                            }
                            tab.cursor = vi;
                        } else {
                            // Same slow click as in the list: clicking the one
                            // selected tile again turns its name into a field,
                            // but only after the double-click window closes.
                            let slow_click = click_starts_rename(
                                selected,
                                tab.selected.len(),
                                resp.double_clicked(),
                            );
                            tab.selected.clear();
                            tab.selected.insert(path.clone());
                            tab.cursor = vi;
                            if slow_click {
                                actions.push(Action::SlowClickRename(index, path.clone()));
                            }
                        }
                        actions.push(Action::Focus(index));
                    }
                    if resp.double_clicked() && !dragging {
                        actions.push(Action::Open(index, path.clone()));
                    }
                    if resp.secondary_clicked() {
                        if !selected {
                            tab.selected.clear();
                            tab.selected.insert(path.clone());
                            tab.cursor = vi;
                        }
                        // Same as the details view: focus the clicked pane so
                        // parameterless commands don't hit the other pane.
                        actions.push(Action::Focus(index));
                    }
                    resp.context_menu(|ui| {
                        row_menu(ui, actions, index, &path, is_dir, multi, tab.sort);
                    });
                }
            }
        });
    marquee_select(ui, tab, actions, index, body_rect, &cell_rects);
    let leftover = (available_h - list_h).max(0.0);
    if leftover > 2.0 {
        let (_, empty) = ui.allocate_exact_size(Vec2::new(width, leftover), Sense::click());
        if empty.secondary_clicked() {
            actions.push(Action::Focus(index));
        }
        empty.context_menu(|ui| {
            background_menu(ui, actions, index);
        });
    }
    if n == 0 {
        let (title, hint) = if tab.filter.trim().is_empty() {
            (lang::t(lang::Key::EmptyFolder), lang::t(lang::Key::EmptyHint))
        } else {
            (lang::t(lang::Key::NoMatch), lang::t(lang::Key::NoMatchHint))
        };
        empty_state(ui, body_rect, title, hint);
    }
}

// ------------------------------------------------------------------- a pane

pub fn draw_pane(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    pane: &mut Pane,
    thumbs: &mut HashMap<PathBuf, Thumb>,
    sizes: &HashMap<PathBuf, u64>,
    active: bool,
    actions: &mut Vec<Action>,
    index: usize,
    tree_open: &std::collections::HashSet<PathBuf>,
    colour_by_type: bool,
) {
    let full = ui.available_rect_before_wrap();
    // 在窗格任意位置按下左键都切换到该窗格，包括路径栏、标题、滚动条和空白。
    // 只靠行点击会把“点了一下路径栏再按 Ctrl+A”留给另一个窗格。
    if ctx.input(|i| i.pointer.primary_pressed()) {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            let over_popup = ctx
                .layer_id_at(pos)
                .map(|layer| {
                    !matches!(layer.order, egui::Order::Background | egui::Order::Tooltip)
                })
                .unwrap_or(false);
            if full.contains(pos) && !over_popup {
                actions.push(Action::Focus(index));
            }
        }
    }
    let painter = ui.painter().clone();
    painter.rect_filled(full, cr(0), BG_PANE());
    if active {
        painter.rect_filled(
            Rect::from_min_size(full.left_top(), Vec2::new(full.width(), 2.0)),
            cr(0),
            ACCENT(),
        );
    }
    ui.scope(|ui| {
        ui.set_width(full.width());
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
        // The folder-name strip above the buttons is only drawn when the pane
        // holds more than one tab. With a single folder it only repeated what
        // the list and the status bar already say, and the person asked for
        // that directory row to go.
        if pane.tabs.len() > 1 {
            tab_strip(ui, pane, actions, index);
        }
        path_bar(ui, pane, actions, index);
        let w = ui.available_width();
        let status_h = 22.0;
        let body_h = (ui.available_height() - status_h).max(60.0);
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(w, body_h), Sense::hover());
        let painter = ui.painter().clone();
        painter.rect_filled(body_rect, cr(0), LIST_BG());
        ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
            let tab = pane.tab_mut();
            match tab.view {
                ViewMode::Details => details_body(ui, ctx, tab, sizes, actions, active, index, false, tree_open, colour_by_type),
                ViewMode::List => details_body(ui, ctx, tab, sizes, actions, active, index, true, tree_open, colour_by_type),
                _ => grid_body(ui, ctx, tab, thumbs, sizes, actions, active, index, colour_by_type),
            }
            rename_field(ui, tab, actions, index);
        });
        // Anchor the status strip to the pane's bottom edge instead of the
        // running cursor: a row of body widgets that overflows `body_rect` by
        // a few pixels used to push one pane's status bar below the window
        // while the other pane's stayed visible.
        let status_rect = pane_status_rect(full, status_h);
        let tab = pane.tab();
        status_bar(ui, tab, status_rect, active);
    });
}

// ------------------------------------------------------------------- rename

/// Is this widget id one of the text fields this app owns?
///
/// The quick-filter box and the inline path field are the only permanent
/// text fields in the panes. egui keeps the keyboard focus on a `TextEdit`
/// until another widget explicitly asks for it - clicking a file row does
/// *not* take the focus away - so a single click in the filter box used to
/// trap the keyboard there for the rest of the session, and every shortcut
/// (Delete, Shift+Delete, F2, Ctrl+C, the arrow keys) was swallowed.
pub(crate) fn is_text_field(id: egui::Id) -> bool {
    (0..2).any(|pane| {
        id == egui::Id::new(("filter", pane)) || id == egui::Id::new(("inline_path", pane))
    })
}

/// Hand the keyboard back to the file list.
///
/// Explorer gives the keyboard back to the list as soon as a file is
/// clicked; egui would otherwise leave it in the filter box, where every
/// shortcut is swallowed.
pub(crate) fn release_text_focus(ctx: &egui::Context) {
    let focused = ctx.memory(|m| m.focused());
    let Some(id) = focused else { return };
    if is_text_field(id) {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
}

/// Put the in-place rename field over the name it is replacing.
///
/// The details view records where the name would have been (`tab.rename_rect`);
/// this draws the field there, gives it the keyboard once, pre-selects the name
/// without its extension, and turns Enter into a commit and Escape into a
/// cancel. Right-clicking the field offers the same text-edit menu Explorer
/// shows while renaming (Undo / Cut / Copy / Paste / Delete / Select All) -
/// egui's TextEdit has the keyboard shortcuts but no context menu, so a
/// selected word could not be copied with the mouse before.
fn rename_field(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>, index: usize) {
    let Some((path, mut buf)) = tab.renaming.clone() else {
        return;
    };
    let Some(r) = tab.rename_rect else {
        // The name is not on screen any more (it was filtered away, or the
        // view changed), so there is no field to draw. Leaving `renaming`
        // set would keep the rename branch in `keyboard()` alive, and that
        // branch swallows every other key - the user would just see
        // "nothing happens" and no way out.
        tab.renaming = None;
        tab.rename_focus = false;
        return;
    };
    let rect = Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]));
    let id = ui.id().with(("rename_field", index));
    // Explorer keeps a double-clicked word selected when the rename box is
    // right-clicked. egui's TextEdit collapses the selection on *any* pointer
    // press, so remember the range before the widget sees the event and put it
    // back for the context menu.
    let before_click = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|s| s.cursor.char_range());
    let secondary = ui.input(|i| i.pointer.secondary_pressed());
    let resp = ui.put(
        rect,
        egui::TextEdit::singleline(&mut buf)
            .id(id)
            .font(font_row())
            .margin(egui::Margin::symmetric(3, 0)),
    );
    if secondary {
        if let Some(range) = before_click {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), id);
        }
    }
    if !tab.rename_focus {
        resp.request_focus();
        let stem = std::path::Path::new(&buf)
            .file_stem()
            .map(|s| s.to_string_lossy().chars().count())
            .unwrap_or_else(|| buf.chars().count());
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(stem),
            )));
            state.store(ui.ctx(), id);
        }
        tab.rename_focus = true;
    }

    // TextEdit stored its state after drawing, so the menu sees the exact
    // selection on screen (including a double-clicked word).
    let command = text_edit_menu(ui, &resp, id, &buf);
    if let Some(cmd) = command {
        apply_text_edit_command(ui.ctx(), id, cmd, &mut buf, false);
    }

    // Clicking a menu item (or holding the menu open) moves egui's keyboard
    // focus. Explorer keeps the caret in the name throughout, so take it back
    // and do not let the momentary focus loss commit the rename.
    let menu_open = resp.context_menu_opened();
    if command.is_some() || menu_open {
        resp.request_focus();
    }
    let (enter, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    tab.renaming = Some((path.clone(), buf.clone()));
    if command.is_none() && !menu_open {
        if esc {
            actions.push(Action::CancelRename(index));
        } else if enter || resp.lost_focus() {
            actions.push(Action::CommitRename(index, path, buf));
        }
    }
}

fn font_row() -> FontId {
    FontId::proportional(13.2)
}

// --------------------------------------------------------------- folder tree

#[allow(clippy::too_many_arguments)]
pub fn tree_view(
    ui: &mut egui::Ui,
    open: &mut HashSet<PathBuf>,
    current: &Path,
    pane: usize,
    actions: &mut Vec<Action>,
    reveal: Option<&Path>,
    path_tracing: bool,
    quick_access: &[PathBuf],
    bookmarks: &[PathBuf],
) -> bool {
    let mut revealed = false;
    // egui warns (in red, on screen) when two widgets share an ID. The same
    // folder can appear twice in this tree (Desktop is both a quick-access
    // item and a child of Home), so give each node a count-based salt.
    let salt = std::cell::Cell::new(0usize);
    let mut next_salt = || {
        let n = salt.get();
        salt.set(n + 1);
        n
    };
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
    // The whole tree scrolls as one, so a revealed folder really can be
    // scrolled into view.
    let scroll = egui::ScrollArea::vertical()
        .id_salt(("tree", pane))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
            // Explorer's navigation pane puts Quick access above This PC.
            // It is a virtual root: expanding it lists the folders visited
            // most recently, persisted across restarts.
            tree_virtual(
                ui, Path::new(model::QUICK_ACCESS),
                lang::t(lang::Key::QuickAccess),
                current, pane, actions, Icon::Home, path_tracing,
                open, reveal, &mut revealed, &mut next_salt, quick_access, bookmarks,
            );
            tree_virtual(
                ui, Path::new(model::BOOKMARKS),
                lang::bi("书签", "Bookmarks"),
                current, pane, actions, Icon::Bookmark, path_tracing,
                open, reveal, &mut revealed, &mut next_salt, quick_access, bookmarks,
            );
            // Windows Explorer shows "This PC" as the root of the tree, and
            // inside it only the four places everybody uses plus the drives.
            // The other shell folders are left out, so the side panel does
            // not turn into a long list of folders.
            tree_virtual(ui, Path::new(model::THIS_PC), lang::bi("此电脑", "This PC"), current, pane, actions, Icon::Drive, path_tracing, open, reveal, &mut revealed, &mut next_salt, quick_access, bookmarks);
        });
    let _ = scroll;
    revealed
}

#[derive(Clone, Copy)]
enum TreeIcon {
    Folder,
    Desktop,
    Home,
    Drive,
    Recycle,
    Bookmark,
}

#[allow(clippy::too_many_arguments)]
fn tree_virtual(
    ui: &mut egui::Ui,
    path: &Path,
    label: &str,
    current: &Path,
    pane: usize,
    actions: &mut Vec<Action>,
    icon: Icon,
    path_tracing: bool,
    open: &mut HashSet<PathBuf>,
    reveal: Option<&Path>,
    revealed: &mut bool,
    salt: &mut dyn FnMut() -> usize,
    quick_access: &[PathBuf],
    bookmarks: &[PathBuf],
) {
    // 复用 `tree_node`，让“快速访问/此电脑/网络”等每个文件夹也带折叠箭头，
    // 支持 `>` -> `v` 展开/折叠（`Network` 不可导航但仍可展开，由 tree_node 处理导航，
    // 这里仍保留原“网络”不导航”的过滤）。
    let kind = match icon {
        Icon::Home => TreeIcon::Home,
        Icon::View => TreeIcon::Desktop,
        Icon::Drive => TreeIcon::Drive,
        Icon::Bookmark => TreeIcon::Bookmark,
        _ => TreeIcon::Folder,
    };
    let _ = icon;
    tree_node(
        ui,
        path,
        label.to_string(),
        0,
        open,
        current,
        pane,
        actions,
        reveal,
        revealed,
        kind,
        path_tracing,
        salt,
        quick_access,
        bookmarks,
    );
}

/// What a navigation-tree node can offer in its right-click menu. Virtual
/// roots (Quick access, Bookmarks, This PC, Recycle Bin, Network) are not
/// filesystem folders, so they must never receive file operations.
#[derive(Clone, Copy, Default)]
struct TreeMenuFlags {
    is_open: bool,
    expandable: bool,
    real_folder: bool,
    is_recycle: bool,
    /// This row is one of the flat entries under Quick access.
    from_quick_access: bool,
    /// This row is one of the flat entries under Bookmarks.
    from_bookmarks: bool,
}

/// The navigation pane's own context menu. Unlike `row_menu`, every command
/// here carries the clicked folder explicitly: the tree has no selection of
/// its own, so "the current selection" would act on an unrelated file in the
/// file pane. This mirrors Explorer's navigation-pane menu (open, new folder,
/// rename, delete, properties, terminal, ...).
fn tree_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    pane: usize,
    path: &Path,
    f: TreeMenuFlags,
    bookmarks: &[PathBuf],
) {
    let p = || path.to_path_buf();
    if f.is_recycle {
        if ui
            .button(lang::bi("打开回收站", "Open Recycle Bin"))
            .clicked()
        {
            actions.push(Action::OpenRecycle);
            menu_close(ui);
        }
    } else if f.real_folder {
        if ui.button(lang::bi("打开", "Open")).clicked() {
            actions.push(Action::Navigate(pane, p()));
            actions.push(Action::Focus(pane));
            menu_close(ui);
        }
        if ui.button(lang::t(lang::Key::OpenInNewTab)).clicked() {
            actions.push(Action::OpenNewTab(pane, p()));
            menu_close(ui);
        }
    }
    if f.expandable {
        let label = if f.is_open {
            lang::bi("折叠", "Collapse")
        } else {
            lang::bi("展开", "Expand")
        };
        if ui.button(label).clicked() {
            actions.push(Action::ToggleTreeNode(p()));
            menu_close(ui);
        }
    }
    // Virtual nodes and the Recycle Bin are not real folders: no file
    // operations, no terminal, no archive or rename commands.
    if !f.real_folder {
        return;
    }
    ui.separator();
    if ui.button(lang::bi("新建文件夹", "New folder")).clicked() {
        actions.push(Action::NewFolderDialog(p()));
        menu_close(ui);
    }
    terminal_menu(ui, actions, path);
    ui.separator();
    let in_bookmarks = crate::bookmarks::contains(bookmarks, path);
    let bm_label = if in_bookmarks {
        lang::bi("从书签移除", "Remove from bookmarks")
    } else {
        lang::bi("加入书签", "Add to bookmarks")
    };
    if ui.button(bm_label).clicked() {
        actions.push(Action::ToggleBookmarkPath(p()));
        menu_close(ui);
    }
    if f.from_quick_access
        && ui
            .button(lang::bi("从快速访问移除", "Remove from Quick access"))
            .clicked()
    {
        actions.push(Action::ForgetQuickAccess(p()));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::CopyFullPath)).clicked() {
        actions.push(Action::CopyPath(vec![p()]));
        menu_close(ui);
    }
    ui.separator();
    if ui
        .button(format!("{}    F2", lang::t(lang::Key::Rename)))
        .clicked()
    {
        // The tree has no in-place edit field: use the rename dialog.
        actions.push(Action::RenameDialog(vec![p()]));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    Del", lang::t(lang::Key::Delete)))
        .clicked()
    {
        actions.push(Action::DeleteDialog(vec![p()]));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    Shift+Del", lang::bi("永久删除", "Delete Permanently")))
        .clicked()
    {
        actions.push(Action::DeletePermanent(vec![p()]));
        menu_close(ui);
    }
    if ui
        .button(format!("{}    Alt+Enter", lang::bi("属性", "Properties")))
        .clicked()
    {
        actions.push(Action::Properties(vec![p()]));
        menu_close(ui);
    }
    ui.separator();
    if ui
        .button(lang::bi("压缩为 ZIP…", "Compress to ZIP..."))
        .clicked()
    {
        actions.push(Action::Compress(vec![p()]));
        menu_close(ui);
    }
    if ui.button(lang::t(lang::Key::ShowInFileManager)).clicked() {
        actions.push(Action::ShellOpen(p()));
        menu_close(ui);
    }
    // `from_bookmarks` is kept for the label above: a bookmark row is also a
    // real folder, but its "remove" command is the bookmark toggle.
    let _ = f.from_bookmarks;
}

/// Is `path` the root of one of the machine's drives (`C:\`, `D:\`, ...)?
fn is_drive_root(path: &Path) -> bool {
    crate::drives::drives()
        .iter()
        .any(|d| tree_same(&d.root, path))
}

/// Explorer-style "one drive at a time": opening a drive folds every other
/// drive and the folders expanded beneath them, so only the clicked branch
/// stays open. `open` holds every expanded path; `path` is the drive to keep.
fn open_drive_exclusively(open: &mut HashSet<PathBuf>, path: &Path) {
    let others: Vec<PathBuf> = crate::drives::drives()
        .into_iter()
        .filter(|d| !tree_same(&d.root, path))
        .map(|d| d.root)
        .collect();
    // `tree_on_path(child, drive)` is true when `child` sits under `drive`.
    open.retain(|o| !others.iter().any(|root| tree_on_path(o, root)));
    open.retain(|o| !tree_same(o, path));
    open.insert(path.to_path_buf());
}

#[allow(clippy::too_many_arguments)]
fn tree_node(
    ui: &mut egui::Ui,
    path: &Path,
    label: String,
    depth: usize,
    open: &mut HashSet<PathBuf>,
    current: &Path,
    pane: usize,
    actions: &mut Vec<Action>,
    reveal: Option<&Path>,
    revealed: &mut bool,
    kind: TreeIcon,
    path_tracing: bool,
    salt: &mut dyn FnMut() -> usize,
    quick_access: &[PathBuf],
    bookmarks: &[PathBuf],
) {
    // Depth is relative to the quick-access root, not the filesystem root;
    // deep user paths therefore still expand to the selected directory.
    if depth > 40 {
        return;
    }
    // `tree_open` 里可能是 `\\?\` 前缀或未归一化大小写，做归一化匹配。
    let is_open = open.contains(path) || open.iter().any(|o| tree_same(o, path));
    let selected = tree_same(current, path);
    // Tree Path Tracing：当前文件夹 == path，或 path 是当前文件夹的祖先目录。
    let on_path = selected || (path_tracing && tree_on_path(current, path));
    let reveal_this = reveal.map(|r| tree_same(r, path)).unwrap_or(false);
    if selected && reveal_this {
        ui.scroll_to_rect(
            Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 22.0)),
            Some(egui::Align::Center),
        );
        *revealed = true;
    }
    let node_id = salt();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    let painter = ui.painter().clone();
    let sage = crate::theme::is_sage();
    if selected {
        let r = if sage { rect.shrink2(egui::vec2(3.0, 1.0)) } else { rect };
        painter.rect_filled(r, cr(crate::theme::selection_radius()), SEL_INACTIVE());
    } else if on_path {
        painter.rect_filled(rect, cr(0), TRACE());
    } else if resp.hovered() {
        painter.rect_filled(rect, cr(if sage { 6 } else { 0 }), HOVER());
    }
    // A real folder under the pointer is a valid drop destination while a
    // file drag is in progress. Virtual nodes (Quick access, This PC) and
    // non-folders are handled by the frame loop / other panes.
    let drop_hover = ui.input(|i| {
        i.pointer
            .interact_pos()
            .map(|p| rect.contains(p))
            .unwrap_or(false)
    });
    if drag_active(ui.ctx())
        && (resp.hovered() || drop_hover)
        && path.is_dir()
        && !model::is_quick_access(path)
        && !model::is_bookmarks(path)
        && !model::is_recycle_bin(path)
    {
        set_drop_target(ui.ctx(), path);
        painter.rect_stroke(
            rect,
            cr(2),
            Stroke::new(1.5_f32, ACCENT()),
            egui::StrokeKind::Inside,
        );
    }
    let indent = 4.0 + depth as f32 * 16.0;
    // 折叠箭头放大并与“文件夹高度一致”，保证 `>` / `v` 清晰可见可点。
    let arrow = rect.height().max(16.0);
    let chev = Rect::from_min_size(
        egui::pos2(rect.left() + indent, rect.center().y - arrow * 0.5),
        Vec2::new(arrow, arrow),
    );
    let cresp = ui.interact(chev, ui.id().with(("tchev", pane, node_id)), Sense::click());
    // The Recycle Bin and the network are not folders, so they get no arrow.
    let expandable = !model::is_recycle_bin(path) && path != Path::new("\\\\ ");
    if expandable {
        icons::paint_weighted(
            &painter,
            if is_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            chev.shrink(0.5),
            TEXT_DIM(),
            1.35,
        );
    }
    // Quick access is a virtual root: clicking it expands/collapses the list
    // of recent folders instead of navigating to a path that does not exist.
    let is_quick = model::is_quick_access(path);
    let is_bookmarks = model::is_bookmarks(path);
    let is_flat = is_quick || is_bookmarks;
    let navigable = path != Path::new("\\\\ ") && !is_flat;
    let drive = is_drive_root(path);
    // While a file is being dragged, clicks on the tree are drop targets,
    // not navigation. Without this guard a drop would also navigate the pane.
    let dragging = drag_active(ui.ctx());
    let double_open = (resp.double_clicked() || cresp.double_clicked()) && navigable && !dragging;
    if double_open {
        // Directory Opus semantics: double-clicking a tree folder opens it in
        // the file pane *and* leaves that branch expanded. A quick double
        // click on the chevron must not collapse it again.
        if drive {
            open_drive_exclusively(open, path);
        } else {
            open.retain(|o| !tree_same(o, path));
            open.insert(path.to_path_buf());
        }
        if model::is_recycle_bin(path) {
            // The Recycle Bin is not a folder; it opens its own window.
            actions.push(Action::OpenRecycle);
        } else {
            actions.push(Action::Navigate(pane, path.to_path_buf()));
            actions.push(Action::Focus(pane));
        }
    } else {
        // 折叠箭头：切换展开。`is_open` 可能来自 `tree_same` 归一化匹配，
        // `open.remove(path)` 单删可能失败，必须 `retain` 清掉所有等价键。
        let toggle_open = |open: &mut HashSet<PathBuf>| {
            if is_open {
                open.remove(path);
                open.retain(|o| !tree_same(o, path));
            } else if drive {
                // Expanding a drive folds every other drive first (Explorer's
                // navigation pane keeps only one disk branch open at a time).
                open_drive_exclusively(open, path);
            } else {
                open.insert(path.to_path_buf());
            }
        };
        if cresp.clicked() && !dragging {
            toggle_open(open);
        }
        if resp.clicked() && !cresp.clicked() && !dragging {
            if is_flat {
                // Pointing at Quick access / Bookmarks itself just opens its list.
                toggle_open(open);
            } else if path != Path::new("\\\\ ") {
                // 单击磁盘：展开它、收起其他磁盘（同一时刻只开一个盘符）。
                // 即便它已经展开也执行一次，确保手动展开过的其他盘被收起。
                if drive {
                    open_drive_exclusively(open, path);
                }
                // 点折叠箭头只折叠，不触发导航；网络节点不导航。
                if model::is_recycle_bin(path) {
                    actions.push(Action::OpenRecycle);
                } else {
                    actions.push(Action::Navigate(pane, path.to_path_buf()));
                    actions.push(Action::Focus(pane));
                }
            }
        }
    }
    let is_open = open.contains(path) || open.iter().any(|o| tree_same(o, path));
    let irect = Rect::from_min_size(
        egui::pos2(rect.left() + indent + arrow + 2.0, rect.center().y - 8.0),
        Vec2::new(16.0, 16.0),
    );
    match kind {
        TreeIcon::Folder => icons::folder(&painter, irect, is_open, false),
        TreeIcon::Desktop => icons::paint(&painter, Icon::View, irect, TEXT_DIM()),
        TreeIcon::Home => icons::paint(&painter, Icon::Home, irect, TEXT_DIM()),
        TreeIcon::Recycle => icons::paint(&painter, Icon::Delete, irect, TEXT_DIM()),
        TreeIcon::Bookmark => icons::paint(&painter, Icon::Bookmark, irect, TEXT_DIM()),
        TreeIcon::Drive => icons::paint(&painter, Icon::Drive, irect, drive_colour(crate::drives::drives().iter().find(|d| d.root == *path).map(|d| d.kind).unwrap_or(crate::drives::DriveKind::Other))),
    }
    let label_ink = TEXT();
    let mut job = egui::text::LayoutJob::simple(
        label,
        FontId::proportional(13.0),
        label_ink,
        (w - indent - 40.0).max(30.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(irect.right() + 5.0, rect.center().y - galley.size().y * 0.5),
        galley,
        label_ink,
    );
    // Explorer's navigation pane has its own right-click menu. It used to be
    // the one part of the window with no context menu at all; the file list
    // and the empty background both had one. Virtual roots only get the
    // expand/collapse (or Recycle Bin open) commands, never file operations.
    let menu_real = path.is_dir()
        && !is_quick
        && !is_bookmarks
        && !model::is_this_pc(path)
        && !model::is_recycle_bin(path)
        && path != Path::new("\\\\ ");
    let menu_flags = TreeMenuFlags {
        is_open,
        expandable,
        real_folder: menu_real,
        is_recycle: model::is_recycle_bin(path),
        ..Default::default()
    };
    resp.context_menu(|ui| {
        tree_menu(ui, actions, pane, path, menu_flags, bookmarks);
    });
    // The chevron is a separate widget covering the left edge of the row;
    // right-clicking it has to show the same menu as the label area.
    cresp.context_menu(|ui| {
        tree_menu(ui, actions, pane, path, menu_flags, bookmarks);
    });
    if is_open {
        // Quick access is a flat list of the folders picked at start-up: just
        // the last folder name, no chevron and no physical children underneath.
        // Clicking one opens it in the pane without revealing it in the tree.
        if is_quick {
            if quick_access.is_empty() {
                let (hint_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(hint_rect.left() + 4.0 + (depth as f32 + 1.0) * 16.0 + 20.0, hint_rect.center().y),
                    Align2::LEFT_CENTER,
                    lang::t(lang::Key::NoRecentFolders),
                    FontId::proportional(12.0),
                    TEXT_DIM(),
                );
            } else {
                for folder in quick_access {
                    quick_access_row(ui, folder, depth + 1, current, pane, actions, salt, true, false, bookmarks);
                }
            }
            return;
        }
        if is_bookmarks {
            if bookmarks.is_empty() {
                let (hint_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(hint_rect.left() + 4.0 + (depth as f32 + 1.0) * 16.0 + 20.0, hint_rect.center().y),
                    Align2::LEFT_CENTER,
                    lang::bi("按 Ctrl+B 收藏当前目录", "Press Ctrl+B to bookmark this folder"),
                    FontId::proportional(12.0),
                    TEXT_DIM(),
                );
            } else {
                for folder in bookmarks {
                    quick_access_row(ui, folder, depth + 1, current, pane, actions, salt, false, true, bookmarks);
                }
            }
            return;
        }
        // "This PC" is a virtual path (a GUID), so `read_dir` fails on it and
        // the arrow used to expand into nothing. Its children are the four
        // places everybody uses, the drives, and the network - the same
        // order Windows Explorer uses, minus the shell folders nobody opens.
        let mut children: Vec<(String, PathBuf, TreeIcon)> = Vec::new();
        if model::is_this_pc(path) {
            use crate::system_dirs::special_visible;
            for (id, label, folder, kind) in [
                ("desktop", lang::bi("桌面", "Desktop"), model::known_folder("desktop"), TreeIcon::Desktop),
                ("documents", lang::bi("文档", "Documents"), model::known_folder("documents"), TreeIcon::Folder),
                ("downloads", lang::bi("下载", "Downloads"), model::known_folder("downloads"), TreeIcon::Folder),
                ("pictures", lang::bi("图片", "Pictures"), model::known_folder("pictures"), TreeIcon::Folder),
                ("music", lang::bi("音乐", "Music"), model::known_folder("music"), TreeIcon::Folder),
                ("videos", lang::bi("视频", "Videos"), model::known_folder("videos"), TreeIcon::Folder),
            ] {
                if special_visible(id) {
                    children.push((label.to_string(), folder, kind));
                }
            }
            if special_visible("drives") {
                for drive in crate::drives::drives() {
                    let label = if lang::cur() == lang::Lang::Zh {
                        format!("本地磁盘 ({})", drive.short())
                    } else {
                        format!("Local Disk ({})", drive.short())
                    };
                    children.push((label, drive.root, TreeIcon::Drive));
                }
            }
            // The Recycle Bin sits above the network, the way a file manager
            // puts it: what was deleted, and what can be brought back.
            if special_visible("recycle_bin") {
                children.push((
                    lang::bi("回收站", "Recycle Bin").to_string(),
                    PathBuf::from(model::RECYCLE_BIN),
                    TreeIcon::Recycle,
                ));
            }
            if special_visible("network") {
                children.push((
                    lang::bi("网络", "Network").to_string(),
                    PathBuf::from("\\\\ "),
                    TreeIcon::Folder,
                ));
            }
        } else if let Ok(rd) = std::fs::read_dir(path) {
            for item in rd.flatten() {
                let p = item.path();
                let ft = item.file_type();
                let is_dir = ft.as_ref().map(|t| t.is_dir()).unwrap_or(false);
                let is_link = ft.as_ref().map(|t| t.is_symlink()).unwrap_or(false);
                if is_dir && !is_link {
                    let n = item.file_name().to_string_lossy().to_string();
                    // Hidden dot-folders and unchecked system directories
                    // (including their subdirectories) stay out of the tree.
                    if n.starts_with('.') || !crate::system_dirs::visible_in_list(&p) {
                        continue;
                    }
                    children.push((n, p, TreeIcon::Folder));
                }
            }
            children.sort_by(|a, b| model::natural_cmp(&a.0, &b.0));
        }
        for (n, p, kind) in children {
            tree_node(ui, &p, n, depth + 1, open, current, pane, actions, reveal, revealed, kind, path_tracing, salt, quick_access, bookmarks);
        }
    }
}

/// A single, flat Quick access entry: folder icon + the last folder name only,
/// no expand arrow and no nested physical folders. Clicking opens the folder
/// in `pane`; the tree deliberately stays where it is.
fn quick_access_row(
    ui: &mut egui::Ui,
    folder: &Path,
    depth: usize,
    current: &Path,
    pane: usize,
    actions: &mut Vec<Action>,
    salt: &mut dyn FnMut() -> usize,
    from_quick_access: bool,
    from_bookmarks: bool,
    bookmarks: &[PathBuf],
) {
    let _node_id = salt();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    let painter = ui.painter().clone();
    let selected = tree_same(current, folder);
    if selected {
        let r = if crate::theme::is_sage() { rect.shrink2(egui::vec2(3.0, 1.0)) } else { rect };
        painter.rect_filled(r, cr(crate::theme::selection_radius()), SEL_INACTIVE());
    } else if resp.hovered() {
        painter.rect_filled(rect, cr(if crate::theme::is_sage() { 6 } else { 0 }), HOVER());
    }
    let indent = 4.0 + depth as f32 * 16.0;
    let icon_rect = Rect::from_min_size(
        egui::pos2(rect.left() + indent + 18.0 + 2.0, rect.center().y - 8.0),
        Vec2::new(16.0, 16.0),
    );
    icons::folder(&painter, icon_rect, false, false);
    let label = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| pretty_path(folder));
    let mut job = egui::text::LayoutJob::simple(
        label,
        FontId::proportional(13.0),
        TEXT(),
        (w - indent - 40.0).max(30.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(icon_rect.right() + 5.0, rect.center().y - galley.size().y * 0.5),
        galley,
        TEXT(),
    );
    // Flat Quick access / Bookmarks entries get the same navigation-pane menu
    // as the folder nodes, plus their own "remove from this list" command.
    let flags = TreeMenuFlags {
        real_folder: folder.is_dir(),
        from_quick_access,
        from_bookmarks,
        ..Default::default()
    };
    resp.context_menu(|ui| {
        tree_menu(ui, actions, pane, folder, flags, bookmarks);
    });
    let row = resp.on_hover_text(pretty_path(folder));
    if row.clicked() {
        actions.push(Action::NavigateQuick(pane, folder.to_path_buf()));
        actions.push(Action::Focus(pane));
    }
}

// -------------------------------------------------------------- toolbar bits

/// One compact toolbar button: a small vector glyph on the left and a short
/// label on the right.
///
/// `selected` marks the view mode in use, so it stays visible while still being clickable.
/// The width grows with the word, so changing language never cuts a button's label off.
pub fn tool_button(
    ui: &mut egui::Ui,
    label: &str,
    height: f32,
    enabled: bool,
    selected: bool,
    tooltip: &str,
) -> bool {
    let font = FontId::proportional(12.0);
    let tw = ui
        .fonts(|f| f.layout_no_wrap(label.to_owned(), font.clone(), TEXT()).size().x);
    let icon = toolbar_icon(label);
    let wide_icon = icon.map(icons::is_combined).unwrap_or(false);
    let width = (tw + if wide_icon { 36.0 } else if icon.is_some() { 31.0 } else { 18.0 }).max(38.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let painter = ui.painter().clone();

    // Flat, like the reference picture: nothing while idle, pale blue under the
    // pointer, and one solid muted blue when the button stands for what is on.
    if selected {
        painter.rect_filled(rect, cr(3), SEL_ACTIVE());
    } else if enabled && resp.is_pointer_button_down_on() {
        painter.rect_filled(rect, cr(3), ACCENT());
    } else if enabled && resp.hovered() {
        painter.rect_filled(rect, cr(3), HOVER());
    }

    let down = enabled && resp.is_pointer_button_down_on();
    // Matcha's selected tool button is a pale green tint, so its glyph must
    // be dark; the other themes use a saturated blue and keep white glyphs.
    let selected_ink = if crate::theme::is_sage() { TEXT() } else { Color32::WHITE };
    let ink = if !enabled {
        ICON_OFF()
    } else if selected || down {
        selected_ink
    } else {
        TEXT()
    };
    if let Some(icon) = icon {
        let (icon_rect, text_x) = if wide_icon {
            (
                Rect::from_center_size(
                    egui::pos2(rect.left() + 16.0, rect.center().y),
                    Vec2::new(28.0, 16.0),
                ),
                rect.left() + 33.0,
            )
        } else {
            (
                Rect::from_center_size(
                    egui::pos2(rect.left() + 14.0, rect.center().y),
                    Vec2::splat(16.0),
                ),
                rect.left() + 24.0,
            )
        };
        icons::paint_weighted(&painter, icon, icon_rect, ink, 1.15);
        painter.text(
            egui::pos2(text_x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            ink,
        );
    } else {
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    }
    resp.on_hover_text(tooltip).clicked() && enabled
}

/// Map a toolbar/menu label to a small vector glyph, so nearly every text
/// item in the top bar carries a legend matching the middle icon column.
pub fn toolbar_icon(label: &str) -> Option<Icon> {
    let zh = lang::cur() == lang::Lang::Zh;
    let matches = |cn: &str, en: &str| label == if zh { cn } else { en };
    let low = label.to_lowercase();
    let has = |cn: &str, en: &str| label.contains(cn) || low.contains(&en.to_lowercase());
    let both = has;
    // The seven pane-transfer buttons use the exact combined arrow + object
    // glyphs from the symbol specification; match them before generic words
    // like "复制" / "移动" / "投射" so each direction gets its own icon.
    if matches("左→右 投射", "Left→right project") {
        Some(Icon::MirrorRight)
    } else if matches("右→左 投射", "Right→left project") {
        Some(Icon::MirrorLeft)
    } else if matches("左右路径交换", "Swap paths") {
        Some(Icon::SwapFolder)
    } else if matches("左→右 复制", "Left→right copy") {
        Some(Icon::CopyRight)
    } else if matches("右→左 复制", "Right→left copy") {
        Some(Icon::CopyLeft)
    } else if matches("左→右 移动", "Left→right move") {
        Some(Icon::CutRight)
    } else if matches("右→左 移动", "Right→left move") {
        Some(Icon::CutLeft)
    } else if matches("左全选", "Select left") {
        Some(Icon::SelectLeft)
    } else if matches("右全选", "Select right") {
        Some(Icon::SelectRight)
    } else if matches("左反选", "Invert left") {
        Some(Icon::InvertLeft)
    } else if matches("右反选", "Invert right") {
        Some(Icon::InvertRight)
    } else if matches("左新建文件夹", "New folder in left pane")
        || matches("左新建", "Left new folder")
        || matches("左新建夹", "Left new folder")
    {
        Some(Icon::NewFolderLeft)
    } else if matches("右新建文件夹", "New folder in right pane")
        || matches("右新建", "Right new folder")
        || matches("右新建夹", "Right new folder")
    {
        Some(Icon::NewFolderRight)
    } else if both("书签", "Bookmark") || both("收藏", "Favorite") {
        Some(Icon::Bookmark)
    } else if matches("新建文件夹", "New folder") || matches("新建", "New") || has("新建", "New ") {
        Some(Icon::NewFolder)
    } else if matches("复制", "Copy") || has("复制", "Copy") || has("到另一窗格", "other pane") {
        Some(Icon::Copy)
    } else if matches("移动", "Move") || has("移动", "Move") {
        Some(Icon::Move)
    } else if matches("删除", "Delete") || has("删除", "Delete") {
        Some(Icon::Delete)
    } else if matches("搜索", "Search") || has("搜索", "Search") {
        Some(Icon::Search)
    } else if matches("查看", "View") || has("查看", "View") {
        Some(Icon::View)
    } else if has("批量", "Batch") || has("改名", "Rename") {
        Some(Icon::BatchRename)
    } else if both("音频", "Audio") || both("媒体", "Media") {
        Some(Icon::Audio)
    } else if matches("属性", "Properties") || has("属性", "Properties") {
        Some(Icon::Properties)
    } else if has("对比", "Compare") || has("同步", "Sync") {
        Some(Icon::Compare)
    } else if matches("详细信息", "Details") || matches("详细", "Details") {
        Some(Icon::Details)
    } else if matches("列表", "List") {
        Some(Icon::List)
    } else if matches("图标", "Icons") {
        Some(Icon::Icons)
    } else if matches("平铺", "Tiles") {
        Some(Icon::Tiles)
    } else if matches("缩略图", "Thumbnails") || matches("缩略图", "Thumbs") {
        Some(Icon::Thumbs)
    } else if has("双窗", "Dual") {
        Some(Icon::Dual)
    } else if has("三栏", "Triple") || has("三列", "Three") {
        Some(Icon::Dual)
    } else if has("隐藏", "Hidden") {
        Some(Icon::Hidden)
    } else if has("系统文件", "System files") || has("系统", "System") {
        Some(Icon::System)
    } else if has("路径追踪", "Path tracing") {
        Some(Icon::PathTrace)
    } else if has("着色", "Colour") || has("类型", "Type") {
        Some(Icon::Colour)
    } else if both("计算", "Calculate") || both("算大小", "Sizes") {
        Some(Icon::Calc)
    } else if both("刷新", "Refresh") || both("更新", "Update") {
        Some(Icon::Refresh)
    } else if both("全选", "Select all") || both("选中", "Select") {
        Some(Icon::Check)
    } else if both("对齐", "Align") || both("选项", "Option") || both("自定义", "Customize") {
        Some(Icon::Wrench)
    } else if both("文档", "Document") {
        Some(Icon::Doc)
    } else if both("图片", "Image") {
        Some(Icon::Image)
    } else {
        None
    }
}

/// A compact menu row with a leading vector glyph and a right-aligned shortcut.
/// Used by the top menu bar so its dropdowns match the toolbar's icon style.
pub fn menu_item(ui: &mut egui::Ui, label: &str, shortcut: &str) -> bool {
    menu_item_with_tip(ui, label, shortcut, "")
}

/// A menu row with a leading glyph and an optional hover explanation (used by
/// the seven pane-transfer commands to state source → target and file copying).
pub fn menu_item_with_tip(ui: &mut egui::Ui, label: &str, shortcut: &str, tip: &str) -> bool {
    let font = FontId::proportional(12.5);
    let icon = toolbar_icon(label);
    let wide_icon = icon.map(icons::is_combined).unwrap_or(false);
    let tw = ui
        .fonts(|f| f.layout_no_wrap(label.to_owned(), font.clone(), TEXT()).size().x);
    let sw = if shortcut.is_empty() {
        0.0
    } else {
        ui.fonts(|f| {
            f.layout_no_wrap(shortcut.to_owned(), FontId::proportional(11.5), TEXT_DIM())
                .size()
                .x
        })
    };
    let width = ui.available_width().max(tw + sw + if wide_icon { 72.0 } else { 56.0 });
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    let painter = ui.painter().clone();
    if resp.hovered() {
        painter.rect_filled(rect, cr(3), HOVER());
    }
    let text_x = if let Some(icon) = icon {
        let (icon_rect, text_x) = if wide_icon {
            (
                Rect::from_center_size(
                    egui::pos2(rect.left() + 17.0, rect.center().y),
                    Vec2::new(28.0, 16.0),
                ),
                rect.left() + 34.0,
            )
        } else {
            (
                Rect::from_center_size(
                    egui::pos2(rect.left() + 15.0, rect.center().y),
                    Vec2::splat(14.0),
                ),
                rect.left() + 28.0,
            )
        };
        icons::paint_weighted(&painter, icon, icon_rect, TEXT(), 1.1);
        text_x
    } else {
        rect.left() + 10.0
    };
    painter.text(
        egui::pos2(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        TEXT(),
    );
    if !shortcut.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::proportional(11.5),
            TEXT_DIM(),
        );
    }
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    resp.clicked()
}

/// A compact selectable menu row with a leading glyph and a tick for the
/// active option.
pub fn menu_selectable(ui: &mut egui::Ui, label: &str, selected: bool, shortcut: &str) -> bool {
    let font = FontId::proportional(12.5);
    let icon = toolbar_icon(label);
    let width = ui.available_width().max(180.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    let painter = ui.painter().clone();
    if selected {
        painter.rect_filled(rect, cr(3), SEL_ACTIVE());
    } else if resp.hovered() {
        painter.rect_filled(rect, cr(3), HOVER());
    }
    let ink = if selected {
        if crate::theme::is_sage() { TEXT() } else { Color32::WHITE }
    } else {
        TEXT()
    };
    if let Some(icon) = icon {
        icons::paint_weighted(
            &painter,
            icon,
            Rect::from_center_size(
                egui::pos2(rect.left() + 15.0, rect.center().y),
                Vec2::splat(14.0),
            ),
            ink,
            1.1,
        );
    }
    painter.text(
        egui::pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        ink,
    );
    if selected {
        icons::paint(
            &painter,
            Icon::Check,
            Rect::from_center_size(
                egui::pos2(rect.right() - 15.0, rect.center().y),
                Vec2::splat(12.0),
            ),
            ink,
        );
    } else if !shortcut.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::proportional(11.5),
            if selected { ink } else { TEXT_DIM() },
        );
    }
    resp.clicked()
}

pub fn separator(ui: &mut egui::Ui) {
    let h = 22.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(6.0, h), Sense::hover());
    let painter = ui.painter().clone();
    painter.line_segment(
        [
            egui::pos2(rect.center().x, rect.top() + 2.0),
            egui::pos2(rect.center().x, rect.bottom() - 2.0),
        ],
        Stroke::new(1.0_f32, crate::theme::current().border_strong),
    );
}

/// Whether a plain click on a row or a tile should *queue* an in-place rename
/// instead of only selecting it.
///
/// The rule is the one the person asked for: click a file once and it is simply
/// selected; click that same file again and its name turns into a field you can
/// type over. It only applies to the one selected item, because a rename acts on
/// one name, and not to the second half of a double click, because that opens
/// the file. A `true` result no longer renames immediately: the app holds the
/// request past the double-click window so a fast second click can win.
fn click_starts_rename(selected: bool, selection_len: usize, double_clicked: bool) -> bool {
    selected && selection_len == 1 && !double_clicked
}

#[cfg(test)]
mod tests {
    use super::{
        breadcrumb_chain, click_starts_rename, details_body, drag_active, drag_moves,
        drive_crumb_is_accent, open_drive_exclusively, path_tail_edit_rect, take_drag, tree_node,
        tree_same, Action, TreeIcon, PATH_TAIL_W,
    };
    use crate::lang;
    use egui::Rect;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    #[cfg(windows)]
    #[test]
    fn drag_moves_within_a_drive_and_copies_across_drives() {
        let src = vec![PathBuf::from("C:\\Users\\a\\file.txt")];
        assert!(drag_moves(&src, Path::new("C:\\Other\\file.txt")), "same drive moves");
        assert!(!drag_moves(&src, Path::new("D:\\Other\\file.txt")), "other drive copies");
        // Case-insensitive drive letters.
        assert!(drag_moves(&src, Path::new("c:\\other")));
        // UNC share: same share moves, a different share copies.
        let unc = vec![PathBuf::from(r"\\server\share\a.txt")];
        assert!(drag_moves(&unc, Path::new(r"\\server\share\b")));
        assert!(!drag_moves(&unc, Path::new(r"\\server\other\b")));
    }

    #[test]
    fn drag_moves_is_false_for_an_empty_selection() {
        assert!(!drag_moves(&[], Path::new("C:\\")));
    }

    /// A rename whose name is not on screen has no field to draw. Leaving the
    /// rename "open" in that case kept the keyboard branch in `keyboard()`
    /// alive, and that branch swallows every other key - the user was left
    /// with a program where nothing responded and no way out.
    #[test]
    fn a_rename_without_a_visible_field_is_dropped_instead_of_hanging() {
        let ctx = egui::Context::default();
        let mut tab = crate::panel::Tab::new(std::env::temp_dir());
        tab.renaming = Some((PathBuf::from("C:\\a.txt"), "a.txt".into()));
        tab.rename_rect = None;
        let mut actions: Vec<Action> = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                super::rename_field(ui, &mut tab, &mut actions, 0);
            });
        });
        assert!(
            tab.renaming.is_none(),
            "a rename with no field on screen must be dropped, not left hanging"
        );
    }

    /// The rename menu works in character indices (what egui's caret uses),
    /// not byte offsets - Chinese names take three bytes per character.
    #[test]
    fn rename_menu_edits_by_character_not_by_byte() {
        assert_eq!(super::rename_byte_offsets("书格-a.txt", 0, 3), (0, 7));
        let mut buf = "书格-a.txt".to_string();
        assert_eq!(super::rename_replace(&mut buf, (0, 3), "X"), 1);
        assert_eq!(buf, "Xa.txt");
        assert_eq!(super::rename_replace(&mut buf, (1, 6), ""), 1);
        assert_eq!(buf, "X");
        assert_eq!(super::rename_paste_text("hello\r\nworld\n", false), "hello");
        assert_eq!(super::rename_paste_text("a\tb", false), "a b");
    }

    /// Explorer lets you double-click a word in the rename box, right-click
    /// and Copy. egui's TextEdit has the Ctrl+C shortcut but no context menu,
    /// so the rename field supplies one over the same text cursor state.
    #[test]
    fn rename_context_menu_copies_the_selected_word_without_committing() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let pos = egui::pos2(60.0, 22.0);
        let mut tab = crate::panel::Tab::new(std::env::temp_dir());
        tab.rename_rect = Some([20.0, 10.0, 340.0, 34.0]);
        tab.renaming = Some((
            PathBuf::from("demo.rar"),
            "LunarClock_Lite.rar".into(),
        ));
        tab.rename_focus = true;
        let mut actions: Vec<Action> = Vec::new();

        // One frame so the TextEdit has stored its state, then select the
        // word the way a double click would have ("LunarClock").
        let mut field_id = None;
        let _ = ctx.run(
            egui::RawInput { screen_rect: Some(screen), ..Default::default() },
            |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    field_id = Some(ui.id().with(("rename_field", 0)));
                    super::rename_field(ui, &mut tab, &mut actions, 0);
                });
            },
        );
        let id = field_id.expect("the rename field has a state id");
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(10),
        )));
        st.store(&ctx, id);

        let mut draw = |input: egui::RawInput| {
            ctx.run(input, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::rename_field(ui, &mut tab, &mut actions, 0);
                });
            })
        };
        // Right-click the field and let egui open the context menu.
        let _ = draw(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.2),
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        });
        let _ = draw(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.25),
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        });
        // The popup layer gets its rect on the frame it opens; the menu
        // contents are laid out on the next one.
        let opened = draw(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.28),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        });
        let texts: Vec<String> = opened
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        for (zh, en) in [
            ("撤销", "Undo"),
            ("剪切", "Cut"),
            ("复制", "Copy"),
            ("粘贴", "Paste"),
            ("删除", "Delete"),
            ("全选", "Select All"),
        ] {
            assert!(
                texts.iter().any(|t| t.contains(zh) || t.contains(en)),
                "the rename menu must show {zh}/{en}; got {texts:?}"
            );
        }

        // Another test may have switched the global language to English.
        let copy_pos = opened
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t)
                    if t.galley.job.text.contains("复制") || t.galley.job.text == "Copy" =>
                {
                    Some(t.pos)
                }
                _ => None,
            })
            .expect("Copy has a label position")
            + egui::vec2(4.0, 4.0);

        let mut copied = String::new();
        for (t, pressed) in [(0.3, true), (0.31, false)] {
            let out = draw(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(copy_pos),
                    egui::Event::PointerButton {
                        pos: copy_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
            for cmd in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = cmd {
                    copied = text.clone();
                }
            }
        }
        assert_eq!(copied, "LunarClock", "Copy must put the selected word on the clipboard");
        assert!(
            !actions.iter().any(|a| matches!(a, Action::CommitRename(..))),
            "using the text menu must not commit the rename"
        );
        assert!(tab.renaming.is_some(), "the rename stays open after Copy");
    }

    /// The editable address bar offers Explorer's text menu too: double-click
    /// a word in the path, right-click, Copy - and stay in path editing.
    #[test]
    fn inline_path_context_menu_copies_selected_text_without_ending_edit() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let rect = egui::Rect::from_min_max(egui::pos2(20.0, 10.0), egui::pos2(360.0, 34.0));
        let pos = egui::pos2(60.0, 22.0);
        let mut pane = crate::panel::Pane::new(
            PathBuf::from(r"D:\pyyhon程序\delivery"),
            &crate::panel::Options::default(),
        );
        pane.tab_mut().path_editing = true;
        pane.tab_mut().path_focus = true;
        pane.tab_mut().path_text = r"D:\图书工具集\Windows清虚\dist".into();
        let mut actions: Vec<Action> = Vec::new();
        let id = egui::Id::new(("inline_path", 0));

        let mut draw = |input: egui::RawInput| {
            ctx.run(input, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::path_field(ui, &mut pane, &mut actions, 0, rect);
                });
            })
        };
        let _ = draw(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(3),
        )));
        st.store(&ctx, id);

        for (t, pressed) in [(0.2, true), (0.25, false)] {
            let _ = draw(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
        }
        let opened = draw(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.28),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        });
        let texts: Vec<String> = opened
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        for (zh, en) in [
            ("撤销", "Undo"),
            ("剪切", "Cut"),
            ("复制", "Copy"),
            ("粘贴", "Paste"),
            ("删除", "Delete"),
            ("全选", "Select All"),
        ] {
            assert!(
                texts.iter().any(|t| t.contains(zh) || t.contains(en)),
                "the address bar text menu must show {zh}/{en}; got {texts:?}"
            );
        }
        let copy_pos = opened
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t)
                    if t.galley.job.text.contains("复制") || t.galley.job.text == "Copy" =>
                {
                    Some(t.pos)
                }
                _ => None,
            })
            .expect("Copy has a label position")
            + egui::vec2(4.0, 4.0);
        let mut copied = String::new();
        for (t, pressed) in [(0.3, true), (0.31, false)] {
            let out = draw(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(copy_pos),
                    egui::Event::PointerButton {
                        pos: copy_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
            for cmd in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = cmd {
                    copied = text.clone();
                }
            }
        }
        assert_eq!(copied, r"D:\", "Copy must keep the right-clicked selection");
        assert!(pane.tab().path_editing, "using the text menu must stay in path editing");
        assert!(
            !actions.iter().any(|a| matches!(a, Action::Navigate(..))),
            "using the text menu must not navigate"
        );
    }

    /// Right-clicking the breadcrumb / editable tail of the address bar offers
    /// Explorer's Copy address / Paste and go / Edit address menu.
    #[test]
    fn address_bar_tail_right_click_copies_the_current_path() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let rect = egui::Rect::from_min_max(egui::pos2(20.0, 10.0), egui::pos2(360.0, 34.0));
        let pos = egui::pos2(325.0, 30.0);
        let here = PathBuf::from(r"D:\pyyhon程序\delivery");
        let mut pane = crate::panel::Pane::new(here.clone(), &crate::panel::Options::default());
        let mut actions: Vec<Action> = Vec::new();
        let mut draw = |input: egui::RawInput| {
            ctx.run(input, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::path_field(ui, &mut pane, &mut actions, 0, rect);
                });
            })
        };
        for (t, pressed) in [(0.2, true), (0.25, false)] {
            let _ = draw(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
        }
        let opened = draw(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.28),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        });
        let texts: Vec<String> = opened
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        for (zh, en) in [
            ("复制地址", "Copy address"),
            ("粘贴并转到", "Paste and go"),
            ("编辑地址", "Edit address"),
        ] {
            assert!(
                texts.iter().any(|t| t.contains(zh) || t.contains(en)),
                "the address bar menu must show {zh}/{en}; got {texts:?}"
            );
        }
        let copy_pos = opened
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t)
                    if t.galley.job.text.contains("复制地址")
                        || t.galley.job.text.contains("Copy address") =>
                {
                    Some(t.pos)
                }
                _ => None,
            })
            .expect("Copy address has a label position")
            + egui::vec2(4.0, 4.0);
        let mut copied = String::new();
        for (t, pressed) in [(0.3, true), (0.31, false)] {
            let out = draw(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(copy_pos),
                    egui::Event::PointerButton {
                        pos: copy_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
            for cmd in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = cmd {
                    copied = text.clone();
                }
            }
        }
        assert_eq!(copied, crate::model::pretty_path(&here));
    }

    /// Clicking a file has to take the keyboard back from the filter box,
    /// the way Explorer's list does.
    #[test]
    fn clicking_a_file_gives_the_keyboard_back_from_the_filter_box() {
        let ctx = egui::Context::default();
        let filter = egui::Id::new(("filter", 0));
        ctx.memory_mut(|m| m.request_focus(filter));
        assert_eq!(ctx.memory(|m| m.focused()), Some(filter));
        super::release_text_focus(&ctx);
        assert!(
            ctx.memory(|m| m.focused()).is_none(),
            "the filter box must let go of the keyboard once a file is clicked"
        );
    }

    #[test]
    fn drive_crumb_stays_neutral_in_every_theme() {
        // The XP/Luna theme is gone. Every current theme uses a neutral
        // drive crumb so the breadcrumb never turns bright blue.
        for theme in crate::theme::Theme::ALL {
            assert!(
                !drive_crumb_is_accent(theme),
                "theme {theme:?} must keep a neutral drive crumb"
            );
        }
    }

    /// Render the real row menu and click at every y with a *fresh* context
    /// each time, so an opened submenu from one probe cannot leak into the
    /// next. Collect which Actions actually fire. This pinpoints buttons that
    /// exist in code but never respond to a real click (id collision, clipped
    /// rect, a widget painted over them, ...).
    #[test]
    fn probe_row_menu_delete_permanent_is_clickable() {
        use crate::model::SortKey;
        let path = PathBuf::from("C:\\tmp\\note.txt");
        let mut fired: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut perma_y: Vec<f32> = Vec::new();
        for y in (4..1400).step_by(2) {
            let ctx = egui::Context::default();
            let screen =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 1500.0));
            let pos = egui::pos2(40.0, y as f32);
            let mut actions: Vec<Action> = Vec::new();
            // warm-up frame so widgets settle / ids register
            let input0 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                events: vec![egui::Event::PointerMoved(pos)],
                ..Default::default()
            };
            let _ = ctx.run(input0, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, false, SortKey::Name);
                });
            });
            // frame 1: move + press
            let input1 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.01),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input1, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, false, SortKey::Name);
                });
            });
            // frame 2: keep pointer over the button, then release
            let input2 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.02),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input2, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, false, SortKey::Name);
                });
            });
            for a in actions {
                let s = format!("{a:?}");
                let name = s.split(['(', '{']).next().unwrap_or(&s).trim().to_string();
                if name == "DeletePermanent" {
                    perma_y.push(y as f32);
                }
                fired.insert(name);
            }
        }
        assert!(
            !perma_y.is_empty(),
            "永久删除按钮在真实渲染下点击无任何 Action；能触发的按钮={fired:?}"
        );
    }

    /// "永久删除" in the row menu has to act on the whole selection, exactly
    /// like "删除" next to it. Taking only the row that was clicked made a
    /// multi-selection look like the command had done nothing at all.
    #[test]
    fn the_context_menu_permanent_delete_covers_the_whole_selection() {
        use crate::model::SortKey;
        let path = PathBuf::from("C:\\tmp\\note.txt");
        let mut payload: Option<Vec<PathBuf>> = None;
        for y in (4..1400).step_by(2) {
            let ctx = egui::Context::default();
            let screen =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 1500.0));
            let pos = egui::pos2(40.0, y as f32);
            let mut actions: Vec<Action> = Vec::new();
            let input0 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                events: vec![egui::Event::PointerMoved(pos)],
                ..Default::default()
            };
            let _ = ctx.run(input0, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, true, SortKey::Name);
                });
            });
            let input1 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.01),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input1, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, true, SortKey::Name);
                });
            });
            let input2 = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.02),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input2, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    super::row_menu(ui, &mut actions, 0, &path, false, true, SortKey::Name);
                });
            });
            for a in actions {
                if let Action::DeletePermanent(items) = a {
                    payload = Some(items);
                }
            }
            if payload.is_some() {
                break;
            }
        }
        let items = payload.expect("永久删除按钮在真实渲染下点击无任何 Action");
        assert!(
            items.is_empty(),
            "永久删除必须作用于整个选中集，而不是只有右键的那一行: {items:?}"
        );
    }

    /// Render the real row menu and click at every y, each time in a fresh
    /// context, returning every Action that fires. Stops early once `stop`
    /// accepts an action (the exe menu also has to ask the registry for
    /// "Open with", so scanning all the way down would be slow).
    fn fire_row_menu_actions(
        path: &str,
        is_dir: bool,
        multi: bool,
        stop: &dyn Fn(&Action) -> bool,
    ) -> Vec<Action> {
        use crate::model::SortKey;
        let path = PathBuf::from(path);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 1500.0));
        let mut fired = Vec::new();
        for y in (4..1400).step_by(4) {
            let ctx = egui::Context::default();
            let pos = egui::pos2(40.0, y as f32);
            let mut actions: Vec<Action> = Vec::new();
            let mut frame = |events: Vec<egui::Event>, time: f64| {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(input, |c| {
                    egui::CentralPanel::default().show(c, |ui| {
                        super::row_menu(ui, &mut actions, 0, &path, is_dir, multi, SortKey::Name);
                    });
                });
            };
            frame(vec![egui::Event::PointerMoved(pos)], 0.0);
            frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                0.01,
            );
            frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                0.02,
            );
            for a in actions {
                let hit = stop(&a);
                fired.push(a);
                if hit {
                    return fired;
                }
            }
        }
        fired
    }

    #[test]
    fn run_as_administrator_is_offered_for_executables_only() {
        for name in [
            "setup.exe",
            "SETUP.EXE",
            "old.com",
            "build.bat",
            "run.cmd",
            "app.msi",
        ] {
            assert!(super::can_run_as_admin(Path::new(name)), "{name}");
        }
        for name in [
            "note.txt",
            "archive.zip",
            "Makefile",
            "script.ps1",
            "photo.exe.jpg",
        ] {
            assert!(!super::can_run_as_admin(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_row_menu_runs_an_executable_as_administrator() {
        // The real rendered menu must offer the entry for an exe...
        let fired = fire_row_menu_actions(r"C:\tmp\setup.exe", false, false, &|a| {
            matches!(a, Action::RunAsAdmin(_))
        });
        let hit = fired
            .iter()
            .find(|a| matches!(a, Action::RunAsAdmin(_)))
            .expect("exe 行的右键菜单没有可点击的「以管理员身份运行」");
        assert!(
            matches!(hit, Action::RunAsAdmin(p) if p == Path::new(r"C:\tmp\setup.exe")),
            "unexpected target: {hit:?}"
        );
        // ...and must not offer it for a plain text file.
        let txt = fire_row_menu_actions(r"C:\tmp\note.txt", false, false, &|_| false);
        assert!(
            !txt.iter().any(|a| matches!(a, Action::RunAsAdmin(_))),
            "txt 文件不该出现「以管理员身份运行」"
        );
    }

    #[test]
    fn this_pc_breadcrumb_has_exactly_one_crumb() {
        // Clicking "此电脑" in the tree used to render three identical crumbs
        // ("此电脑 › 此电脑 › 此电脑") and two stray arrows.
        let chain = breadcrumb_chain(Path::new(crate::model::THIS_PC));
        assert_eq!(chain.len(), 1, "chain: {chain:?}");
        assert_eq!(chain[0].0, lang::bi("此电脑", "This PC"));
    }

    #[cfg(windows)]
    #[test]
    fn breadcrumb_chain_is_this_pc_then_drive_then_folders() {
        // A normal path starts at This PC, then the drive, then each folder,
        // with no repeated segment and no empty middle crumb.
        let path = PathBuf::from("C:\\Users\\someone\\Documents");
        let chain = breadcrumb_chain(&path);
        let labels: Vec<&str> = chain.iter().map(|(l, _)| l.as_str()).collect();
        let pc = lang::bi("此电脑", "This PC");
        assert_eq!(labels[0], &pc[..]);
        assert!(labels.contains(&"C:"), "drive crumb missing: {labels:?}");
        assert_eq!(labels.last(), Some(&"Documents"));
        assert_eq!(labels.len(), 5, "unexpected chain: {labels:?}");
        // No segment repeats.
        for (i, a) in labels.iter().enumerate() {
            for b in labels.iter().skip(i + 1) {
                assert_ne!(a, b, "duplicate crumb {a} in {labels:?}");
            }
        }
    }

    #[test]
    fn address_bar_tail_stays_clickable_on_long_paths() {
        // The click-to-edit strip used to collapse to width 0 when a long
        // breadcrumb chain pushed the dropdown to the right edge, so the
        // address bar could not be edited/copied. It must always keep its
        // reserved width, however far right the last crumb lands.
        let inner = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(600.0, 24.0));
        let right_start = inner.right() - 24.0;

        // Short path: dropdown sits near the left, tail is wide.
        let short = path_tail_edit_rect(inner, 80.0, right_start);
        assert!(short.width() >= PATH_TAIL_W, "short tail: {short:?}");

        // Long path: dropdown pushed hard against the right edge.
        let long = path_tail_edit_rect(inner, right_start - 2.0, right_start);
        assert!(
            long.width() >= PATH_TAIL_W - 0.001,
            "long path collapsed the click-to-edit tail: {long:?}"
        );
        assert!(
            (long.width() - PATH_TAIL_W).abs() < 0.001,
            "tail should be exactly the reserved width when crumbs fill the bar: {long:?}"
        );
        assert_eq!(long.right(), right_start, "tail must reach the bar's right edge");
    }

    #[test]
    fn opening_one_drive_folds_all_the_others() {
        let drives: Vec<PathBuf> = crate::drives::drives()
            .into_iter()
            .map(|d| d.root)
            .collect();
        if drives.len() < 2 {
            return; // only one disk on this machine: nothing to fold
        }
        let keep = &drives[0];
        let other = &drives[1];

        let mut open: HashSet<PathBuf> = HashSet::new();
        open.insert(keep.clone());
        open.insert(keep.join("some-folder"));
        open.insert(other.clone());
        open.insert(other.join("another-folder"));
        open.insert(PathBuf::from(crate::model::THIS_PC));

        open_drive_exclusively(&mut open, keep);

        // The clicked drive and its own expanded folder stay open.
        assert!(open.iter().any(|p| tree_same(p, keep)));
        assert!(open.iter().any(|p| tree_same(p, &keep.join("some-folder"))));
        // Every other drive and everything under it is folded.
        assert!(!open.iter().any(|p| tree_on_local(p, other)));
        // This PC stays expanded so the drive list remains visible.
        assert!(open.iter().any(|p| tree_same(p, std::path::Path::new(crate::model::THIS_PC))));
    }

    fn tree_on_local(path: &PathBuf, root: &PathBuf) -> bool {
        super::tree_on_path(path, root)
    }

    #[test]
    fn tree_path_tracing_matches_ancestors_not_siblings() {
        // The whole ancestor chain is highlighted, and component boundaries
        // are respected so "UsersX" is never treated as under "Users".
        let c = Path::new("C:");
        let current = c.join("Users").join("anan").join("Documents").join("work");
        assert!(super::tree_on_path(&current, c));
        assert!(super::tree_on_path(&current, &c.join("Users")));
        assert!(super::tree_on_path(&current, &c.join("Users").join("anan").join("Documents")));
        assert!(super::tree_on_path(&current, &current)); // the leaf itself
        assert!(!super::tree_on_path(&current, &c.join("Users").join("anon")));
        assert!(!super::tree_on_path(&current, &Path::new("D:").join("Users")));
        // A trailing separator is normalised away; case is only ignored on
        // Windows (Unix paths are case-sensitive).
        #[cfg(unix)]
        assert!(super::tree_on_path(
            &c.join("Users").join("anan").join(""),
            &c.join("Users")
        ));
        #[cfg(windows)]
        assert!(super::tree_on_path(
            &c.join("Users").join("anan").join(""),
            &c.join("users")
        ));
        #[cfg(windows)]
        assert!(super::tree_on_path(
            &c.join("Users").join("anan").join(""),
            &Path::new("c:").join("users")
        ));
    }

    #[test]
    fn dragging_with_the_left_button_selects_several_rows() {
        use crate::panel::{Options, Tab};
        use std::collections::HashMap;

        let dir = std::env::temp_dir().join(format!(
            "directoryfile-marquee-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt", "g.txt", "h.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let mut tab = Tab::new(dir.clone());
        tab.reload(&Options::default());
        let mut actions: Vec<Action> = Vec::new();
        let sizes = HashMap::new();

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut frame = |events: Vec<egui::Event>, tab: &mut Tab, actions: &mut Vec<Action>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let ctx = ui.ctx().clone();
                    details_body(ui, &ctx, tab, &sizes, actions, true, 0, false, &std::collections::HashSet::new(), true);
                });
            });
        };

        // Start in the blank area below the eight rows. Starting on a row is
        // a file drag now (Explorer semantics); the rubber band begins from
        // empty space and sweeps upward across several rows.
        let press = egui::pos2(120.0, 300.0);
        let release = egui::pos2(120.0, 60.0);
        frame(
            vec![
                egui::Event::PointerMoved(press),
                egui::Event::PointerButton {
                    pos: press,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            &mut tab,
            &mut actions,
        );
        frame(
            vec![egui::Event::PointerMoved(release)],
            &mut tab,
            &mut actions,
        );
        frame(
            vec![egui::Event::PointerButton {
                pos: release,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
            &mut tab,
            &mut actions,
        );
        assert!(
            tab.selected.len() >= 2,
            "drag selected {} rows",
            tab.selected.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dragging_a_file_row_starts_a_file_drag_not_a_marquee() {
        use crate::panel::{Options, Tab};
        use std::collections::HashMap;

        let dir = std::env::temp_dir().join(format!(
            "directoryfile-filedrag-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let mut tab = Tab::new(dir.clone());
        tab.reload(&Options::default());
        let mut actions: Vec<Action> = Vec::new();
        let sizes = HashMap::new();
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let ctx = ui.ctx().clone();
                    details_body(
                        ui, &ctx, &mut tab, &sizes, &mut actions, true, 0, false,
                        &std::collections::HashSet::new(), true,
                    );
                });
            });
        };
        // Row 0 sits just below the 25 px header; press on its label area.
        let press = egui::pos2(160.0, 36.0);
        let moved = egui::pos2(160.0, 60.0);
        frame(vec![
            egui::Event::PointerMoved(press),
            egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ]);
        frame(vec![egui::Event::PointerMoved(moved)]);
        assert!(
            drag_active(&ctx),
            "a drag over a file row must be a file drag"
        );
        assert!(actions.is_empty(), "a file drag must not emit any click action");
        let paths = take_drag(&ctx).unwrap();
        assert_eq!(paths.len(), 1);
        assert!(paths[0].ends_with("a.txt"));
        // Releasing selects only the dragged row; no marquee selection grew.
        assert_eq!(tab.selected.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_click_on_the_selected_file_starts_renaming() {
        assert!(click_starts_rename(true, 1, false));
    }

    #[test]
    fn a_first_click_a_double_click_or_a_multi_selection_just_selects_or_opens() {
        // Nothing is selected yet: the click may only select.
        assert!(!click_starts_rename(false, 0, false));
        // The second half of a double click opens the file instead.
        assert!(!click_starts_rename(true, 1, true));
        // Several files are selected: a rename acts on one name, so it waits.
        assert!(!click_starts_rename(true, 3, false));
    }

    #[test]
    fn a_slow_second_click_queues_a_rename_but_a_double_click_does_not() {
        // A `true` result is only a *request* now: the app holds it until the
        // double-click window has passed. The important part is that the
        // second half of a fast double click queues nothing at all.
        assert!(click_starts_rename(true, 1, false), "slow second click queues a rename");
        assert!(!click_starts_rename(true, 1, true), "double click must not queue one");
        assert!(!click_starts_rename(true, 3, true), "nor a double click on a multi-selection");
    }

    #[test]
    fn double_clicking_a_tree_folder_reveals_the_directories_below_it() {
        use std::collections::HashSet;

        let dir = std::env::temp_dir().join(format!(
            "directoryfile-tree-double-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("child")).unwrap();

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 200.0));
        let pos = egui::pos2(120.0, 10.0);
        let mut open: HashSet<PathBuf> = HashSet::new();
        let mut actions: Vec<Action> = Vec::new();
        let mut revealed = false;
        let mut salt_value = 0usize;
        let mut salt = || {
            let n = salt_value;
            salt_value += 1;
            n
        };

        let mut frame = |t: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    tree_node(
                        ui,
                        &dir,
                        "folder".into(),
                        0,
                        &mut open,
                        &dir,
                        0,
                        &mut actions,
                        None,
                        &mut revealed,
                        TreeIcon::Folder,
                        false,
                        &mut salt,
                        &[],
                        &[],
                    );
                });
            });
        };
        let down = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let up = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        frame(0.0, vec![egui::Event::PointerMoved(pos), down.clone()]);
        frame(0.03, vec![up.clone()]);
        frame(0.10, vec![egui::Event::PointerMoved(pos), down]);
        frame(0.13, vec![up]);

        assert!(
            open.iter().any(|p| tree_same(p, &dir)),
            "double click must leave the folder expanded: {open:?}"
        );
        assert!(
            actions.iter().any(|a| matches!(a, Action::Navigate(0, p) if tree_same(p, &dir))),
            "double click must open the folder in the file pane: {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clicking_a_drive_row_folds_the_other_drives() {
        let drives: Vec<PathBuf> = crate::drives::drives()
            .into_iter()
            .map(|d| d.root)
            .collect();
        if drives.len() < 2 {
            return;
        }
        let clicked = drives[0].clone();
        let other = drives[1].clone();

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 200.0));
        // Click the label area, away from the chevron at the left edge.
        let pos = egui::pos2(150.0, 10.0);
        let mut open: HashSet<PathBuf> = HashSet::new();
        // Both drives are expanded before the click.
        open.insert(other.clone());
        open.insert(other.join("a-subfolder"));
        let mut actions: Vec<Action> = Vec::new();
        let mut revealed = false;
        let mut salt_value = 0usize;
        let mut salt = || {
            let n = salt_value;
            salt_value += 1;
            n
        };

        let mut frame = |t: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    tree_node(
                        ui,
                        &clicked,
                        "Local Disk (C:)".into(),
                        0,
                        &mut open,
                        &clicked,
                        0,
                        &mut actions,
                        None,
                        &mut revealed,
                        TreeIcon::Drive,
                        false,
                        &mut salt,
                        &[],
                        &[],
                    );
                });
            });
        };
        let down = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let up = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        frame(0.0, vec![egui::Event::PointerMoved(pos)]);
        frame(0.03, vec![down]);
        frame(0.06, vec![up]);

        assert!(
            open.iter().any(|p| tree_same(p, &clicked)),
            "clicked drive must be expanded: {open:?}"
        );
        assert!(
            !open.iter().any(|p| tree_on_local(p, &other)),
            "other drive and its subfolders must be folded: {open:?}"
        );
        assert!(
            actions.iter().any(|a| matches!(a, Action::Navigate(0, p) if tree_same(p, &clicked))),
            "single click must also open the drive in the pane: {actions:?}"
        );
    }

    #[test]
    fn open_with_is_hidden_for_every_recognised_archive() {
        for name in [
            "a.zip", "a.jar", "a.rar", "a.7z", "a.tar", "a.tgz", "a.tar.gz",
            "a.gz", "a.bz2", "a.xz", "a.iso",
        ] {
            assert!(
                !super::open_with_applicable(Path::new(name), false),
                "Open with must be hidden for {name}"
            );
        }
        assert!(super::open_with_applicable(Path::new("notes.txt"), false));
        assert!(!super::open_with_applicable(Path::new("folder"), true));
    }

    #[test]
    fn compress_to_zip_is_hidden_for_a_single_archive() {
        for name in ["a.zip", "a.7z", "a.rar", "a.tar.gz", "a.iso"] {
            assert!(
                !super::compress_applicable(Path::new(name), false),
                "do not re-compress {name}"
            );
        }
        assert!(super::compress_applicable(Path::new("notes.txt"), false));
        assert!(super::compress_applicable(Path::new("folder"), false));
        // A multi-selection may still contain ordinary files to pack.
        assert!(super::compress_applicable(Path::new("a.zip"), true));
    }

    #[test]
    fn shell_menu_uses_the_whole_selection_only_for_a_selected_row() {
        let dir = std::env::temp_dir().join(format!("df-menu-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let c = dir.join("c.txt");
        for p in [&a, &b] {
            let _ = std::fs::write(p, b"");
        }
        let mut tab = crate::panel::Tab::new(dir.clone());
        tab.selected.insert(a.clone());
        tab.selected.insert(b.clone());
        assert_eq!(super::shell_menu_paths(&tab, &a).len(), 2);
        assert_eq!(super::shell_menu_paths(&tab, &c), vec![c]);
        // A path that vanished after the move must not kill the whole menu.
        let _ = std::fs::remove_file(&b);
        assert_eq!(super::shell_menu_paths(&tab, &a), vec![a.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A right-click menu must not make egui believe that the user is typing.
    ///
    /// `Context::wants_keyboard_input` is `memory.focused().is_some()`, so any
    /// widget holding the keyboard makes it true. If that were used as "the
    /// user is typing in a text field", every shortcut (Delete, F2, Ctrl+C,
    /// the arrow keys) would be swallowed the moment a menu was open.
    #[test]
    fn an_open_context_menu_does_not_count_as_typing() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0));
        let mut menu_open = false;
        let mut claims_keyboard_while_open = false;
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
            if ctx.is_context_menu_open() {
                menu_open = true;
                claims_keyboard_while_open |= ctx.wants_keyboard_input();
            }
        }
        assert!(menu_open, "the right-click menu should have opened");
        assert!(
            !claims_keyboard_while_open,
            "an open context menu must not make egui claim keyboard input"
        );
    }

    #[test]
    fn native_menu_adds_our_dual_pane_and_archive_commands() {
        fn ids(extras: &[crate::shell_menu::MenuExtra]) -> Vec<u32> {
            let mut out: Vec<u32> = extras.iter().map(|e| e.id).collect();
            for e in extras {
                out.extend(e.children.iter().map(|(id, _)| *id));
            }
            out
        }
        let txt = super::native_menu_extras(Path::new("a.txt"), false, false);
        assert!(ids(&txt).contains(&super::NATIVE_COPY_OTHER));
        assert!(ids(&txt).contains(&super::NATIVE_COMPRESS));
        assert!(ids(&txt).contains(&super::NATIVE_OPEN_WITH_OTHER));
        let zip = super::native_menu_extras(Path::new("a.zip"), false, false);
        assert!(ids(&zip).contains(&super::NATIVE_EXTRACT_HERE));
        assert!(!ids(&zip).contains(&super::NATIVE_COMPRESS));
        assert!(!ids(&zip).contains(&super::NATIVE_OPEN_WITH_OTHER));
        assert!(matches!(
            super::native_menu_action(super::NATIVE_OPEN_NEW_TAB, 1, Path::new("a.txt")),
            Some(Action::OpenNewTab(1, p)) if p == Path::new("a.txt")
        ));
        assert!(matches!(
            super::native_menu_action(super::NATIVE_OPEN_WITH_OTHER, 0, Path::new("a.txt")),
            Some(Action::OpenWithDialog(p)) if p == Path::new("a.txt")
        ));
    }

    #[test]
    fn every_top_toolbar_button_has_a_leading_icon() {
        let prev = lang::cur();
        lang::set(lang::Lang::Zh);
        for b in crate::toolbar_config::BUTTONS {
            assert!(
                super::toolbar_icon(b.zh).is_some(),
                "missing Chinese icon for {}",
                b.zh
            );
        }
        assert!(super::toolbar_icon("自定义…").is_some());
        lang::set(lang::Lang::En);
        for b in crate::toolbar_config::BUTTONS {
            assert!(
                super::toolbar_icon(b.en).is_some(),
                "missing English icon for {}",
                b.en
            );
        }
        assert!(super::toolbar_icon("Customize...").is_some());
        lang::set(prev);
    }

    #[test]
    fn pane_selection_icons_match_direction_and_kind() {
        let prev = lang::cur();
        lang::set(lang::Lang::Zh);
        assert_eq!(super::toolbar_icon("左全选"), Some(super::Icon::SelectLeft));
        assert_eq!(super::toolbar_icon("右全选"), Some(super::Icon::SelectRight));
        assert_eq!(super::toolbar_icon("左反选"), Some(super::Icon::InvertLeft));
        assert_eq!(super::toolbar_icon("右反选"), Some(super::Icon::InvertRight));
        lang::set(lang::Lang::En);
        assert_eq!(super::toolbar_icon("Select left"), Some(super::Icon::SelectLeft));
        assert_eq!(super::toolbar_icon("Select right"), Some(super::Icon::SelectRight));
        assert_eq!(super::toolbar_icon("Invert left"), Some(super::Icon::InvertLeft));
        assert_eq!(super::toolbar_icon("Invert right"), Some(super::Icon::InvertRight));
        lang::set(prev);
    }

    #[test]
    fn directional_new_folder_icons_not_generic_new_folder() {
        let prev = lang::cur();
        lang::set(lang::Lang::Zh);
        assert_eq!(super::toolbar_icon("左新建"), Some(super::Icon::NewFolderLeft));
        assert_eq!(super::toolbar_icon("右新建"), Some(super::Icon::NewFolderRight));
        assert_eq!(super::toolbar_icon("左新建文件夹"), Some(super::Icon::NewFolderLeft));
        assert_eq!(super::toolbar_icon("右新建文件夹"), Some(super::Icon::NewFolderRight));
        lang::set(lang::Lang::En);
        assert_eq!(super::toolbar_icon("Left new folder"), Some(super::Icon::NewFolderLeft));
        assert_eq!(super::toolbar_icon("Right new folder"), Some(super::Icon::NewFolderRight));
        assert_eq!(super::toolbar_icon("New folder in left pane"), Some(super::Icon::NewFolderLeft));
        assert_eq!(super::toolbar_icon("New folder in right pane"), Some(super::Icon::NewFolderRight));
        assert_eq!(super::toolbar_icon("New folder"), Some(super::Icon::NewFolder));
        lang::set(prev);
    }

    #[test]
    fn status_strip_is_anchored_to_each_panes_bottom_edge() {
        let left = egui::Rect::from_min_size(egui::pos2(380.0, 60.0), egui::vec2(746.0, 900.0));
        let right = egui::Rect::from_min_size(egui::pos2(1174.0, 60.0), egui::vec2(746.0, 900.0));
        let ls = super::pane_status_rect(left, 22.0);
        let rs = super::pane_status_rect(right, 22.0);
        assert_eq!(ls.bottom(), left.bottom());
        assert_eq!(rs.bottom(), right.bottom());
        assert_eq!(ls.height(), 22.0);
        assert_eq!(rs.height(), 22.0);
        assert_eq!(ls.top(), rs.top(), "both panes align regardless of body content");
    }

    /// Render the real "New" submenu body and click at every y with a fresh
    /// context, verifying every advertised template actually fires an Action.
    #[test]
    fn new_submenu_exposes_and_clicks_every_common_file_template() {
        let mut fired: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for y in (4..320).step_by(2) {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
            let pos = egui::pos2(30.0, y as f32);
            let mut actions: Vec<Action> = Vec::new();
            for (t, pressed, moved) in [(0.0, false, true), (0.01, true, true), (0.02, false, true)] {
                let mut events = Vec::new();
                if moved {
                    events.push(egui::Event::PointerMoved(pos));
                }
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(input, |c| {
                    egui::CentralPanel::default().show(c, |ui| {
                        super::new_file_submenu(ui, &mut actions);
                    });
                });
            }
            for a in actions {
                if let Action::NewFile { kind, .. } = a {
                    fired.insert(kind.extension().to_string());
                }
            }
        }
        let expected: std::collections::BTreeSet<String> = crate::new_file::MENU_ITEMS
            .iter()
            .map(|(_, _, k)| k.extension().to_string())
            .collect();
        assert_eq!(fired, expected, "every New submenu item must be clickable");
    }

    /// The navigation pane used to be the only part of the window without a
    /// right-click menu. Right-clicking a folder node opens it, and must not
    /// navigate the pane (that is what the left button is for).
    #[test]
    fn tree_node_right_click_opens_the_navigation_menu() {
        use std::collections::HashSet;
        let dir = std::env::temp_dir().join(format!(
            "directoryfile-tree-rightclick-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("child")).unwrap();

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 300.0));
        let pos = egui::pos2(120.0, 10.0);
        let mut open: HashSet<PathBuf> = HashSet::new();
        let mut actions: Vec<Action> = Vec::new();
        let mut revealed = false;
        let mut salt_value = 0usize;
        let mut salt = || {
            let n = salt_value;
            salt_value += 1;
            n
        };
        let mut menu_open = false;
        for step in 0..5u32 {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if step == 1 || step == 2 {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: step == 1,
                    modifiers: Default::default(),
                });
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
                        tree_node(
                            ui, &dir, "folder".into(), 0, &mut open, &dir, 0, &mut actions,
                            None, &mut revealed, TreeIcon::Folder, false, &mut salt, &[], &[],
                        );
                    });
                },
            );
            if ctx.is_context_menu_open() {
                menu_open = true;
            }
        }
        assert!(menu_open, "right-clicking a tree node should open its menu");
        assert!(
            !actions.iter().any(|a| matches!(a, Action::Navigate(..))),
            "a right-click must not navigate the pane: {actions:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Render the navigation-pane menu and click at every y in a fresh
    /// context, collecting every Action that fires. Mirrors
    /// `fire_row_menu_actions` so the menu is tested as egui really draws it.
    fn fire_tree_menu_actions(
        path: &Path,
        flags: super::TreeMenuFlags,
        bookmarks: &[PathBuf],
    ) -> Vec<Action> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 1200.0));
        let mut fired = Vec::new();
        for y in (4..1000).step_by(4) {
            let ctx = egui::Context::default();
            let pos = egui::pos2(40.0, y as f32);
            let mut actions: Vec<Action> = Vec::new();
            let mut frame = |events: Vec<egui::Event>, time: f64| {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(input, |c| {
                    egui::CentralPanel::default().show(c, |ui| {
                        super::tree_menu(ui, &mut actions, 0, path, flags, bookmarks);
                    });
                });
            };
            frame(vec![egui::Event::PointerMoved(pos)], 0.0);
            frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                0.01,
            );
            frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                0.02,
            );
            fired.extend(actions);
        }
        fired
    }

    #[test]
    fn tree_menu_commands_carry_the_right_clicked_folder() {
        let dir = std::env::temp_dir();
        let flags = super::TreeMenuFlags {
            is_open: true,
            expandable: true,
            real_folder: true,
            from_quick_access: true,
            ..Default::default()
        };
        let fired = fire_tree_menu_actions(&dir, flags, &[]);
        let names: Vec<String> = fired
            .iter()
            .map(|a| {
                let s = format!("{a:?}");
                s.split(['(', '{']).next().unwrap_or(&s).trim().to_string()
            })
            .collect();
        for want in [
            "Navigate",
            "OpenNewTab",
            "ToggleTreeNode",
            "NewFolderDialog",
            "ToggleBookmarkPath",
            "ForgetQuickAccess",
            "CopyPath",
            "RenameDialog",
            "DeleteDialog",
            "DeletePermanent",
            "Properties",
            "Compress",
            "ShellOpen",
        ] {
            assert!(names.iter().any(|n| n == want), "missing {want}: {names:?}");
        }
        // The tree has no selection of its own: every file operation must
        // carry the clicked folder, never an empty "use the selection" list.
        for a in &fired {
            match a {
                Action::DeleteDialog(items)
                | Action::DeletePermanent(items)
                | Action::RenameDialog(items)
                | Action::Properties(items)
                | Action::Compress(items)
                | Action::CopyPath(items) => {
                    assert_eq!(items, &vec![dir.clone()], "wrong target: {a:?}");
                }
                Action::NewFolderDialog(p)
                | Action::ToggleBookmarkPath(p)
                | Action::ForgetQuickAccess(p)
                | Action::ShellOpen(p)
                | Action::ToggleTreeNode(p) => assert_eq!(p, &dir, "wrong target: {a:?}"),
                Action::Navigate(0, p) | Action::OpenNewTab(0, p) => {
                    assert_eq!(p, &dir, "wrong target: {a:?}")
                }
                _ => {}
            }
        }
    }

    #[test]
    fn tree_menu_on_virtual_nodes_offers_no_file_operations() {
        let virtual_path = PathBuf::from(crate::model::THIS_PC);
        let flags = super::TreeMenuFlags {
            expandable: true,
            ..Default::default()
        };
        let fired = fire_tree_menu_actions(&virtual_path, flags, &[]);
        assert!(
            fired.iter().any(|a| matches!(a, Action::ToggleTreeNode(p) if p == &virtual_path)),
            "a virtual root should still be expandable: {fired:?}"
        );
        for a in &fired {
            assert!(
                !matches!(
                    a,
                    Action::DeleteDialog(_)
                        | Action::DeletePermanent(_)
                        | Action::RenameDialog(_)
                        | Action::Compress(_)
                        | Action::Properties(_)
                ),
                "a virtual root must not get file operations: {a:?}"
            );
        }
        let recycle = PathBuf::from(crate::model::RECYCLE_BIN);
        let flags = super::TreeMenuFlags {
            is_recycle: true,
            ..Default::default()
        };
        let fired = fire_tree_menu_actions(&recycle, flags, &[]);
        assert!(
            fired.iter().any(|a| matches!(a, Action::OpenRecycle)),
            "the Recycle Bin node should open the bin: {fired:?}"
        );
        assert!(
            !fired.iter().any(|a| matches!(a, Action::DeleteDialog(_) | Action::RenameDialog(_))),
            "the Recycle Bin node is not a folder: {fired:?}"
        );
    }
}

