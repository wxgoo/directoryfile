"""List every `fn` declaration with its line number, for one file or a folder.

  python tools/list_fns.py src/ui.rs
"""
import sys
import pathlib

target = pathlib.Path(sys.argv[1])
paths = [target] if target.is_file() else sorted(target.rglob("*.rs"))
for path in paths:
    print(f"== {path}")
    for i, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
        stripped = line.strip()
        if stripped.startswith(("fn ", "pub fn ", "pub(crate) fn ")) or " fn " in stripped[:20]:
            print(f"{i}: {stripped[:110]}")
