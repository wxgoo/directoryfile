"""Print the line numbers of a text that match a needle (case sensitive).

  python tools/find_text.py <file> <needle>
"""
import sys
import pathlib

path = pathlib.Path(sys.argv[1])
needle = sys.argv[2]
for i, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
    if needle in line:
        print(f"{i}: {line}")
