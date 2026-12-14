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

修好 Shift+Delete，并堵住「任何组合键都能永久删除」的漏洞

- 根因在 Shift 状态的取法。旧代码读 GetKeyState(VK_SHIFT) & 0x0001，
  那个低位是「粘滞位」：Shift 按过一次就永远是 1，而且换成按 Ctrl 或 Alt
  它也不变。本机实测——按住 Shift sync=0xFF81，松开 sync=0x0001（残留），
  按住 Ctrl 时 SHIFT 仍读 0x0001。于是 Shift 一旦按过，之后每一个 Delete
  （普通 Del、Ctrl+Del、Alt+Del）都被认成 Shift+Del，直接永久删除、
  连回收站都不进。
- 现在只读高位 0x8000。这正是 winit 自己用来拼修饰键状态的位
  （winit-0.30.13 platform_impl/windows/keyboard_layout.rs 的 key_pressed）。
- GetKeyState 是「按线程」的：只反映本线程最后处理的那条输入消息。实测应用
  线程一度读到 shift=0x0000，而系统全局其实是 0xFF80——Shift 的按下消息
  还没被取出来。因此再叠加 GetAsyncKeyState 的高位：那是全局物理状态，
  不受消息队列时序影响，且实测在松开的瞬间就归 0，绝不残留。
- 三路合并判定——按键事件自带的修饰键标志、egui 实时状态、Windows 物理状态，
  任一为真即算 Shift 按住；而 Ctrl 与 Alt 一票否决，只有光秃秃的 Shift
  才允许永久删除。
- 复核 ops 层无需改动：永久删除走 SHFileOperationW 且不带 FOF_ALLOWUNDO
  （正是这个标志决定进不进回收站），进回收站才带；返回值与
  fAnyOperationsAborted 都检查，被拒绝的文件回落到 fs::remove_file 并计入
  失败数，不会被 let _ = 静默吞掉。

测试 253 项全部通过。

EXE SHA256: {sha256(exe)}
"""


if __name__ == "__main__":
    print("version", version())
    github()
    gitee()
    print("done")
