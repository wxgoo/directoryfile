"""Print file:line for every line under src/ that contains the needle.

  python tools/scan.py <needle>
"""
import sys
import pathlib

needle = sys.argv[1]
for path in sorted(pathlib.Path("src").rglob("*.rs")):
    text = path.read_text(encoding="utf-8", errors="replace")
    for i, line in enumerate(text.splitlines(), 1):
        if needle in line:
            print(f"{path}:{i}: {line.strip()}")
