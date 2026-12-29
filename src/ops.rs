//! File operations. They run on a worker thread and report progress through a
//! channel, so the window never freezes while a big copy is running.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum ConflictPolicy {
    Skip,
    Replace,
    Rename,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransferRequest {
    pub items: Vec<PathBuf>,
    pub dest: PathBuf,
    pub moving: bool,
    pub policy: ConflictPolicy,
}

pub struct TransferOutcome {
    pub ok: usize,
    pub failed: Vec<String>,
    pub denied: Vec<PathBuf>,
    pub cancelled: bool,
}

#[derive(Debug)]
pub enum JobEvent {
    Progress {
        done: usize,
        total: usize,
        current: String,
    },
    Done {
        ok: usize,
        failed: Vec<String>,
        cancelled: bool,
    },
    FolderSize(PathBuf, u64),
    NeedsAdmin(Vec<PathBuf>),
}

pub struct Job {
    pub label: String,
    pub rx: Receiver<JobEvent>,
    pub cancel: Arc<AtomicBool>,
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub finished: bool,
    pub ok: usize,
    pub failed: Vec<String>,
    pub cancelled: bool,
    pub sizes: Vec<(PathBuf, u64)>,
    pub needs_admin: Vec<PathBuf>,
}

impl Job {
    pub fn poll(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                JobEvent::Progress {
                    done,
                    total,
                    current,
                } => {
                    self.done = done;
                    self.total = total;
                    self.current = current;
                }
                JobEvent::Done {
                    ok,
                    failed,
                    cancelled,
                } => {
                    self.ok += ok;
                    self.failed = failed;
                    self.finished = true;
                    self.cancelled = cancelled;
                }
                JobEvent::FolderSize(path, size) => {
                    self.sizes.push((path, size));
                    self.done = self.done.saturating_add(1);
                }
                JobEvent::NeedsAdmin(items) => {
                    self.needs_admin = items;
                }
            }
        }
    }
}

fn unique_name(dir: &Path, name: &str) -> PathBuf {
    let base = Path::new(name);
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ext = base.extension().map(|s| s.to_string_lossy().to_string());
    for n in 2..10_000u32 {
        let candidate = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let p = dir.join(candidate);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem} (copy)"))
}

fn target_for(
    src: &Path,
    dest_dir: &Path,
    policy: ConflictPolicy,
) -> std::io::Result<Option<PathBuf>> {
    let Some(name) = src.file_name() else {
        return Ok(None);
    };
    let name = name.to_string_lossy().to_string();
    let direct = dest_dir.join(&name);
    if !direct.exists() {
        return Ok(Some(direct));
    }
    if src.is_dir() && dest_dir.starts_with(src) {
        return Ok(None);
    }
    match policy {
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::Replace => {
            if direct.is_dir() {
                fs::remove_dir_all(&direct)?;
            } else {
                fs::remove_file(&direct)?;
            }
            Ok(Some(direct))
        }
        ConflictPolicy::Rename => Ok(Some(unique_name(dest_dir, &name))),
    }
}

fn copy_tree(
    src: &Path,
    target: &Path,
    cancel: &AtomicBool,
    bytes: &AtomicU64,
) -> std::io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        fs::create_dir_all(target)?;
        let rd = fs::read_dir(src)?;
        for item in rd {
            let item = item?;
            let child_target = target.join(item.file_name());
            copy_tree(&item.path(), &child_target, cancel, bytes)?;
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
        }
        Ok(())
    } else {
        fs::copy(src, target)?;
        bytes.fetch_add(meta.len(), Ordering::Relaxed);
        Ok(())
    }
}

fn move_one(
    src: &Path,
    target: &Path,
    cancel: &AtomicBool,
    bytes: &AtomicU64,
) -> std::io::Result<()> {
    if fs::rename(src, target).is_ok() {
        return Ok(());
    }
    copy_tree(src, target, cancel, bytes)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    if src.is_dir() {
        fs::remove_dir_all(src)
    } else {
        fs::remove_file(src)
    }
}

pub fn is_permission_denied(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(5)
}

fn spawn(label: String, work: impl FnOnce(&Sender<JobEvent>, &AtomicBool) + Send + 'static) -> Job {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_thread = cancel.clone();
    std::thread::spawn(move || {
        work(&tx, &cancel_thread);
    });
    Job {
        label,
        rx,
        cancel,
        done: 0,
        total: 0,
        current: String::new(),
        finished: false,
        ok: 0,
        failed: Vec::new(),
        cancelled: false,
        sizes: Vec::new(),
        needs_admin: Vec::new(),
    }
}

pub fn start_sizes(folders: Vec<PathBuf>) -> Job {
    let total = folders.len();
    spawn(crate::lang::measuring(total), move |tx, cancel| {
        for (i, folder) in folders.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(JobEvent::Done {
                    ok: i,
                    failed: Vec::new(),
                    cancelled: true,
                });
                return;
            }
            let _ = tx.send(JobEvent::Progress {
                done: i,
                total,
                current: format!("{}", folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            });
            let mut bytes = 0u64;
            model_folder_size(folder, cancel, &mut bytes);
            let _ = tx.send(JobEvent::FolderSize(folder.clone(), bytes));
        }
        let _ = tx.send(JobEvent::Done {
            ok: total,
            failed: Vec::new(),
            cancelled: false,
        });
    })
}

fn model_folder_size(dir: &Path, cancel: &AtomicBool, bytes: &mut u64) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for item in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(meta) = item.metadata() else { continue };
        if meta.is_dir() {
            model_folder_size(&item.path(), cancel, bytes);
        } else {
            *bytes += meta.len();
        }
    }
}

pub fn run_transfer(
    items: &[PathBuf],
    dest: &Path,
    moving: bool,
    policy: ConflictPolicy,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize, &str),
) -> TransferOutcome {
    let total = items.len();
    let mut ok = 0usize;
    let mut failed = Vec::new();
    let mut denied = Vec::new();
    let bytes = AtomicU64::new(0);
    for (n, src) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        progress(n, total, &name);
        let target = match target_for(src, dest, policy) {
            Ok(Some(target)) => target,
            Ok(None) => continue,
            Err(e) => {
                if is_permission_denied(&e) {
                    denied.push(src.clone());
                }
                failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        let r = if moving {
            move_one(src, &target, cancel, &bytes)
        } else {
            copy_tree(src, &target, cancel, &bytes)
        };
        match r {
            Ok(()) => ok += 1,
            Err(e) => {
                if is_permission_denied(&e) {
                    denied.push(src.clone());
                }
                failed.push(format!("{name}: {e}"));
            }
        }
    }
    TransferOutcome {
        ok,
        failed,
        denied,
        cancelled: cancel.load(Ordering::Relaxed),
    }
}

pub fn start_copy(items: Vec<PathBuf>, dest: PathBuf, moving: bool, policy: ConflictPolicy) -> Job {
    let label = if moving {
        crate::lang::moving(items.len())
    } else {
        crate::lang::copying(items.len())
    };
    spawn(label, move |tx, cancel| {
        let mut outcome = run_transfer(&items, &dest, moving, policy, cancel, &mut |done, total, current| {
            let _ = tx.send(JobEvent::Progress {
                done,
                total,
                current: current.to_string(),
            });
        });
        if !outcome.denied.is_empty() {
            let _ = tx.send(JobEvent::NeedsAdmin(std::mem::take(&mut outcome.denied)));
        }
        let _ = tx.send(JobEvent::Done {
            ok: outcome.ok,
            failed: outcome.failed,
            cancelled: outcome.cancelled,
        });
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TerminalShell {
    Cmd,
    PowerShell,
}

impl TerminalShell {
    #[cfg(windows)]
    fn program(self) -> PathBuf {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let candidate = match self {
            TerminalShell::Cmd => root.join(r"System32\cmd.exe"),
            TerminalShell::PowerShell => {
                root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
            }
        };
        if candidate.exists() {
            candidate
        } else {
            PathBuf::from(match self {
                TerminalShell::Cmd => "cmd.exe",
                TerminalShell::PowerShell => "powershell.exe",
            })
        }
    }
}

pub fn terminal_parameters(dir: &Path, shell: TerminalShell) -> String {
    let shown = crate::model::plain_path(dir);
    let text = shown.to_string_lossy();
    match shell {
        TerminalShell::Cmd => {
            let mut escaped = String::with_capacity(text.len() + 8);
            for ch in text.chars() {
                if matches!(
                    ch,
                    '&' | '|' | '<' | '>' | '^' | '(' | ')' | '%' | ',' | ';' | '=' | '!' | ' '
                        | '\t'
                ) {
                    escaped.push('^');
                }
                escaped.push(ch);
            }
            format!("/k cd /d {escaped}")
        }
        TerminalShell::PowerShell => {
            let escaped = text.replace('\'', "''");
            format!("-NoExit -Command \"Set-Location -LiteralPath '{escaped}'\"")
        }
    }
}

pub fn open_terminal(dir: &Path, shell: TerminalShell, admin: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let params = terminal_parameters(dir, shell);
        let verb = if admin { "runas" } else { "open" };
        let plain = crate::model::plain_path(dir);
        shell_execute_verb(verb, &shell.program(), Some(&params), Some(&plain))
    }
    #[cfg(not(windows))]
    {
        let _ = shell;
        unix_open_terminal(dir, admin)
    }
}

pub fn run_as_admin(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let plain = crate::model::plain_path(path);
        shell_execute_verb("runas", &plain, None, plain.parent())
    }
    #[cfg(not(windows))]
    {
        unix_run_as_admin(path)
    }
}

/// Quote a string for a POSIX shell (`sh -c`), for osascript / pkexec.
#[cfg(not(windows))]
#[allow(dead_code)]
fn quote_sh(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(not(windows))]
fn unix_open_terminal(dir: &Path, admin: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("osascript");
        if admin {
            let script = format!(
                "do shell script \"open -a Terminal {}\" with administrator privileges",
                quote_sh(&dir.to_string_lossy())
            );
            cmd.arg("-e").arg(script);
        } else {
            let mut open = std::process::Command::new("open");
            open.arg("-a").arg("Terminal").arg(dir);
            return open.spawn().map(|_| ()).map_err(|e| e.to_string());
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_text = dir.to_string_lossy().to_string();
        // Covers GNOME, UKUI (Kylin), DDE (UOS), KDE, Xfce, LXQt and generic X11.
        let candidates: [(&str, Vec<String>); 11] = [
            ("gnome-terminal", vec!["--working-directory".into(), dir_text.clone()]),
            ("deepin-terminal", vec!["--working-directory".into(), dir_text.clone()]),
            ("mate-terminal", vec!["--working-directory".into(), dir_text.clone()]),
            ("xfce4-terminal", vec!["--working-directory".into(), dir_text.clone()]),
            ("tilix", vec!["--working-directory".into(), dir_text.clone()]),
            ("konsole", vec!["--workdir".into(), dir_text.clone()]),
            ("kitty", vec![]),
            ("alacritty", vec![]),
            ("wezterm", vec!["start".into(), "--cwd".into(), dir_text.clone()]),
            ("lxterminal", vec![]),
            ("xterm", vec![]),
        ];
        let mut tried = Vec::new();
        for (prog, args) in candidates {
            let mut cmd = std::process::Command::new(if admin { "pkexec" } else { prog });
            if admin {
                cmd.arg(prog);
            }
            cmd.args(&args).current_dir(dir);
            if cmd.spawn().is_ok() {
                return Ok(());
            }
            tried.push(prog);
        }
        Err(format!("未找到可用的终端模拟器（已尝试 {}）", tried.join(" / ")))
    }
}

#[cfg(not(windows))]
fn unix_run_as_admin(path: &Path) -> Result<(), String> {
    let plain = crate::model::plain_path(path);
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "do shell script \"open {}\" with administrator privileges",
            quote_sh(&plain.to_string_lossy())
        );
        std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut cmd = std::process::Command::new("pkexec");
        if path.is_file() && std::fs::metadata(path).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false) {
            cmd.arg(&plain);
        } else {
            cmd.arg("xdg-open").arg(&plain);
        }
        cmd.spawn().map(|_| ()).map_err(|e| format!("pkexec 提权失败: {e}"))
    }
}

#[cfg(windows)]
fn shell_execute_verb(
    verb: &str,
    program: &Path,
    parameters: Option<&str>,
    directory: Option<&Path>,
) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb_w = wide(verb);
    let program_w: Vec<u16> = program
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_w = parameters.map(wide);
    let dir_w: Option<Vec<u16>> = directory.map(|d| {
        crate::model::plain_path(d)
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    });
    const SW_SHOWNORMAL: i32 = 1;
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            program_w.as_ptr(),
            params_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    if code > 32 {
        Ok(())
    } else {
        Err(shell_error_message(code as isize))
    }
}

#[cfg(windows)]
fn shell_error_message(code: isize) -> String {
    let reason = match code {
        0 => "系统资源不足",
        2 => "找不到指定的文件",
        3 => "找不到指定的路径",
        5 => "拒绝访问（若弹出 UAC 提示，可能是被取消了）",
        26 => "共享冲突",
        27 => "文件名不完整",
        28 => "文件名超长",
        29 => "不支持该操作",
        30 => "访问被拒绝",
        31 => "没有关联的应用程序",
        32 => "找不到所需的 DLL",
        _ => "未知错误",
    };
    format!("{reason}（错误码 {code}）")
}

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> isize;
}

/// What a delete attempt produced, including the items Windows refused with
/// "access denied" so an elevated helper can retry just those.
#[derive(Debug, Default)]
pub struct DeleteOutcome {
    pub ok: usize,
    pub failed: Vec<String>,
    pub denied: Vec<PathBuf>,
}

/// Delete `items` either to the Recycle Bin or for good. Shared by the normal
/// delete job and the elevated helper so both follow the same shell-first
/// strategy and report permission denials the same way.
pub fn delete_items(
    items: &[PathBuf],
    permanent: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize, String),
) -> DeleteOutcome {
    let total = items.len();
    let mut outcome = DeleteOutcome::default();
    let remaining: Vec<PathBuf> = if permanent {
        let refused = crate::trash::delete_permanently(items);
        outcome.ok += items.len() - refused.len();
        refused
    } else {
        let refused = crate::trash::send_to_recycle_bin(items);
        outcome.ok += items.len() - refused.len();
        refused
    };
    for (n, src) in remaining.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        progress(n, total, name.clone());
        let r = if src.is_dir() {
            fs::remove_dir_all(src)
        } else {
            fs::remove_file(src)
        };
        match r {
            Ok(_) => outcome.ok += 1,
            Err(e) => {
                let _ = clear_readonly(src);
                let again = if src.is_dir() {
                    fs::remove_dir_all(src)
                } else {
                    fs::remove_file(src)
                };
                match again {
                    Ok(_) => outcome.ok += 1,
                    Err(final_err) => {
                        if is_permission_denied(&e) || is_permission_denied(&final_err) {
                            outcome.denied.push(src.clone());
                        }
                        outcome.failed.push(format!("{name}: {final_err}"));
                    }
                }
            }
        }
    }
    outcome
}

pub fn start_delete(items: Vec<PathBuf>, permanent: bool) -> Job {
    let label = crate::lang::deleting(items.len());
    spawn(label, move |tx, cancel| {
        let outcome = delete_items(&items, permanent, cancel, |done, total, current| {
            let _ = tx.send(JobEvent::Progress {
                done,
                total,
                current,
            });
        });
        if !outcome.denied.is_empty() {
            let _ = tx.send(JobEvent::NeedsAdmin(outcome.denied));
        }
        let _ = tx.send(JobEvent::Done {
            ok: outcome.ok,
            failed: outcome.failed,
            cancelled: cancel.load(Ordering::Relaxed),
        });
    })
}

pub fn start_sync(ops: Vec<crate::compare::SyncOp>) -> Job {
    use crate::compare::SyncOp;
    let label = crate::lang::bi(
        &format!("正在同步 {} 个项目", ops.len()),
        &format!("Syncing {} items", ops.len()),
    )
    .to_string();
    spawn(label, move |tx, cancel| {
        let total = ops.len();
        let mut ok = 0usize;
        let mut failed = Vec::new();
        let bytes = AtomicU64::new(0);
        let mut to_delete: Vec<PathBuf> = Vec::new();
        for (n, op) in ops.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let current = match op {
                SyncOp::Copy { from, to: _ } => from
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                SyncOp::Delete(p) => p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
            };
            let _ = tx.send(JobEvent::Progress {
                done: n,
                total,
                current,
            });
            match op {
                SyncOp::Copy { from, to } => {
                    if let Some(parent) = to.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    match copy_tree(from, to, cancel, &bytes) {
                        Ok(_) => ok += 1,
                        Err(e) => failed.push(format!("{}: {e}", to.display())),
                    }
                }
                SyncOp::Delete(p) => to_delete.push(p.clone()),
            }
        }
        if !to_delete.is_empty() {
            let refused = crate::trash::send_to_recycle_bin(&to_delete);
            ok += to_delete.len() - refused.len();
            for p in refused {
                let r = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
                if r.is_ok() {
                    ok += 1;
                } else {
                    failed.push(format!("{}: could not delete", p.display()));
                }
            }
        }
        let _ = tx.send(JobEvent::Done {
            ok,
            failed,
            cancelled: cancel.load(Ordering::Relaxed),
        });
    })
}

pub fn start_zip(items: Vec<PathBuf>, dest: PathBuf) -> Job {
    let label = crate::lang::bi(
        &format!("正在压缩 {} 个项目", items.len()),
        &format!("Compressing {} items", items.len()),
    )
    .to_string();
    spawn(label, move |tx, cancel| {
        let total = items.len();
        let mut ok = 0usize;
        let mut failed = Vec::new();
        let result = (|| -> Result<(), String> {
            let file = fs::File::create(&dest).map_err(|e| e.to_string())?;
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (n, src) in items.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = src
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let _ = tx.send(JobEvent::Progress {
                    done: n,
                    total,
                    current: name.clone(),
                });
                add_to_zip(&mut zip, src, options)?;
                ok += 1;
            }
            zip.finish().map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(e) = result {
            failed.push(e);
        }
        let _ = tx.send(JobEvent::Done {
            ok,
            failed,
            cancelled: cancel.load(Ordering::Relaxed),
        });
    })
}

fn add_to_zip<W: std::io::Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    path: &Path,
    options: zip::write::FileOptions<'static, ()>,
) -> Result<(), String> {
    fn walk<W: std::io::Write + std::io::Seek>(
        zip: &mut zip::ZipWriter<W>,
        path: &Path,
        prefix: &str,
        options: zip::write::FileOptions<'static, ()>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 16 {
            return Ok(());
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let entry = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            zip.add_directory(format!("{entry}/"), options)
                .map_err(|e| e.to_string())?;
            let mut children: Vec<PathBuf> = fs::read_dir(path)
                .map(|rd| rd.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            children.sort();
            for child in children {
                walk(zip, &child, &entry, options, depth + 1)?;
            }
        } else {
            zip.start_file(entry, options).map_err(|e| e.to_string())?;
            let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, zip).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    walk(zip, path, "", options, 0)
}

fn clear_readonly(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let mut perms = meta.permissions();
    if perms.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        return fs::set_permissions(path, perms).is_ok();
    }
    false
}

pub fn find_conflicts(items: &[PathBuf], dest: &Path) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|p| {
            p.file_name()
                .map(|n| dest.join(n).exists())
                .unwrap_or(false)
        })
        .cloned()
        .collect()
}

pub fn count_items(path: &Path, limit: usize) -> usize {
    let mut n = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for item in rd.flatten() {
            n += 1;
            if n > limit {
                return n;
            }
            if item.path().is_dir() {
                stack.push(item.path());
            }
        }
    }
    n
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExtractMode {
    Here,
    Folder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchiveKind {
    Zip,
    Tar,
    TarGz,
    Gz,
    Bz2,
    Xz,
    SevenZ,
    Rar,
    Iso,
}

impl ArchiveKind {
    pub fn builtin(self) -> bool {
        matches!(
            self,
            ArchiveKind::Zip | ArchiveKind::Tar | ArchiveKind::TarGz | ArchiveKind::Gz
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "ZIP",
            ArchiveKind::Tar => "TAR",
            ArchiveKind::TarGz => "TAR.GZ",
            ArchiveKind::Gz => "GZ",
            ArchiveKind::Bz2 => "BZIP2",
            ArchiveKind::Xz => "XZ",
            ArchiveKind::SevenZ => "7Z",
            ArchiveKind::Rar => "RAR",
            ArchiveKind::Iso => "ISO",
        }
    }
}

pub fn archive_kind(path: &Path) -> Option<ArchiveKind> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Some(ArchiveKind::TarGz);
    }
    if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") {
        return Some(ArchiveKind::Bz2);
    }
    if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        return Some(ArchiveKind::Xz);
    }
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    Some(match ext.as_str() {
        "zip" | "jar" => ArchiveKind::Zip,
        "tar" => ArchiveKind::Tar,
        "gz" | "gzip" => ArchiveKind::Gz,
        "bz2" | "bzip2" => ArchiveKind::Bz2,
        "xz" => ArchiveKind::Xz,
        "7z" => ArchiveKind::SevenZ,
        "rar" => ArchiveKind::Rar,
        "iso" => ArchiveKind::Iso,
        _ => return None,
    })
}

pub fn archive_folder_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".to_string());
    let stem = match stem.strip_suffix(".tar") {
        Some(s) => s.to_string(),
        None => stem,
    };
    if stem.trim().is_empty() {
        "archive".to_string()
    } else {
        stem
    }
}

pub fn unique_dir(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(name);
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{name} ({n})"));
        n += 1;
        if n > 9999 {
            break;
        }
    }
    candidate
}

fn safe_join(dest: &Path, name: &str) -> Option<PathBuf> {
    let mut out = dest.to_path_buf();
    let mut any = false;
    for comp in Path::new(name).components() {
        match comp {
            std::path::Component::Normal(part) => {
                out.push(part);
                any = true;
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => return None,
            std::path::Component::RootDir | std::path::Component::Prefix(_) => return None,
        }
    }
    if any {
        Some(out)
    } else {
        None
    }
}

fn extract_zip(
    archive: &Path,
    dest: &Path,
    tx: &Sender<JobEvent>,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zf = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let total = zf.len();
    let mut done = 0usize;
    for i in 0..total {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let mut entry = zf.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        let Some(target) = safe_join(dest, &name) else {
            continue;
        };
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
        done += 1;
        let _ = tx.send(JobEvent::Progress {
            done,
            total,
            current: name,
        });
    }
    Ok(done)
}

fn extract_tar(
    archive: &Path,
    dest: &Path,
    gzip: bool,
    tx: &Sender<JobEvent>,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let reader: Box<dyn std::io::Read> = if gzip {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tar = tar::Archive::new(reader);
    let mut count = 0usize;
    let entries = tar.entries().map_err(|e| e.to_string())?;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?;
        let name = path.to_string_lossy().to_string();
        let Some(target) = safe_join(dest, &name) else {
            continue;
        };
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else if kind.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        } else {
            continue;
        }
        count += 1;
        let _ = tx.send(JobEvent::Progress {
            done: count,
            total: 0,
            current: name,
        });
    }
    Ok(count)
}

fn extract_gz(archive: &Path, dest: &Path) -> Result<usize, String> {
    let stem = archive
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    let target = dest.join(stem);
    let mut dec = flate2::read::GzDecoder::new(
        fs::File::open(archive).map_err(|e| e.to_string())?,
    );
    let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
    std::io::copy(&mut dec, &mut out).map_err(|e| e.to_string())?;
    Ok(1)
}

pub struct ExternalUnpacker {
    pub name: &'static str,
    pub exe: PathBuf,
}

fn program_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(key) {
            dirs.push(PathBuf::from(v));
        }
    }
    dirs
}

fn which(exe: &str) -> Option<PathBuf> {
    let out = crate::preview::quiet(&mut std::process::Command::new("where.exe"))
        .arg(exe)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(PathBuf::from)
}

pub fn external_unpacker() -> Option<ExternalUnpacker> {
    let mut candidates: Vec<(&'static str, PathBuf)> = Vec::new();
    for base in program_dirs() {
        candidates.push(("7-Zip", base.join("7-Zip").join("7z.exe")));
        candidates.push(("WinRAR", base.join("WinRAR").join("WinRAR.exe")));
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        candidates.push(("tar", PathBuf::from(root).join("System32").join("tar.exe")));
    }
    for (name, exe) in candidates {
        if exe.exists() {
            return Some(ExternalUnpacker { name, exe });
        }
    }
    for (name, exe) in [("7-Zip", "7z.exe"), ("tar", "tar.exe")] {
        if let Some(path) = which(exe) {
            return Some(ExternalUnpacker {
                name,
                exe: path,
            });
        }
    }
    None
}

fn run_external(unpacker: &ExternalUnpacker, archive: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let archive = crate::model::plain_path(archive);
    let dest = crate::model::plain_path(dest);
    let mut cmd = std::process::Command::new(&unpacker.exe);
    match unpacker.name {
        "7-Zip" => {
            cmd.args(["x", "-y"]);
            cmd.arg(format!("-o{}", dest.display()));
            cmd.arg(&archive);
        }
        "WinRAR" => {
            cmd.args(["x", "-y", "-o+"]);
            cmd.arg(&archive);
            cmd.arg(&dest);
        }
        _ => {
            cmd.args(["-xf"]);
            cmd.arg(&archive);
            cmd.arg("-C");
            cmd.arg(&dest);
        }
    }
    let out = crate::preview::quiet(&mut cmd)
        .output()
        .map_err(|e| format!("{}: {e}", unpacker.name))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let msg = err
        .lines()
        .filter(|l| !l.trim().is_empty())
        .last()
        .unwrap_or("")
        .trim()
        .to_string();
    if msg.is_empty() {
        Err(format!("{} 解压失败（退出码 {:?}）", unpacker.name, out.status.code()))
    } else {
        Err(format!("{}: {msg}", unpacker.name))
    }
}

pub fn start_extract(items: Vec<(PathBuf, PathBuf)>) -> Job {
    start_extract_inner(items, false)
}

pub fn start_extract_external(items: Vec<(PathBuf, PathBuf)>) -> Job {
    start_extract_inner(items, true)
}

fn start_extract_inner(items: Vec<(PathBuf, PathBuf)>, force_external: bool) -> Job {
    let label = crate::lang::extracting(items.len());
    spawn(label, move |tx, cancel| {
        let total = items.len();
        let mut ok = 0usize;
        let mut failed = Vec::new();
        let mut external = if force_external {
            external_unpacker()
        } else {
            None
        };
        for (n, (archive, dest)) in items.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let name = archive
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let _ = tx.send(JobEvent::Progress {
                done: n,
                total,
                current: name.clone(),
            });
            let result = match archive_kind(archive) {
                Some(kind) if kind.builtin() && !force_external => {
                    let _ = fs::create_dir_all(dest);
                    match kind {
                        ArchiveKind::Zip => extract_zip(archive, dest, tx, cancel),
                        ArchiveKind::Tar => extract_tar(archive, dest, false, tx, cancel),
                        ArchiveKind::TarGz => extract_tar(archive, dest, true, tx, cancel),
                        ArchiveKind::Gz => extract_gz(archive, dest),
                        _ => unreachable!(),
                    }
                }
                _ => {
                    if external.is_none() {
                        external = external_unpacker();
                    }
                    match external.as_ref() {
                        Some(u) => run_external(u, archive, dest).map(|_| 1),
                        None => Err("未找到外部解压程序（7-Zip / WinRAR / tar）".into()),
                    }
                }
            };
            match result {
                Ok(_) => ok += 1,
                Err(e) => {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    failed.push(format!("{name}: {e}"));
                }
            }
        }
        let _ = tx.send(JobEvent::Done {
            ok,
            failed,
            cancelled: cancel.load(Ordering::Relaxed),
        });
    })
}

/// Launch a user-defined command in `dir` (Double Commander's custom button
/// bar). This intentionally uses the shell so built-in commands such as `dir`
/// and pipes work; it is separate from `shell_open`, which never spawns cmd.
pub fn run_shell_command(command: &str, dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd").arg("/C").arg(command).current_dir(dir).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("sh").arg("-c").arg(command).current_dir(dir).spawn().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cmd_terminal_stays_open_in_a_plain_folder() {
        let dir = PathBuf::from(r"\\?\C:\Work\a b&c");
        assert_eq!(
            terminal_parameters(&dir, TerminalShell::Cmd),
            r#"/k cd /d C:\Work\a^ b^&c"#
        );
    }

    #[test]
    fn cmd_parameter_escapes_percent_expansion() {
        let dir = PathBuf::from(r"C:\100%PATH%x & y");
        assert_eq!(
            terminal_parameters(&dir, TerminalShell::Cmd),
            r#"/k cd /d C:\100^%PATH^%x^ ^&^ y"#
        );
    }

    #[test]
    fn the_powershell_terminal_stays_open_in_a_literal_folder() {
        let dir = PathBuf::from(r"C:\Work\it's [test]");
        assert_eq!(
            terminal_parameters(&dir, TerminalShell::PowerShell),
            r#"-NoExit -Command "Set-Location -LiteralPath 'C:\Work\it''s [test]'""#
        );
    }

    #[cfg(windows)]
    #[test]
    fn shell_error_codes_become_readable_messages() {
        assert!(shell_error_message(5).contains("拒绝访问"));
        assert!(shell_error_message(5).contains("5"));
        assert!(shell_error_message(2).contains("找不到"));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "filepilot-extract-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp folder");
        dir
    }

    fn run_job(mut job: Job) -> Job {
        for _ in 0..400 {
            job.poll();
            if job.finished {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        job
    }

    #[test]
    fn archive_names_are_recognised() {
        assert_eq!(archive_kind(Path::new("a.zip")), Some(ArchiveKind::Zip));
        assert_eq!(archive_kind(Path::new("a.TAR")), Some(ArchiveKind::Tar));
        assert_eq!(archive_kind(Path::new("a.tar.gz")), Some(ArchiveKind::TarGz));
        assert_eq!(archive_kind(Path::new("a.tgz")), Some(ArchiveKind::TarGz));
        assert_eq!(archive_kind(Path::new("a.gz")), Some(ArchiveKind::Gz));
        assert_eq!(archive_kind(Path::new("a.7z")), Some(ArchiveKind::SevenZ));
        assert_eq!(archive_kind(Path::new("a.rar")), Some(ArchiveKind::Rar));
        assert_eq!(archive_kind(Path::new("a.txt")), None);
        assert_eq!(archive_kind(Path::new("a")), None);
        assert!(ArchiveKind::Zip.builtin());
        assert!(ArchiveKind::TarGz.builtin());
        assert!(!ArchiveKind::SevenZ.builtin(), "7z needs an outside program");
    }

    #[test]
    fn folder_names_drop_the_double_extension() {
        assert_eq!(archive_folder_name(Path::new("photos.tar.gz")), "photos");
        assert_eq!(archive_folder_name(Path::new("demo.zip")), "demo");
        assert_eq!(archive_folder_name(Path::new("demo")), "demo");
    }

    #[test]
    fn entries_cannot_escape_the_destination() {
        let (dest, abs_evil, expected) = if cfg!(windows) {
            (
                PathBuf::from("C:/out"),
                "C:/evil.txt",
                PathBuf::from("C:/out/docs/readme.txt"),
            )
        } else {
            (PathBuf::from("/out"), "/evil.txt", PathBuf::from("/out/docs/readme.txt"))
        };
        assert!(safe_join(&dest, "../evil.txt").is_none());
        assert!(safe_join(&dest, "a/../../evil.txt").is_none());
        assert!(safe_join(&dest, abs_evil).is_none());
        assert_eq!(safe_join(&dest, "docs/readme.txt"), Some(expected));
    }

    #[test]
    fn a_zip_is_unpacked_and_unsafe_entries_are_skipped() {
        let dir = temp_dir("zip");
        let archive = dir.join("demo.zip");
        {
            let file = fs::File::create(&archive).unwrap();
            let mut w = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            w.start_file("docs/readme.txt", options).unwrap();
            std::io::Write::write_all(&mut w, b"hello").unwrap();
            w.start_file("../escape.txt", options).unwrap();
            std::io::Write::write_all(&mut w, b"bad").unwrap();
            w.finish().unwrap();
        }
        let out = dir.join("out");
        let job = run_job(start_extract(vec![(archive, out.clone())]));
        assert!(job.finished, "the extraction job should finish");
        assert_eq!(job.failed.len(), 0, "{:?}", job.failed);
        assert_eq!(
            fs::read_to_string(out.join("docs").join("readme.txt")).unwrap(),
            "hello"
        );
        assert!(
            !dir.join("escape.txt").exists(),
            "the entry must not escape the destination folder"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tar_gz_is_unpacked() {
        let dir = temp_dir("targz");
        let archive = dir.join("demo.tar.gz");
        {
            let file = fs::File::create(&archive).unwrap();
            let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);
            let data = b"tarred";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "notes/hello.txt", &data[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let out = dir.join("out");
        let job = run_job(start_extract(vec![(archive, out.clone())]));
        assert!(job.finished);
        assert_eq!(job.failed.len(), 0, "{:?}", job.failed);
        assert_eq!(
            fs::read_to_string(out.join("notes").join("hello.txt")).unwrap(),
            "tarred"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_zip_is_written_and_can_be_read_back() {
        let dir = temp_dir("zip-write");
        let sub = dir.join("资料");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("一.txt"), b"one").unwrap();
        fs::write(sub.join("二.txt"), b"two").unwrap();
        fs::write(dir.join("根.txt"), b"root").unwrap();

        let archive = dir.join("打包.zip");
        let job = run_job(start_zip(
            vec![sub.clone(), dir.join("根.txt")],
            archive.clone(),
        ));
        assert!(job.finished);
        assert_eq!(job.failed.len(), 0, "{:?}", job.failed);
        assert!(archive.exists(), "the archive has to be written");

        let out = dir.join("out");
        let job = run_job(start_extract(vec![(archive, out.clone())]));
        assert!(job.finished);
        assert_eq!(job.failed.len(), 0, "{:?}", job.failed);
        assert_eq!(
            fs::read_to_string(out.join("资料").join("一.txt")).unwrap(),
            "one"
        );
        assert_eq!(fs::read_to_string(out.join("根.txt")).unwrap(), "root");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_moves_the_file_to_the_recycle_bin() {
        let dir = temp_dir("trash");
        let file = dir.join("扔掉.txt");
        fs::write(&file, b"x").unwrap();
        let refused = crate::trash::send_to_recycle_bin(&[file.clone()]);
        assert!(
            refused.is_empty(),
            "the shell should have taken the file: {refused:?}"
        );
        assert!(!file.exists(), "the file must be gone from the folder");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_permanent_delete_leaves_no_trace_in_the_recycle_bin() {
        let dir = temp_dir("permanent");
        let file = dir.join("彻底没了.txt");
        fs::write(&file, b"x").unwrap();
        let refused = crate::trash::delete_permanently(&[file.clone()]);
        assert!(
            refused.is_empty(),
            "the shell should have removed the file: {refused:?}"
        );
        assert!(!file.exists(), "the file must be gone from the folder");
        let leftovers: Vec<String> = crate::recycle::entries()
            .iter()
            .filter(|e| e.original == file)
            .map(|e| e.info.display().to_string())
            .collect();
        assert!(
            leftovers.is_empty(),
            "a permanent delete must not leave the file in the Recycle Bin: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_permanent_delete_copes_with_the_verbatim_path_form() {
        let dir = temp_dir("verbatim");
        let file = dir.join("长路径名.txt");
        fs::write(&file, b"x").unwrap();
        let verbatim = PathBuf::from(format!(r"\\?\{}", file.display()));
        let refused = crate::trash::delete_permanently(&[verbatim]);
        assert!(
            refused.is_empty(),
            "the shell should have removed the file: {refused:?}"
        );
        assert!(!file.exists(), "the file must be gone from the folder");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_of_its_own_gets_a_free_name() {
        let dir = temp_dir("unique");
        fs::create_dir(dir.join("demo")).unwrap();
        let first = unique_dir(&dir, "demo");
        assert_eq!(first, dir.join("demo (2)"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The shared delete engine used by both the normal job and the elevated
    /// helper reports successes and permission denials distinctly.
    #[test]
    fn delete_items_reports_success_and_no_denied_items() {
        let dir = temp_dir("delete-items");
        let file = dir.join("a.txt");
        fs::write(&file, b"a").unwrap();
        let cancel = AtomicBool::new(false);
        let outcome = super::delete_items(&[file.clone()], true, &cancel, |_, _, _| {});
        assert_eq!(outcome.ok, 1);
        assert!(outcome.failed.is_empty(), "{:?}", outcome.failed);
        assert!(outcome.denied.is_empty(), "{:?}", outcome.denied);
        assert!(!file.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}