"""Stop any copy of FilePilot still running (a window left open holds the .exe).

  python tools/kill_app.py
"""
import subprocess

out = subprocess.run(
    ["tasklist", "/FI", "IMAGENAME eq filepilot.exe"],
    capture_output=True,
    text=True,
    errors="replace",
).stdout
print(out.strip() or "(tasklist said nothing)")
if "filepilot.exe" in out.lower():
    killed = subprocess.run(
        ["taskkill", "/F", "/IM", "filepilot.exe"],
        capture_output=True,
        text=True,
        errors="replace",
    )
    print(killed.stdout.strip(), killed.stderr.strip())
else:
    print("nothing to stop")
