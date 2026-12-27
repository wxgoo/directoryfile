//! Small vector icons, drawn with the painter so the app needs no image files.
//! They are simple shapes of my own design, not copies of anyone's artwork.

use egui::{Color32, Painter, Pos2, Rect, Stroke};

pub fn r(n: u8) -> egui::CornerRadius {
    egui::CornerRadius::same(n)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
// The toolbar shows words now, so only a few of these shapes are still drawn
// (the tab buttons, the sort arrow, the tree arrows and the filter pencil).
#[allow(dead_code)]
pub enum Icon {
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    NewFolder,
    Copy,
    Move,
    /// Right-to-left move arrow (middle rail: right pane -> left pane).
    MoveLeft,
    /// Left-to-right move arrow (middle rail: left pane -> right pane).
    MoveRight,
    Delete,
    Details,
    List,
    Icons,
    Tiles,
    Thumbs,
    Dual,
    Hidden,
    Filter,
    ChevronDown,
    ChevronRight,
    Close,
    Plus,
    Drive,
    Pencil,
    Calc,
    Asc,
    Desc,
    /// A tick, drawn with two strokes - no font needed.
    Check,
    /// A cross, drawn with two strokes.
    Cross,
    Search,
    View,
    Properties,
    Audio,
    BatchRename,
    /// Two facing panels with a divider: folder comparison.
    Compare,
    /// Shield / cube: system and protected files.
    System,
    /// Branching path: tree path tracing.
    PathTrace,
    /// Palette grid: colour by file type.
    Colour,
    /// Sliders: toolbar / options customisation.
    Wrench,
    /// Document sheet: text and document types.
    Doc,
    /// Framed picture: image types.
    Image,
    /// Right arrow + folder: mirror/display projection to the right (→📁).
    MirrorRight,
    /// Folder + left arrow: mirror/display projection to the left (←📁).
    MirrorLeft,
    /// Two-way arrows + folder: swap the two panes (⇄📁).
    SwapFolder,
    /// Right arrow + duplicate sheets: copy files left to right (→⧉).
    CopyRight,
    /// Duplicate sheets + left arrow: copy files right to left (←⧉).
    CopyLeft,
    /// Right arrow + scissors: move files left to right (→✂).
    CutRight,
    /// Scissors + left arrow: move files right to left (←✂).
    CutLeft,
    /// L + checked box: select all in the left pane (L☑).
    SelectLeft,
    /// R + checked box: select all in the right pane (R☑).
    SelectRight,
    /// L + two-way arrow + empty box: invert selection in the left pane (L⇄☐).
    InvertLeft,
    /// R + two-way arrow + empty box: invert selection in the right pane (R⇄☐).
    InvertRight,
    /// L + plus + folder: create a folder in the left pane's current directory (L+📁).
    NewFolderLeft,
    /// R + plus + folder: create a folder in the right pane's current directory (R+📁).
    NewFolderRight,
    /// A bookmark ribbon: favourite / saved folder.
    Bookmark,
}

fn pt(rect: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(rect.left() + rect.width() * x, rect.top() + rect.height() * y)
}

fn line(p: &Painter, rect: Rect, a: (f32, f32), b: (f32, f32), w: f32, c: Color32) {
    p.line_segment([pt(rect, a.0, a.1), pt(rect, b.0, b.1)], Stroke::new(w, c));
}

fn poly(p: &Painter, rect: Rect, pts: &[(f32, f32)], w: f32, c: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| pt(rect, *x, *y)).collect();
    p.add(egui::Shape::closed_line(v, Stroke::new(w, c)));
}

fn fill(p: &Painter, rect: Rect, x0: f32, y0: f32, x1: f32, y1: f32, radius: u8, c: Color32) {
    let r = Rect::from_min_max(pt(rect, x0, y0), pt(rect, x1, y1));
    p.rect_filled(r, r2(radius), c);
}

fn r2(n: u8) -> egui::CornerRadius {
    egui::CornerRadius::same(n)
}

fn fill_pts(p: &Painter, rect: Rect, pts: &[(f32, f32)], c: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| pt(rect, *x, *y)).collect();
    p.add(egui::Shape::convex_polygon(v, c, Stroke::NONE));
}

/// Horizontal arrow in one half of a wide combined middle-rail symbol.
fn rail_arrow(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32) {
    if right {
        line(p, rect, (0.04, 0.50), (0.44, 0.50), w, c);
        poly(p, rect, &[(0.34, 0.28), (0.46, 0.50), (0.34, 0.72)], w, c);
    } else {
        line(p, rect, (0.56, 0.50), (0.96, 0.50), w, c);
        poly(p, rect, &[(0.66, 0.28), (0.54, 0.50), (0.66, 0.72)], w, c);
    }
}

/// Folder outline in one half of a wide combined middle-rail symbol.
fn rail_folder(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32) {
    if right {
        poly(
            p,
            rect,
            &[(0.52, 0.26), (0.68, 0.26), (0.73, 0.36), (0.96, 0.36), (0.96, 0.82), (0.52, 0.82)],
            w,
            c,
        );
        line(p, rect, (0.52, 0.45), (0.96, 0.45), w * 0.7, c);
    } else {
        poly(
            p,
            rect,
            &[(0.48, 0.26), (0.32, 0.26), (0.27, 0.36), (0.04, 0.36), (0.04, 0.82), (0.48, 0.82)],
            w,
            c,
        );
        line(p, rect, (0.04, 0.45), (0.48, 0.45), w * 0.7, c);
    }
}

/// Two overlapping sheets in one half of a wide combined middle-rail symbol.
fn rail_sheets(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32) {
    if right {
        poly(p, rect, &[(0.62, 0.18), (0.96, 0.18), (0.96, 0.64), (0.62, 0.64)], w, c);
        poly(p, rect, &[(0.50, 0.36), (0.84, 0.36), (0.84, 0.84), (0.50, 0.84)], w, c);
    } else {
        poly(p, rect, &[(0.04, 0.18), (0.38, 0.18), (0.38, 0.64), (0.04, 0.64)], w, c);
        poly(p, rect, &[(0.16, 0.36), (0.50, 0.36), (0.50, 0.84), (0.16, 0.84)], w, c);
    }
}

/// A small "L" or "R" pane marker on the left of a wide combined icon.
fn rail_pane_letter(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32) {
    line(p, rect, (0.05, 0.20), (0.05, 0.80), w, c);
    if right {
        poly(p, rect, &[(0.05, 0.20), (0.16, 0.20), (0.19, 0.32), (0.16, 0.48), (0.05, 0.48)], w, c);
        line(p, rect, (0.12, 0.48), (0.21, 0.80), w, c);
    } else {
        line(p, rect, (0.05, 0.80), (0.20, 0.80), w, c);
    }
}

/// L/R pane marker, a plus sign, then a folder: L+📁 / R+📁.
fn rail_new_folder(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32) {
    rail_pane_letter(p, rect, right, w, c);
    line(p, rect, (0.31, 0.34), (0.31, 0.66), w, c);
    line(p, rect, (0.23, 0.50), (0.39, 0.50), w, c);
    poly(
        p,
        rect,
        &[(0.47, 0.26), (0.63, 0.26), (0.68, 0.36), (0.96, 0.36), (0.96, 0.82), (0.47, 0.82)],
        w,
        c,
    );
    line(p, rect, (0.47, 0.45), (0.96, 0.45), w * 0.7, c);
}

/// A checked or empty box on the right of a wide combined icon.
fn rail_checkbox(p: &Painter, rect: Rect, x0: f32, checked: bool, w: f32, c: Color32) {
    poly(p, rect, &[(x0, 0.14), (0.95, 0.14), (0.95, 0.86), (x0, 0.86)], w, c);
    if checked {
        line(p, rect, (x0 + 0.10, 0.52), (x0 + 0.22, 0.68), w, c);
        line(p, rect, (x0 + 0.22, 0.68), (0.88, 0.30), w, c);
    }
}

/// Small horizontal two-way arrow for the invert-selection icons.
fn rail_two_way(p: &Painter, rect: Rect, w: f32, c: Color32) {
    line(p, rect, (0.26, 0.36), (0.64, 0.36), w, c);
    poly(p, rect, &[(0.56, 0.26), (0.66, 0.36), (0.56, 0.46)], w, c);
    line(p, rect, (0.28, 0.66), (0.66, 0.66), w, c);
    poly(p, rect, &[(0.36, 0.56), (0.26, 0.66), (0.36, 0.76)], w, c);
}

/// Scissors in one half of a wide combined middle-rail symbol.
fn rail_scissors(p: &Painter, rect: Rect, right: bool, w: f32, c: Color32, s: f32) {
    let hx = if right { 0.84 } else { 0.16 };
    let rad = (s * 0.075).max(1.6);
    p.circle_stroke(pt(rect, hx, 0.27), rad, Stroke::new(w, c));
    p.circle_stroke(pt(rect, hx, 0.73), rad, Stroke::new(w, c));
    if right {
        line(p, rect, (0.80, 0.33), (0.52, 0.72), w, c);
        line(p, rect, (0.80, 0.67), (0.52, 0.28), w, c);
    } else {
        line(p, rect, (0.20, 0.33), (0.48, 0.72), w, c);
        line(p, rect, (0.20, 0.67), (0.48, 0.28), w, c);
    }
}

/// Whether an icon is a wide arrow + object combination rather than a square glyph.
pub fn is_combined(icon: Icon) -> bool {
    matches!(
        icon,
        Icon::MirrorRight
            | Icon::MirrorLeft
            | Icon::SwapFolder
            | Icon::CopyRight
            | Icon::CopyLeft
            | Icon::CutRight
            | Icon::CutLeft
            | Icon::SelectLeft
            | Icon::SelectRight
            | Icon::InvertLeft
            | Icon::InvertRight
            | Icon::NewFolderLeft
            | Icon::NewFolderRight
    )
}

pub fn paint(p: &Painter, icon: Icon, rect: Rect, c: Color32) {
    paint_weighted(p, icon, rect, c, 1.0);
}

/// Draw an icon with a heavier stroke. The navigation buttons and the
/// expand/collapse arrows use this: at small sizes a hairline arrow reads as
/// a smudge, while a slightly bolder one stays legible at a glance.
pub fn paint_weighted(p: &Painter, icon: Icon, rect: Rect, c: Color32, weight: f32) {
    // Combined middle-rail symbols (arrow + folder / sheets / scissors) use
    // the full wide rectangle so both halves stay legible in a 40 px column.
    let combined = is_combined(icon);
    // Ordinary icons are drawn inside a centred square.
    let s = rect.width().min(rect.height());
    let rect = if combined {
        rect
    } else {
        Rect::from_center_size(rect.center(), egui::vec2(s, s))
    };
    let w = ((s * 0.085).clamp(1.1, 2.2) * weight).min(3.4);
    match icon {
        Icon::Back => poly(p, rect, &[(0.63, 0.22), (0.36, 0.5), (0.63, 0.78)], w, c),
        Icon::Forward => poly(p, rect, &[(0.37, 0.22), (0.64, 0.5), (0.37, 0.78)], w, c),
        Icon::Up => {
            line(p, rect, (0.5, 0.78), (0.5, 0.24), w, c);
            poly(p, rect, &[(0.26, 0.46), (0.5, 0.22), (0.74, 0.46)], w, c);
        }
        Icon::Home => {
            poly(p, rect, &[(0.14, 0.5), (0.5, 0.16), (0.86, 0.5)], w, c);
            poly(p, rect, &[(0.24, 0.48), (0.24, 0.84), (0.76, 0.84), (0.76, 0.48)], w, c);
            line(p, rect, (0.44, 0.84), (0.44, 0.64), w, c);
            line(p, rect, (0.56, 0.84), (0.56, 0.64), w, c);
            line(p, rect, (0.44, 0.64), (0.56, 0.64), w, c);
        }
        Icon::Refresh => {
            let center = pt(rect, 0.5, 0.5);
            let rad = s * 0.30;
            let mut pts = Vec::new();
            let mut a = -0.5f32;
            while a < 4.2 {
                pts.push(Pos2::new(
                    center.x + rad * a.cos(),
                    center.y + rad * a.sin(),
                ));
                a += 0.18;
            }
            p.add(egui::Shape::line(pts, Stroke::new(w, c)));
            poly(
                p,
                rect,
                &[(0.52, 0.10), (0.80, 0.24), (0.54, 0.36)],
                w,
                c,
            );
        }
        Icon::NewFolder | Icon::Drive => {
            fill(p, rect, 0.10, 0.34, 0.46, 0.46, 2, c);
            fill(p, rect, 0.10, 0.40, 0.90, 0.82, 2, c);
            if icon == Icon::NewFolder {
                p.rect_filled(
                    Rect::from_center_size(pt(rect, 0.66, 0.66), egui::vec2(s * 0.30, s * 0.30)),
                    r(6),
                    Color32::WHITE,
                );
                line(p, rect, (0.66, 0.56), (0.66, 0.76), w, c);
                line(p, rect, (0.56, 0.66), (0.76, 0.66), w, c);
            }
        }
        Icon::Copy => {
            poly(
                p,
                rect,
                &[(0.12, 0.24), (0.62, 0.24), (0.62, 0.62), (0.12, 0.62)],
                w,
                c,
            );
            poly(
                p,
                rect,
                &[(0.34, 0.40), (0.86, 0.40), (0.86, 0.80), (0.34, 0.80)],
                w,
                c,
            );
        }
        Icon::Move | Icon::MoveRight => {
            line(p, rect, (0.14, 0.5), (0.78, 0.5), w, c);
            poly(p, rect, &[(0.60, 0.32), (0.84, 0.5), (0.60, 0.68)], w, c);
            line(p, rect, (0.14, 0.28), (0.14, 0.72), w, c);
        }
        Icon::MoveLeft => {
            line(p, rect, (0.22, 0.5), (0.86, 0.5), w, c);
            poly(p, rect, &[(0.40, 0.32), (0.16, 0.5), (0.40, 0.68)], w, c);
            line(p, rect, (0.86, 0.28), (0.86, 0.72), w, c);
        }
        Icon::Delete => {
            line(p, rect, (0.18, 0.28), (0.82, 0.28), w, c);
            line(p, rect, (0.40, 0.28), (0.44, 0.16), w, c);
            line(p, rect, (0.60, 0.28), (0.56, 0.16), w, c);
            line(p, rect, (0.44, 0.16), (0.56, 0.16), w, c);
            poly(
                p,
                rect,
                &[(0.24, 0.32), (0.30, 0.86), (0.70, 0.86), (0.76, 0.32)],
                w,
                c,
            );
        }
        Icon::Details => {
            for (i, y) in [0.26f32, 0.5, 0.74].iter().enumerate() {
                let _ = i;
                fill(p, rect, 0.12, y - 0.05, 0.24, y + 0.05, 1, c);
                line(p, rect, (0.34, *y), (0.88, *y), w * 0.9, c);
            }
        }
        Icon::List => {
            for y in [0.26f32, 0.5, 0.74].iter() {
                line(p, rect, (0.14, *y), (0.86, *y), w * 0.9, c);
            }
        }
        Icon::Icons | Icon::Thumbs => {
            fill(p, rect, 0.12, 0.12, 0.46, 0.46, 1, c);
            fill(p, rect, 0.54, 0.12, 0.88, 0.46, 1, c);
            fill(p, rect, 0.12, 0.54, 0.46, 0.88, 1, c);
            fill(p, rect, 0.54, 0.54, 0.88, 0.88, 1, c);
        }
        Icon::Tiles => {
            poly(
                p,
                rect,
                &[(0.12, 0.18), (0.88, 0.18), (0.88, 0.44), (0.12, 0.44)],
                w,
                c,
            );
            poly(
                p,
                rect,
                &[(0.12, 0.58), (0.88, 0.58), (0.88, 0.84), (0.12, 0.84)],
                w,
                c,
            );
        }
        Icon::Dual => {
            poly(
                p,
                rect,
                &[(0.10, 0.20), (0.90, 0.20), (0.90, 0.80), (0.10, 0.80)],
                w,
                c,
            );
            line(p, rect, (0.5, 0.20), (0.5, 0.80), w, c);
            fill(p, rect, 0.14, 0.26, 0.46, 0.74, 1, c);
        }
        Icon::Hidden => {
            let center = pt(rect, 0.5, 0.5);
            let rad = s * 0.26;
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            let mut i = 0;
            while i <= 10 {
                let t = i as f32 / 10.0;
                let x = -rad + 2.0 * rad * t;
                let y = (1.0 - (x / rad) * (x / rad)).max(0.0).sqrt() * rad * 0.62;
                top.push(Pos2::new(center.x + x, center.y - y));
                bottom.push(Pos2::new(center.x + x, center.y + y));
                i += 1;
            }
            p.add(egui::Shape::line(top, Stroke::new(w, c)));
            p.add(egui::Shape::line(bottom, Stroke::new(w, c)));
            line(p, rect, (0.18, 0.82), (0.82, 0.18), w, c);
        }
        Icon::Filter => {
            poly(
                p,
                rect,
                &[(0.12, 0.20), (0.88, 0.20), (0.58, 0.54), (0.58, 0.84), (0.42, 0.76), (0.42, 0.54)],
                w,
                c,
            );
        }
        Icon::ChevronDown => fill_pts(p, rect, &[(0.32, 0.42), (0.68, 0.42), (0.5, 0.62)], c),
        Icon::ChevronRight => fill_pts(p, rect, &[(0.42, 0.32), (0.42, 0.68), (0.62, 0.5)], c),
        Icon::Close => {
            line(p, rect, (0.28, 0.28), (0.72, 0.72), w, c);
            line(p, rect, (0.72, 0.28), (0.28, 0.72), w, c);
        }
        Icon::Plus => {
            line(p, rect, (0.5, 0.22), (0.5, 0.78), w, c);
            line(p, rect, (0.22, 0.5), (0.78, 0.5), w, c);
        }
        Icon::Pencil => {
            poly(
                p,
                rect,
                &[(0.20, 0.80), (0.28, 0.58), (0.68, 0.18), (0.82, 0.32), (0.42, 0.72)],
                w,
                c,
            );
        }
        Icon::Calc => {
            poly(
                p,
                rect,
                &[(0.22, 0.14), (0.78, 0.14), (0.78, 0.86), (0.22, 0.86)],
                w,
                c,
            );
            line(p, rect, (0.32, 0.30), (0.68, 0.30), w, c);
            for y in [0.48f32, 0.66] {
                line(p, rect, (0.34, y), (0.46, y), w * 0.8, c);
                line(p, rect, (0.54, y), (0.66, y), w * 0.8, c);
            }
        }
        Icon::Check => {
            line(p, rect, (0.24, 0.52), (0.43, 0.72), w * 1.25, c);
            line(p, rect, (0.43, 0.72), (0.76, 0.28), w * 1.25, c);
        }
        Icon::Cross => {
            line(p, rect, (0.27, 0.27), (0.73, 0.73), w * 1.25, c);
            line(p, rect, (0.73, 0.27), (0.27, 0.73), w * 1.25, c);
        }
        Icon::Asc => fill_pts(p, rect, &[(0.28, 0.62), (0.72, 0.62), (0.5, 0.34)], c),
        Icon::Desc => fill_pts(p, rect, &[(0.28, 0.38), (0.72, 0.38), (0.5, 0.66)], c),
        Icon::Search => {
            let center = pt(rect, 0.43, 0.42);
            p.circle_stroke(center, s * 0.24, Stroke::new(w * 1.25, c));
            line(p, rect, (0.61, 0.60), (0.84, 0.83), w * 1.5, c);
        }
        Icon::View => {
            let center = pt(rect, 0.5, 0.5);
            let rad = s * 0.25;
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for i in 0..=10 {
                let x = -rad + 2.0 * rad * i as f32 / 10.0;
                let y = (1.0 - (x / rad) * (x / rad)).max(0.0).sqrt() * rad * 0.65;
                top.push(Pos2::new(center.x + x, center.y - y));
                bottom.push(Pos2::new(center.x + x, center.y + y));
            }
            p.add(egui::Shape::line(top, Stroke::new(w, c)));
            p.add(egui::Shape::line(bottom, Stroke::new(w, c)));
            p.circle_stroke(center, s * 0.10, Stroke::new(w, c));
        }
        Icon::Properties => {
            poly(
                p,
                rect,
                &[(0.24, 0.12), (0.64, 0.12), (0.80, 0.28), (0.80, 0.88), (0.24, 0.88)],
                w,
                c,
            );
            line(p, rect, (0.64, 0.12), (0.64, 0.30), w, c);
            line(p, rect, (0.64, 0.30), (0.80, 0.30), w, c);
            line(p, rect, (0.35, 0.46), (0.68, 0.46), w, c);
            line(p, rect, (0.35, 0.60), (0.68, 0.60), w, c);
            line(p, rect, (0.35, 0.74), (0.56, 0.74), w, c);
        }
        Icon::Audio => {
            line(p, rect, (0.38, 0.68), (0.38, 0.24), w * 1.2, c);
            line(p, rect, (0.38, 0.24), (0.76, 0.16), w * 1.2, c);
            line(p, rect, (0.76, 0.16), (0.76, 0.60), w * 1.2, c);
            p.circle_stroke(pt(rect, 0.29, 0.70), s * 0.12, Stroke::new(w * 1.2, c));
            p.circle_stroke(pt(rect, 0.67, 0.62), s * 0.12, Stroke::new(w * 1.2, c));
        }
        Icon::BatchRename => {
            poly(
                p,
                rect,
                &[(0.14, 0.22), (0.62, 0.22), (0.62, 0.76), (0.14, 0.76)],
                w,
                c,
            );
            poly(
                p,
                rect,
                &[(0.36, 0.34), (0.84, 0.34), (0.84, 0.88), (0.36, 0.88)],
                w,
                c,
            );
            line(p, rect, (0.47, 0.52), (0.73, 0.52), w, c);
            line(p, rect, (0.47, 0.66), (0.65, 0.66), w, c);
        }
        Icon::Compare => {
            poly(
                p,
                rect,
                &[(0.10, 0.18), (0.90, 0.18), (0.90, 0.82), (0.10, 0.82)],
                w,
                c,
            );
            line(p, rect, (0.50, 0.18), (0.50, 0.82), w, c);
            line(p, rect, (0.20, 0.42), (0.40, 0.42), w, c);
            line(p, rect, (0.20, 0.58), (0.36, 0.58), w, c);
            line(p, rect, (0.60, 0.42), (0.80, 0.42), w, c);
            line(p, rect, (0.64, 0.58), (0.80, 0.58), w, c);
        }
        Icon::System => {
            poly(
                p,
                rect,
                &[(0.50, 0.12), (0.82, 0.26), (0.82, 0.54), (0.50, 0.88), (0.18, 0.54), (0.18, 0.26)],
                w,
                c,
            );
            line(p, rect, (0.36, 0.50), (0.46, 0.62), w, c);
            line(p, rect, (0.46, 0.62), (0.66, 0.36), w, c);
        }
        Icon::PathTrace => {
            line(p, rect, (0.22, 0.20), (0.22, 0.80), w, c);
            line(p, rect, (0.22, 0.50), (0.56, 0.50), w, c);
            line(p, rect, (0.56, 0.50), (0.56, 0.24), w, c);
            line(p, rect, (0.56, 0.50), (0.80, 0.50), w, c);
            p.circle_filled(pt(rect, 0.80, 0.50), s * 0.06, c);
            p.circle_filled(pt(rect, 0.56, 0.24), s * 0.06, c);
        }
        Icon::Colour => {
            poly(
                p,
                rect,
                &[(0.16, 0.16), (0.84, 0.16), (0.84, 0.84), (0.16, 0.84)],
                w,
                c,
            );
            fill(p, rect, 0.22, 0.22, 0.44, 0.44, 1, c);
            fill(p, rect, 0.56, 0.22, 0.78, 0.44, 1, c);
            fill(p, rect, 0.22, 0.56, 0.44, 0.78, 1, c);
            line(p, rect, (0.56, 0.67), (0.78, 0.67), w, c);
        }
        Icon::Wrench => {
            line(p, rect, (0.18, 0.30), (0.82, 0.30), w, c);
            line(p, rect, (0.18, 0.50), (0.82, 0.50), w, c);
            line(p, rect, (0.18, 0.70), (0.82, 0.70), w, c);
            p.circle_stroke(pt(rect, 0.36, 0.30), s * 0.06, Stroke::new(w, c));
            p.circle_stroke(pt(rect, 0.64, 0.50), s * 0.06, Stroke::new(w, c));
            p.circle_stroke(pt(rect, 0.44, 0.70), s * 0.06, Stroke::new(w, c));
        }
        Icon::Doc => {
            poly(
                p,
                rect,
                &[(0.20, 0.12), (0.62, 0.12), (0.80, 0.30), (0.80, 0.88), (0.20, 0.88)],
                w,
                c,
            );
            line(p, rect, (0.62, 0.12), (0.62, 0.30), w, c);
            line(p, rect, (0.62, 0.30), (0.80, 0.30), w, c);
            line(p, rect, (0.32, 0.48), (0.68, 0.48), w, c);
            line(p, rect, (0.32, 0.62), (0.68, 0.62), w, c);
            line(p, rect, (0.32, 0.76), (0.56, 0.76), w, c);
        }
        Icon::Image => {
            poly(
                p,
                rect,
                &[(0.12, 0.18), (0.88, 0.18), (0.88, 0.82), (0.12, 0.82)],
                w,
                c,
            );
            p.circle_stroke(pt(rect, 0.34, 0.36), s * 0.06, Stroke::new(w, c));
            poly(
                p,
                rect,
                &[(0.16, 0.76), (0.38, 0.52), (0.54, 0.68), (0.68, 0.52), (0.84, 0.76)],
                w,
                c,
            );
        }
        Icon::MirrorRight => {
            rail_arrow(p, rect, true, w, c);
            rail_folder(p, rect, true, w, c);
        }
        Icon::MirrorLeft => {
            rail_folder(p, rect, false, w, c);
            rail_arrow(p, rect, false, w, c);
        }
        Icon::SwapFolder => {
            line(p, rect, (0.04, 0.34), (0.44, 0.34), w, c);
            poly(p, rect, &[(0.35, 0.22), (0.47, 0.34), (0.35, 0.46)], w, c);
            line(p, rect, (0.06, 0.66), (0.46, 0.66), w, c);
            poly(p, rect, &[(0.15, 0.54), (0.03, 0.66), (0.15, 0.78)], w, c);
            rail_folder(p, rect, true, w, c);
        }
        Icon::CopyRight => {
            rail_arrow(p, rect, true, w, c);
            rail_sheets(p, rect, true, w, c);
        }
        Icon::CopyLeft => {
            rail_sheets(p, rect, false, w, c);
            rail_arrow(p, rect, false, w, c);
        }
        Icon::CutRight => {
            rail_arrow(p, rect, true, w, c);
            rail_scissors(p, rect, true, w, c, s);
        }
        Icon::CutLeft => {
            rail_scissors(p, rect, false, w, c, s);
            rail_arrow(p, rect, false, w, c);
        }
        Icon::SelectLeft => {
            rail_pane_letter(p, rect, false, w, c);
            rail_checkbox(p, rect, 0.44, true, w, c);
        }
        Icon::SelectRight => {
            rail_pane_letter(p, rect, true, w, c);
            rail_checkbox(p, rect, 0.44, true, w, c);
        }
        Icon::InvertLeft => {
            rail_pane_letter(p, rect, false, w, c);
            rail_two_way(p, rect, w, c);
            rail_checkbox(p, rect, 0.72, false, w, c);
        }
        Icon::InvertRight => {
            rail_pane_letter(p, rect, true, w, c);
            rail_two_way(p, rect, w, c);
            rail_checkbox(p, rect, 0.72, false, w, c);
        }
        Icon::NewFolderLeft => rail_new_folder(p, rect, false, w, c),
        Icon::NewFolderRight => rail_new_folder(p, rect, true, w, c),
        Icon::Bookmark => {
            poly(
                p,
                rect,
                &[(0.26, 0.14), (0.74, 0.14), (0.74, 0.86), (0.50, 0.68), (0.26, 0.86)],
                w,
                c,
            );
        }
    }
}

/// A folder with a soft two-tone body, a raised tab and a thin lip. The open
/// form shows a darker back leaf so the state is readable even at 14 px.
pub fn folder(p: &Painter, rect: Rect, open: bool, dim: bool) {
    // Cool blue-grey instead of the old gold/yellow; the dark theme uses a
    // lighter set so the glyph stays visible, and Matcha uses leaf greens so
    // the folder glyph does not clash with an otherwise all-green window.
    let (top, bottom, edge) = if crate::theme::is_xp() {
        // The folders of that era were a pale yellow.
        if dim {
            (
                Color32::from_rgb(0xF6, 0xEE, 0xD2),
                Color32::from_rgb(0xE0, 0xD2, 0xA8),
                Color32::from_rgb(0xB8, 0xA6, 0x78),
            )
        } else {
            (
                Color32::from_rgb(0xFD, 0xE8, 0xA8),
                Color32::from_rgb(0xF2, 0xC4, 0x5B),
                Color32::from_rgb(0xC0, 0x8E, 0x24),
            )
        }
    } else if crate::theme::is_sage() {
        if dim {
            (
                Color32::from_rgb(0xE4, 0xEC, 0xD8),
                Color32::from_rgb(0xC4, 0xD7, 0xB2),
                Color32::from_rgb(0x9E, 0xB7, 0x88),
            )
        } else {
            (
                Color32::from_rgb(0xD6, 0xE7, 0xC2),
                Color32::from_rgb(0xA8, 0xC9, 0x8C),
                Color32::from_rgb(0x6B, 0x93, 0x52),
            )
        }
    } else if crate::theme::is_dark() {
        (
            Color32::from_rgb(0x8A, 0xB6, 0xDF),
            Color32::from_rgb(0x5C, 0x87, 0xB4),
            Color32::from_rgb(0x3E, 0x63, 0x8C),
        )
    } else if dim {
        (
            Color32::from_rgb(0xDC, 0xE3, 0xE9),
            Color32::from_rgb(0xBC, 0xC9, 0xD4),
            Color32::from_rgb(0x94, 0xA4, 0xB2),
        )
    } else {
        (
            Color32::from_rgb(0xC7, 0xDD, 0xF0),
            Color32::from_rgb(0x93, 0xB9, 0xDA),
            Color32::from_rgb(0x5D, 0x87, 0xAE),
        )
    };
    let square = Rect::from_center_size(rect.center(), egui::vec2(rect.width(), rect.height()));
    let s = square.width();
    let x0 = square.left();
    let y0 = square.top();
    if open {
        // The leaf behind an open folder.
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(x0 + s * 0.10, y0 + s * 0.24),
                Pos2::new(x0 + s * 0.92, y0 + s * 0.52),
            ),
            r2(2),
            edge,
        );
    }
    let tab = Rect::from_min_max(
        Pos2::new(x0 + s * 0.04, y0 + (if open { 0.20 } else { 0.16 }) * s),
        Pos2::new(x0 + s * 0.48, y0 + s * 0.34),
    );
    p.rect_filled(tab, r2(2), top);
    p.rect_filled(
        tab,
        r2(2),
        Color32::TRANSPARENT,
    );
    let body_rect = Rect::from_min_max(
        Pos2::new(x0 + s * 0.04, y0 + s * 0.28),
        Pos2::new(x0 + s * 0.96, y0 + s * 0.87),
    );
    // Two bands give the flat shape a little depth without an image asset.
    p.rect_filled(
        Rect::from_min_max(
            body_rect.left_top(),
            Pos2::new(body_rect.right(), body_rect.top() + s * 0.28),
        ),
        r(2),
        top,
    );
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(body_rect.left(), body_rect.top() + s * 0.24),
            body_rect.right_bottom(),
        ),
        r(2),
        bottom,
    );
    p.rect_stroke(body_rect, r(2), Stroke::new(0.8_f32, edge), egui::StrokeKind::Inside);
    p.line_segment(
        [Pos2::new(body_rect.left() + 2.0, body_rect.top() + 1.5),
         Pos2::new(body_rect.right() - 2.0, body_rect.top() + 1.5)],
        Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 120)),
    );
}

/// A page with a folded corner; `accent` colours the fold and a small band.
pub fn page(p: &Painter, rect: Rect, accent: Color32) {
    let s = rect.width();
    let x0 = rect.left();
    let y0 = rect.top();
    let paper = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    let edge = Color32::from_rgb(0x8A, 0x93, 0x9C);
    let left = x0 + s * 0.16;
    let right = x0 + s * 0.84;
    let top = y0 + s * 0.10;
    let bottom = y0 + s * 0.90;
    let fold = s * 0.22;
    let outline = vec![
        Pos2::new(left, top),
        Pos2::new(right - fold, top),
        Pos2::new(right, top + fold),
        Pos2::new(right, bottom),
        Pos2::new(left, bottom),
    ];
    p.add(egui::Shape::convex_polygon(
        outline.clone(),
        paper,
        Stroke::new(1.0_f32, edge),
    ));
    // the folded corner
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(right - fold, top),
            Pos2::new(right - fold, top + fold),
            Pos2::new(right, top + fold),
        ],
        accent,
        Stroke::new(1.0_f32, edge),
    ));
    // a colour band so file kinds are recognisable at a glance
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(left + s * 0.08, bottom - s * 0.16),
            Pos2::new(right - s * 0.08, bottom - s * 0.16),
            Pos2::new(right - s * 0.08, bottom - s * 0.06),
            Pos2::new(left + s * 0.08, bottom - s * 0.06),
        ],
        accent,
        Stroke::NONE,
    ));
}

pub fn accent_for(ext: &str) -> Color32 {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" => {
            Color32::from_rgb(0x3F, 0x9E, 0x5A)
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => Color32::from_rgb(0xB0, 0x5A, 0xD6),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => Color32::from_rgb(0x8B, 0x5C, 0xF6),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" => Color32::from_rgb(0xC8, 0x8A, 0x2A),
        "pdf" => Color32::from_rgb(0xC0, 0x39, 0x2B),
        "doc" | "docx" | "rtf" | "odt" => Color32::from_rgb(0x2B, 0x57, 0x9A),
        "xls" | "xlsx" | "csv" | "ods" => Color32::from_rgb(0x1E, 0x7A, 0x46),
        "ppt" | "pptx" | "odp" => Color32::from_rgb(0xC4, 0x54, 0x22),
        "exe" | "com" | "msi" => Color32::from_rgb(0x5A, 0x6B, 0x7A),
        "txt" | "log" | "md" | "ini" | "cfg" => Color32::from_rgb(0x88, 0x92, 0x9C),
        "rs" | "toml" | "json" | "c" | "cpp" | "h" | "py" | "js" | "ts" | "html" | "css" | "xml" => {
            Color32::from_rgb(0x2E, 0x86, 0xC1)
        }
        "lnk" => Color32::from_rgb(0x4A, 0x7E, 0xB8),
        _ => Color32::from_rgb(0x7E, 0x88, 0x92),
    }
}

pub fn file_badge(p: &Painter, rect: Rect, ext: &str) {
    let accent = accent_for(ext);
    page(p, rect, accent);
    if !ext.is_empty() && ext.len() <= 4 {
        let s = rect.width();
        let label = ext.to_ascii_uppercase();
        p.text(
            Pos2::new(rect.left() + s * 0.5, rect.top() + s * 0.60),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional((s * 0.24).max(6.0)),
            Color32::from_rgb(0x4A, 0x4A, 0x4A),
        );
    }
}
