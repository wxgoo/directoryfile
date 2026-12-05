"""Print the headings of a Markdown file, and how long it is.

  python tools/md_outline.py MECHANICS.md
"""
import pathlib
import re
import sys


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    for name in sys.argv[1:]:
        p = pathlib.Path(name)
        text = p.read_text(encoding="utf-8")
        print(f"== {name}: {len(text.splitlines())} lines")
        for i, line in enumerate(text.splitlines(), 1):
            if re.match(r"^#{1,4} ", line):
                print(f"  {i:5d}: {line.strip()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
