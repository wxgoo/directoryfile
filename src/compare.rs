//! Folder comparison: scan two directories into maps keyed by relative path,
//! pair them up, and decide which side is newer/different. Pure logic so the
//! matching and the sync plan can be unit-tested without a window.
//!
//! Directory Opus / Beyond Compare style: the two panes are the two sides. A
//! row is one relative path; it can exist on the left only, the right only, or
//! both. When it exists on both, a configurable key (size, modified time, or
//! file content) decides whether they are "same" or "different".

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What "different" means when an item exists on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareBy {
    /// Name only: any path present on both sides is "same".
    Name,
    /// Size (and kind) must match.
    Size,
    /// Modified time must match (within a small tolerance).
    Time,
    /// Size and modified time both match.
    SizeAndTime,
    /// File bytes are hashed and compared. Folders are compared by listing.
    Content,
}

impl CompareBy {
    pub const ALL: [CompareBy; 5] = [
        CompareBy::Name,
        CompareBy::Size,
        CompareBy::Time,
        CompareBy::SizeAndTime,
        CompareBy::Content,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CompareBy::Name => "仅名称",
            CompareBy::Size => "大小",
            CompareBy::Time => "修改时间",
            CompareBy::SizeAndTime => "大小+时间",
            CompareBy::Content => "文件内容",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            CompareBy::Name => "Name only",
            CompareBy::Size => "Size",
            CompareBy::Time => "Modified",
            CompareBy::SizeAndTime => "Size + time",
            CompareBy::Content => "Content",
        }
    }
}

/// Metadata kept for one side of a compared path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub is_dir: bool,
    pub size: u64,
    /// Seconds since UNIX epoch; 0 when unavailable.
    pub mtime: i64,
    /// A content hash, computed lazily only for `CompareBy::Content`.
    pub hash: Option<u64>,
}

/// One row of the comparison result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diff {
    /// Only present on the left pane.
    LeftOnly,
    /// Only present on the right pane.
    RightOnly,
    /// Present on both but considered different.
    Different,
    /// Present on both and considered the same.
    Same,
}

impl Diff {
    pub fn label(self) -> &'static str {
        match self {
            Diff::LeftOnly => "仅左侧",
            Diff::RightOnly => "仅右侧",
            Diff::Different => "不同",
            Diff::Same => "相同",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Diff::LeftOnly => "Left only",
            Diff::RightOnly => "Right only",
            Diff::Different => "Different",
            Diff::Same => "Same",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    /// Path relative to the compared root, using `/` separators.
    pub rel: String,
    pub left: Option<Meta>,
    pub right: Option<Meta>,
    pub diff: Diff,
}

/// Decide whether two metas are the same under `by`. `hash` is only consulted
/// for `CompareBy::Content`; callers that need it must run [`fill_hashes`].
pub fn metas_equal(a: &Meta, b: &Meta, by: CompareBy) -> bool {
    if a.is_dir != b.is_dir {
        return false;
    }
    match by {
        CompareBy::Name => true,
        CompareBy::Size => a.size == b.size,
        CompareBy::Time => a.mtime.abs_diff(b.mtime) <= 1,
        CompareBy::SizeAndTime => a.size == b.size && a.mtime.abs_diff(b.mtime) <= 1,
        CompareBy::Content => match (a.hash, b.hash) {
            (Some(x), Some(y)) => x == y,
            // Without hashes, fall back to size+time rather than reporting a
            // false "same" for two arbitrary files.
            _ => a.size == b.size && a.mtime.abs_diff(b.mtime) <= 1,
        },
    }
}

fn meta_of(path: &Path) -> Option<Meta> {
    let md = fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some(Meta {
        is_dir: md.is_dir(),
        size: if md.is_dir() { 0 } else { md.len() },
        mtime,
        hash: None,
    })
}

/// FNV-1a 64 over the file's bytes, streamed in chunks so big files do not
/// load entirely into memory. Deterministic and dependency-free; combined
/// with the length it is more than enough to spot file differences.
pub fn file_hash(path: &Path) -> Option<u64> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut h: u64 = 0xcbf2_9c4d_242b_7462;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    Some(h)
}

/// Fill in content hashes for a row (only files need it). Returns a copy of
/// the row with hashes set; kept pure so the caller decides when to pay the
/// I/O cost.
pub fn with_hashes(mut row: Row, left_root: &Path, right_root: &Path) -> Row {
    if let Some(m) = row.left.as_mut() {
        if !m.is_dir {
            m.hash = file_hash(&left_root.join(&row.rel));
        }
    }
    if let Some(m) = row.right.as_mut() {
        if !m.is_dir {
            m.hash = file_hash(&right_root.join(&row.rel));
        }
    }
    row
}

/// Walk a directory, returning a map of `/`-separated relative path -> meta.
/// Hidden entries are included; the comparison should be faithful to what is
/// on disk. Symlinks are skipped to avoid loops.
fn scan(root: &Path) -> BTreeMap<String, Meta> {
    let mut out = BTreeMap::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let path = entry.path();
            if let Some(meta) = meta_of(&path) {
                if meta.is_dir {
                    stack.push((path, rel.clone()));
                }
                out.insert(rel, meta);
            }
        }
    }
    out
}

/// Compare `left` and `right` recursively and return one row per relative
/// path, sorted by path. When `by == Content`, file hashes are computed for
/// paths present on both sides (the expensive case).
pub fn compare(left: &Path, right: &Path, by: CompareBy, recursive: bool) -> Vec<Row> {
    let (lm, rm) = if recursive {
        (scan(left), scan(right))
    } else {
        (scan_shallow(left), scan_shallow(right))
    };
    let keys: HashSet<&str> = lm.keys().chain(rm.keys()).map(|s| s.as_str()).collect();
    let mut keys: Vec<String> = keys.into_iter().map(str::to_string).collect();
    keys.sort();
    let mut rows = Vec::with_capacity(keys.len());
    for rel in keys {
        let l = lm.get(&rel).cloned();
        let r = rm.get(&rel).cloned();
        let diff = match (&l, &r) {
            (Some(_), None) => Diff::LeftOnly,
            (None, Some(_)) => Diff::RightOnly,
            (Some(a), Some(b)) => {
                let mut a = a.clone();
                let mut b = b.clone();
                if by == CompareBy::Content && !a.is_dir {
                    a.hash = file_hash(&left.join(&rel));
                    b.hash = file_hash(&right.join(&rel));
                }
                if metas_equal(&a, &b, by) {
                    Diff::Same
                } else {
                    Diff::Different
                }
            }
            (None, None) => unreachable!(),
        };
        rows.push(Row { rel, left: l, right: r, diff });
    }
    rows
}

fn scan_shallow(root: &Path) -> BTreeMap<String, Meta> {
    let mut out = BTreeMap::new();
    let Ok(rd) = fs::read_dir(root) else { return out };
    for entry in rd.flatten() {
        if let Ok(ft) = entry.file_type() {
            if ft.is_symlink() {
                continue;
            }
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(meta) = meta_of(&entry.path()) {
            out.insert(name, meta);
        }
    }
    out
}

/// A concrete sync operation, produced from selected rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncOp {
    /// Copy source to destination (source path is absolute on one side).
    Copy { from: PathBuf, to: PathBuf },
    /// Delete a path that exists on only one side.
    Delete(PathBuf),
}

/// Build the sync plan for a set of selected rows under a direction.
///
/// * `LeftToRight`: copy left-only and different rows left -> right; delete
///   right-only rows.
/// * `RightToLeft`: the mirror image.
///
/// `include_same` is accepted for API completeness but "same" rows are never
/// copied — there is nothing to change.
pub fn sync_plan(
    rows: &[Row],
    left_root: &Path,
    right_root: &Path,
    to_right: bool,
    include_same: bool,
) -> Vec<SyncOp> {
    let mut ops = Vec::new();
    for row in rows {
        if row.diff == Diff::Same && !include_same {
            continue;
        }
        let lp = left_root.join(&row.rel);
        let rp = right_root.join(&row.rel);
        match (to_right, row.diff) {
            (true, Diff::LeftOnly) | (true, Diff::Different) => {
                if row.left.is_some() {
                    ops.push(SyncOp::Copy { from: lp, to: rp });
                }
            }
            (true, Diff::RightOnly) => ops.push(SyncOp::Delete(rp)),
            (false, Diff::RightOnly) | (false, Diff::Different) => {
                if row.right.is_some() {
                    ops.push(SyncOp::Copy { from: rp, to: lp });
                }
            }
            (false, Diff::LeftOnly) => ops.push(SyncOp::Delete(lp)),
            _ => {}
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn meta(dir: bool, size: u64, mtime: i64) -> Meta {
        Meta { is_dir: dir, size, mtime, hash: None }
    }

    #[test]
    fn metas_equal_respects_each_key() {
        let a = meta(false, 100, 1000);
        let b = meta(false, 100, 1000);
        assert!(metas_equal(&a, &b, CompareBy::Name));
        assert!(metas_equal(&a, &b, CompareBy::Size));
        assert!(metas_equal(&a, &b, CompareBy::Time));
        assert!(metas_equal(&a, &b, CompareBy::SizeAndTime));

        let c = meta(false, 200, 1000);
        assert!(metas_equal(&a, &c, CompareBy::Name));
        assert!(!metas_equal(&a, &c, CompareBy::Size));
        assert!(metas_equal(&a, &c, CompareBy::Time));

        let d = meta(false, 100, 5000);
        assert!(!metas_equal(&a, &d, CompareBy::Time));
        assert!(!metas_equal(&a, &d, CompareBy::SizeAndTime));
    }

    #[test]
    fn one_second_clock_skew_is_tolerated() {
        let a = meta(false, 10, 1000);
        let b = meta(false, 10, 1001);
        assert!(metas_equal(&a, &b, CompareBy::Time));
    }

    #[test]
    fn content_hash_differs_for_different_bytes() {
        let dir = std::env::temp_dir().join(format!("df_hash_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        fs::write(&a, b"hello world").unwrap();
        fs::write(&b, b"hello wurld").unwrap();
        assert_ne!(file_hash(&a), file_hash(&b));
        assert_eq!(file_hash(&a), file_hash(&a));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compare_pairs_left_right_different_and_same() {
        let base = std::env::temp_dir().join(format!("df_cmp_{}", std::process::id()));
        let l = base.join("L");
        let r = base.join("R");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&l).unwrap();
        fs::create_dir_all(&r).unwrap();
        fs::write(l.join("same.txt"), b"same").unwrap();
        fs::write(r.join("same.txt"), b"same").unwrap();
        fs::write(l.join("left.txt"), b"only left").unwrap();
        fs::write(r.join("right.txt"), b"only right").unwrap();
        fs::write(l.join("diff.txt"), b"aaa").unwrap();
        fs::write(r.join("diff.txt"), b"bbbbbb").unwrap();

        let rows = compare(&l, &r, CompareBy::Size, false);
        let by = |rel: &str| rows.iter().find(|x| x.rel == rel).unwrap().diff;
        assert_eq!(by("same.txt"), Diff::Same);
        assert_eq!(by("left.txt"), Diff::LeftOnly);
        assert_eq!(by("right.txt"), Diff::RightOnly);
        assert_eq!(by("diff.txt"), Diff::Different);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn recursive_comparison_sees_subfolders() {
        let base = std::env::temp_dir().join(format!("df_cmp_rec_{}", std::process::id()));
        let l = base.join("L");
        let r = base.join("R");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(l.join("sub")).unwrap();
        fs::create_dir_all(r.join("sub")).unwrap();
        fs::write(l.join("sub/a.txt"), b"x").unwrap();
        fs::write(r.join("sub/a.txt"), b"x").unwrap();
        let rows = compare(&l, &r, CompareBy::Size, true);
        assert!(rows.iter().any(|x| x.rel == "sub/a.txt" && x.diff == Diff::Same));
        let shallow = compare(&l, &r, CompareBy::Size, false);
        assert!(shallow.iter().all(|x| x.rel == "sub"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_plan_copies_and_deletes_in_the_right_direction() {
        let l = Path::new("C:/L");
        let r = Path::new("C:/R");
        let rows = vec![
            Row { rel: "left.txt".into(), left: Some(meta(false, 1, 0)), right: None, diff: Diff::LeftOnly },
            Row { rel: "right.txt".into(), left: None, right: Some(meta(false, 1, 0)), diff: Diff::RightOnly },
            Row { rel: "diff.txt".into(), left: Some(meta(false, 1, 0)), right: Some(meta(false, 2, 0)), diff: Diff::Different },
            Row { rel: "same.txt".into(), left: Some(meta(false, 1, 0)), right: Some(meta(false, 1, 0)), diff: Diff::Same },
        ];
        let to_right = sync_plan(&rows, l, r, true, false);
        assert!(to_right.contains(&SyncOp::Copy { from: l.join("left.txt"), to: r.join("left.txt") }));
        assert!(to_right.contains(&SyncOp::Delete(r.join("right.txt"))));
        assert!(to_right.contains(&SyncOp::Copy { from: l.join("diff.txt"), to: r.join("diff.txt") }));
        assert_eq!(to_right.len(), 3, "same rows must never be copied");

        let to_left = sync_plan(&rows, l, r, false, false);
        assert!(to_left.contains(&SyncOp::Copy { from: r.join("right.txt"), to: l.join("right.txt") }));
        assert!(to_left.contains(&SyncOp::Delete(l.join("left.txt"))));
        assert!(to_left.contains(&SyncOp::Copy { from: r.join("diff.txt"), to: l.join("diff.txt") }));
    }

    #[test]
    fn mtime_is_read_as_unix_seconds() {
        let dir = std::env::temp_dir().join(format!("df_mtime_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let f = dir.join("f.txt");
        fs::write(&f, b"x").unwrap();
        let m = meta_of(&f).unwrap();
        assert!(m.mtime > 1_600_000_000, "mtime should be a real unix timestamp, got {}", m.mtime);
        let _ = fs::remove_dir_all(&dir);
    }
}
