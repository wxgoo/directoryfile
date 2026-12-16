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

去掉「设置为默认资源管理器」；右键菜单新增「以管理员身份运行」与 cmd / PowerShell 终端

## 移除：设置为默认资源管理器
- 旧功能在 HKCU\\Software\\Classes 下写入 Directory / Directory\\Background /
  Drive 的 open 动词。这些按用户的覆盖项遮蔽了系统资源管理器自己的 open
  处理，导致打开每个文件夹都新开窗口；点「恢复 Windows 资源管理器」也仍会
  这样，因为它只是把 Explorer 命令写回了同一批 HKCU 键，覆盖依旧存在。
- 已彻底删除该功能：工具菜单入口、两个 Action、--set-default /
  --restore-default 命令行参数（再传入会提示已移除）、src/defaults.rs
  模块，以及帮助和 README 里的相关章节。
- 新增 src/explorer_cleanup.rs：每次启动时清理旧版留下的残留——三个 open
  动词键、This PC 的 open 命令、以及 shell 键上值为 "open" 的默认值。
  只删除仍然带着旧版写入内容的键（Explorer 自身的命令，或指向
  DirectoryFile.exe 的命令），绝不写入任何注册表值；同一键下其他软件的
  动词（如 Trae CN、ZCode）原样保留。清理后会通知 Shell 刷新。

## 右键菜单
- 新增「打开终端」子菜单：命令提示符 (cmd) 与 PowerShell，各含普通和
  「以管理员身份」两个入口。普通方式用 open 动词启动，管理员方式走 runas
  动词并弹出 UAC 提示。PowerShell 使用 -NoExit 与 Set-Location -LiteralPath
  （单引号转义、方括号不当作通配符）；路径先去掉 \\\\?\\ 前缀。
- 可执行文件（exe / com / bat / cmd / msi）单选时，右键菜单新增
  「以管理员身份运行」（ShellExecuteW 的 runas 动词）。
- 命令面板同步加入这四条终端命令与「以管理员身份运行」。

测试 256 项全部通过。

EXE SHA256: {sha256(exe)}
"""


if __name__ == "__main__":
    print("version", version())
    github()
    gitee()
    print("done")
