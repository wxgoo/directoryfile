"""Add rows to app/mechanics.json, in front of an existing group.

  python tools/add_sheet_rows.py

Rows live in tools/sheet_rows.json; each is inserted before the first row of the
"before" group named there, then check_sheet.py is the judge of the result.
"""
import json
import pathlib
import sys

APP = pathlib.Path(__file__).resolve().parent.parent
SHEET = APP / "mechanics.json"
ROWS = pathlib.Path(__file__).resolve().parent / "sheet_rows.json"


def main() -> int:
    jobs = json.loads(ROWS.read_text(encoding="utf-8"))
    sheet = json.loads(SHEET.read_text(encoding="utf-8"))
    values = sheet["values"]
    existing = {row["name"] for row in values}
    for job in jobs:
        before = job["before"]
        new_rows = [r for r in job["rows"] if r["name"] not in existing]
        if not new_rows:
            print(f"nothing to add before {before!r}: already there")
            continue
        index = next((i for i, r in enumerate(values) if r.get("group") == before), None)
        if index is None:
            print(f"FAILED: no group {before!r} in mechanics.json")
            return 1
        values[index:index] = new_rows
        existing.update(r["name"] for r in new_rows)
        print(f"added {len(new_rows)} rows in front of group {before!r}")
    SHEET.write_text(json.dumps(sheet, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {SHEET.name}: {len(values)} values")
    return 0


if __name__ == "__main__":
    sys.exit(main())
