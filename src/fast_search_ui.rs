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
const CUSTOM_FOLDER_FOCUS_ID: &str = "fast_search_custom_folder";

/// Search scope is independent of the index update scope: the index itself is
/// a full-disk snapshot, while a query can be narrowed to a drive, an explicit
/// folder, or the active pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchScope {
    AllDrives,
    Drive(String),
    Folder,
    ActivePane,
}

fn normalize_prefix(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let s = s.trim_end_matches('\\');
    if s.is_empty() {
        return None;
    }
    Some(format!("{}\\", s.to_ascii_lowercase()))
}

impl SearchScope {
    fn prefix(&self, active_pane: &PathBuf, custom_folder: &str) -> Option<String> {
        match self {
            Self::AllDrives => None,
            Self::Drive(d) => normalize_prefix(d),
            Self::Folder => normalize_prefix(custom_folder),
            Self::ActivePane => normalize_prefix(&active_pane.to_string_lossy()),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::AllDrives => bi("全部磁盘", "All drives").to_string(),
            Self::Drive(d) => format!("{} {}", bi("指定盘", "Drive"), d),
            Self::Folder => bi("指定目录", "Custom folder").to_string(),
            Self::ActivePane => bi("活动窗格", "Active pane").to_string(),
        }
    }
}

pub struct FastSearchDialog {
    store: FastIndexStore,
    input: String,
    case_sensitive: bool,
    include_dirs: bool,
    /// Independent search scope (all drives / one drive / custom folder / active pane).
    search_scope: SearchScope,
    custom_folder: String,
    active_pane: PathBuf,
    results: Vec<SearchResult>,
    selected: HashSet<String>,
    cursor: Option<usize>,
    sort: SortColumn,
    asc: bool,
    focus_search: bool,
    search_focused: bool,
    ime_composing: bool,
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
            search_scope: SearchScope::AllDrives,
            custom_folder: String::new(),
            active_pane: pane_path,
            results: Vec::new(),
            selected: HashSet::new(),
            cursor: None,
            sort: SortColumn::Name,
            asc: true,
            focus_search: true,
            search_focused: false,
            ime_composing: false,
            last_gen: u64::MAX,
            last_input_at: Instant::now(),
            last_seen_input: String::new(),
            recomputed_for: String::new(),
            rebuild_confirm: false,
            update_root: None,
            available_roots,
        }
    }

    /// Keep the "Active pane" scope in sync with the main window.
    pub fn set_active_pane(&mut self, path: PathBuf) {
        if self.active_pane != path {
            self.active_pane = path;
            self.last_input_at = Instant::now() - Duration::from_millis(70);
        }
    }

    fn query_object(&self) -> FastQuery {
        let scope = self
            .search_scope
            .prefix(&self.active_pane, &self.custom_folder);
        FastQuery::new(
            self.input.clone(),
            self.case_sensitive,
            self.include_dirs,
            scope,
        )
    }

    /// All inputs that affect the result set, so toggling a filter or changing
    /// the search scope also invalidates the cached results.
    fn query_signature(&self) -> String {
        let folder = match self.search_scope {
            SearchScope::Folder => self.custom_folder.as_str(),
            _ => "",
        };
        format!(
            "{}\x1f{}\x1f{}\x1f{}\x1f{}",
            self.input,
            self.case_sensitive,
            self.include_dirs,
            self.search_scope
                .prefix(&self.active_pane, &self.custom_folder)
                .unwrap_or_default(),
            folder
        )
    }

    fn choose_scope(&mut self, scope: SearchScope) {
        if self.search_scope != scope {
            self.search_scope = scope;
            self.last_input_at = Instant::now() - Duration::from_millis(70);
        }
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

    fn handle_shortcuts(&mut self, ctx: &egui::Context, out: &mut ToolOutput, ime_active: bool) {
        // Never intercept keys while an IME is composing: Enter confirms the
        // candidate, and stealing focus here kills Chinese input.
        if ime_active {
            return;
        }
        if self.search_focused {
            // In the search box, Ctrl+A / arrows / Delete belong to the text edit.
            let ctrl_a = ctx.input(|i| {
                i.key_pressed(egui::Key::A) && (i.modifiers.ctrl || i.modifiers.command)
            });
            if ctrl_a {
                return;
            }
            // Enter commits the keyword immediately without changing focus, so
            // the user can keep typing Chinese in the same box. Tab moves focus
            // to the result list for Arrow / Enter navigation.
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.recompute();
                return;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new(RESULTS_FOCUS_ID)));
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

    /// Whether a text field inside this window owns the keyboard. Used by the
    /// native shortcut guard so Ctrl+C/X/V still copy text inside the search
    /// and custom-folder boxes while working on result rows.
    pub fn text_field_focused(&self, ctx: &egui::Context) -> bool {
        self.search_focused
            || ctx.memory(|m| m.focused())
                == Some(egui::Id::new(CUSTOM_FOLDER_FOCUS_ID))
    }

    /// Set the initial query (used by the built-in `--screenshot` self-check).
    pub fn set_query(&mut self, query: String) {
        self.input = query;
    }

    /// Set the initial scope (used by the built-in `--screenshot` self-check).
    pub fn set_scope(&mut self, scope: SearchScope) {
        self.choose_scope(scope);
    }

    pub fn set_custom_folder(&mut self, folder: String) {
        self.custom_folder = folder;
        self.last_input_at = Instant::now() - Duration::from_millis(70);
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
        // Track IME composition so shortcuts never steal the caret while a
        // Chinese candidate is being confirmed.
        let (composing, ime_committed) = ctx.input(|i| {
            crate::ime::ime_state_from_events(&i.events, self.ime_composing)
        });
        self.ime_composing = composing;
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
        self.handle_shortcuts(ctx, out, composing || ime_committed);

        let status = self.store.status();
        let mut open = true;
        let (default, minimum, available) =
            crate::tools::dialog_size(ctx, [1040.0, 680.0], [680.0, 460.0]);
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
            // Long notes or paths must never stretch the resizable window.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let full = ui.max_rect();
            let search_h = if matches!(self.search_scope, SearchScope::Folder) {
                128.0
            } else {
                98.0
            };
            let index_h = 62.0;
            let action_h = 30.0;
            let status_h = 22.0;
            let footer_h = 28.0;

            let search_rect = Rect::from_min_max(
                full.min,
                egui::pos2(full.right(), full.top() + search_h),
            );
            let index_rect = Rect::from_min_max(
                egui::pos2(full.left(), search_rect.bottom() + 3.0),
                egui::pos2(full.right(), search_rect.bottom() + 3.0 + index_h),
            );
            let action_rect = Rect::from_min_max(
                egui::pos2(full.left(), index_rect.bottom() + 3.0),
                egui::pos2(full.right(), index_rect.bottom() + 3.0 + action_h),
            );
            let status_rect = Rect::from_min_max(
                egui::pos2(full.left(), action_rect.bottom() + 2.0),
                egui::pos2(full.right(), action_rect.bottom() + 2.0 + status_h),
            );
            let table_rect = Rect::from_min_max(
                egui::pos2(full.left(), status_rect.bottom() + 2.0),
                egui::pos2(full.right(), full.bottom() - footer_h - 2.0),
            );
            let footer_rect = Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - footer_h),
                full.right_bottom(),
            );

            // ---- Search scope section -------------------------------------
            ui.allocate_ui_at_rect(search_rect, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                let bar = Rect::from_min_size(search_rect.min, Vec2::new(search_rect.width(), 20.0));
                ui.painter().rect_filled(bar, crate::ui::cr(0), crate::theme::current().dialog_bar);
                ui.allocate_ui_at_rect(bar, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(bi("搜索范围区", "Search scope"))
                                .small()
                                .strong()
                                .color(crate::ui::ACCENT()),
                        );
                        ui.label(
                            egui::RichText::new(bi(
                                "决定结果显示范围，不改变已建立的索引",
                                "Narrows results without changing the saved index",
                            ))
                            .small()
                            .color(crate::ui::TEXT_DIM()),
                        );
                    });
                });
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    let id = ui.next_auto_id();
                    let width = ui.available_width() - 76.0;
                    let resp = crate::text_menu::singleline(ui, id, &mut self.input, |e| {
                        e.hint_text(bi(
                            "输入文件名或路径中的关键字，回车立即搜索…",
                            "Type a keyword in the name or path, press Enter to search...",
                        ))
                        .desired_width(width)
                        .font(egui::TextStyle::Heading)
                    });
                    self.search_focused = resp.has_focus();
                    if self.focus_search {
                        resp.request_focus();
                        self.focus_search = false;
                    }
                    if ui.button(bi("清空", "Clear")).clicked() {
                        self.input.clear();
                        self.focus_search = true;
                    }
                    if busy {
                        ui.add(egui::Spinner::new().size(16.0));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(bi("搜索范围：", "Search in:")).small().strong());
                    let mut scope = self.search_scope.clone();
                    egui::ComboBox::from_id_salt("fast_search_scope")
                        .selected_text(scope.label())
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut scope,
                                SearchScope::AllDrives,
                                bi("全部磁盘", "All drives"),
                            );
                            for root in &self.available_roots {
                                ui.selectable_value(
                                    &mut scope,
                                    SearchScope::Drive(root.clone()),
                                    format!("{} {}", bi("指定盘", "Drive"), root),
                                );
                            }
                            ui.selectable_value(
                                &mut scope,
                                SearchScope::Folder,
                                bi("指定目录", "Custom folder"),
                            );
                            ui.selectable_value(
                                &mut scope,
                                SearchScope::ActivePane,
                                bi("活动窗格", "Active pane"),
                            );
                        })
                        .response
                        .on_hover_text(bi(
                            "限定搜索结果所在范围；与下方「更新范围」相互独立",
                            "Limits result locations; independent of the index update scope below",
                        ));
                    self.choose_scope(scope);
                    ui.checkbox(&mut self.include_dirs, bi("包含文件夹", "Include folders"));
                    ui.checkbox(&mut self.case_sensitive, bi("区分大小写", "Match case"));
                    ui.label(
                        egui::RichText::new(bi("当前窗格：", "Active pane:"))
                            .small()
                            .color(crate::ui::TEXT_DIM()),
                    );
                    ui.label(
                        egui::RichText::new(self.active_pane.display().to_string())
                            .small()
                            .color(crate::ui::TEXT_DIM()),
                    )
                    .on_hover_text(bi(
                        "当前活动窗格目录；“活动窗格”搜索范围与“取活动窗格”均使用此路径",
                        "Current active pane folder, used by the Active pane scope and Use active pane",
                    ));
                });
                if matches!(self.search_scope, SearchScope::Folder) {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(bi("指定目录：", "Folder:")).small().strong());
                        let w = (ui.available_width() - 110.0).max(120.0);
                        let id = egui::Id::new(CUSTOM_FOLDER_FOCUS_ID);
                        crate::text_menu::field_with_menu(
                            ui,
                            id,
                            &mut self.custom_folder,
                            false,
                            |ui, v| {
                                ui.add_sized(
                                    [w, 20.0],
                                    egui::TextEdit::singleline(v)
                                        .id(id)
                                        .hint_text(bi("输入完整目录路径，如 D:\\图书", "Enter a full folder path, e.g. D:\\Books")),
                                )
                            },
                        );
                        if ui.button(bi("取活动窗格", "Use active pane")).clicked() {
                            self.custom_folder = self.active_pane.to_string_lossy().into_owned();
                            self.last_input_at = Instant::now() - Duration::from_millis(70);
                        }
                    });
                }
            });

            // ---- Index scope section --------------------------------------
            ui.allocate_ui_at_rect(index_rect, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                let bar = Rect::from_min_size(index_rect.min, Vec2::new(index_rect.width(), 20.0));
                ui.painter().rect_filled(bar, crate::ui::cr(0), crate::theme::current().dialog_bar);
                ui.allocate_ui_at_rect(bar, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(bi("索引范围区", "Index scope"))
                                .small()
                                .strong()
                                .color(crate::ui::ACCENT()),
                        );
                        ui.label(
                            egui::RichText::new(bi(
                                "索引为全盘快照；「更新范围」只决定本次刷新哪些盘，不影响搜索范围",
                                "Full-disk snapshot; update scope only chooses which drives to refresh, not the search scope",
                            ))
                            .small()
                            .color(crate::ui::TEXT_DIM()),
                        );
                    });
                });
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    if busy {
                        if ui.button(bi("停止更新", "Stop update")).clicked() {
                            self.store.stop();
                        }
                        ui.add(egui::Spinner::new().size(14.0));
                    } else if ui
                        .button(bi("更新索引", "Update index"))
                        .on_hover_text(bi(
                            "增量扫描所选磁盘并合并进全盘快照；不自动后台运行",
                            "Incrementally refresh the selected drive(s) and merge into the full-disk snapshot",
                        ))
                        .clicked()
                    {
                        let roots = self.update_root.clone().map(|r| vec![r]);
                        self.store.request_refresh(false, roots);
                    }
                    ui.label(egui::RichText::new(bi("更新范围：", "Update:")).small().strong());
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
            });

            ui.allocate_ui_at_rect(action_rect, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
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
                // Single-line status bar: truncate instead of extending the
                // window width when the index note or phase text changes.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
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
                    if !status.roots.is_empty() {
                        let roots = status.roots.join(" ");
                        ui.label(
                            egui::RichText::new(bi(
                                &format!("· 索引盘 {roots}"),
                                &format!("· indexed drives {roots}"),
                            ))
                            .small()
                            .color(crate::ui::TEXT_DIM()),
                        );
                    }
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
                                        "输入文件名或路径中的关键字，回车立即搜索（也可稍候自动显示结果）。\n上方「搜索范围区」决定结果显示在全盘、指定盘、指定目录还是活动窗格；「索引范围区」负责维护全盘快照，两者互不干扰。结果较多时可用滚轮或滚动条浏览，点击列标题排序，Ctrl/Shift 多选后可删除、复制或移动。",
                                        "Type a keyword in a file name or path and press Enter to search instantly.\n\"Search scope\" above limits results to all drives, one drive, a custom folder or the active pane; \"Index scope\" maintains the full-disk snapshot independently. Scroll with the wheel or scrollbar, click column headers to sort, Ctrl/Shift for multi-select.",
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
                                        "未找到匹配项。可换个关键字、放宽「搜索范围」，或在「索引范围区」点击「更新索引」刷新快照。",
                                        "No matches. Try another keyword, widen the search scope, or click \"Update index\" in the index scope section.",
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
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(bi(
                            "搜索框 Enter 立即搜索 · Tab 切到结果列表 · 列表 Enter 打开 · ↑↓ 选择 · Ctrl/Shift+单击多选 · Del 删除 · F5/F6 复制/移动 · Ctrl+A 全选",
                            "Search box Enter: search · Tab: focus results · List Enter: open · ↑↓: navigate · Ctrl/Shift+click: multi-select · Del: delete · F5/F6: copy/move · Ctrl+A: select all",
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
        let old = "小星\x1ffalse\x1ffalse\x1f\x1f";
        let new = "小星星\x1ffalse\x1ffalse\x1f\x1f";
        assert!(!should_recompute(1, 1, new, old, Duration::from_millis(10)));
        assert!(should_recompute(1, 1, new, old, Duration::from_millis(70)));
        assert!(!should_recompute(1, 1, old, old, Duration::from_secs(10)));
        // Index generation changes always recompute immediately.
        assert!(should_recompute(2, 1, old, old, Duration::ZERO));
    }

    #[test]
    fn query_signature_includes_typing_filters_and_search_scope() {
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
        dlg.choose_scope(SearchScope::ActivePane);
        assert_ne!(dlg.query_signature(), with_dirs);
        let pane = dlg.query_signature();
        dlg.choose_scope(SearchScope::Drive(r"D:\".into()));
        assert_ne!(dlg.query_signature(), pane);
        dlg.choose_scope(SearchScope::Folder);
        let empty_folder = dlg.query_signature();
        dlg.choose_scope(SearchScope::AllDrives);
        // An empty custom folder falls back to the whole snapshot.
        assert_eq!(empty_folder, dlg.query_signature());
        dlg.choose_scope(SearchScope::Folder);
        dlg.set_custom_folder(r"D:\图书".into());
        assert_ne!(dlg.query_signature(), empty_folder);
    }

    #[test]
    fn search_scope_prefix_is_independent_of_index_update_scope() {
        let pane = PathBuf::from(r"D:\图书工具集");
        assert_eq!(SearchScope::AllDrives.prefix(&pane, ""), None);
        assert_eq!(
            SearchScope::Drive(r"D:\".into()).prefix(&pane, ""),
            Some(r"d:\".into())
        );
        assert_eq!(
            SearchScope::Folder.prefix(&pane, r"D:\图书"),
            Some(r"d:\图书\".into())
        );
        assert_eq!(
            SearchScope::ActivePane.prefix(&pane, ""),
            Some(r"d:\图书工具集\".into())
        );
        // Drive / folder prefixes must not match similarly named siblings.
        assert!(!r"d:\图书工具集\x.txt"
            .starts_with(SearchScope::Folder.prefix(&pane, r"D:\图书").unwrap().as_str()));
    }

    #[test]
    fn ime_composition_suppresses_shortcuts_until_commit() {
        let mut composing = false;
        let (c, committed) = crate::ime::ime_state_from_events(&[egui::Event::Ime(egui::ImeEvent::Enabled)], composing);
        composing = c;
        assert!(composing && !committed);
        let (c, committed) = crate::ime::ime_state_from_events(
            &[egui::Event::Ime(egui::ImeEvent::Preedit("xiao".into()))],
            composing,
        );
        composing = c;
        assert!(composing && !committed);
        // The frame that confirms a Chinese candidate can carry both Enter and
        // Commit; shortcuts must stay disabled for that entire frame.
        let (c, committed) = crate::ime::ime_state_from_events(
            &[
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Ime(egui::ImeEvent::Commit("小星星".into())),
            ],
            composing,
        );
        assert!(!c && committed);
    }
}
