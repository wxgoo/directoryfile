//! Fast full-disk filename index and instant search.
//!
//! The index is persisted to `%APPDATA%\DirectoryFile\fast_index\index.dat`.
//! By default nothing is scanned or loaded at startup: opening the search
//! window loads the saved snapshot, and a full-disk refresh only runs when the
//! user explicitly asks for it (or enables the optional low-frequency auto
//! update). Closing the search window in manual mode releases the index from
//! memory, so small-memory and mechanical-drive machines stay responsive.
//!
//! Incremental refresh uses directory modification timestamps (a directory's
//! mtime changes when one of its direct entries is added, removed or renamed),
//! so unchanged subtrees are skipped. On rotational disks the scan runs
//! single-threaded in sequential order to avoid head-thrashing; SSDs use
//! parallel workers. With administrator rights, the NTFS USN Change Journal
//! can be used for fast MFT enumeration and deltas.
//!
//! Search itself is deliberately simple: a plain case-insensitive substring
//! matched against the file name or full path. Everything-style query syntax
//! is intentionally omitted; the results are a file-manager view that supports
//! multi-selection, sorting, and file operations.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

// ===========================================================================
// Simple query
// ===========================================================================

#[derive(Clone, Debug, Default)]
pub struct FastQuery {
    pub needle: String,
    pub case_sensitive: bool,
    pub include_dirs: bool,
    pub scope: Option<String>,
    /// Lowercased needle, filled once by `prepare()` before scanning.
    needle_lower: String,
    scope_lower: Option<String>,
}

impl FastQuery {
    pub fn new(
        needle: String,
        case_sensitive: bool,
        include_dirs: bool,
        scope: Option<String>,
    ) -> Self {
        let mut q = Self {
            needle,
            case_sensitive,
            include_dirs,
            scope,
            ..Default::default()
        };
        q.prepare();
        q
    }

    pub fn prepare(&mut self) {
        self.needle_lower = self.needle.trim().to_lowercase();
        self.scope_lower = self.scope.as_ref().map(|s| s.to_lowercase());
    }

    pub fn is_empty(&self) -> bool {
        self.needle.trim().is_empty()
    }

    pub fn matches(&self, e: &IndexEntry) -> bool {
        if !self.include_dirs && e.is_dir {
            return false;
        }
        if let Some(scope) = &self.scope_lower {
            if !e.path_lower.starts_with(scope.as_str()) {
                return false;
            }
        }
        let needle = self.needle.trim();
        if needle.is_empty() {
            return true;
        }
        if !self.case_sensitive {
            let n = self.needle_lower.as_str();
            return e.name_lower.contains(n) || e.path_lower.contains(n);
        }
        e.name.contains(needle) || e.path.contains(needle)
    }
}

/// Case-insensitive string comparison without allocation for ASCII names.
pub fn cmp_ci(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        let x = a.as_bytes();
        let y = b.as_bytes();
        let mut i = 0;
        let mut j = 0;
        while i < x.len() && j < y.len() {
            let c = x[i].to_ascii_lowercase().cmp(&y[j].to_ascii_lowercase());
            if c != Ordering::Equal {
                return c;
            }
            i += 1;
            j += 1;
        }
        x.len().cmp(&y.len())
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

// ===========================================================================
// Index data
// ===========================================================================

/// FNV-1a 64-bit hash of a case-normalised path; used as the compact index key.
pub fn path_hash(path: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in path.bytes() {
        h ^= b.to_ascii_lowercase() as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[derive(Clone, Debug)]
pub struct IndexEntry {
    pub path: String,
    pub name: String,
    /// Precomputed lowercase forms allow SIMD-accelerated `str::contains`
    /// on every keystroke instead of lowercasing a million paths per query.
    pub path_lower: String,
    pub name_lower: String,
    pub is_dir: bool,
    pub size: u64,
    /// Windows FILETIME ticks (100 ns since 1601-01-01), 0 when unknown.
    pub modified: u64,
    /// Hash of the parent directory path (0 for volume roots). Used to reuse
    /// cached direct entries when a directory's mtime has not changed.
    pub parent_hash: u64,
}

impl IndexEntry {
    pub fn new(path: String, is_dir: bool, size: u64, modified: u64) -> Self {
        let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        let path_lower = path.to_lowercase();
        let name_lower = name.to_lowercase();
        let parent_hash = path
            .rsplit_once(['\\', '/'])
            .map(|(p, _)| path_hash(p))
            .unwrap_or(0);
        Self {
            path,
            name,
            path_lower,
            name_lower,
            is_dir,
            size,
            modified,
            parent_hash,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: u64,
}

impl SearchResult {
    pub fn from_entry(e: &IndexEntry) -> Self {
        let parent = e
            .path
            .rsplit_once(['\\', '/'])
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        Self {
            path: e.path.clone(),
            name: e.name.clone(),
            parent,
            is_dir: e.is_dir,
            size: e.size,
            modified: e.modified,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexPhase {
    Idle,
    LoadingCache,
    Scanning,
    Ready,
    Error,
}

#[derive(Clone, Debug)]
pub struct IndexStatus {
    pub phase: IndexPhase,
    pub entries: usize,
    pub dirs: usize,
    pub roots: Vec<String>,
    pub usn: bool,
    pub note: String,
    pub last_refresh: Option<Instant>,
    pub cache_bytes: u64,
}

impl Default for IndexStatus {
    fn default() -> Self {
        Self {
            phase: IndexPhase::Idle,
            entries: 0,
            dirs: 0,
            roots: Vec::new(),
            usn: false,
            note: String::new(),
            last_refresh: None,
            cache_bytes: 0,
        }
    }
}

pub struct FastIndex {
    /// Arc maps let the background scanner build the next generation without
    /// blocking queries or cloning hundreds of megabytes.
    entries: Arc<HashMap<u64, IndexEntry>>,
    /// Directory path hash -> directory mtime (FILETIME ticks).
    dir_mtimes: Arc<HashMap<u64, u64>>,
    roots: Vec<String>,
    pub phase: IndexPhase,
    pub usn: bool,
    pub note: String,
    pub last_refresh: Option<Instant>,
}

impl Default for FastIndex {
    fn default() -> Self {
        Self {
            entries: Arc::new(HashMap::new()),
            dir_mtimes: Arc::new(HashMap::new()),
            roots: Vec::new(),
            phase: IndexPhase::Idle,
            usn: false,
            note: String::new(),
            last_refresh: None,
        }
    }
}

struct Ranked {
    result: SearchResult,
}

impl PartialEq for Ranked {
    fn eq(&self, other: &Self) -> bool {
        self.result.name == other.result.name && self.result.path == other.result.path
    }
}
impl Eq for Ranked {}
impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> Ordering {
        cmp_ci(&self.result.name, &other.result.name)
            .then_with(|| cmp_ci(&self.result.path, &other.result.path))
    }
}

impl FastIndex {
    pub fn status(&self, cache_bytes: u64) -> IndexStatus {
        IndexStatus {
            phase: self.phase,
            entries: self.entries.len(),
            dirs: self.dir_mtimes.len(),
            roots: self.roots.clone(),
            usn: self.usn,
            note: self.note.clone(),
            last_refresh: self.last_refresh,
            cache_bytes,
        }
    }

    /// Return up to `limit` matches, ranked by (name, path) ascending.
    pub fn query(&self, q: &FastQuery, limit: usize) -> Vec<SearchResult> {
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut q = q.clone();
        q.prepare();
        // Scan the index in parallel across CPU cores; each worker keeps its
        // own bounded top-`limit` heap, and the heaps are merged at the end.
        let refs: Vec<&IndexEntry> = self.entries.values().collect();
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(1);
        let chunk = (refs.len() / threads).max(1);
        let chunks: Vec<&[&IndexEntry]> = refs.chunks(chunk).collect();
        let heaps: Vec<BinaryHeap<Ranked>> = std::thread::scope(|scope| {
            let handles: Vec<_> = chunks
                .iter()
                .map(|part| {
                    scope.spawn(|| {
                        let mut heap = BinaryHeap::with_capacity(limit.min(4096));
                        for &e in *part {
                            if !q.matches(e) {
                                continue;
                            }
                            let rank = Ranked {
                                result: SearchResult::from_entry(e),
                            };
                            if heap.len() < limit {
                                heap.push(rank);
                            } else if let Some(top) = heap.peek() {
                                if rank < *top {
                                    heap.pop();
                                    heap.push(rank);
                                }
                            }
                        }
                        heap
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let mut heap: BinaryHeap<Ranked> = BinaryHeap::with_capacity(limit.min(4096));
        for h in heaps {
            for rank in h.into_vec() {
                if heap.len() < limit {
                    heap.push(rank);
                } else if let Some(top) = heap.peek() {
                    if rank < *top {
                        heap.pop();
                        heap.push(rank);
                    }
                }
            }
        }
        let mut out: Vec<SearchResult> = heap.into_vec().into_iter().map(|r| r.result).collect();
        out.sort_by(|a, b| cmp_ci(&a.name, &b.name).then_with(|| cmp_ci(&a.path, &b.path)));
        out
    }

    fn cache_path() -> PathBuf {
        crate::model::state_dir().join("fast_index").join("index.dat")
    }

    /// Compact binary cache: magic(8) + version(u32) + count(u32) +
    /// dir_count(u32) + length-prefixed UTF-8 entries + dir mtimes.
    fn load_cache() -> Option<Self> {
        const MAGIC: &[u8; 8] = b"DFIDX002";
        const VERSION: u32 = 2;
        let data = std::fs::read(Self::cache_path()).ok()?;
        if data.len() < 20 || &data[0..8] != MAGIC {
            return None;
        }
        let mut p = 8usize;
        if read_u32(&data, &mut p)? != VERSION {
            return None;
        }
        let count = read_u32(&data, &mut p)? as usize;
        let dir_count = read_u32(&data, &mut p)? as usize;
        let mut entries = HashMap::with_capacity(count.min(3_000_000));
        let mut dir_mtimes = HashMap::with_capacity(dir_count.min(1_000_000));
        for _ in 0..count {
            let path = read_str(&data, &mut p)?.to_string();
            let is_dir = *data.get(p)? != 0;
            p += 1;
            let size = read_u64(&data, &mut p)?;
            let modified = read_u64(&data, &mut p)?;
            let parent_hash = read_u64(&data, &mut p)?;
            let mut e = IndexEntry::new(path, is_dir, size, modified);
            e.parent_hash = parent_hash;
            entries.insert(path_hash(&e.path), e);
        }
        for _ in 0..dir_count {
            let h = read_u64(&data, &mut p)?;
            let mtime = read_u64(&data, &mut p)?;
            dir_mtimes.insert(h, mtime);
        }
        Some(Self {
            entries: Arc::new(entries),
            dir_mtimes: Arc::new(dir_mtimes),
            ..Default::default()
        })
    }

    fn save_cache(&self) -> std::io::Result<u64> {
        const MAGIC: &[u8; 8] = b"DFIDX002";
        const VERSION: u32 = 2;
        let path = Self::cache_path();
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut buf = Vec::with_capacity(20 + self.entries.len() * 80 + self.dir_mtimes.len() * 24);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        buf.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(self.dir_mtimes.len() as u32).to_le_bytes());
        for e in self.entries.values() {
            write_str(&mut buf, &e.path);
            buf.push(e.is_dir as u8);
            buf.extend_from_slice(&e.size.to_le_bytes());
            buf.extend_from_slice(&e.modified.to_le_bytes());
            buf.extend_from_slice(&e.parent_hash.to_le_bytes());
        }
        for (&h, &m) in self.dir_mtimes.iter() {
            buf.extend_from_slice(&h.to_le_bytes());
            buf.extend_from_slice(&m.to_le_bytes());
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, &buf)?;
        std::fs::rename(&tmp, &path)?;
        Ok(buf.len() as u64)
    }
}

fn read_u32(data: &[u8], p: &mut usize) -> Option<u32> {
    let b = data.get(*p..*p + 4)?;
    *p += 4;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}
fn read_u64(data: &[u8], p: &mut usize) -> Option<u64> {
    let b = data.get(*p..*p + 8)?;
    *p += 8;
    Some(u64::from_le_bytes(b.try_into().ok()?))
}
fn read_str<'a>(data: &'a [u8], p: &mut usize) -> Option<&'a str> {
    let len = read_u32(data, p)? as usize;
    let b = data.get(*p..*p + len)?;
    *p += len;
    std::str::from_utf8(b).ok()
}
fn write_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

// ===========================================================================
// On-demand index store (manual update by default)
// ===========================================================================

const REG_AUTO_UPDATE: &str = "AutoUpdate";

#[cfg(windows)]
fn auto_update_reg_path() -> Option<winreg::RegKey> {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\DirectoryFile\FastIndex")
        .ok()?;
    Some(key)
}

#[cfg(not(windows))]
fn auto_update_flag_file() -> PathBuf {
    crate::model::state_dir().join("fast_index").join("autoupdate.txt")
}

fn load_auto_update() -> bool {
    #[cfg(windows)]
    {
        auto_update_reg_path()
            .and_then(|k| k.get_value::<u32, _>(REG_AUTO_UPDATE).ok())
            .unwrap_or(0)
            != 0
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string(auto_update_flag_file())
            .map(|s| s.trim() == "1")
            .unwrap_or(false)
    }
}

fn save_auto_update(enabled: bool) {
    #[cfg(windows)]
    {
        if let Some(key) = auto_update_reg_path() {
            let _ = key.set_value(REG_AUTO_UPDATE, &(enabled as u32));
        }
    }
    #[cfg(not(windows))]
    {
        let path = auto_update_flag_file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, if enabled { "1" } else { "0" });
    }
}

#[derive(Clone, Debug)]
enum IndexCommand {
    None,
    Refresh { rebuild: bool, roots: Option<Vec<String>> },
    Quit,
}

struct WorkerState {
    cmd: IndexCommand,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Shared handle to the system-wide file index. Cloning is cheap; every
/// instance points to the same on-demand index. No scanning and no memory
/// allocation for the index occur until the search window is opened.
#[derive(Clone)]
pub struct FastIndexStore {
    index: Arc<RwLock<FastIndex>>,
    cancel: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    cache_bytes: Arc<AtomicU64>,
    worker: Arc<(Mutex<WorkerState>, Condvar)>,
    auto: Arc<AtomicBool>,
}

impl FastIndexStore {
    pub fn new() -> Self {
        Self {
            index: Arc::new(RwLock::new(FastIndex::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            cache_bytes: Arc::new(AtomicU64::new(0)),
            worker: Arc::new((
                Mutex::new(WorkerState {
                    cmd: IndexCommand::None,
                    handle: None,
                }),
                Condvar::new(),
            )),
            auto: Arc::new(AtomicBool::new(load_auto_update())),
        }
    }

    pub fn auto_update(&self) -> bool {
        self.auto.load(AtomicOrdering::Relaxed)
    }

    pub fn set_auto_update(&self, enabled: bool) {
        self.auto.store(enabled, AtomicOrdering::SeqCst);
        save_auto_update(enabled);
        if enabled {
            self.ensure_loaded();
        }
        let (lock, cv) = &*self.worker;
        let _st = lock.lock().unwrap();
        cv.notify_all();
    }

    /// Load the persisted snapshot on demand; never starts a disk scan.
    pub fn ensure_loaded(&self) {
        let (lock, _cv) = &*self.worker;
        {
            let st = lock.lock().unwrap();
            if st.handle.as_ref().is_some_and(|h| !h.is_finished()) {
                return;
            }
        }
        let store = self.clone();
        let handle = std::thread::Builder::new()
            .name("df-fast-index".into())
            .spawn(move || {
                #[cfg(windows)]
                {
                    #[link(name = "kernel32")]
                    extern "system" {
                        fn GetCurrentThread() -> *mut std::ffi::c_void;
                        fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
                    }
                    const THREAD_PRIORITY_IDLE: i32 = -15;
                    unsafe {
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE);
                    }
                }
                store.run()
            });
        if let Ok(handle) = handle {
            let mut st = lock.lock().unwrap();
            st.handle = Some(handle);
        }
    }

    /// Release the index from memory and stop the worker in manual mode.
    pub fn unload(&self) {
        if self.auto_update() {
            return;
        }
        let handle = {
            let (lock, cv) = &*self.worker;
            let mut st = lock.lock().unwrap();
            if st.handle.is_none() {
                return;
            }
            st.cmd = IndexCommand::Quit;
            cv.notify_all();
            st.handle.take()
        };
        if let Some(h) = handle {
            let _ = h.join();
        }
        *self.index.write().unwrap() = FastIndex::default();
        self.cache_bytes.store(0, AtomicOrdering::Relaxed);
        self.generation.fetch_add(1, AtomicOrdering::SeqCst);
    }

    pub fn status(&self) -> IndexStatus {
        let bytes = self.cache_bytes.load(AtomicOrdering::Relaxed);
        self.index.read().unwrap().status(bytes)
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(AtomicOrdering::Relaxed)
    }

    pub fn query(&self, q: &FastQuery, limit: usize) -> Vec<SearchResult> {
        self.index.read().unwrap().query(q, limit)
    }

    /// Request one refresh. `roots = None` refreshes all fixed drives;
    /// `Some(...)` updates only those drives and merges into the existing index.
    pub fn request_refresh(&self, rebuild: bool, roots: Option<Vec<String>>) {
        self.ensure_loaded();
        let (lock, cv) = &*self.worker;
        let mut st = lock.lock().unwrap();
        st.cmd = IndexCommand::Refresh { rebuild, roots };
        cv.notify_one();
    }

    /// Discard the cache and perform a full rebuild (all drives).
    pub fn rebuild(&self) {
        self.request_refresh(true, None);
    }

    /// Abort the running refresh without destroying the existing snapshot.
    pub fn stop(&self) {
        self.cancel.store(true, AtomicOrdering::SeqCst);
        let (lock, cv) = &*self.worker;
        let _st = lock.lock().unwrap();
        cv.notify_all();
    }

    fn index_roots() -> Vec<String> {
        #[cfg(windows)]
        {
            win::index_roots()
        }
        #[cfg(not(windows))]
        {
            vec!["/".to_string()]
        }
    }

    fn run(&self) {
        let all_roots = Self::index_roots();
        let mut loaded = FastIndex::load_cache().unwrap_or_default();
        let root_ok: HashSet<String> = all_roots
            .iter()
            .filter(|r| std::path::Path::new(r).exists())
            .cloned()
            .collect();
        loaded.roots = root_ok.iter().cloned().collect();
        Arc::make_mut(&mut loaded.entries)
            .retain(|_, e| root_ok.iter().any(|r| e.path.starts_with(r.as_str())));
        let cached_bytes = std::fs::metadata(FastIndex::cache_path())
            .map(|m| m.len())
            .unwrap_or(0);
        self.cache_bytes.store(cached_bytes, AtomicOrdering::Relaxed);
        loaded.phase = if loaded.entries.is_empty() {
            IndexPhase::Idle
        } else {
            IndexPhase::Ready
        };
        loaded.note = if loaded.entries.is_empty() {
            "手动更新模式 · 尚未建立索引，点击「更新索引」开始".into()
        } else {
            "手动更新模式 · 当前为上次更新的缓存快照".into()
        };
        *self.index.write().unwrap() = loaded;
        self.generation.fetch_add(1, AtomicOrdering::SeqCst);

        #[cfg(windows)]
        let mut usn: Option<win::UsnJournal> = None;

        loop {
            let (rebuild, roots_opt) = {
                let (lock, cv) = &*self.worker;
                let mut st = lock.lock().unwrap();
                loop {
                    if matches!(st.cmd, IndexCommand::Quit) {
                        return;
                    }
                    let cmd = std::mem::replace(&mut st.cmd, IndexCommand::None);
                    if let IndexCommand::Refresh { rebuild, roots } = cmd {
                        break (rebuild, roots);
                    }
                    if self.auto_update() {
                        // Optional auto mode stays deliberately low-frequency:
                        // 10 s for USN deltas, 120 s for directory-mtime scans.
                        let poll_secs = {
                            #[cfg(windows)]
                            {
                                if usn.is_some() { 10 } else { 120 }
                            }
                            #[cfg(not(windows))]
                            {
                                120
                            }
                        };
                        let (new_st, res) = cv
                            .wait_timeout(st, Duration::from_secs(poll_secs))
                            .unwrap();
                        st = new_st;
                        if res.timed_out() && self.auto_update() {
                            break (false, None);
                        }
                    } else {
                        // Manual mode: block indefinitely, zero disk I/O.
                        st = cv.wait(st).unwrap();
                    }
                }
            };

            self.cancel.store(false, AtomicOrdering::SeqCst);
            let target: Vec<String> = roots_opt
                .unwrap_or_else(|| all_roots.clone())
                .into_iter()
                .filter(|r| root_ok.contains(r))
                .collect();
            if target.is_empty() {
                continue;
            }
            let full_update = target.len() == root_ok.len();

            if rebuild {
                let _ = std::fs::remove_file(FastIndex::cache_path());
                *self.index.write().unwrap() = FastIndex::default();
                #[cfg(windows)]
                {
                    usn = None;
                }
                self.generation.fetch_add(1, AtomicOrdering::SeqCst);
            }
            {
                let mut idx = self.index.write().unwrap();
                idx.roots = root_ok.iter().cloned().collect();
                idx.phase = IndexPhase::Scanning;
            }
            self.generation.fetch_add(1, AtomicOrdering::SeqCst);

            #[cfg(windows)]
            if full_update && usn.is_none() {
                usn = win::UsnJournal::open(&target);
            }
            #[cfg(windows)]
            let note = if full_update && usn.is_some() {
                self.refresh_once(&target, &mut usn, true, full_update)
            } else {
                self.refresh_once(&target, &mut None, false, full_update)
            };
            #[cfg(not(windows))]
            let note = self.refresh_once(&target, full_update);

            let stopped = self.cancel.swap(false, AtomicOrdering::SeqCst);
            {
                let mut idx = self.index.write().unwrap();
                idx.phase = if idx.entries.is_empty() {
                    IndexPhase::Idle
                } else {
                    IndexPhase::Ready
                };
                if stopped {
                    idx.note = "已停止更新 · 索引保留上次结果".into();
                } else if let Some(n) = note {
                    idx.note = n;
                }
                if !stopped {
                    idx.last_refresh = Some(Instant::now());
                }
            }
            self.generation.fetch_add(1, AtomicOrdering::SeqCst);
            if !stopped {
                if let Ok(n) = self.index.read().unwrap().save_cache() {
                    self.cache_bytes.store(n, AtomicOrdering::Relaxed);
                }
            }
        }
    }

    #[cfg(windows)]
    fn refresh_once(
        &self,
        roots: &[String],
        usn: &mut Option<win::UsnJournal>,
        use_usn: bool,
        replace_all: bool,
    ) -> Option<String> {
        if use_usn {
            if let Some(journal) = usn.as_mut() {
                return journal.refresh(self, &self.cancel, !self.auto_update());
            }
        }
        win::scan_refresh(self, roots, &self.cancel, replace_all)
    }

    #[cfg(not(windows))]
    fn refresh_once(&self, _roots: &[String], _replace_all: bool) -> Option<String> {
        Some("非 Windows 平台使用目录遍历索引".into())
    }
}

/// Merge results produced by a scan into the shared index. When `replace_all`
/// is false, only `roots` are replaced and entries from other drives are kept.
fn apply_scan(
    store: &FastIndexStore,
    roots: &[String],
    entries: Vec<IndexEntry>,
    dir_mtimes: HashMap<u64, u64>,
    usn: bool,
    note: String,
    replace_all: bool,
) {
    let mut map = HashMap::with_capacity(entries.len());
    for e in entries {
        map.insert(path_hash(&e.path), e);
    }
    let mut idx = store.index.write().unwrap();
    if replace_all {
        idx.entries = Arc::new(map);
        idx.dir_mtimes = Arc::new(dir_mtimes);
    } else {
        let prefixes: Vec<String> = roots
            .iter()
            .map(|r| format!("{}\\", r.trim_end_matches('\\').to_ascii_lowercase()))
            .collect();
        let in_scope = |p: &str| prefixes.iter().any(|pre| p.starts_with(pre.as_str()));
        let keep_len = idx.entries.len().saturating_sub(map.len());
        let mut combined = HashMap::with_capacity(keep_len + map.len());
        let mut kept_mtimes = HashMap::new();
        for (&h, e) in idx.entries.iter() {
            if !in_scope(&e.path_lower) {
                if e.is_dir {
                    let dk = path_hash(e.path.trim_end_matches('\\'));
                    if let Some(&m) = idx.dir_mtimes.get(&dk) {
                        kept_mtimes.insert(dk, m);
                    }
                }
                combined.insert(h, e.clone());
            }
        }
        for (k, v) in dir_mtimes {
            kept_mtimes.insert(k, v);
        }
        for (k, v) in map {
            combined.insert(k, v);
        }
        idx.entries = Arc::new(combined);
        idx.dir_mtimes = Arc::new(kept_mtimes);
    }
    idx.usn = usn;
    idx.note = note;
    idx.last_refresh = Some(Instant::now());
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::{c_void, OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const INVALID_HANDLE_VALUE: isize = -1;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FIND_EX_INFO_BASIC: u32 = 1;
    const FIND_FIRST_EX_LARGE_FETCH: u32 = 2;

    const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00f4;
    const FSCTL_ENUM_USN_DATA: u32 = 0x0009_00b3;
    const FSCTL_READ_USN_JOURNAL: u32 = 0x0009_00bb;

    const USN_REASON_FILE_CREATE: u32 = 0x0000_0100;
    const USN_REASON_FILE_DELETE: u32 = 0x0000_0200;
    const USN_REASON_RENAME_OLD_NAME: u32 = 0x0000_1000;
    const USN_REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: isize,
        ) -> isize;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn DeviceIoControl(
            h: isize,
            io_control_code: u32,
            lp_in_buffer: *const c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FindFirstFileExW(
            lp_file_name: *const u16,
            f_info_level_id: u32,
            lp_find_file_data: *mut Win32FindDataW,
            f_search_op: u32,
            lp_search_filter: *const c_void,
            dw_additional_flags: u32,
        ) -> isize;
        fn FindNextFileW(h: isize, lp_find_file_data: *mut Win32FindDataW) -> i32;
        fn FindClose(h: isize) -> i32;
    }

    /// FILETIME is two DWORDs (4-byte alignment), *not* a u64: using u64
    /// would insert 4 bytes of padding and shift `file_name` by 4 bytes.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn ticks(self) -> u64 {
            ((self.high as u64) << 32) | self.low as u64
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Win32FindDataW {
        file_attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        file_size_high: u32,
        file_size_low: u32,
        reserved0: u32,
        reserved1: u32,
        file_name: [u16; 260],
        alternate_file_name: [u16; 14],
    }
    const _: () = assert!(std::mem::size_of::<Win32FindDataW>() == 592);

    #[repr(C)]
    struct UsnJournalData {
        journal_id: u64,
        first_usn: i64,
        next_usn: i64,
        lowest_valid_usn: i64,
        max_usn: i64,
        maximum_size: u64,
        allocation_delta: u64,
    }

    #[repr(C)]
    struct MftEnumData {
        start_frn: u64,
        low_usn: i64,
        high_usn: i64,
    }

    #[repr(C)]
    struct ReadUsnJournalData {
        start_usn: i64,
        reason_mask: u32,
        return_only_on_close: u32,
        timeout: u64,
        bytes_to_wait_for: u64,
        journal_id: u64,
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn from_wide(units: &[u16]) -> String {
        OsString::from_wide(units).to_string_lossy().into_owned()
    }

    /// Fixed local drives, which is what the index covers by default.
    pub fn index_roots() -> Vec<String> {
        crate::drives::drives()
            .into_iter()
            .filter(|d| d.kind == crate::drives::DriveKind::Fixed)
            .map(|d| d.root.to_string_lossy().into_owned())
            .collect()
    }

    fn skip_dir(name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        n == "system volume information"
            || n == "$recycle.bin"
            || n == "$winreagent"
            || n == "recovery"
            || n == "$extend"
    }

    fn join_path(dir: &str, name: &str) -> String {
        if dir.ends_with('\\') {
            format!("{dir}{name}")
        } else {
            format!("{dir}\\{name}")
        }
    }

    struct DirWork {
        path: String,
        mtime: u64,
        depth: usize,
    }

    /// Sequential scan on rotational disks (no head thrashing), parallel on SSDs.
    pub(super) fn scan_threads(roots: &[String]) -> usize {
        if roots.iter().any(|r| is_rotational(r)) {
            return 1;
        }
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4)
    }

    /// Query the disk's seek-penalty property. Returns true for HDDs and when
    /// the property cannot be queried, so the default is always conservative.
    pub(super) fn is_rotational(root: &str) -> bool {
        let Some(letter) = root.chars().next() else { return true };
        if !letter.is_ascii_alphabetic() {
            return true;
        }
        let volume = format!(r"\\.\{}:", letter);
        let w = wide(&volume);
        let handle = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                0x0000_0001 | 0x0000_0002,
                std::ptr::null(),
                3,
                0,
                INVALID_HANDLE_VALUE,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return true;
        }
        const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
        const STORAGE_SEEK_PENALTY_PROPERTY: u32 = 7;
        #[repr(C)]
        struct PropertyQuery {
            property_id: u32,
            query_type: u32,
            additional_parameters: [u8; 8],
        }
        let query = PropertyQuery {
            property_id: STORAGE_SEEK_PENALTY_PROPERTY,
            query_type: 0,
            additional_parameters: [0; 8],
        };
        let mut desc = [0u32; 14];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &query as *const _ as *const c_void,
                std::mem::size_of::<PropertyQuery>() as u32,
                desc.as_mut_ptr() as *mut c_void,
                (desc.len() * 4) as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle as *mut c_void) };
        // STORAGE_SEEK_PENALTY_DESCRIPTOR: Version, DescriptorLength,
        // BOOLEAN SeekPenalty (padded to 4 bytes).
        if ok == 0 || returned < 12 {
            return true;
        }
        desc[2] != 0
    }

    /// Fast directory enumeration with mtime-based incremental reuse.
    pub(super) fn scan_all(
        roots: &[String],
        old: Option<(&Arc<HashMap<u64, IndexEntry>>, &Arc<HashMap<u64, u64>>)>,
        cancel: &AtomicBool,
        threads: usize,
    ) -> (Vec<IndexEntry>, HashMap<u64, u64>, usize) {
        let mut entries: Vec<IndexEntry> = Vec::new();
        let mut dir_mtimes: HashMap<u64, u64> = HashMap::new();
        let mut scanned = 0usize;
        let queue: Vec<DirWork> = roots
            .iter()
            .map(|r| DirWork {
                path: r.clone(),
                mtime: 0,
                depth: 0,
            })
            .collect();
        // Borrow cached entries instead of cloning millions of strings.
        let mut old_by_parent: HashMap<u64, Vec<&IndexEntry>> = HashMap::new();
        if let Some((old_entries, _)) = old {
            for e in old_entries.values() {
                old_by_parent.entry(e.parent_hash).or_default().push(e);
            }
        }

        let shared_queue = Mutex::new(queue);
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(threads);
            for _ in 0..threads {
                handles.push(scope.spawn(|| {
                    let mut local_entries = Vec::new();
                    let mut local_mtimes = HashMap::new();
                    let mut local_scanned = 0usize;
                    loop {
                        if cancel.load(AtomicOrdering::Relaxed) {
                            break;
                        }
                        let Some(work) = shared_queue.lock().unwrap().pop() else { break };
                        let dir_key = path_hash(work.path.trim_end_matches('\\'));
                        let reuse = if work.depth > 0 {
                            if let Some((_, old_mtimes)) = old {
                                old_mtimes.get(&dir_key).copied() == Some(work.mtime)
                                    && work.mtime != 0
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        local_mtimes.insert(dir_key, work.mtime);
                        if reuse {
                            // A directory's mtime only changes when one of its
                            // direct entries changes; an unchanged directory
                            // therefore guarantees its entire subtree is
                            // structurally unchanged. Copy all descendants.
                            let mut stack = vec![dir_key];
                            while let Some(k) = stack.pop() {
                                if let Some(list) = old_by_parent.get(&k) {
                                    for e in list {
                                        if e.is_dir {
                                            stack.push(path_hash(&e.path));
                                        }
                                        local_entries.push((*e).clone());
                                        local_scanned += 1;
                                    }
                                }
                            }
                            continue;
                        }
                        let pattern = wide(&join_path(&work.path, "*"));
                        let zero_ft = FileTime { low: 0, high: 0 };
                        let mut data = Win32FindDataW {
                            file_attributes: 0,
                            creation_time: zero_ft,
                            last_access_time: zero_ft,
                            last_write_time: zero_ft,
                            file_size_high: 0,
                            file_size_low: 0,
                            reserved0: 0,
                            reserved1: 0,
                            file_name: [0; 260],
                            alternate_file_name: [0; 14],
                        };
                        let handle = unsafe {
                            FindFirstFileExW(
                                pattern.as_ptr(),
                                FIND_EX_INFO_BASIC,
                                &mut data,
                                0,
                                std::ptr::null(),
                                FIND_FIRST_EX_LARGE_FETCH,
                            )
                        };
                        if handle == INVALID_HANDLE_VALUE {
                            continue;
                        }
                        loop {
                            if cancel.load(AtomicOrdering::Relaxed) {
                                break;
                            }
                            let name_len = data.file_name.iter().position(|&u| u == 0).unwrap_or(260);
                            let name = from_wide(&data.file_name[..name_len]);
                            if name != "." && name != ".." {
                                let full = join_path(&work.path, &name);
                                let is_dir = data.file_attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
                                let is_link = data.file_attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                                let size = if is_dir || is_link {
                                    0
                                } else {
                                    ((data.file_size_high as u64) << 32) | data.file_size_low as u64
                                };
                                local_entries.push(IndexEntry::new(
                                    full.clone(),
                                    is_dir,
                                    size,
                                    data.last_write_time.ticks(),
                                ));
                                local_scanned += 1;
                                if is_dir && !is_link && !skip_dir(&name) && work.depth < 64 {
                                    shared_queue.lock().unwrap().push(DirWork {
                                        path: full,
                                        mtime: data.last_write_time.ticks(),
                                        depth: work.depth + 1,
                                    });
                                }
                            }
                            if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                                break;
                            }
                        }
                        unsafe { FindClose(handle) };
                    }
                    (local_entries, local_mtimes, local_scanned)
                }));
            }
            for h in handles {
                let (e, m, s) = h.join().expect("scanner thread");
                entries.extend(e);
                dir_mtimes.extend(m);
                scanned += s;
            }
        });
        (entries, dir_mtimes, scanned)
    }

    /// Directory-stat incremental refresh using `FindFirstFileExW`.
    pub fn scan_refresh(
        store: &FastIndexStore,
        roots: &[String],
        cancel: &AtomicBool,
        replace_all: bool,
    ) -> Option<String> {
        let old = {
            let idx = store.index.read().unwrap();
            if idx.entries.is_empty() {
                None
            } else {
                Some((idx.entries.clone(), idx.dir_mtimes.clone()))
            }
        };
        let old_ref = old.as_ref().map(|(e, m)| (e, m));
        let threads = scan_threads(roots);
        let (entries, dir_mtimes, _) = scan_all(roots, old_ref, cancel, threads);
        if cancel.load(AtomicOrdering::Relaxed) {
            return None;
        }
        let files = entries.iter().filter(|e| !e.is_dir).count();
        let scope = if replace_all {
            String::new()
        } else {
            format!("{} · ", roots.join(" "))
        };
        let mode = if threads == 1 { "机械盘顺序扫描" } else { "并行扫描" };
        let note = format!(
            "{scope}目录索引已更新 · {} 个文件 / {} 个文件夹 · {mode}",
            files,
            entries.len().saturating_sub(files)
        );
        apply_scan(
            store,
            roots,
            entries,
            dir_mtimes,
            false,
            note.clone(),
            replace_all,
        );
        Some(note)
    }

    struct UsnRec {
        frn: u64,
        parent: u64,
        ts: u64,
        attrs: u32,
        reason: u32,
        name: String,
    }

    /// Parse one USN_RECORD_V2/V3 from the DeviceIoControl output buffer.
    fn parse_usn_record(buf: &[u8], off: usize, rec_len: usize) -> Option<UsnRec> {
        let major = u16::from_le_bytes(buf.get(off + 4..off + 6)?.try_into().ok()?);
        let (frn, parent, ts, attrs, reason, name_off, name_len) = if major >= 3 {
            if off + 80 > buf.len() {
                return None;
            }
            let frn = u64::from_le_bytes(buf[off + 8..off + 16].try_into().ok()?);
            let parent = u64::from_le_bytes(buf[off + 24..off + 32].try_into().ok()?);
            let ts = u64::from_le_bytes(buf[off + 48..off + 56].try_into().ok()?);
            let reason = u32::from_le_bytes(buf[off + 56..off + 60].try_into().ok()?);
            let attrs = u32::from_le_bytes(buf[off + 68..off + 72].try_into().ok()?);
            let nlen = u32::from_le_bytes(buf[off + 72..off + 76].try_into().ok()?) as usize;
            let noff = u32::from_le_bytes(buf[off + 76..off + 80].try_into().ok()?) as usize;
            (frn, parent, ts, attrs, reason, noff, nlen)
        } else {
            if off + 60 > buf.len() {
                return None;
            }
            let frn = u64::from_le_bytes(buf[off + 8..off + 16].try_into().ok()?);
            let parent = u64::from_le_bytes(buf[off + 16..off + 24].try_into().ok()?);
            let ts = u64::from_le_bytes(buf[off + 32..off + 40].try_into().ok()?);
            let reason = u32::from_le_bytes(buf[off + 40..off + 44].try_into().ok()?);
            let attrs = u32::from_le_bytes(buf[off + 52..off + 56].try_into().ok()?);
            let nlen = u16::from_le_bytes(buf[off + 56..off + 58].try_into().ok()?) as usize;
            let noff = u16::from_le_bytes(buf[off + 58..off + 60].try_into().ok()?) as usize;
            (frn, parent, ts, attrs, reason, noff, nlen)
        };
        if off + name_off + name_len > rec_len.min(buf.len()) {
            return None;
        }
        let units: Vec<u16> = buf[off + name_off..off + name_off + name_len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(UsnRec {
            frn: frn & 0x0000_FFFF_FFFF_FFFF,
            parent: parent & 0x0000_FFFF_FFFF_FFFF,
            ts,
            attrs,
            reason,
            name: from_wide(&units),
        })
    }

    /// Optional NTFS USN Change Journal accelerator. Only available when this
    /// process can open the raw volume with GENERIC_READ (administrator).
    pub struct UsnJournal {
        volume: String,
        other_roots: Vec<String>,
        handle: isize,
        journal_id: u64,
        next_usn: i64,
        initial: bool,
        frn_to_path: HashMap<u64, String>,
    }

    impl UsnJournal {
        pub fn open(roots: &[String]) -> Option<Self> {
            for (i, root) in roots.iter().enumerate() {
                let letter = root.chars().next()?;
                if !letter.is_ascii_alphabetic() {
                    continue;
                }
                let volume = format!(r"\\.\{}:", letter);
                let w = wide(&volume);
                let handle = unsafe {
                    CreateFileW(
                        w.as_ptr(),
                        0x8000_0000, // GENERIC_READ
                        0x0000_0001 | 0x0000_0002,
                        std::ptr::null(),
                        3, // OPEN_EXISTING
                        0,
                        INVALID_HANDLE_VALUE,
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    continue;
                }
                let mut journal = UsnJournalData {
                    journal_id: 0,
                    first_usn: 0,
                    next_usn: 0,
                    lowest_valid_usn: 0,
                    max_usn: 0,
                    maximum_size: 0,
                    allocation_delta: 0,
                };
                let mut returned = 0u32;
                let ok = unsafe {
                    DeviceIoControl(
                        handle,
                        FSCTL_QUERY_USN_JOURNAL,
                        std::ptr::null(),
                        0,
                        &mut journal as *mut _ as *mut c_void,
                        std::mem::size_of::<UsnJournalData>() as u32,
                        &mut returned,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 {
                    unsafe { CloseHandle(handle as *mut c_void) };
                    continue;
                }
                let mut frn_to_path = HashMap::new();
                frn_to_path.insert(5, root.trim_end_matches('\\').to_string());
                let mut other_roots = roots.to_vec();
                other_roots.remove(i);
                return Some(Self {
                    volume: root.clone(),
                    other_roots,
                    handle,
                    journal_id: journal.journal_id,
                    next_usn: journal.next_usn,
                    initial: true,
                    frn_to_path,
                });
            }
            None
        }

        pub fn refresh(
            &mut self,
            store: &FastIndexStore,
            cancel: &AtomicBool,
            include_other: bool,
        ) -> Option<String> {
            let was_initial = self.initial;
            let mut entries: Vec<IndexEntry> = Vec::new();
            let mut dir_mtimes: HashMap<u64, u64> = HashMap::new();
            let mut buf = vec![0u8; 1024 * 1024];
            if self.initial {
                let mut start_frn = 0u64;
                let high_usn = self.next_usn;
                loop {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        return None;
                    }
                    let mut input = MftEnumData {
                        start_frn,
                        low_usn: 0,
                        high_usn,
                    };
                    let mut returned = 0u32;
                    let ok = unsafe {
                        DeviceIoControl(
                            self.handle,
                            FSCTL_ENUM_USN_DATA,
                            &mut input as *mut _ as *mut c_void,
                            std::mem::size_of::<MftEnumData>() as u32,
                            buf.as_mut_ptr() as *mut c_void,
                            buf.len() as u32,
                            &mut returned,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || returned <= 8 {
                        break;
                    }
                    let next = u64::from_le_bytes(buf[0..8].try_into().unwrap());
                    if next <= start_frn {
                        break;
                    }
                    start_frn = next;
                    let mut off = 8usize;
                    while off < returned as usize {
                        let rec_len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                        if rec_len < 60 || off + rec_len > returned as usize {
                            break;
                        }
                        let Some(rec) = parse_usn_record(&buf, off, rec_len) else { break };
                        off += rec_len;
                        let parent_path = self
                            .frn_to_path
                            .get(&rec.parent)
                            .cloned()
                            .unwrap_or_else(|| self.volume.trim_end_matches('\\').to_string());
                        let full = join_path(&parent_path, &rec.name);
                        self.frn_to_path.insert(rec.frn, full.clone());
                        let is_dir = rec.attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
                        if is_dir {
                            dir_mtimes.insert(path_hash(&full), rec.ts);
                        }
                        entries.push(IndexEntry::new(full, is_dir, 0, rec.ts));
                    }
                }
                self.initial = false;
            } else {
                loop {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        return None;
                    }
                    let mut input = ReadUsnJournalData {
                        start_usn: self.next_usn,
                        reason_mask: 0xFFFF_FFFF,
                        return_only_on_close: 0,
                        timeout: 0,
                        bytes_to_wait_for: 0,
                        journal_id: self.journal_id,
                    };
                    let mut returned = 0u32;
                    let ok = unsafe {
                        DeviceIoControl(
                            self.handle,
                            FSCTL_READ_USN_JOURNAL,
                            &mut input as *mut _ as *mut c_void,
                            std::mem::size_of::<ReadUsnJournalData>() as u32,
                            buf.as_mut_ptr() as *mut c_void,
                            buf.len() as u32,
                            &mut returned,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || returned <= 8 {
                        break;
                    }
                    let next_usn = i64::from_le_bytes(buf[0..8].try_into().unwrap());
                    if next_usn <= self.next_usn {
                        break;
                    }
                    self.next_usn = next_usn;
                    let mut off = 8usize;
                    while off < returned as usize {
                        let rec_len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                        if rec_len < 60 || off + rec_len > returned as usize {
                            break;
                        }
                        let Some(rec) = parse_usn_record(&buf, off, rec_len) else { break };
                        off += rec_len;
                        let removed = rec.reason & USN_REASON_FILE_DELETE != 0
                            || (rec.reason & USN_REASON_RENAME_OLD_NAME != 0
                                && rec.reason & USN_REASON_RENAME_NEW_NAME == 0);
                        if removed {
                            if let Some(old) = self.frn_to_path.remove(&rec.frn) {
                                let mut guard = store.index.write().unwrap();
                                Arc::make_mut(&mut guard.entries).remove(&path_hash(&old));
                            }
                        }
                        if rec.reason & (USN_REASON_FILE_CREATE | USN_REASON_RENAME_NEW_NAME) != 0 {
                            let parent_path = self
                                .frn_to_path
                                .get(&rec.parent)
                                .cloned()
                                .unwrap_or_else(|| self.volume.trim_end_matches('\\').to_string());
                            let full = join_path(&parent_path, &rec.name);
                            self.frn_to_path.insert(rec.frn, full.clone());
                            let e = IndexEntry::new(
                                full,
                                rec.attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
                                0,
                                rec.ts,
                            );
                            let mut guard = store.index.write().unwrap();
                            Arc::make_mut(&mut guard.entries).insert(path_hash(&e.path), e);
                        }
                    }
                    if (returned as usize) < buf.len() {
                        break;
                    }
                }
            }
            let mut roots = vec![self.volume.clone()];
            if include_other && !self.other_roots.is_empty() {
                let old = {
                    let idx = store.index.read().unwrap();
                    Some((idx.entries.clone(), idx.dir_mtimes.clone()))
                };
                let old_ref = old.as_ref().map(|(e, m)| (e, m));
                let threads = scan_threads(&self.other_roots);
                let (more, more_mtimes, _) = scan_all(&self.other_roots, old_ref, cancel, threads);
                if cancel.load(AtomicOrdering::Relaxed) {
                    return None;
                }
                entries.extend(more);
                dir_mtimes.extend(more_mtimes);
                roots.extend(self.other_roots.iter().cloned());
            }
            if cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            let note = if was_initial {
                "NTFS USN 索引已建立 · 手动更新模式".to_string()
            } else {
                format!("NTFS USN 增量更新 · USN {} · 手动更新模式", self.next_usn)
            };
            if was_initial || include_other {
                apply_scan(store, &roots, entries, dir_mtimes, true, note.clone(), true);
            }
            Some(note)
        }
    }
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, size: u64) -> IndexEntry {
        IndexEntry::new(path.to_string(), false, size, 0)
    }

    #[test]
    fn substring_matching_is_case_insensitive_by_default() {
        let mixed = entry(r"C:\Docs\Hello World.TXT", 0);
        let cjk = entry(r"C:\Docs\中文File名.txt", 0);
        let mut q = FastQuery {
            needle: "world".into(),
            ..Default::default()
        };
        q.prepare();
        assert!(q.matches(&mixed));
        q.needle = "file".into();
        q.prepare();
        assert!(q.matches(&cjk));
        q.needle = "xyz".into();
        q.prepare();
        assert!(!q.matches(&mixed));
        q.needle = "hello".into();
        q.case_sensitive = true;
        q.prepare();
        assert!(!q.matches(&mixed));
        q.needle = "Hello".into();
        q.prepare();
        assert!(q.matches(&mixed));
    }

    #[test]
    fn case_insensitive_compare_orders_ascii_and_unicode() {
        assert_eq!(cmp_ci("Alpha", "alpha.txt"), Ordering::Less);
        assert_eq!(cmp_ci("B.txt", "a.txt"), Ordering::Greater);
    }

    #[test]
    fn query_matches_name_or_path_and_respects_scope_and_dirs() {
        let mut e = entry(r"C:\Work\2024\report.pdf", 1024);
        e.path = e.path.to_uppercase();
        let mut q = FastQuery {
            needle: "2024".into(),
            ..Default::default()
        };
        q.prepare();
        assert!(q.matches(&e));
        let mut scoped = FastQuery {
            needle: "report".into(),
            scope: Some(r"C:\work\2024".into()),
            ..Default::default()
        };
        scoped.prepare();
        assert!(scoped.matches(&e));
        let dir = IndexEntry::new(r"C:\Work\2024".into(), true, 0, 0);
        let mut plain = FastQuery {
            needle: "2024".into(),
            ..Default::default()
        };
        plain.prepare();
        assert!(!plain.matches(&dir));
        let mut with_dirs = FastQuery {
            needle: "2024".into(),
            include_dirs: true,
            ..Default::default()
        };
        with_dirs.prepare();
        assert!(with_dirs.matches(&dir));
    }

    #[test]
    fn index_query_ranks_and_limits() {
        let mut map = HashMap::new();
        for name in ["zeta.txt", "alpha.txt", "beta.txt", "Alpha 2.txt"] {
            let p = format!("C:\\Docs\\{name}");
            let e = entry(&p, 10);
            map.insert(path_hash(&e.path), e);
        }
        let idx = FastIndex {
            entries: Arc::new(map),
            ..Default::default()
        };
        let q = FastQuery {
            needle: "txt".into(),
            ..Default::default()
        };
        let hits = idx.query(&q, 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "Alpha 2.txt");
        assert_eq!(hits[1].name, "alpha.txt");
    }

    #[test]
    fn cache_round_trip_preserves_entries() {
        let mut idx = FastIndex::default();
        Arc::make_mut(&mut idx.entries).insert(
            path_hash(r"C:\Books\三体.txt"),
            IndexEntry::new(r"C:\Books\三体.txt".into(), false, 12345, 99),
        );
        Arc::make_mut(&mut idx.dir_mtimes).insert(path_hash("C:\\Books"), 123456);
        let mut buf = Vec::new();
        buf.extend_from_slice(b"DFIDX002");
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&(idx.entries.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(idx.dir_mtimes.len() as u32).to_le_bytes());
        for e in idx.entries.values() {
            write_str(&mut buf, &e.path);
            buf.push(e.is_dir as u8);
            buf.extend_from_slice(&e.size.to_le_bytes());
            buf.extend_from_slice(&e.modified.to_le_bytes());
            buf.extend_from_slice(&e.parent_hash.to_le_bytes());
        }
        for (&h, &m) in idx.dir_mtimes.iter() {
            buf.extend_from_slice(&h.to_le_bytes());
            buf.extend_from_slice(&m.to_le_bytes());
        }
        let mut p = 0usize;
        assert_eq!(&buf[0..8], b"DFIDX002");
        p = 8;
        assert_eq!(read_u32(&buf, &mut p), Some(2));
        let count = read_u32(&buf, &mut p).unwrap() as usize;
        let dir_count = read_u32(&buf, &mut p).unwrap() as usize;
        let mut restored = HashMap::new();
        for _ in 0..count {
            let path = read_str(&buf, &mut p).unwrap().to_string();
            let is_dir = buf[p] != 0;
            p += 1;
            let size = read_u64(&buf, &mut p).unwrap();
            let modified = read_u64(&buf, &mut p).unwrap();
            let parent_hash = read_u64(&buf, &mut p).unwrap();
            let mut e = IndexEntry::new(path, is_dir, size, modified);
            e.parent_hash = parent_hash;
            restored.insert(path_hash(&e.path), e);
        }
        for _ in 0..dir_count {
            let h = read_u64(&buf, &mut p).unwrap();
            let m = read_u64(&buf, &mut p).unwrap();
            idx.dir_mtimes.iter().find(|(k, _)| **k == h).unwrap();
            assert_eq!(m, 123456);
        }
        assert_eq!(restored.len(), 1);
    }

    #[test]
    fn manual_store_starts_without_index() {
        let store = FastIndexStore::new();
        let status = store.status();
        assert_eq!(status.phase, IndexPhase::Idle);
        assert_eq!(status.entries, 0);
        store.unload();
        assert_eq!(store.status().entries, 0);
    }

    #[test]
    fn partial_scan_merge_keeps_other_roots() {
        let store = FastIndexStore::new();
        {
            let mut idx = store.index.write().unwrap();
            idx.entries = Arc::new(HashMap::from([
                (path_hash(r"C:\a.txt"), IndexEntry::new(r"C:\a.txt".into(), false, 1, 1)),
                (path_hash(r"D:\b.txt"), IndexEntry::new(r"D:\b.txt".into(), false, 2, 2)),
            ]));
        }
        apply_scan(
            &store,
            &[r"D:\".into()],
            vec![IndexEntry::new(r"D:\c.txt".into(), false, 3, 3)],
            HashMap::new(),
            false,
            "ok".into(),
            false,
        );
        let idx = store.index.read().unwrap();
        assert!(idx.entries.contains_key(&path_hash(r"C:\a.txt")));
        assert!(!idx.entries.contains_key(&path_hash(r"D:\b.txt")));
        assert!(idx.entries.contains_key(&path_hash(r"D:\c.txt")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_scanner_indexes_nested_files_and_reuses_unchanged_dirs() {
        let base = std::env::temp_dir().join(format!("df_fast_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("alpha.txt"), b"12345").unwrap();
        std::fs::write(base.join("sub").join("beta.log"), b"1234567890").unwrap();
        let root = base.to_string_lossy().into_owned();
        let roots = vec![root.clone()];
        let cancel = AtomicBool::new(false);
        let (entries, mtimes, _) = win::scan_all(&roots, None, &cancel, 1);
        let map: HashMap<String, &IndexEntry> = entries.iter().map(|e| (e.path.clone(), e)).collect();
        let a = map.get(&format!("{root}\\alpha.txt")).unwrap();
        let b = map.get(&format!("{root}\\sub\\beta.log")).unwrap();
        assert_eq!(a.size, 5);
        assert_eq!(b.size, 10);
        assert!(a.modified > 0);
        assert_eq!(mtimes.len(), 2);
        let old = (Arc::new(map.into_iter().map(|(k, v)| (path_hash(&k), v.clone())).collect()), Arc::new(mtimes));
        let (again, _, _) = win::scan_all(&roots, Some((&old.0, &old.1)), &cancel, 1);
        assert_eq!(again.len(), entries.len());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Optional real-machine check: build the whole-disk index and report how
    /// many entries it found and how long a query takes. Run with
    /// `cargo test --release -- --ignored full_disk_index_smoke --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn full_disk_index_smoke() {
        let start = Instant::now();
        let store = FastIndexStore::new();
        store.request_refresh(false, None);
        let mut status = store.status();
        while start.elapsed() < Duration::from_secs(90) {
            std::thread::sleep(Duration::from_millis(250));
            status = store.status();
            if status.phase == IndexPhase::Ready
                && status.entries > 1000
                && (status.note.contains("已更新")
                    || status.note.contains("已建立")
                    || status.note.contains("增量更新"))
            {
                break;
            }
        }
        let q = FastQuery {
            needle: ".txt".into(),
            ..Default::default()
        };
        let q_start = Instant::now();
        let hits = store.query(&q, 20_000);
        println!(
            "index: {} entries in {:?}, roots={:?}, note={}",
            status.entries,
            start.elapsed(),
            status.roots,
            status.note
        );
        println!(
            "query '.txt': {} results in {:?}",
            hits.len(),
            q_start.elapsed()
        );
        assert!(status.entries > 1000);
        assert!(!hits.is_empty());
        store.unload();
    }
}
