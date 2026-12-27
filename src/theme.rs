//! Colour themes for the whole window.
//! 所有颜色统一放在 Palette，切换主题只需切换索引。

use egui::Color32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Candy,
    Sky,
    Starry,
    Sunset,
    MacLight,
    Win11,
    Bright,
    Warm,
    Dark,
    System,
    TimeOfDay,
}

impl Theme {
    pub const ALL: [Theme; 11] = [
        Theme::Candy,
        Theme::Sky,
        Theme::Starry,
        Theme::Sunset,
        Theme::MacLight,
        Theme::Win11,
        Theme::Bright,
        Theme::Warm,
        Theme::Dark,
        Theme::System,
        Theme::TimeOfDay,
    ];

    pub const fn index(self) -> usize {
        match self {
            Theme::Candy => 0,
            Theme::Sky => 1,
            Theme::Starry => 2,
            Theme::Sunset => 3,
            Theme::MacLight => 4,
            Theme::Win11 => 5,
            Theme::Bright => 6,
            Theme::Warm => 7,
            Theme::Dark => 8,
            Theme::System => 9,
            Theme::TimeOfDay => 10,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Theme::Candy)
    }

    pub fn is_automatic(self) -> bool {
        matches!(self, Theme::System | Theme::TimeOfDay)
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Candy => "Candy stars (pink)",
            Theme::Sky => "Cloud sky (blue)",
            Theme::Starry => "Starry violet (gold)",
            Theme::Sunset => "Sunny rocket (orange)",
            Theme::MacLight => "macOS Sequoia light",
            Theme::Win11 => "Windows 11 Mica",
            Theme::Bright => "Bright (translucent teal)",
            Theme::Warm => "Warm modern",
            Theme::Dark => "Dark night",
            Theme::System => "Follow the system",
            Theme::TimeOfDay => "By time of day",
        }
    }

    pub fn zh_name(self) -> &'static str {
        match self {
            Theme::Candy => "糖果星愿（粉）",
            Theme::Sky => "晴空云朵（蓝）",
            Theme::Starry => "星空紫金（紫）",
            Theme::Sunset => "暖阳橙光（橙）",
            Theme::MacLight => "苹果现代",
            Theme::Win11 => "Win11 云母",
            Theme::Bright => "明亮半透明（青绿）",
            Theme::Warm => "现代暖灰",
            Theme::Dark => "暗夜",
            Theme::System => "跟随系统",
            Theme::TimeOfDay => "按时间切换",
        }
    }

    pub fn label(self) -> String {
        format!("{} / {}", self.zh_name(), self.name())
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_window: Color32,
    pub bg_pane: Color32,
    pub bg_toolbar: Color32,
    pub bg_strip: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub list_bg: Color32,
    pub header_bg: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_muted: Color32,
    pub sel_active: Color32,
    pub sel_inactive: Color32,
    pub trace: Color32,
    pub hover: Color32,
    pub hover_alt: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub icon_off: Color32,
    pub row_alt: Color32,
    pub tab_bg: Color32,
    pub tab_close: Color32,
    pub tab_plus: Color32,
    pub nav_bg: Color32,
    pub field_border: Color32,
    pub field_border_hover: Color32,
    pub search_border: Color32,
    pub status_bg: Color32,
    pub guide: Color32,
    pub guide_strong: Color32,
    pub error: Color32,
    pub selection_bg: Color32,
    pub dialog_bar: Color32,
    pub dialog_accent: Color32,
    pub info_bg: Color32,
    pub header_alt: Color32,
    pub sep: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Bright candy palette inspired by the star-chart skin: rose accent,
/// cream highlights, soft pink borders and deep plum ink.
fn candy() -> Palette {
    Palette {
        bg_window: rgb(0xFF, 0xF7, 0xFB),
        bg_pane: rgb(0xFF, 0xFD, 0xFE),
        bg_toolbar: rgb(0xFF, 0xE9, 0xF1),
        bg_strip: rgb(0xFF, 0xD6, 0xE0),
        border: rgb(0xFF, 0xD6, 0xE0),
        border_strong: rgb(0xFF, 0x9E, 0xB5),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xFF, 0xF3, 0xCD),
        text: rgb(0x3A, 0x2D, 0x4D),
        text_dim: rgb(0x6B, 0x5C, 0x7D),
        text_muted: rgb(0x9B, 0x8D, 0xB0),
        sel_active: rgb(0xFF, 0x6B, 0x9D),
        sel_inactive: rgb(0xFF, 0xE8, 0xA3),
        trace: rgb(0xFF, 0xF3, 0xF8),
        hover: rgb(0xFF, 0xE0, 0xEA),
        hover_alt: rgb(0xFF, 0xF6, 0xF9),
        accent: rgb(0xFF, 0x6B, 0x9D),
        accent_soft: rgb(0xFF, 0xE0, 0xEA),
        icon_off: rgb(0xD8, 0xC8, 0xDA),
        row_alt: rgb(0xFF, 0xFA, 0xFB),
        tab_bg: rgb(0xFF, 0xEF, 0xF4),
        tab_close: rgb(0xFF, 0x9E, 0xB5),
        tab_plus: rgb(0xFF, 0xE6, 0xEE),
        nav_bg: rgb(0xFF, 0xF0, 0xF5),
        field_border: rgb(0xFF, 0xC2, 0xD3),
        field_border_hover: rgb(0xFF, 0x6B, 0x9D),
        search_border: rgb(0xFF, 0x9E, 0xB5),
        status_bg: rgb(0xFF, 0xF3, 0xCD),
        guide: rgb(0xFF, 0xE0, 0xEA),
        guide_strong: rgba(0xFF, 0x6B, 0x9D, 28),
        error: rgb(0xD9, 0x4A, 0x4A),
        selection_bg: rgb(0xFF, 0xE0, 0x66),
        dialog_bar: rgb(0xFF, 0xF3, 0xCD),
        dialog_accent: rgb(0xFF, 0x6B, 0x9D),
        info_bg: rgb(0xFF, 0xF3, 0xCD),
        header_alt: rgb(0xFF, 0xF7, 0xFB),
        sep: rgb(0xFF, 0xD6, 0xE0),
        warning: rgb(0xE0, 0x7B, 0x00),
        danger: rgb(0xD9, 0x4A, 0x4A),
    }
}

fn sky() -> Palette {
    Palette {
        bg_window: rgb(0xF2, 0xFA, 0xFF),
        bg_pane: rgb(0xFF, 0xFF, 0xFF),
        bg_toolbar: rgb(0xDF, 0xF4, 0xFF),
        bg_strip: rgb(0xBF, 0xE6, 0xFF),
        border: rgb(0xBF, 0xE6, 0xFF),
        border_strong: rgb(0x8F, 0xD2, 0xF8),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xE8, 0xF8, 0xFF),
        text: rgb(0x1D, 0x4B, 0x6E),
        text_dim: rgb(0x4A, 0x74, 0x94),
        text_muted: rgb(0x7D, 0x9F, 0xB8),
        sel_active: rgb(0x1F, 0x9B, 0xD1),
        sel_inactive: rgb(0xD6, 0xF0, 0xFF),
        trace: rgb(0xEE, 0xF9, 0xFF),
        hover: rgb(0xD6, 0xF0, 0xFF),
        hover_alt: rgb(0xF0, 0xFA, 0xFF),
        accent: rgb(0x1F, 0x9B, 0xD1),
        accent_soft: rgb(0xD6, 0xF0, 0xFF),
        icon_off: rgb(0xB5, 0xD2, 0xE4),
        row_alt: rgb(0xF8, 0xFC, 0xFF),
        tab_bg: rgb(0xE8, 0xF7, 0xFF),
        tab_close: rgb(0x8F, 0xD2, 0xF8),
        tab_plus: rgb(0xDC, 0xF1, 0xFF),
        nav_bg: rgb(0xE0, 0xF4, 0xFF),
        field_border: rgb(0xAE, 0xDE, 0xF8),
        field_border_hover: rgb(0x1F, 0x9B, 0xD1),
        search_border: rgb(0x8F, 0xD2, 0xF8),
        status_bg: rgb(0xE0, 0xF4, 0xFF),
        guide: rgb(0xD6, 0xEE, 0xFC),
        guide_strong: rgba(0x1F, 0x9B, 0xD1, 26),
        error: rgb(0xD9, 0x4A, 0x4A),
        selection_bg: rgb(0xFF, 0xE8, 0xA3),
        dialog_bar: rgb(0xE0, 0xF4, 0xFF),
        dialog_accent: rgb(0x1F, 0x9B, 0xD1),
        info_bg: rgb(0xE6, 0xF7, 0xFF),
        header_alt: rgb(0xF2, 0xFA, 0xFF),
        sep: rgb(0xBF, 0xE6, 0xFF),
        warning: rgb(0x9A, 0x6A, 0x1E),
        danger: rgb(0xD9, 0x4A, 0x4A),
    }
}

fn starry() -> Palette {
    Palette {
        bg_window: rgb(0xF2, 0xEE, 0xFF),
        bg_pane: rgb(0xFF, 0xFE, 0xF9),
        bg_toolbar: rgb(0xE9, 0xE3, 0xFF),
        bg_strip: rgb(0xD9, 0xD2, 0xFF),
        border: rgb(0xC7, 0xB6, 0xFF),
        border_strong: rgb(0xA8, 0x92, 0xEB),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xFF, 0xF6, 0xD6),
        text: rgb(0x3D, 0x2C, 0x7A),
        text_dim: rgb(0x6B, 0x5C, 0x96),
        text_muted: rgb(0x8A, 0x7A, 0xA8),
        sel_active: rgb(0x7A, 0x4F, 0xD6),
        sel_inactive: rgb(0xE5, 0xDC, 0xFF),
        trace: rgb(0xF5, 0xF1, 0xFF),
        hover: rgb(0xE5, 0xDC, 0xFF),
        hover_alt: rgb(0xF6, 0xF2, 0xFF),
        accent: rgb(0x7A, 0x4F, 0xD6),
        accent_soft: rgb(0xE9, 0xE3, 0xFF),
        icon_off: rgb(0xC2, 0xB6, 0xDA),
        row_alt: rgb(0xFB, 0xF9, 0xFF),
        tab_bg: rgb(0xEF, 0xE9, 0xFF),
        tab_close: rgb(0xA8, 0x92, 0xEB),
        tab_plus: rgb(0xE8, 0xE0, 0xFF),
        nav_bg: rgb(0xE9, 0xE3, 0xFF),
        field_border: rgb(0xC7, 0xB6, 0xFF),
        field_border_hover: rgb(0x7A, 0x4F, 0xD6),
        search_border: rgb(0xA8, 0x92, 0xEB),
        status_bg: rgb(0xFF, 0xF6, 0xD6),
        guide: rgb(0xE5, 0xDD, 0xFF),
        guide_strong: rgba(0x7A, 0x4F, 0xD6, 26),
        error: rgb(0xC9, 0x3F, 0x55),
        selection_bg: rgb(0xFF, 0xD7, 0x00),
        dialog_bar: rgb(0xFF, 0xF6, 0xD6),
        dialog_accent: rgb(0x7A, 0x4F, 0xD6),
        info_bg: rgb(0xFF, 0xF6, 0xD6),
        header_alt: rgb(0xF2, 0xEE, 0xFF),
        sep: rgb(0xC7, 0xB6, 0xFF),
        warning: rgb(0x9A, 0x6A, 0x1E),
        danger: rgb(0xC9, 0x3F, 0x55),
    }
}

fn sunset() -> Palette {
    Palette {
        bg_window: rgb(0xFF, 0xF4, 0xEC),
        bg_pane: rgb(0xFF, 0xFD, 0xFA),
        bg_toolbar: rgb(0xFF, 0xE0, 0xCC),
        bg_strip: rgb(0xFF, 0xC8, 0xA8),
        border: rgb(0xFF, 0xC8, 0xA8),
        border_strong: rgb(0xF7, 0xA8, 0x7C),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xFF, 0xF0, 0xC2),
        text: rgb(0x5C, 0x33, 0x20),
        text_dim: rgb(0x8A, 0x54, 0x38),
        text_muted: rgb(0xA8, 0x7A, 0x5F),
        sel_active: rgb(0xE0, 0x5B, 0x2C),
        sel_inactive: rgb(0xFF, 0xE3, 0xC2),
        trace: rgb(0xFF, 0xF4, 0xE6),
        hover: rgb(0xFF, 0xDF, 0xC7),
        hover_alt: rgb(0xFF, 0xF6, 0xEE),
        accent: rgb(0xF2, 0x6B, 0x3A),
        accent_soft: rgb(0xFF, 0xE3, 0xC7),
        icon_off: rgb(0xD8, 0xB9, 0xA4),
        row_alt: rgb(0xFF, 0xFB, 0xF7),
        tab_bg: rgb(0xFF, 0xEB, 0xDB),
        tab_close: rgb(0xF7, 0xA8, 0x7C),
        tab_plus: rgb(0xFF, 0xE0, 0xCC),
        nav_bg: rgb(0xFF, 0xEB, 0xDB),
        field_border: rgb(0xF7, 0xBF, 0x9E),
        field_border_hover: rgb(0xF2, 0x6B, 0x3A),
        search_border: rgb(0xF7, 0xA8, 0x7C),
        status_bg: rgb(0xFF, 0xF0, 0xC2),
        guide: rgb(0xFF, 0xE0, 0xCC),
        guide_strong: rgba(0xF2, 0x6B, 0x3A, 26),
        error: rgb(0xC9, 0x3F, 0x2E),
        selection_bg: rgb(0xFF, 0xE0, 0x66),
        dialog_bar: rgb(0xFF, 0xF0, 0xC2),
        dialog_accent: rgb(0xF2, 0x6B, 0x3A),
        info_bg: rgb(0xFF, 0xF0, 0xC2),
        header_alt: rgb(0xFF, 0xF4, 0xEC),
        sep: rgb(0xFF, 0xC8, 0xA8),
        warning: rgb(0x9A, 0x5A, 0x10),
        danger: rgb(0xC9, 0x3F, 0x2E),
    }
}

fn mac_light() -> Palette {
    Palette {
        bg_window: rgb(0xF5, 0xF5, 0xF7),
        bg_pane: rgb(0xFF, 0xFF, 0xFF),
        bg_toolbar: rgb(0xF2, 0xF2, 0xF7),
        bg_strip: rgb(0xE8, 0xE8, 0xED),
        border: rgb(0xE5, 0xE5, 0xEA),
        border_strong: rgb(0xD1, 0xD1, 0xD6),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xF5, 0xF5, 0xF7),
        text: rgb(0x1D, 0x1D, 0x1F),
        text_dim: rgb(0x6E, 0x6E, 0x73),
        text_muted: rgb(0x8E, 0x8E, 0x93),
        sel_active: rgb(0x00, 0x7A, 0xFF),
        sel_inactive: rgb(0xE5, 0xF0, 0xFE),
        trace: rgb(0xF2, 0xF8, 0xFF),
        hover: rgb(0xE8, 0xE8, 0xED),
        hover_alt: rgb(0xF0, 0xF0, 0xF5),
        accent: rgb(0x00, 0x7A, 0xFF),
        accent_soft: rgb(0xE8, 0xF2, 0xFE),
        icon_off: rgb(0xAE, 0xAE, 0xB2),
        row_alt: rgb(0xFA, 0xFA, 0xFC),
        tab_bg: rgb(0xEC, 0xEC, 0xF0),
        tab_close: rgb(0xC7, 0xC7, 0xCC),
        tab_plus: rgb(0xEE, 0xEE, 0xF2),
        nav_bg: rgb(0xE8, 0xE8, 0xED),
        field_border: rgb(0xD1, 0xD1, 0xD6),
        field_border_hover: rgb(0x00, 0x7A, 0xFF),
        search_border: rgb(0xD1, 0xD1, 0xD6),
        status_bg: rgb(0xF5, 0xF5, 0xF7),
        guide: rgb(0xE5, 0xE5, 0xEA),
        guide_strong: rgba(0x00, 0x7A, 0xFF, 18),
        error: rgb(0xFF, 0x3B, 0x30),
        selection_bg: rgb(0xCC, 0xE4, 0xFF),
        dialog_bar: rgb(0xF2, 0xF2, 0xF7),
        dialog_accent: rgb(0x00, 0x7A, 0xFF),
        info_bg: rgb(0xE8, 0xF2, 0xFE),
        header_alt: rgb(0xF5, 0xF5, 0xF7),
        sep: rgb(0xE5, 0xE5, 0xEA),
        warning: rgb(0xFF, 0x9F, 0x0A),
        danger: rgb(0xFF, 0x3B, 0x30),
    }
}

fn win11() -> Palette {
    Palette {
        bg_window: rgb(0xF3, 0xF6, 0xF5),
        bg_pane: rgb(0xFA, 0xFC, 0xFB),
        bg_toolbar: rgb(0xF0, 0xF3, 0xF2),
        bg_strip: rgb(0xE5, 0xE9, 0xE8),
        border: rgb(0xDC, 0xE2, 0xE1),
        border_strong: rgb(0xC3, 0xCB, 0xC9),
        list_bg: rgb(0xFA, 0xFC, 0xFB),
        header_bg: rgb(0xF3, 0xF6, 0xF5),
        text: rgb(0x1A, 0x1A, 0x1A),
        text_dim: rgb(0x4A, 0x4A, 0x4A),
        text_muted: rgb(0x6E, 0x6E, 0x6E),
        sel_active: rgb(0x00, 0x67, 0xC0),
        sel_inactive: rgb(0xCC, 0xE0, 0xF5),
        trace: rgb(0xE8, 0xF2, 0xFB),
        hover: rgb(0xE0, 0xEB, 0xF5),
        hover_alt: rgb(0xF0, 0xF6, 0xFC),
        accent: rgb(0x00, 0x67, 0xC0),
        accent_soft: rgb(0xE8, 0xF2, 0xFB),
        icon_off: rgb(0x9E, 0x9E, 0x9E),
        row_alt: rgb(0xF0, 0xF4, 0xF3),
        tab_bg: rgb(0xE8, 0xEC, 0xEB),
        tab_close: rgb(0xBF, 0xBF, 0xBF),
        tab_plus: rgb(0xEE, 0xF2, 0xF1),
        nav_bg: rgb(0xE5, 0xEA, 0xE9),
        field_border: rgb(0xC9, 0xD0, 0xCE),
        field_border_hover: rgb(0x00, 0x67, 0xC0),
        search_border: rgb(0xC9, 0xD0, 0xCE),
        status_bg: rgb(0xF3, 0xF6, 0xF5),
        guide: rgb(0xDC, 0xE2, 0xE1),
        guide_strong: rgba(0x00, 0x67, 0xC0, 18),
        error: rgb(0xC4, 0x2B, 0x1C),
        selection_bg: rgb(0xCC, 0xE0, 0xF5),
        dialog_bar: rgb(0xF0, 0xF3, 0xF2),
        dialog_accent: rgb(0x00, 0x67, 0xC0),
        info_bg: rgb(0xE8, 0xF2, 0xFB),
        header_alt: rgb(0xF3, 0xF6, 0xF5),
        sep: rgb(0xDC, 0xE2, 0xE1),
        warning: rgb(0x9D, 0x5D, 0x00),
        danger: rgb(0xC4, 0x2B, 0x1C),
    }
}

fn bright() -> Palette {
    Palette {
        bg_window: rgba(0xF7, 0xFA, 0xFE, 216),
        bg_pane: rgba(0xFB, 0xFD, 0xFF, 218),
        bg_toolbar: rgba(0xF2, 0xF8, 0xFF, 226),
        bg_strip: rgba(0xE6, 0xF0, 0xFA, 230),
        border: rgba(0xCF, 0xDE, 0xED, 228),
        border_strong: rgba(0xAF, 0xC8, 0xE0, 234),
        list_bg: rgba(0xFF, 0xFF, 0xFF, 246),
        header_bg: rgba(0xF0, 0xF7, 0xFF, 236),
        text: rgb(0x0F, 0x1A, 0x24),
        text_dim: rgb(0x2E, 0x40, 0x52),
        text_muted: rgb(0x4A, 0x5D, 0x70),
        sel_active: rgb(0x00, 0xA8, 0x96),
        sel_inactive: rgb(0xD0, 0xF0, 0xEC),
        trace: rgba(0xE0, 0xF8, 0xF4, 240),
        hover: rgba(0xD6, 0xF2, 0xEC, 236),
        hover_alt: rgba(0xEE, 0xFA, 0xF6, 238),
        accent: rgb(0x00, 0xA8, 0x96),
        accent_soft: rgba(0xE0, 0xF8, 0xF4, 240),
        icon_off: rgb(0xAE, 0xC5, 0xD9),
        row_alt: rgba(0xF8, 0xFC, 0xFB, 240),
        tab_bg: rgba(0xEC, 0xF2, 0xF4, 232),
        tab_close: rgb(0xB9, 0xC8, 0xD8),
        tab_plus: rgba(0xEE, 0xF7, 0xF6, 232),
        nav_bg: rgba(0xE6, 0xF2, 0xF0, 226),
        field_border: rgba(0xBE, 0xD4, 0xD8, 236),
        field_border_hover: rgb(0x00, 0xA8, 0x96),
        search_border: rgba(0xB8, 0xD2, 0xD8, 236),
        status_bg: rgba(0xEE, 0xF7, 0xF6, 228),
        guide: rgba(0xDA, 0xEA, 0xE8, 234),
        guide_strong: rgba(0x00, 0xA8, 0x96, 26),
        error: rgb(0xB0, 0x2E, 0x2E),
        selection_bg: rgb(0xC3, 0xEE, 0xE8),
        dialog_bar: rgba(0xF2, 0xF9, 0xF8, 236),
        dialog_accent: rgb(0x00, 0xA8, 0x96),
        info_bg: rgba(0xE4, 0xF8, 0xF4, 236),
        header_alt: rgba(0xEA, 0xF5, 0xF4, 234),
        sep: rgba(0xD2, 0xE4, 0xE6, 234),
        warning: rgb(0x9A, 0x62, 0x1E),
        danger: rgb(0xBC, 0x34, 0x34),
    }
}

fn warm() -> Palette {
    Palette {
        bg_window: rgb(0xFA, 0xF7, 0xF2),
        bg_pane: rgb(0xFF, 0xFD, 0xFA),
        bg_toolbar: rgb(0xF7, 0xF3, 0xEC),
        bg_strip: rgb(0xEE, 0xE8, 0xDD),
        border: rgb(0xE2, 0xDA, 0xCC),
        border_strong: rgb(0xCC, 0xC0, 0xAD),
        list_bg: rgb(0xFF, 0xFD, 0xFA),
        header_bg: rgb(0xFA, 0xF7, 0xF2),
        text: rgb(0x2B, 0x25, 0x1C),
        text_dim: rgb(0x5C, 0x52, 0x44),
        text_muted: rgb(0x7A, 0x6E, 0x5E),
        sel_active: rgb(0xC2, 0x7A, 0x4A),
        sel_inactive: rgb(0xF0, 0xDF, 0xCC),
        trace: rgb(0xF7, 0xEB, 0xDA),
        hover: rgb(0xF2, 0xE8, 0xD8),
        hover_alt: rgb(0xFA, 0xF3, 0xE8),
        accent: rgb(0xC2, 0x7A, 0x4A),
        accent_soft: rgb(0xF7, 0xEB, 0xDA),
        icon_off: rgb(0xB5, 0xA8, 0x94),
        row_alt: rgb(0xFC, 0xF9, 0xF4),
        tab_bg: rgb(0xF2, 0xEC, 0xE2),
        tab_close: rgb(0xD5, 0xC8, 0xB5),
        tab_plus: rgb(0xF5, 0xEF, 0xE5),
        nav_bg: rgb(0xEE, 0xE8, 0xDD),
        field_border: rgb(0xD5, 0xC8, 0xB5),
        field_border_hover: rgb(0xC2, 0x7A, 0x4A),
        search_border: rgb(0xD5, 0xC8, 0xB5),
        status_bg: rgb(0xF7, 0xF3, 0xEC),
        guide: rgb(0xE2, 0xDA, 0xCC),
        guide_strong: rgba(0xC2, 0x7A, 0x4A, 18),
        error: rgb(0xB0, 0x3A, 0x2E),
        selection_bg: rgb(0xF0, 0xDF, 0xCC),
        dialog_bar: rgb(0xF7, 0xF3, 0xEC),
        dialog_accent: rgb(0xC2, 0x7A, 0x4A),
        info_bg: rgb(0xF7, 0xEB, 0xDA),
        header_alt: rgb(0xFA, 0xF7, 0xF2),
        sep: rgb(0xE2, 0xDA, 0xCC),
        warning: rgb(0x9A, 0x6A, 0x1E),
        danger: rgb(0xB0, 0x3A, 0x2E),
    }
}

fn dark() -> Palette {
    Palette {
        bg_window: rgb(0x1B, 0x1F, 0x24),
        bg_pane: rgb(0x20, 0x25, 0x2B),
        bg_toolbar: rgb(0x1E, 0x23, 0x29),
        bg_strip: rgb(0x2A, 0x30, 0x38),
        border: rgb(0x3A, 0x42, 0x4B),
        border_strong: rgb(0x4A, 0x53, 0x5D),
        list_bg: rgb(0x17, 0x1B, 0x20),
        header_bg: rgb(0x29, 0x2F, 0x37),
        text: rgb(0xF5, 0xF5, 0xF7),
        text_dim: rgb(0xBE, 0xC6, 0xD0),
        text_muted: rgb(0x9E, 0xA8, 0xB2),
        sel_active: rgb(0x2F, 0x6F, 0xB5),
        sel_inactive: rgb(0x31, 0x47, 0x60),
        trace: rgb(0x24, 0x37, 0x49),
        hover: rgb(0x2C, 0x3E, 0x52),
        hover_alt: rgb(0x26, 0x32, 0x3F),
        accent: rgb(0x5B, 0x9B, 0xD5),
        accent_soft: rgb(0x1D, 0x3A, 0x55),
        icon_off: rgb(0x5D, 0x68, 0x74),
        row_alt: rgb(0x1A, 0x1F, 0x25),
        tab_bg: rgb(0x24, 0x2A, 0x31),
        tab_close: rgb(0x3A, 0x42, 0x4B),
        tab_plus: rgb(0x28, 0x2E, 0x36),
        nav_bg: rgb(0x32, 0x3A, 0x43),
        field_border: rgb(0x3A, 0x42, 0x4B),
        field_border_hover: rgb(0x4A, 0x80, 0xB5),
        search_border: rgb(0x3A, 0x42, 0x4B),
        status_bg: rgb(0x1B, 0x1F, 0x24),
        guide: rgb(0x32, 0x3A, 0x43),
        guide_strong: rgba(0x5B, 0x9B, 0xD5, 40),
        error: rgb(0xFF, 0x7B, 0x72),
        selection_bg: rgb(0x24, 0x47, 0x6A),
        dialog_bar: rgb(0x25, 0x2B, 0x32),
        dialog_accent: rgb(0x3E, 0x70, 0x99),
        info_bg: rgb(0x1D, 0x3A, 0x55),
        header_alt: rgb(0x22, 0x28, 0x30),
        sep: rgb(0x33, 0x3B, 0x44),
        warning: rgb(0xD2, 0x99, 0x22),
        danger: rgb(0xF8, 0x51, 0x49),
    }
}

static PALETTES: OnceLock<[Palette; 9]> = OnceLock::new();
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn palettes() -> &'static [Palette; 9] {
    PALETTES.get_or_init(|| {
        [
            candy(),
            sky(),
            starry(),
            sunset(),
            mac_light(),
            win11(),
            bright(),
            warm(),
            dark(),
        ]
    })
}

pub fn current() -> &'static Palette {
    palette_of(current_theme())
}

pub fn palette_of(theme: Theme) -> &'static Palette {
    match theme {
        Theme::System => {
            if auto_flags().0 {
                &palettes()[Theme::Dark.index()]
            } else {
                &palettes()[Theme::Candy.index()]
            }
        }
        Theme::TimeOfDay => {
            if auto_flags().1 {
                &palettes()[Theme::Dark.index()]
            } else {
                &palettes()[Theme::Candy.index()]
            }
        }
        t => &palettes()[t.index()],
    }
}

pub fn current_theme() -> Theme {
    Theme::from_index(CURRENT.load(Ordering::Relaxed))
}

fn legacy_theme_from_saved(raw: &str) -> Option<Theme> {
    let s = raw.trim();
    let i: usize = s.strip_prefix("v2:").unwrap_or(s).parse().ok()?;
    Some(match i {
        0 => Theme::MacLight,
        1 => Theme::Win11,
        2 => Theme::Bright,
        3 => Theme::Warm,
        4 => Theme::Dark,
        5 => Theme::System,
        6 => Theme::TimeOfDay,
        7 | 8 => Theme::System,
        _ => return None,
    })
}

fn theme_from_saved(raw: &str) -> Option<Theme> {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("v3:") {
        let i: usize = rest.parse().ok()?;
        return Theme::ALL.get(i).copied();
    }
    legacy_theme_from_saved(s)
}

/// The older muted light palettes (0..=3 in the v2 format) are retired as
/// defaults because they read as grey/dim. Move those installations to the
/// bright candy skin once, while keeping Dark and automatic choices intact.
fn should_migrate_legacy(raw: &str) -> bool {
    let s = raw.trim();
    let legacy = match s.strip_prefix("v3:") {
        Some(_) => return false,
        None => s.strip_prefix("v2:").unwrap_or(s),
    };
    matches!(legacy.parse::<usize>(), Ok(0..=3))
}

pub fn set(theme: Theme) {
    CURRENT.store(theme.index(), Ordering::Relaxed);
    let _ = std::fs::write(config_path(), format!("v3:{}", theme.index()));
}

fn auto_flags() -> (bool, bool) {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    struct Cache {
        at: Instant,
        system_dark: bool,
        night: bool,
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new(Cache {
            at: Instant::now() - Duration::from_secs(60),
            system_dark: false,
            night: false,
        })
    });
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if guard.at.elapsed() > Duration::from_secs(10) {
        guard.at = Instant::now();
        guard.system_dark = system_prefers_dark();
        guard.night = night_now();
    }
    (guard.system_dark, guard.night)
}

#[cfg(windows)]
fn system_prefers_dark() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme").ok())
        .map(|light| light == 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn system_prefers_dark() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "Dark")
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        // GTK settings file covers UKUI / DDE / Xfce / MATE; gsettings covers GNOME.
        if let Some(home) = std::env::var_os("HOME") {
            let ini = std::path::PathBuf::from(home)
                .join(".config/gtk-3.0/settings.ini");
            if let Ok(text) = std::fs::read_to_string(ini) {
                if text.lines().any(|l| {
                    let l = l.trim();
                    l.starts_with("gtk-application-prefer-dark-theme")
                        && l.split('=').nth(1).map(|v| v.trim() == "1" || v.trim() == "true").unwrap_or(false)
                }) {
                    return true;
                }
            }
        }
        std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("dark"))
            .unwrap_or(false)
    }
}

fn night_now() -> bool {
    use chrono::Timelike;
    is_night_hour(chrono::Local::now().hour())
}

fn is_night_hour(hour: u32) -> bool {
    hour >= 19 || hour < 7
}

pub fn is_dark() -> bool {
    match current_theme() {
        Theme::Dark => true,
        Theme::System => auto_flags().0,
        Theme::TimeOfDay => auto_flags().1,
        _ => false,
    }
}

pub fn is_sage() -> bool {
    false
}

pub fn is_xp() -> bool {
    false
}

pub fn is_bright() -> bool {
    matches!(current_theme(), Theme::Bright)
}

pub fn selection_radius() -> u8 {
    match current_theme() {
        Theme::Candy | Theme::Sky | Theme::Starry | Theme::Sunset => 8,
        Theme::MacLight | Theme::Win11 | Theme::Bright | Theme::Warm => 6,
        _ => 0,
    }
}

/// Three-stop horizontal gradient for the menu bar and toolbar, borrowed from
/// the star-chart skin's `--skin-nav`. Older palettes return `None` and stay
/// flat.
pub fn gradient() -> Option<[Color32; 3]> {
    match current_theme() {
        Theme::Candy => Some([
            rgb(0xFF, 0xC2, 0xD0),
            rgb(0xFF, 0xE8, 0xAC),
            rgb(0xFF, 0xC2, 0xD0),
        ]),
        Theme::Sky => Some([
            rgb(0xB8, 0xE8, 0xFF),
            rgb(0xF6, 0xFB, 0xFF),
            rgb(0xB8, 0xE8, 0xFF),
        ]),
        Theme::Starry => Some([
            rgb(0xD9, 0xD2, 0xFF),
            rgb(0xFF, 0xF6, 0xD6),
            rgb(0xD9, 0xD2, 0xFF),
        ]),
        Theme::Sunset => Some([
            rgb(0xFF, 0xC0, 0x9E),
            rgb(0xFF, 0xE2, 0x9A),
            rgb(0xFF, 0xC0, 0x9E),
        ]),
        _ => None,
    }
}

pub fn next() -> Theme {
    let t = Theme::from_index(current_theme().index() + 1);
    set(t);
    t
}

fn config_path() -> PathBuf {
    crate::model::state_dir().join("theme.txt")
}

static SESSION_OVERRIDE: AtomicUsize = AtomicUsize::new(0);

pub fn mark_session_override() {
    SESSION_OVERRIDE.store(1, Ordering::Relaxed);
}

pub fn load() {
    if SESSION_OVERRIDE.load(Ordering::Relaxed) != 0 {
        return;
    }
    if let Ok(s) = std::fs::read_to_string(config_path()) {
        if let Some(t) = theme_from_saved(&s) {
            CURRENT.store(t.index(), Ordering::Relaxed);
        }
        if should_migrate_legacy(&s) {
            set(Theme::Candy);
        }
    }
}

pub fn set_for_session(theme: Theme) {
    CURRENT.store(theme.index(), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_palettes_have_distinct_backgrounds() {
        let ps = palettes();
        for i in 0..ps.len() {
            for j in (i + 1)..ps.len() {
                assert_ne!(
                    ps[i].bg_window, ps[j].bg_window,
                    "themes {i} and {j} look the same"
                );
            }
        }
    }

    #[test]
    fn dark_theme_text_contrasts_with_its_background() {
        let p = palettes()[Theme::Dark.index()];
        assert!(p.text.r() > p.bg_window.r());
        assert!(p.text.g() > p.bg_window.g());
        assert!(p.text.b() > p.bg_window.b());
    }

    #[test]
    fn index_round_trip() {
        for t in Theme::ALL {
            assert_eq!(Theme::from_index(t.index()), t);
        }
    }

    #[test]
    fn bright_is_translucent_teal() {
        let bright = palettes()[Theme::Bright.index()];
        assert!(bright.bg_window.a() < 255, "window must be translucent");
        assert!(bright.nav_bg.a() < 255, "sidebar must be translucent");
        assert!(bright.list_bg.a() > bright.bg_window.a(), "list more opaque than chrome");
        assert!(bright.accent.g() > bright.accent.r() + 100, "teal accent");
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(bright.text) < 200);
        let bg = bright.selection_bg;
        let ac = bright.accent;
        let dist = (bg.r() as i32 - ac.r() as i32).abs()
            + (bg.g() as i32 - ac.g() as i32).abs()
            + (bg.b() as i32 - ac.b() as i32).abs();
        assert!(dist > 120);
        let saved = current_theme();
        set_for_session(Theme::Bright);
        assert!(is_bright());
        set_for_session(saved);
    }

    #[test]
    fn legacy_theme_indexes_are_migrated() {
        assert_eq!(theme_from_saved("0"), Some(Theme::MacLight));
        assert_eq!(theme_from_saved("1"), Some(Theme::Win11));
        assert_eq!(theme_from_saved("2"), Some(Theme::Bright));
        assert_eq!(theme_from_saved("3"), Some(Theme::Warm));
        assert_eq!(theme_from_saved("4"), Some(Theme::Dark));
        assert_eq!(theme_from_saved("5"), Some(Theme::System));
        assert_eq!(theme_from_saved("6"), Some(Theme::TimeOfDay));
        assert_eq!(theme_from_saved("v2:0"), Some(Theme::MacLight));
        assert_eq!(theme_from_saved("v2:1"), Some(Theme::Win11));
        assert_eq!(theme_from_saved("v2:99"), None);
        assert_eq!(theme_from_saved("garbage"), None);
        for t in Theme::ALL {
            assert_eq!(theme_from_saved(&format!("v3:{}", t.index())), Some(t));
        }
        assert_eq!(theme_from_saved("v3:99"), None);
    }

    #[test]
    fn dim_legacy_light_themes_migrate_to_candy() {
        assert!(should_migrate_legacy("v2:0"));
        assert!(should_migrate_legacy("v2:1"));
        assert!(should_migrate_legacy("1"));
        assert!(!should_migrate_legacy("v2:4")); // Dark stays dark
        assert!(!should_migrate_legacy("v2:5")); // System stays automatic
        assert!(!should_migrate_legacy("v3:5")); // Win11 explicitly chosen
    }

    #[test]
    fn the_automatic_themes_resolve_to_a_palette() {
        let light = palettes()[Theme::Candy.index()].bg_window;
        let dark = palettes()[Theme::Dark.index()].bg_window;
        for t in [Theme::System, Theme::TimeOfDay] {
            assert!(t.is_automatic());
            let resolved = palette_of(t).bg_window;
            assert!(resolved == dark || resolved == light);
        }
        assert!(!Theme::Bright.is_automatic());
    }

    #[test]
    fn the_dark_hours_run_from_seven_in_the_evening_until_seven_in_the_morning() {
        assert!(!is_night_hour(7));
        assert!(!is_night_hour(12));
        assert!(!is_night_hour(18));
        assert!(is_night_hour(19));
        assert!(is_night_hour(23));
        assert!(is_night_hour(0));
        assert!(is_night_hour(6));
    }

    #[test]
    fn the_system_setting_is_read_without_panicking() {
        let dark = system_prefers_dark();
        assert!(dark || !dark);
    }

    #[test]
    fn selection_background_is_readable_against_accent_in_every_theme() {
        for t in Theme::ALL {
            let p = palette_of(t);
            let dist = (p.selection_bg.r() as i32 - p.accent.r() as i32).abs()
                + (p.selection_bg.g() as i32 - p.accent.g() as i32).abs()
                + (p.selection_bg.b() as i32 - p.accent.b() as i32).abs();
            assert!(
                dist > 120,
                "{t:?}: selection_bg {:?} and accent {:?} are too close (dist {dist})",
                p.selection_bg,
                p.accent
            );
        }
    }

    #[test]
    fn modern_light_themes_use_rounded_rows() {
        for t in [Theme::Candy, Theme::Sky, Theme::Starry, Theme::Sunset] {
            set_for_session(t);
            assert_eq!(selection_radius(), 8, "{t:?} should use rounded rows");
        }
        for t in [Theme::MacLight, Theme::Win11, Theme::Bright, Theme::Warm] {
            set_for_session(t);
            assert_eq!(selection_radius(), 6, "{t:?} should use rounded rows");
        }
        set_for_session(Theme::Dark);
        assert_eq!(selection_radius(), 0);
    }

    #[test]
    fn candy_skins_are_bright_and_have_gradients() {
        let saved = current_theme();
        for t in [Theme::Candy, Theme::Sky, Theme::Starry, Theme::Sunset] {
            set_for_session(t);
            let p = palette_of(t);
            let lum = p.bg_window.r() as u32 + p.bg_window.g() as u32 + p.bg_window.b() as u32;
            assert!(lum > 700, "{t:?} must stay bright (lum {lum})");
            let ink = p.text.r() as u32 + p.text.g() as u32 + p.text.b() as u32;
            assert!(ink < 360, "{t:?} needs dark ink (ink {ink})");
            let g = gradient().expect("candy skins paint a gradient");
            assert_eq!(g.len(), 3);
            assert_ne!(g[0], g[1], "{t:?} gradient must have visible colour movement");
        }
        set_for_session(Theme::Dark);
        assert!(gradient().is_none());
        set_for_session(saved);
    }
}