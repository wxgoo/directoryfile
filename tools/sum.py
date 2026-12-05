"""Print the lines of a text file that contain a word, with line numbers.

    python tools/sum.py tools/test.out result
"""
import sys

sys.stdout.reconfigure(encoding="utf-8")

path = sys.argv[1]
word = sys.argv[2] if len(sys.argv) > 2 else "result"
with open(path, encoding="utf-8", errors="replace") as f:
    for i, line in enumerate(f, 1):
        if word in line:
            print(f"{i}: {line.rstrip()}")
