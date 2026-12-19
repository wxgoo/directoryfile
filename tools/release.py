"""Create the GitHub and Gitee releases and upload the archives.

Run from the project root:  python tools/release.py

The tokens are not stored here - they are taken from the git credential
helper, the same place `git push` gets them from, so nothing secret ends
up in the repository.

  dist/DirectoryFile.exe            the program itself
  dist/FilePilot-exe-win-x64.zip   the program, its licence and the readme
  dist/DirectoryFile-src-vX.Y.Z.zip the whole source tree
"""
import hashlib
import json
import mimetypes
import os
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid

sys.stdout.reconfigure(encoding="utf-8")

_here = os.path.abspath(__file__)
_tools = os.path.dirname(_here)
ROOT = os.path.dirname(_tools)
DIST = os.path.join(ROOT, "dist")
REPO = "wxgoo/directoryfile"


def version():
    cargo = os.path.join(ROOT, "Cargo.toml")
    with open(cargo, encoding="utf-8") as f:
        text = f.read()
    marker = 'version = "'
    start = text.index(marker) + len(marker)
    return text[start:text.index('"', start)]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def token(host):
    """Ask the git credential helper for the stored token."""
    ask = f"protocol=https\nhost={host}\n\n"
    out = subprocess.run(
        ["git", "credential", "fill"],
        input=ask,
        capture_output=True,
        text=True,
        cwd=ROOT,
    ).stdout
    for line in out.splitlines():
        if line.startswith("password="):
            return line[len("password="):].strip()
    raise SystemExit(f"no credential for {host}")


def request(url, data=None, headers=None, method=None):
    req = urllib.request.Request(url, data=data, headers=headers or {}, method=method)
    try:
        with urllib.request.urlopen(req, timeout=180) as r:
            body = r.read()
            return r.status, body
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def github():
    tag = "v" + version()
    api = "https://api.github.com/repos/" + REPO
    tok = token("github.com")
    auth = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}

    exe = os.path.join(DIST, "DirectoryFile.exe")
    assets = [
        os.path.join(DIST, "FilePilot-exe-win-x64.zip"),
        exe,
        os.path.join(DIST, f"DirectoryFile-src-{tag}.zip"),
    ]
    for a in assets:
        if not os.path.isfile(a):
            raise SystemExit("missing " + a)

    body = release_body(tag, exe)

    status, raw = request(f"{api}/releases/tags/{tag}", headers=auth)
    if status == 200:
        print("github: release exists, updating")
        info = json.loads(raw)
        status, raw = request(
            f"{api}/releases/{info['id']}",
            data=json.dumps({"tag_name": tag, "name": tag, "body": body}).encode(),
            headers={**auth, "Content-Type": "application/json"},
            method="PATCH",
        )
        if status != 200:
            raise SystemExit(f"github update failed {status} {raw[:400]!r}")
        release_id = json.loads(raw)["id"]
        upload_url = (
            f"https://uploads.github.com/repos/{REPO}/releases/{release_id}/assets"
        )
    elif status == 404:
        print("github: creating release")
        status, raw = request(
            f"{api}/releases",
            data=json.dumps(
                {
                    "tag_name": tag,
                    "target_commitish": "main",
                    "name": tag,
                    "body": body,
                    "draft": False,
                    "prerelease": False,
                }
            ).encode(),
            headers={**auth, "Content-Type": "application/json"},
            method="POST",
        )
        if status not in (200, 201):
            raise SystemExit(f"github create failed {status} {raw[:400]!r}")
        info = json.loads(raw)
        release_id = info["id"]
        upload_url = info["upload_url"].split("{")[0]
    else:
        raise SystemExit(f"github lookup failed {status} {raw[:400]!r}")

    # Drop assets that are already there so a re-run does not clash.
    status, raw = request(f"{api}/releases/{release_id}/assets", headers=auth)
    if status == 200:
        for old in json.loads(raw):
            request(
                f"{api}/releases/assets/{old['id']}", headers=auth, method="DELETE"
            )
            print(f"github: removed stale asset {old['name']}")

    for a in assets:
        name = os.path.basename(a)
        with open(a, "rb") as f:
            data = f.read()
        ctype = mimetypes.guess_type(name)[0] or "application/octet-stream"
        status, raw = request(
            f"{upload_url}?name={urllib.parse.quote(name)}",
            data=data,
            headers={
                **auth,
                "Content-Type": ctype,
                "Content-Length": str(len(data)),
                "X-GitHub-Api-Version": "2022-11-28",
            },
            method="POST",
        )
        if status not in (200, 201):
            raise SystemExit(f"github upload {name} failed {status} {raw[:400]!r}")
        print(f"github: uploaded {name} ({len(data)} bytes)")


def gitee():
    tag = "v" + version()
    api = "https://gitee.com/api/v5/repos/" + REPO
    tok = token("gitee.com")

    exe = os.path.join(DIST, "DirectoryFile.exe")
    assets = [
        os.path.join(DIST, "FilePilot-exe-win-x64.zip"),
        exe,
        os.path.join(DIST, f"DirectoryFile-src-{tag}.zip"),
    ]
    body = release_body(tag, exe)

    query = urllib.parse.urlencode({"access_token": tok})
    status, raw = request(
        f"{api}/releases?{query}&per_page=100",
    )
    if status != 200:
        print(f"gitee: cannot list releases ({status}), skipping")
        return
    existing = None
    for r in json.loads(raw):
        if r.get("tag_name") == tag:
            existing = r
            break
    if existing:
        print("gitee: release exists, updating")
        status, raw = request(
            f"{api}/releases/{existing['id']}?{query}",
            data=json.dumps({"name": tag, "body": body, "prerelease": False}).encode(),
            headers={"Content-Type": "application/json"},
            method="PATCH",
        )
        if status != 200:
            raise SystemExit(f"gitee update failed {status} {raw[:400]!r}")
        release_id = json.loads(raw)["id"]
    else:
        print("gitee: creating release")
        status, raw = request(
            f"{api}/releases?{query}",
            data=json.dumps(
                {
                    "tag_name": tag,
                    "target_commitish": "main",
                    "name": tag,
                    "body": body,
                    "prerelease": False,
                }
            ).encode(),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        if status not in (200, 201):
            raise SystemExit(f"gitee create failed {status} {raw[:400]!r}")
        release_id = json.loads(raw)["id"]

    for a in assets:
        name = os.path.basename(a)
        boundary = uuid.uuid4().hex
        with open(a, "rb") as f:
            data = f.read()
        ctype = mimetypes.guess_type(name)[0] or "application/octet-stream"
        head = (
            f"--{boundary}\r\n"
            f'Content-Disposition: form-data; name="file"; filename="{name}"\r\n'
            f"Content-Type: {ctype}\r\n\r\n"
        ).encode()
        tail = f"\r\n--{boundary}--\r\n".encode()
        payload = head + data + tail
        status, raw = request(
            f"{api}/releases/{release_id}/attach_files?{query}",
            data=payload,
            headers={
                "Content-Type": f"multipart/form-data; boundary={boundary}",
                "Content-Length": str(len(payload)),
            },
            method="POST",
        )
        if status not in (200, 201):
            raise SystemExit(f"gitee upload {name} failed {status} {raw[:400]!r}")
        print(f"gitee: uploaded {name} ({len(data)} bytes)")


def release_body(tag, exe):
    return f"""{tag}

左右窗格分别记忆最后打开的目录

## 功能
- 左窗格和右窗格各自保存最后停留的文件夹，下次启动分别恢复；在其中一个
  窗格导航不再覆盖另一个窗格的位置，像两个独立的资源管理器窗口。
- 会话文件改为 `%APPDATA%\\DirectoryFile\\last_dir_left.txt` 与
  `last_dir_right.txt`；某个目录被删除或盘符消失时，只有对应窗格退回
  「下载」目录，另一个窗格不受影响。
- 从 v0.1.23 及更早版本升级时仍会读取原来的 `last_dir.txt`，两个窗格先
  一起停在上次位置；各自移动到新目录后写入独立文件，无需手工迁移。
- 命令行传入的文件夹仍然同时打开两个窗格；截图/文档模式不改写会话文件。
- 应用内帮助、README 与测试数同步更新。

## 验证
- 279 项测试（277 项默认运行，2 项联网实测以 --ignored 标记）：
  新增左右窗格分别恢复、单个窗格目录失效不影响另一个、命令行目录同时
  打开两个窗格、两窗格写入独立会话文件、旧单文件迁移等测试。
- 用临时 APPDATA 做端到端截图验证：左窗格恢复 LeftFolder、右窗格恢复
  RightFolder，互不覆盖（`shots/panes-separate-dirs.png`）。

EXE SHA256: {sha256(exe)}
"""


if __name__ == "__main__":
    print("version", version())
    github()
    gitee()
    print("done")
