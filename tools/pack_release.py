"""Build the two archives that go out with a release.

Run from the project root:  python tools/pack_release.py

  dist/DirectoryFile.exe            the program itself
  dist/FilePilot-exe-win-x64.zip   the program, its licence and the readme
  dist/DirectoryFile-src-vX.Y.Z.zip the whole source tree

Every archive is opened again afterwards and every entry is checked, so a
half-written zip can never be handed over.
"""
import os
import re
import shutil
import sys
import zipfile

sys.stdout.reconfigure(encoding="utf-8")

# One lookup per line: nesting them trips over the sandboxed Python this
# may run under, where the second lookup finds a replaced `os`.
_here = os.path.abspath(__file__)
_tools = os.path.dirname(_here)
ROOT = os.path.dirname(_tools)
DIST = os.path.join(ROOT, "dist")
EXE = os.path.join(ROOT, "target", "release", "DirectoryFile.exe")

SKIP_DIRS = {"target", "__pycache__", "dist", ".git", "shots", ".workbuddy"}
SKIP_FILES = {"test.out", "patch.json"}
SKIP_EXT = (".pyc", ".exe", ".zip", ".miora")


def version():
    cargo = os.path.join(ROOT, "Cargo.toml")
    with open(cargo, encoding="utf-8") as f:
        m = re.search(r'^version\s*=\s*"([^"]+)"', f.read(), re.M)
    if not m:
        raise SystemExit("no version in Cargo.toml")
    return m.group(1)


def check(zip_path, expect):
    with zipfile.ZipFile(zip_path) as z:
        bad = z.testzip()
        if bad is not None:
            raise SystemExit("corrupt entry in %s: %s" % (zip_path, bad))
        names = z.namelist()
        for want in expect:
            if want not in names:
                raise SystemExit("%s is missing %s" % (zip_path, want))
        print("  %-42s %4d files  %9d bytes" % (
            os.path.basename(zip_path), len(names), os.path.getsize(zip_path)))
        return names


def pack_exe():
    out = os.path.join(DIST, "FilePilot-exe-win-x64.zip")
    docs = os.path.join(ROOT, "docs")
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(os.path.join(DIST, "DirectoryFile.exe"), "DirectoryFile.exe")
        for name in ("README.txt", "LICENSE", "NOTICE"):
            z.write(os.path.join(ROOT, name), name)
        for shot in sorted(os.listdir(docs)):
            if shot.endswith(".png"):
                z.write(os.path.join(docs, shot), "docs/" + shot)
        for manual in ("manual_zh.html", "manual_en.html"):
            z.write(os.path.join(docs, manual), "docs/" + manual)
        imgs = os.path.join(docs, "manual_imgs")
        if os.path.isdir(imgs):
            for fn in sorted(os.listdir(imgs)):
                z.write(os.path.join(imgs, fn), "docs/manual_imgs/" + fn)
    check(out, [
        "DirectoryFile.exe", "README.txt", "LICENSE", "NOTICE",
        "docs/manual_zh.html", "docs/manual_en.html",
    ])
    return out


def pack_src(ver):
    out = os.path.join(DIST, "DirectoryFile-src-v%s.zip" % ver)
    written = []
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for dirpath, dirnames, filenames in os.walk(ROOT):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            for fn in sorted(filenames):
                if fn in SKIP_FILES or fn.endswith(SKIP_EXT):
                    continue
                full = os.path.join(dirpath, fn)
                rel = os.path.relpath(full, ROOT).replace("\\", "/")
                z.write(full, rel)
                written.append(rel)
    check(out, ["Cargo.toml", "src/main.rs", "src/app.rs", "README.md", "README.txt"])
    print("  source entries: %d" % len(written))
    return out


def main():
    ver = version()
    os.makedirs(DIST, exist_ok=True)
    if not os.path.isfile(EXE):
        raise SystemExit("build first: cargo build --release")
    shutil.copy2(EXE, os.path.join(DIST, "DirectoryFile.exe"))
    print("version %s" % ver)
    print("archives:")
    pack_exe()
    pack_src(ver)


if __name__ == "__main__":
    main()
