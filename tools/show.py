"""Show every line that mentions one of the given bits of text.

  python tools/show.py key.label
  python tools/show.py src/ui.rs This folder
"""
import sys
import pathlib

args = sys.argv[1:]
paths = [p for p in args if (pathlib.Path(p).exists() and p.endswith(".rs"))]
needles = [a for a in args if a not in paths]
files = [pathlib.Path(p) for p in paths] if paths else sorted(pathlib.Path("src").rglob("*.rs"))

for path in files:
    text = path.read_text(encoding="utf-8", errors="replace").splitlines()
    for i, line in enumerate(text, 1):
        if all(n in line for n in needles):
            print(f"{path}:{i}: {line.strip()[:120]}")
