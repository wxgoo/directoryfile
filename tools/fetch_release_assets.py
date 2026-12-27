"""Download cross-platform packages built by .github/workflows/release.yml into dist/.

Usage:
  python tools/fetch_release_assets.py [run_id]

When run_id is omitted the latest release-package workflow run is used.
The files are copied flat into dist/, ready for tools/release.py to upload
to GitHub and Gitee.
"""
import json
import os
import subprocess
import sys
import urllib.request
import zipfile

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release import token, REPO, DIST  # noqa: E402

API = "https://api.github.com/repos/" + REPO


def main():
    tok = token("github.com")
    headers = {
        "Authorization": "Bearer " + tok,
        "Accept": "application/vnd.github+json",
        "User-Agent": "directoryfile-assets",
    }
    run_id = int(sys.argv[1]) if len(sys.argv) > 1 else None
    if run_id is None:
        req = urllib.request.Request(
            API + "/actions/workflows/release.yml/runs?per_page=1", headers=headers
        )
        with urllib.request.urlopen(req, timeout=60) as r:
            run_id = json.load(r)["workflow_runs"][0]["id"]
    print("run", run_id)
    req = urllib.request.Request(
        API + f"/actions/runs/{run_id}/artifacts?per_page=100", headers=headers
    )
    with urllib.request.urlopen(req, timeout=60) as r:
        artifacts = json.load(r)["artifacts"]
    os.makedirs(DIST, exist_ok=True)
    got = 0
    for art in artifacts:
        if not art["name"].startswith("packages-"):
            continue
        # GitHub redirects artifact downloads to Azure blob storage, which
        # rejects the API token; curl strips Authorization on cross-host
        # redirects while urllib forwards it and gets a 401.
        tmp = os.path.join(DIST, "_artifact.zip")
        subprocess.run(
            [
                "curl", "-sS", "-L", "--fail", "--ssl-no-revoke",
                "--continue-at", "-", "--retry", "5", "--retry-all-errors",
                "--max-time", "600",
                "-H", "Authorization: Bearer " + tok,
                "-H", "Accept: application/vnd.github+json",
                "-o", tmp, art["archive_download_url"],
            ],
            check=True,
        )
        with zipfile.ZipFile(tmp) as z:
            for info in z.infolist():
                if info.is_dir():
                    continue
                name = os.path.basename(info.filename)
                dest = os.path.join(DIST, name)
                with open(dest, "wb") as f:
                    f.write(z.read(info))
                print("  dist/" + name, os.path.getsize(dest))
                got += 1
        os.remove(tmp)
    print("downloaded", got, "files")


if __name__ == "__main__":
    main()
