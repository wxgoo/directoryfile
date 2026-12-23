//! Everything-inspired *results window*: instant full-disk search with a
//! file-manager grade result list (multi-select, sorting, batch file ops).
//!
//! The query itself is a plain keyword; the index lives in `fast_search.rs` and
//! is shared with the rest of the application.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use egui::{Rect, Sense, Vec2};

use crate::fast_search::{cmp_ci, FastIndexStore, FastQuery, IndexPhase, SearchResult};
use crate::lang::bi;
use crate::model::{format_size_auto, format_time, type_for_ext};
use crate::tools::{constrain_window, ToolOutput};

const MAX_RESULTS: usize = 20_000;
const ROW_H: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Directory,
    Modified,
    Type,
    Size,
}

impl SortColumn {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Directory => "目录",
            Self::Modified => "修改时间",
            Self::Type => "类型",
            Self::Size => "大小",
        }
    }
    fn en_label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Directory => "Folder",
            Self::Modified => "Modified",
            Self::Type => "Type",
            Self::Size => "Size",
        }
    }
    fn weight(self) -> f32 {
        match self {
            Self::Name => 0.26,
            Self::Directory => 0.34,
            Self::Modified => 0.15,
            Self::Type => 0.13,
            Self::Size => 0.12,
        }
    }
}

fn type_label(r: &SearchResult) -> String {
    if r.is_dir {
        return bi("文件夹", "Folder").to_string();
    }
    let ext = r.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if ext.is_empty() {
        return bi("文件", "File").to_string();
    }
    let desc = type_for_ext(&ext.to_ascii_lowercase());
    if desc.eq_ignore_ascii_case(ext) {
        format!(".{}", ext.to_ascii_lowercase())
    } else {
        format!("{desc} (.{})", ext.to_ascii_lowercase())
    }
}

fn filetime_to_systemtime(ticks: u64) -> Option<SystemTime> {
    if ticks == 0 {
        return None;
    }
    let epoch_offset = Duration::from_secs(11_644_473_600);
    UNIX_EPOCH.checked_sub(epoch_offset)?.checked_add(Duration::from_micros(ticks / 10))
}

fn sort_results(results: &mut [SearchResult], col: SortColumn, asc: bool) {
    let cmp = |a: &SearchResult, b: &SearchResult| -> std::cmp::Ordering {
        match col {
            SortColumn::Name => cmp_ci(&a.name, &b.name),
            SortColumn::Directory => cmp_ci(&a.parent, &b.parent).then_with(|| cmp_ci(&a.name, &b.name)),
            SortColumn::Modified => a.modified.cmp(&b.modified).then_with(|| cmp_ci(&a.name, &b.name)),
            SortColumn::Type => cmp_ci(&type_label(a), &type_label(b))
                .then_with(|| cmp_ci(&a.name, &b.name)),
            SortColumn::Size => a.size.cmp(&b.size).then_with(|| cmp_ci(&a.name, &b.name)),
        }
    };
    if asc {
        results.sort_by(cmp);
    } else {
        results.sort_by(|a, b| cmp(b, a));
    }
}

fn path_key(p: &str) -> String {
    p.to_ascii_lowercase()
}

/// Decide whether the result list must be recomputed. Any index generation
/// change triggers immediately; query changes wait out a short debounce so a
/// million-entry index is not searched on every keystroke.
fn should_recompute(
    gen: u64,
    last_gen: u64,
    sig: &str,
    last_sig: &str,
    since_input: Duration,
) -> bool {
    gen != last_gen || (sig != last_sig && since_input >= Duration::from_millis(70))
}

const RESULTS_FOCUS_ID: &str = "fast_search_results_focus";

pub struct FastSearchDialog {
    store: FastIndexStore,
    input: String,
    case_sensitive: bool,
    include_dirs: bool,
    scope_to_pane: bool,
    scope_root: PathBuf,
    results: Vec<SearchResult>,
    selected: HashSet<String>,
    cursor: Option<usize>,
    sort: SortColumn,
    asc: bool,
    focus_search: bool,
    search_focused: bool,
    last_gen: u64,
    last_input_at: Instant,
    last_seen_input: String,
    recomputed_for: String,
    rebuild_confirm: bool,
    /// `None` means all fixed drives; `Some` updates only that drive.
    update_root: Option<String>,
    available_roots: Vec<String>,
}

impl FastSearchDialog {
    pub fn new(store: FastIndexStore, pane_path: PathBuf) -> Self {
        let available_roots: Vec<String> = crate::drives::drives()
            .into_iter()
            .filter(|d| d.kind == crate::drives::DriveKind::Fixed)
            .map(|d| d.root.to_string_lossy().into_owned())
            .collect();
        Self {
            store,
            input: String::new(),
            case_sensitive: false,
            include_dirs: false,
            scope_to_pane: false,
            scope_root: pane_path,
            results: Vec::new(),
            selected: HashSet::new(),
            cursor: None,
            sort: SortColumn::Name,
            asc: true,
            focus_search: true,
            search_focused: false,
            last_gen: u64::MAX,
            last_input_at: Instant::now(),
            last_seen_input: String::new(),
            recomputed_for: String::new(),
            rebuild_confirm: false,
            update_root: None,
            available_roots,
        }
    }

    fn query_object(&self) -> FastQuery {
        let scope = if self.scope_to_pane {
            let s = self.scope_root.to_string_lossy().to_ascii_lowercase();
            Some(if s.ends_with('\\') { s } else { format!("{s}\\") })
        } else {
            None
        };
        FastQuery::new(
            self.input.clone(),
            self.case_sensitive,
            self.include_dirs,
            scope,
        )
    }

    /// All inputs that affect the result set, so toggling a filter also
    /// invalidates the cached results (not just typing in the search box).
    fn query_signature(&self) -> String {
        format!(
            "{}\x1f{}\x1f{}\x1f{}\x1f{}",
            self.input,
            self.case_sensitive,
            self.include_dirs,
            self.scope_to_pane,
            self.scope_root.display()
        )
    }

    fn recompute(&mut self) {
        let q = self.query_object();
        self.results = if q.is_empty() {
            Vec::new()
        } else {
            self.store.query(&q, MAX_RESULTS)
        };
        sort_results(&mut self.results, self.sort, self.asc);
        if self.cursor.is_some_and(|i| i >= self.results.len()) {
            self.cursor = if self.results.is_empty() { None } else { Some(0) };
        }
        // Drop selection entries that no longer exist in the current results.
        if !self.selected.is_empty() {
            let valid: HashSet<String> = self.results.iter().map(|r| path_key(&r.path)).collect();
            self.selected.retain(|k| valid.contains(k));
        }
        self.recomputed_for = self.query_signature();
        self.last_gen = self.store.generation();
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.results
            .iter()
            .filter(|r| self.selected.contains(&path_key(&r.path)))
            .map(|r| PathBuf::from(&r.path))
            .collect()
    }

    fn set_selection(&mut self, i: usize, mode: egui::Modifiers) {
        let key = path_key(&self.results[i].path);
        if mode.shift && self.cursor.is_some() {
            let from = self.cursor.unwrap().min(i);
            let to = self.cursor.unwrap().max(i);
            for r in &self.results[from..=to] {
                self.selected.insert(path_key(&r.path));
            }
        } else if mode.command || mode.ctrl {
            if !self.selected.insert(key.clone()) {
                self.selected.remove(&key);
            }
            self.cursor = Some(i);
        } else {
            self.selected.clear();
            self.selected.insert(key);
            self.cursor = Some(i);
        }
    }

    fn move_cursor(&mut self, delta: isize, extend: bool, toggle: bool) {
        if self.results.is_empty() {
            return;
        }
        let cur = self.cursor.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, self.results.len() as isize - 1) as usize;
        if !extend && !toggle {
            self.selected.clear();
        }
        if toggle {
            let key = path_key(&self.results[next].path);
            if !self.selected.insert(key.clone()) {
                self.selected.remove(&key);
            }
        } else {
            self.selected.insert(path_key(&self.results[next].path));
        }
        self.cursor = Some(next);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        if self.search_focused {
            // In the search box, Ctrl+A / arrows / Delete belong to the text edit.
            let ctrl_a = ctx.input(|i| {
                i.key_pressed(egui::Key::A) && (i.modifiers.ctrl || i.modifiers.command)
            });
            if ctrl_a {
                return;
            }
            // Enter commits the keyword immediately instead of waiting for the
            // debounce, then hands keyboard focus to the results so Arrow keys
            // and Enter can navigate / open.
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.recompute();
                if !self.results.is_empty() {
                    self.cursor = Some(0);
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new(RESULTS_FOCUS_ID)));
                }
                return;
            }
        }
        let (ctrl, shift, alt) = ctx.input(|i| {
            (i.modifiers.ctrl || i.modifiers.command, i.modifiers.shift, i.modifiers.alt)
        });
        let key = ctx.input(|i| {
            for k in [
                egui::Key::Escape,
                egui::Key::Delete,
                egui::Key::Enter,
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::A,
                egui::Key::I,
                egui::Key::F5,
                egui::Key::F6,
                egui::Key::C,
            ] {
                if i.key_pressed(k) {
                    return Some(k);
                }
            }
            None
        });
        let Some(key) = key else { return };
        match key {
            egui::Key::Escape => out.close = true,
            egui::Key::ArrowUp if !self.search_focused => self.move_cursor(-1, shift, ctrl),
            egui::Key::ArrowDown if !self.search_focused => self.move_cursor(1, shift, ctrl),
            egui::Key::A if ctrl && !self.search_focused => {
                for r in &self.results {
                    self.selected.insert(path_key(&r.path));
                }
            }
            egui::Key::I if ctrl && !self.search_focused => {
                let all: Vec<String> = self.results.iter().map(|r| path_key(&r.path)).collect();
                let old = self.selected.clone();
                self.selected.clear();
                for k in all {
                    if !old.contains(&k) {
                        self.selected.insert(k);
                    }
                }
            }
            egui::Key::Delete if !self.search_focused => {
                let items = self.selected_paths();
                if !items.is_empty() {
                    out.delete = Some((items, shift));
                }
            }
            egui::Key::Enter if !self.search_focused => {
                let path = self
                    .cursor
                    .and_then(|i| self.results.get(i))
                    .or_else(|| self.results.iter().find(|r| self.selected.contains(&path_key(&r.path))))
                    .map(|r| PathBuf::from(&r.path));
                if let Some(p) = path {
                    out.open = Some(p);
                }
            }
            egui::Key::F5 if !self.search_focused => {
                let items = self.selected_paths();
                if !items.is_empty() {
                    out.transfer = Some((items, false));
                }
            }
            egui::Key::F6 if !self.search_focused => {
                let items = self.selected_paths();
                if !items.is_empty() {
                    out.transfer = Some((items, true));
                }
            }
            egui::Key::C if ctrl && !self.search_focused => {
                let items = self.selected_paths();
                if !items.is_empty() {
                    out.copy_path = Some(items);
                }
            }
            _ => {}
        }
        let _ = alt;
    }

    /// Set the initial query (used by the built-in `--screenshot` self-check).
    pub fn set_query(&mut self, query: String) {
        self.input = query;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        // Load the persisted snapshot only when the window is actually opened.
        self.store.ensure_loaded();
        let gen = self.store.generation();
        let sig = self.query_signature();
        // Only reset the debounce clock when the text actually changes, not on
        // every frame while waiting for the debounce to expire.
        if self.input != self.last_seen_input {
            self.last_seen_input = self.input.clone();
            self.last_input_at = Instant::now();
        }
        // Chinese IME commits the phrase with CompositionEnd rather than a key
        // event; treat that as an immediate query commit.
        let ime_committed = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Ime(egui::ImeEvent::Commit(_))))
        });
        if ime_committed && sig != self.recomputed_for {
            self.last_input_at = Instant::now() - Duration::from_millis(70);
        }
        if should_recompute(
            gen,
            self.last_gen,
            &sig,
            &self.recomputed_for,
            self.last_input_at.elapsed(),
        ) {
            self.recompute();
        }
        self.handle_shortcuts(ctx, out);

        let status = self.store.status();
        let mut open = true;
        let (default, minimum, available) =
            crate::tools::dialog_size(ctx, [1000.0, 630.0], [640.0, 420.0]);
        let en = crate::lang::cur() == crate::lang::Lang::En;
        let admin = crate::elevate::is_elevated();
        let auto = self.store.auto_update();
        let busy = status.phase == IndexPhase::Scanning
            || status.phase == IndexPhase::LoadingCache;
        // Show the update policy in the title and status bar: by default the
        // index is a manual snapshot, with no background disk I/O.
        let mode_title = if auto {
            bi("低频自动更新索引", "Low-frequency auto index")
        } else {
            bi("手动更新索引", "Manual index")
        };
        constrain_window(
            egui::Window::new(format!(
                "{} · {}",
                bi("全盘极速搜索", "Fast Full-Disk Search"),
                mode_title
            ))
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            let full = ui.max_rect();
            let header_rect = Rect::from_min_max(
                full.min,
                egui::pos2(full.right(), full.top() + 132.0),
            );
            let status_rect = Rect::from_min_max(
                egui::pos2(full.left(), header_rect.bottom() + 2.0),
                egui::pos2(full.right(), header_rect.bottom() + 24.0),
            );
            let table_rect = Rect::from_min_max(
                egui::pos2(full.left(), status_rect.bottom() + 2.0),
                egui::pos2(full.right(), full.bottom() - 30.0),
            );
            let footer_rect = Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 28.0),
                full.right_bottom(),
            );

            ui.allocate_ui_at_rect(header_rect, |ui| {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.input)
                            .hint_text(bi("输入文件名或路径中的关键字，回车立即搜索…", "Type a keyword in the name or path, press Enter to search..."))
                            .desired_width(ui.available_width() - 76.0)
                            .font(egui::TextStyle::Heading),
                    );
                    self.search_focused = resp.has_focus();
                    if self.focus_search {
                        resp.request_focus();
                        self.focus_search = false;
                    }
                    if ui.button(bi("清空", "Clear")).clicked() {
                        self.input.clear();
                        self.focus_search = true;
                    }
                    if status.phase == IndexPhase::Scanning || status.phase == IndexPhase::LoadingCache {
                        ui.add(egui::Spinner::new().size(16.0));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.include_dirs, bi("包含文件夹", "Include folders"));
                    ui.checkbox(&mut self.case_sensitive, bi("区分大小写", "Match case"));
                    ui.checkbox(
                        &mut self.scope_to_pane,
                        bi("仅当前窗格目录", "Current folder only"),
                    )
                    .on_hover_text(bi("限定在活动窗格当前文件夹及其子目录中搜索", "Search inside the active pane's folder and subfolders"));
                    ui.separator();
                    let mut auto = self.store.auto_update();
                    if ui
                        .checkbox(&mut auto, bi("自动更新索引", "Auto-update index"))
                        .on_hover_text(bi(
                            "默认关闭，不后台扫盘；开启后低频增量更新（USN 10 秒 / 目录 120 秒）",
                            "Off by default: no background disk I/O. When on, low-frequency deltas (USN 10 s / directory 120 s)",
                        ))
                        .clicked()
                    {
                        self.store.set_auto_update(auto);
                    }
                    ui.separator();
                    if busy {
                        if ui.button(bi("停止更新", "Stop update")).clicked() {
                            self.store.stop();
                        }
                        ui.add(egui::Spinner::new().size(14.0));
                    } else if ui
                        .button(bi("更新索引", "Update index"))
                        .on_hover_text(bi(
                            "增量扫描所选磁盘并保存快照；不自动后台运行",
                            "Incrementally scan the selected drive(s) and save a snapshot; never runs in the background",
                        ))
                        .clicked()
                    {
                        let roots = self.update_root.clone().map(|r| vec![r]);
                        self.store.request_refresh(false, roots);
                    }
                    let chosen = self
                        .update_root
                        .clone()
                        .unwrap_or_else(|| bi("全部磁盘", "All drives").to_string());
                    egui::ComboBox::from_id_salt("index_update_root")
                        .selected_text(chosen)
                        .width(104.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.update_root,
                                None,
                                bi("全部磁盘", "All drives"),
                            );
                            for root in &self.available_roots {
                                ui.selectable_value(
                                    &mut self.update_root,
                                    Some(root.clone()),
                                    root.as_str(),
                                );
                            }
                        })
                        .response
                        .on_hover_text(bi("选择「更新索引」要扫描的磁盘", "Drive(s) scanned by Update index"));
                    if ui.button(bi("重建索引", "Rebuild index")).clicked() {
                        self.rebuild_confirm = true;
                    }
                    if self.rebuild_confirm {
                        if ui.button(bi("确认重建", "Confirm")).clicked() {
                            self.store.rebuild();
                            self.rebuild_confirm = false;
                        }
                        if ui.button(bi("取消", "Cancel")).clicked() {
                            self.rebuild_confirm = false;
                        }
                    }
                });
                ui.separator();
                let sel = self.selected.len();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(bi("全选", "Select all")).clicked() {
                        for r in &self.results {
                            self.selected.insert(path_key(&r.path));
                        }
                    }
                    if ui.button(bi("反选", "Invert")).clicked() {
                        let all: Vec<String> = self.results.iter().map(|r| path_key(&r.path)).collect();
                        let old = self.selected.clone();
                        self.selected.clear();
                        for k in all {
                            if !old.contains(&k) {
                                self.selected.insert(k);
                            }
                        }
                    }
                    if ui.button(bi("取消选择", "Clear selection")).clicked() {
                        self.selected.clear();
                    }
                    ui.label(format!("{} / {}", sel, self.results.len()));
                    ui.separator();
                    let enabled = sel > 0;
                    let selected_items = self.selected_paths();
                    if ui.add_enabled(enabled, egui::Button::new(bi("打开", "Open"))).clicked() {
                        if let Some(p) = selected_items.first() {
                            out.open = Some(p.clone());
                        }
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("定位到文件", "Locate in pane"))).clicked() {
                        if let Some(p) = selected_items.first() {
                            out.navigate = Some(p.clone());
                        }
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("资源管理器中显示", "Reveal in Explorer"))).clicked() {
                        if let Some(p) = selected_items.first() {
                            out.reveal = Some(p.clone());
                        }
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("复制到另一窗格", "Copy to other pane"))).clicked() {
                        out.transfer = Some((selected_items.clone(), false));
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("移动到另一窗格", "Move to other pane"))).clicked() {
                        out.transfer = Some((selected_items.clone(), true));
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("删除", "Delete"))).clicked() {
                        out.delete = Some((selected_items.clone(), false));
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("永久删除", "Delete permanently"))).clicked() {
                        out.delete = Some((selected_items.clone(), true));
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("复制路径", "Copy path"))).clicked() {
                        out.copy_path = Some(selected_items.clone());
                    }
                    if ui.add_enabled(enabled, egui::Button::new(bi("属性", "Properties"))).clicked() {
                        out.properties = Some(selected_items);
                    }
                });
            });

            ui.allocate_ui_at_rect(status_rect, |ui| {
                ui.horizontal(|ui| {
                    // Visible mode indicator; clicking it toggles admin/normal
                    // mode just like the button in the top menu bar.
                    let badge = if admin {
                        egui::Button::new(
                            egui::RichText::new(bi("✓ 管理员模式", "✓ Admin mode"))
                                .small()
                                .strong(),
                        )
                        .fill(crate::ui::ACCENT())
                    } else {
                        egui::Button::new(
                            egui::RichText::new(bi("⬆ 普通模式", "⬆ Normal mode"))
                                .small()
                                .strong(),
                        )
                    };
                    let tip = if admin {
                        bi(
                            "管理员模式：更新索引时可用 NTFS USN 加速；点击切换回普通模式",
                            "Admin mode: NTFS USN speeds up manual updates; click to switch to normal mode",
                        )
                    } else {
                        bi(
                            "普通模式：目录时间戳增量扫描；点击切换到管理员模式以启用 NTFS USN 加速",
                            "Normal mode: directory mtime scan; click to switch to admin mode for NTFS USN acceleration",
                        )
                    };
                    if ui.add(badge).on_hover_text(tip).clicked() {
                        out.switch_privilege_mode = true;
                    }
                    let phase = match status.phase {
                        IndexPhase::Ready => bi("快照就绪", "Snapshot ready"),
                        IndexPhase::Scanning => bi("正在更新", "Updating"),
                        IndexPhase::LoadingCache => bi("加载缓存", "Loading cache"),
                        IndexPhase::Error => bi("索引异常", "Index error"),
                        IndexPhase::Idle => bi("未建立索引", "No index"),
                    };
                    ui.label(format!(
                        "{} {} · {} {} · {}",
                        status.entries,
                        bi("项已索引", "indexed"),
                        self.results.len(),
                        bi("个结果", "results"),
                        phase,
                    ));
                    if status.usn {
                        ui.label(egui::RichText::new("USN").small().strong());
                    }
                    if auto {
                        ui.label(
                            egui::RichText::new(bi("自动更新已开启", "Auto-update on"))
                                .small()
                                .strong(),
                        );
                    }
                    if let Some(t) = status.last_refresh {
                        let secs = t.elapsed().as_secs();
                        let ago = if secs < 60 {
                            format!("{secs}s")
                        } else if secs < 3600 {
                            format!("{}m", secs / 60)
                        } else {
                            format!("{}h", secs / 3600)
                        };
                        let ago_label = if crate::lang::cur() == crate::lang::Lang::En {
                            format!("· updated {ago} ago")
                        } else {
                            format!("· {ago}前更新")
                        };
                        ui.label(
                            egui::RichText::new(ago_label)
                                .small()
                                .color(crate::ui::TEXT_DIM()),
                        );
                    }
                    if !status.note.is_empty() {
                        let refreshed = status
                            .last_refresh
                            .map(|t| format!("{}s ago", t.elapsed().as_secs()))
                            .unwrap_or_default();
                        let detail = format!(
                            "{} · {} · {} MB · {}",
                            status.roots.join(" "),
                            status.dirs,
                            (status.cache_bytes as f64 / 1_000_000.0).round() as u64,
                            refreshed,
                        );
                        ui.label(
                            egui::RichText::new(&status.note)
                                .small()
                                .color(crate::ui::TEXT_DIM()),
                        )
                        .on_hover_text(detail);
                    }
                });
            });

            ui.allocate_ui_at_rect(table_rect, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    let inner = ui.available_rect_before_wrap();
                    let check_w = 24.0;
                    let header_h = 24.0;
                    let cols = [SortColumn::Name, SortColumn::Directory, SortColumn::Modified, SortColumn::Type, SortColumn::Size];
                    let text_area = (inner.width() - check_w - 8.0).max(120.0);
                    let widths: Vec<f32> = cols.iter().map(|c| text_area * c.weight()).collect();

                    // Sortable header row.
                    let header = Rect::from_min_size(inner.min, Vec2::new(inner.width(), header_h));
                    ui.painter().rect_filled(
                        header,
                        crate::ui::cr(0),
                        crate::theme::current().dialog_bar,
                    );
                    ui.allocate_ui_at_rect(header, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            ui.add_sized([check_w, header_h], egui::Label::new(""));
                            for (col, w) in cols.iter().zip(widths.iter()) {
                                let active = self.sort == *col;
                                let arrow = if active {
                                    if self.asc { " ▲" } else { " ▼" }
                                } else {
                                    ""
                                };
                                let name = if en { col.en_label() } else { col.label() };
                                let resp = ui.add_sized(
                                    [*w, header_h],
                                    egui::Button::new(format!("{name}{arrow}")).frame(false),
                                );
                                if resp.clicked() {
                                    if self.sort == *col {
                                        self.asc = !self.asc;
                                    } else {
                                        self.sort = *col;
                                        self.asc = true;
                                    }
                                    sort_results(&mut self.results, self.sort, self.asc);
                                }
                            }
                        });
                    });

                    let body = Rect::from_min_max(
                        egui::pos2(inner.left(), header.bottom()),
                        inner.right_bottom(),
                    );
                    // Focus target for keyboard navigation once Enter commits
                    // a keyword from the search box.
                    ui.interact(
                        Rect::from_min_size(body.min, Vec2::ZERO),
                        egui::Id::new(RESULTS_FOCUS_ID),
                        Sense::click(),
                    );
                    if self.input.trim().is_empty() {
                        ui.allocate_ui_at_rect(body, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    egui::RichText::new(bi(
                                        "输入文件名或路径中的关键字，回车立即搜索（也可稍候自动显示结果）。\n默认不后台扫盘，点击「更新索引」获取最新文件；结果较多时可用鼠标滚轮或滚动条浏览，点击列标题排序，Ctrl/Shift 多选后可删除、复制或移动。",
                                        "Type a keyword in a file name or path and press Enter to search instantly.\nNo background scan by default; click \"Update index\" to refresh. Scroll with the wheel or scrollbar, click column headers to sort, Ctrl/Shift for multi-select.",
                                    ))
                                    .color(crate::ui::TEXT_DIM()),
                                );
                            });
                        });
                    } else if self.results.is_empty() && !busy {
                        ui.allocate_ui_at_rect(body, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    egui::RichText::new(bi(
                                        "未找到匹配项。可换个关键字，或点击「更新索引」刷新快照。",
                                        "No matches. Try another keyword, or click \"Update index\" to refresh the snapshot.",
                                    ))
                                    .color(crate::ui::TEXT_DIM()),
                                );
                            });
                        });
                    } else {
                        // show_rows uses `item_spacing.y` as part of its row
                        // pitch; keep it zero so virtualized rows stay exactly
                        // ROW_H tall and the scrollbar maps 1:1 to the list.
                        let old_spacing = ui.spacing().item_spacing;
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical()
                            .id_salt("fast_search_results")
                            .auto_shrink([false, false])
                            .show_rows(ui, ROW_H, self.results.len(), |ui, range| {
                                let mut row_top = ui.max_rect().top();
                                for i in range {
                                    let r = self.results[i].clone();
                                    let key = path_key(&r.path);
                                    let is_sel = self.selected.contains(&key);
                                    let row_rect = Rect::from_min_max(
                                        egui::pos2(body.left(), row_top),
                                        egui::pos2(body.right(), row_top + ROW_H),
                                    );
                                    row_top += ROW_H;
                                    let resp = ui.interact(row_rect, ui.id().with(("fs_row", i)), Sense::click());
                                    let bg = if is_sel {
                                        crate::theme::current().dialog_accent
                                    } else if i % 2 == 1 {
                                        crate::ui::BG_WINDOW()
                                    } else {
                                        crate::theme::current().dialog_bar
                                    };
                                    ui.painter().rect_filled(row_rect, crate::ui::cr(0), bg);
                                    if resp.clicked() {
                                        let mods = ui.input(|inp| inp.modifiers);
                                        self.set_selection(i, mods);
                                    }
                                    if resp.double_clicked() {
                                        out.open = Some(PathBuf::from(&r.path));
                                    }
                                    ui.allocate_ui_at_rect(row_rect, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                                            let mut checked = is_sel;
                                            if ui
                                                .add_sized([check_w, ROW_H], egui::Checkbox::new(&mut checked, ""))
                                                .clicked()
                                            {
                                                let mut mods = ui.input(|inp| inp.modifiers);
                                                mods.ctrl = true;
                                                self.set_selection(i, mods);
                                            }
                                            let ext = r.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
                                            let ink = crate::colorize::tint(
                                                ext,
                                                r.is_dir,
                                                crate::theme::is_dark(),
                                                true,
                                            )
                                            .unwrap_or_else(crate::ui::TEXT);
                                            let cells = [
                                                r.name.clone(),
                                                r.parent.clone(),
                                                format_time(filetime_to_systemtime(r.modified)),
                                                type_label(&r),
                                                if r.is_dir {
                                                    "<DIR>".to_string()
                                                } else {
                                                    format_size_auto(r.size)
                                                },
                                            ];
                                            for (cell, w) in cells.iter().zip(widths.iter()) {
                                                ui.add_sized(
                                                    [*w, ROW_H],
                                                    egui::Label::new(egui::RichText::new(cell.as_str()).color(ink)).truncate(),
                                                );
                                            }
                                        });
                                    });
                                }
                            });
                        ui.spacing_mut().item_spacing = old_spacing;
                    }
                });
            });

            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(bi(
                            "搜索框 Enter 立即搜索 · 列表 Enter 打开 · ↑↓ 选择 · Ctrl/Shift+单击多选 · Del 删除 · F5/F6 复制/移动 · Ctrl+A 全选",
                            "Search box Enter: search · List Enter: open · ↑↓: navigate · Ctrl/Shift+click: multi-select · Del: delete · F5/F6: copy/move · Ctrl+A: select all",
                        ))
                        .small()
                        .color(crate::ui::TEXT_DIM()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(bi("关闭", "Close")).clicked() {
                            out.close = true;
                        }
                    });
                });
            });
        });
        if !open {
            out.close = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str, size: u64, modified: u64) -> SearchResult {
        SearchResult::from_entry(&crate::fast_search::IndexEntry::new(
            path.to_string(),
            false,
            size,
            modified,
        ))
    }

    #[test]
    fn sorting_by_name_directory_size_time_and_type() {
        let mut v = vec![
            hit(r"C:\B\z.txt", 100, 30),
            hit(r"C:\A\a.pdf", 900, 10),
            hit(r"C:\A\b.txt", 20, 20),
        ];
        sort_results(&mut v, SortColumn::Name, true);
        assert_eq!(v[0].name, "a.pdf");
        sort_results(&mut v, SortColumn::Name, false);
        assert_eq!(v[0].name, "z.txt");
        sort_results(&mut v, SortColumn::Directory, true);
        assert_eq!(v[2].parent, r"C:\B");
        sort_results(&mut v, SortColumn::Size, true);
        assert_eq!(v[0].size, 20);
        sort_results(&mut v, SortColumn::Size, false);
        assert_eq!(v[0].size, 900);
        sort_results(&mut v, SortColumn::Modified, true);
        assert_eq!(v[0].modified, 10);
        sort_results(&mut v, SortColumn::Type, true);
        assert_eq!(v[0].name, "a.pdf");
    }

    #[test]
    fn query_recompute_waits_for_debounce_but_never_stalls() {
        let old = "小星\x1ffalse\x1ffalse\x1ffalse\x1fC:\\";
        let new = "小星星\x1ffalse\x1ffalse\x1ffalse\x1fC:\\";
        assert!(!should_recompute(1, 1, new, old, Duration::from_millis(10)));
        assert!(should_recompute(1, 1, new, old, Duration::from_millis(70)));
        assert!(!should_recompute(1, 1, old, old, Duration::from_secs(10)));
        // Index generation changes always recompute immediately.
        assert!(should_recompute(2, 1, old, old, Duration::ZERO));
    }

    #[test]
    fn query_signature_includes_typing_and_filters() {
        let mut dlg = FastSearchDialog::new(
            FastIndexStore::new(),
            PathBuf::from(r"C:\Work"),
        );
        let base = dlg.query_signature();
        dlg.input = "小星星".into();
        assert_ne!(dlg.query_signature(), base);
        let typed = dlg.query_signature();
        dlg.include_dirs = true;
        assert_ne!(dlg.query_signature(), typed);
        let with_dirs = dlg.query_signature();
        dlg.scope_to_pane = true;
        assert_ne!(dlg.query_signature(), with_dirs);
    }
}
