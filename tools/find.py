"""List the lines of a file that contain a word, with line numbers.

  python tools/find.py src/model.rs title
"""
import sys

sys.stdout.reconfigure(encoding="utf-8")

path, word = sys.argv[1], sys.argv[2]
hits = 0
with open(path, encoding="utf-8", errors="replace") as f:
    for i, line in enumerate(f, 1):
        if word in line:
            hits += 1
            print(f"{i:5}: {line.rstrip()}")
print(f"-- {hits} line(s) of {path} contain {word}")
