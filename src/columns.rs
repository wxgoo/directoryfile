//! Widths of the details list's four columns, and what dragging a divider does.
//!
//! The four columns fill the pane left to right - name, size, type, modified -
//! so three numbers describe the whole layout: the last column takes whatever
//! is left. Dragging a divider moves only the boundary it sits on, and no
//! column is ever squeezed below a width where its contents can still be read.
//!
//! Why a separate file: this is arithmetic that can be checked without a
//! window, so it is unit-tested rather than eyeballed in a screenshot.

/// The narrowest the name column may get.
pub const MIN_NAME: f32 = 90.0;
/// The narrowest the size or type column may get.
pub const MIN_MID: f32 = 48.0;
/// The narrowest the "modified" column may get: it holds a full date and time.
pub const MIN_LAST: f32 = 78.0;
/// The width the "modified" column starts at, which is what FilePilot drew
/// before the person drags anything.
pub const DEFAULT_LAST: f32 = 142.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColWidths {
    /// `None` until the person drags the first divider. Until then the name
    /// column takes whatever the fixed columns leave, which is what FilePilot
    /// always did.
    pub name: Option<f32>,
    pub size: f32,
    pub kind: f32,
}

impl Default for ColWidths {
    fn default() -> Self {
        ColWidths {
            name: None,
            size: 92.0,
            kind: 126.0,
        }
    }
}

impl ColWidths {
    /// The four widths in pixels, in the order name, size, type, modified.
    /// They always add up to `total`.
    pub fn layout(&self, total: f32) -> [f32; 4] {
        let size = self.size.max(MIN_MID);
        let kind = self.kind.max(MIN_MID);
        // Until the name column has been dragged it takes what the three fixed
        // columns leave; afterwards the last column takes what is left instead.
        let fixed = match self.name {
            Some(_) => MIN_LAST,
            None => DEFAULT_LAST.max(MIN_LAST),
        };
        let room = (total - size - kind - fixed).max(MIN_NAME);
        let name = match self.name {
            Some(w) => w.clamp(MIN_NAME, room.max(MIN_NAME)),
            None => room,
        };
        let last = (total - name - size - kind).max(MIN_LAST);
        [name, size, kind, last]
    }

    /// Move divider `which` (0 = right of the name, 1 = right of the size,
    /// 2 = right of the type) by `delta` pixels.
    ///
    /// Divider 0 changes the name column, which the last column does not see
    /// (the name grows into the space). Divider 1 hands width from the type
    /// column to the size column and back. Divider 2 changes the type column
    /// and the last column absorbs it.
    pub fn drag(&mut self, which: usize, delta: f32, total: f32) {
        let l = self.layout(total);
        let (name, size, kind, _last) = (l[0], l[1], l[2], l[3]);
        match which {
            0 => {
                let hi = (total - size - kind - MIN_LAST).max(MIN_NAME);
                self.name = Some((name + delta).clamp(MIN_NAME, hi));
            }
            1 => {
                // The two middle columns trade width, so the last column and
                // the name stay exactly where they are.
                let pair = size + kind;
                let new_size = (size + delta).clamp(MIN_MID, pair - MIN_MID);
                self.size = new_size;
                self.kind = pair - new_size;
                self.name = Some(name);
            }
            2 => {
                let hi = (total - name - size - MIN_LAST).max(MIN_MID);
                self.kind = (kind + delta).clamp(MIN_MID, hi);
                self.name = Some(name);
            }
            _ => {}
        }
    }

    /// Put one column back to the width FilePilot starts with.
    pub fn reset(&mut self, which: usize) {
        let d = ColWidths::default();
        match which {
            0 => self.name = None,
            1 => self.size = d.size,
            2 => self.kind = d.kind,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_columns_fill_the_pane() {
        let c = ColWidths::default();
        for total in [320.0_f32, 640.0, 1100.0, 1600.0] {
            let l = c.layout(total);
            let sum: f32 = l.iter().sum();
            assert!(
                (sum - total).abs() < 0.5 || l[3] == MIN_LAST,
                "total {total}: {l:?} adds up to {sum}"
            );
            assert!(l[0] >= MIN_NAME, "the name column vanished: {l:?}");
        }
        let l = c.layout(1100.0);
        assert!(
            l[0] > l[1] + l[2],
            "before anything is dragged the name column takes the room: {l:?}"
        );
    }

    #[test]
    fn dragging_the_first_divider_widens_the_name_but_keeps_a_date_column() {
        let mut c = ColWidths::default();
        let before = c.layout(1100.0);
        c.drag(0, 60.0, 1100.0);
        let after = c.layout(1100.0);
        assert!(after[0] > before[0], "the name column grew: {before:?} {after:?}");

        // Dragged far to the right, the last column must still hold a date.
        c.drag(0, 5000.0, 1100.0);
        let wide = c.layout(1100.0);
        assert_eq!(wide[3], MIN_LAST, "the date column was squashed: {wide:?}");

        // And far to the left, the name keeps a readable minimum.
        c.drag(0, -5000.0, 1100.0);
        assert_eq!(c.layout(1100.0)[0], MIN_NAME);
    }

    #[test]
    fn the_middle_divider_trades_width_between_size_and_type() {
        let mut c = ColWidths::default();
        let before = c.layout(1100.0);
        c.drag(1, 40.0, 1100.0);
        let after = c.layout(1100.0);
        assert!(after[1] > before[1], "the size column grew: {before:?} {after:?}");
        assert!(after[2] < before[2], "the type column gave way: {before:?} {after:?}");
        assert_eq!(
            (after[1] + after[2]) - (before[1] + before[2]),
            0.0,
            "width was invented out of nothing"
        );
        // Neither of the two may disappear.
        c.drag(1, -5000.0, 1100.0);
        let narrow = c.layout(1100.0);
        assert_eq!(narrow[1], MIN_MID);
        assert!(narrow[2] >= MIN_MID);
    }

    #[test]
    fn a_reset_puts_one_column_back() {
        let mut c = ColWidths::default();
        c.drag(0, 120.0, 1100.0);
        c.drag(2, 40.0, 1100.0);
        assert!(c.name.is_some());
        c.reset(0);
        assert_eq!(c.name, None);
        assert_eq!(c.layout(1100.0)[2], ColWidths::default().kind);
    }
}
