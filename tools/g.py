"""Find lines of source files that contain any of the given words.

  python tools/g.py "enum Action" drive "Color32" [files...]

Without files it searches every .rs file in src/. Several words = any of them.
"""
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

SRC = pathlib.Path("src")
APP = pathlib.Path(".")


def pick_files(args):
    files = []
    words = []
    for a in args:
        if a.endswith((".rs", ".md", ".json")):
            candidates = [SRC / a, APP / a, pathlib.Path(a)]
            found = next((c for c in candidates if c.exists()), None)
            files.append(found if found else pathlib.Path(a))
        else:
            words.append(a)
    if not files:
        files = sorted(SRC.rglob("*.rs"))
    return files, words


def main():
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return 1
    files, words = pick_files(args)
    low = [w.lower() for w in words]
    total = 0
    print(f"searching {len(files)} file(s) for {low}")
    for path in files:
        try:
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
        except OSError as exc:
            print(f"-- cannot read {path}: {exc}")
            continue
        hits = [f"{i:5d}: {line.strip()[:200]}" for i, line in enumerate(lines, 1)
                if any(w in line.lower() for w in low)]
        if hits:
            print(f"== {path} ({len(hits)} lines, {len(lines)} total)")
            for h in hits[:70]:
                print("  " + h)
            if len(hits) > 70:
                print(f"  ... {len(hits) - 70} more")
            total += len(hits)
    print(f"-- {total} matching lines")
    return 0


if __name__ == "__main__":
    sys.exit(main())
