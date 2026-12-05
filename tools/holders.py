# Find (and optionally stop) any process holding target\debug\filepilot.exe,
# so cargo can replace it. Usage: python tools/holders.py [kill]

import subprocess
import sys

sys.stdout.reconfigure(encoding="utf-8")

out = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True)
text = out.stdout.decode("gbk", "replace")
hits = [ln for ln in text.splitlines() if "filepilot" in ln.lower()]
print(f"tasklist rows mentioning filepilot: {len(hits)}")
for ln in hits:
    print("  " + ln)

if len(sys.argv) > 1 and sys.argv[1] == "kill":
    for ln in hits:
        pid = ln.split('","')[1]
        print("stopping", pid)
        subprocess.run(["taskkill", "/F", "/PID", pid])
