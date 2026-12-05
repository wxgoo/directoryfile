"""Apply a list of exact text patches to the source files.

Multi-line text is matched with line endings normalised, because the editor tool
compares bytes and the files are CRLF.

  python tools/patch.py            # apply tools/patch.json
  python tools/patch.py --dry-run
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
PATCH = pathlib.Path(__file__).resolve().parent / "patch.json"


def norm(text: str) -> str:
    return text.replace("\r\n", "\n").replace("\r", "\n")


def main() -> int:
    dry = "--dry-run" in sys.argv[1:]
    jobs = json.loads(PATCH.read_text(encoding="utf-8"))
    bodies = {}
    reports = []
    for job in jobs:
        name = job["file"]
        path = SRC / name
        body = norm(bodies.get(name) or path.read_text(encoding="utf-8"))
        old = norm(job["old"])
        new = norm(job["new"])
        count = body.count(old)
        if count == 0:
            reports.append(f"SKIP (not found) {name}: {old.splitlines()[0][:70]}")
            continue
        body = body.replace(old, new, -1 if job.get("all") else 1)
        bodies[name] = body
        reports.append(f"ok {name}: {count} found, {'all' if job.get('all') else '1'} replaced :: {old.splitlines()[0][:60]}")
    print("\n".join(reports))
    if not dry:
        for name, body in bodies.items():
            (SRC / name).write_text(body, encoding="utf-8", newline="\r\n")
        print("written:", ", ".join(sorted(bodies)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
