"""Print the size of files under shots/ (evidence that a picture was written).

  python tools/shot_sizes.py
"""
import hashlib
import pathlib

for path in sorted(pathlib.Path("shots").glob("*.png")):
    data = path.read_bytes()
    print(f"{path.name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()[:16]}")
