"""List lines that still hold English words in quotes (candidates to translate).

  python tools/leftovers.py
"""
import pathlib
import re

SRC = pathlib.Path(__file__).resolve().parent.parent / "src"
WORD = re.compile(r'"([^"\\]{2,60})"')

SKIP = (
    "Cargo",
    "src/",
    "\\\\",
    ".png",
    ".txt",
    "trash",
)

for path in sorted(SRC.glob("*.rs")):
    if path.name == "lang.rs":
        continue
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.lstrip().startswith("//") or line.lstrip().startswith("//!"):
            continue
        for m in WORD.finditer(line):
            text = m.group(1)
            if not re.search(r"[A-Za-z]{3}", text):
                continue
            if any(s in text for s in SKIP):
                continue
            print(f"{path.name}:{n}: {text}")
