//! Native Directory File tools ported from MultiTool Office Next:
//! ordered batch renaming, audio tag editing/stripping and recursive search.
//!
//! The rename and audio format engines are the same rule/format implementations
//! used by MultiTool; this module only replaces the React/Tauri front end with
//! egui windows and removes the database/authorisation layers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;

use crate::lang;
use crate::model::{format_size_auto, format_time, pretty_path};
use crate::rename_engine::{
    self, apply_chain, group_key_for, RuleContext, RuleItem, RenameRule,
};

use crate::lang::bi;
use egui::{Align2, Vec2};

/// Keep tool windows inside the actual monitor work area. Design sizes are
/// upper bounds, not minimum requirements: on a small laptop the same tools
/// shrink and their individual content areas scroll.
pub fn dialog_size(ctx: &egui::Context, design: [f32; 2], min: [f32; 2]) -> (Vec2, Vec2, egui::Rect) {
    let screen = ctx.screen_rect();
    let margin = 18.0;
    let available = egui::Rect::from_min_max(
        screen.min + Vec2::splat(margin),
        screen.max - Vec2::splat(margin),
    );
    let max_size = available.size();
    let default = Vec2::new(
        design[0].min(max_size.x).max(320.0),
        design[1].min(max_size.y).max(240.0),
    );
    let minimum = Vec2::new(
        min[0].min(max_size.x).min(default.x).max(280.0),
        min[1].min(max_size.y).min(default.y).max(210.0),
    );
    (default, minimum, available)
}

pub fn constrain_window<'w>(
    window: egui::Window<'w>,
    ctx: &egui::Context,
    default: Vec2,
    minimum: Vec2,
    available: egui::Rect,
) -> egui::Window<'w> {
    let _ = ctx;
    window
        .default_size(default)
        .min_size(minimum)
        .max_size(available.size())
        .scroll([false, true])
        .constrain(true)
        .constrain_to(available)
        .default_pos(available.center() - default * 0.5)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| pretty_path(path))
}

fn path_key(path: &Path) -> String {
    pretty_path(path).replace('/', "\\").to_lowercase()
}

fn ext_with_dot(path: &Path) -> String {
    path.extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default()
}

// ===========================================================================
// Batch rename
// ===========================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RuleKind {
    Insert,
    Delete,
    Remove,
    Replace,
    Reorder,
    Extension,
    Clear,
    Case,
    Sequence,
    Randomize,
    Pad,
    Cleanup,
    Transliterate,
    DateFormat,
    Regex,
    Script,
    UserInput,
    Mapping,
}

impl RuleKind {
    pub const ALL: [RuleKind; 18] = [
        Self::Insert,
        Self::Delete,
        Self::Remove,
        Self::Replace,
        Self::Reorder,
        Self::Extension,
        Self::Clear,
        Self::Case,
        Self::Sequence,
        Self::Randomize,
        Self::Pad,
        Self::Cleanup,
        Self::Transliterate,
        Self::DateFormat,
        Self::Regex,
        Self::Script,
        Self::UserInput,
        Self::Mapping,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Insert => bi("插入", "Insert"),
            Self::Delete => bi("删除区间", "Delete range"),
            Self::Remove => bi("移除", "Remove"),
            Self::Replace => bi("替换", "Replace"),
            Self::Reorder => bi("重排分段", "Reorder"),
            Self::Extension => bi("扩展名", "Extension"),
            Self::Clear => bi("清除字符", "Clear"),
            Self::Case => bi("大小写", "Case"),
            Self::Sequence => bi("序列化", "Sequence"),
            Self::Randomize => bi("随机化", "Randomize"),
            Self::Pad => bi("填充", "Pad"),
            Self::Cleanup => bi("清理", "Cleanup"),
            Self::Transliterate => bi("音译", "Transliterate"),
            Self::DateFormat => bi("日期", "Date format"),
            Self::Regex => bi("正则替换", "Regex"),
            Self::Script => bi("模板", "Template"),
            Self::UserInput => bi("逐个输入", "User input"),
            Self::Mapping => bi("映射表", "Mapping"),
        }
    }
}

pub fn default_rule(kind: RuleKind) -> RenameRule {
    use rename_engine::*;
    match kind {
        RuleKind::Insert => RenameRule::Insert(InsertRule {
            text: String::new(),
            position: "prefix".into(),
            at: 1,
            before_text: String::new(),
            after_text: String::new(),
            scope: "stem".into(),
        }),
        RuleKind::Delete => RenameRule::Delete(DeleteRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Remove => RenameRule::Remove(RemoveRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Replace => RenameRule::Replace(ReplaceRule {
            occurrence: "all".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Reorder => RenameRule::Reorder(ReorderRule {
            separator: " ".into(),
            template: "$1 $2".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Extension => RenameRule::Extension(ExtensionRule {
            action: "change".into(),
            value: String::new(),
        }),
        RuleKind::Clear => RenameRule::Clear(ClearRule {
            unicode_range: "10000-10FFFF".into(),
            position: "anywhere".into(),
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Case => RenameRule::Case(CaseRule {
            mode: "lower".into(),
            scope: "stem".into(),
        }),
        RuleKind::Sequence => RenameRule::Sequence(SequenceRule {
            start: 1,
            step: 1,
            digits: 3,
            position: "prefix".into(),
            separator: " - ".into(),
            group_by: String::new(),
            ..Default::default()
        }),
        RuleKind::Randomize => RenameRule::Randomize(RandomRule {
            length: 6,
            charset: "alnum".into(),
            position: "suffix".into(),
            ..Default::default()
        }),
        RuleKind::Pad => RenameRule::Pad(PadRule {
            length: 3,
            fill: "0".into(),
            mode: "left".into(),
            target: "whole".into(),
            ..Default::default()
        }),
        RuleKind::Cleanup => {
            RenameRule::Cleanup(CleanupRule { scope: "stem".into(), ..Default::default() })
        }
        RuleKind::Transliterate => RenameRule::Transliterate(TransliterateRule {
            mode: "pinyin".into(),
            separator: "-".into(),
            scope: "stem".into(),
        }),
        RuleKind::DateFormat => RenameRule::DateFormat(DateFormatRule {
            pattern: "%Y-%m-%d".into(),
            source: "modified".into(),
            position: "prefix".into(),
            scope: "stem".into(),
        }),
        RuleKind::Regex => RenameRule::Regex(RegexRule {
            scope: "stem".into(),
            ..Default::default()
        }),
        RuleKind::Script => RenameRule::Script(ScriptRule {
            code: "{index} - {stem}".into(),
            scope: "stem".into(),
        }),
        RuleKind::UserInput => RenameRule::UserInput(UserInputRule::default()),
        RuleKind::Mapping => RenameRule::Mapping(MappingRule {
            scope: "stem".into(),
            ..Default::default()
        }),
    }
}

#[derive(Clone, Debug)]
struct BatchItem {
    path: PathBuf,
    original: String,
    proposed: String,
    status: &'static str,
    message: String,
    is_dir: bool,
}

#[derive(Clone)]
struct RenameOptions {
    allow_extension_change: bool,
    include_directories: bool,
    skip_invalid: bool,
}

impl Default for RenameOptions {
    fn default() -> Self {
        Self {
            allow_extension_change: false,
            include_directories: false,
            skip_invalid: true,
        }
    }
}

/// 一次批量改名最多展开多少项，避免误选整个磁盘时卡死界面。
const RENAME_EXPAND_LIMIT: usize = 20_000;

/// 选中文件夹时把它里面的文件也列出来（递归），与 Directory Opus 的
/// “重命名所选文件夹中的全部文件（递归）”一致。
fn expand_rename_paths(roots: &[PathBuf], include_contents: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for root in roots {
        if seen.insert(path_key(root)) {
            out.push(root.clone());
        }
    }
    if !include_contents {
        return out;
    }
    let mut stack: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(dir) = stack.pop() {
        if out.len() >= RENAME_EXPAND_LIMIT {
            break;
        }
        if !visited.insert(path_key(&dir)) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            // 符号链接/目录联接不跟随，避免递归成环。
            if ft.is_symlink() {
                continue;
            }
            // 递归收集时跳过隐藏/系统文件（例如 Windows 的 desktop.ini），
            // 只处理显式选中的项目本身。
            let name = entry.file_name().to_string_lossy().to_string();
            let hidden = entry
                .metadata()
                .map(|m| crate::model::metadata_hidden_from_meta(&name, &m))
                .unwrap_or_else(|_| crate::model::metadata_hidden_str(&name, false));
            if hidden {
                continue;
            }
            if seen.insert(path_key(&path)) {
                out.push(path.clone());
            }
            if ft.is_dir() {
                stack.push(path);
            }
        }
    }
    out
}

pub struct RenameDialog {
    roots: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    rules: Vec<RuleItem>,
    active: usize,
    options: RenameOptions,
    include_folder_contents: bool,
    items: Vec<BatchItem>,
    dirty: bool,
    message: String,
    add_kind: Option<RuleKind>,
    /// (current path, original path), newest batch first in insertion order.
    undo: Vec<(PathBuf, PathBuf)>,
    /// Saved rule-chain presets (Directory Opus style) and the UI state for
    /// saving/loading them.
    presets: Vec<crate::rename_presets::NamedPreset>,
    preset_name: String,
    preset_choice: usize,
    preset_msg: String,
}

impl RenameDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut roots = paths;
        roots.sort_by(|a, b| file_name(a).to_lowercase().cmp(&file_name(b).to_lowercase()));
        roots.dedup_by(|a, b| path_key(a) == path_key(b));
        let paths = expand_rename_paths(&roots, true);
        Self {
            roots,
            paths,
            rules: vec![RuleItem {
                enabled: true,
                rule: default_rule(RuleKind::Replace),
            }],
            active: 0,
            options: RenameOptions::default(),
            include_folder_contents: true,
            items: Vec::new(),
            dirty: true,
            message: String::new(),
            add_kind: None,
            undo: Vec::new(),
            presets: crate::rename_presets::load(),
            preset_name: String::new(),
            preset_choice: 0,
            preset_msg: String::new(),
        }
    }

    /// Current rule chain + options as a serialisable preset.
    fn current_preset_data(&self) -> crate::rename_presets::PresetData {
        crate::rename_presets::PresetData {
            rules: self.rules.clone(),
            allow_extension_change: self.options.allow_extension_change,
            include_directories: self.options.include_directories,
            skip_invalid: self.options.skip_invalid,
            include_folder_contents: self.include_folder_contents,
        }
    }

    /// Replace the rule chain/options with a loaded preset.
    fn apply_preset_data(&mut self, data: crate::rename_presets::PresetData) {
        self.rules = if data.rules.is_empty() {
            vec![RuleItem { enabled: true, rule: default_rule(RuleKind::Replace) }]
        } else {
            data.rules
        };
        self.options.allow_extension_change = data.allow_extension_change;
        self.options.include_directories = data.include_directories;
        self.options.skip_invalid = data.skip_invalid;
        let contents_changed = self.include_folder_contents != data.include_folder_contents;
        self.include_folder_contents = data.include_folder_contents;
        self.active = 0;
        if contents_changed {
            self.rebuild_paths();
        }
        self.dirty = true;
    }

    fn rebuild_paths(&mut self) {
        self.paths = expand_rename_paths(&self.roots, self.include_folder_contents);
        self.dirty = true;
    }

    fn refresh_preview(&mut self) {
        self.items = plan_rename(&self.paths, &self.rules, &self.options);
        self.dirty = false;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        if self.dirty {
            self.refresh_preview();
        }
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [980.0, 700.0], [560.0, 380.0]);
        constrain_window(
            egui::Window::new(bi("批量重命名", "Batch Rename"))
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
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 36.0),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), 110.0));
            let rule_h = (full.height() * 0.29).clamp(104.0, 224.0);
            let rule_rect = egui::Rect::from_min_size(
                egui::pos2(full.left(), full.top() + 114.0),
                Vec2::new(full.width(), rule_h),
            );
            let summary_rect = egui::Rect::from_min_size(
                egui::pos2(full.left(), rule_rect.bottom() + 5.0),
                Vec2::new(full.width(), 26.0),
            );
            let preview_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), summary_rect.bottom() + 3.0),
                egui::pos2(full.right(), footer_rect.top() - 5.0),
            );
            let ok_count = self.items.iter().filter(|i| i.status == "ok").count();
            ui.allocate_ui_at_rect(header_rect, |ui| {
            ui.label(bi(
                    "规则按左侧顺序执行；预览与实际改名使用同一个引擎。",
                    "Rules run in the listed order; preview and apply share one engine.",
                ));
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    let selected = bi("＋ 添加规则…", "＋ Add rule…");
                    egui::ComboBox::from_id_salt("add_rename_rule")
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            for kind in RuleKind::ALL {
                                if ui.selectable_label(false, kind.label()).clicked() {
                                    self.add_kind = Some(kind);
                                    ui.close_menu();
                                }
                            }
                        });
                    if ui.button(bi("上移", "Up")).clicked() && self.active > 0 {
                        let i = self.active;
                        self.rules.swap(i, i - 1);
                        self.active = i - 1;
                        self.dirty = true;
                    }
                    if ui.button(bi("下移", "Down")).clicked()
                        && self.active + 1 < self.rules.len()
                    {
                        let i = self.active;
                        self.rules.swap(i, i + 1);
                        self.active = i + 1;
                        self.dirty = true;
                    }
                    if ui.button(bi("删除规则", "Remove")).clicked()
                        && self.active < self.rules.len()
                    {
                        self.rules.remove(self.active);
                        self.active = self.active.saturating_sub(1);
                        self.dirty = true;
                    }
                    ui.separator();
                    ui.checkbox(
                        &mut self.options.allow_extension_change,
                        bi("允许修改扩展名", "Allow extension changes"),
                    );
                    if ui
                        .checkbox(
                            &mut self.options.include_directories,
                            bi("包含文件夹", "Include folders"),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                    let mut include_contents = self.include_folder_contents;
                    if ui
                        .checkbox(
                            &mut include_contents,
                            bi("列出文件夹中的文件", "Include files in folders"),
                        )
                        .on_hover_text(bi(
                            "选中文件夹时递归列出其中的文件；关闭则只处理所选项目本身",
                            "List files inside selected folders recursively; turn off to rename only the selection itself",
                        ))
                        .changed()
                    {
                        self.include_folder_contents = include_contents;
                        self.rebuild_paths();
                    }
                });

                // ---- saved rule-chain presets ----
                enum PresetAction { Load(usize), Save, Delete(usize) }
                let mut preset_action: Option<PresetAction> = None;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(bi("方案：", "Preset:")).strong());
                    if self.presets.is_empty() {
                        ui.label(egui::RichText::new(bi("（还没有保存的方案）", "(no saved presets)")).weak().small());
                    } else {
                        let names: Vec<String> = self.presets.iter().map(|p| p.name.clone()).collect();
                        let current = self.preset_choice.min(names.len() - 1);
                        let mut chosen = current;
                        egui::ComboBox::from_id_salt("rename_preset")
                            .selected_text(&names[current])
                            .show_index(ui, &mut chosen, names.len(), |i| names[i].clone());
                        self.preset_choice = chosen;
                        if ui.button(bi("加载", "Load")).clicked() {
                            preset_action = Some(PresetAction::Load(chosen));
                        }
                        if ui.small_button("✕").on_hover_text(bi("删除此方案", "Delete this preset")).clicked() {
                            preset_action = Some(PresetAction::Delete(chosen));
                        }
                    }
                    let save_name = ui.text_edit_singleline(&mut self.preset_name);
                    if save_name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        preset_action = Some(PresetAction::Save);
                    }
                    if ui.button(bi("保存方案", "Save preset")).clicked() {
                        preset_action = Some(PresetAction::Save);
                    }
                    if !self.preset_msg.is_empty() {
                        ui.label(egui::RichText::new(&self.preset_msg).weak().small());
                    }
                });
                match preset_action {
                    Some(PresetAction::Load(i)) => {
                        if let Some(p) = self.presets.get(i) {
                            self.apply_preset_data(p.data.clone());
                            self.preset_msg = bi("已加载方案", "Preset loaded").to_string();
                        }
                    }
                    Some(PresetAction::Save) => {
                        let name = if self.preset_name.trim().is_empty() {
                            bi("未命名方案", "Untitled preset").to_string()
                        } else {
                            self.preset_name.trim().to_string()
                        };
                        let data = self.current_preset_data();
                        crate::rename_presets::upsert(
                            &mut self.presets,
                            crate::rename_presets::NamedPreset { name: name.clone(), data },
                        );
                        crate::rename_presets::save(&self.presets);
                        self.preset_choice = self.presets.iter().position(|p| p.name == name).unwrap_or(0);
                        self.preset_msg = bi("已保存", "Saved").to_string();
                    }
                    Some(PresetAction::Delete(i)) => {
                        if i < self.presets.len() {
                            self.presets.remove(i);
                            crate::rename_presets::save(&self.presets);
                            self.preset_choice = self.preset_choice.saturating_sub(1);
                            self.preset_msg = bi("已删除", "Deleted").to_string();
                        }
                    }
                    None => {}
                }
            });

            ui.allocate_ui_at_rect(rule_rect, |ui| {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(220.0, rule_rect.height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("rename_rule_list")
                            .max_height(rule_rect.height() - 4.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if self.rules.is_empty() {
                                    ui.label(bi("还没有规则。请先添加一条。", "No rules yet."));
                                }
                                let mut toggle = None;
                                for (i, item) in self.rules.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let mut enabled = item.enabled;
                                        if ui.checkbox(&mut enabled, "").changed() {
                                            toggle = Some((i, enabled));
                                        }
                                        let kind = rule_kind(&item.rule);
                                        let text = format!(
                                            "{}{}\n{}",
                                            if item.enabled { "" } else { "（关）" },
                                            kind.label(),
                                            rule_summary(&item.rule)
                                        );
                                        if ui
                                            .selectable_label(i == self.active, text)
                                            .clicked()
                                        {
                                            self.active = i;
                                        }
                                    });
                                }
                                if let Some((i, enabled)) = toggle {
                                    if let Some(item) = self.rules.get_mut(i) {
                                        item.enabled = enabled;
                                    }
                                    self.dirty = true;
                                }
                            });
                    });
                    ui.separator();
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), rule_rect.height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("rename_rule_editor")
                            .max_height(rule_rect.height() - 4.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if let Some(item) = self.rules.get_mut(self.active) {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(rule_kind(&item.rule).label()).strong());
                                        ui.checkbox(&mut item.enabled, bi("启用", "Enabled"));
                                    });
                                    if rule_editor(ui, &mut item.rule) {
                                        self.dirty = true;
                                    }
                                } else {
                                    ui.label(bi("选择左侧规则以编辑参数。", "Select a rule to edit."));
                                }
                            });
                    });
                });
            });

            ui.allocate_ui_at_rect(summary_rect, |ui| {
                let err_count = self.items.iter().filter(|i| i.status == "error").count();
                ui.horizontal_wrapped(|ui| {
                    ui.label(bi(
                        &format!("共 {} 项，{} 项可改名，{} 项有问题。", self.items.len(), ok_count, err_count),
                        &format!("{} items, {} ready, {} errors.", self.items.len(), ok_count, err_count),
                    ));
                    if ui
                        .checkbox(
                            &mut self.options.skip_invalid,
                            bi("跳过错误项（否则整批停止）", "Skip invalid items"),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                });
            });

            ui.allocate_ui_at_rect(preview_rect, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("rename_preview")
                        .max_height((preview_rect.height() - 16.0).max(24.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Grid::new("rename_preview_grid")
                                .num_columns(3)
                                .striped(true)
                                .min_col_width(80.0)
                                .show(ui, |ui| {
                                    ui.label(bi("原名称", "Original"));
                                    ui.label("→");
                                    ui.label(bi("新名称 / 说明", "Proposed / message"));
                                    ui.end_row();
                                    for item in &self.items {
                                        let color = if item.status == "error" {
                                            egui::Color32::from_rgb(0xB0, 0x30, 0x30)
                                        } else if item.status == "skipped" {
                                            egui::Color32::from_rgb(0x78, 0x78, 0x78)
                                        } else {
                                            egui::Color32::from_rgb(0x20, 0x60, 0x30)
                                        };
                                        ui.label(&item.original);
                                        ui.label("→");
                                        let new = if item.message.is_empty() {
                                            item.proposed.clone()
                                        } else if item.status == "error" {
                                            format!("{} — {}", item.proposed, item.message)
                                        } else {
                                            format!("{} ({})", item.proposed, item.message)
                                        };
                                        ui.label(egui::RichText::new(new).color(color));
                                        ui.end_row();
                                    }
                                });
                        });
                });
            });

            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(ok_count > 0, egui::Button::new(bi("执行改名", "Rename")).fill(egui::Color32::from_rgb(0x30, 0x70, 0xB0)))
                        .clicked()
                    {
                        self.apply(out);
                    }
                    if ui
                        .add_enabled(!self.undo.is_empty(), egui::Button::new(bi("撤销本次改名", "Undo last batch")))
                        .clicked()
                    {
                        self.undo_last(out);
                    }
                    if ui.button(bi("关闭", "Close")).clicked() {
                        out.close = true;
                    }
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                });
            });
        });
        if !open {
            out.close = true;
        }
        if let Some(kind) = self.add_kind.take() {
            self.rules.push(RuleItem { enabled: true, rule: default_rule(kind) });
            self.active = self.rules.len() - 1;
            self.dirty = true;
        }
    }

    fn apply(&mut self, out: &mut ToolOutput) {
        let mut pairs = Vec::new();
        let mut applied_paths = Vec::new();
        for item in &self.items {
            if item.status != "ok" {
                if item.status == "error" && !self.options.skip_invalid {
                    self.message = format!("「{}」：{}", item.original, item.message);
                    return;
                }
                continue;
            }
            let Some(parent) = item.path.parent() else { continue };
            let target = parent.join(&item.proposed);
            pairs.push((item.path.clone(), target.clone()));
            applied_paths.push((item.path.clone(), target));
        }
        if pairs.is_empty() {
            self.message = bi("没有需要改名的项目。", "Nothing to rename.").into();
            return;
        }
        match perform_renames(&pairs) {
            Ok(()) => {
                let count = pairs.len();
                self.undo = applied_paths.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
                self.paths = self
                    .items
                    .iter()
                    .map(|item| {
                        applied_paths
                            .iter()
                            .find(|(from, _)| from == &item.path)
                            .map(|(_, to)| to.clone())
                            .unwrap_or_else(|| item.path.clone())
                    })
                    .collect();
                for rule in &mut self.rules {
                    rule.enabled = false;
                }
                self.message = format!(
                    "{} {}",
                    if lang::cur() == lang::Lang::Zh { "已改名" } else { "Renamed" },
                    count
                );
                self.dirty = true;
                out.changed = true;
                out.message = Some(self.message.clone());
            }
            Err(e) => {
                self.message = e;
            }
        }
    }

    fn undo_last(&mut self, out: &mut ToolOutput) {
        let pairs: Vec<(PathBuf, PathBuf)> = self
            .undo
            .iter()
            .map(|(current, original)| (current.clone(), original.clone()))
            .collect();
        match perform_renames(&pairs) {
            Ok(()) => {
                let count = pairs.len();
                self.paths = self.undo.iter().map(|(_, original)| original.clone()).collect();
                self.undo.clear();
                self.message = format!(
                    "{} {}",
                    if lang::cur() == lang::Lang::Zh { "已撤销" } else { "Undone" },
                    count
                );
                self.dirty = true;
                out.changed = true;
            }
            Err(e) => self.message = e,
        }
    }
}

fn rule_kind(rule: &RenameRule) -> RuleKind {
    match rule {
        RenameRule::Insert(_) => RuleKind::Insert,
        RenameRule::Delete(_) => RuleKind::Delete,
        RenameRule::Remove(_) => RuleKind::Remove,
        RenameRule::Replace(_) => RuleKind::Replace,
        RenameRule::Reorder(_) => RuleKind::Reorder,
        RenameRule::Extension(_) => RuleKind::Extension,
        RenameRule::Clear(_) => RuleKind::Clear,
        RenameRule::Case(_) => RuleKind::Case,
        RenameRule::Sequence(_) => RuleKind::Sequence,
        RenameRule::Randomize(_) => RuleKind::Randomize,
        RenameRule::Pad(_) => RuleKind::Pad,
        RenameRule::Cleanup(_) => RuleKind::Cleanup,
        RenameRule::Transliterate(_) => RuleKind::Transliterate,
        RenameRule::DateFormat(_) => RuleKind::DateFormat,
        RenameRule::Regex(_) => RuleKind::Regex,
        RenameRule::Script(_) => RuleKind::Script,
        RenameRule::UserInput(_) => RuleKind::UserInput,
        RenameRule::Mapping(_) => RuleKind::Mapping,
    }
}

fn rule_summary(rule: &RenameRule) -> String {
    match rule {
        RenameRule::Insert(r) => format!("{} · {}", r.text, r.position),
        RenameRule::Delete(r) => format!("{} → {}", r.start, r.end),
        RenameRule::Remove(r) => r.pattern.clone(),
        RenameRule::Replace(r) => format!("{} → {}", r.find, r.replace),
        RenameRule::Reorder(r) => format!("{} · {}", r.separator, r.template),
        RenameRule::Extension(r) => format!("{} {}", r.action, r.value),
        RenameRule::Clear(r) => r.classes.join(", "),
        RenameRule::Case(r) => r.mode.clone(),
        RenameRule::Sequence(r) => format!("{} +{} · {} digits", r.start, r.step, r.digits),
        RenameRule::Randomize(r) => format!("{} · {}", r.length, r.charset),
        RenameRule::Pad(r) => format!("{} · {}", r.length, r.fill),
        RenameRule::Cleanup(r) => {
            let mut parts = Vec::new();
            if r.remove_brackets { parts.push("brackets"); }
            if r.spaces_to_underscores { parts.push("spaces→_"); }
            if r.trim_spaces { parts.push("trim"); }
            if r.collapse_spaces { parts.push("collapse"); }
            if r.remove_emoji { parts.push("emoji"); }
            if r.remove_combining { parts.push("combining"); }
            if r.space_before_caps { parts.push("Caps"); }
            if r.share_point_safe { parts.push("SharePoint"); }
            parts.join(", ")
        }
        RenameRule::Transliterate(r) => r.mode.clone(),
        RenameRule::DateFormat(r) => format!("{} · {}", r.pattern, r.source),
        RenameRule::Regex(r) => format!("{} → {}", r.pattern, r.replacement),
        RenameRule::Script(r) => r.code.clone(),
        RenameRule::UserInput(r) => format!("{} values", r.values.len()),
        RenameRule::Mapping(r) => format!("{} pairs", r.pairs.len()),
    }
}

fn text_edit(ui: &mut egui::Ui, value: &mut String, width: f32) -> bool {
    ui.add(egui::TextEdit::singleline(value).desired_width(width))
        .changed()
}

fn multiline_edit(ui: &mut egui::Ui, value: &mut String, width: f32, rows: usize) -> bool {
    ui.add(
        egui::TextEdit::multiline(value)
            .desired_width(width)
            .desired_rows(rows),
    )
    .changed()
}

fn choice(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(&str, &str)]) -> bool {
    let before = value.clone();
    let selected = options
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(_, label)| *label)
        .unwrap_or(value.as_str());
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(190.0)
        .show_ui(ui, |ui| {
            for (key, label) in options {
                ui.selectable_label(*key == value, *label).clicked().then(|| {
                    *value = (*key).to_string();
                    ui.close_menu();
                });
            }
        });
    before != *value
}

fn scope_choice(ui: &mut egui::Ui, value: &mut String) -> bool {
    choice(
        ui,
        "scope",
        value,
        &[
            ("stem", bi("仅名称", "Name only")),
            ("ext", bi("仅扩展名", "Extension only")),
            ("both", bi("名称与扩展名", "Name and extension")),
        ],
    )
}

fn rule_editor(ui: &mut egui::Ui, rule: &mut RenameRule) -> bool {
    let mut changed = false;
    ui.add_space(4.0);
    egui::Grid::new("rename_params")
        .num_columns(2)
        .spacing([10.0, 7.0])
        .min_col_width(100.0)
        .show(ui, |ui| {
            macro_rules! row_text {
                ($label:expr, $value:expr) => {
                    ui.label($label);
                    changed |= text_edit(ui, $value, 230.0);
                    ui.end_row();
                };
            }
            macro_rules! row_num {
                ($label:expr, $value:expr) => {
                    ui.label($label);
                    changed |= ui.add(egui::DragValue::new($value).speed(1.0)).changed();
                    ui.end_row();
                };
            }
            macro_rules! row_scope {
                ($value:expr) => {
                    ui.label(bi("作用范围", "Scope"));
                    changed |= scope_choice(ui, $value);
                    ui.end_row();
                };
            }
            match rule {
                RenameRule::Insert(r) => {
                    row_text!(bi("插入文本", "Text"), &mut r.text);
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "insert_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                        ("at", bi("指定字符前", "At position")),
                        ("beforeText", bi("到文本前", "Before text")),
                        ("afterText", bi("到文本后", "After text")),
                        ("replaceName", bi("替换整个名称", "Replace name")),
                    ]);
                    ui.end_row();
                    if r.position == "at" { row_num!(bi("字符位置（从 1 开始）", "At"), &mut r.at); }
                    if r.position == "beforeText" { row_text!(bi("之前文本", "Before"), &mut r.before_text); }
                    if r.position == "afterText" { row_text!(bi("之后文本", "After"), &mut r.after_text); }
                    row_scope!(&mut r.scope);
                }
                RenameRule::Delete(r) => {
                    row_text!(bi("开始标记（空=开头）", "Start (empty=beginning)"), &mut r.start);
                    row_text!(bi("结束标记（空=结尾）", "End (empty=end)"), &mut r.end);
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "delete_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.use_regex, bi("按正则解释", "Regular expression")).changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Remove(r) => {
                    row_text!(bi("移除内容", "Pattern"), &mut r.pattern);
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "remove_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.use_regex, bi("正则", "Regex")).changed();
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.ignore_case, bi("忽略大小写", "Ignore case")).changed();
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.whole_word, bi("仅全字匹配", "Whole word")).changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Replace(r) => {
                    row_text!(bi("查找", "Find"), &mut r.find);
                    row_text!(bi("替换为", "Replace with"), &mut r.replace);
                    ui.label(bi("出现次数", "Occurrence"));
                    changed |= choice(ui, "replace_occ", &mut r.occurrence, &occurrence_options());
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.use_regex, bi("正则（$1 为捕获组）", "Regex ($1)")).changed();
                    ui.end_row();
                    changed |= ui.checkbox(&mut r.ignore_case, bi("忽略大小写", "Ignore case")).changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Reorder(r) => {
                    row_text!(bi("分段分隔符", "Separator"), &mut r.separator);
                    row_text!(bi("新模板（$1、$2、$0）", "Template"), &mut r.template);
                    changed |= ui.checkbox(&mut r.right_to_left, bi("从右到左分段", "Right to left")).changed();
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Extension(r) => {
                    ui.label(bi("操作", "Action"));
                    changed |= choice(ui, "ext_action", &mut r.action, &[
                        ("change", bi("更改扩展名", "Change")),
                        ("remove", bi("删除扩展名", "Remove")),
                        ("add", bi("添加扩展名", "Add")),
                        ("toggle", bi("有则删、无则加", "Toggle")),
                    ]);
                    ui.end_row();
                    if r.action != "remove" {
                        row_text!(bi("扩展名（不带点）", "Extension"), &mut r.value);
                    }
                }
                RenameRule::Clear(r) => {
                    ui.label(bi("清除类别", "Classes"));
                    ui.vertical(|ui| {
                        for (key, label) in [
                            ("latin", bi("英文字母", "Latin letters")),
                            ("digits", bi("数字", "Digits")),
                            ("symbols", bi("符号", "Symbols")),
                            ("brackets", bi("括号", "Brackets")),
                            ("custom", bi("自定义字符", "Custom")),
                            ("unicode", bi("Unicode 范围", "Unicode range")),
                        ] {
                            let mut on = r.classes.iter().any(|c| c == key);
                            if ui.checkbox(&mut on, label).changed() {
                                if on {
                                    if !r.classes.iter().any(|c| c == key) { r.classes.push(key.into()); }
                                } else {
                                    r.classes.retain(|c| c != key);
                                }
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    if r.classes.iter().any(|c| c == "custom") { row_text!(bi("自定义字符", "Custom characters"), &mut r.custom); }
                    if r.classes.iter().any(|c| c == "unicode") { row_text!(bi("十六进制范围，如 10000-10FFFF", "Unicode range"), &mut r.unicode_range); }
                    ui.label(bi("清除位置", "Position"));
                    changed |= choice(ui, "clear_pos", &mut r.position, &[
                        ("anywhere", bi("任意位置", "Anywhere")),
                        ("start", bi("仅开头", "Start")),
                        ("trailing", bi("仅末尾", "Trailing")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Case(r) => {
                    ui.label(bi("转换方式", "Mode"));
                    changed |= choice(ui, "case_mode", &mut r.mode, &[
                        ("lower", bi("全部小写", "lower")),
                        ("upper", bi("全部大写", "UPPER")),
                        ("title", bi("每词首字母大写", "Title Case")),
                        ("camel", bi("驼峰", "camelCase")),
                        ("sentence", bi("句首大写", "Sentence")),
                        ("toggle", bi("大小写互换", "tOGGLE")),
                        ("alternating", bi("交替大小写", "aLtErNaTiNg")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Sequence(r) => {
                    row_num!(bi("起始数字", "Start"), &mut r.start);
                    row_num!(bi("步进", "Step"), &mut r.step);
                    row_num!(bi("位数", "Digits"), &mut r.digits);
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "seq_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                    ]);
                    ui.end_row();
                    row_text!(bi("分隔符", "Separator"), &mut r.separator);
                    ui.label(bi("分组", "Group by"));
                    changed |= choice(ui, "seq_group", &mut r.group_by, &[
                        ("", bi("整个批次", "Whole batch")),
                        ("ext", bi("按扩展名", "Extension")),
                        ("date", bi("按修改日期", "Date")),
                        ("parent", bi("按父目录", "Parent")),
                    ]);
                    ui.end_row();
                }
                RenameRule::Randomize(r) => {
                    row_num!(bi("长度", "Length"), &mut r.length);
                    ui.label(bi("字符集", "Charset"));
                    changed |= choice(ui, "random_charset", &mut r.charset, &[
                        ("digits", bi("数字", "Digits")),
                        ("letters", bi("字母", "Letters")),
                        ("alnum", bi("字母与数字", "Alphanumeric")),
                        ("custom", bi("自定义", "Custom")),
                    ]);
                    ui.end_row();
                    if r.charset == "custom" { row_text!(bi("自定义字符", "Custom"), &mut r.custom); }
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "random_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                    ]);
                    ui.end_row();
                }
                RenameRule::Pad(r) => {
                    row_num!(bi("目标长度", "Length"), &mut r.length);
                    row_text!(bi("填充字符", "Fill"), &mut r.fill);
                    ui.label(bi("方向", "Mode"));
                    changed |= choice(ui, "pad_mode", &mut r.mode, &[
                        ("left", bi("左侧", "Left")),
                        ("right", bi("右侧", "Right")),
                    ]);
                    ui.end_row();
                    ui.label(bi("作用对象", "Target"));
                    changed |= choice(ui, "pad_target", &mut r.target, &[
                        ("whole", bi("整体名称", "Whole name")),
                        ("number", bi("仅数字段", "Number")),
                    ]);
                    ui.end_row();
                }
                RenameRule::Cleanup(r) => {
                    ui.vertical(|ui| {
                        for (value, label) in [
                            (&mut r.remove_brackets, bi("移除括号内容", "Remove bracket contents")),
                            (&mut r.spaces_to_underscores, bi("空格转下划线", "Spaces to underscores")),
                            (&mut r.trim_spaces, bi("去首尾空格", "Trim spaces")),
                            (&mut r.collapse_spaces, bi("合并连续空格", "Collapse spaces")),
                            (&mut r.remove_emoji, bi("移除表情符号", "Remove emoji")),
                            (&mut r.remove_combining, bi("移除组合字符", "Remove combining marks")),
                            (&mut r.space_before_caps, bi("大写字母前加空格", "Space before capitals")),
                            (&mut r.share_point_safe, bi("SharePoint 兼容字符", "SharePoint-safe")),
                        ] {
                            changed |= ui.checkbox(value, label).changed();
                        }
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Transliterate(r) => {
                    ui.label(bi("方式", "Mode"));
                    changed |= choice(ui, "trans_mode", &mut r.mode, &[
                        ("pinyin", bi("中文→拼音", "Chinese → Pinyin")),
                        ("romaji", bi("日文→罗马字", "Japanese → Romaji")),
                        ("korean", bi("韩文→罗马字", "Korean → Romanization")),
                        ("generic", bi("通用去音符", "Remove diacritics")),
                    ]);
                    ui.end_row();
                    row_text!(bi("音节分隔符", "Syllable separator"), &mut r.separator);
                    row_scope!(&mut r.scope);
                }
                RenameRule::DateFormat(r) => {
                    row_text!(bi("格式（chrono）", "chrono format"), &mut r.pattern);
                    ui.label(bi("日期来源", "Date source"));
                    changed |= choice(ui, "date_source", &mut r.source, &[
                        ("modified", bi("修改日期", "Modified")),
                        ("created", bi("创建日期", "Created")),
                        ("accessed", bi("访问日期", "Accessed")),
                    ]);
                    ui.end_row();
                    ui.label(bi("位置", "Position"));
                    changed |= choice(ui, "date_pos", &mut r.position, &[
                        ("prefix", bi("前缀", "Prefix")),
                        ("suffix", bi("后缀", "Suffix")),
                        ("replace", bi("替换整个名称", "Replace name")),
                    ]);
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::Regex(r) => {
                    row_text!(bi("正则表达式", "Pattern"), &mut r.pattern);
                    row_text!(bi("替换为（$1）", "Replacement"), &mut r.replacement);
                    row_scope!(&mut r.scope);
                }
                RenameRule::Script(r) => {
                    ui.label(bi("模板，如 {index} - {upper(stem)}", "Template"));
                    ui.end_row();
                    ui.label("");
                    changed |= multiline_edit(ui, &mut r.code, 300.0, 4);
                    ui.end_row();
                    ui.label(bi("可用：{name} {stem} {ext} {index} {parent} {date} {meta:title} {meta:artist}", "Variables"));
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
                RenameRule::UserInput(r) => {
                    ui.label(bi("每行一个新名称，按预览顺序套用", "One name per line"));
                    ui.end_row();
                    let mut text = r.values.join("\n");
                    ui.label("");
                    if multiline_edit(ui, &mut text, 300.0, 6) {
                        r.values = text.split('\n').map(str::to_string).collect();
                        changed = true;
                    }
                    ui.end_row();
                }
                RenameRule::Mapping(r) => {
                    ui.vertical(|ui| {
                        let mut remove = None;
                        for (i, pair) in r.pairs.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                changed |= text_edit(ui, &mut pair.from, 110.0);
                                ui.label("→");
                                changed |= text_edit(ui, &mut pair.to, 110.0);
                                changed |= ui.checkbox(&mut pair.ignore_case, bi("忽略大小写", "Ignore case")).changed();
                                if ui.button(bi("删除", "Delete")).clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            r.pairs.remove(i);
                            changed = true;
                        }
                        if ui.button(bi("添加映射", "Add mapping")).clicked() {
                            r.pairs.push(rename_engine::MappingPair::default());
                            changed = true;
                        }
                    });
                    ui.end_row();
                    row_scope!(&mut r.scope);
                }
            }
        });
    changed
}

fn occurrence_options() -> [(&'static str, &'static str); 3] {
    [
        ("all", bi("全部", "All")),
        ("first", bi("首个", "First")),
        ("last", bi("末个", "Last")),
    ]
}

fn plan_rename(paths: &[PathBuf], rules: &[RuleItem], options: &RenameOptions) -> Vec<BatchItem> {
    let mut entries: Vec<(PathBuf, String, bool)> = paths
        .iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            let is_dir = path.is_dir();
            if is_dir && !options.include_directories {
                return None;
            }
            Some((path.clone(), name, is_dir))
        })
        .collect();
    entries.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

    let group_by = rules
        .iter()
        .filter(|item| item.enabled)
        .find_map(|item| match &item.rule {
            RenameRule::Sequence(rule) => Some(rule.group_by.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let needs_meta = rules.iter().any(|item| {
        item.enabled
            && matches!(item.rule, RenameRule::Script(_) | RenameRule::Insert(_))
    });

    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut contexts: Vec<(usize, RuleContext, String)> = Vec::new();
    for (index, (path, name, _)) in entries.iter().enumerate() {
        let mut ctx = RuleContext::from_file(path, name, index + 1);
        let key = group_key_for(&ctx, &group_by);
        ctx.group_key = key.clone();
        let counter = counters.entry(key).or_insert(0);
        *counter += 1;
        ctx.group_seq = *counter;
        if needs_meta {
            ctx.meta = read_audio_meta_for_rename(path);
        }
        contexts.push((index, ctx, name.clone()));
    }

    let mut items = Vec::new();
    for (index, mut ctx, original) in contexts {
        let (path, _, is_dir) = &entries[index];
        let mut item = BatchItem {
            path: path.clone(),
            original: original.clone(),
            proposed: original.clone(),
            status: "ok",
            message: String::new(),
            is_dir: *is_dir,
        };
        match apply_chain(&mut ctx, rules) {
            Ok(new_name) => {
                if new_name == original {
                    item.status = "skipped";
                    item.message = bi("名称未变化", "unchanged").into();
                } else if let Err(e) = validate_new_name(&original, &new_name, options.allow_extension_change) {
                    item.status = "error";
                    item.message = e;
                } else {
                    item.proposed = new_name;
                }
            }
            Err(e) => {
                item.status = "error";
                item.message = e;
            }
        }
        items.push(item);
    }

    let source_keys: HashSet<String> = entries.iter().map(|(p, _, _)| path_key(p)).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for item in &mut items {
        if item.status != "ok" {
            continue;
        }
        let Some(parent) = item.path.parent() else { continue };
        let target = parent.join(&item.proposed);
        let key = path_key(&target);
        let count = seen.entry(key.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            item.status = "error";
            item.message = bi("批次内出现重名目标", "duplicate target in batch").into();
        } else if target.exists() && !source_keys.contains(&path_key(&target)) {
            item.status = "error";
            item.message = bi("目标位置已有同名项目", "target already exists").into();
        }
    }
    items
}

fn read_audio_meta_for_rename(path: &Path) -> Vec<(String, String)> {
    let ext = ext_with_dot(path);
    if !crate::audio_support::audio_supported(&ext) {
        return Vec::new();
    }
    crate::audio_tags::read_tags(path, &ext)
        .map(|tags| {
            tags.into_iter()
                .map(|tag| (tag.name.to_lowercase(), tag.value))
                .collect()
        })
        .unwrap_or_default()
}

fn validate_new_name(original: &str, new_name: &str, allow_extension_change: bool) -> Result<(), String> {
    if new_name.trim().is_empty() || new_name == "." || new_name == ".." {
        return Err(bi("名称不能为空或 . / ..", "invalid empty name").into());
    }
    if new_name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()) {
        return Err(bi("名称含有 Windows 不允许的字符", "name contains invalid characters").into());
    }
    if new_name.ends_with([' ', '.']) {
        return Err(bi("名称不能以空格或句点结尾", "name cannot end with space or dot").into());
    }
    let stem = new_name.split('.').next().unwrap_or("");
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
        "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
        "LPT8", "LPT9",
    ];
    if RESERVED.iter().any(|r| stem.eq_ignore_ascii_case(r)) {
        return Err(bi("这是 Windows 保留设备名", "reserved Windows device name").into());
    }
    if !allow_extension_change && !Path::new(original).is_dir() {
        let old_ext = Path::new(original).extension().map(|e| e.to_string_lossy().to_lowercase());
        let new_ext = Path::new(new_name).extension().map(|e| e.to_string_lossy().to_lowercase());
        if old_ext != new_ext {
            return Err(bi("扩展名发生变化；如确需修改请勾选对应选项", "extension change disabled").into());
        }
    }
    Ok(())
}

/// Two-phase rename keeps swaps and case-only renames working on Windows.
fn perform_renames(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    for (i, (from, target)) in pairs.iter().enumerate() {
        if from == target {
            continue;
        }
        let parent = from.parent().unwrap_or_else(|| Path::new("."));
        let temp = parent.join(format!(".filepilot-rename-{}-{stamp}-{i}.tmp", std::process::id()));
        if let Err(e) = std::fs::rename(from, &temp) {
            for (original, temp, _) in staged.iter().rev() {
                let _ = std::fs::rename(temp, original);
            }
            return Err(format!("{}: {e}", file_name(from)));
        }
        staged.push((from.clone(), temp, target.clone()));
    }
    for (i, (original, temp, target)) in staged.iter().enumerate() {
        if let Err(e) = std::fs::rename(temp, target) {
            for (j, (original, temp, target)) in staged.iter().enumerate().rev() {
                if j < i {
                    let _ = std::fs::rename(target, original);
                } else {
                    let _ = std::fs::rename(temp, original);
                }
            }
            return Err(format!("{}: {e}", file_name(original)));
        }
    }
    Ok(())
}

// ===========================================================================
// Audio tags
// ===========================================================================

const AUDIO_FIELDS: [(&str, &str); 10] = [
    ("title", "标题"),
    ("artist", "艺术家"),
    ("album", "专辑"),
    ("album_artist", "专辑艺术家"),
    ("year", "年份"),
    ("track", "音轨"),
    ("genre", "流派"),
    ("comment", "注释"),
    ("composer", "作曲"),
    ("disc", "光盘"),
];

#[derive(Clone)]
struct AudioFile {
    path: PathBuf,
    selected: bool,
    tags: Vec<crate::audio_tags::AudioTag>,
    has_cover: bool,
    error: String,
}

pub struct AudioDialog {
    files: Vec<AudioFile>,
    current: usize,
    drafts: [String; AUDIO_FIELDS.len()],
    remove: [bool; AUDIO_FIELDS.len()],
    message: String,
}

impl AudioDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut files = Vec::new();
        // 选中文件夹时递归展开，与批量改名的行为一致。
        for path in expand_rename_paths(&paths, true) {
            let ext = ext_with_dot(&path);
            if !crate::audio_support::audio_supported(&ext) {
                continue;
            }
            let (tags, error) = match crate::audio_tags::read_tags(&path, &ext) {
                Ok(tags) => (tags, String::new()),
                Err(e) => (Vec::new(), e),
            };
            let has_cover = crate::audio_tags::has_cover(&path, &ext);
            files.push(AudioFile { path, selected: true, tags, has_cover, error });
        }
        let mut dlg = Self {
            files,
            current: 0,
            drafts: std::array::from_fn(|_| String::new()),
            remove: std::array::from_fn(|_| false),
            message: String::new(),
        };
        dlg.load_current();
        dlg
    }

    fn load_current(&mut self) {
        self.drafts = std::array::from_fn(|_| String::new());
        self.remove = std::array::from_fn(|_| false);
        let Some(file) = self.files.get(self.current) else { return };
        for (i, (key, _)) in AUDIO_FIELDS.iter().enumerate() {
            if let Some(tag) = file.tags.iter().find(|t| t.name == *key) {
                self.drafts[i] = tag.value.clone();
            }
        }
    }

    fn original_value(file: &AudioFile, key: &str) -> String {
        file.tags.iter().find(|t| t.name == key).map(|t| t.value.clone()).unwrap_or_default()
    }

    fn reload_file(&mut self, index: usize) {
        let Some(file) = self.files.get_mut(index) else { return };
        let ext = ext_with_dot(&file.path);
        match crate::audio_tags::read_tags(&file.path, &ext) {
            Ok(tags) => {
                file.tags = tags;
                file.error.clear();
            }
            Err(e) => file.error = e,
        }
        file.has_cover = crate::audio_tags::has_cover(&file.path, &ext);
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [880.0, 650.0], [540.0, 360.0]);
        constrain_window(
            egui::Window::new(bi("音频标签处理", "Audio Tag Tools"))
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
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 38.0),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), 64.0));
            let body_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), header_rect.bottom() + 4.0),
                egui::pos2(full.right(), footer_rect.top() - 5.0),
            );
            ui.allocate_ui_at_rect(header_rect, |ui| {
                ui.label(bi(
                    "支持 MP3 / WAV / M4A / M4B / FLAC；OGG / OGA 仅读取。修改前请备份重要文件。",
                    "MP3 / WAV / M4A / M4B / FLAC are writable; OGG / OGA are read-only. Back up important files first.",
                ));
                if self.files.is_empty() {
                    ui.add_space(8.0);
                    ui.label(bi("所选项目中没有支持的音频文件。", "No supported audio files selected."));
                }
            });
            ui.allocate_ui_at_rect(body_rect, |ui| {
                let body_h = body_rect.height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(220.0, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("audio_file_list")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                            for i in 0..self.files.len() {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.files[i].selected, "");
                                    let name = file_name(&self.files[i].path);
                                    if ui.selectable_label(i == self.current, name).clicked() {
                                        self.current = i;
                                        self.load_current();
                                    }
                                });
                            }
                        });
                    });
                    ui.separator();
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("audio_fields_scroll")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                        if let Some(file) = self.files.get(self.current).cloned() {
                            ui.label(pretty_path(&file.path));
                            if !file.error.is_empty() {
                                ui.colored_label(egui::Color32::from_rgb(0xB0, 0x30, 0x30), &file.error);
                            }
                            ui.add_space(4.0);
                            egui::Grid::new("audio_tag_fields")
                                .num_columns(4)
                                .spacing([10.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label(bi("字段", "Field"));
                                    ui.label(bi("值（批量写入时应用到勾选文件）", "Value"));
                                    // 删除 + 全选/全不选：放在“删除”后面，下方醒目可见。
                                    ui.label(bi("删除", "Delete"));
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.button(bi("全选", "Select all")).clicked() {
                                            for r in self.remove.iter_mut() { *r = true; }
                                        }
                                        if ui.button(bi("全不选", "Select none")).clicked() {
                                            for r in self.remove.iter_mut() { *r = false; }
                                        }
                                    });
                                    ui.end_row();
                                    for (i, (key, label_zh)) in AUDIO_FIELDS.iter().enumerate() {
                                        ui.label(bi(label_zh, key));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.drafts[i])
                                                .desired_width(280.0),
                                        );
                                        ui.checkbox(&mut self.remove[i], "");
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bi("内嵌封面：", "Cover: "));
                                ui.label(if file.has_cover {
                                    bi("有", "yes")
                                } else {
                                    bi("无", "none")
                                });
                                if ui
                                    .add_enabled(
                                        file.has_cover,
                                        egui::Button::new(bi("删除封面", "Remove cover")),
                                    )
                                    .clicked()
                                {
                                    let path = file.path.clone();
                                    let ext = ext_with_dot(&path);
                                    match crate::audio_tags::remove_cover(&path, &ext) {
                                        Ok(n) => {
                                            self.message = format!("{}{n}", bi("已删除封面数：", "Covers removed: "));
                                            self.reload_file(self.current);
                                            self.load_current();
                                            if n > 0 {
                                                out.changed = true;
                                            }
                                        }
                                        Err(e) => self.message = e,
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !self.files.is_empty(),
                                        egui::Button::new(bi("删除勾选文件封面", "Remove cover from selected")),
                                    )
                                    .clicked()
                                {
                                    let targets: Vec<usize> = self.files.iter().enumerate()
                                        .filter(|(_, f)| f.selected && f.has_cover)
                                        .map(|(i, _)| i)
                                        .collect();
                                    let mut removed = 0usize;
                                    let mut failed = Vec::new();
                                    for i in &targets {
                                        let path = self.files[*i].path.clone();
                                        let ext = ext_with_dot(&path);
                                        match crate::audio_tags::remove_cover(&path, &ext) {
                                            Ok(n) => removed += n,
                                            Err(e) => failed.push(format!("{}: {e}", file_name(&path))),
                                        }
                                        self.reload_file(*i);
                                    }
                                    self.load_current();
                                    self.message = format!("{}{removed}", bi("已删除封面数：", "Covers removed: "));
                                    if let Some(first) = failed.first() {
                                        self.message.push_str(&format!(" — {first}"));
                                    }
                                    out.changed = removed > 0;
                                }
                            });
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(bi("保存当前文件", "Save current file")).clicked() {
                                    let mut sets = Vec::new();
                                    let mut deletes = Vec::new();
                                    for (i, (key, _)) in AUDIO_FIELDS.iter().enumerate() {
                                        if self.remove[i] {
                                            deletes.push((*key).to_string());
                                        } else if self.drafts[i] != Self::original_value(&file, key)
                                            && !self.drafts[i].trim().is_empty()
                                        {
                                            sets.push(((*key).to_string(), self.drafts[i].trim().to_string()));
                                        }
                                    }
                                    let path = file.path.clone();
                                    let ext = ext_with_dot(&path);
                                    match crate::audio_tags::apply_tags(&path, &ext, &sets, &deletes) {
                                        Ok(n) => {
                                            self.message = format!("{} {n}", bi("已修改字段数：", "Fields changed: "));
                                            self.reload_file(self.current);
                                            self.load_current();
                                            out.changed = true;
                                        }
                                        Err(e) => self.message = e,
                                    }
                                }
                                if ui.button(bi("写入全部勾选文件", "Write to all selected")).clicked() {
                                    let mut ok = 0usize;
                                    let mut failed = Vec::new();
                                    let targets: Vec<usize> = self.files.iter().enumerate().filter(|(_, f)| f.selected).map(|(i, _)| i).collect();
                                    for i in &targets {
                                        let path = self.files[*i].path.clone();
                                        let ext = ext_with_dot(&path);
                                        let sets: Vec<(String, String)> = AUDIO_FIELDS.iter().enumerate()
                                            .filter(|(idx, _)| !self.remove[*idx] && !self.drafts[*idx].trim().is_empty())
                                            .map(|(idx, (key, _))| ((*key).to_string(), self.drafts[idx].trim().to_string()))
                                            .collect();
                                        let deletes: Vec<String> = AUDIO_FIELDS.iter().enumerate()
                                            .filter(|(idx, _)| self.remove[*idx])
                                            .map(|(_, (key, _))| (*key).to_string())
                                            .collect();
                                        match crate::audio_tags::apply_tags(&path, &ext, &sets, &deletes) {
                                            Ok(_) => ok += 1,
                                            Err(e) => failed.push(format!("{}: {e}", file_name(&path))),
                                        }
                                    }
                                    for i in &targets { self.reload_file(*i); }
                                    self.load_current();
                                    self.message = format!("{} {ok}；{} {}", bi("成功", "ok"), failed.len(), bi("失败", "failed"));
                                    if let Some(first) = failed.first() { self.message.push_str(&format!(" — {first}")); }
                                    out.changed = ok > 0;
                                }
                            });
                            ui.label(bi("提示：留空且未勾选“删除”的字段不会改动；“写入全部”会用上方非空值覆盖所选文件。", "Blank fields are ignored unless Delete is checked."));
                            ui.separator();
                            egui::ScrollArea::vertical().id_salt("audio_raw_tags").max_height(100.0).show(ui, |ui| {
                                for tag in &file.tags {
                                    ui.label(format!("{} = {}", tag.name, tag.value));
                                }
                                if file.tags.is_empty() {
                                    ui.label(bi("这个文件没有可读取的标签。", "No readable tags."));
                                }
                            });
                        } else {
                            ui.label(bi("没有可编辑文件。", "No file selected."));
                        }
                            });
                    });
                });
            });
            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(bi("关闭", "Close")).clicked() {
                        out.close = true;
                    }
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                });
            });
        });
        if !open {
            out.close = true;
        }
    }
}

// ===========================================================================
// Search
// ===========================================================================

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

enum SearchEvent {
    Found(SearchHit),
    Progress(usize),
    Done { scanned: usize, truncated: bool },
}

pub struct SearchDialog {
    root: String,
    pattern: String,
    content: String,
    recursive: bool,
    include_dirs: bool,
    case_sensitive: bool,
    hits: Vec<SearchHit>,
    selected: usize,
    scanning: bool,
    scanned: usize,
    truncated: bool,
    receiver: Option<Receiver<SearchEvent>>,
    cancel: Option<Arc<AtomicBool>>,
    focus: bool,
}

impl SearchDialog {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root: pretty_path(&root),
            pattern: "*".into(),
            content: String::new(),
            recursive: true,
            include_dirs: false,
            case_sensitive: false,
            hits: Vec::new(),
            selected: 0,
            scanning: false,
            scanned: 0,
            truncated: false,
            receiver: None,
            cancel: None,
            focus: true,
        }
    }

    fn poll(&mut self) {
        let Some(rx) = self.receiver.as_ref() else { return };
        let mut done = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                SearchEvent::Found(hit) => self.hits.push(hit),
                SearchEvent::Progress(n) => self.scanned = n,
                SearchEvent::Done { scanned, truncated } => {
                    self.scanned = scanned;
                    self.truncated = truncated;
                    done = true;
                }
            }
        }
        if done {
            self.scanning = false;
            self.receiver = None;
            self.cancel = None;
        }
    }

    fn start(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        self.hits.clear();
        self.selected = 0;
        self.scanned = 0;
        self.truncated = false;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = cancel.clone();
        let root = PathBuf::from(self.root.trim());
        let pattern = self.pattern.trim().to_string();
        let content = self.content.trim().to_string();
        let recursive = self.recursive;
        let include_dirs = self.include_dirs;
        let case_sensitive = self.case_sensitive;
        std::thread::spawn(move || {
            search_worker(root, pattern, content, recursive, include_dirs, case_sensitive, tx, thread_cancel);
        });
        self.receiver = Some(rx);
        self.cancel = Some(cancel);
        self.scanning = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        self.poll();
        if self.scanning {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [820.0, 570.0], [500.0, 340.0]);
        constrain_window(
            egui::Window::new(bi("搜索文件", "Search Files"))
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
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), full.bottom() - 42.0),
                full.right_bottom(),
            );
            let header_rect = egui::Rect::from_min_size(full.min, Vec2::new(full.width(), 142.0));
            let summary_rect = egui::Rect::from_min_size(
                egui::pos2(full.left(), header_rect.bottom() + 2.0),
                Vec2::new(full.width(), 28.0),
            );
            let results_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), summary_rect.bottom() + 3.0),
                egui::pos2(full.right(), footer_rect.top() - 5.0),
            );
            ui.allocate_ui_at_rect(header_rect, |ui| {
            // Typing a name and pressing Enter starts the search: that is
            // what everybody does, and reaching for the button is needless.
            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut submit = false;
            egui::ScrollArea::horizontal()
                .id_salt("search_form_scroll")
                .max_height(92.0)
                .show(ui, |ui| {
                egui::Grid::new("search_form")
                    .num_columns(2)
                    .spacing([10.0, 7.0])
                    .show(ui, |ui| {
                        ui.label(bi("搜索位置", "Search in"));
                        let root_resp = ui.add(egui::TextEdit::singleline(&mut self.root).desired_width(520.0));
                        submit |= root_resp.has_focus() && enter_pressed;
                        ui.end_row();
                        ui.label(bi("文件名（输入部分文字或 * ?；多个用 ; 分隔）", "File name (partial text or * ?; use ; for more)"));
                        let resp = ui.add(egui::TextEdit::singleline(&mut self.pattern).desired_width(520.0));
                        if self.focus {
                            resp.request_focus();
                            self.focus = false;
                        }
                        submit |= resp.has_focus() && enter_pressed;
                        ui.end_row();
                        ui.label(bi("文件内容包含（可选）", "Containing text"));
                        let content_resp = ui.add(egui::TextEdit::singleline(&mut self.content).desired_width(520.0));
                        submit |= content_resp.has_focus() && enter_pressed;
                        ui.end_row();
                    });
                });
                if submit {
                    self.start();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.recursive, bi("包含子文件夹", "Subfolders"));
                    ui.checkbox(&mut self.include_dirs, bi("搜索文件夹名", "Include folders"));
                    ui.checkbox(&mut self.case_sensitive, bi("区分大小写", "Case sensitive"));
                    if ui.button(if self.scanning { bi("重新搜索", "Search again") } else { bi("开始搜索", "Search") }).clicked() {
                        self.start();
                    }
                    if ui.add_enabled(self.scanning, egui::Button::new(bi("停止", "Stop"))).clicked() {
                        if let Some(cancel) = &self.cancel {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                });
            });
            ui.allocate_ui_at_rect(summary_rect, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} {} · {} {}",
                        self.hits.len(),
                        bi("个结果", "results"),
                        self.scanned,
                        bi("项已检查", "scanned")
                    ));
                    if self.scanning {
                        ui.add(egui::Spinner::new());
                    }
                    if self.truncated {
                        ui.colored_label(
                            egui::Color32::from_rgb(0xB0, 0x60, 0x20),
                            bi("达到结果或检查上限，已提前停止。", "Result/scan limit reached."),
                        );
                    }
                });
            });
            ui.allocate_ui_at_rect(results_rect, |ui| {
                let mut go: Option<PathBuf> = None;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("search_results")
                        .max_height((results_rect.height() - 16.0).max(24.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Grid::new("search_result_grid")
                                .num_columns(3)
                                .striped(true)
                                .min_col_width(80.0)
                                .show(ui, |ui| {
                                    ui.label(bi("名称", "Name"));
                                    ui.label(bi("位置", "Location"));
                                    ui.label(bi("大小", "Size"));
                                    ui.end_row();
                                    for (i, hit) in self.hits.iter().enumerate() {
                                        let selected = i == self.selected;
                                        let resp = ui.selectable_label(selected, &hit.name);
                                        if resp.clicked() {
                                            self.selected = i;
                                        }
                                        if resp.double_clicked() {
                                            out.navigate = Some(hit.path.clone());
                                        }
                                        if let Some(parent) = hit.path.parent() {
                                            ui.label(pretty_path(parent));
                                        } else {
                                            ui.label("");
                                        }
                                        ui.label(if hit.is_dir {
                                            "<DIR>".to_string()
                                        } else {
                                            format_size_auto(hit.size)
                                        });
                                        ui.end_row();
                                    }
                                });
                        });
                });
            });
            ui.allocate_ui_at_rect(footer_rect, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.hits.is_empty(), egui::Button::new(bi("定位到文件", "Reveal in pane"))).clicked() {
                        out.navigate = self.hits.get(self.selected).map(|h| h.path.clone());
                    }
                    if ui.add_enabled(!self.hits.is_empty(), egui::Button::new(bi("在系统资源管理器中显示", "Show in Explorer"))).clicked() {
                        if let Some(hit) = self.hits.get(self.selected) {
                            out.reveal = Some(hit.path.clone());
                        }
                    }
                    if ui.button(bi("关闭", "Close")).clicked() {
                        out.close = true;
                    }
                });
            });
        });
        if !open {
            out.close = true;
        }
        if out.close {
            if let Some(cancel) = &self.cancel {
                cancel.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn search_worker(
    root: PathBuf,
    pattern: String,
    content: String,
    recursive: bool,
    include_dirs: bool,
    case_sensitive: bool,
    tx: Sender<SearchEvent>,
    cancel: Arc<AtomicBool>,
) {
    let patterns = search_patterns(&pattern);
    let needle = if case_sensitive { content.clone() } else { content.to_lowercase() };
    let mut stack = vec![root];
    let mut scanned = 0usize;
    let mut found = 0usize;
    let mut truncated = false;
    'outer: while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) { break; }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if cancel.load(Ordering::Relaxed) { break 'outer; }
            scanned += 1;
            if scanned % 200 == 0 {
                let _ = tx.send(SearchEvent::Progress(scanned));
            }
            if scanned > 100_000 || found >= 5_000 {
                truncated = true;
                break 'outer;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let name_matches = patterns.iter().any(|p| wildcard_match(&name, p, case_sensitive));
            if is_dir {
                if recursive {
                    // Reparse points can create loops; only descend into real directories.
                    let is_link = std::fs::symlink_metadata(&path)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false);
                    if !is_link {
                        stack.push(path.clone());
                    }
                }
                if include_dirs && name_matches && needle.is_empty() {
                    let _ = tx.send(SearchEvent::Found(SearchHit {
                        path,
                        name,
                        is_dir: true,
                        size: 0,
                        modified: meta.and_then(|m| m.modified().ok()).or(None),
                    }));
                    found += 1;
                }
                continue;
            }
            if !name_matches {
                continue;
            }
            if !needle.is_empty() && !file_contains_text(&path, &needle, case_sensitive) {
                continue;
            }
            let _ = tx.send(SearchEvent::Found(SearchHit {
                path,
                name,
                is_dir: false,
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: meta.and_then(|m| m.modified().ok()).or(None),
            }));
            found += 1;
        }
    }
    let _ = tx.send(SearchEvent::Done { scanned, truncated });
}

fn file_contains_text(path: &Path, needle: &str, case_sensitive: bool) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if meta.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else { return false };
    // Avoid treating obvious binary media/executables as text.
    if bytes.iter().take(4096).any(|b| *b == 0) {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes);
    if case_sensitive {
        text.contains(needle)
    } else {
        text.to_lowercase().contains(needle)
    }
}

/// 没有通配符的输入按“包含这段文字”处理，`report` 能搜到 `2024 report.txt`。
fn search_patterns(pattern: &str) -> Vec<String> {
    let mut patterns: Vec<String> = pattern
        .split([';', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s == "*" || s == "*.*" {
                "*".to_string()
            } else if s.contains('*') || s.contains('?') {
                s.to_string()
            } else {
                format!("*{s}*")
            }
        })
        .collect();
    if patterns.is_empty() {
        patterns.push("*".to_string());
    }
    patterns
}

fn wildcard_match(name: &str, pattern: &str, case_sensitive: bool) -> bool {
    let name = if case_sensitive { name.to_string() } else { name.to_lowercase() };
    let pattern = if case_sensitive { pattern.to_string() } else { pattern.to_lowercase() };
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let mut dp = vec![false; n.len() + 1];
    dp[0] = true;
    for pc in p {
        let mut next = vec![false; n.len() + 1];
        if pc == '*' {
            next[0] = dp[0];
            for j in 1..=n.len() {
                next[j] = dp[j] || next[j - 1];
            }
        } else {
            for j in 1..=n.len() {
                next[j] = dp[j - 1] && (pc == '?' || pc == n[j - 1]);
            }
        }
        dp = next;
    }
    dp[n.len()]
}

// ===========================================================================
// Folder compare & sync (Directory Opus style, two panes are the two sides)
// ===========================================================================

/// A compare-and-sync window. The two sides are seeded from the two panes.
pub struct CompareDialog {
    left: PathBuf,
    right: PathBuf,
    by: crate::compare::CompareBy,
    recursive: bool,
    rows: Vec<crate::compare::Row>,
    checked: HashSet<usize>,
    status: String,
    focus_new: bool,
}

impl CompareDialog {
    pub fn new(left: PathBuf, right: PathBuf) -> Self {
        let mut d = Self {
            left,
            right,
            by: crate::compare::CompareBy::SizeAndTime,
            recursive: true,
            rows: Vec::new(),
            checked: HashSet::new(),
            status: String::new(),
            focus_new: true,
        };
        d.rescan();
        d
    }

    fn rescan(&mut self) {
        self.rows = crate::compare::compare(&self.left, &self.right, self.by, self.recursive);
        // Pre-check everything that differs, so the common "sync all changes"
        // is one click. Same rows start unchecked.
        self.checked = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.diff != crate::compare::Diff::Same)
            .map(|(i, _)| i)
            .collect();
        let (same, diff, lo, ro) = self.counts();
        self.status = bi(
            &format!("{same} 相同 · {diff} 不同 · {lo} 仅左 · {ro} 仅右"),
            &format!("{same} same · {diff} different · {lo} left only · {ro} right only"),
        )
        .to_string();
    }

    fn counts(&self) -> (usize, usize, usize, usize) {
        use crate::compare::Diff::*;
        let mut same = 0;
        let mut diff = 0;
        let mut lo = 0;
        let mut ro = 0;
        for r in &self.rows {
            match r.diff {
                Same => same += 1,
                Different => diff += 1,
                LeftOnly => lo += 1,
                RightOnly => ro += 1,
            }
        }
        (same, diff, lo, ro)
    }

    fn checked_rows(&self) -> Vec<crate::compare::Row> {
        let mut idx: Vec<usize> = self.checked.iter().copied().collect();
        idx.sort_unstable();
        idx.into_iter()
            .filter_map(|i| self.rows.get(i).cloned())
            .collect()
    }

    fn request_sync(&self, out: &mut ToolOutput, to_right: bool) {
        let rows = self.checked_rows();
        if rows.is_empty() {
            out.message = Some(bi("没有选中要同步的项目", "Nothing selected to sync").to_string());
            return;
        }
        let plan = crate::compare::sync_plan(&rows, &self.left, &self.right, to_right, false);
        if plan.is_empty() {
            out.message = Some(bi("选中的项目无需同步", "Selected items need no sync").to_string());
            return;
        }
        let n = plan.len();
        out.sync = Some(plan);
        out.message = Some(bi(
            &format!("已安排 {n} 项同步操作"),
            &format!("Queued {n} sync operations"),
        )
        .to_string());
    }

    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        let mut open = true;
        let (default, minimum, available) = dialog_size(ctx, [1000.0, 680.0], [620.0, 420.0]);
        let title = bi("对比与同步文件夹", "Compare and sync folders").to_string();
        let mut close_clicked = false;
        constrain_window(
            egui::Window::new(&title)
                .open(&mut open)
                .resizable(true)
                .collapsible(false),
            ctx,
            default,
            minimum,
            available,
        )
        .show(ctx, |ui| {
            // Side headers.
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(bi("左侧：", "Left:")).strong());
                ui.label(pretty_path(&self.left));
                ui.label(egui::RichText::new("   ⇄   ").weak());
                ui.label(egui::RichText::new(bi("右侧：", "Right:")).strong());
                ui.label(pretty_path(&self.right));
            });
            ui.horizontal(|ui| {
                ui.label(bi("比较方式：", "Compare by:"));
                egui::ComboBox::from_id_salt("cmp_by")
                    .selected_text(if lang::cur() == lang::Lang::Zh {
                        self.by.label()
                    } else {
                        self.by.label_en()
                    })
                    .show_ui(ui, |ui| {
                        for b in crate::compare::CompareBy::ALL {
                            let name = if lang::cur() == lang::Lang::Zh { b.label() } else { b.label_en() };
                            if ui.selectable_label(self.by == b, name).clicked() {
                                self.by = b;
                                self.rescan();
                            }
                        }
                    });
                if ui.checkbox(&mut self.recursive, bi("包含子文件夹", "Include subfolders")).changed() {
                    self.rescan();
                }
                if ui.button(bi("重新对比", "Rescan")).clicked() {
                    self.rescan();
                }
                ui.label(egui::RichText::new(&self.status).weak().small());
            });
            ui.separator();

            // Result list, fills the middle.
            let en = lang::cur() == lang::Lang::En;
            let all_checked = !self.rows.is_empty() && self.checked.len() == self.rows.len();
            let mut toggle_all = None;
            ui.horizontal(|ui| {
                let mut head = all_checked;
                if ui.checkbox(&mut head, bi("全选", "Select all")).clicked() {
                    toggle_all = Some(head);
                }
                ui.label(egui::RichText::new(bi("选择要同步的行，然后用下方按钮决定方向", "Select rows, then choose a sync direction below")).weak().small());
            });
            if let Some(on) = toggle_all {
                if on {
                    self.checked = (0..self.rows.len()).collect();
                } else {
                    self.checked.clear();
                }
            }

            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .id_salt("cmp_rows")
                .show(ui, |ui| {
                    for (i, row) in self.rows.iter().enumerate() {
                        let mut checked = self.checked.contains(&i);
                        let (badge, color) = match row.diff {
                            crate::compare::Diff::LeftOnly => (row.diff.label(), crate::theme::current().accent),
                            crate::compare::Diff::RightOnly => (row.diff.label(), crate::theme::current().accent_soft),
                            crate::compare::Diff::Different => (row.diff.label(), crate::theme::current().dialog_accent),
                            crate::compare::Diff::Same => (row.diff.label(), crate::theme::current().text_dim),
                        };
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").clicked() {
                                if checked {
                                    self.checked.insert(i);
                                } else {
                                    self.checked.remove(&i);
                                }
                            }
                            ui.label(egui::RichText::new(if en { badge } else { badge }).color(color).strong());
                            ui.label(&row.rel);
                            let ls = row.left.as_ref().map(|m| if m.is_dir { "<DIR>".to_string() } else { format_size_auto(m.size) }).unwrap_or_default();
                            let rs = row.right.as_ref().map(|m| if m.is_dir { "<DIR>".to_string() } else { format_size_auto(m.size) }).unwrap_or_default();
                            ui.label(egui::RichText::new(format!("{ls:>10}")).weak().monospace());
                            ui.label(egui::RichText::new(" | ").weak());
                            ui.label(egui::RichText::new(format!("{rs:>10}")).weak().monospace());
                        });
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(bi("⇢ 左 → 右：复制/删除", "⇢ Left → Right: copy/delete")).clicked() {
                    self.request_sync(out, true);
                }
                if ui.button(bi("⇠ 左 ← 右：复制/删除", "⇠ Left ← Right: copy/delete")).clicked() {
                    self.request_sync(out, false);
                }
                if ui.button(bi("取消", "Cancel")).clicked() {
                    close_clicked = true;
                }
            });
            let _ = &self.focus_new;
        });
        if !open || close_clicked {
            out.close = true;
        }
    }
}

// ===========================================================================
// Shared window result
// ===========================================================================

#[derive(Default)]
pub struct ToolOutput {
    pub changed: bool,
    pub close: bool,
    pub navigate: Option<PathBuf>,
    pub reveal: Option<PathBuf>,
    pub message: Option<String>,
    /// Sync operations requested by the folder-compare tool; `app` turns them
    /// into copy/delete jobs (see `Action::SyncFiles`).
    pub sync: Option<Vec<crate::compare::SyncOp>>,
}

pub enum ToolWindow {
    Rename(RenameDialog),
    Audio(AudioDialog),
    Search(SearchDialog),
    Compare(CompareDialog),
}

impl ToolWindow {
    pub fn show(&mut self, ctx: &egui::Context, out: &mut ToolOutput) {
        match self {
            Self::Rename(d) => d.show(ctx, out),
            Self::Audio(d) => d.show(ctx, out),
            Self::Search(d) => d.show(ctx, out),
            Self::Compare(d) => d.show(ctx, out),
        }
    }
}

/// 后台递归统计文件夹内容：(文件数, 子文件夹数, 总字节数)。
pub fn start_properties_stats(
    paths: &[PathBuf],
) -> Option<std::sync::mpsc::Receiver<(usize, usize, u64)>> {
    if !paths.iter().any(|p| p.is_dir()) {
        return None;
    }
    let roots = paths.to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        let mut stack: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        while let Some(dir) = stack.pop() {
            if !seen.insert(dir.clone()) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    dirs += 1;
                    stack.push(entry.path());
                } else if ft.is_file() {
                    files += 1;
                    if let Ok(m) = entry.metadata() {
                        bytes += m.len();
                    }
                }
            }
        }
        for path in roots.iter().filter(|p| p.is_file()) {
            files += 1;
            bytes += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        }
        let _ = tx.send((files, dirs, bytes));
    });
    Some(rx)
}

/// Small read-only property sheet used by Alt+Enter and the Properties button.
pub fn properties_text(
    paths: &[PathBuf],
    stats: Option<(usize, usize, u64)>,
) -> Vec<(String, String)> {
    if paths.len() != 1 {
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        for path in paths {
            if path.is_dir() {
                dirs += 1;
            } else {
                files += 1;
                bytes += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            }
        }
        if let Some((f, d, b)) = stats {
            files = f;
            dirs += d;
            bytes = b;
        }
        let mut rows = vec![
            (bi("选中项目", "Selected items").into(), paths.len().to_string()),
            (bi("文件", "Files").into(), files.to_string()),
            (bi("文件夹", "Folders").into(), dirs.to_string()),
            (
                bi("文件总大小（含子文件夹）", "Total bytes (with subfolders)").into(),
                format_size_auto(bytes),
            ),
        ];
        if stats.is_none() && paths.iter().any(|p| p.is_dir()) {
            rows.push((bi("统计", "Scanning").into(), bi("正在统计子文件夹…", "Scanning subfolders…").into()));
        }
        return rows;
    }
    let path = &paths[0];
    let meta = std::fs::metadata(path);
    let mut rows = vec![
        (bi("名称", "Name").into(), file_name(path)),
        (bi("位置", "Location").into(), path.parent().map(|p| pretty_path(p)).unwrap_or_default()),
        (bi("完整路径", "Full path").into(), pretty_path(path)),
        (
            bi("类型", "Type").into(),
            if path.is_dir() {
                bi("文件夹", "Folder").into()
            } else {
                crate::model::type_for_ext(&path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default())
            },
        ),
    ];
    if let Ok(meta) = meta {
        if meta.is_dir() {
            match stats {
                Some((files, dirs, bytes)) => {
                    rows.push((
                        bi("大小（含子文件夹）", "Size (with subfolders)").into(),
                        format!("{} ({files} 个文件, {dirs} 个子文件夹)", format_size_auto(bytes)),
                    ));
                }
                None => rows.push((
                    bi("大小（含子文件夹）", "Size (with subfolders)").into(),
                    bi("正在统计…", "Scanning…").into(),
                )),
            }
        } else {
            rows.push((
                bi("大小", "Size").into(),
                format!("{} ({})", meta.len(), format_size_auto(meta.len())),
            ));
        }
        if let Ok(t) = meta.modified() {
            rows.push((bi("修改时间", "Modified").into(), format_time(Some(t))));
        }
        if let Ok(t) = meta.created() {
            rows.push((bi("创建时间", "Created").into(), format_time(Some(t))));
        }
        if let Ok(t) = meta.accessed() {
            rows.push((bi("访问时间", "Accessed").into(), format_time(Some(t))));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            let attrs = meta.file_attributes();
            let mut flags = Vec::new();
            if attrs & 0x1 != 0 { flags.push(bi("只读", "Read-only")); }
            if attrs & 0x2 != 0 { flags.push(bi("隐藏", "Hidden")); }
            if attrs & 0x4 != 0 { flags.push(bi("系统", "System")); }
            if attrs & 0x20 != 0 { flags.push(bi("存档", "Archive")); }
            if !flags.is_empty() {
                rows.push((bi("属性", "Attributes").into(), flags.join(", ")));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_patterns_cover_common_search_forms() {
        assert!(wildcard_match("report 2024.txt", "*.txt", false));
        assert!(wildcard_match("REPORT.TXT", "report.*", false));
        assert!(!wildcard_match("report.pdf", "*.txt", false));
        assert!(wildcard_match("a1.mp3", "a?.mp3", false));
        assert!(wildcard_match("中 文.txt", "*文*", false));
        assert!(!wildcard_match("A.txt", "a.txt", true));
    }

    #[test]
    fn same_new_name_in_different_folders_is_not_a_conflict() {
        let base = std::env::temp_dir().join(format!("df-rename-cross-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let a = base.join("A");
        let b = base.join("B");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("one.txt"), b"x").unwrap();
        std::fs::write(b.join("one.txt"), b"x").unwrap();
        let rules = vec![RuleItem {
            enabled: true,
            rule: RenameRule::Replace(crate::rename_engine::ReplaceRule {
                find: "one".into(),
                replace: "two".into(),
                ..Default::default()
            }),
        }];
        let items = plan_rename(
            &[a.join("one.txt"), b.join("one.txt")],
            &rules,
            &RenameOptions::default(),
        );
        assert_eq!(items.len(), 2);
        assert!(
            items.iter().all(|i| i.status == "ok"),
            "{:?}",
            items
                .iter()
                .map(|i| (i.original.clone(), i.message.clone()))
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn partial_file_names_become_contains_patterns() {
        assert_eq!(search_patterns("report"), vec!["*report*"]);
        assert_eq!(search_patterns("*.txt"), vec!["*.txt"]);
        assert_eq!(search_patterns("a;b|c"), vec!["*a*", "*b*", "*c*"]);
        assert_eq!(search_patterns("  "), vec!["*"]);
        assert!(wildcard_match("2024 report.txt", &search_patterns("report")[0], false));
    }

    #[test]
    fn rename_validation_protects_extensions_and_windows_names() {
        assert!(validate_new_name("a.txt", "b.txt", false).is_ok());
        assert!(validate_new_name("a.txt", "b.mp3", false).is_err());
        assert!(validate_new_name("a.txt", "b.mp3", true).is_ok());
        assert!(validate_new_name("a.txt", "bad:name.txt", true).is_err());
        assert!(validate_new_name("a.txt", "CON.txt", true).is_err());
    }

    /// 递归展开批量重命名时，`desktop.ini` / `Thumbs.db` 等系统文件不会被混入，
    /// 但显式选中的根项目仍会被保留。
    #[test]
    fn expand_rename_paths_skips_os_metadata_but_keeps_roots() {
        let base = std::env::temp_dir().join(format!("df-rename-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(base.join("a.txt"), b"x").unwrap();
        std::fs::write(sub.join("b.txt"), b"x").unwrap();
        std::fs::write(sub.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
        std::fs::write(sub.join("Thumbs.db"), b"x").unwrap();
        std::fs::write(sub.join("ehthumbs.db"), b"x").unwrap();
        std::fs::write(sub.join(".DS_Store"), b"x").unwrap();

        let out = expand_rename_paths(&[base.clone()], true);
        let names: Vec<String> = out.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
        assert!(names.iter().any(|n| n == "a.txt"), "visible file kept: {names:?}");
        assert!(names.iter().any(|n| n == "b.txt"), "nested visible file kept: {names:?}");
        assert!(names.iter().any(|n| n == "sub"), "subfolder kept: {names:?}");
        for junk in ["desktop.ini", "Thumbs.db", "ehthumbs.db", ".DS_Store"] {
            assert!(!names.iter().any(|n| n.eq_ignore_ascii_case(junk)), "{junk} must be filtered: {names:?}");
        }

        // 显式选中的根项目（即使是 desktop.ini）不被过滤。
        let root_ini = base.join("desktop.ini");
        std::fs::write(&root_ini, b"x").unwrap();
        let out2 = expand_rename_paths(&[root_ini.clone()], true);
        assert!(out2.iter().any(|p| p == &root_ini), "explicitly chosen root kept: {out2:?}");

        let _ = std::fs::remove_dir_all(&base);
    }
}
