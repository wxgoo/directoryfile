"""Copy a screenshot aside so an earlier one can be compared with a later one.

  python tools/keep_shot.py shots/now.png shots/before-scrollfix.png
"""
import pathlib
import shutil
import sys


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 1
    src = pathlib.Path(sys.argv[1])
    dst = pathlib.Path(sys.argv[2])
    if dst.exists():
        print(f"{dst} already exists, left alone")
        return 0
    shutil.copy2(src, dst)
    print(f"copied {src} ({src.stat().st_size} bytes) to {dst}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
