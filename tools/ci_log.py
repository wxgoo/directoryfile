"""Inspect GitHub Actions runs and failed job logs for this repository.

Usage:
  python tools/ci_log.py                 # list recent runs and their jobs
  python tools/ci_log.py <run_id>        # print logs of failed jobs
"""
import json
import os
import sys
import urllib.error
import urllib.request

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release import token, REPO  # noqa: E402

API = "https://api.github.com"


def get(path, raw=False):
    req = urllib.request.Request(API + path, headers={
        "Accept": "application/vnd.github+json",
        "Authorization": "Bearer " + token("github.com"),
        "User-Agent": "directoryfile-ci-log",
        "X-GitHub-Api-Version": "2022-11-28",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        data = r.read()
    return data.decode("utf-8", "replace") if raw else json.loads(data)


def main():
    if len(sys.argv) > 1:
        run_id = sys.argv[1]
        jobs = get(f"/repos/{REPO}/actions/runs/{run_id}/jobs")["jobs"]
        for j in jobs:
            if j["conclusion"] != "success":
                print(f"===== FAILED JOB: {j['name']} ({j['conclusion']}) =====")
                try:
                    print(get(f"/repos/{REPO}/actions/jobs/{j['id']}/logs", raw=True))
                except Exception as e:
                    print("log fetch failed:", e)
        return
    runs = get(f"/repos/{REPO}/actions/runs?per_page=5")["workflow_runs"]
    for r in runs:
        print(f"run {r['id']}  {r['status']}/{r['conclusion']}  {r['head_branch']}  {r['created_at']}")
        for j in get(f"/repos/{REPO}/actions/runs/{r['id']}/jobs")["jobs"]:
            print(f"    {j['name']:42s} {j['status']}/{j['conclusion']}")


if __name__ == "__main__":
    main()
