//! Repeat a refused file operation with administrator rights.
//!
//! Windows Explorer does the same thing when a copy, delete or rename is
//! refused with "access denied": it asks for elevation through UAC and carries
//! on with the administrator's token. Here the job is written to a small JSON
//! file, this program is started again through the shell's `runas` verb as
//!
//!     DirectoryFile.exe --elevated-copy <job.json> <result.json>
//!
//! and that hidden helper runs the operation and writes back what happened.
//! The parent waits on the process and reads the result file.

use crate::ops::{ConflictPolicy, TransferRequest};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// One operation that can be repeated with administrator rights.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum ElevatedJob {
    Transfer(TransferRequest),
    Delete { items: Vec<PathBuf>, permanent: bool },
    Rename { from: PathBuf, to: PathBuf },
}

impl ElevatedJob {
    /// Paths involved, listed in the "needs administrator" dialog.
    pub fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Transfer(req) => req.items.clone(),
            Self::Delete { items, .. } => items.clone(),
            Self::Rename { from, .. } => vec![from.clone()],
        }
    }

    /// Label used for the toast while the elevated helper runs.
    pub fn label(&self) -> String {
        match self {
            Self::Transfer(req) => {
                if req.moving {
                    crate::lang::moving(req.items.len())
                } else {
                    crate::lang::copying(req.items.len())
                }
            }
            Self::Delete { items, .. } => crate::lang::deleting(items.len()),
            Self::Rename { .. } => crate::lang::bi("重命名", "Renaming").to_string(),
        }
    }

    /// Opening line of the "needs administrator" dialog.
    pub fn message(&self) -> String {
        match self {
            Self::Transfer(req) => crate::lang::needs_admin_message(
                req.moving,
                &crate::model::pretty_path(&req.dest),
                req.items.len(),
            ),
            Self::Delete { permanent, items } => {
                crate::lang::needs_admin_delete_message(*permanent, items.len())
            }
            Self::Rename { from, to } => crate::lang::needs_admin_rename_message(
                &crate::model::pretty_path(from),
                &crate::model::pretty_path(to),
            ),
        }
    }

    /// Run the operation inside the elevated helper process.
    pub fn execute(&self) -> ElevatedOutcome {
        match self {
            Self::Transfer(req) => {
                let cancel = AtomicBool::new(false);
                let outcome = crate::ops::run_transfer(
                    &req.items,
                    &req.dest,
                    req.moving,
                    req.policy,
                    &cancel,
                    &mut |_, _, _| {},
                );
                ElevatedOutcome {
                    ok: outcome.ok,
                    failed: outcome.failed,
                    cancelled: outcome.cancelled,
                }
            }
            Self::Delete { items, permanent } => {
                let cancel = AtomicBool::new(false);
                let outcome = crate::ops::delete_items(items, *permanent, &cancel, |_, _, _| {});
                ElevatedOutcome {
                    ok: outcome.ok,
                    failed: outcome.failed,
                    cancelled: cancel.load(Ordering::Relaxed),
                }
            }
            Self::Rename { from, to } => {
                if to.exists() {
                    return ElevatedOutcome {
                        ok: 0,
                        failed: vec![crate::lang::t(crate::lang::Key::NameAlreadyUsed).to_string()],
                        cancelled: false,
                    };
                }
                match std::fs::rename(from, to) {
                    Ok(()) => ElevatedOutcome {
                        ok: 1,
                        failed: Vec::new(),
                        cancelled: false,
                    },
                    Err(e) => {
                        let name = from
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| from.display().to_string());
                        ElevatedOutcome {
                            ok: 0,
                            failed: vec![format!("{name}: {e}")],
                            cancelled: false,
                        }
                    }
                }
            }
        }
    }
}

/// What the elevated helper reports back through the result file.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ElevatedOutcome {
    pub ok: usize,
    pub failed: Vec<String>,
    pub cancelled: bool,
}

/// Why an elevated retry did not produce a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElevationError {
    /// The person said no at the UAC prompt.
    Cancelled,
    /// The helper could not be started, or left no usable answer.
    Failed(String),
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh pair of job / result paths in the temp folder.
fn temp_paths() -> (PathBuf, PathBuf) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let base = std::env::temp_dir();
    let stem = format!("directoryfile-elevated-{}-{stamp}-{n}", std::process::id());
    (
        base.join(format!("{stem}.job.json")),
        base.join(format!("{stem}.result.json")),
    )
}

/// Quote one argument for a Windows command line the way `CommandLineToArgvW`
/// and the C runtime parse it: wrap in double quotes, double the backslashes
/// that stand before a quote, and double any trailing backslashes so they do
/// not escape the closing quote.
pub(crate) fn quote_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                out.push('\\');
                out.push('"');
                backslashes = 0;
            }
            _ => {
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Is this process already running with the administrator's full token?
///
/// Without elevation an "access denied" copy may succeed once Windows hands
/// out an elevated token; if we already have one, retrying the same way
/// cannot help.
/// Cached elevation state: the process token does not change while running.
pub fn is_elevated() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHED.get_or_init(is_elevated_once)
}

#[cfg(windows)]
fn is_elevated_once() -> bool {
    #[repr(C)]
    struct TokenElevation {
        token_is_elevated: u32,
    }
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut std::ffi::c_void, access: u32, token: *mut *mut std::ffi::c_void) -> i32;
        fn GetTokenInformation(
            token: *mut std::ffi::c_void,
            class: u32,
            info: *mut std::ffi::c_void,
            len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: the token handle comes from OpenProcessToken and is closed
    // before returning; the out buffer is sized for TOKEN_ELEVATION.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TokenElevation { token_is_elevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut elevation as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<TokenElevation>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.token_is_elevated != 0
    }
}

#[cfg(not(windows))]
fn is_elevated_once() -> bool {
    false
}

/// Privilege mode the app should restart into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivilegeMode {
    /// Administrator token: enables NTFS USN accelerated index updates.
    Admin,
    /// Standard user token: directory mtime incremental indexing.
    Normal,
}

/// Marker left behind when the user switches between administrator and normal
/// mode. The current instance writes it and closes first so the single-instance
/// loopback port is released; otherwise the new copy would simply forward its
/// launch to the old window and never change privileges.
fn relaunch_marker() -> PathBuf {
    std::env::temp_dir().join("directoryfile-relaunch-mode.flag")
}

/// Record a mode-switch restart request, to be consumed by the next startup.
pub fn request_mode_switch(mode: PrivilegeMode) -> std::io::Result<()> {
    let body: &[u8] = match mode {
        PrivilegeMode::Admin => b"admin",
        PrivilegeMode::Normal => b"normal",
    };
    std::fs::write(relaunch_marker(), body)
}

/// Consume a pending mode-switch restart request, if any.
pub fn take_mode_switch_request() -> Option<PrivilegeMode> {
    let marker = relaunch_marker();
    if !marker.exists() {
        return None;
    }
    let mode = match std::fs::read_to_string(&marker).as_deref() {
        Ok("admin") => PrivilegeMode::Admin,
        _ => PrivilegeMode::Normal,
    };
    let _ = std::fs::remove_file(&marker);
    Some(mode)
}

#[cfg(windows)]
#[repr(C)]
struct ShellExecuteInfoW {
    cb_size: u32,
    f_mask: u32,
    hwnd: *mut std::ffi::c_void,
    lp_verb: *const u16,
    lp_file: *const u16,
    lp_parameters: *const u16,
    lp_directory: *const u16,
    n_show: i32,
    h_inst_app: *mut std::ffi::c_void,
    lp_id_list: *mut std::ffi::c_void,
    lp_class: *const u16,
    hkey_class: *mut std::ffi::c_void,
    dw_hot_key: u32,
    h_icon_or_monitor: *mut std::ffi::c_void,
    h_process: *mut std::ffi::c_void,
}

/// Start `program` elevated with `runas` and return its process handle once
/// Windows has launched it (after the UAC prompt was accepted).
#[cfg(windows)]
fn shell_execute_runas_start(
    program: &std::path::Path,
    parameters: &str,
) -> Result<*mut std::ffi::c_void, ElevationError> {
    shell_execute_runas_start_with_show(program, parameters, 0)
}

#[cfg(windows)]
fn shell_execute_runas_start_with_show(
    program: &std::path::Path,
    parameters: &str,
    n_show: i32,
) -> Result<*mut std::ffi::c_void, ElevationError> {
    use std::os::windows::ffi::OsStrExt;
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SEE_MASK_FLAG_NO_UI: u32 = 0x0000_0400;
    const ERROR_CANCELLED: i32 = 1223;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut std::ffi::c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb_w = wide("runas");
    let file_w: Vec<u16> = program
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_w = wide(parameters);

    // ShellExecuteEx may load shell extensions, which expect COM on this
    // thread. The worker thread starts without it, so set it up and pair the
    // release; S_FALSE (1) also means it has to be paired.
    let hr = unsafe {
        CoInitializeEx(
            std::ptr::null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        )
    };
    let com_owned = hr >= 0;

    let mut info: ShellExecuteInfoW = unsafe { std::mem::zeroed() };
    info.cb_size = std::mem::size_of::<ShellExecuteInfoW>() as u32;
    info.f_mask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    info.lp_verb = verb_w.as_ptr();
    info.lp_file = file_w.as_ptr();
    info.lp_parameters = params_w.as_ptr();
    info.n_show = n_show;

    // SAFETY: every string is NUL-terminated UTF-16 and outlives the call;
    // the returned process handle is owned by the caller.
    let started = unsafe { ShellExecuteExW(&mut info) };
    let result = if started == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if code == ERROR_CANCELLED {
            Err(ElevationError::Cancelled)
        } else {
            Err(ElevationError::Failed(format!(
                "无法以管理员身份启动本程序（错误码 {code}）"
            )))
        }
    } else if info.h_process.is_null() {
        Err(ElevationError::Failed("无法以管理员身份启动本程序".into()))
    } else {
        Ok(info.h_process)
    };
    if com_owned {
        unsafe { CoUninitialize() };
    }
    result
}

/// Start `program` elevated with `runas` and return as soon as the elevated
/// process is running; does not wait for it to finish.
#[cfg(windows)]
pub fn shell_execute_runas_now(
    program: &std::path::Path,
    parameters: &str,
) -> Result<(), ElevationError> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    let handle = shell_execute_runas_start(program, parameters)?;
    // SAFETY: the handle came from ShellExecuteExW and is not used again.
    unsafe {
        CloseHandle(handle);
    }
    Ok(())
}

/// Start `program` elevated with `runas` as a normal visible window.
/// Used when the user explicitly asks to restart the whole app as admin.
#[cfg(windows)]
pub fn shell_execute_runas_visible_now(
    program: &std::path::Path,
    parameters: &str,
) -> Result<(), ElevationError> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    const SW_SHOWNORMAL: i32 = 1;
    let handle = shell_execute_runas_start_with_show(program, parameters, SW_SHOWNORMAL)?;
    // SAFETY: the handle came from ShellExecuteExW and is not used again.
    unsafe {
        CloseHandle(handle);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn shell_execute_runas_visible_now(
    _program: &std::path::Path,
    _parameters: &str,
) -> Result<(), ElevationError> {
    Ok(())
}

/// Start `program` as a normal (non-elevated) visible window.
///
/// A process holding a high-integrity administrator token cannot lower its own
/// integrity level with `CreateProcess` or `ShellExecuteEx` directly. Asking
/// Explorer — which runs at medium integrity — to launch the program gives the
/// new instance a standard user token, so NTFS USN acceleration is disabled again.
#[cfg(windows)]
pub fn launch_normal_visible(program: &std::path::Path) -> Result<(), ElevationError> {
    use std::os::windows::ffi::OsStrExt;
    const SEE_MASK_FLAG_NO_UI: u32 = 0x0000_0400;
    const SW_SHOWNORMAL: i32 = 1;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut std::ffi::c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let explorer = std::env::var_os("WINDIR")
        .map(|root| std::path::PathBuf::from(root).join("explorer.exe"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\explorer.exe"));
    let file_w: Vec<u16> = explorer
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_w = wide(&quote_arg(&program.to_string_lossy()));

    let hr = unsafe {
        CoInitializeEx(
            std::ptr::null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        )
    };
    let com_owned = hr >= 0;
    let mut info: ShellExecuteInfoW = unsafe { std::mem::zeroed() };
    info.cb_size = std::mem::size_of::<ShellExecuteInfoW>() as u32;
    info.f_mask = SEE_MASK_FLAG_NO_UI;
    info.lp_file = file_w.as_ptr();
    info.lp_parameters = params_w.as_ptr();
    info.n_show = SW_SHOWNORMAL;

    // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call.
    let started = unsafe { ShellExecuteExW(&mut info) };
    if com_owned {
        unsafe { CoUninitialize() };
    }
    if started == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return Err(ElevationError::Failed(format!(
            "无法以普通权限重启本程序（错误码 {code}）"
        )));
    }
    // Explorer may hand the command to an already-running shell process and
    // leave h_process null; that is still a successful launch.
    if !info.h_process.is_null() {
        unsafe { CloseHandle(info.h_process) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn launch_normal_visible(_program: &std::path::Path) -> Result<(), ElevationError> {
    Ok(())
}

/// Hidden helper mode: `--mode-switch-relaunch <admin|normal> <parent_pid>`.
///
/// The instance whose privilege mode is changing must close before the new
/// copy can own the single-instance loopback port, but a process cannot launch
/// its own replacement after it has exited. A detached helper bridges that
/// gap: it waits for the old process to disappear and the port to be freed,
/// then starts the new instance in the requested privilege mode. If the UAC
/// prompt is declined it falls back to a normal launch so the program never
/// silently vanishes.
#[cfg(windows)]
pub fn run_mode_switch_relaunch(mode: &str, parent_pid: u32) -> i32 {
    use std::time::Duration;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32)
            -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;

    if parent_pid != 0 {
        let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, parent_pid) };
        if !handle.is_null() {
            unsafe {
                WaitForSingleObject(handle, 20_000);
                CloseHandle(handle);
            }
        }
    }
    // Wait until the single-instance listener has actually been released;
    // otherwise the new copy would just forward to the old (closing) window.
    for _ in 0..60 {
        if std::net::TcpListener::bind(("127.0.0.1", crate::single_instance::PORT)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Ok(exe) = std::env::current_exe() else {
        return 1;
    };
    let target = if mode.eq_ignore_ascii_case("admin") {
        PrivilegeMode::Admin
    } else {
        PrivilegeMode::Normal
    };
    let result = match target {
        PrivilegeMode::Admin => match shell_execute_runas_visible_now(&exe, "") {
            Ok(()) => Ok(()),
            // UAC declined: keep the program usable in normal mode instead of
            // leaving the person with no window at all.
            Err(ElevationError::Cancelled) => launch_normal_visible(&exe),
            Err(e) => Err(e),
        },
        PrivilegeMode::Normal => launch_normal_visible(&exe),
    };
    match result {
        Ok(()) => 0,
        Err(_) => match std::process::Command::new(&exe).spawn() {
            Ok(_) => 0,
            Err(_) => 2,
        },
    }
}

#[cfg(not(windows))]
pub fn run_mode_switch_relaunch(_mode: &str, _parent_pid: u32) -> i32 {
    0
}

/// Spawn the detached relaunch helper. Returns `Err` only if the helper could
/// not be started, in which case the caller should keep the current window.
#[cfg(windows)]
pub fn spawn_mode_switch_helper(mode: PrivilegeMode) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let exe = std::env::current_exe()?;
    let mode = match mode {
        PrivilegeMode::Admin => "admin",
        PrivilegeMode::Normal => "normal",
    };
    Command::new(&exe)
        .args([
            "--mode-switch-relaunch",
            mode,
            &std::process::id().to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()?;
    Ok(())
}

#[cfg(not(windows))]
pub fn spawn_mode_switch_helper(_mode: PrivilegeMode) -> std::io::Result<()> {
    Ok(())
}

/// Start `program` elevated with `runas`, wait for it to exit and return its
/// exit code.
#[cfg(windows)]
fn shell_execute_runas_wait(
    program: &std::path::Path,
    parameters: &str,
) -> Result<u32, ElevationError> {
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(handle: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    const INFINITE: u32 = 0xFFFF_FFFF;
    const WAIT_OBJECT_0: u32 = 0;

    let handle = shell_execute_runas_start(program, parameters)?;
    // SAFETY: h_process is a valid process handle from ShellExecuteExW.
    unsafe {
        let wait = WaitForSingleObject(handle, INFINITE);
        let mut exit_code = 0u32;
        let got = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        if wait != WAIT_OBJECT_0 || got == 0 {
            Err(ElevationError::Failed("等待管理员进程结束失败".into()))
        } else {
            Ok(exit_code)
        }
    }
}

/// Run `job` through an elevated copy of this program and wait for the answer.
/// Blocking: call it on a worker thread.
#[cfg(windows)]
pub fn run_elevated_job(job: &ElevatedJob) -> Result<ElevatedOutcome, ElevationError> {
    let exe = std::env::current_exe()
        .map_err(|e| ElevationError::Failed(format!("找不到本程序的位置：{e}")))?;
    let (request_path, result_path) = temp_paths();
    let json = serde_json::to_string(job)
        .map_err(|e| ElevationError::Failed(format!("无法写入提权任务：{e}")))?;
    std::fs::write(&request_path, json)
        .map_err(|e| ElevationError::Failed(format!("无法写入提权任务文件：{e}")))?;
    let _ = std::fs::remove_file(&result_path);

    let params = format!(
        "--elevated-copy {} {}",
        quote_arg(&request_path.to_string_lossy()),
        quote_arg(&result_path.to_string_lossy())
    );
    let launched = shell_execute_runas_wait(&exe, &params);

    let outcome = match launched {
        Ok(exit_code) => {
            let text = std::fs::read_to_string(&result_path).ok();
            match text.and_then(|t| serde_json::from_str::<ElevatedOutcome>(&t).ok()) {
                Some(outcome) => Ok(outcome),
                None => Err(ElevationError::Failed(format!(
                    "管理员进程没有返回结果（退出码 {exit_code}）"
                ))),
            }
        }
        Err(e) => Err(e),
    };

    // The two temp files are ours alone.
    let _ = std::fs::remove_file(&request_path);
    let _ = std::fs::remove_file(&result_path);
    outcome
}

#[cfg(not(windows))]
pub fn run_elevated_job(_job: &ElevatedJob) -> Result<ElevatedOutcome, ElevationError> {
    Err(ElevationError::Failed(
        "只有 Windows 才能以管理员身份重试。".into(),
    ))
}

/// Entry point of `DirectoryFile.exe --elevated-copy <job> <result>`.
///
/// Runs the operation described by the job file and writes the outcome to the
/// result file. Accepts the older bare `TransferRequest` format as well so a
/// queued job written by an earlier build remains readable. Returns the process
/// exit code (0 when the result was written, non-zero when the helper itself
/// could not do its job).
pub fn run_elevated_child(request_path: &str, result_path: &str) -> i32 {
    let Ok(text) = std::fs::read_to_string(request_path) else {
        return 2;
    };
    let job: ElevatedJob = match serde_json::from_str::<ElevatedJob>(&text) {
        Ok(job) => job,
        Err(_) => match serde_json::from_str::<TransferRequest>(&text) {
            Ok(req) => ElevatedJob::Transfer(req),
            Err(_) => return 2,
        },
    };
    let report = job.execute();
    let Ok(json) = serde_json::to_string(&report) else {
        return 3;
    };
    // Write beside the target and rename into place so the parent never sees
    // a half-written answer.
    let partial = PathBuf::from(format!("{result_path}.part"));
    if std::fs::write(&partial, json).is_err() {
        return 3;
    }
    if std::fs::rename(&partial, result_path).is_err() {
        let _ = std::fs::remove_file(&partial);
        return 3;
    }
    0
}

/// Build the request the helper expects. Kept here so both sides agree.
pub fn request(items: Vec<PathBuf>, dest: PathBuf, moving: bool, policy: ConflictPolicy) -> TransferRequest {
    TransferRequest {
        items,
        dest,
        moving,
        policy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_the_windows_runtime() {
        assert_eq!(quote_arg(r"C:\Temp\job.json"), r#""C:\Temp\job.json""#);
        assert_eq!(quote_arg(r"C:\My Files\job.json"), r#""C:\My Files\job.json""#);
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_arg(r"C:\with space\"), r#""C:\with space\\""#);
        assert_eq!(quote_arg(r"C:\with space\\"), r#""C:\with space\\\\""#);
        assert_eq!(quote_arg(""), r#""""#);
    }

    #[test]
    fn mode_switch_request_is_consumed_once_and_keeps_its_mode() {
        let _ = std::fs::remove_file(relaunch_marker());
        assert_eq!(take_mode_switch_request(), None);
        request_mode_switch(PrivilegeMode::Admin).unwrap();
        assert_eq!(take_mode_switch_request(), Some(PrivilegeMode::Admin));
        assert_eq!(take_mode_switch_request(), None);
        request_mode_switch(PrivilegeMode::Normal).unwrap();
        assert_eq!(take_mode_switch_request(), Some(PrivilegeMode::Normal));
        assert_eq!(take_mode_switch_request(), None);
    }

    #[test]
    fn only_os_error_five_counts_as_permission_denied() {
        assert!(crate::ops::is_permission_denied(&std::io::Error::from_raw_os_error(5)));
        assert!(crate::ops::is_permission_denied(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
        assert!(!crate::ops::is_permission_denied(&std::io::Error::from_raw_os_error(2)));
        assert!(!crate::ops::is_permission_denied(&std::io::Error::from_raw_os_error(32)));
    }

    /// The hidden `--elevated-copy` mode does the work the ordinary copy does
    /// and reports it through the result file, including a failed item.
    #[test]
    fn the_elevated_helper_copies_and_reports_through_the_result_file() {
        let dir = std::env::temp_dir().join(format!(
            "filepilot-elevated-child-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src_dir = dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("pcmgr_console.exe");
        std::fs::write(&src, b"binary").unwrap();
        let missing = src_dir.join("gone.txt");
        let dest = dir.join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let req = request(vec![src.clone(), missing], dest.clone(), false, ConflictPolicy::Replace);
        let req_path = dir.join("job.json");
        let res_path = dir.join("result.json");
        std::fs::write(&req_path, serde_json::to_string(&ElevatedJob::Transfer(req)).unwrap())
            .unwrap();

        let code = run_elevated_child(
            req_path.to_str().unwrap(),
            res_path.to_str().unwrap(),
        );
        assert_eq!(code, 0, "the helper should write its result");
        assert_eq!(
            std::fs::read(dest.join("pcmgr_console.exe")).unwrap(),
            b"binary"
        );
        let outcome: ElevatedOutcome =
            serde_json::from_str(&std::fs::read_to_string(&res_path).unwrap()).unwrap();
        assert_eq!(outcome.ok, 1);
        assert_eq!(outcome.failed.len(), 1, "{:?}", outcome.failed);
        assert!(outcome.failed[0].contains("gone.txt"));
        assert!(!outcome.cancelled);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bare `TransferRequest` job written by an older build is still valid.
    #[test]
    fn the_elevated_helper_accepts_the_legacy_transfer_request_format() {
        let dir = std::env::temp_dir().join(format!(
            "filepilot-elevated-legacy-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.txt");
        let dest = dir.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(&src, b"hello").unwrap();
        let req = request(vec![src.clone()], dest.clone(), false, ConflictPolicy::Replace);
        let req_path = dir.join("job.json");
        let res_path = dir.join("result.json");
        std::fs::write(&req_path, serde_json::to_string(&req).unwrap()).unwrap();

        assert_eq!(run_elevated_child(req_path.to_str().unwrap(), res_path.to_str().unwrap()), 0);
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"hello");
        let outcome: ElevatedOutcome =
            serde_json::from_str(&std::fs::read_to_string(&res_path).unwrap()).unwrap();
        assert_eq!(outcome.ok, 1);
        assert!(outcome.failed.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Elevated delete (to bin and permanent) and rename go through the same
    /// helper protocol and report their results.
    #[test]
    fn the_elevated_helper_deletes_and_renames() {
        let dir = std::env::temp_dir().join(format!(
            "filepilot-elevated-delete-rename-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("gone.txt");
        let keep = dir.join("keep.txt");
        let renamed = dir.join("new.txt");
        std::fs::write(&gone, b"gone").unwrap();
        std::fs::write(&keep, b"keep").unwrap();

        let req_path = dir.join("job.json");
        let res_path = dir.join("result.json");

        let job = ElevatedJob::Delete {
            items: vec![gone.clone()],
            permanent: true,
        };
        std::fs::write(&req_path, serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(run_elevated_child(req_path.to_str().unwrap(), res_path.to_str().unwrap()), 0);
        assert!(!gone.exists());
        let outcome: ElevatedOutcome =
            serde_json::from_str(&std::fs::read_to_string(&res_path).unwrap()).unwrap();
        assert_eq!(outcome.ok, 1);
        assert!(outcome.failed.is_empty());

        let job = ElevatedJob::Rename {
            from: keep.clone(),
            to: renamed.clone(),
        };
        std::fs::write(&req_path, serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(run_elevated_child(req_path.to_str().unwrap(), res_path.to_str().unwrap()), 0);
        assert!(!keep.exists());
        assert_eq!(std::fs::read(&renamed).unwrap(), b"keep");
        let outcome: ElevatedOutcome =
            serde_json::from_str(&std::fs::read_to_string(&res_path).unwrap()).unwrap();
        assert_eq!(outcome.ok, 1);
        assert!(outcome.failed.is_empty());

        // Never overwrite an existing target during an elevated rename.
        let existing = dir.join("existing.txt");
        std::fs::write(&existing, b"old").unwrap();
        let job = ElevatedJob::Rename {
            from: renamed.clone(),
            to: existing.clone(),
        };
        std::fs::write(&req_path, serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(run_elevated_child(req_path.to_str().unwrap(), res_path.to_str().unwrap()), 0);
        assert_eq!(std::fs::read(&existing).unwrap(), b"old");
        assert_eq!(std::fs::read(&renamed).unwrap(), b"keep");
        let outcome: ElevatedOutcome =
            serde_json::from_str(&std::fs::read_to_string(&res_path).unwrap()).unwrap();
        assert_eq!(outcome.ok, 0);
        assert_eq!(outcome.failed.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Delete and rename jobs produce their own dialog text and item list so
    /// the elevation prompt never claims a delete is a copy.
    #[test]
    fn elevated_jobs_describe_delete_and_rename_for_the_dialog() {
        let item = PathBuf::from(r"C:\Program Files\demo\locked.exe");
        let target = PathBuf::from(r"C:\Program Files\demo\new.exe");

        let recycle = ElevatedJob::Delete {
            items: vec![item.clone()],
            permanent: false,
        };
        let permanent = ElevatedJob::Delete {
            items: vec![item.clone()],
            permanent: true,
        };
        let rename = ElevatedJob::Rename {
            from: item.clone(),
            to: target.clone(),
        };

        assert_eq!(recycle.paths(), vec![item.clone()]);
        assert_eq!(permanent.paths(), vec![item.clone()]);
        assert_eq!(rename.paths(), vec![item.clone()]);
        assert!(recycle.message().contains("删除"));
        assert!(permanent.message().contains("永久删除"));
        assert!(rename.message().contains("new.exe"));
        assert!(!recycle.message().contains("复制"));
        assert!(!rename.message().contains("复制"));
        assert!(!recycle.label().is_empty());
        assert!(!rename.label().is_empty());

        // Job files are self-describing and round-trip through serde.
        for job in [recycle, permanent, rename] {
            let json = serde_json::to_string(&job).unwrap();
            let back: ElevatedJob = serde_json::from_str(&json).unwrap();
            assert_eq!(back.paths(), job.paths());
            assert_eq!(back.message(), job.message());
        }
    }
}
