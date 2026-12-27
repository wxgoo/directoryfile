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
    """Ask the git credential helper for the stored token.

    Environment variables GH_TOKEN / GITEE_TOKEN take precedence, which helps
    when the Windows credential manager prompts are disabled in this shell.
    """
    env_key = "GH_TOKEN" if host == "github.com" else "GITEE_TOKEN"
    env_tok = os.environ.get(env_key, "").strip()
    if env_tok:
        return env_tok
    # Windows Credential Manager stores the entry under whichever username was
    # used when the token was first saved (wxgoo, x-access-token, oauth2...).
    # Try each candidate with GUI prompts disabled so a missing entry fails
    # fast instead of hanging on GCM's interactive window.
    users = ["wxgoo", "x-access-token"] if host == "github.com" else ["wxgoo", "oauth2"]
    env = {**os.environ, "GCM_INTERACTIVE": "never"}
    for user in users:
        ask = f"protocol=https\nhost={host}\nusername={user}\n\n"
        try:
            out = subprocess.run(
                ["git", "credential", "fill"],
                input=ask,
                capture_output=True,
                text=True,
                cwd=ROOT,
                env=env,
                timeout=15,
            ).stdout
        except subprocess.TimeoutExpired:
            continue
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


def _uploads_real_ip():
    """Resolve uploads.github.com to its real IP via DoH, bypassing local hosts.

    Falls back to a known-good IP if DoH is unreachable. Never trusts the
    system resolver here, because FastGithub may map the host to 127.0.0.1.
    """
    fallback = "20.205.243.161"
    try:
        req = urllib.request.Request(
            "https://dns.alidns.com/resolve?name=uploads.github.com&type=A",
            headers={"User-Agent": "Mozilla/5.0"},
        )
        with urllib.request.urlopen(req, timeout=15) as r:
            data = json.loads(r.read())
        answers = data.get("Answer") or data.get("answers") or []
        for ans in answers:
            ip = ans.get("data", "")
            if ip and ip[0].isdigit():
                return ip
    except Exception:
        pass
    return fallback


def _curl_upload(path, name, ctype, url, tok, ip):
    """Upload one asset with curl, pinning uploads.github.com to its real IP."""
    cmd = [
        "curl", "-sS", "--noproxy", "*", "--ssl-no-revoke",
        "--resolve", f"uploads.github.com:443:{ip}",
        "--retry", "4", "--retry-all-errors", "--retry-delay", "3",
        "--max-time", "500",
        "-w", "\nHTTP %{http_code}",
        "-H", f"Authorization: Bearer {tok}",
        "-H", f"Content-Type: {ctype}",
        "-H", "X-GitHub-Api-Version: 2022-11-28",
        "--data-binary", f"@{path}",
        url,
    ]
    out = subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT)
    body = (out.stdout or "") + (out.stderr or "")
    if "HTTP 201" not in body and "HTTP 200" not in body:
        raise SystemExit(f"github upload {name} failed: {body[-500:]!r}")


WINDOWS_ASSETS = ("DirectoryFile.exe", "FilePilot-exe-win-x64.zip")
EXTRA_EXT = (".deb", ".rpm", ".tar.gz", ".dmg", ".spec", ".desktop")

# Direct download links embedded in the release notes, so every platform
# package is reachable even when the website's Assets panel fails to load.
PLATFORM_DOWNLOADS = (
    ("Windows 可执行程序", "DirectoryFile.exe"),
    ("Windows 完整包（含手册）", "FilePilot-exe-win-x64.zip"),
    ("Linux x86_64（海光 / 兆芯）DEB", "directoryfile_{ver}_amd64.deb"),
    ("Linux x86_64 tar.gz", "DirectoryFile-v{ver}-linux-x86_64.tar.gz"),
    ("Linux aarch64（鲲鹏 / 飞腾）", "DirectoryFile-v{ver}-linux-aarch64.tar.gz"),
    ("Linux RPM spec", "directoryfile-{ver}-rpm.spec"),
    ("Linux desktop 文件", "directoryfile-{ver}.desktop"),
    ("macOS arm64 DMG", "DirectoryFile-v{ver}-macos-arm64.dmg"),
    ("macOS arm64 tar.gz", "DirectoryFile-v{ver}-macos-arm64.tar.gz"),
    ("macOS x86_64 DMG", "DirectoryFile-v{ver}-macos-x86_64.dmg"),
    ("macOS x86_64 tar.gz", "DirectoryFile-v{ver}-macos-x86_64.tar.gz"),
    ("跨平台源码包", "DirectoryFile-src-v{ver}.zip"),
)


def download_links_section(tag, host):
    base = f"https://{'github.com' if host == 'github.com' else 'gitee.com'}/{REPO}/releases/download/{tag}"
    lines = ["## 各平台直链下载", "", "| 平台 / 用途 | 文件 | 下载 |", "|---|---|---|"]
    ver = tag.lstrip("v")
    for label, template in PLATFORM_DOWNLOADS:
        name = template.format(ver=ver)
        lines.append(f"| {label} | `{name}` | [下载]({base}/{name}) |")
    return "\n".join(lines)


def collect_assets(tag, only_extra=False):
    """Return every release artefact present in dist/, platform-independent.

    Windows files keep their historical names for the in-app updater; Linux and
    macOS packages produced by .github/workflows/release.yml are picked up
    automatically so a release never silently misses a platform.
    """
    names = []
    if not only_extra:
        names.extend(WINDOWS_ASSETS)
        names.append(f"DirectoryFile-src-{tag}.zip")
    for fn in sorted(os.listdir(DIST)):
        full = os.path.join(DIST, fn)
        if not os.path.isfile(full):
            continue
        if only_extra:
            if fn in WINDOWS_ASSETS or fn == f"DirectoryFile-src-{tag}.zip":
                continue
            if fn.endswith(EXTRA_EXT):
                names.append(fn)
        elif fn.endswith(EXTRA_EXT):
            names.append(fn)
    return [os.path.join(DIST, n) for n in dict.fromkeys(names)]


def github():
    tag = "v" + version()
    api = "https://api.github.com/repos/" + REPO
    tok = token("github.com")
    auth = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}

    exe = os.path.join(DIST, "DirectoryFile.exe")
    assets = collect_assets(tag)
    for a in assets:
        if not os.path.isfile(a):
            raise SystemExit("missing " + a)

    body = release_body(tag, exe, "github.com")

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

    # Some machines run FastGithub/hosts that redirect uploads.github.com to
    # 127.0.0.1 and 301 it to github.com, which makes urllib uploads fail with
    # 404/502. Resolve the real IP over DoH and pin it with curl --resolve,
    # bypassing both the local hosts entry and the HTTP proxy for this host.
    ip = _uploads_real_ip()
    for a in assets:
        name = os.path.basename(a)
        ctype = mimetypes.guess_type(name)[0] or "application/octet-stream"
        dest = f"{upload_url}?name={urllib.parse.quote(name)}"
        _curl_upload(a, name, ctype, dest, tok, ip)
        print(f"github: uploaded {name} ({os.path.getsize(a)} bytes)")


def gitee():
    tag = "v" + version()
    api = "https://gitee.com/api/v5/repos/" + REPO
    tok = token("gitee.com")

    exe = os.path.join(DIST, "DirectoryFile.exe")
    assets = collect_assets(tag, only_extra="--extra-only" in sys.argv)
    body = release_body(tag, exe, "gitee.com")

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
            data=json.dumps({"tag_name": tag, "name": tag, "body": body, "prerelease": False}).encode(),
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


def release_body(tag, exe, host="github.com"):
    """Build the release notes, always with an up-to-date EXE SHA256 line.

    The human-readable notes are read from ``dist/RELEASE_NOTES.md`` when
    present; otherwise a generic note for this version is generated. The
    SHA-256 of ``dist/DirectoryFile.exe`` is authoritative and any stale
    ``EXE SHA256:`` line in the notes is replaced, so the in-app updater can
    never verify a new executable against the previous release's digest.
    A direct-download table is appended so every platform package is reachable
    even if the website's Assets panel fails to render.
    """
    notes_path = os.path.join(DIST, "RELEASE_NOTES.md")
    if os.path.isfile(notes_path):
        with open(notes_path, encoding="utf-8") as f:
            notes = f.read().strip()
    else:
        notes = f"{tag}\n\n发布版本 {tag}，详见仓库提交记录。"
    lines = [
        line
        for line in notes.splitlines()
        if not line.strip().lower().startswith("exe sha256:")
    ]
    return (
        "\n".join(lines).rstrip()
        + f"\n\n{download_links_section(tag, host)}\n\nEXE SHA256: {sha256(exe)}\n"
    )


if __name__ == "__main__":
    print("version", version())
    only = set(sys.argv[1:])
    if "--github-only" in only:
        github()
    elif "--gitee-only" in only:
        gitee()
    else:
        github()
        gitee()
    print("done")
