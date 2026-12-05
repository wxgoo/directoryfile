"""Check app/mechanics.json against the shape Craft Anything reads.

Run from the `app/` folder:  python tools/check_sheet.py
Every value must be a number, text or true/false, and every row must carry
either a `source` or `"estimated": true`.
"""
import json
import pathlib
import sys

path = pathlib.Path(__file__).resolve().parent.parent / "mechanics.json"
data = json.loads(path.read_text(encoding="utf-8"))

problems = []
if data.get("version") != 1:
    problems.append("version is not 1")

values = data.get("values")
if not isinstance(values, list):
    problems.append("values is not a list")
    values = []

for i, row in enumerate(values):
    name = row.get("name", f"#{i}")
    if not isinstance(name, str) or not name:
        problems.append(f"row {i}: name missing")
    value = row.get("value")
    if not isinstance(value, (int, float, str, bool)) or value is None:
        problems.append(f"{name}: value is {type(value).__name__}, must be number, text or true/false")
    if not row.get("source") and not row.get("estimated"):
        problems.append(f"{name}: needs a source or estimated")

estimated = sum(1 for r in values if r.get("estimated"))
print(f"version {data.get('version')}, {len(values)} values, {estimated} marked estimated")
if problems:
    print("PROBLEMS:")
    for p in problems:
        print(" -", p)
    sys.exit(1)
print("OK: every value is a number, text or true/false, and each row is sourced")
