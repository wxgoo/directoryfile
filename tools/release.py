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

菜单栏「自动更新」：一键连接 GitHub / Gitee，下载校验后替换旧版本

## 功能
- 菜单栏右侧新增「⟳ 自动更新」按钮（帮助菜单「检查更新…」与命令面板
  「检查更新」同样可用）。点击后后台线程同时查询 GitHub 与 Gitee 的最新
  Release，取版本号较高的一份（相同则优先 Gitee）；已是最新版本时提示
  「已是最新版本 vX（来源：…）」。
- 发现新版本后弹出「自动更新」对话框：显示版本号、来源与更新说明，给出
  下载进度与取消按钮；下载的是 Release 附件中的 DirectoryFile.exe，
  通过系统自带的 WinHTTP（遵循系统代理与证书库，自动跟随重定向）流式
  写入临时目录，完成后按发布说明中的「EXE SHA256」校验。
- 替换旧版本：新增隐藏助手模式 `--apply-update <job.json> <result.json>`。
  窗口启动助手（程序所在目录不可写时改用 runas 并弹出 UAC）后退出；助手
  等待旧进程结束，将旧程序改名为 DirectoryFile.exe.old，复制已校验的新
  版本到原位并启动，随后退出。下次启动自动清理 .old（旧进程尚未退出时
  后台重试）。失败时助手弹出错误提示并写回结果文件。
- 新增 http.rs（WinHTTP 最小客户端）与 update.rs（版本解析、双源查询、
  SHA-256、下载、替换与助手）；elevate.rs 增加不等待结束的 runas 启动。
- 对话框支持取消、失败重试；命令行帮助与 README 同步更新。

## 验证
- 274 项测试（272 项默认运行，2 项联网实测以 --ignored 标记）：
  新增版本号比较、SHA-256 标准向量、GitHub/Gitee 发布 JSON 解析与选新、
  本地回环服务器上的重定向下载、替换文件与保留 .old、--apply-update
  任务文件执行等测试。
- 联网实测：WinHTTP 访问 GitHub 与 Gitee API 均成功；从 Gitee 下载
  DirectoryFile.exe 并核对 SHA-256 通过。
- 用真实运行中的 exe 实测 --apply-update：等待父进程约 3 秒退出后完成
  自身替换，.old 保留旧版本，结果 JSON 为 ok。
- 新版对话框经截图核对排版与中英文文案。

EXE SHA256: {sha256(exe)}
"""


if __name__ == "__main__":
    print("version", version())
    github()
    gitee()
    print("done")
