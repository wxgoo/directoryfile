"""Remove the one-off probe scripts written while adding Chinese support.

  python tools/cleanup_probes.py
"""
import pathlib

for name in ["have_pillow.py", "ls_prefix.py", "grep_any.py"]:
    path = pathlib.Path("tools") / name
    if path.exists():
        path.unlink()
        print(f"removed tools/{name}")
