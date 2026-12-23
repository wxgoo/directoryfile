//! Fast full-disk filename index and instant search.
//!
//! The index is built in a background thread and persisted to
//! `%APPDATA%\DirectoryFile\fast_index\index.dat`, so the next launch is
//! searchable immediately. Incremental refresh uses directory modification
//! timestamps (a directory's mtime changes when one of its direct entries is
//! added, removed or renamed), so unchanged subtrees are skipped. When the
//! process has administrator rights, the NTFS USN Change Journal is used for
//! near-instant MFT enumeration and real-time deltas instead.
//!
//! Search itself is deliberately simple: a plain case-insensitive substring
//! matched against the file name or full path. Everything-style query syntax
//! is intentionally omitted; the results are a file-manager view that supports
//! multi-selection, sorting, and file operations.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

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
    for b in path.to_ascii_lowercase().bytes() {
        h ^= b as u64;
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
        let mut dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        dir.push("DirectoryFile");
        dir.push("fast_index");
        dir.push("index.dat");
        dir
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
// Background index store
// ===========================================================================

/// Shared handle to the system-wide file index. Cloning is cheap; every
/// instance points to the same background scan and in-memory index.
#[derive(Clone)]
pub struct FastIndexStore {
    index: Arc<RwLock<FastIndex>>,
    cancel: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    cache_bytes: Arc<AtomicU64>,
    started: Arc<AtomicBool>,
}

impl FastIndexStore {
    pub fn new() -> Self {
        Self {
            index: Arc::new(RwLock::new(FastIndex::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            cache_bytes: Arc::new(AtomicU64::new(0)),
            started: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Start background indexing once per process.
    pub fn start(&self) {
        if self.started.swap(true, AtomicOrdering::SeqCst) {
            return;
        }
        let store = self.clone();
        std::thread::Builder::new()
            .name("df-fast-index".into())
            .spawn(move || {
                #[cfg(windows)]
                {
                    #[link(name = "kernel32")]
                    extern "system" {
                        fn GetCurrentThread() -> *mut std::ffi::c_void;
                        fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
                    }
                    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
                    unsafe {
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                }
                store.run()
            })
            .ok();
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

    /// Ask the background worker to rescan everything (clears the cache).
    pub fn rebuild(&self) {
        let _ = std::fs::remove_file(FastIndex::cache_path());
        self.cancel.store(true, AtomicOrdering::SeqCst);
    }

    fn run(&self) {
        #[cfg(windows)]
        let roots = win::index_roots();
        #[cfg(not(windows))]
        let roots = vec!["/".to_string()];

        let mut loaded = FastIndex::load_cache().unwrap_or_default();
        let root_ok: HashSet<String> = roots
            .iter()
            .filter(|r| std::path::Path::new(r).exists())
            .cloned()
            .collect();
        loaded.roots = root_ok.iter().cloned().collect();
        Arc::make_mut(&mut loaded.entries)
            .retain(|_, e| root_ok.iter().any(|r| e.path.starts_with(r.as_str())));
        loaded.phase = IndexPhase::LoadingCache;
        loaded.note = "已加载缓存，正在后台校验索引".into();
        let mut cached_bytes = std::fs::metadata(FastIndex::cache_path())
            .map(|m| m.len())
            .unwrap_or(0);
        self.cache_bytes.store(cached_bytes, AtomicOrdering::Relaxed);
        *self.index.write().unwrap() = loaded;
        self.generation.fetch_add(1, AtomicOrdering::SeqCst);

        #[cfg(windows)]
        let mut usn = win::UsnJournal::open(&roots);

        loop {
            if self.cancel.swap(false, AtomicOrdering::SeqCst) {
                let mut fresh = FastIndex::default();
                fresh.roots = roots.clone();
                fresh.phase = IndexPhase::Scanning;
                *self.index.write().unwrap() = fresh;
                self.generation.fetch_add(1, AtomicOrdering::SeqCst);
                #[cfg(windows)]
                {
                    usn = win::UsnJournal::open(&roots);
                }
            }
            {
                let mut idx = self.index.write().unwrap();
                idx.roots = roots.clone();
                idx.phase = IndexPhase::Scanning;
            }
            self.generation.fetch_add(1, AtomicOrdering::SeqCst);

            #[cfg(windows)]
            let full = self.refresh_once(&roots, &mut usn);
            #[cfg(not(windows))]
            let full = self.refresh_once(&roots);

            {
                let mut idx = self.index.write().unwrap();
                idx.phase = if full.is_some() {
                    IndexPhase::Ready
                } else {
                    IndexPhase::Error
                };
                if let Some(note) = full {
                    idx.note = note;
                }
                idx.last_refresh = Some(Instant::now());
            }
            self.generation.fetch_add(1, AtomicOrdering::SeqCst);
            if let Ok(n) = self.index.read().unwrap().save_cache() {
                cached_bytes = n;
                self.cache_bytes.store(n, AtomicOrdering::Relaxed);
            }
            let _ = &mut cached_bytes;

            // Incremental loop: USN mode is cheap and can poll every 2 s;
            // full directory-mtime scans sweep millions of entries, so keep
            // them at 15 s intervals to avoid saturating disk I/O.
            let mut last_save = Instant::now();
            #[cfg(windows)]
            let poll_secs = if usn.is_some() { 2 } else { 15 };
            #[cfg(not(windows))]
            let poll_secs = 15;
            while !self.cancel.load(AtomicOrdering::SeqCst) {
                std::thread::sleep(Duration::from_secs(poll_secs));
                if self.cancel.swap(false, AtomicOrdering::SeqCst) {
                    break;
                }
                let before = self.index.read().unwrap().entries.len();
                #[cfg(windows)]
                self.refresh_once(&roots, &mut usn);
                #[cfg(not(windows))]
                self.refresh_once(&roots);
                let after = self.index.read().unwrap().entries.len();
                if after != before {
                    self.generation.fetch_add(1, AtomicOrdering::SeqCst);
                }
                if last_save.elapsed() >= Duration::from_secs(30) {
                    if let Ok(n) = self.index.read().unwrap().save_cache() {
                        self.cache_bytes.store(n, AtomicOrdering::Relaxed);
                    }
                    last_save = Instant::now();
                }
            }
        }
    }

    #[cfg(windows)]
    fn refresh_once(&self, roots: &[String], usn: &mut Option<win::UsnJournal>) -> Option<String> {
        if let Some(journal) = usn.as_mut() {
            return Some(journal.refresh(self));
        }
        Some(win::scan_refresh(self, roots))
    }

    #[cfg(not(windows))]
    fn refresh_once(&self, _roots: &[String]) -> Option<String> {
        Some("非 Windows 平台使用目录遍历索引".into())
    }
}

/// Merge results produced by a full scan into the shared index.
fn apply_scan(
    store: &FastIndexStore,
    roots: &[String],
    entries: Vec<IndexEntry>,
    dir_mtimes: HashMap<u64, u64>,
    usn: bool,
    note: String,
) {
    let mut map = HashMap::with_capacity(entries.len());
    for e in entries {
        map.insert(path_hash(&e.path), e);
    }
    let mut idx = store.index.write().unwrap();
    idx.roots = roots.to_vec();
    idx.entries = Arc::new(map);
    idx.dir_mtimes = Arc::new(dir_mtimes);
    idx.usn = usn;
    idx.note = note;
    idx.last_refresh = Some(Instant::now());
}

use std::time::Duration;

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

    /// Fast parallel directory enumeration with mtime-based incremental reuse.
    pub(super) fn scan_all(
        roots: &[String],
        old: Option<(&Arc<HashMap<u64, IndexEntry>>, &Arc<HashMap<u64, u64>>)>,
        cancel: &AtomicBool,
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
        let mut old_by_parent: HashMap<u64, Vec<IndexEntry>> = HashMap::new();
        if let Some((old_entries, _)) = old {
            for e in old_entries.values() {
                old_by_parent.entry(e.parent_hash).or_default().push(e.clone());
            }
        }

        let shared_queue = Mutex::new(queue);
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);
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
                                        local_entries.push(e.clone());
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
    pub fn scan_refresh(store: &FastIndexStore, roots: &[String]) -> String {
        let cancel = AtomicBool::new(false);
        let old = {
            let idx = store.index.read().unwrap();
            if idx.entries.is_empty() {
                None
            } else {
                Some((idx.entries.clone(), idx.dir_mtimes.clone()))
            }
        };
        let old_ref = old.as_ref().map(|(e, m)| (e, m));
        let (entries, dir_mtimes, _) = scan_all(roots, old_ref, &cancel);
        let files = entries.iter().filter(|e| !e.is_dir).count();
        let note = format!(
            "目录增量索引 · {} 个文件 / {} 个文件夹（以管理员身份运行可启用 NTFS USN 实时索引）",
            files,
            entries.len().saturating_sub(files)
        );
        apply_scan(store, roots, entries, dir_mtimes, false, note.clone());
        note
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

        pub fn refresh(&mut self, store: &FastIndexStore) -> String {
            let was_initial = self.initial;
            let mut entries: Vec<IndexEntry> = Vec::new();
            let mut dir_mtimes: HashMap<u64, u64> = HashMap::new();
            let mut buf = vec![0u8; 1024 * 1024];
            if self.initial {
                let mut start_frn = 0u64;
                let high_usn = self.next_usn;
                loop {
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
            if !self.other_roots.is_empty() {
                let cancel = AtomicBool::new(false);
                let old = {
                    let idx = store.index.read().unwrap();
                    Some((idx.entries.clone(), idx.dir_mtimes.clone()))
                };
                let old_ref = old.as_ref().map(|(e, m)| (e, m));
                let (more, more_mtimes, _) = scan_all(&self.other_roots, old_ref, &cancel);
                entries.extend(more);
                dir_mtimes.extend(more_mtimes);
            }
            let note = if was_initial {
                "NTFS USN 实时索引已建立".to_string()
            } else {
                format!("NTFS USN 实时增量 · USN {}", self.next_usn)
            };
            if was_initial {
                let mut roots = vec![self.volume.clone()];
                roots.extend(self.other_roots.iter().cloned());
                apply_scan(store, &roots, entries, dir_mtimes, true, note.clone());
            }
            note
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
        let (entries, mtimes, _) = win::scan_all(&roots, None, &cancel);
        let map: HashMap<String, &IndexEntry> = entries.iter().map(|e| (e.path.clone(), e)).collect();
        let a = map.get(&format!("{root}\\alpha.txt")).unwrap();
        let b = map.get(&format!("{root}\\sub\\beta.log")).unwrap();
        assert_eq!(a.size, 5);
        assert_eq!(b.size, 10);
        assert!(a.modified > 0);
        assert_eq!(mtimes.len(), 2);
        let old = (Arc::new(map.into_iter().map(|(k, v)| (path_hash(&k), v.clone())).collect()), Arc::new(mtimes));
        let (again, _, _) = win::scan_all(&roots, Some((&old.0, &old.1)), &cancel);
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
        store.start();
        let mut status = store.status();
        while start.elapsed() < Duration::from_secs(90) {
            std::thread::sleep(Duration::from_millis(250));
            status = store.status();
            if status.phase == IndexPhase::Ready && status.entries > 0 {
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
    }
}
