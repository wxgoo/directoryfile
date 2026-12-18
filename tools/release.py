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

复制/移动/覆盖被“拒绝访问”时，提示并以管理员身份重试（UAC）

## 问题
复制或移动文件到需要管理员权限的位置（例如 C:\\Program Files\\pcmgr-console）
时失败，只提示“完成 0 个，1 个失败（pcmgr_console.exe: 拒绝访问。 (os error 5)）”，
没有资源管理器那样的提权入口。

## 实现
- ops.rs：把一次复制 / 移动抽成 run_transfer，复制、移动、跨盘移动、覆盖替换、
  冲突重命名都走它；错误保留 io::Error 类型，识别拒绝访问（PermissionDenied
  或 os error 5）的条目，只把失败且需要提权的项通过 JobEvent::NeedsAdmin
  汇报给界面；覆盖时删除旧目标的错误不再被忽略。
- 新增 elevate.rs：主程序新增隐藏参数 --elevated-copy <job> <result>，以
  runas 动词（UAC）启动自身的管理员进程；任务写成 JSON（items / dest /
  moving / policy），管理员进程执行同一份 run_transfer，把 ok / failed /
  cancelled 写回结果文件。父进程等待子进程结束，用户取消 UAC（错误 1223）
  或失败都如实提示，临时文件用完即删；该模式不建窗口、不做单实例检查。
- app.rs：复制 / 移动作业结束后，若有被拒绝访问的条目且当前进程不是管理员，
  弹出“需要管理员权限”对话框，列出失败项与错误；点“以管理员身份重试”后由
  后台线程发起提权，完成后刷新两个窗格并提示结果。已经在管理员权限下仍失败
  时保持原提示，不反复弹 UAC。
- 粘贴（含剪切）、复制到/移动到另一窗格、拖放、冲突覆盖全部走同一条链路。

## 验证
- 262 项测试全部通过（新增 3 项：命令行参数引用与转义、os error 5 识别、
  隐藏助手模式用真实任务文件完成复制并写回结果）。
- 隐藏助手模式用真实进程实测：复制成功，结果 JSON 正确。
- 新版“需要管理员权限”对话框经截图核对排版与中英文文案。
- 注：UAC 弹窗无法自动化点击，请手工验证一次：复制 pcmgr_console.exe 到
  C:\\Program Files\\pcmgr-console，弹出提示后点“以管理员身份重试”，
  在 UAC 中选“是”，完成后文件应就位。

EXE SHA256: {sha256(exe)}
"""


if __name__ == "__main__":
    print("version", version())
    github()
    gitee()
    print("done")
