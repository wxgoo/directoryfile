//! WizTree-inspired disk space analysis engine (pure Rust, cross-platform).
//!
//! A scan produces a flat, parent-linked [`UsageSnapshot`] in which entry ids
//! always increase from parent to child. That invariant lets both the initial
//! parallel scan and a later partial rescan roll up folder totals in one
//! reverse pass, without holding a lock while walking ancestor chains.
//!
//! Everything here is independent of egui so the scanner, the expression
//! filter, duplicate detection and CSV export can be unit-tested headlessly
//! and reused by the `--scan` command-line mode.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

#[cfg(windows)]
#[repr(C)]
struct ByHandleFileInformation {
    dw_file_attributes: u32,
    ft_creation_time: i64,
    ft_last_access_time: i64,
    ft_last_write_time: i64,
    dw_volume_serial_number: u32,
    dw_file_size_high: u32,
    dw_file_size_low: u32,
    n_number_of_links: u32,
    n_file_index_high: u32,
    n_file_index_low: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCompressedFileSizeW(lpFileName: *const u16, lpFileSizeHigh: *mut u32) -> u32;
    fn CreateFileW(
        lpFileName: *const u16,
        dwDesiredAccess: u32,
        dwShareMode: u32,
        lpSecurityAttributes: *const std::ffi::c_void,
        dwCreationDisposition: u32,
        dwFlagsAndAttributes: u32,
        hTemplateFile: isize,
    ) -> isize;
    fn GetFileInformationByHandle(
        hFile: isize,
        lpFileInformation: *mut ByHandleFileInformation,
    ) -> i32;
    fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
}

// ------------------------------------------------------------------ data model

/// One file or folder in a disk-usage snapshot.
#[derive(Clone, Debug)]
pub struct UsageEntry {
    pub parent: Option<usize>,
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// Logical size of this entry alone (0 for directories).
    pub own_size: u64,
    /// Allocated size of this entry alone (0 for directories).
    pub own_allocated: u64,
    /// Logical size of the whole subtree (rolled up).
    pub size: u64,
    /// Allocated size of the whole subtree (rolled up).
    pub allocated: u64,
    /// Last modified time, Unix seconds.
    pub modified: u64,
    /// Number of files in the subtree (0 for a file itself).
    pub files: u64,
    /// A second hard link to the same inode; excluded from totals.
    pub hardlink_duplicate: bool,
}

impl UsageEntry {
    /// Lower-case extension without the dot; empty for folders and dotfiles.
    pub fn ext(&self) -> String {
        if self.is_dir {
            return String::new();
        }
        self.name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default()
    }
}

/// Immutable result of one scan (or one partial rescan of a subtree).
#[derive(Clone, Debug)]
pub struct UsageSnapshot {
    pub root: PathBuf,
    pub entries: Vec<UsageEntry>,
    pub scanned_dirs: usize,
    pub scanned_files: usize,
    pub errors: usize,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

impl UsageSnapshot {
    pub fn total_size(&self) -> u64 {
        self.entries.first().map(|e| e.size).unwrap_or(0)
    }

    pub fn total_allocated(&self) -> u64 {
        self.entries.first().map(|e| e.allocated).unwrap_or(0)
    }

    pub fn total_files(&self) -> u64 {
        self.entries.first().map(|e| e.files).unwrap_or(0)
    }

    /// Direct children of `parent`, in ascending id order.
    pub fn children(&self, parent: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if e.parent == Some(parent) {
                out.push(i);
            }
        }
        out
    }

    /// All descendants of `parent` (not including `parent` itself).
    pub fn descendants(&self, parent: usize) -> Vec<usize> {
        let mut children = vec![parent];
        let mut out = Vec::new();
        while let Some(p) = children.pop() {
            for (i, e) in self.entries.iter().enumerate() {
                if e.parent == Some(p) {
                    out.push(i);
                    children.push(i);
                }
            }
        }
        out
    }

    /// Ancestor chain from `id` up to (and including) the root.
    pub fn ancestors(&self, id: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = Some(id);
        while let Some(i) = cur {
            out.push(i);
            cur = self.entries.get(i).and_then(|e| e.parent);
        }
        out
    }

    /// Roll up `own_size` / `own_allocated` / file counts along the parent chain.
    ///
    /// Parent ids are always smaller than child ids, so one reverse pass is
    /// enough. Called once after the parallel scan and after a partial rescan.
    pub fn recompute_totals(&mut self) {
        for e in &mut self.entries {
            e.size = if e.is_dir { 0 } else { e.own_size };
            e.allocated = if e.is_dir {
                0
            } else {
                e.own_allocated
            };
            e.files = if e.is_dir { 0 } else { 1 };
        }
        for i in (0..self.entries.len()).rev() {
            let (size, allocated, files, parent) = {
                let e = &self.entries[i];
                (e.size, e.allocated, e.files, e.parent)
            };
            if let Some(p) = parent {
                if p < self.entries.len() {
                    self.entries[p].size = self.entries[p].size.saturating_add(size);
                    self.entries[p].allocated = self.entries[p].allocated.saturating_add(allocated);
                    self.entries[p].files = self.entries[p].files.saturating_add(files);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// WizTree-style exclude patterns (`|` for OR, quotes for spaces).
    pub exclude: String,
    /// Optional depth limit (0 = root only).
    pub max_depth: Option<usize>,
    /// Worker thread count (0 = automatic).
    pub threads: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            exclude: String::new(),
            max_depth: None,
            threads: 0,
        }
    }
}

pub enum ScanEvent {
    Progress {
        dirs: usize,
        files: usize,
        bytes: u64,
        current: String,
    },
    Done(UsageSnapshot),
}

pub struct ScanHandle {
    pub rx: Receiver<ScanEvent>,
    pub cancel: Arc<AtomicBool>,
}

impl ScanHandle {
    /// Stop the background scan; the worker exits at its next directory.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct FileKey {
    dev: u64,
    id: u64,
}

struct DirTask {
    parent: usize,
    path: PathBuf,
    depth: usize,
}

struct Shared {
    root: PathBuf,
    exclude: ExcludeFilter,
    max_depth: Option<usize>,
    cancel: Arc<AtomicBool>,
    seen: Mutex<HashSet<FileKey>>,
    entries: Mutex<Vec<UsageEntry>>,
    queue: Mutex<Vec<DirTask>>,
    cv: Condvar,
    active: AtomicUsize,
    dirs: AtomicUsize,
    files: AtomicUsize,
    bytes: AtomicU64,
    errors: AtomicUsize,
    tx: Mutex<Sender<ScanEvent>>,
}

/// Start a parallel scan of `root`. Returns immediately with a handle whose
/// receiver emits progress updates and finally [`ScanEvent::Done`].
pub fn start_scan(root: PathBuf, opts: ScanOptions) -> ScanHandle {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let threads = if opts.threads > 0 {
        opts.threads.clamp(1, 16)
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8)
    };
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_string_lossy().into_owned());
    let root_entry = UsageEntry {
        parent: None,
        path: root.clone(),
        name: root_name,
        is_dir: true,
        own_size: 0,
        own_allocated: 0,
        size: 0,
        allocated: 0,
        modified: 0,
        files: 0,
        hardlink_duplicate: false,
    };
    let sh = Arc::new(Shared {
        exclude: ExcludeFilter::parse(&opts.exclude),
        max_depth: opts.max_depth,
        cancel: cancel.clone(),
        seen: Mutex::new(HashSet::new()),
        entries: Mutex::new(vec![root_entry]),
        queue: Mutex::new(vec![DirTask {
            parent: 0,
            path: root.clone(),
            depth: 0,
        }]),
        cv: Condvar::new(),
        active: AtomicUsize::new(1),
        dirs: AtomicUsize::new(0),
        files: AtomicUsize::new(0),
        bytes: AtomicU64::new(0),
        errors: AtomicUsize::new(0),
        tx: Mutex::new(tx),
        root,
    });

    let started = Instant::now();
    // The scope lives on a detached thread so `start_scan` really returns
    // immediately; the UI polls `rx` for progress and the final snapshot.
    std::thread::spawn(move || {
        std::thread::scope(|s| {
            let mut workers = Vec::with_capacity(threads);
            for _ in 0..threads {
                let sh = sh.clone();
                workers.push(s.spawn(move || worker(&sh)));
            }
            let sh_done = sh.clone();
            s.spawn(move || {
                for w in workers {
                    let _ = w.join();
                }
                let mut entries = sh_done
                    .entries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let mut snapshot = UsageSnapshot {
                    root: sh_done.root.clone(),
                    entries: Vec::new(),
                    scanned_dirs: sh_done.dirs.load(Ordering::Relaxed),
                    scanned_files: sh_done.files.load(Ordering::Relaxed),
                    errors: sh_done.errors.load(Ordering::Relaxed),
                    cancelled: sh_done.cancel.load(Ordering::Relaxed),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                };
                std::mem::swap(&mut snapshot.entries, &mut entries);
                snapshot.recompute_totals();
                let _ = sh_done
                    .tx
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(ScanEvent::Done(snapshot));
            });
        });
    });

    ScanHandle { rx, cancel }
}

fn worker(sh: &Arc<Shared>) {
    loop {
        let task = {
            let mut q = sh.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if sh.cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(t) = q.pop() {
                    break t;
                }
                if sh.active.load(Ordering::Relaxed) == 0 {
                    return;
                }
                q = sh
                    .cv
                    .wait_timeout(q, std::time::Duration::from_millis(100))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        if sh.cancel.load(Ordering::Relaxed) {
            sh.active.fetch_sub(1, Ordering::Relaxed);
            sh.cv.notify_all();
            return;
        }
        let rd = match fs::read_dir(&task.path) {
            Ok(rd) => rd,
            Err(_) => {
                sh.errors.fetch_add(1, Ordering::Relaxed);
                sh.active.fetch_sub(1, Ordering::Relaxed);
                sh.cv.notify_all();
                continue;
            }
        };
        sh.dirs.fetch_add(1, Ordering::Relaxed);
        let mut spawned = Vec::new();
        for item in rd.flatten() {
            if sh.cancel.load(Ordering::Relaxed) {
                break;
            }
            let path = item.path();
            let name = item
                .file_name()
                .to_string_lossy()
                .into_owned();
            let rel = path
                .strip_prefix(&sh.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_string();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => {
                    sh.errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            };
            let is_dir = meta.is_dir();
            if sh.exclude.matches(&path.to_string_lossy(), &rel, &name, is_dir) {
                continue;
            }
            let modified = modified_secs(&meta);
            if is_dir {
                if sh.max_depth.is_some_and(|d| task.depth >= d) {
                    continue;
                }
                let mut entries = sh.entries.lock().unwrap_or_else(|e| e.into_inner());
                let id = entries.len();
                entries.push(UsageEntry {
                    parent: Some(task.parent),
                    path: path.clone(),
                    name,
                    is_dir: true,
                    own_size: 0,
                    own_allocated: 0,
                    size: 0,
                    allocated: 0,
                    modified,
                    files: 0,
                    hardlink_duplicate: false,
                });
                drop(entries);
                spawned.push(DirTask {
                    parent: id,
                    path,
                    depth: task.depth + 1,
                });
            } else {
                let logical = meta.len();
                let allocated = allocated_size(&path, &meta);
                let mut duplicate = false;
                if logical > 0 {
                    let (links, key) = file_identity(&path, &meta);
                    if links > 1 {
                        if let Some(key) = key {
                            let mut seen = sh.seen.lock().unwrap_or_else(|e| e.into_inner());
                            if !seen.insert(key) {
                                duplicate = true;
                            }
                        }
                    }
                }
                let (own_size, own_allocated) = if duplicate {
                    (0, 0)
                } else {
                    (logical, allocated)
                };
                let mut entries = sh.entries.lock().unwrap_or_else(|e| e.into_inner());
                entries.push(UsageEntry {
                    parent: Some(task.parent),
                    path,
                    name,
                    is_dir: false,
                    own_size,
                    own_allocated,
                    size: own_size,
                    allocated: own_allocated,
                    modified,
                    files: 1,
                    hardlink_duplicate: duplicate,
                });
                drop(entries);
                sh.files.fetch_add(1, Ordering::Relaxed);
                sh.bytes.fetch_add(own_size, Ordering::Relaxed);
            }
        }
        if !spawned.is_empty() {
            sh.active.fetch_add(spawned.len(), Ordering::Relaxed);
            {
                let mut q = sh.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.extend(spawned);
            }
            sh.cv.notify_all();
        }
        if sh.dirs.load(Ordering::Relaxed) % 32 == 0 {
            let _ = sh.tx.lock().unwrap_or_else(|e| e.into_inner()).send(
                ScanEvent::Progress {
                    dirs: sh.dirs.load(Ordering::Relaxed),
                    files: sh.files.load(Ordering::Relaxed),
                    bytes: sh.bytes.load(Ordering::Relaxed),
                    current: task.path.to_string_lossy().into_owned(),
                },
            );
        }
        sh.active.fetch_sub(1, Ordering::Relaxed);
        sh.cv.notify_all();
    }
}

#[cfg(unix)]
fn allocated_size(_path: &Path, meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks().saturating_mul(512)
}

#[cfg(windows)]
fn allocated_size(path: &Path, meta: &fs::Metadata) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == u32::MAX {
        meta.len()
    } else {
        ((high as u64) << 32) | (low as u64)
    }
}

#[cfg(not(any(unix, windows)))]
fn allocated_size(_path: &Path, meta: &fs::Metadata) -> u64 {
    meta.len()
}

/// Hard-link identity. On Windows the stable `MetadataExt` does not expose
/// link counts or file ids, so only large files (>= 4 MB, where duplicates
/// actually matter) are queried through `GetFileInformationByHandle`.
#[cfg(unix)]
fn file_identity(_path: &Path, meta: &fs::Metadata) -> (u64, Option<FileKey>) {
    use std::os::unix::fs::MetadataExt;
    (
        meta.nlink(),
        Some(FileKey {
            dev: meta.dev(),
            id: meta.ino(),
        }),
    )
}

#[cfg(windows)]
fn file_identity(path: &Path, meta: &fs::Metadata) -> (u64, Option<FileKey>) {
    use std::os::windows::ffi::OsStrExt;
    const INVALID_HANDLE: isize = -1;
    if meta.len() < 4 * 1024 * 1024 {
        return (1, None);
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            7, // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
            std::ptr::null(),
            3,           // OPEN_EXISTING
            0x0200_0000, // FILE_FLAG_BACKUP_SEMANTICS
            0,
        )
    };
    if handle == INVALID_HANDLE {
        return (1, None);
    }
    let mut info = ByHandleFileInformation {
        dw_file_attributes: 0,
        ft_creation_time: 0,
        ft_last_access_time: 0,
        ft_last_write_time: 0,
        dw_volume_serial_number: 0,
        dw_file_size_high: 0,
        dw_file_size_low: 0,
        n_number_of_links: 0,
        n_file_index_high: 0,
        n_file_index_low: 0,
    };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) } != 0;
    unsafe { CloseHandle(handle as *mut std::ffi::c_void) };
    if !ok {
        return (1, None);
    }
    let key = FileKey {
        dev: info.dw_volume_serial_number as u64,
        id: ((info.n_file_index_high as u64) << 32) | (info.n_file_index_low as u64),
    };
    (info.n_number_of_links as u64, Some(key))
}

#[cfg(not(any(unix, windows)))]
fn file_identity(_path: &Path, _meta: &fs::Metadata) -> (u64, Option<FileKey>) {
    (1, None)
}

#[cfg(unix)]
fn modified_secs(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.mtime().max(0) as u64
}

#[cfg(windows)]
fn modified_secs(meta: &fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    // FILETIME is 100 ns ticks since 1601-01-01.
    ((meta.last_write_time() / 10_000_000) as i64 - 11_644_473_600).max(0) as u64
}

#[cfg(not(any(unix, windows)))]
fn modified_secs(_meta: &fs::Metadata) -> u64 {
    0
}

// ------------------------------------------------------------- pattern helpers

/// Split on `sep` unless inside double quotes; keeps the quotes so callers can
/// tell a forced literal from a pattern.
pub(crate) fn split_outside_quotes(input: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in input.chars() {
        if ch == '"' {
            quoted = !quoted;
            cur.push(ch);
        } else if ch == sep && !quoted {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_string());
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

/// Case-insensitive `*` / `?` wildcard match (linear backtracking).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            match_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// WizTree's scan-time exclude filter: `|` separates OR patterns, quotes allow
/// spaces, a trailing slash means "this directory and everything below it".
#[derive(Clone, Debug, Default)]
pub struct ExcludeFilter {
    patterns: Vec<String>,
}

impl ExcludeFilter {
    pub fn parse(input: &str) -> Self {
        let patterns = split_outside_quotes(input, '|')
            .into_iter()
            .map(|s| unquote(&s).to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        Self { patterns }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn matches(&self, full: &str, rel: &str, name: &str, is_dir: bool) -> bool {
        let full_l = full.to_lowercase();
        let name_l = name.to_lowercase();
        let full_slash = full_l.replace('\\', "/");
        let rel_slash = rel.to_lowercase().replace('\\', "/");
        for p in &self.patterns {
            let pat = p.replace('\\', "/");
            if pat.ends_with('/') {
                let prefix = pat.trim_end_matches('/');
                if is_dir
                    && (full_slash == prefix
                        || full_slash.starts_with(&format!("{prefix}/"))
                        || rel_slash.starts_with(prefix))
                {
                    return true;
                }
                continue;
            }
            if pat.contains('*') || pat.contains('?') {
                if glob_match(&pat, &full_slash)
                    || glob_match(&pat, &rel.to_lowercase().replace('\\', "/"))
                    || glob_match(&pat, &name_l)
                {
                    return true;
                }
            } else if full_slash.contains(&pat) || rel_slash.contains(&pat) {
                return true;
            }
        }
        false
    }
}

// -------------------------------------------------------------- result filter

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    fn holds<T: Ord>(self, a: T, b: T) -> bool {
        match self {
            Self::Eq => a == b,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
        }
    }

    fn from_prefix(prefix: &str) -> Option<Self> {
        match prefix {
            ">=" => Some(Self::Ge),
            "<=" => Some(Self::Le),
            ">" => Some(Self::Gt),
            "<" => Some(Self::Lt),
            "=" => Some(Self::Eq),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
enum CondKind {
    NameOrPath(String),
    Size(Cmp, u64),
    Allocated(Cmp, u64),
    Date(Cmp, i64),
    NameLen(Cmp, u64),
    PathLen(Cmp, u64),
    IsDir(bool),
    Regex(regex::Regex),
    All,
}

#[derive(Clone, Debug)]
struct Cond {
    neg: bool,
    kind: CondKind,
}

impl Cond {
    fn parse(token: &str) -> Option<Self> {
        let mut tok = token.trim();
        if tok.is_empty() {
            return None;
        }
        let mut neg = false;
        if tok.starts_with('!') {
            neg = true;
            tok = tok[1..].trim_start();
        }
        let forced_literal = tok.len() >= 2 && tok.starts_with('"') && tok.ends_with('"');
        let raw = unquote(tok);
        let low = raw.to_ascii_lowercase();
        let kind = if low == "=folder" || low == "=dir" {
            CondKind::IsDir(true)
        } else if low == "=file" {
            CondKind::IsDir(false)
        } else if let Some(rest) = low.strip_prefix("namelen") {
            let (cmp, val) = split_cmp_value(rest)?;
            CondKind::NameLen(cmp, val.parse().ok()?)
        } else if let Some(rest) = low.strip_prefix("pathlen") {
            let (cmp, val) = split_cmp_value(rest)?;
            CondKind::PathLen(cmp, val.parse().ok()?)
        } else if let Some(rest) = low.strip_prefix('a') {
            if let Some((cmp, val)) = split_cmp_value(rest) {
                CondKind::Allocated(cmp, parse_size(&val)?)
            } else {
                CondKind::NameOrPath(raw)
            }
        } else if let Some((cmp, val)) = split_cmp_value(&low) {
            if let Some(bytes) = parse_size(&val) {
                CondKind::Size(cmp, bytes)
            } else if let Some(secs) = parse_date(&val, val.to_ascii_lowercase().starts_with("now"))
            {
                CondKind::Date(cmp, secs)
            } else {
                CondKind::NameOrPath(raw)
            }
        } else if !forced_literal
            && tok.len() >= 3
            && ((tok.starts_with('/') && tok.ends_with('/'))
                || (tok.starts_with('\\') && tok.ends_with('\\')))
        {
            let expr = &tok[1..tok.len() - 1];
            let re = regex::RegexBuilder::new(expr)
                .case_insensitive(true)
                .build()
                .ok()?;
            CondKind::Regex(re)
        } else {
            CondKind::NameOrPath(raw)
        };
        Some(Self { neg, kind })
    }

    fn matches(&self, entry: &UsageEntry, full_path: &str) -> bool {
        let ok = match &self.kind {
            CondKind::NameOrPath(pat) => {
                let p = pat.to_lowercase();
                let full = full_path.to_lowercase();
                let name = entry.name.to_lowercase();
                if p.contains('/') || p.contains('\\') {
                    if p.contains('*') || p.contains('?') {
                        glob_match(&p.replace('\\', "/"), &full.replace('\\', "/"))
                    } else {
                        full.contains(&p.replace('\\', "/"))
                            || full.contains(&p)
                    }
                } else if p.contains('*') || p.contains('?') {
                    glob_match(&p, &name)
                } else {
                    name.contains(&p)
                }
            }
            CondKind::Size(cmp, v) => cmp.holds(entry.size, *v),
            CondKind::Allocated(cmp, v) => cmp.holds(entry.allocated, *v),
            CondKind::Date(cmp, v) => cmp.holds(entry.modified as i64, *v),
            CondKind::NameLen(cmp, v) => cmp.holds(entry.name.chars().count() as u64, *v),
            CondKind::PathLen(cmp, v) => cmp.holds(full_path.chars().count() as u64, *v),
            CondKind::IsDir(d) => entry.is_dir == *d,
            CondKind::Regex(re) => re.is_match(full_path) || re.is_match(&entry.name),
            CondKind::All => true,
        };
        if self.neg {
            !ok
        } else {
            ok
        }
    }
}

fn split_cmp_value(s: &str) -> Option<(Cmp, String)> {
    for p in [">=", "<=", ">", "<", "="] {
        if let Some(rest) = s.strip_prefix(p) {
            return Some((Cmp::from_prefix(p)?, rest.to_string()));
        }
    }
    None
}

fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches('b');
    let (num, mul): (&str, u64) = if let Some(n) = s.strip_suffix('t') {
        (n, 1u64 << 40)
    } else if let Some(n) = s.strip_suffix('g') {
        (n, 1u64 << 30)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1u64 << 20)
    } else if let Some(n) = s.strip_suffix('k') {
        (n, 1u64 << 10)
    } else {
        (s, 1)
    };
    num.parse::<u64>().ok().and_then(|n| n.checked_mul(mul))
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn parse_date(s: &str, allow_time: bool) -> Option<i64> {
    let s = s.trim();
    let low = s.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("today") {
        let days = if rest.is_empty() {
            0
        } else {
            rest.strip_prefix('-')?.parse::<i64>().ok()?
        };
        let now = chrono::Local::now().date_naive() - chrono::Duration::days(days);
        return Some(now.and_hms_opt(0, 0, 0)?.and_utc().timestamp());
    }
    if let Some(rest) = low.strip_prefix("now") {
        if !allow_time {
            return None;
        }
        let (delta, unit) = if rest.is_empty() {
            (0i64, 60i64)
        } else {
            let sign = if rest.starts_with('+') {
                1
            } else if rest.starts_with('-') {
                -1
            } else {
                return None;
            };
            let body = rest.trim_start_matches(['+', '-']);
            let (num, unit): (&str, i64) = if let Some(n) = body.strip_suffix('h') {
                (n, 3600)
            } else if let Some(n) = body.strip_suffix('s') {
                (n, 1)
            } else {
                (body.trim_end_matches('m'), 60)
            };
            (sign * num.parse::<i64>().ok()?, unit)
        };
        return Some(now_secs() + delta * unit);
    }
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() == 3 {
        let y: i32 = parts[0].parse().ok()?;
        let m: u32 = parts[1].parse().ok()?;
        let d: u32 = parts[2].parse().ok()?;
        return Some(
            chrono::NaiveDate::from_ymd_opt(y, m, d)?
                .and_hms_opt(0, 0, 0)?
                .and_utc()
                .timestamp(),
        );
    }
    None
}

/// WizTree-style expression filter: `|` = OR, spaces = AND, `!` = NOT.
/// Supports size (`>=500m`), allocated (`a>=100m`), dates (`>=today-7`,
/// `>NOW-1h`), `namelen` / `pathlen`, `=folder` / `=file`, `/regex/` and globs.
#[derive(Clone, Debug, Default)]
pub struct ExprFilter {
    groups: Vec<Vec<Cond>>,
}

impl ExprFilter {
    pub fn parse(input: &str) -> Self {
        let groups = split_outside_quotes(input, '|')
            .into_iter()
            .filter_map(|g| {
                let conds: Vec<Cond> = split_outside_quotes(&g, ' ')
                    .into_iter()
                    .filter_map(|tok| Cond::parse(&tok))
                    .collect();
                if conds.is_empty() {
                    None
                } else {
                    Some(conds)
                }
            })
            .collect();
        Self { groups }
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn matches(&self, entry: &UsageEntry, full_path: &str) -> bool {
        if self.groups.is_empty() {
            return true;
        }
        self.groups
            .iter()
            .any(|g| g.iter().all(|c| c.matches(entry, full_path)))
    }
}

// --------------------------------------------------------------- aggregation

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Size,
    Allocated,
    Name,
    Modified,
    Files,
}

pub fn sort_ids(snap: &UsageSnapshot, ids: &mut [usize], key: SortKey, asc: bool) {
    ids.sort_by(|&a, &b| {
        let ea = &snap.entries[a];
        let eb = &snap.entries[b];
        let ord = match key {
            SortKey::Size => ea.size.cmp(&eb.size),
            SortKey::Allocated => ea.allocated.cmp(&eb.allocated),
            SortKey::Name => ea.name.to_lowercase().cmp(&eb.name.to_lowercase()),
            SortKey::Modified => ea.modified.cmp(&eb.modified),
            SortKey::Files => ea.files.cmp(&eb.files),
        };
        // Folders before files at equal size keeps the tree readable.
        let ord = if ord == std::cmp::Ordering::Equal {
            ea.is_dir.cmp(&eb.is_dir).reverse()
        } else {
            ord
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
}

/// Top `n` files by logical size that satisfy `filter`.
pub fn top_files(snap: &UsageSnapshot, n: usize, filter: &ExprFilter) -> Vec<usize> {
    let mut ids: Vec<usize> = snap
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            !e.is_dir
                && !e.hardlink_duplicate
                && e.own_size > 0
                && filter.matches(e, &e.path.to_string_lossy())
        })
        .map(|(i, _)| i)
        .collect();
    sort_ids(snap, &mut ids, SortKey::Size, false);
    ids.truncate(n);
    ids
}

#[derive(Clone, Debug)]
pub struct ExtStat {
    pub ext: String,
    pub size: u64,
    pub allocated: u64,
    pub files: usize,
}

/// Aggregate file bytes by lower-case extension, largest first.
pub fn by_extension(snap: &UsageSnapshot) -> Vec<ExtStat> {
    let mut map: HashMap<String, ExtStat> = HashMap::new();
    for e in &snap.entries {
        if e.is_dir || e.hardlink_duplicate {
            continue;
        }
        let ext = if e.ext().is_empty() {
            "(no ext)".to_string()
        } else {
            format!(".{}", e.ext())
        };
        let stat = map.entry(ext.clone()).or_insert_with(|| ExtStat {
            ext,
            size: 0,
            allocated: 0,
            files: 0,
        });
        stat.size = stat.size.saturating_add(e.own_size);
        stat.allocated = stat.allocated.saturating_add(e.own_allocated);
        stat.files += 1;
    }
    let mut out: Vec<ExtStat> = map.into_values().collect();
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.ext.cmp(&b.ext)));
    out
}

// --------------------------------------------------------- duplicate detection

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DuplicateMode {
    /// WizTree's default: same name and size.
    NameSize,
    /// Same name, size and modification time.
    NameSizeDate,
    /// Name+size candidates confirmed with a SHA-256 content hash.
    ContentHash,
}

#[derive(Clone, Debug)]
pub struct DuplicateGroup {
    pub name: String,
    pub size: u64,
    pub modified: u64,
    pub ids: Vec<usize>,
    /// Bytes that could be reclaimed by keeping one copy.
    pub wasted: u64,
}

pub fn find_duplicates(
    snap: &UsageSnapshot,
    mode: DuplicateMode,
    cancel: Option<&AtomicBool>,
) -> Vec<DuplicateGroup> {
    let mut by_key: HashMap<(String, u64, u64), Vec<usize>> = HashMap::new();
    for (i, e) in snap.entries.iter().enumerate() {
        if e.is_dir || e.hardlink_duplicate || e.own_size == 0 {
            continue;
        }
        let date = if mode == DuplicateMode::NameSizeDate || mode == DuplicateMode::ContentHash {
            e.modified
        } else {
            0
        };
        by_key
            .entry((e.name.to_lowercase(), e.own_size, date))
            .or_default()
            .push(i);
    }
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for ((name, size, modified), mut ids) in by_key {
        if ids.len() < 2 {
            continue;
        }
        if mode == DuplicateMode::ContentHash {
            let mut by_hash: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
            for id in ids {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return groups;
                }
                if let Some(h) = sha256_file(&snap.entries[id].path) {
                    by_hash.entry(h).or_default().push(id);
                }
            }
            for hashed in by_hash.into_values() {
                if hashed.len() > 1 {
                    groups.push(DuplicateGroup {
                        name: snap.entries[hashed[0]].name.clone(),
                        size,
                        modified,
                        wasted: size.saturating_mul((hashed.len() - 1) as u64),
                        ids: hashed,
                    });
                }
            }
            continue;
        }
        ids.sort_by_key(|&i| snap.entries[i].path.to_string_lossy().to_lowercase());
        groups.push(DuplicateGroup {
            name,
            size,
            modified,
            wasted: size.saturating_mul((ids.len() - 1) as u64),
            ids,
        });
    }
    groups.sort_by(|a, b| b.wasted.cmp(&a.wasted));
    groups
}

// ------------------------------------------------------------------- SHA-256

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total: 0,
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        let mut rest = data;
        if self.buf_len > 0 {
            let n = (64 - self.buf_len).min(rest.len());
            self.buf[self.buf_len..self.buf_len + n].copy_from_slice(&rest[..n]);
            self.buf_len += n;
            rest = &rest[n..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while rest.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&rest[..64]);
            self.compress(&block);
            rest = &rest[64..];
        }
        if !rest.is_empty() {
            self.buf[..rest.len()].copy_from_slice(rest);
            self.buf_len = rest.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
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
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let add = |x: u32, y: u32| x.wrapping_add(y);
        self.state[0] = add(self.state[0], a);
        self.state[1] = add(self.state[1], b);
        self.state[2] = add(self.state[2], c);
        self.state[3] = add(self.state[3], d);
        self.state[4] = add(self.state[4], e);
        self.state[5] = add(self.state[5], f);
        self.state[6] = add(self.state[6], g);
        self.state[7] = add(self.state[7], h);
    }

    fn finalize(mut self) -> [u8; 32] {
        let bits = self.total.wrapping_mul(8);
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        let pad_len = if self.buf_len < 56 {
            56 - self.buf_len
        } else {
            120 - self.buf_len
        };
        self.update(&pad[..pad_len]);
        self.update(&bits.to_be_bytes());
        let mut out = [0u8; 32];
        for (i, v) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize()
}

pub fn sha256_file(path: &Path) -> Option<[u8; 32]> {
    let mut f = fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    // Heap buffer: the Windows GUI main thread has only a 1 MiB stack,
    // and a 1 MiB stack array overflows it inside WndProc (0xc000041d).
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    Some(h.finalize())
}

// -------------------------------------------------------------- partial rescan

/// Replace `target` and its descendants in `snap` with a freshly scanned
/// `sub` (whose root is the same folder as `target`).
pub fn merge_rescan(snap: &mut UsageSnapshot, target: usize, sub: UsageSnapshot) {
    if target >= snap.entries.len() || sub.entries.is_empty() {
        return;
    }
    let mut remove = HashSet::new();
    remove.insert(target);
    for d in snap.descendants(target) {
        remove.insert(d);
    }
    let parent_of_target = snap.entries[target].parent;
    let mut map = HashMap::new();
    let mut entries = Vec::with_capacity(snap.entries.len() + sub.entries.len());
    for (i, mut e) in snap.entries.drain(..).enumerate() {
        if remove.contains(&i) {
            continue;
        }
        map.insert(i, entries.len());
        e.parent = e.parent.and_then(|p| map.get(&p).copied());
        entries.push(e);
    }
    let offset = entries.len();
    for (i, mut e) in sub.entries.into_iter().enumerate() {
        e.parent = if i == 0 {
            parent_of_target.and_then(|p| map.get(&p).copied())
        } else {
            e.parent.and_then(|p| offset.checked_add(p))
        };
        entries.push(e);
    }
    snap.entries = entries;
    snap.scanned_dirs = snap.scanned_dirs.saturating_add(sub.scanned_dirs);
    snap.scanned_files = snap.scanned_files.saturating_add(sub.scanned_files);
    snap.errors = snap.errors.saturating_add(sub.errors);
    snap.recompute_totals();
}

// ------------------------------------------------------------------ CSV export

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// UTF-8 CSV with BOM so Chinese paths open cleanly in Excel.
pub fn export_csv(snap: &UsageSnapshot, dest: &Path) -> io::Result<()> {
    let mut f = fs::File::create(dest)?;
    write!(f, "\u{feff}")?;
    writeln!(
        f,
        "Name,Path,Type,Size (bytes),Allocated (bytes),Files,Modified (UTC),Hardlink duplicate"
    )?;
    for e in &snap.entries {
        let ext = e.ext();
        let kind = if e.is_dir {
            "Folder"
        } else if ext.is_empty() {
            "File"
        } else {
            ext.as_str()
        };
        writeln!(
            f,
            "{},{},{},{},{},{},{},{}",
            csv_escape(&e.name),
            csv_escape(&e.path.to_string_lossy()),
            csv_escape(kind),
            e.size,
            e.allocated,
            e.files,
            format_time_utc(e.modified),
            if e.hardlink_duplicate { "yes" } else { "no" }
        )?;
    }
    Ok(())
}

pub fn export_types_csv(snap: &UsageSnapshot, dest: &Path) -> io::Result<()> {
    let mut f = fs::File::create(dest)?;
    write!(f, "\u{feff}")?;
    writeln!(f, "Extension,Size (bytes),Allocated (bytes),Files")?;
    for s in by_extension(snap) {
        writeln!(
            f,
            "{},{},{},{}",
            csv_escape(&s.ext),
            s.size,
            s.allocated,
            s.files
        )?;
    }
    Ok(())
}

fn format_time_utc(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;
    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "df_disk_usage_{}_{}_{}",
            std::process::id(),
            tag,
            TEST_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, content).unwrap();
        p
    }

    fn drain(handle: ScanHandle) -> UsageSnapshot {
        let mut snap = None;
        for ev in handle.rx {
            if let ScanEvent::Done(s) = ev {
                snap = Some(s);
                break;
            }
        }
        snap.expect("scan must emit Done")
    }

    #[test]
    fn sha256_matches_known_vectors() {
        let hex = |h: [u8; 32]| {
            h.iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(sha256_bytes(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(sha256_bytes(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn sha256_file_fits_on_a_1mib_windows_gui_stack() {
        let root = temp_root("sha_stack");
        let path = root.join("data.bin");
        let payload: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
        fs::write(&path, &payload).unwrap();
        let expected = sha256_bytes(&payload);
        // The Windows GUI main thread reserves only 1 MiB of stack. A 1 MiB
        // stack buffer here overflows it inside WndProc (0xc000041d).
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || assert_eq!(sha256_file(&path), Some(expected)))
            .unwrap()
            .join()
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn glob_match_supports_star_and_question_mark() {
        assert!(glob_match("*.MP3", "song.mp3"));
        assert!(glob_match("a?d*", "abdxyz"));
        assert!(!glob_match("a?d*", "abcd"));
        assert!(glob_match("*dance*", "dance hits"));
    }

    #[test]
    fn exclude_filter_matches_directory_prefix_and_wildcards() {
        let f = ExcludeFilter::parse(r#""C:\Windows\"|*.tmp|"Program Files""#);
        assert!(f.matches(r"C:\Windows", "Windows", "Windows", true));
        assert!(!f.matches(r"C:\Windows Apps", "Windows Apps", "Windows Apps", true));
        assert!(!f.matches(r"C:\Windows\System32\ntdll.dll", "Windows/System32/ntdll.dll", "ntdll.dll", false));
        assert!(f.matches(r"D:\x\junk.tmp", "junk.tmp", "junk.tmp", false));
        assert!(f.matches(r"D:\Program Files\a.exe", "Program Files/a.exe", "a.exe", false));
        assert!(!f.matches(r"D:\docs\readme.txt", "readme.txt", "readme.txt", false));
    }

    fn dummy_entry(name: &str, size: u64, allocated: u64, modified: u64, is_dir: bool) -> UsageEntry {
        UsageEntry {
            parent: None,
            path: PathBuf::from(format!("C:/test/{name}")),
            name: name.to_string(),
            is_dir,
            own_size: size,
            own_allocated: allocated,
            size,
            allocated,
            modified,
            files: if is_dir { 0 } else { 1 },
            hardlink_duplicate: false,
        }
    }

    #[test]
    fn expr_filter_parses_wiztree_syntax() {
        let e = dummy_entry("video.mp4", 750 * 1024 * 1024, 0, now_secs() as u64, false);
        let path = e.path.to_string_lossy().to_string();
        assert!(ExprFilter::parse(">=500m <=1g").matches(&e, &path));
        assert!(!ExprFilter::parse(">=1g").matches(&e, &path));
        assert!(ExprFilter::parse("*.mp4|*.mkv").matches(&e, &path));
        assert!(!ExprFilter::parse("*.mp4 !video").matches(&e, &path));
        assert!(ExprFilter::parse(">=today-7").matches(&e, &path));
        assert!(ExprFilter::parse(">NOW-1h").matches(&e, &path));
        assert!(ExprFilter::parse("namelen>=9").matches(&e, &path));
        assert!(ExprFilter::parse("pathlen>10").matches(&e, &path));
        assert!(ExprFilter::parse("=file").matches(&e, &path));
        assert!(!ExprFilter::parse("=folder").matches(&e, &path));
        assert!(ExprFilter::parse("/^video\\.mp4$/").matches(&e, &path));
        assert!(ExprFilter::parse("").matches(&e, &path));
    }

    #[test]
    fn scan_rolls_up_totals_and_respects_exclusions() {
        let root = temp_root("scan");
        write_file(&root, "a.bin", &vec![7u8; 1000]);
        let keep = root.join("keep");
        fs::create_dir_all(&keep).unwrap();
        write_file(&keep, "b.txt", b"hello");
        let skip = root.join("skip");
        fs::create_dir_all(&skip).unwrap();
        write_file(&skip, "c.bin", &vec![9u8; 5000]);

        let snap = drain(start_scan(
            root.clone(),
            ScanOptions {
                exclude: "skip/".into(),
                ..Default::default()
            },
        ));
        assert!(!snap.cancelled);
        assert_eq!(snap.total_size(), 1005);
        assert_eq!(snap.total_files(), 2);
        let names: Vec<String> = snap.entries.iter().map(|e| e.name.clone()).collect();
        assert!(names.contains(&"a.bin".into()));
        assert!(names.contains(&"keep".into()));
        assert!(!names.contains(&"skip".into()));
        let exts = by_extension(&snap);
        assert_eq!(exts[0].ext, ".bin");
        assert_eq!(exts[0].size, 1000);
        assert_eq!(top_files(&snap, 10, &ExprFilter::default()).len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_detection_groups_identical_content() {
        let root = temp_root("dup");
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        write_file(&a, "same.bin", b"duplicate payload");
        write_file(&b, "same.bin", b"duplicate payload");
        write_file(&root, "other.bin", b"different");

        let snap = drain(start_scan(root.clone(), ScanOptions::default()));
        let by_name = find_duplicates(&snap, DuplicateMode::NameSize, None);
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].ids.len(), 2);
        assert_eq!(by_name[0].wasted, 17);
        let hashed = find_duplicates(&snap, DuplicateMode::ContentHash, None);
        assert_eq!(hashed.len(), 1);
        assert_eq!(hashed[0].ids.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn partial_rescan_updates_only_the_selected_branch() {
        let root = temp_root("rescan");
        let left = root.join("left");
        let right = root.join("right");
        fs::create_dir_all(&left).unwrap();
        fs::create_dir_all(&right).unwrap();
        write_file(&left, "l.bin", b"1234");
        write_file(&right, "r.bin", b"5678");

        let mut snap = drain(start_scan(root.clone(), ScanOptions::default()));
        assert_eq!(snap.total_size(), 8);
        let left_id = snap.entries.iter().position(|e| e.name == "left").unwrap();
        write_file(&left, "new.bin", b"1234567890");
        let sub = drain(start_scan(left.clone(), ScanOptions::default()));
        merge_rescan(&mut snap, left_id, sub);
        assert_eq!(snap.total_size(), 18);
        assert_eq!(snap.total_files(), 3);
        let right_id = snap.entries.iter().position(|e| e.name == "right").unwrap();
        assert_eq!(snap.entries[right_id].size, 4);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn csv_export_writes_bom_and_quotes_commas() {
        let root = temp_root("csv");
        write_file(&root, "a,b.txt", b"hello");
        let snap = drain(start_scan(root.clone(), ScanOptions::default()));
        let out = root.join("report.csv");
        export_csv(&snap, &out).unwrap();
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.starts_with('\u{feff}'));
        assert!(text.contains("\"a,b.txt\""));
        let _ = fs::remove_dir_all(&root);
    }
}
