"""Push local files to a GitHub branch through the REST API.

A fallback for networks where git smart HTTP (github.com/*.git) is blocked
while api.github.com works. Usage:

  python tools/gh_sync_branch.py <branch> <commit message> <file> [file ...]
"""
import base64
import json
import os
import sys
import urllib.request

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release import token, REPO  # noqa: E402

API = "https://api.github.com"


def request(method, path, payload=None):
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    req = urllib.request.Request(API + path, data=data, method=method, headers={
        "Authorization": "Bearer " + token("github.com"),
        "Accept": "application/vnd.github+json",
        "User-Agent": "directoryfile-api-sync",
        "X-GitHub-Api-Version": "2022-11-28",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


def main():
    args = sys.argv[1:]
    deletes = []
    files = []
    i = 0
    while i < len(args):
        if args[i] == "--delete":
            i += 1
            while i < len(args) and not args[i].startswith("--"):
                deletes.append(args[i])
                i += 1
        else:
            files.append(args[i])
            i += 1
    if not files and not deletes:
        raise SystemExit("no files or deletions given")
    branch, message = files[0], files[1]
    files = files[2:]
    base = request("GET", f"/repos/{REPO}/git/ref/heads/{branch}")["object"]["sha"]
    base_tree = request("GET", f"/repos/{REPO}/git/commits/{base}")["tree"]["sha"]
    tree = []
    for rel in files:
        with open(rel, "rb") as f:
            content = base64.b64encode(f.read()).decode("ascii")
        blob = request("POST", f"/repos/{REPO}/git/blobs", {
            "content": content, "encoding": "base64",
        })
        tree.append({"path": rel.replace("\\", "/"), "mode": "100644", "type": "blob", "sha": blob["sha"]})
        print("blob", rel, blob["sha"][:10])
    for rel in deletes:
        tree.append({"path": rel.replace("\\", "/"), "mode": "100644", "type": "blob", "sha": None})
        print("delete", rel)
    new_tree = request("POST", f"/repos/{REPO}/git/trees", {
        "base_tree": base_tree, "tree": tree,
    })["sha"]
    commit = request("POST", f"/repos/{REPO}/git/commits", {
        "message": message, "tree": new_tree, "parents": [base],
    })["sha"]
    request("PATCH", f"/repos/{REPO}/git/refs/heads/{branch}", {"sha": commit})
    print("commit", commit)


if __name__ == "__main__":
    main()
