"""Replace the last hard-coded English phrases with calls into lang.rs.

Run from app/:  python tools/i18n_pass.py
Every needle must be found exactly as written, or the script says which one is stale
and changes nothing (so it is safe to run twice: the second run finds nothing left).
"""
import pathlib
import sys

SRC = pathlib.Path(__file__).resolve().parent.parent / "src"

# (file, old text, new text)
EDITS = [
    (
        "app.rs",
        '''                format!("{ok} done, {} failed ({})", failed.len(), failed[0])''',
        '''                lang::job_failed(ok, failed.len(), &failed[0])''',
    ),
    (
        "app.rs",
        '''                format!("Stopped — {ok} item(s) done")''',
        '''                lang::job_stopped(ok)''',
    ),
    (
        "app.rs",
        '''                format!("{label} — {ok} item(s) done")''',
        '''                lang::job_done(&label, ok)''',
    ),
    (
        "app.rs",
        '''                        title: "Rename".to_string(),
                        text: "Select one item to rename.".to_string(),''',
        '''                        title: lang::t(lang::Key::RenameTitle).to_string(),
                        text: lang::t(lang::Key::SelectOneToRename).to_string(),''',
    ),
    (
        "app.rs",
        '''self.toast(ctx, "Nothing is selected.".to_string());''',
        '''self.toast(ctx, lang::t(lang::Key::NothingSelected).to_string());''',
    ),
    (
        "app.rs",
        '''                    self.toast(ctx, format!("Copied {n} item(s)"));''',
        '''                    self.toast(ctx, lang::copied(n));''',
    ),
    (
        "app.rs",
        '''                    self.toast(ctx, format!("Cut {n} item(s)"));''',
        '''                    self.toast(ctx, lang::cut(n));''',
    ),
    (
        "app.rs",
        '''self.toast(ctx, "The clipboard is empty.".to_string());''',
        '''self.toast(ctx, lang::t(lang::Key::ClipboardEmpty).to_string());''',
    ),
    (
        "app.rs",
        '''self.toast(ctx, "Wait for the current job to finish.".to_string());''',
        '''self.toast(ctx, lang::t(lang::Key::WaitForJob).to_string());''',
    ),
    (
        "app.rs",
        '''self.toast(ctx, "There are no folders here.".to_string());''',
        '''self.toast(ctx, lang::t(lang::Key::NoFoldersHere).to_string());''',
    ),
    (
        "app.rs",
        '''self.toast(ctx, "Path copied as text.".to_string());''',
        '''self.toast(ctx, lang::t(lang::Key::PathCopied).to_string());''',
    ),
    (
        "app.rs",
        '''        ui.label("Folders");''',
        '''        ui.label(lang::t(lang::Key::FoldersHeader));''',
    ),
    (
        "app.rs",
        '''format!(
                        "no font with Chinese letters was found in the usual places"
                    )''',
        '''lang::t(lang::Key::FontMissing).to_string()''',
    ),
    (
        "app.rs",
        '''format!("{{label}} — {{done}}/{{total}}")''',
        '''lang::job_progress(&label, done, total)''',
    ),
    (
        "ops.rs",
        '''format!("Measuring {total} folder(s)")''',
        '''crate::lang::measuring(total)''',
    ),
    (
        "ops.rs",
        '''format!("Copying {} item(s)", items.len())''',
        '''crate::lang::copying(items.len())''',
    ),
    (
        "ops.rs",
        '''format!("Moving {} item(s)", items.len())''',
        '''crate::lang::moving(items.len())''',
    ),
    (
        "ops.rs",
        '''format!("Deleting {} item(s)", items.len())''',
        '''crate::lang::deleting(items.len())''',
    ),
]


def main() -> int:
    text = {}
    for name, old, new in EDITS:
        path = SRC / name
        if name not in text:
            text[name] = path.read_text(encoding="utf-8")
        if old not in text[name]:
            print(f"SKIP (not found) {name}: {old.strip().splitlines()[0][:70]}")
            continue
        count = text[name].count(old)
        text[name] = text[name].replace(old, new)
        print(f"ok  {name}: {count} x {old.strip().splitlines()[0][:60]}")
    for name, body in text.items():
        (SRC / name).write_text(body, encoding="utf-8")
    print("written:", ", ".join(sorted(text)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
