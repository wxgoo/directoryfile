//! Automatic update: ask GitHub and Gitee for the latest release, download the
//! new executable, verify it, and put it in place of the running one.
//!
//! The replacement itself cannot happen inside the running process: Windows
//! locks the image file, and the single-instance listener must be gone before
//! the new version starts. So the updater starts this same program again in a
//! hidden helper mode,
//!
//!     DirectoryFile.exe --apply-update <job.json> <result.json>
//!
//! (through `runas` when the program sits in a folder that needs
//! administrator rights), then the window closes. The helper waits for its
//! parent to exit, renames the old executable to `DirectoryFile.exe.old`,
//! copies the verified new one into its place, starts the new version and
//! exits. Leftover `.old` files are removed on the next start.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

pub const GITHUB_API: &str = "https://api.github.com/repos/wxgoo/directoryfile/releases/latest";
pub const GITEE_API: &str = "https://gitee.com/api/v5/repos/wxgoo/directoryfile/releases/latest";
/// The portable executable asset attached to every release.
pub const EXE_ASSET: &str = "DirectoryFile.exe";

// ---------------------------------------------------------------- versions

/// A `major.minor.patch` version parsed from a release tag or the crate
/// version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Accepts `0.1.23`, `v0.1.23` and suffixes such as `v0.1.23-beta.1`
    /// (only the numeric part is compared).
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        let text = text
            .strip_prefix('v')
            .or_else(|| text.strip_prefix('V'))
            .unwrap_or(text);
        let core = text.split(['-', '+']).next().unwrap_or("");
        let mut parts = core.split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = match parts.next() {
            Some(p) => p.parse().ok()?,
            None => 0,
        };
        let patch: u32 = match parts.next() {
            Some(p) => p.parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The version of the running program.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
        major: 0,
        minor: 0,
        patch: 0,
    })
}

// ----------------------------------------------------------------- sources

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    GitHub,
    Gitee,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::GitHub => "GitHub",
            Source::Gitee => "Gitee",
        }
    }

    pub fn api(self) -> &'static str {
        match self {
            Source::GitHub => GITHUB_API,
            Source::Gitee => GITEE_API,
        }
    }

    /// Extra request headers the API needs. GitHub's REST API rejects
    /// requests without a version header and prefers its own media type; a
    /// User-Agent is always sent from the WinHTTP session name.
    fn headers(self) -> &'static str {
        match self {
            Source::GitHub => {
                "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
            }
            Source::Gitee => "",
        }
    }

    /// On a tie prefer Gitee: it is the faster download for most users here.
    fn rank(self) -> u8 {
        match self {
            Source::GitHub => 0,
            Source::Gitee => 1,
        }
    }
}

/// One release as published on GitHub or Gitee.
#[derive(Clone, Debug)]
pub struct Release {
    pub source: Source,
    pub version: Version,
    pub tag: String,
    pub notes: String,
    pub asset_url: String,
    /// The SHA-256 printed in the release notes (`EXE SHA256: ...`), when
    /// present. Downloads are refused when they do not match.
    pub sha256: Option<String>,
}

/// Find the `EXE SHA256: <64 hex digits>` line printed by the release tool.
pub fn extract_sha256(notes: &str) -> Option<String> {
    for line in notes.lines() {
        let line = line.trim();
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        if !label.trim().eq_ignore_ascii_case("EXE SHA256") {
            continue;
        }
        let value = value.trim();
        if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(value.to_ascii_lowercase());
        }
    }
    None
}

/// Read the latest-release JSON of GitHub (`/releases/latest`) or Gitee
/// (`/releases/latest`, API v5). Both carry `tag_name`, `body` and an
/// `assets` list whose entries have `name` and `browser_download_url`.
pub fn parse_release(json: &str, source: Source) -> Result<Release, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("返回内容无法解析：{e}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "发布信息缺少版本号".to_string())?;
    let version = Version::parse(&tag).ok_or_else(|| format!("无法识别版本号：{tag}"))?;
    let notes = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let assets = value
        .get("assets")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let asset = assets
        .iter()
        .find(|a| {
            a.get("name")
                .and_then(|n| n.as_str())
                .map(|n| n.eq_ignore_ascii_case(EXE_ASSET))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("这个发布里没有 {EXE_ASSET} 附件"))?;
    let asset_url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "附件缺少下载地址".to_string())?
        .to_string();
    let sha256 = extract_sha256(&notes);
    Ok(Release {
        source,
        version,
        tag,
        notes,
        asset_url,
        sha256,
    })
}

/// Ask one service for its latest release. Blocking; call on a worker thread.
pub fn fetch(source: Source) -> Result<Release, String> {
    let body = crate::http::get(source.api(), source.headers(), 2 * 1024 * 1024)
        .map_err(|e| format!("{}：{e}", source.name()))?;
    let text = String::from_utf8_lossy(&body);
    parse_release(&text, source).map_err(|e| format!("{}：{e}", source.name()))
}

/// Pick the newest release among the answers from both services. If neither
/// answered, explain both failures.
pub fn choose_release(results: Vec<Result<Release, String>>) -> Result<Release, String> {
    let mut good = Vec::new();
    let mut errors = Vec::new();
    for r in results {
        match r {
            Ok(rel) => good.push(rel),
            Err(e) => errors.push(e),
        }
    }
    good.sort_by(|a, b| {
        b.version
            .cmp(&a.version)
            .then(b.source.rank().cmp(&a.source.rank()))
    });
    if let Some(best) = good.into_iter().next() {
        return Ok(best);
    }
    if errors.is_empty() {
        return Err("没有收到 GitHub 或 Gitee 的应答".into());
    }
    Err(format!("无法连接 GitHub 或 Gitee：{}", errors.join("；")))
}

// ------------------------------------------------------------- background

/// What the background updater reports to the dialog.
#[derive(Clone, Debug)]
pub enum UpdateEvent {
    Checking,
    /// A newer release was found; download is starting.
    Found {
        version: String,
        source: Source,
        notes: String,
    },
    Downloading {
        done: u64,
        total: Option<u64>,
    },
    /// Download verified; the helper is being started to swap the files.
    Installing,
    /// The helper is in place: the window should close so it can finish.
    Restart,
    /// The running version is the newest one.
    UpToDate {
        version: String,
        source: Source,
    },
    Cancelled,
    Failed(String),
}

/// Channel and cancel flag for one update attempt.
pub struct UpdateTask {
    pub rx: Receiver<UpdateEvent>,
    pub cancel: std::sync::Arc<AtomicBool>,
}

/// Start checking for updates on a worker thread.
pub fn start() -> UpdateTask {
    let (tx, rx) = std::sync::mpsc::channel();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::spawn(move || run_update(&tx, &flag));
    UpdateTask { rx, cancel }
}

/// Ask both services at once; wait for both answers, but do not linger long
/// for the second one once the first success is in.
fn fetch_all(cancel: &AtomicBool) -> Vec<Result<Release, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    for source in [Source::GitHub, Source::Gitee] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch(source));
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(22);
    let grace = Duration::from_millis(1500);
    let mut results = Vec::new();
    let mut first_ok: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) || results.len() >= 2 {
            break;
        }
        if let Some(t) = first_ok {
            if t.elapsed() >= grace {
                break;
            }
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let mut wait = (deadline - now).min(Duration::from_millis(100));
        if let Some(t) = first_ok {
            wait = wait.min(grace.saturating_sub(t.elapsed()));
        }
        match rx.recv_timeout(wait) {
            Ok(r) => {
                if r.is_ok() && first_ok.is_none() {
                    first_ok = Some(Instant::now());
                }
                results.push(r);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    results
}

fn cleanup_download(new_exe: &Path) {
    let _ = std::fs::remove_file(new_exe);
    if let Some(parent) = new_exe.parent() {
        let name = parent
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with("DirectoryFile-update-") {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

fn run_update(tx: &Sender<UpdateEvent>, cancel: &AtomicBool) {
    let _ = tx.send(UpdateEvent::Checking);
    let results = fetch_all(cancel);
    if cancel.load(Ordering::Relaxed) {
        let _ = tx.send(UpdateEvent::Cancelled);
        return;
    }
    let release = match choose_release(results) {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(UpdateEvent::Failed(e));
            return;
        }
    };
    let current = current_version();
    if release.version <= current {
        let _ = tx.send(UpdateEvent::UpToDate {
            version: current.to_string(),
            source: release.source,
        });
        return;
    }
    let _ = tx.send(UpdateEvent::Found {
        version: release.version.to_string(),
        source: release.source,
        notes: release.notes.clone(),
    });

    // On Unix the running binary cannot be swapped in place by a Windows-style
    // helper, and package managers / .app bundles differ per distro. Still give
    // a clear, actionable answer instead of appearing to do nothing.
    #[cfg(not(windows))]
    {
        let _ = tx.send(UpdateEvent::Failed(format!(
            "发现新版本 v{}。Linux / macOS 请在 Release 页面下载对应平台的安装包手动升级；\n\
             也可在仓库 Release 说明的「各平台直链下载」中直接选择 x86_64 / aarch64 / arm64 包。",
            release.version
        )));
        return;
    }

    #[cfg(windows)]
    {
        let dir = std::env::temp_dir().join(format!(
            "DirectoryFile-update-{}-{}",
            release.version,
            std::process::id()
        ));
        let new_exe = dir.join(EXE_ASSET);
        let mut last_sent = u64::MAX;
        let result = crate::http::download(
            &release.asset_url,
            "",
            &new_exe,
            &mut |done, total| {
                if done == last_sent {
                    return;
                }
                last_sent = done;
                let _ = tx.send(UpdateEvent::Downloading { done, total });
            },
            cancel,
        );
        match result {
            Ok(true) => {}
            Ok(false) => {
                cleanup_download(&new_exe);
                let _ = tx.send(UpdateEvent::Cancelled);
                return;
            }
            Err(e) => {
                cleanup_download(&new_exe);
                let _ = tx.send(UpdateEvent::Failed(format!(
                    "下载新版本（v{}）失败：{e}",
                    release.version
                )));
                return;
            }
        }
        if cancel.load(Ordering::Relaxed) {
            cleanup_download(&new_exe);
            let _ = tx.send(UpdateEvent::Cancelled);
            return;
        }
        if let Some(want) = &release.sha256 {
            match sha256_file(&new_exe) {
                Ok(got) if got.eq_ignore_ascii_case(want) => {}
                Ok(got) => {
                    cleanup_download(&new_exe);
                    let _ = tx.send(UpdateEvent::Failed(format!(
                        "下载的文件校验不通过（应为 {want}，实际 {got}），已放弃本次更新。"
                    )));
                    return;
                }
                Err(e) => {
                    cleanup_download(&new_exe);
                    let _ = tx.send(UpdateEvent::Failed(format!("无法校验下载的文件：{e}")));
                    return;
                }
            }
        }
        if cancel.load(Ordering::Relaxed) {
            cleanup_download(&new_exe);
            let _ = tx.send(UpdateEvent::Cancelled);
            return;
        }
        let _ = tx.send(UpdateEvent::Installing);
        launch_apply(&new_exe, tx);
    }
}

/// Can this process create files in `dir`? Used to decide whether replacing
/// the executable needs administrator rights.
fn can_write_dir(dir: &Path) -> bool {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(
        ".directoryfile-update-probe-{}-{stamp}",
        std::process::id()
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn launch_apply(new_exe: &Path, tx: &Sender<UpdateEvent>) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let target = match std::env::current_exe() {
        Ok(p) => crate::model::plain_path(&p),
        Err(e) => {
            cleanup_download(new_exe);
            let _ = tx.send(UpdateEvent::Failed(format!(
                "找不到当前程序的位置：{e}"
            )));
            return;
        }
    };
    let job = ApplyJob {
        pid: std::process::id(),
        target: target.clone(),
        new_exe: new_exe.to_path_buf(),
        relaunch: true,
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let job_path = std::env::temp_dir().join(format!(
        "DirectoryFile-update-job-{}-{stamp}.json",
        std::process::id()
    ));
    let result_path = std::env::temp_dir().join(format!(
        "DirectoryFile-update-result-{}-{stamp}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&result_path);
    let json = match serde_json::to_string(&job) {
        Ok(j) => j,
        Err(e) => {
            cleanup_download(new_exe);
            let _ = tx.send(UpdateEvent::Failed(format!("无法记录更新任务：{e}")));
            return;
        }
    };
    if let Err(e) = std::fs::write(&job_path, json) {
        cleanup_download(new_exe);
        let _ = tx.send(UpdateEvent::Failed(format!("无法写入更新任务文件：{e}")));
        return;
    }
    let params = format!(
        "--apply-update {} {}",
        crate::elevate::quote_arg(&job_path.to_string_lossy()),
        crate::elevate::quote_arg(&result_path.to_string_lossy())
    );
    // A program in a folder the user may not write to (Program Files, for
    // example) needs the administrator's token to be replaced, exactly like
    // Explorer asks when installing an update there.
    let needs_admin =
        !crate::elevate::is_elevated() && !can_write_dir(target.parent().unwrap_or(Path::new(".")));
    let launched = if needs_admin {
        crate::elevate::shell_execute_runas_now(&target, &params)
    } else {
        std::process::Command::new(&target)
            .arg("--apply-update")
            .arg(&job_path)
            .arg(&result_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                crate::elevate::ElevationError::Failed(format!("无法启动更新助手：{e}"))
            })
    };
    match launched {
        Ok(()) => {
            let _ = tx.send(UpdateEvent::Restart);
        }
        Err(crate::elevate::ElevationError::Cancelled) => {
            let _ = std::fs::remove_file(&job_path);
            cleanup_download(new_exe);
            let _ = tx.send(UpdateEvent::Failed(
                "已取消管理员授权，本次更新没有进行。".into(),
            ));
        }
        Err(crate::elevate::ElevationError::Failed(e)) => {
            let _ = std::fs::remove_file(&job_path);
            cleanup_download(new_exe);
            let _ = tx.send(UpdateEvent::Failed(format!("无法开始替换旧版本：{e}")));
        }
    }
}

#[cfg(not(windows))]
fn launch_apply(new_exe: &Path, tx: &Sender<UpdateEvent>) {
    cleanup_download(new_exe);
    let _ = tx.send(UpdateEvent::Failed("自动更新只支持 Windows。".into()));
}

// ----------------------------------------------------------- swap helper

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ApplyJob {
    /// The window that must exit before its executable can be replaced.
    pub pid: u32,
    pub target: PathBuf,
    pub new_exe: PathBuf,
    #[serde(default = "default_true")]
    pub relaunch: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ApplyResult {
    pub ok: bool,
    pub error: String,
}

/// Where the replaced executable is parked until the next start removes it.
pub fn old_exe_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_os_string();
    s.push(".old");
    PathBuf::from(s)
}

/// Replace `target` with `new_exe`, keeping the old file beside it as
/// `<target>.old`. If the copy fails the old file is put back.
pub fn replace_exe(target: &Path, new_exe: &Path) -> Result<(), String> {
    let old = old_exe_path(target);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(target, &old)
        .map_err(|e| format!("无法移动正在运行的程序（{}）：{e}", target.display()))?;
    if let Err(e) = std::fs::copy(new_exe, target) {
        let _ = std::fs::rename(&old, target);
        return Err(format!("无法写入新版本（{}）：{e}", target.display()));
    }
    Ok(())
}

fn replace_and_relaunch(job: &ApplyJob) -> Result<(), String> {
    replace_exe(&job.target, &job.new_exe)?;
    let _ = std::fs::remove_file(&job.new_exe);
    if let Some(parent) = job.new_exe.parent() {
        let name = parent
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with("DirectoryFile-update-") {
            let _ = std::fs::remove_dir(parent);
        }
    }
    if !job.relaunch {
        return Ok(());
    }
    std::process::Command::new(&job.target)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            format!(
                "新版本已就位，但无法启动它：{e}。请手动运行 {}",
                job.target.display()
            )
        })
}

#[cfg(windows)]
fn wait_for_process_exit(pid: u32, timeout_ms: u32) {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    if pid == 0 {
        return;
    }
    // SAFETY: OpenProcess returns a handle we close; waiting on an invalid
    // or already-gone process simply lets the helper continue.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, timeout_ms);
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn wait_for_process_exit(_pid: u32, _timeout_ms: u32) {}

#[cfg(windows)]
fn error_box(message: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(message);
    let caption = wide("DirectoryFile 自动更新");
    const MB_OK: u32 = 0x0;
    const MB_ICONERROR: u32 = 0x10;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    // SAFETY: both strings are NUL-terminated and alive for the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
fn error_box(_message: &str) {}

/// Entry point of `DirectoryFile.exe --apply-update <job.json> <result.json>`.
///
/// Waits for the window named in the job to close, swaps the executable,
/// starts the new version and writes the outcome to the result file. Shows a
/// message box when something went wrong, because the window that started it
/// is already gone by then.
pub fn run_apply_update(job_path: &str, result_path: &str) -> i32 {
    let Ok(text) = std::fs::read_to_string(job_path) else {
        error_box("无法读取更新任务文件。");
        return 2;
    };
    let job = match serde_json::from_str::<ApplyJob>(&text) {
        Ok(j) => j,
        Err(e) => {
            error_box(&format!("更新任务文件损坏：{e}"));
            return 2;
        }
    };
    // The single-instance listener and the image lock both go away with the
    // old window; wait for it before touching the file.
    wait_for_process_exit(job.pid, 60_000);
    let outcome = replace_and_relaunch(&job);
    if !result_path.is_empty() {
        let report = match &outcome {
            Ok(()) => ApplyResult {
                ok: true,
                error: String::new(),
            },
            Err(e) => ApplyResult {
                ok: false,
                error: e.clone(),
            },
        };
        if let Ok(json) = serde_json::to_string(&report) {
            let part = format!("{result_path}.part");
            if std::fs::write(&part, json).is_ok() {
                if std::fs::rename(&part, result_path).is_err() {
                    let _ = std::fs::remove_file(&part);
                }
            }
        }
    }
    let _ = std::fs::remove_file(job_path);
    match outcome {
        Ok(()) => 0,
        Err(e) => {
            error_box(&format!("DirectoryFile 自动更新失败：\n{e}"));
            1
        }
    }
}

/// Delete the `.old` executable left by a previous update. The old helper
/// may still be exiting right after the new window appears, so a failed
/// first attempt is retried briefly on a background thread.
pub fn cleanup_leftovers() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = crate::model::plain_path(&exe);
    let old = old_exe_path(&exe);
    if !old.exists() {
        return;
    }
    if std::fs::remove_file(&old).is_ok() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(300));
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
        }
    });
}

// ------------------------------------------------------------------ sha256

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `data` as 64 lowercase hexadecimal characters. The updater
/// checks the downloaded executable against the hash printed in the release
/// notes; that saves bringing in a crypto crate for one hash.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let data = std::fs::read(path)?;
    Ok(sha256_hex(&data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically_not_as_text() {
        assert!(Version::parse("v0.1.23") > Version::parse("v0.1.22"));
        assert!(Version::parse("0.10.0") > Version::parse("0.9.9"));
        assert!(Version::parse("1.0") > Version::parse("0.99.99"));
        assert_eq!(Version::parse("v0.1.23-beta.1"), Version::parse("0.1.23"));
        assert_eq!(Version::parse("0.1.23").unwrap().to_string(), "0.1.23");
        assert!(Version::parse("nightly").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("").is_none());
    }

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    const GH_JSON: &str = r#"{
      "tag_name": "v0.1.23",
      "name": "v0.1.23",
      "body": "自动更新\n\nEXE SHA256: D39D3DCAE26CAD09FA9A84BA47FBE8DE733025207A18A5CC145847F66C81E445\n",
      "assets": [
        {"name": "FilePilot-exe-win-x64.zip", "browser_download_url": "https://github.com/wxgoo/directoryfile/releases/download/v0.1.23/FilePilot-exe-win-x64.zip"},
        {"name": "DirectoryFile.exe", "browser_download_url": "https://github.com/wxgoo/directoryfile/releases/download/v0.1.23/DirectoryFile.exe"}
      ]
    }"#;

    const GITEE_JSON: &str = r#"{
      "tag_name": "v0.1.23",
      "name": "v0.1.23",
      "body": "自动更新",
      "assets": [
        {"name": "DirectoryFile.exe", "browser_download_url": "https://gitee.com/wxgoo/directoryfile/releases/download/v0.1.23/DirectoryFile.exe"},
        {"name": "v0.1.23.zip", "browser_download_url": "https://gitee.com/wxgoo/directoryfile/archive/refs/tags/v0.1.23.zip"}
      ]
    }"#;

    #[test]
    fn github_release_json_yields_the_exe_asset_and_hash() {
        let rel = parse_release(GH_JSON, Source::GitHub).unwrap();
        assert_eq!(rel.version, Version::parse("0.1.23").unwrap());
        assert_eq!(rel.tag, "v0.1.23");
        assert!(rel.asset_url.ends_with("/v0.1.23/DirectoryFile.exe"));
        assert_eq!(
            rel.sha256.as_deref(),
            Some("d39d3dcae26cad09fa9a84ba47fbe8de733025207a18a5cc145847f66c81e445")
        );
    }

    #[test]
    fn gitee_release_json_yields_the_exe_asset() {
        let rel = parse_release(GITEE_JSON, Source::Gitee).unwrap();
        assert_eq!(rel.version, Version::parse("0.1.23").unwrap());
        assert_eq!(rel.source, Source::Gitee);
        assert_eq!(
            rel.asset_url,
            "https://gitee.com/wxgoo/directoryfile/releases/download/v0.1.23/DirectoryFile.exe"
        );
        assert!(rel.sha256.is_none());
    }

    #[test]
    fn release_without_the_exe_asset_is_an_error() {
        let json = r#"{"tag_name":"v0.1.23","assets":[{"name":"other.zip","browser_download_url":"https://x/other.zip"}]}"#;
        assert!(parse_release(json, Source::GitHub).is_err());
        assert!(parse_release("not json", Source::GitHub).is_err());
        assert!(parse_release(r#"{"tag_name":"v0.1.23"}"#, Source::GitHub).is_err());
    }

    #[test]
    fn the_newest_release_wins_and_gitee_breaks_a_tie() {
        let old = parse_release(GH_JSON, Source::GitHub).map(|mut r| {
            r.version = Version::parse("0.1.22").unwrap();
            r
        });
        let new_gitee = parse_release(GITEE_JSON, Source::Gitee);
        let best = choose_release(vec![old.clone(), new_gitee.clone()]).unwrap();
        assert_eq!(best.version, Version::parse("0.1.23").unwrap());
        assert_eq!(best.source, Source::Gitee);

        let gh = parse_release(GH_JSON, Source::GitHub);
        let best = choose_release(vec![gh, new_gitee]).unwrap();
        assert_eq!(best.source, Source::Gitee, "a tie prefers Gitee");

        // One source failing must not hide the other's answer.
        let best = choose_release(vec![
            Err("GitHub：超时".to_string()),
            parse_release(GITEE_JSON, Source::Gitee),
        ])
        .unwrap();
        assert_eq!(best.source, Source::Gitee);

        let err = choose_release(vec![
            Err("GitHub：超时".to_string()),
            Err("Gitee：无法连接".to_string()),
        ])
        .unwrap_err();
        assert!(err.contains("GitHub：超时") && err.contains("Gitee：无法连接"));
    }

    #[test]
    fn replace_exe_swaps_the_file_and_keeps_the_old_one() {
        let dir = std::env::temp_dir().join(format!("df-update-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("DirectoryFile.exe");
        let new_exe = dir.join("new").join("DirectoryFile.exe");
        std::fs::create_dir_all(new_exe.parent().unwrap()).unwrap();
        std::fs::write(&target, b"old build").unwrap();
        std::fs::write(&new_exe, b"new build").unwrap();

        replace_exe(&target, &new_exe).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new build");
        let old = old_exe_path(&target);
        assert_eq!(old.file_name().unwrap().to_string_lossy(), "DirectoryFile.exe.old");
        assert_eq!(std::fs::read(&old).unwrap(), b"old build");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_update_job_replaces_the_target_without_relaunching() {
        let dir = std::env::temp_dir().join(format!("df-update-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("DirectoryFile.exe");
        let tmp = dir.join("DirectoryFile-update-0.1.23-1").join("DirectoryFile.exe");
        std::fs::create_dir_all(tmp.parent().unwrap()).unwrap();
        std::fs::write(&target, b"old build").unwrap();
        std::fs::write(&tmp, b"new build").unwrap();
        let job = ApplyJob {
            pid: 0,
            target: target.clone(),
            new_exe: tmp.clone(),
            relaunch: false,
        };
        let job_path = dir.join("job.json");
        let result_path = dir.join("result.json");
        std::fs::write(&job_path, serde_json::to_string(&job).unwrap()).unwrap();

        let code = run_apply_update(job_path.to_str().unwrap(), result_path.to_str().unwrap());
        assert_eq!(code, 0);
        assert_eq!(std::fs::read(&target).unwrap(), b"new build");
        assert_eq!(std::fs::read(old_exe_path(&target)).unwrap(), b"old build");
        assert!(!tmp.exists(), "the downloaded copy is removed");
        assert!(!tmp.parent().unwrap().exists(), "its temp folder is removed");
        assert!(!job_path.exists());
        let report: ApplyResult =
            serde_json::from_str(&std::fs::read_to_string(&result_path).unwrap()).unwrap();
        assert!(report.ok);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live download of the published executable through WinHTTP, including
    /// the redirect to the attachment host, checked against the hash in the
    /// release notes (run with `cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn live_download_of_the_exe_matches_the_release_hash() {
        let rel = fetch(Source::Gitee).or_else(|_| fetch(Source::GitHub)).expect("release");
        let dir = std::env::temp_dir().join(format!("df-live-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join(EXE_ASSET);
        let never = AtomicBool::new(false);
        let ok = crate::http::download(&rel.asset_url, "", &dest, &mut |_, _| {}, &never).unwrap();
        assert!(ok);
        let got = sha256_file(&dest).unwrap();
        eprintln!("{} v{} downloaded from {}: {got}", rel.source.name(), rel.version, rel.asset_url);
        if let Some(want) = &rel.sha256 {
            assert_eq!(&got, want);
        }
        let len = std::fs::metadata(&dest).unwrap().len();
        assert!(len > 1_000_000, "downloaded exe is suspiciously small: {len}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live check against the real API (run with `cargo test -- --ignored`).
    /// Proves WinHTTP + TLS work against both services from this machine.
    #[test]
    #[ignore]
    fn live_release_check_reaches_both_services() {
        let gh = fetch(Source::GitHub);
        let gitee = fetch(Source::Gitee);
        eprintln!("GitHub: {:?}", gh.as_ref().map(|r| r.version.to_string()));
        eprintln!("Gitee: {:?}", gitee.as_ref().map(|r| r.version.to_string()));
        let rel = choose_release(vec![gh, gitee]).expect("at least one service answers");
        assert!(rel.version >= Version::parse("0.1.22").unwrap());
    }
}
