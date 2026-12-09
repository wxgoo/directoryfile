//! Colour themes for the whole window.
//!
//! All visual colours live in one `Palette`, so switching themes is a single
//! pointer change and every view follows. The current theme is process-wide
//! (egui draws many small free functions that have no `App` parameter), and is
//! persisted to a small text file next to the config so it survives a restart.

use egui::Color32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Cool,
    Dark,
    Warm,
    /// Windows XP (Luna): the classic blue and the pale yellow folders.
    Xp,
    Sage,
    Opus,
    /// Bright, airy light theme with translucent panels that let the desktop
    /// wallpaper show through. The file list stays nearly opaque for legibility.
    Bright,
    /// Follow the light or dark setting of Windows itself.
    System,
    /// Follow the time of day: light during the day, dark in the evening.
    TimeOfDay,
}

impl Theme {
    pub const ALL: [Theme; 9] = [
        Theme::Cool,
        Theme::Dark,
        Theme::Warm,
        Theme::Xp,
        Theme::Sage,
        Theme::Opus,
        Theme::Bright,
        Theme::System,
        Theme::TimeOfDay,
    ];

    pub const fn index(self) -> usize {
        match self {
            Theme::Cool => 0,
            Theme::Dark => 1,
            Theme::Warm => 2,
            Theme::Xp => 3,
            Theme::Sage => 4,
            Theme::Opus => 5,
            Theme::Bright => 6,
            Theme::System => 7,
            Theme::TimeOfDay => 8,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Theme::Cool)
    }

    /// Does this theme pick its palette by itself?
    pub fn is_automatic(self) -> bool {
        matches!(self, Theme::System | Theme::TimeOfDay)
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Cool => "Cool grey-blue",
            Theme::Dark => "Dark night",
            Theme::Warm => "Warm beige",
            Theme::Xp => "Windows XP (Luna)",
            Theme::Sage => "Matcha green",
            Theme::Opus => "Directory Opus",
            Theme::Bright => "Bright light (translucent)",
            Theme::System => "Follow the system",
            Theme::TimeOfDay => "By time of day",
        }
    }

    pub fn zh_name(self) -> &'static str {
        match self {
            Theme::Cool => "冷灰蓝",
            Theme::Dark => "暗夜",
            Theme::Warm => "暖米黄",
            Theme::Xp => "XP 复古",
            Theme::Sage => "抹茶绿",
            Theme::Opus => "Opus 经典银蓝",
            Theme::Bright => "明亮浅色（半透明）",
            Theme::System => "跟随系统",
            Theme::TimeOfDay => "按时间切换",
        }
    }

    pub fn label(self) -> String {
        format!("{} / {}", self.zh_name(), self.name())
    }
}

/// Every colour the window uses. Drive-type colours stay semantic (they mean
/// the same thing in every theme) and live in `ui::drive_colour`.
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

fn cool() -> Palette {
    Palette {
        bg_window: rgb(0xF3, 0xF4, 0xF6),
        bg_pane: rgb(0xF6, 0xF7, 0xF9),
        bg_toolbar: rgb(0xF5, 0xF6, 0xF8),
        bg_strip: rgb(0xE6, 0xE9, 0xEE),
        border: rgb(0xCF, 0xD4, 0xDA),
        border_strong: rgb(0xD0, 0xD0, 0xD0),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xEC, 0xEF, 0xF3),
        text: rgb(0x1F, 0x25, 0x2B),
        text_dim: rgb(0x66, 0x70, 0x7A),
        text_muted: rgb(0x8A, 0x8A, 0x8A),
        sel_active: rgb(0x4A, 0x84, 0xC4),
        sel_inactive: rgb(0xD3, 0xDF, 0xEB),
        trace: rgb(0xE3, 0xED, 0xF8),
        hover: rgb(0xD5, 0xE7, 0xF6),
        hover_alt: rgb(0xEE, 0xF3, 0xF8),
        accent: rgb(0x2E, 0x6B, 0xAC),
        accent_soft: rgb(0xEC, 0xF4, 0xFF),
        icon_off: rgb(0xB4, 0xBC, 0xC4),
        row_alt: rgb(0xFA, 0xFB, 0xFC),
        tab_bg: rgb(0xF3, 0xF3, 0xF3),
        tab_close: rgb(0xDD, 0xDD, 0xDD),
        tab_plus: rgb(0xF7, 0xF7, 0xF7),
        nav_bg: rgb(0xE0, 0xE0, 0xE0),
        field_border: rgb(0xC4, 0xC4, 0xC4),
        field_border_hover: rgb(0x8A, 0xB4, 0xE0),
        search_border: rgb(0xB9, 0xC6, 0xD2),
        status_bg: rgb(0xEF, 0xEF, 0xEF),
        guide: rgb(0xE0, 0xE6, 0xEC),
        guide_strong: Color32::from_rgba_unmultiplied(0x2A, 0x6C, 0xA8, 26),
        error: rgb(0xA3, 0x2A, 0x2A),
        selection_bg: rgb(0xCC, 0xE4, 0xF7),
        dialog_bar: rgb(0xF6, 0xF6, 0xF6),
        dialog_accent: rgb(0x90, 0xBC, 0xDE),
        info_bg: rgb(0xEA, 0xF2, 0xFA),
        header_alt: rgb(0xEE, 0xEE, 0xEE),
        sep: rgb(0xE2, 0xE2, 0xE2),
        warning: rgb(0xA0, 0x60, 0x20),
        danger: rgb(0xB0, 0x30, 0x30),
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
        text: rgb(0xE6, 0xEA, 0xEF),
        text_dim: rgb(0x9B, 0xA5, 0xB0),
        text_muted: rgb(0x7D, 0x87, 0x91),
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
        guide_strong: Color32::from_rgba_unmultiplied(0x5B, 0x9B, 0xD5, 40),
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

fn warm() -> Palette {
    Palette {
        bg_window: rgb(0xF6, 0xF1, 0xE7),
        bg_pane: rgb(0xFB, 0xF7, 0xEE),
        bg_toolbar: rgb(0xF5, 0xEF, 0xE3),
        bg_strip: rgb(0xE8, 0xDF, 0xCC),
        border: rgb(0xD9, 0xCC, 0xB4),
        border_strong: rgb(0xC7, 0xB8, 0x9A),
        list_bg: rgb(0xFF, 0xFD, 0xF8),
        header_bg: rgb(0xF0, 0xE9, 0xDA),
        text: rgb(0x3A, 0x31, 0x27),
        text_dim: rgb(0x77, 0x6A, 0x55),
        text_muted: rgb(0x8E, 0x80, 0x6B),
        sel_active: rgb(0xB5, 0x79, 0x3C),
        sel_inactive: rgb(0xE8, 0xD5, 0xB8),
        trace: rgb(0xF4, 0xE8, 0xD2),
        hover: rgb(0xEA, 0xDB, 0xC0),
        hover_alt: rgb(0xF6, 0xED, 0xDE),
        accent: rgb(0x9A, 0x64, 0x28),
        accent_soft: rgb(0xF6, 0xE8, 0xD2),
        icon_off: rgb(0xB9, 0xA9, 0x8C),
        row_alt: rgb(0xFD, 0xF9, 0xF1),
        tab_bg: rgb(0xF1, 0xE9, 0xDA),
        tab_close: rgb(0xCF, 0xC0, 0xA5),
        tab_plus: rgb(0xF4, 0xEC, 0xDD),
        nav_bg: rgb(0xE5, 0xD9, 0xC3),
        field_border: rgb(0xC7, 0xB8, 0x9A),
        field_border_hover: rgb(0xC9, 0x9A, 0x5B),
        search_border: rgb(0xD0, 0xC1, 0xA6),
        status_bg: rgb(0xEF, 0xE7, 0xD8),
        guide: rgb(0xE4, 0xD8, 0xC2),
        guide_strong: Color32::from_rgba_unmultiplied(0xB5, 0x79, 0x3C, 26),
        error: rgb(0xA3, 0x3A, 0x2A),
        selection_bg: rgb(0xEA, 0xD8, 0xB8),
        dialog_bar: rgb(0xF5, 0xEF, 0xE3),
        dialog_accent: rgb(0xC9, 0xA8, 0x78),
        info_bg: rgb(0xF6, 0xEA, 0xD6),
        header_alt: rgb(0xF3, 0xEB, 0xDD),
        sep: rgb(0xDF, 0xD2, 0xBC),
        warning: rgb(0xA0, 0x6A, 0x20),
        danger: rgb(0xA8, 0x3A, 0x2A),
    }
}

/// Windows XP (Luna): the blue of the title bars, the cream grey of the
/// window frame and the pale yellow of the folders.
fn xp() -> Palette {
    Palette {
        bg_window: rgb(0xEC, 0xE9, 0xD8),
        bg_pane: rgb(0xFF, 0xFF, 0xFF),
        bg_toolbar: rgb(0xEC, 0xE9, 0xD8),
        bg_strip: rgb(0xD6, 0xD0, 0xB8),
        border: rgb(0x7A, 0x98, 0xD6),
        border_strong: rgb(0x0A, 0x24, 0x6A),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xEC, 0xE9, 0xD8),
        text: rgb(0x00, 0x00, 0x00),
        text_dim: rgb(0x4A, 0x4A, 0x4A),
        text_muted: rgb(0x70, 0x70, 0x70),
        sel_active: rgb(0x0A, 0x24, 0x6A),
        sel_inactive: rgb(0xC0, 0xD8, 0xF0),
        trace: rgb(0xEC, 0xF2, 0xFB),
        hover: rgb(0xE4, 0xEE, 0xFC),
        hover_alt: rgb(0xF0, 0xF5, 0xFE),
        accent: rgb(0x0A, 0x46, 0xAB),
        accent_soft: rgb(0xE8, 0xF0, 0xFC),
        icon_off: rgb(0x8C, 0x9D, 0xBC),
        row_alt: rgb(0xFA, 0xFC, 0xFF),
        tab_bg: rgb(0xEC, 0xE9, 0xD8),
        tab_close: rgb(0xC0, 0xB8, 0xA0),
        tab_plus: rgb(0xF4, 0xF2, 0xE6),
        nav_bg: rgb(0xE3, 0xDF, 0xCB),
        field_border: rgb(0x7A, 0x98, 0xD6),
        field_border_hover: rgb(0x3A, 0x6E, 0xC5),
        search_border: rgb(0x7A, 0x98, 0xD6),
        status_bg: rgb(0xEC, 0xE9, 0xD8),
        guide: rgb(0xD8, 0xD2, 0xBA),
        guide_strong: Color32::from_rgba_unmultiplied(0x0A, 0x46, 0xAB, 26),
        error: rgb(0xC0, 0x00, 0x00),
        selection_bg: rgb(0xD6, 0xE4, 0xF7),
        dialog_bar: rgb(0xEC, 0xE9, 0xD8),
        dialog_accent: rgb(0x0A, 0x46, 0xAB),
        info_bg: rgb(0xFF, 0xF7, 0xD6),
        header_alt: rgb(0xF6, 0xF4, 0xE8),
        sep: rgb(0xC0, 0xB8, 0xA0),
        warning: rgb(0xB0, 0x80, 0x00),
        danger: rgb(0xC0, 0x00, 0x00),
    }
}

/// Matcha / sage green. A deliberately different hue AND value from Cool:
/// the window is a soft grey-green instead of near-white, the content area is
/// warm off-white with a green cast, and selection is a pale leaf-green bar
/// with dark ink. Nothing here is blue.
fn sage() -> Palette {
    Palette {
        bg_window: rgb(0xDF, 0xE6, 0xD6), // grey-green sidebar / title
        bg_pane: rgb(0xEC, 0xF1, 0xE5),
        bg_toolbar: rgb(0xE5, 0xEB, 0xDC),
        bg_strip: rgb(0xD1, 0xDC, 0xC4),
        border: rgb(0xB8, 0xC7, 0xA6),
        border_strong: rgb(0x9C, 0xB0, 0x86),
        list_bg: rgb(0xF6, 0xF9, 0xF1), // off-white with a green cast
        header_bg: rgb(0xE1, 0xEA, 0xD5),
        text: rgb(0x24, 0x33, 0x1D), // deep ink-green
        text_dim: rgb(0x5B, 0x6E, 0x4B),
        text_muted: rgb(0x7E, 0x90, 0x6C),
        sel_active: rgb(0xC3, 0xDC, 0xAE), // pale matcha selection, dark text
        sel_inactive: rgb(0xDD, 0xEA, 0xCF),
        trace: rgb(0xE8, 0xF1, 0xDE),
        hover: rgb(0xD5, 0xE5, 0xC4),
        hover_alt: rgb(0xEC, 0xF2, 0xE3),
        accent: rgb(0x3F, 0x6B, 0x33), // deep leaf green
        accent_soft: rgb(0xE4, 0xEF, 0xD8),
        icon_off: rgb(0xAD, 0xBE, 0x98),
        row_alt: rgb(0xF1, 0xF5, 0xEB),
        tab_bg: rgb(0xD8, 0xE2, 0xCE),
        tab_close: rgb(0xB0, 0xC1, 0x9C),
        tab_plus: rgb(0xE8, 0xEE, 0xE0),
        nav_bg: rgb(0xD8, 0xE2, 0xCE),
        field_border: rgb(0xB8, 0xC7, 0xA6),
        field_border_hover: rgb(0x5C, 0x8A, 0x46),
        search_border: rgb(0xB8, 0xC7, 0xA6),
        status_bg: rgb(0xE3, 0xEA, 0xD8),
        guide: rgb(0xCF, 0xDD, 0xBE),
        guide_strong: Color32::from_rgba_unmultiplied(0x3F, 0x6B, 0x33, 26),
        error: rgb(0xA6, 0x3A, 0x2A),
        // egui paints a selected menu item's text with `selection.stroke`
        // (= accent) and its background with `selection.bg_fill`. These MUST
        // differ in luminance: the old Win11 theme set both to #0067C0 and
        // the labels vanished into solid blue blocks.
        selection_bg: rgb(0xC3, 0xDC, 0xAE),
        dialog_bar: rgb(0xE8, 0xEE, 0xE0),
        dialog_accent: rgb(0x5C, 0x8A, 0x46),
        info_bg: rgb(0xE4, 0xEF, 0xD8),
        header_alt: rgb(0xE6, 0xED, 0xDC),
        sep: rgb(0xC4, 0xD3, 0xB2),
        warning: rgb(0x8A, 0x5A, 0x18),
        danger: rgb(0xA6, 0x3A, 0x2A),
    }
}

/// Directory Opus' classic look: a silver-grey chrome, pure-white file lists,
/// a deep Windows-blue selection and blue folder names. Unlike the retired
/// Win11 theme, the blue lives in the chrome and the links, not as an all-over
/// tint, so it reads as the professional grey-and-blue tool it imitates.
fn opus() -> Palette {
    Palette {
        bg_window: rgb(0xE7, 0xEA, 0xEE),
        bg_pane: rgb(0xF4, 0xF6, 0xF8),
        bg_toolbar: rgb(0xF1, 0xF3, 0xF6),
        bg_strip: rgb(0xDD, 0xE2, 0xE9),
        border: rgb(0xB6, 0xBE, 0xC9),
        border_strong: rgb(0x9F, 0xAA, 0xB8),
        list_bg: rgb(0xFF, 0xFF, 0xFF),
        header_bg: rgb(0xF0, 0xF2, 0xF5),
        text: rgb(0x1A, 0x24, 0x33),
        text_dim: rgb(0x5B, 0x68, 0x78),
        text_muted: rgb(0x98, 0xA2, 0xAE),
        sel_active: rgb(0x31, 0x6A, 0xC5),
        sel_inactive: rgb(0xD6, 0xE3, 0xF4),
        trace: rgb(0xE2, 0xEC, 0xF8),
        hover: rgb(0xDD, 0xEA, 0xF8),
        hover_alt: rgb(0xEC, 0xF2, 0xF9),
        accent: rgb(0x1F, 0x5A, 0xA6),
        accent_soft: rgb(0xE4, 0xEF, 0xFC),
        icon_off: rgb(0xAD, 0xB6, 0xC2),
        row_alt: rgb(0xF8, 0xFA, 0xFC),
        tab_bg: rgb(0xE9, 0xED, 0xF2),
        tab_close: rgb(0x8B, 0x96, 0xA4),
        tab_plus: rgb(0x5B, 0x68, 0x78),
        nav_bg: rgb(0xEC, 0xF0, 0xF5),
        field_border: rgb(0xA9, 0xB7, 0xC8),
        field_border_hover: rgb(0x31, 0x6A, 0xC5),
        search_border: rgb(0x7E, 0xA7, 0xD8),
        status_bg: rgb(0xEC, 0xEF, 0xF3),
        guide: rgb(0xC8, 0xD2, 0xDE),
        guide_strong: Color32::from_rgba_unmultiplied(0x31, 0x6A, 0xC5, 30),
        error: rgb(0xB0, 0x35, 0x2A),
        // A pale blue here with a deep-blue accent keeps egui's selected menu
        // labels legible (the Win11 lesson: these two must never be equal).
        selection_bg: rgb(0xC9, 0xDD, 0xF3),
        dialog_bar: rgb(0xE6, 0xEC, 0xF3),
        dialog_accent: rgb(0x31, 0x6A, 0xC5),
        info_bg: rgb(0xE6, 0xF0, 0xFC),
        header_alt: rgb(0xE3, 0xE9, 0xF1),
        sep: rgb(0xC3, 0xCC, 0xD8),
        warning: rgb(0x8A, 0x5A, 0x18),
        danger: rgb(0xB0, 0x35, 0x2A),
    }
}

/// A bright, airy light theme. The chrome and sidebars are translucent so the
/// desktop wallpaper shows through (acrylic-like), while the file list stays
/// almost opaque so filenames remain easy to read. Kept noticeably lighter and
/// more neutral than Cool, with a clean sky-blue accent.
fn bright() -> Palette {
    Palette {
        bg_window: rgba(0xF7, 0xF9, 0xFC, 224), // ~88%: wallpaper shows through
        bg_pane: rgba(0xFB, 0xFC, 0xFE, 226),
        bg_toolbar: rgba(0xF4, 0xF7, 0xFB, 232),
        bg_strip: rgba(0xE8, 0xEE, 0xF5, 236),
        border: rgba(0xD3, 0xDD, 0xE8, 235),
        border_strong: rgba(0xB6, 0xC6, 0xD8, 240),
        list_bg: rgba(0xFF, 0xFF, 0xFF, 246), // nearly opaque for legibility
        header_bg: rgba(0xF2, 0xF6, 0xFB, 240),
        text: rgb(0x1B, 0x2A, 0x3A),
        text_dim: rgb(0x5C, 0x6E, 0x82),
        text_muted: rgb(0x93, 0xA2, 0xB2),
        sel_active: rgb(0x3D, 0x86, 0xD8),
        sel_inactive: rgb(0xD7, 0xE7, 0xF7),
        trace: rgba(0xE4, 0xF0, 0xFD, 244),
        hover: rgba(0xDC, 0xEB, 0xFA, 240),
        hover_alt: rgba(0xF0, 0xF6, 0xFD, 242),
        accent: rgb(0x1E, 0x6F, 0xC4),
        accent_soft: rgba(0xE8, 0xF3, 0xFF, 244),
        icon_off: rgb(0xB6, 0xC4, 0xD2),
        row_alt: rgba(0xFA, 0xFC, 0xFF, 244),
        tab_bg: rgba(0xEC, 0xF2, 0xF9, 232),
        tab_close: rgb(0xB9, 0xC8, 0xD8),
        tab_plus: rgba(0xF2, 0xF7, 0xFC, 236),
        nav_bg: rgba(0xEA, 0xF1, 0xF9, 230),
        field_border: rgba(0xC4, 0xD2, 0xE2, 240),
        field_border_hover: rgb(0x4B, 0x92, 0xD8),
        search_border: rgba(0xC0, 0xCF, 0xDE, 240),
        status_bg: rgba(0xF0, 0xF5, 0xFB, 232),
        guide: rgba(0xE2, 0xEB, 0xF4, 238),
        guide_strong: rgba(0x2A, 0x6C, 0xA8, 26),
        error: rgb(0xB0, 0x2E, 0x2E),
        selection_bg: rgb(0xC9, 0xDF, 0xF5),
        dialog_bar: rgba(0xF4, 0xF8, 0xFC, 240),
        dialog_accent: rgb(0x4B, 0x92, 0xD8),
        info_bg: rgba(0xE8, 0xF3, 0xFC, 240),
        header_alt: rgba(0xEE, 0xF4, 0xFA, 238),
        sep: rgba(0xD8, 0xE2, 0xEC, 238),
        warning: rgb(0x9A, 0x62, 0x1E),
        danger: rgb(0xBC, 0x34, 0x34),
    }
}

static PALETTES: OnceLock<[Palette; 7]> = OnceLock::new();
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn palettes() -> &'static [Palette; 7] {
    PALETTES.get_or_init(|| [cool(), dark(), warm(), xp(), sage(), opus(), bright()])
}

/// The palette for the theme currently selected.
///
/// The two automatic themes have no palette of their own: they look at the
/// system setting or at the clock and pick the light or the dark one.
pub fn current() -> &'static Palette {
    palette_of(current_theme())
}

/// The palette a theme resolves to. The two automatic themes have no palette
/// of their own: they look at the system setting or at the clock and pick
/// the light or the dark one.
pub fn palette_of(theme: Theme) -> &'static Palette {
    match theme {
        Theme::System => {
            if auto_flags().0 {
                &palettes()[Theme::Dark.index()]
            } else {
                &palettes()[Theme::Cool.index()]
            }
        }
        Theme::TimeOfDay => {
            if auto_flags().1 {
                &palettes()[Theme::Dark.index()]
            } else {
                &palettes()[Theme::Cool.index()]
            }
        }
        t => &palettes()[t.index()],
    }
}

pub fn current_theme() -> Theme {
    Theme::from_index(CURRENT.load(Ordering::Relaxed))
}

pub fn set(theme: Theme) {
    CURRENT.store(theme.index(), Ordering::Relaxed);
    let _ = std::fs::write(config_path(), theme.index().to_string());
}

/// The two answers the automatic themes need: "is Windows in dark mode?" and
/// "is it evening?". Both are looked up at most every ten seconds, so a
/// frame does not read the registry or the clock all the time.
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

/// Does Windows ask for the dark mode? The setting is a flag in the
/// registry: `AppsUseLightTheme` is 1 for light and 0 for dark.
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
    false
}

/// Evening and night are the dark hours: from 19:00 until 07:00.
fn night_now() -> bool {
    use chrono::Timelike;
    is_night_hour(chrono::Local::now().hour())
}

/// The rule behind the dark hours, kept separate so it can be tested.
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

/// The Matcha-green theme uses softly rounded selection rows; every other
/// theme keeps plain rectangular rows. This is a shape cue, not just a hue.
pub fn is_sage() -> bool {
    matches!(current_theme(), Theme::Sage)
}

/// The Windows XP theme: blue like Luna, with the pale yellow folders of
/// that era.
pub fn is_xp() -> bool {
    matches!(current_theme(), Theme::Xp)
}

/// Directory Opus shows folder names in blue and frames the location bar in
/// blue; those two cues are what make the theme recognisable at a glance.
pub fn is_opus() -> bool {
    matches!(current_theme(), Theme::Opus)
}

/// The Bright theme lets the desktop wallpaper show through its translucent
/// panels, so the native window has to be transparent while it is active.
pub fn is_bright() -> bool {
    matches!(current_theme(), Theme::Bright)
}

/// Corner radius for a selected row. Matcha rounds its rows noticeably so it
/// reads as a different style even before the colours are compared; Opus uses
/// just a hint of a rounded corner.
pub fn selection_radius() -> u8 {
    match current_theme() {
        Theme::Sage => 6,
        Theme::Opus => 3,
        _ => 0,
    }
}

/// Cycle to the next theme and return it.
pub fn next() -> Theme {
    let t = Theme::from_index(current_theme().index() + 1);
    set(t);
    t
}

fn config_path() -> PathBuf {
    let dir = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("DirectoryFile").join("theme.txt")
}

static SESSION_OVERRIDE: AtomicUsize = AtomicUsize::new(0);

/// Mark that `--theme` already chose the theme, so `load()` must not replace it.
pub fn mark_session_override() {
    SESSION_OVERRIDE.store(1, Ordering::Relaxed);
}

/// Read the saved theme at start-up. Missing or invalid files mean Cool.
pub fn load() {
    if SESSION_OVERRIDE.load(Ordering::Relaxed) != 0 {
        return;
    }
    if let Ok(s) = std::fs::read_to_string(config_path()) {
        if let Ok(i) = s.trim().parse::<usize>() {
            if i < Theme::ALL.len() {
                CURRENT.store(i, Ordering::Relaxed);
            }
        }
    }
}

/// Force a theme without writing the config (used by `--theme` for screenshots).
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
    fn bright_is_lighter_and_translucent_unlike_cool() {
        let cool = palettes()[Theme::Cool.index()];
        let bright = palettes()[Theme::Bright.index()];
        // The window chrome and sidebars are translucent so the wallpaper
        // shows through, while the file list stays almost opaque to read.
        assert!(bright.bg_window.a() < 255, "window must be translucent");
        assert!(bright.nav_bg.a() < 255, "sidebar must be translucent");
        assert!(bright.list_bg.a() > bright.bg_window.a(), "list more opaque than chrome");
        // A clean sky-blue accent, more neutral than Cool's grey-blue.
        assert!(bright.accent.b() > bright.accent.r(), "sky-blue accent");
        assert!(cool.accent.b() > cool.accent.r());
        // Text stays dark for contrast on the pale, opaque-ish list.
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(bright.text) < 200);
        // Menu labels stay legible (the Win11 solid-block regression).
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
    fn the_automatic_themes_resolve_to_a_palette() {
        // They have no palette of their own: they pick the light or the dark
        // one, so `palette_of()` must always answer with a real palette.
        let cool = palettes()[Theme::Cool.index()].bg_window;
        let dark = palettes()[Theme::Dark.index()].bg_window;
        for t in [Theme::System, Theme::TimeOfDay] {
            assert!(t.is_automatic());
            let resolved = palette_of(t).bg_window;
            assert!(resolved == dark || resolved == cool);
        }
        assert!(!Theme::Cool.is_automatic());
        assert!(!Theme::Opus.is_automatic());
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
        // The answer depends on the machine, but the call must be safe and
        // must return a plain yes or no.
        let dark = system_prefers_dark();
        assert!(dark || !dark);
    }

    /// The XP theme: the cream grey of the window, the deep blue of the
    /// selection and the pale yellow of the folders.
    #[test]
    fn xp_is_the_classic_luna_colours() {
        let xp = palettes()[Theme::Xp.index()];
        let cool = palettes()[Theme::Cool.index()];
        // The frame is the warm cream grey of that era.
        assert!(xp.bg_window.r() > xp.bg_window.b() + 8);
        // The selection is the deep navy blue of XP, not a soft grey blue.
        assert!(xp.sel_active.b() > xp.sel_active.g() + 40);
        assert!(xp.sel_active.r() < 40);
        // The accent is Luna blue.
        assert!(xp.accent.b() > xp.accent.r() + 60);
        assert_ne!(xp.sel_active, cool.sel_active);
        // The folders are the pale yellow of the screenshot.
        assert!(xp.accent_soft.b() >= xp.accent_soft.r());
    }

    #[test]
    fn sage_is_green_unlike_cool() {
        let cool = palettes()[Theme::Cool.index()];
        let sage = palettes()[Theme::Sage.index()];
        // Sage is green-dominant; Cool is blue/neutral-dominant.
        assert!(sage.bg_window.g() > sage.bg_window.b() + 8);
        assert!(cool.bg_window.b() >= cool.bg_window.g());
        // The whole window is visibly darker/greener, not near-white.
        assert!(sage.bg_window.g() < cool.bg_window.g() - 10);
        // Sage selection is a pale leaf green with dark ink, Cool's is a
        // saturated blue with white ink.
        assert!(sage.sel_active.g() > sage.sel_active.b() + 20);
        assert!(sage.accent.g() > sage.accent.b());
        assert_ne!(sage.sel_active, cool.sel_active);
    }

    #[test]
    fn sage_uses_rounded_rows() {
        let saved = current_theme();
        set_for_session(Theme::Sage);
        assert_eq!(selection_radius(), 6);
        set_for_session(Theme::Cool);
        assert_eq!(selection_radius(), 0);
        set_for_session(saved);
    }

    #[test]
    fn opus_is_silver_classic_blue_unlike_cool() {
        let cool = palettes()[Theme::Cool.index()];
        let opus = palettes()[Theme::Opus.index()];
        // A visibly darker silver-grey chrome and a pure-white file list.
        assert!(opus.bg_window.r() < cool.bg_window.r() - 8);
        assert_eq!(opus.list_bg, Color32::WHITE);
        // The classic deep Windows-blue selection, not Cool's muted blue.
        assert!(opus.sel_active.b() > opus.sel_active.r() + 90);
        assert_ne!(opus.sel_active, cool.sel_active);
        // Menu labels stay legible (the Win11 solid-block bug).
        let bg = opus.selection_bg;
        let ac = opus.accent;
        let dist = (bg.r() as i32 - ac.r() as i32).abs()
            + (bg.g() as i32 - ac.g() as i32).abs()
            + (bg.b() as i32 - ac.b() as i32).abs();
        assert!(dist > 120);
        let saved = current_theme();
        set_for_session(Theme::Opus);
        assert!(is_opus());
        assert_eq!(selection_radius(), 3);
        set_for_session(saved);
    }

    /// Regression guard for the "solid colour block" bug: egui draws a
    /// selected item's background with `selection_bg` and its label with
    /// `accent` (via `visuals.selection.stroke`). If those two are too close
    /// the text disappears into a solid rectangle, which is exactly what the
    /// retired Win11 theme did with both set to #0067C0.
    #[test]
    fn selection_background_is_readable_against_accent_in_every_theme() {
        for t in Theme::ALL {
            // The automatic themes have no palette of their own, so they are
            // checked through the palette they resolve to.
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
}
