//! Explorer-style right-click text menu shared by every editable field.
//!
//! egui's `TextEdit` implements the Ctrl+C/V/X/A/Z shortcuts but has no
//! context menu, and it collapses an existing selection on any pointer press.
//! This module wraps a `TextEdit` response so right-clicking keeps a
//! double-clicked word selected and offers Undo / Cut / Copy / Paste / Delete /
//! Select All, in both Chinese and English.

/// The six ordinary commands in Windows Explorer's single-line text menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextEditCommand {
    Undo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// Byte offsets of a pair of character indices inside `text`. egui's text
/// cursor counts characters, while `String::replace_range` wants bytes.
pub(crate) fn rename_byte_offsets(text: &str, a: usize, b: usize) -> (usize, usize) {
    let mut offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    offsets.push(text.len());
    let last = offsets.len() - 1;
    let lo = a.min(b).min(last);
    let hi = a.max(b).min(last);
    (offsets[lo].min(offsets[hi]), offsets[lo].max(offsets[hi]))
}

/// Replace the selected characters with `insert`; returns the new caret as a
/// character index. Used by Cut, Paste and Delete.
pub(crate) fn rename_replace(buf: &mut String, sel: (usize, usize), insert: &str) -> usize {
    let (a, b) = rename_byte_offsets(buf, sel.0, sel.1);
    let lead = buf[..a].chars().count();
    buf.replace_range(a..b, insert);
    lead + insert.chars().count()
}

/// A single-line field cannot carry the line breaks of a multi-line paste.
pub(crate) fn rename_paste_text(text: &str, multiline: bool) -> String {
    if multiline {
        return text.replace("\r\n", "\n").replace('\r', "\n");
    }
    text.split(['\r', '\n'])
        .next()
        .unwrap_or_default()
        .replace('\t', " ")
}

/// Draw Explorer's six-item text context menu over a `TextEdit` response and
/// return the chosen command, if any. The caller keeps keyboard focus on the
/// field while the menu is open.
pub(crate) fn text_edit_menu(
    ui: &mut egui::Ui,
    resp: &egui::Response,
    id: egui::Id,
    buf: &str,
) -> Option<TextEditCommand> {
    let state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let cursor = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
    let ends = cursor.sorted();
    let has_sel = ends[0].index != ends[1].index;
    let has_undo = state.undoer().has_undo(&(cursor, buf.to_string()));

    let mut command = None;
    resp.context_menu(|ui| {
        // Reading the clipboard on Unix starts a helper process, so this is
        // only done when Paste is actually chosen, not on every frame the menu
        // is open. Paste stays enabled, as it is in Explorer.
        let mut item = |ui: &mut egui::Ui, label: &str, enabled: bool, cmd: TextEditCommand| {
            let r = ui.add_enabled(
                enabled,
                egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend),
            );
            if r.clicked() {
                command = Some(cmd);
                ui.close_menu();
            }
        };
        item(ui, crate::lang::bi("撤销(U)", "Undo"), has_undo, TextEditCommand::Undo);
        ui.separator();
        item(ui, crate::lang::bi("剪切(T)", "Cut"), has_sel, TextEditCommand::Cut);
        item(ui, crate::lang::bi("复制(C)", "Copy"), has_sel, TextEditCommand::Copy);
        item(ui, crate::lang::bi("粘贴(P)", "Paste"), true, TextEditCommand::Paste);
        item(ui, crate::lang::bi("删除(D)", "Delete"), has_sel, TextEditCommand::Delete);
        ui.separator();
        item(
            ui,
            crate::lang::bi("全选(A)", "Select All"),
            !buf.is_empty(),
            TextEditCommand::SelectAll,
        );
    });
    command
}

/// Execute a command chosen from `text_edit_menu` against `buf` and the
/// stored `TextEditState` (character-index cursor, byte-index string).
pub(crate) fn apply_text_edit_command(
    ctx: &egui::Context,
    id: egui::Id,
    cmd: TextEditCommand,
    buf: &mut String,
    multiline: bool,
) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let cur = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
    let ends = cur.sorted();
    let sel = (ends[0].index, ends[1].index);
    let caret = |index: usize| {
        egui::text::CCursorRange::one(egui::text::CCursor::new(index))
    };
    match cmd {
        TextEditCommand::Undo => {
            let mut undoer = state.undoer();
            let now = (cur, buf.clone());
            if let Some((range, text)) = undoer.undo(&now).cloned() {
                *buf = text;
                state.cursor.set_char_range(Some(range));
                state.set_undoer(undoer);
                state.store(ctx, id);
            }
        }
        TextEditCommand::Copy | TextEditCommand::Cut | TextEditCommand::Delete => {
            let (a, b) = rename_byte_offsets(buf, sel.0, sel.1);
            if cmd != TextEditCommand::Delete {
                ctx.copy_text(buf[a..b].to_string());
            }
            if cmd != TextEditCommand::Copy {
                let at = rename_replace(buf, sel, "");
                state.cursor.set_char_range(Some(caret(at)));
                state.store(ctx, id);
            }
        }
        TextEditCommand::Paste => {
            if let Some(text) = crate::clipboard::text().map(|s| rename_paste_text(&s, multiline)) {
                if !text.is_empty() {
                    let at = rename_replace(buf, sel, &text);
                    state.cursor.set_char_range(Some(caret(at)));
                    state.store(ctx, id);
                }
            }
        }
        TextEditCommand::SelectAll => {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(buf.chars().count()),
            )));
            state.store(ctx, id);
        }
    }
}

/// Draw any `TextEdit` with the shared right-click menu, preserving the
/// pre-click selection and keyboard focus while the menu is open.
pub(crate) fn field_with_menu(
    ui: &mut egui::Ui,
    id: egui::Id,
    buf: &mut String,
    multiline: bool,
    add: impl FnOnce(&mut egui::Ui, &mut String) -> egui::Response,
) -> egui::Response {
    let before_click = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|s| s.cursor.char_range());
    let secondary = ui.input(|i| i.pointer.secondary_pressed());
    let resp = add(ui, buf);
    if secondary {
        if let Some(range) = before_click {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), id);
        }
    }
    let command = text_edit_menu(ui, &resp, id, buf);
    if let Some(cmd) = command {
        apply_text_edit_command(ui.ctx(), id, cmd, buf, multiline);
    }
    if command.is_some() || resp.context_menu_opened() {
        resp.request_focus();
    }
    resp
}

/// Convenience wrapper for a single-line field with an explicit `id`.
pub(crate) fn singleline(
    ui: &mut egui::Ui,
    id: egui::Id,
    buf: &mut String,
    configure: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    field_with_menu(ui, id, buf, false, |ui, buf| {
        ui.add(configure(egui::TextEdit::singleline(buf).id(id)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_menu_edits_by_character_not_by_byte() {
        assert_eq!(rename_byte_offsets("书格-a.txt", 0, 3), (0, 7));
        let mut buf = "书格-a.txt".to_string();
        assert_eq!(rename_replace(&mut buf, (0, 3), "X"), 1);
        assert_eq!(buf, "Xa.txt");
        assert_eq!(rename_paste_text("hello\r\nworld\n", false), "hello");
        assert_eq!(rename_paste_text("a\tb", false), "a b");
        assert_eq!(rename_paste_text("hello\r\nworld\n", true), "hello\nworld\n");
    }

    /// Any field drawn through `singleline` must show Explorer's six-item menu
    /// and copy the right-clicked selection without losing focus.
    #[test]
    fn shared_text_field_has_copy_menu() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
        let pos = egui::pos2(60.0, 22.0);
        let id = egui::Id::new("shared_field_test");
        let mut buf = "中文文件名 test.txt".to_string();
        let mut draw = |input: egui::RawInput| {
            ctx.run(input, |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    singleline(ui, id, &mut buf, |e| e);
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
            egui::text::CCursor::new(4),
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
        assert!(
            texts.iter().any(|t| t.contains("全选") || t.contains("Select All")),
            "the shared menu must include Select All; got {texts:?}"
        );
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
        assert_eq!(copied, "中文文件");
    }
}
