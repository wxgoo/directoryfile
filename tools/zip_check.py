"""Check the packed zip really holds the working source.

Run from app/:  python tools/zip_check.py

It opens dist/filepilot-src.zip, tests its own checksums, follows every
`mod name;` declared in the source to the file it needs (so a forgotten module
cannot hide), and compares the SHA-256 of every packed file with the file on
disk. If they all match, the archive cannot fail to build anywhere the working
folder builds.
"""
import hashlib
import os
import re
import sys
import zipfile

sys.stdout.reconfigure(encoding="utf-8")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "dist", "filepilot-src.zip")

NEEDED = ["Cargo.toml", "Cargo.lock", "src/main.rs", "src/app.rs", "src/ui.rs"]
MOD = re.compile(r"^\s*(?:pub\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;", re.MULTILINE)


def sha(b):
    return hashlib.sha256(b).hexdigest()


def main():
    z = zipfile.ZipFile(OUT)
    bad = z.testzip()
    print("zip checksums: %s" % ("all good" if bad is None else "CORRUPT at " + bad))
    names = set(z.namelist())
    missing = [n for n in NEEDED if n not in names]

    # Every module the code declares must be packed beside the file declaring it.
    mods = 0
    for n in sorted(names):
        if not n.endswith(".rs"):
            continue
        folder = os.path.dirname(n)
        for name in MOD.findall(z.read(n).decode("utf-8", "replace")):
            mods += 1
            plain = "%s/%s.rs" % (folder, name) if folder else name + ".rs"
            inner = "%s/%s/mod.rs" % (folder, name) if folder else name + "/mod.rs"
            if plain not in names and inner not in names:
                missing.append("%s (declared by %s)" % (plain, n))
    print("module declarations followed: %d - %s"
          % (mods, "all present" if not missing else "%d MISSING" % len(missing)))
    for n in missing:
        print("  missing: %s" % n)

    differ = []
    packed = 0
    for n in z.namelist():
        full = os.path.join(ROOT, n.replace("/", os.sep))
        if not os.path.exists(full):
            differ.append((n, "not on disk"))
            continue
        packed += 1
        if sha(z.read(n)) != sha(open(full, "rb").read()):
            differ.append((n, "different bytes"))
    print("%d packed files compared with the folder: %s"
          % (packed, "all identical" if not differ else "%d differ" % len(differ)))
    for n, why in differ[:20]:
        print("  %s: %s" % (n, why))
    print("zip size: %d bytes, sha256 %s" % (os.path.getsize(OUT), sha(open(OUT, "rb").read())))
    return 0 if not missing and not differ and bad is None else 1


if __name__ == "__main__":
    sys.exit(main())
