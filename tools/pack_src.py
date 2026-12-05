"""Pack FilePilot's source into one zip the person can open anywhere.

Run from app/:  python tools/pack_src.py

It walks the project folder, leaves out what can be rebuilt or is not source
(target/, shots/, __pycache__, test output, the temporary patch.json) and
writes dist/filepilot-src.zip with the same layout as the folder. The project's
own README.txt is included as-is, so the archive always carries the current
build instructions. Prints every entry so the result can be checked before it
is handed over.
"""
import os
import sys
import zipfile

sys.stdout.reconfigure(encoding="utf-8")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "dist")
OUT = os.path.join(OUT_DIR, "filepilot-src.zip")

SKIP_DIRS = {"target", "__pycache__", "dist", ".git", "shots"}
SKIP_FILES = {"test.out", "patch.json"}


def wanted(name):
    if name in SKIP_FILES:
        return False
    if name.endswith(".pyc"):
        return False
    return True


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    written = []
    total = 0
    with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as z:
        for dirpath, dirnames, filenames in os.walk(ROOT):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            for fn in sorted(filenames):
                if not wanted(fn):
                    continue
                full = os.path.join(dirpath, fn)
                rel = os.path.relpath(full, ROOT).replace("\\", "/")
                z.write(full, rel)
                size = os.path.getsize(full)
                written.append((rel, size))
                total += size
    print("wrote %s" % OUT)
    print("%d files, %d bytes before compressing, %d bytes in the zip"
          % (len(written), total, os.path.getsize(OUT)))
    print("entries:")
    for rel, size in written:
        print("  %9d  %s" % (size, rel))


if __name__ == "__main__":
    main()
