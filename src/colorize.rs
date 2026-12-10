//! Q-Dir / XYplorer style "colour by type": file names are tinted by their
//! extension so a mixed folder can be read at a glance. Two rules keep it
//! usable rather than decorative:
//!
//! 1. Folders keep the theme's neutral text colour. Only files carry a tint,
//!    so the directory structure stays calm and typed files stand out.
//! 2. On a dark theme the same colours are dimmed toward the background —
//!    the "Adaptive Colors" idea from XYplorer. A saturated colour that reads
//!    well on white would glare on charcoal; dimming keeps the hue and the
//!    meaning while lowering the brightness.

use eframe::egui::Color32;

/// Which hue family an extension belongs to. Kept as a small enum (rather
/// than a raw colour) so the mapping stays testable and theme-independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Archive,
    Document,
    Code,
    Executable,
    Data,
    Other,
}

/// Map an extension (no dot, any case) to a hue family. Unknown extensions
/// fall through to `Other`, which is deliberately untinted.
pub fn kind_of(ext: &str) -> Kind {
    let lower = ext.to_ascii_lowercase();
    match lower.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" | "tif" | "tiff"
        | "heic" | "psd" | "raw" => Kind::Image,
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
        | "m2ts" => Kind::Video,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "opus" | "m4a" | "wma" | "aiff" | "mid" => {
            Kind::Audio
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" | "jar" | "zst" => {
            Kind::Archive
        }
        "txt" | "log" | "md" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx"
        | "odt" | "rtf" | "csv" | "epub" | "ini" | "cfg" | "conf" | "yaml" | "yml" => {
            Kind::Document
        }
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "cs" | "java"
        | "go" | "rb" | "php" | "sh" | "bat" | "ps1" | "sql" | "html" | "htm" | "css"
        | "toml" | "json" | "xml" => Kind::Code,
        "exe" | "msi" | "dll" | "com" | "scr" | "app" | "apk" | "bin" => Kind::Executable,
        "db" | "sqlite" | "sqlite3" | "dat" | "bak" | "tmp" => Kind::Data,
        _ => Kind::Other,
    }
}

/// Light-theme hues: saturated but dark enough to read on a near-white list.
fn light_hue(kind: Kind) -> Option<Color32> {
    Some(match kind {
        Kind::Image => Color32::from_rgb(0x8E, 0x35, 0x9E), // orchid
        Kind::Video => Color32::from_rgb(0xB0, 0x2F, 0x55), // crimson
        Kind::Audio => Color32::from_rgb(0x0B, 0x7E, 0x8C), // teal
        Kind::Archive => Color32::from_rgb(0xB1, 0x64, 0x10), // amber
        Kind::Document => Color32::from_rgb(0x2B, 0x5E, 0xB0), // ink blue
        Kind::Code => Color32::from_rgb(0x1F, 0x7A, 0x46), // green
        Kind::Executable => Color32::from_rgb(0xA6, 0x2A, 0x2A), // red
        Kind::Data => Color32::from_rgb(0x5B, 0x4B, 0xA8), // indigo
        Kind::Other => return None,
    })
}

/// Dim a colour toward a dark background, preserving its hue. `amount` is
/// how far to move toward the target (0 = unchanged, 1 = fully background).
pub fn dim_for_dark(colour: Color32, amount: f32) -> Color32 {
    let t = amount.clamp(0.0, 1.0);
    let target = (0x3E_u16, 0x46_u16, 0x50_u16); // cool charcoal, near dark bg
    let mix = |c: u8, dst: u16| -> u8 {
        ((c as f32 * (1.0 - t) + dst as f32 * t).round().clamp(0.0, 255.0)) as u8
    };
    Color32::from_rgb(mix(colour.r(), target.0), mix(colour.g(), target.1), mix(colour.b(), target.2))
}

/// The tint to paint a file name with, or `None` to keep the theme's normal
/// text colour (folders, untyped files, or when on a dark theme where the
/// caller decides to skip tinting).
///
/// `dark` selects the adaptive branch: the light hue is dimmed so it does not
/// glare against the dark list.
pub fn tint(ext: &str, is_dir: bool, dark: bool, enabled: bool) -> Option<Color32> {
    if !enabled || is_dir {
        return None;
    }
    let hue = light_hue(kind_of(ext))?;
    Some(if dark { dim_for_dark(hue, 0.42) } else { hue })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_map_to_families() {
        assert_eq!(kind_of("PNG"), Kind::Image); // case-insensitive
        assert_eq!(kind_of("png"), Kind::Image);
        assert_eq!(kind_of("mp4"), Kind::Video);
        assert_eq!(kind_of("ts"), Kind::Code); // TypeScript, not a transport stream
        assert_eq!(kind_of("flac"), Kind::Audio);
        assert_eq!(kind_of("7z"), Kind::Archive);
        assert_eq!(kind_of("docx"), Kind::Document);
        assert_eq!(kind_of("rs"), Kind::Code);
        assert_eq!(kind_of("exe"), Kind::Executable);
        assert_eq!(kind_of("sqlite"), Kind::Data);
        assert_eq!(kind_of(""), Kind::Other);
        assert_eq!(kind_of("somethingweird"), Kind::Other);
    }

    #[test]
    fn every_typed_family_has_a_hue_except_other() {
        for kind in [
            Kind::Image,
            Kind::Video,
            Kind::Audio,
            Kind::Archive,
            Kind::Document,
            Kind::Code,
            Kind::Executable,
            Kind::Data,
        ] {
            assert!(light_hue(kind).is_some(), "{kind:?} needs a hue");
        }
        assert!(light_hue(Kind::Other).is_none());
    }

    #[test]
    fn dimming_lowers_brightness_but_keeps_hue_order() {
        let hue = light_hue(Kind::Image).unwrap();
        let dim = dim_for_dark(hue, 0.42);
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(dim) < lum(hue), "dark variant must be dimmer");
        // The orchid hue is magenta-ish: red and blue stay above green.
        assert!(dim.r() > dim.g() && dim.b() > dim.g());
    }

    #[test]
    fn dim_amount_zero_is_identity_and_one_is_target() {
        let hue = light_hue(Kind::Code).unwrap();
        assert_eq!(dim_for_dark(hue, 0.0), hue);
        let full = dim_for_dark(hue, 1.0);
        // Fully dimmed lands on the cool charcoal target.
        assert!(full.r() <= 0x42 && full.g() <= 0x4A && full.b() <= 0x54);
    }

    #[test]
    fn tint_rules_folders_off_untyped_off_and_adaptive() {
        assert_eq!(tint("png", false, false, true), light_hue(Kind::Image));
        assert_eq!(tint("png", true, false, true), None); // folders untinted
        assert_eq!(tint("png", false, false, false), None); // switch off
        assert_eq!(tint("weird", false, false, true), None); // unknown ext
        let light = tint("mp4", false, false, true).unwrap();
        let dark = tint("mp4", false, true, true).unwrap();
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(dark) < lum(light), "adaptive dark tint must be dimmer");
    }
}
