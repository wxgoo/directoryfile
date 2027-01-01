//! WizTree-inspired disk space analysis window: Treemap, folder tree,
//! largest files, extension breakdown, duplicate detection and CSV export.
//!
//! Uses the same `ToolWindow` / `ToolOutput` plumbing as Fast Search, so
//! delete / open / properties / copy path / reveal all go through the main
//! application's existing, confirmed file operations.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

use crate::disk_usage::{
    self, DuplicateGroup, DuplicateMode, ExprFilter, ScanEvent, ScanHandle, ScanOptions,
    SortKey, UsageSnapshot,
};
use crate::lang::bi;
use crate::model::{format_size_auto, pretty_path};
use crate::tools::{constrain_window, dialog_size, ToolOutput};
use crate::ui::{cr, ACCENT, ROW_ALT, TEXT, TEXT_DIM};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Treemap,
    Folders,
    TopFiles,
    Types,
    Duplicates,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Treemap => "树状图",
            Self::Folders => "文件夹",
            Self::TopFiles => "大文件",
            Self::Types => "文件类型",
            Self::Duplicates => "重复文件",
        }
    }

    fn en_label(self) -> &'static str {
        match self {
            Self::Treemap => "Treemap",
            Self::Folders => "Folders",
            Self::TopFiles => "Largest files",
            Self::Types => "File types",
            Self::Duplicates => "Duplicates",
        }
    }

    const ALL: [Self; 5] = [
        Self::Treemap,
        Self::Folders,
        Self::TopFiles,
        Self::Types,
        Self::Duplicates,
    ];
}

/// One laid-out rectangle of a squarified treemap.
#[derive(Clone, Debug, PartialEq)]
pub struct TreemapRect {
    pub id: usize,
    pub rect: Rect,
}

fn row_rect(r: Rect, h: f32) -> Rect {
    Rect::from_min_size(r.min, Vec2::new(r.width(), h))
}

/// Split a row into fixed fractional columns so headers and cells line up.
fn column_rects(r: Rect, fracs: &[f32]) -> Vec<Rect> {
    let mut out = Vec::with_capacity(fracs.len());
    let mut x = r.left();
    for &f in fracs {
        let w = r.width() * f;
        out.push(Rect::from_min_max(
            egui::pos2(x, r.top()),
            egui::pos2(x + w, r.bottom()),
        ));
        x += w;
    }
    out
}

fn fmt_mtime(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn worst_aspect(row: &[(usize, f64)], side: f64) -> f64 {
    let sum: f64 = row.iter().map(|(_, v)| v).sum();
    let max = row.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max);
    let min = row.iter().map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
    if sum <= 0.0 || min <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = side * side;
    let sum2 = sum * sum;
    (s2 * max / sum2).max(sum2 / (s2 * min))
}

fn layout_row(row: &[(usize, f64)], rem: &mut Rect, out: &mut Vec<TreemapRect>) {
    let sum: f64 = row.iter().map(|(_, v)| v).sum();
    if sum <= 0.0 || rem.width() <= 0.0 || rem.height() <= 0.0 {
        return;
    }
    // `v` is in pixel-area units here. A row fills the *short* side of `rem`
    // and its thickness runs along the long side.
    let horizontal = rem.width() < rem.height();
    let short = rem.width().min(rem.height()) as f64;
    let thickness = (sum / short) as f32;
    let mut x = rem.left();
    let mut y = rem.top();
    for &(id, v) in row {
        let frac = (v / sum) as f32;
        let r = if horizontal {
            let w = rem.width() * frac;
            let r = Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, thickness));
            x += w;
            r
        } else {
            let h = rem.height() * frac;
            let r = Rect::from_min_size(egui::pos2(x, y), Vec2::new(thickness, h));
            y += h;
            r
        };
        out.push(TreemapRect { id, rect: r });
    }
    if horizontal {
        *rem = Rect::from_min_size(
            egui::pos2(rem.left(), rem.top() + thickness),
            Vec2::new(rem.width(), (rem.height() - thickness).max(0.0)),
        );
    } else {
        *rem = Rect::from_min_size(
            egui::pos2(rem.left() + thickness, rem.top()),
            Vec2::new((rem.width() - thickness).max(0.0), rem.height()),
        );
    }
}

/// Squarified treemap layout: larger values get larger, near-square rectangles.
/// Values are normalized to the pixel area before layout so `sum / short` is a
/// thickness in pixels rather than raw bytes.
pub fn squarify(items: &[(usize, f64)], area: Rect) -> Vec<TreemapRect> {
    let mut sorted: Vec<(usize, f64)> = items
        .iter()
        .copied()
        .filter(|(_, v)| *v > 0.0 && v.is_finite())
        .collect();
    sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = sorted.iter().map(|(_, v)| v).sum();
    let pixels = area.width() as f64 * area.height() as f64;
    if total <= 0.0 || pixels <= 0.0 {
        return Vec::new();
    }
    let scale = pixels / total;
    for (_, v) in &mut sorted {
        *v *= scale;
    }
    let mut out = Vec::with_capacity(sorted.len());
    let mut rem = area;
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let next = sorted[i];
        let short = rem.width().min(rem.height()) as f64;
        if short <= 0.0 {
            break;
        }
        let mut trial = row.clone();
        trial.push(next);
        if row.is_empty() || worst_aspect(&trial, short) <= worst_aspect(&row, short) {
            row.push(next);
            i += 1;
            continue;
        }
        layout_row(&row, &mut rem, &mut out);
        row.clear();
    }
    if !row.is_empty() {
        layout_row(&row, &mut rem, &mut out);
    }
    out
}

pub struct DiskUsageDialog {
    target: String,
    targets: Vec<String>,
    exclude: String,
    filter: String,
    snapshot: Option<Arc<UsageSnapshot>>,
    handle: Option<ScanHandle>,
    /// When set, the completed scan replaces just this subtree.
    rescan_target: Option<usize>,
    progress: (usize, usize, u64, String),
    tab: Tab,
    focus_id: usize,
    tree_open: HashSet<usize>,
    selected: HashSet<usize>,
    sort: SortKey,
    asc: bool,
    duplicate_mode: DuplicateMode,
    duplicates: Vec<DuplicateGroup>,
    duplicates_dirty: bool,
    message: Option<String>,
    show_filter: bool,
    filter_focus: bool,
    last_pane: PathBuf,
}

impl DiskUsageDialog {
    pub fn new(pane_path: PathBuf) -> Self {
        let mut targets: Vec<String> = crate::drives::drives()
            .into_iter()
            .map(|d| d.root.to_string_lossy().into_owned())
            .collect();
        let target = if pane_path.as_os_str().is_empty() {
            targets.first().cloned().unwrap_or_default()
        } else {
            pane_path.to_string_lossy().into_owned()
        };
        if !targets.contains(&target) && !target.is_empty() {
            targets.insert(0, target.clone());
        }
        let mut dlg = Self {
            target: target.clone(),
            targets,
            exclude: String::new(),
            filter: String::new(),
            snapshot: None,
            handle: None,
            rescan_target: None,
            progress: (0, 0, 0, String::new()),
            tab: Tab::Treemap,
            focus_id: 0,
            tree_open: HashSet::new(),
            selected: HashSet::new(),
            sort: SortKey::Size,
            asc: false,
            duplicate_mode: DuplicateMode::NameSize,
            duplicates: Vec::new(),
            duplicates_dirty: true,
            message: None,
            show_filter: true,
            filter_focus: false,
            last_pane: pane_path,
        };
        dlg.start_full_scan();
        dlg
    }

    pub fn set_active_pane(&mut self, path: PathBuf) {
        if path != self.last_pane {
            self.last_pane = path;
        }
    }

    fn options(&self) -> ScanOptions {
        ScanOptions {
            exclude: self.exclude.clone(),
            ..Default::default()
        }
    }

    fn start_full_scan(&mut self) {
        let root = PathBuf::from(&self.target);
        if root.as_os_str().is_empty() || !root.exists() {
            self.message = Some(bi("扫描目标不存在", "Scan target does not exist").to_string());
            return;
        }
        self.handle = Some(disk_usage::start_scan(root, self.options()));
        self.rescan_target = None;
        self.progress = (0, 0, 0, String::new());
        self.snapshot = None;
        self.focus_id = 0;
        self.selected.clear();
        self.tree_open.clear();
        self.duplicates.clear();
        self.duplicates_dirty = true;
        self.message = None;
    }

    fn start_subtree_rescan(&mut self, id: usize) {
        let path = match self.snapshot.as_ref().and_then(|s| s.entries.get(id)) {
            Some(e) if e.is_dir => e.path.clone(),
            _ => return,
        };
        self.handle = Some(disk_usage::start_scan(path, self.options()));
        self.rescan_target = Some(id);
        self.progress = (0, 0, 0, String::new());
        self.message = None;
    }

    fn poll_scan(&mut self) {
        let mut done: Option<UsageSnapshot> = None;
        if let Some(h) = self.handle.as_mut() {
            while let Ok(ev) = h.rx.try_recv() {
                match ev {
                    ScanEvent::Progress {
                        dirs,
                        files,
                        bytes,
                        current,
                    } => self.progress = (dirs, files, bytes, current),
                    ScanEvent::Done(s) => {
                        done = Some(s);
                        break;
                    }
                }
            }
        }
        if let Some(new) = done {
            self.handle = None;
            if let Some(target) = self.rescan_target.take() {
                if let Some(snap) = self.snapshot.as_mut() {
                    disk_usage::merge_rescan(Arc::make_mut(snap), target, new);
                } else {
                    self.snapshot = Some(Arc::new(new));
                }
            } else {
                self.snapshot = Some(Arc::new(new));
                self.focus_id = 0;
                self.tree_open.insert(0);
                self.selected.clear();
            }
            self.duplicates_dirty = true;
            self.progress = (0, 0, 0, String::new());
        }
    }

    fn expr(&self) -> ExprFilter {
        ExprFilter::parse(&self.filter)
    }

    fn entry_color(&self, id: usize) -> Color32 {
        let p = crate::theme::current();
        let dark = (p.text.r() as u32 + p.text.g() as u32 + p.text.b() as u32) < 380;
        if let Some(s) = self.snapshot.as_ref() {
            if let Some(e) = s.entries.get(id) {
                if let Some(c) = crate::colorize::tint(&e.ext(), e.is_dir, dark, true) {
                    return c;
                }
            }
        }
        ACCENT()
    }

    fn percent(&self, bytes: u64) -> String {
        let total = self.snapshot.as_ref().map(|s| s.total_size()).unwrap_or(0);
        if total == 0 {
            return "0%".into();
        }
        format!("{:.1}%", bytes as f64 * 100.0 / total as f64)
    }

    fn entry_menu(&mut self, ui: &mut egui::Ui, id: usize, out: &mut ToolOutput) -> bool {
        let Some(snap) = self.snapshot.clone() else {
            return false;
        };
        let Some(entry) = snap.entries.get(id) else {
            return false;
        };
        let path = entry.path.clone();
        let is_dir = entry.is_dir;
        let mut clicked = false;
        if ui
            .button(bi("打开", "Open"))
            .clicked()
        {
            out.open = Some(path.clone());
            clicked = true;
        }
        if ui
            .button(bi("在文件窗格中定位", "Locate in file pane"))
            .clicked()
        {
            out.navigate = Some(path.clone());
            clicked = true;
        }
        if ui.button(bi("复制路径", "Copy path")).clicked() {
            out.copy_path = Some(vec![path.clone()]);
            clicked = true;
        }
        if ui.button(bi("属性", "Properties")).clicked() {
            out.properties = Some(vec![path.clone()]);
            clicked = true;
        }
        if ui
            .button(bi("在资源管理器中显示", "Show in File Explorer"))
            .clicked()
        {
            out.reveal = Some(path.clone());
            clicked = true;
        }
        if is_dir && ui.button(bi("重新扫描此文件夹", "Rescan this folder")).clicked() {
            self.start_subtree_rescan(id);
            clicked = true;
        }
        ui.separator();
        if ui.button(bi("删除", "Delete")).clicked() {
            out.delete = Some((vec![path.clone()], false));
            clicked = true;
        }
        if ui.button(bi("永久删除", "Delete permanently")).clicked() {
            out.delete = Some((vec![path], true));
            clicked = true;
        }
        if clicked {
            ui.close_menu();
        }
        clicked
    }

    fn delete_selected(&mut self, out: &mut ToolOutput) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let paths: Vec<PathBuf> = self
            .selected
            .iter()
            .filter_map(|&i| snap.entries.get(i).map(|e| e.path.clone()))
            .collect();
        if !paths.is_empty() {
            out.delete = Some((paths, false));
        }
    }

    fn render_treemap(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        if self.focus_id >= snap.entries.len() {
            self.focus_id = 0;
        }
        // Breadcrumb: root > ... > focus.
        ui.horizontal_wrapped(|ui| {
            for (idx, id) in snap.ancestors(self.focus_id).into_iter().rev().enumerate() {
                if idx > 0 {
                    ui.label(egui::RichText::new("›").color(TEXT_DIM()));
                }
                let name = &snap.entries[id].name;
                if ui
                    .link(egui::RichText::new(name.as_str()).small())
                    .clicked()
                {
                    self.focus_id = id;
                    self.selected.clear();
                }
            }
        });
        ui.add_space(3.0);
        let filter = self.expr();
        let mut items: Vec<(usize, f64)> = Vec::new();
        let mut tiles: Vec<(usize, String, PathBuf, bool, u64)> = Vec::new();
        for id in snap.children(self.focus_id) {
            let e = &snap.entries[id];
            if !filter.matches(e, &e.path.to_string_lossy()) {
                continue;
            }
            if e.size > 0 {
                items.push((id, e.size as f64));
                tiles.push((
                    id,
                    e.name.clone(),
                    e.path.clone(),
                    e.is_dir,
                    e.size,
                ));
            }
        }
        if items.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(bi(
                        "当前目录没有可显示的占用；可切换「文件夹」或清除过滤条件",
                        "Nothing to display here; switch to Folders or clear the filter",
                    ))
                    .color(TEXT_DIM()),
                );
            });
            return;
        }
        let area = ui.available_rect_before_wrap().shrink(2.0);
        let rects = squarify(&items, area);
        let painter = ui.painter().clone();
        let font = FontId::proportional(12.0);
        let mut to_open: Option<usize> = None;
        let mut to_focus: Option<usize> = None;
        for (tr, (id, name, path, is_dir, size)) in rects.iter().zip(tiles.iter()) {
            let r = tr.rect.shrink(1.0);
            if r.width() < 3.0 || r.height() < 3.0 {
                continue;
            }
            let base = self.entry_color(*id);
            let selected = self.selected.contains(&*id);
            let fill = if selected {
                base.gamma_multiply(0.72)
            } else {
                base.gamma_multiply(0.28)
            };
            let stroke = if selected {
                Stroke::new(2.0, ACCENT())
            } else {
                Stroke::new(1.0, base)
            };
            painter.rect_filled(r, cr(2), fill);
            painter.rect_stroke(r, cr(2), stroke, egui::StrokeKind::Inside);
            // Text only when the rectangle can hold a readable line.
            if r.width() > 54.0 && r.height() > 26.0 {
                let title = if name.chars().count() > 24 {
                    format!("{}…", name.chars().take(23).collect::<String>())
                } else {
                    name.clone()
                };
                let text = if r.height() > 48.0 && r.width() > 100.0 {
                    let pct = self.percent(*size);
                    format!("{title}\n{} · {pct}", format_size_auto(*size))
                } else {
                    title
                };
                painter.text(
                    r.left_top() + Vec2::new(6.0, 5.0),
                    Align2::LEFT_TOP,
                    text,
                    font.clone(),
                    TEXT(),
                );
            }
            let resp = ui.interact(r, ui.id().with(("du_tile", *id)), Sense::click());
            if resp.clicked() {
                if ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
                    if !self.selected.insert(*id) {
                        self.selected.remove(&*id);
                    }
                } else {
                    self.selected.clear();
                    self.selected.insert(*id);
                }
            }
            if resp.double_clicked() {
                if *is_dir {
                    to_focus = Some(*id);
                } else {
                    to_open = Some(*id);
                }
            }
            resp.context_menu(|ui| {
                self.entry_menu(ui, *id, out);
            });
            resp.on_hover_text(format!(
                "{}\n{}\n{} · {}",
                pretty_path(&path),
                if *is_dir {
                    bi("文件夹", "Folder")
                } else {
                    bi("文件", "File")
                },
                format_size_auto(*size),
                self.percent(*size)
            ));
        }
        if let Some(id) = to_focus {
            self.focus_id = id;
            self.selected.clear();
        }
        if let Some(id) = to_open {
            if let Some(e) = self.snapshot.as_ref().and_then(|s| s.entries.get(id)) {
                out.open = Some(e.path.clone());
            }
        }
    }

    fn sort_header(&mut self, ui: &mut egui::Ui, r: Rect, key: SortKey, label: &str) {
        let arrow = if self.sort == key {
            if self.asc { " ▲" } else { " ▼" }
        } else {
            ""
        };
        let mut clicked = false;
        ui.allocate_ui_at_rect(r.shrink2(Vec2::new(2.0, 0.0)), |ui| {
            if ui
                .small_button(format!("{label}{arrow}"))
                .clicked()
            {
                clicked = true;
            }
        });
        if clicked {
            if self.sort == key {
                self.asc = !self.asc;
            } else {
                self.sort = key;
                self.asc = matches!(key, SortKey::Name);
            }
        }
    }

    fn render_folders(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let mut open_to_focus: Option<usize> = None;
        let mut open_file: Option<usize> = None;
        // Fixed columns: Name | Share/Bar | Size | Allocated | Modified
        const FRACS: [f32; 5] = [0.34, 0.16, 0.12, 0.12, 0.26];
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let header = row_rect(ui.available_rect_before_wrap(), 22.0);
            let cols = column_rects(header, &FRACS);
            ui.allocate_ui_at_rect(header, |ui| {
                self.sort_header(ui, cols[0], SortKey::Name, bi("名称", "Name"));
                let share = ui.allocate_ui_at_rect(cols[1].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(bi("占比", "Share")).small().strong());
                });
                let _ = share;
                self.sort_header(ui, cols[2], SortKey::Size, bi("大小", "Size"));
                self.sort_header(ui, cols[3], SortKey::Allocated, bi("占用", "Allocated"));
                self.sort_header(ui, cols[4], SortKey::Modified, bi("修改时间", "Modified"));
            });
            ui.separator();
            let mut stack: Vec<(usize, usize)> = vec![(0, 0)]; // (id, depth)
            let mut count = 0usize;
            while let Some((id, depth)) = stack.pop() {
                if count > 8000 {
                    break;
                }
                let mut kids = snap.children(id);
                let filter = self.expr();
                if !filter.is_empty() {
                    // Keep folders with matching descendants so the tree stays navigable.
                    kids.retain(|&k| {
                        snap.entries[k].is_dir
                            || filter.matches(
                                &snap.entries[k],
                                &snap.entries[k].path.to_string_lossy(),
                            )
                    });
                }
                disk_usage::sort_ids(&snap, &mut kids, self.sort, self.asc);
                for kid in kids {
                    count += 1;
                    let e = &snap.entries[kid];
                    let is_open = self.tree_open.contains(&kid);
                    let full = row_rect(ui.available_rect_before_wrap(), 20.0);
                    let row = ui.interact(full, ui.id().with(("du_row", kid)), Sense::click());
                    let bg = if self.selected.contains(&kid) {
                        crate::theme::current().sel_active
                    } else if row.hovered() {
                        ROW_ALT()
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(full, cr(0), bg);
                    let cols = column_rects(full, &FRACS);
                    let name_color = self.entry_color(kid);
                    let mut arrow_clicked = false;
                    ui.allocate_ui_at_rect(cols[0].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space((depth as f32 * 12.0).min(cols[0].width() * 0.4));
                            if e.is_dir {
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(14.0, 20.0),
                                    Sense::click(),
                                );
                                ui.painter().text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    if is_open { "▾" } else { "▸" },
                                    FontId::proportional(11.0),
                                    TEXT_DIM(),
                                );
                                arrow_clicked = resp.clicked();
                            } else {
                                ui.add_space(14.0);
                            }
                            ui.label(
                                egui::RichText::new(&e.name)
                                    .small()
                                    .color(name_color),
                            );
                        });
                    });
                    ui.allocate_ui_at_rect(cols[1].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                        ui.horizontal(|ui| {
                            let bar_w = (cols[1].width() - 56.0).max(8.0);
                            let (bar_r, _) =
                                ui.allocate_exact_size(Vec2::new(bar_w, 12.0), Sense::hover());
                            let total = snap.total_size().max(1);
                            let ratio = (e.size as f64 / total as f64).clamp(0.0, 1.0) as f32;
                            ui.painter().rect_filled(
                                bar_r,
                                cr(2),
                                crate::theme::current().accent_soft,
                            );
                            if ratio > 0.001 {
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        bar_r.min,
                                        Vec2::new((bar_w * ratio).max(2.0), 12.0),
                                    ),
                                    cr(2),
                                    name_color,
                                );
                            }
                            ui.label(
                                egui::RichText::new(self.percent(e.size))
                                    .small()
                                    .color(TEXT_DIM())
                                    .monospace(),
                            );
                        });
                    });
                    ui.allocate_ui_at_rect(cols[2].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                        ui.label(egui::RichText::new(format_size_auto(e.size)).small().monospace());
                    });
                    ui.allocate_ui_at_rect(cols[3].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                        ui.label(
                            egui::RichText::new(format_size_auto(e.allocated))
                                .small()
                                .color(TEXT_DIM())
                                .monospace(),
                        );
                    });
                    ui.allocate_ui_at_rect(cols[4].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                        ui.label(
                            egui::RichText::new(fmt_mtime(e.modified))
                                .small()
                                .color(TEXT_DIM()),
                        );
                    });
                    if arrow_clicked {
                        if e.is_dir {
                            if is_open {
                                self.tree_open.remove(&kid);
                            } else {
                                self.tree_open.insert(kid);
                            }
                        }
                    }
                    if row.clicked() {
                        if ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
                            if !self.selected.insert(kid) {
                                self.selected.remove(&kid);
                            }
                        } else {
                            self.selected.clear();
                            self.selected.insert(kid);
                        }
                    }
                    if row.double_clicked() {
                        if e.is_dir {
                            open_to_focus = Some(kid);
                        } else {
                            open_file = Some(kid);
                        }
                    }
                    row.context_menu(|ui| {
                        self.entry_menu(ui, kid, out);
                    });
                    if e.is_dir && is_open {
                        stack.push((kid, depth + 1));
                    }
                }
            }
        });
        if let Some(id) = open_to_focus {
            self.focus_id = id;
            self.tab = Tab::Treemap;
        }
        if let Some(id) = open_file {
            if let Some(e) = self.snapshot.as_ref().and_then(|s| s.entries.get(id)) {
                out.open = Some(e.path.clone());
            }
        }
    }

    fn render_top_files(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let filter = self.expr();
        let ids = disk_usage::top_files(&snap, 1000, &filter);
        // Fixed columns: Name | Path | Size | Allocated | Modified
        const FRACS: [f32; 5] = [0.24, 0.36, 0.11, 0.11, 0.18];
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let header = row_rect(ui.available_rect_before_wrap(), 22.0);
            let cols = column_rects(header, &FRACS);
            let labels = [
                bi("名称", "Name"),
                bi("所在文件夹", "Folder"),
                bi("大小", "Size"),
                bi("占用", "Allocated"),
                bi("修改时间", "Modified"),
            ];
            for (r, label) in cols.iter().zip(labels.iter()) {
                ui.allocate_ui_at_rect(r.shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(label.to_string()).small().strong());
                });
            }
            ui.separator();
            for (idx, &id) in ids.iter().enumerate() {
                let e = &snap.entries[id];
                let full = row_rect(ui.available_rect_before_wrap(), 20.0);
                let row = ui.interact(full, ui.id().with(("du_top", id)), Sense::click());
                let bg = if self.selected.contains(&id) {
                    crate::theme::current().sel_active
                } else if idx % 2 == 1 {
                    ROW_ALT()
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(full, cr(0), bg);
                let cols = column_rects(full, &FRACS);
                ui.allocate_ui_at_rect(cols[0].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(
                        egui::RichText::new(&e.name)
                            .small()
                            .color(self.entry_color(id)),
                    );
                });
                ui.allocate_ui_at_rect(cols[1].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(
                        egui::RichText::new(e.path.parent().map(pretty_path).unwrap_or_default())
                            .small()
                            .color(TEXT_DIM()),
                    );
                });
                ui.allocate_ui_at_rect(cols[2].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(format_size_auto(e.own_size)).small().monospace());
                });
                ui.allocate_ui_at_rect(cols[3].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(
                        egui::RichText::new(format_size_auto(e.own_allocated))
                            .small()
                            .color(TEXT_DIM())
                            .monospace(),
                    );
                });
                ui.allocate_ui_at_rect(cols[4].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(
                        egui::RichText::new(fmt_mtime(e.modified))
                            .small()
                            .color(TEXT_DIM()),
                    );
                });
                if row.clicked() {
                    if ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
                        if !self.selected.insert(id) {
                            self.selected.remove(&id);
                        }
                    } else {
                        self.selected.clear();
                        self.selected.insert(id);
                    }
                }
                if row.double_clicked() {
                    out.open = Some(e.path.clone());
                }
                row.context_menu(|ui| {
                    self.entry_menu(ui, id, out);
                });
                row.on_hover_text(pretty_path(&e.path));
            }
        });
    }

    fn render_types(&mut self, ui: &mut egui::Ui) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let stats = disk_usage::by_extension(&snap);
        let total = snap.total_size().max(1);
        const FRACS: [f32; 4] = [0.16, 0.44, 0.22, 0.18];
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let header = row_rect(ui.available_rect_before_wrap(), 22.0);
            let cols = column_rects(header, &FRACS);
            let labels = [
                bi("类型", "Type"),
                bi("占比", "Share"),
                bi("总大小", "Size"),
                bi("文件数", "Files"),
            ];
            for (r, label) in cols.iter().zip(labels.iter()) {
                ui.allocate_ui_at_rect(r.shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(label.to_string()).small().strong());
                });
            }
            ui.separator();
            for s in &stats {
                let full = row_rect(ui.available_rect_before_wrap(), 22.0);
                let row = ui.interact(full, ui.id().with(("du_ext", &s.ext)), Sense::click());
                ui.painter().rect_filled(
                    full,
                    cr(0),
                    if row.hovered() { ROW_ALT() } else { Color32::TRANSPARENT },
                );
                let cols = column_rects(full, &FRACS);
                ui.allocate_ui_at_rect(cols[0].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(&s.ext).small().monospace());
                });
                let ratio = (s.size as f64 / total as f64).clamp(0.0, 1.0) as f32;
                ui.allocate_ui_at_rect(cols[1].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.horizontal(|ui| {
                        let bar_w = (cols[1].width() - 56.0).max(8.0);
                        let (bar_r, _) =
                            ui.allocate_exact_size(Vec2::new(bar_w, 12.0), Sense::hover());
                        ui.painter()
                            .rect_filled(bar_r, cr(2), crate::theme::current().accent_soft);
                        ui.painter().rect_filled(
                            Rect::from_min_size(bar_r.min, Vec2::new((bar_w * ratio).max(2.0), 12.0)),
                            cr(2),
                            ACCENT(),
                        );
                        ui.label(
                            egui::RichText::new(format!("{:.1}%", ratio * 100.0))
                                .small()
                                .color(TEXT_DIM()),
                        );
                    });
                });
                ui.allocate_ui_at_rect(cols[2].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(egui::RichText::new(format_size_auto(s.size)).small().monospace());
                });
                ui.allocate_ui_at_rect(cols[3].shrink2(Vec2::new(2.0, 0.0)), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{} ×", s.files))
                            .small()
                            .color(TEXT_DIM()),
                    );
                });
                if row.clicked() {
                    self.filter = format!("*.{}", s.ext.trim_start_matches('.'));
                    self.tab = Tab::TopFiles;
                    self.filter_focus = false;
                }
                row.on_hover_text(bi("点击筛选该类型的所有文件", "Click to filter files of this type"));
            }
        });
    }

    fn render_duplicates(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        if self.duplicates_dirty {
            if let Some(snap) = self.snapshot.as_ref() {
                self.duplicates = disk_usage::find_duplicates(snap, self.duplicate_mode, None);
            } else {
                self.duplicates.clear();
            }
            self.duplicates_dirty = false;
        }
        ui.horizontal(|ui| {
            let before = self.duplicate_mode;
            ui.selectable_value(
                &mut self.duplicate_mode,
                DuplicateMode::NameSize,
                bi("同名 + 同大小", "Name + size"),
            );
            ui.selectable_value(
                &mut self.duplicate_mode,
                DuplicateMode::NameSizeDate,
                bi("再加修改日期", "+ modified date"),
            );
            ui.selectable_value(
                &mut self.duplicate_mode,
                DuplicateMode::ContentHash,
                bi("SHA-256 内容校验", "SHA-256 content check"),
            );
            if self.duplicate_mode != before {
                self.duplicates_dirty = true;
            }
            if ui.button(bi("重新检测", "Rescan duplicates")).clicked() {
                self.duplicates_dirty = true;
            }
            let wasted: u64 = self.duplicates.iter().map(|g| g.wasted).sum();
            ui.label(
                egui::RichText::new(format!(
                    "{} · {}",
                    bi("可释放", "Reclaimable"),
                    format_size_auto(wasted)
                ))
                .small()
                .color(TEXT_DIM()),
            );
        });
        ui.separator();
        if self.duplicates.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(bi(
                        "未发现重复文件（或尚未完成扫描）",
                        "No duplicate files found (or scan has not finished)",
                    ))
                    .color(TEXT_DIM()),
                );
            });
            return;
        }
        let mut delete_extra: Option<Vec<PathBuf>> = None;
        let groups = self.duplicates.clone();
        let group_items: Vec<Vec<(usize, PathBuf, String)>> = self
            .snapshot
            .as_ref()
            .map(|s| {
                groups
                    .iter()
                    .map(|g| {
                        g.ids
                            .iter()
                            .filter_map(|&id| {
                                s.entries.get(id).map(|e| {
                                    (id, e.path.clone(), pretty_path(&e.path))
                                })
                            })
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            for (g, items) in groups.iter().zip(group_items.iter()) {
                ui.collapsing(
                    format!(
                        "{} · {} × {} · {} {}",
                        g.name,
                        format_size_auto(g.size),
                        g.ids.len(),
                        bi("可释放", "reclaim"),
                        format_size_auto(g.wasted)
                    ),
                    |ui| {
                        if ui
                            .small_button(bi("选中多余副本并删除", "Select extra copies and delete"))
                            .clicked()
                        {
                            let paths: Vec<PathBuf> = items
                                .get(1..)
                                .unwrap_or_default()
                                .iter()
                                .map(|(_, p, _)| p.clone())
                                .collect();
                            if !paths.is_empty() {
                                delete_extra = Some(paths);
                            }
                        }
                        for (id, _, text) in items {
                            let resp = ui.add(
                                egui::Label::new(egui::RichText::new(text).small())
                                    .sense(Sense::click()),
                            );
                            resp.context_menu(|ui| {
                                self.entry_menu(ui, *id, out);
                            });
                        }
                    },
                );
            }
        });
        if let Some(paths) = delete_extra {
            out.delete = Some((paths, false));
        }
    }

    fn export_menu(&mut self, ui: &mut egui::Ui, out: &mut ToolOutput) {
        ui.menu_button(bi("导出", "Export"), |ui| {
            let Some(snap) = self.snapshot.clone() else {
                ui.label(bi("请先完成扫描", "Scan first"));
                return;
            };
            let stem = snap
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "disk_usage".into());
            let csv = snap.root.join(format!("{stem}_disk_usage.csv"));
            let types = snap.root.join(format!("{stem}_file_types.csv"));
            if ui
                .button(bi("导出文件清单 CSV", "Export file list CSV"))
                .clicked()
            {
                match disk_usage::export_csv(&snap, &csv) {
                    Ok(()) => {
                        out.message = Some(bi("已导出 CSV：", "Exported CSV: ").to_string()
                            + &csv.to_string_lossy());
                        out.reveal = Some(csv);
                    }
                    Err(e) => out.message = Some(format!("{}: {e}", bi("导出失败", "Export failed"))),
                }
                ui.close_menu();
            }
            if ui
                .button(bi("导出文件类型汇总 CSV", "Export file-type summary CSV"))
                .clicked()
            {
                match disk_usage::export_types_csv(&snap, &types) {
                    Ok(()) => {
                        out.message = Some(bi("已导出 CSV：", "Exported CSV: ").to_string()
                            + &types.to_string_lossy());
                        out.reveal = Some(types);
                    }
                    Err(e) => out.message = Some(format!("{}: {e}", bi("导出失败", "Export failed"))),
                }
                ui.close_menu();
            }
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        let typing = ctx.wants_keyboard_input();
        if typing {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Delete)) && !self.selected.is_empty() {
            self.delete_selected(out);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.start_full_scan();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.selected.clear();
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        self.poll_scan();
        self.handle_shortcuts(ctx, out);

        let mut open = true;
        let (default, minimum, available) =
            dialog_size(ctx, [1100.0, 700.0], [700.0, 480.0]);
        let scanning = self.handle.is_some();
        let title = if scanning {
            bi("磁盘占用分析 · 扫描中", "Disk Usage Analysis · Scanning")
        } else {
            bi("磁盘占用分析", "Disk Usage Analysis")
        };
        constrain_window(
            egui::Window::new(title)
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            // ---- Target & scan controls
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(bi("扫描目标", "Target")).small().strong());
                let mut target = self.target.clone();
                let chosen = if target.is_empty() {
                    bi("选择目录…", "Choose folder…").to_owned()
                } else {
                    target.clone()
                };
                egui::ComboBox::from_id_salt("du_target")
                    .selected_text(chosen)
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        let mut all = self.targets.clone();
                        if !all.contains(&self.last_pane.to_string_lossy().into_owned())
                            && !self.last_pane.as_os_str().is_empty()
                        {
                            all.insert(0, self.last_pane.to_string_lossy().into_owned());
                        }
                        for t in &all {
                            ui.selectable_value(&mut target, t.clone(), t);
                        }
                    });
                if target != self.target {
                    self.target = target;
                    self.start_full_scan();
                }
                let w = (ui.available_width() - 360.0).max(120.0);
                let target_id = ui.next_auto_id();
                crate::text_menu::field_with_menu(ui, target_id, &mut self.target, false, |ui, v| {
                    ui.add_sized(
                        [w, 20.0],
                        egui::TextEdit::singleline(v)
                            .id(target_id)
                            .hint_text(bi("输入盘符或目录，如 D:\\ 或 D:\\Books", "Drive or folder, e.g. D:\\")),
                    )
                });
                if ui.button(bi("扫描", "Scan")).clicked() {
                    self.start_full_scan();
                }
                if scanning {
                    if ui.button(bi("停止", "Stop")).clicked() {
                        if let Some(h) = self.handle.as_mut() {
                            h.cancel();
                        }
                    }
                } else if ui.button(bi("刷新", "Refresh")).clicked() {
                    self.start_full_scan();
                }
            });
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(bi("扫描时排除", "Exclude while scanning"))
                        .small()
                        .strong(),
                );
                let before = self.exclude.clone();
                let w = ui.available_width() - 260.0;
                let exclude_id = ui.next_auto_id();
                crate::text_menu::field_with_menu(ui, exclude_id, &mut self.exclude, false, |ui, v| {
                    ui.add_sized(
                        [w, 20.0],
                        egui::TextEdit::singleline(v).id(exclude_id).hint_text(bi(
                            "例如 \"C:\\Windows\"|\"C:\\Program Files\"|*.tmp（| 表示或，扫描时跳过）",
                            "e.g. \"C:\\Windows\"|\"C:\\Program Files\"|*.tmp (skip entire folders during scan)",
                        )),
                    )
                });
                if self.exclude != before && scanning {
                    // Applied on the next scan; the current scan keeps its own filter.
                }
                if ui.button(bi("应用排除并重扫", "Apply & rescan")).clicked() {
                    self.start_full_scan();
                }
            });
            if scanning {
                let (dirs, files, bytes, current) = &self.progress;
                ui.label(
                    egui::RichText::new(format!(
                        "{} · {} · {} · {}",
                        bi("扫描中", "Scanning"),
                        format!("{dirs} / {files}"),
                        format_size_auto(*bytes),
                        current
                    ))
                    .small()
                    .color(TEXT_DIM()),
                );
                ui.spinner();
            }
            ui.separator();
            // ---- Tabs & result filter
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    let label = if crate::lang::cur() == crate::lang::Lang::En {
                        tab.en_label()
                    } else {
                        tab.label()
                    };
                    if ui
                        .selectable_label(self.tab == tab, label)
                        .clicked()
                    {
                        self.tab = tab;
                        if tab == Tab::Duplicates {
                            self.duplicates_dirty = true;
                        }
                    }
                }
                ui.separator();
                if ui
                    .checkbox(&mut self.show_filter, bi("过滤", "Filter"))
                    .clicked()
                    && !self.show_filter
                {
                    self.filter.clear();
                }
                if self.show_filter {
                    let filter_id = egui::Id::new("du_filter_focus");
                    let width = (ui.available_width() - 240.0).max(140.0);
                    if self.filter_focus {
                        ctx.memory_mut(|m| m.request_focus(filter_id));
                        self.filter_focus = false;
                    }
                    crate::text_menu::singleline(ui, filter_id, &mut self.filter, |e| {
                        e.desired_width(width).hint_text(bi(
                            ">=500m *.mp4 | >=today-7  !temp",
                            ">=500m *.mp4 | >=today-7  !temp",
                        ))
                    })
                    .on_hover_text(bi(
                        "WizTree 风格：空格=且，|=或，!=排除；支持 >=500m、a>=100m、>=today-7、>NOW-1h、pathlen>200、/正则/",
                        "WizTree style: space=AND, |=OR, !=NOT; >=500m, a>=100m, >=today-7, >NOW-1h, pathlen>200, /regex/",
                    ));
                    if ui.small_button("×").clicked() {
                        self.filter.clear();
                    }
                }
                self.export_menu(ui, out);
                if ui.button(bi("关闭", "Close")).clicked() {
                    out.close = true;
                }
            });
            ui.separator();
            // ---- Main content
            let content = ui.available_rect_before_wrap();
            ui.allocate_ui_at_rect(content, |ui| match self.tab {
                Tab::Treemap => self.render_treemap(ui, out),
                Tab::Folders => self.render_folders(ui, out),
                Tab::TopFiles => self.render_top_files(ui, out),
                Tab::Types => self.render_types(ui),
                Tab::Duplicates => self.render_duplicates(ui, out),
            });
            // ---- Status bar
            let status = row_rect(ui.available_rect_before_wrap(), 20.0);
            if status.height() > 0.0 {
                ui.allocate_ui_at_rect(status, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(s) = self.snapshot.as_ref() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}: {} · {}: {} · {}: {}",
                                    bi("总大小", "Total"),
                                    format_size_auto(s.total_size()),
                                    bi("已分配", "Allocated"),
                                    format_size_auto(s.total_allocated()),
                                    bi("文件", "Files"),
                                    s.total_files()
                                ))
                                .small()
                                .color(TEXT_DIM()),
                            );
                            if s.errors > 0 {
                                ui.label(
                                    egui::RichText::new(format!("{}: {}", bi("无法读取", "Unreadable"), s.errors))
                                        .small()
                                        .color(crate::theme::current().warning),
                                );
                            }
                            if !self.selected.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}: {}",
                                        bi("已选", "Selected"),
                                        self.selected.len()
                                    ))
                                    .small()
                                    .color(ACCENT()),
                                );
                            }
                        }
                        if let Some(m) = &self.message {
                            ui.label(egui::RichText::new(m).small().color(crate::theme::current().warning));
                        }
                    });
                });
            }
        });
        if !open {
            out.close = true;
        }
    }
}

/// Helper used by the CLI export mode to format a path without egui.
pub fn display_path(p: &Path) -> String {
    pretty_path(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squarify_partitions_area_without_overlap() {
        let area = Rect::from_min_size(egui::pos2(10.0, 20.0), Vec2::new(400.0, 300.0));
        let items = vec![(0usize, 50.0), (1, 30.0), (2, 15.0), (3, 5.0)];
        let rects = squarify(&items, area);
        assert_eq!(rects.len(), 4);
        let mut total = 0.0;
        for (i, a) in rects.iter().enumerate() {
            assert_eq!(a.id, i);
            assert!(a.rect.width() > 0.0 && a.rect.height() > 0.0);
            assert!(area.contains_rect(a.rect));
            total += a.rect.width() as f64 * a.rect.height() as f64;
            for b in &rects[i + 1..] {
                let overlap = a.rect.intersect(b.rect);
                assert!(
                    overlap.width() < 0.01 || overlap.height() < 0.01,
                    "treemap rectangles must not overlap"
                );
            }
        }
        assert!((total - 400.0 * 300.0).abs() < 1.0, "area must be fully covered");
    }

    #[test]
    fn squarify_ignores_zero_and_negative_values() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(100.0, 100.0));
        let rects = squarify(&[(0, 0.0), (1, -5.0), (2, 10.0)], area);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].id, 2);
        assert!((rects[0].rect.width() * rects[0].rect.height() - 10_000.0).abs() < 1.0);
    }

    #[test]
    fn squarify_renders_every_item_and_fills_the_whole_area() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1000.0, 600.0));
        // Realistic byte sizes spanning several orders of magnitude.
        let items: Vec<(usize, f64)> = (0..24)
            .map(|i| (i, (1u64 << (i % 12)) as f64 * 100_000.0))
            .collect();
        let rects = squarify(&items, area);
        assert_eq!(rects.len(), items.len(), "every item must get a tile");
        let mut sum = 0.0;
        for (i, a) in rects.iter().enumerate() {
            assert!(a.rect.width() > 0.0 && a.rect.height() > 0.0);
            assert!(area.contains_rect(a.rect));
            sum += a.rect.width() as f64 * a.rect.height() as f64;
            for b in &rects[i + 1..] {
                let overlap = a.rect.intersect(b.rect);
                assert!(
                    overlap.width() < 0.01 || overlap.height() < 0.01,
                    "treemap rectangles must not overlap"
                );
            }
        }
        assert!((sum - 600_000.0).abs() < 1.0, "area must be fully covered");
    }

    #[test]
    fn tool_window_frame_is_opaque_under_translucent_theme() {
        let saved = crate::theme::current_theme();
        crate::theme::set_for_session(crate::theme::Theme::Bright);
        let ctx = egui::Context::default();
        assert!(crate::theme::current().bg_window.a() < 255);
        assert_eq!(crate::tools::dialog_frame(&ctx).fill.a(), 255);
        crate::theme::set_for_session(saved);
    }

    #[test]
    fn dialog_scans_and_renders_every_tab_headlessly() {
        let dir = std::env::temp_dir().join(format!(
            "df_du_ui_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), vec![1u8; 4000]).unwrap();
        std::fs::write(dir.join("b.txt"), b"hello").unwrap();
        std::fs::write(dir.join("c.txt"), b"hello").unwrap();
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("d.bin"), vec![2u8; 2000]).unwrap();
        std::fs::write(sub.join("b.txt"), b"hello").unwrap();

        let mut dlg = DiskUsageDialog::new(dir.clone());
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1280.0, 820.0));
        let mut out = ToolOutput::default();
        for _ in 0..12 {
            if dlg.snapshot.is_some() {
                break;
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| dlg.show(ctx, &mut out),
            );
        }
        let snap = dlg.snapshot.clone().expect("scan finishes within 12 frames");
        assert_eq!(snap.total_size(), 6015);
        assert_eq!(snap.total_files(), 5);
        for tab in Tab::ALL {
            dlg.tab = tab;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| dlg.show(ctx, &mut out),
            );
        }
        assert!(!dlg.duplicates.is_empty(), "two identical .txt files are duplicates");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
