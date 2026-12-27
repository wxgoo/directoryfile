//! The Recycle Bin: what is in it, how to bring things back, how to empty it.
//!
//! Windows keeps a deleted file in two pieces: the data itself in `$Rxxxx`
//! and a small information file `$Ixxxx` next to it. The information file
//! holds the path the file had before it was deleted, its size and the time
//! of the deletion - that is what "restore" needs. The bins live in
//! `$Recycle.Bin\<account>` on every drive.
//!
//! Linux/BSD follows the FreeDesktop Trash specification (`$XDG_DATA_HOME/Trash`
//! with `files/` and `info/*.trashinfo`), so our Recycle Bin view shares the
//! same trash as UKUI, DDE, GNOME and KDE. macOS uses `~/.Trash` with hidden
//! companion `.trashinfo` files.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One deleted item.
#[derive(Clone)]
pub struct Entry {
    /// The path the file had before it was deleted.
    pub original: PathBuf,
    /// The name it had there.
    pub name: String,
    /// The information file inside the bin.
    pub info: PathBuf,
    /// The file that holds the data.
    pub data: PathBuf,
    /// When the file was deleted.
    pub deleted: Option<SystemTime>,
    /// How large it was.
    pub size: u64,
    /// Whether it was a folder.
    pub is_dir: bool,
}

/// The `$Recycle.Bin` folder of every drive on this machine.
#[cfg(windows)]
pub fn bins() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for letter in b'C'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        let bin = PathBuf::from(&root).join("$Recycle.Bin");
        if bin.is_dir() {
            out.push(bin);
        }
    }
    out
}

/// Everything in the bins, newest first.
#[cfg(windows)]
pub fn entries() -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for bin in bins() {
        let Ok(accounts) = std::fs::read_dir(&bin) else {
            continue;
        };
        for account in accounts.flatten() {
            let dir = account.path();
            if !dir.is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&dir) else {
                continue;
            };
            for item in files.flatten() {
                let path = item.path();
                let name = item.file_name().to_string_lossy().to_string();
                if !name.starts_with("$I") {
                    continue;
                }
                let Some((original, size, deleted)) = parse_info(&path) else {
                    continue;
                };
                // The data file has the same tail with "$R" in front.
                let data = dir.join(format!("$R{}", &name[2..]));
                let is_dir = data.is_dir();
                out.push(Entry {
                    name: original
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| name.clone()),
                    original,
                    info: path,
                    data,
                    deleted,
                    size,
                    is_dir,
                });
            }
        }
    }
    out.sort_by(|a, b| b.deleted.cmp(&a.deleted));
    out
}

/// Read the information file: the path the file had, its size and the time
/// it was deleted.
#[cfg(windows)]
fn parse_info(path: &Path) -> Option<(PathBuf, u64, Option<SystemTime>)> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 24 {
        return None;
    }
    let version = u64::from_le_bytes(data[0..8].try_into().ok()?);
    let (size, deleted, text): (u64, Option<SystemTime>, &[u8]) = if version == 1 {
        // Version 1: size and time as 32 bits, path in a fixed 520 characters.
        let size = u32::from_le_bytes(data[8..12].try_into().ok()?) as u64;
        let time = u32::from_le_bytes(data[12..16].try_into().ok()?);
        let end = (16 + 520 * 2).min(data.len());
        (size, file_time(time as u64), &data[16..end])
    } else {
        // Version 2: size and time as 64 bits, then the length of the path
        // in characters, then the path.
        let size = u64::from_le_bytes(data[8..16].try_into().ok()?);
        let time = u64::from_le_bytes(data[16..24].try_into().ok()?);
        let chars = u32::from_le_bytes(data[24..28].try_into().ok()?) as usize;
        let start = 28.min(data.len());
        let end = (start + chars * 2).min(data.len());
        (size, file_time(time), &data[start..end])
    };
    let units: Vec<u16> = text
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let path_text = String::from_utf16_lossy(&units);
    let path_text = path_text.trim_end_matches('\0');
    if path_text.is_empty() {
        return None;
    }
    Some((PathBuf::from(path_text), size, deleted))
}

/// A Windows file time (100 nanoseconds since 1601) as a normal time.
#[cfg(windows)]
fn file_time(value: u64) -> Option<SystemTime> {
    if value == 0 {
        return None;
    }
    // 11644473600 seconds separate 1601 from 1970.
    let seconds = (value / 10_000_000) as i64 - 11_644_473_600;
    if seconds < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::from_secs(seconds as u64))
}

/// Put a deleted item back where it came from.
pub fn restore(entry: &Entry) -> Result<(), String> {
    if !entry.data.exists() {
        return Err(format!("{}: 数据不见了", entry.name));
    }
    let mut target = entry.original.clone();
    // The old place may be taken; then a free name is used, the way the
    // shell does it.
    let mut n = 1;
    while target.exists() {
        let stem = entry
            .original
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| entry.name.clone());
        let extension = entry
            .original
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let parent = entry
            .original
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        target = parent.join(format!("{stem} ({n}){extension}"));
        n += 1;
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    move_path(&entry.data, &target)?;
    let _ = std::fs::remove_file(&entry.info);
    Ok(())
}

/// Delete a deleted item for good: the data and the information file.
pub fn purge(entry: &Entry) -> Result<(), String> {
    let mut problems = Vec::new();
    if entry.data.exists() {
        let r = if entry.data.is_dir() {
            std::fs::remove_dir_all(&entry.data)
        } else {
            std::fs::remove_file(&entry.data)
        };
        if let Err(e) = r {
            problems.push(format!("{}: {e}", entry.name));
        }
    }
    if let Err(e) = std::fs::remove_file(&entry.info) {
        problems.push(format!("{}: {e}", entry.name));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Empty every bin. Returns how many items were removed.
#[cfg(windows)]
pub fn empty() -> Result<usize, String> {
    let mut removed = 0usize;
    let mut problems = Vec::new();
    for bin in bins() {
        let Ok(accounts) = std::fs::read_dir(&bin) else {
            continue;
        };
        for account in accounts.flatten() {
            let dir = account.path();
            if !dir.is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&dir) else {
                continue;
            };
            for item in files.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                if !(name.starts_with("$I") || name.starts_with("$R")) {
                    continue;
                }
                let path = item.path();
                let r = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                match r {
                    Ok(()) => removed += 1,
                    Err(e) => problems.push(format!("{name}: {e}")),
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(removed)
    } else {
        Err(problems.join("; "))
    }
}

/// Move a file or a folder, falling back to copy when a rename across
/// drives is not possible.
fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            if from.is_dir() {
                copy_dir(from, to)?;
                std::fs::remove_dir_all(from).map_err(|e| e.to_string())?;
            } else {
                std::fs::copy(from, to).map_err(|e| e.to_string())?;
                std::fs::remove_file(from).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for item in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let source = item.path();
        let target = to.join(item.file_name());
        if source.is_dir() {
            copy_dir(&source, &target)?;
        } else {
            std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// FreeDesktop Trash (Linux/BSD, including Kylin/UOS) and `~/.Trash` (macOS).
#[cfg(not(windows))]
mod unix {
    use super::*;
    use chrono::{Local, NaiveDateTime, TimeZone};

    /// The user's trash root.
    pub(super) fn root() -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        #[cfg(target_os = "macos")]
        {
            Some(home.join(".Trash"))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let base = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".local/share"));
            Some(base.join("Trash"))
        }
    }

    fn files_dir(root: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            root.to_path_buf()
        }
        #[cfg(not(target_os = "macos"))]
        {
            root.join("files")
        }
    }

    fn info_dir(root: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            root.join(".directoryfile_trashinfo")
        }
        #[cfg(not(target_os = "macos"))]
        {
            root.join("info")
        }
    }

    /// A free name in the trash, so two deleted files with the same name
    /// never overwrite each other.
    fn unique_name(files: &Path, info: &Path, name: &str) -> String {
        if !files.join(name).exists() && !info.join(format!("{name}.trashinfo")).exists() {
            return name.to_string();
        }
        let path = Path::new(name);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| name.to_string());
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        for n in 1..10_000 {
            let candidate = format!("{stem}.{n}{ext}");
            if !files.join(&candidate).exists()
                && !info.join(format!("{candidate}.trashinfo")).exists()
            {
                return candidate;
            }
        }
        format!("{stem}.{}{ext}", std::process::id())
    }

    /// FreeDesktop requires percent-encoding in the `Path` field of
    /// `.trashinfo` (spaces become `%20`, `%` becomes `%25`). Slashes stay
    /// literal because the path is absolute.
    fn percent_encode(text: &str) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::with_capacity(text.len());
        for &b in text.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
                out.push(b as char);
            } else {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0xf) as usize] as char);
            }
        }
        out
    }

    fn percent_decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn dir_size(path: &Path) -> u64 {
        let Ok(meta) = path.metadata() else { return 0 };
        if !meta.is_dir() {
            return meta.len();
        }
        let mut total = 0;
        if let Ok(items) = std::fs::read_dir(path) {
            for item in items.flatten() {
                total += dir_size(&item.path());
            }
        }
        total
    }

    fn remove_tree(path: &Path) -> std::io::Result<()> {
        let is_symlink = path
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if path.is_dir() && !is_symlink {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        }
    }

    /// Move `items` into `root` and write the matching `.trashinfo` files.
    /// Returns the items that could not be trashed.
    pub(super) fn trash_to_root(items: &[PathBuf], root: &Path) -> Vec<PathBuf> {
        let files = files_dir(root);
        let info = info_dir(root);
        if std::fs::create_dir_all(&files).is_err() || std::fs::create_dir_all(&info).is_err() {
            return items.to_vec();
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let mut failed = Vec::new();
        for item in items {
            let absolute = if item.is_absolute() {
                item.clone()
            } else {
                cwd.join(item)
            };
            let name = absolute
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.is_empty() {
                failed.push(item.clone());
                continue;
            }
            let unique = unique_name(&files, &info, &name);
            let target = files.join(&unique);
            if move_path(&absolute, &target).is_err() {
                failed.push(item.clone());
                continue;
            }
            let info_text = format!(
                "[Trash Info]\nPath={}\nDeletionDate={}\n",
                percent_encode(&absolute.to_string_lossy()),
                Local::now().format("%Y-%m-%dT%H:%M:%S")
            );
            let info_path = info.join(format!("{unique}.trashinfo"));
            if std::fs::write(&info_path, info_text).is_err() {
                let _ = remove_tree(&target);
                failed.push(item.clone());
            }
        }
        failed
    }

    pub(super) fn entries_in(root: &Path) -> Vec<Entry> {
        let files = files_dir(root);
        let info = info_dir(root);
        let Ok(items) = std::fs::read_dir(&info) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items.flatten() {
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("trashinfo") {
                continue;
            }
            let Some((original, deleted)) = parse_trashinfo(&path) else {
                continue;
            };
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let data = files.join(&stem);
            if !data.exists() && data.symlink_metadata().is_err() {
                continue;
            }
            let name = original
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| stem.clone());
            let size = dir_size(&data);
            let is_dir = data.is_dir();
            out.push(Entry {
                name,
                original,
                info: path,
                data,
                deleted,
                size,
                is_dir,
            });
        }
        out.sort_by(|a, b| b.deleted.cmp(&a.deleted));
        out
    }

    fn parse_trashinfo(path: &Path) -> Option<(PathBuf, Option<SystemTime>)> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut original = None;
        let mut deleted = None;
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("Path=") {
                original = Some(PathBuf::from(percent_decode(value.trim())));
            } else if let Some(value) = line.strip_prefix("DeletionDate=") {
                if let Ok(dt) = NaiveDateTime::parse_from_str(value.trim(), "%Y-%m-%dT%H:%M:%S") {
                    if let Some(local) = Local.from_local_datetime(&dt).single() {
                        deleted = local.timestamp().try_into().ok().map(|s| UNIX_EPOCH + Duration::from_secs(s));
                    }
                }
            }
        }
        Some((original?, deleted))
    }

    pub(super) fn empty_root(root: &Path) -> Result<usize, String> {
        let files = files_dir(root);
        let info = info_dir(root);
        let mut removed = 0;
        let mut problems = Vec::new();
        let info_root = info_dir(root);
        if let Ok(items) = std::fs::read_dir(&files) {
            for item in items.flatten() {
                let p = item.path();
                if p != info_root {
                    match remove_tree(&p) {
                        Ok(()) => removed += 1,
                        Err(e) => problems.push(format!("{}: {e}", p.display())),
                    }
                }
            }
        }
        if let Ok(items) = std::fs::read_dir(&info) {
            for item in items.flatten() {
                let p = item.path();
                match remove_tree(&p) {
                    Ok(()) => removed += 1,
                    Err(e) => problems.push(format!("{}: {e}", p.display())),
                }
            }
        }
        if problems.is_empty() {
            Ok(removed)
        } else {
            Err(problems.join("; "))
        }
    }
}

#[cfg(not(windows))]
pub fn bins() -> Vec<PathBuf> {
    unix::root().into_iter().collect()
}

#[cfg(not(windows))]
pub(crate) fn unix_trash(items: &[PathBuf]) -> Vec<PathBuf> {
    match unix::root() {
        Some(root) => unix::trash_to_root(items, &root),
        None => items.to_vec(),
    }
}

#[cfg(not(windows))]
pub fn entries() -> Vec<Entry> {
    unix::root().map(|r| unix::entries_in(&r)).unwrap_or_default()
}

#[cfg(not(windows))]
pub fn empty() -> Result<usize, String> {
    match unix::root() {
        Some(root) => unix::empty_root(&root),
        None => Ok(0),
    }
}

/// How big is the whole bin?
pub fn total_size(entries: &[Entry]) -> u64 {
    entries.iter().map(|e| e.size).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_information_file_is_read() {
        let dir = std::env::temp_dir().join(format!("filepilot-rb-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // A version 2 information file: version, size, time, path length,
        // then the path in wide characters.
        let original = "C:\\Users\\测试\\文件.txt";
        let mut data: Vec<u8> = Vec::new();
        data.extend(2u64.to_le_bytes());
        data.extend(1234u64.to_le_bytes());
        data.extend(133_000_000_000_000_000u64.to_le_bytes());
        let units: Vec<u16> = original.encode_utf16().collect();
        data.extend((units.len() as u32).to_le_bytes());
        for unit in units {
            data.extend(unit.to_le_bytes());
        }
        let info = dir.join("$IABC123.txt");
        std::fs::write(&info, &data).unwrap();

        let (path, size, deleted) = parse_info(&info).expect("the file has to be read");
        assert_eq!(path, PathBuf::from(original));
        assert_eq!(size, 1234);
        assert!(deleted.is_some(), "the time has to be read");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The exact path an undo takes: delete a real file into the bin, find it
    /// again by its original path, restore it, and confirm it is back.
    #[test]
    fn undo_route_round_trips_a_real_file() {
        let dir = std::env::temp_dir().join(format!("filepilot-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("可以撤销.txt");
        std::fs::write(&file, "undo me").unwrap();
        let original = file.clone();

        let refused = crate::trash::send_to_recycle_bin(&[file.clone()]);
        if !refused.is_empty() {
            // No Recycle Bin on this drive (e.g. a network share); skip.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(!file.exists(), "the file must have left its old place");

        let key = original.to_string_lossy().to_lowercase();
        let entry = entries()
            .into_iter()
            .find(|e| e.original.to_string_lossy().to_lowercase() == key)
            .expect("the deleted file must be in the Recycle Bin");
        restore(&entry).expect("restore must succeed");
        assert!(original.exists(), "the file must be back where it was");
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "undo me");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_version_one_information_file_is_read_too() {
        let dir = std::env::temp_dir().join(format!("filepilot-rb1-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let original = "D:\\旧\\名字.txt";
        let mut data: Vec<u8> = Vec::new();
        data.extend(1u64.to_le_bytes());
        data.extend(99u32.to_le_bytes());
        data.extend(1_000_000u32.to_le_bytes());
        for unit in original.encode_utf16() {
            data.extend(unit.to_le_bytes());
        }
        // The path field is a fixed 520 characters.
        data.extend(vec![0u8; (520 - original.encode_utf16().count()) * 2]);
        let info = dir.join("$IOLD.txt");
        std::fs::write(&info, &data).unwrap();

        let (path, size, _) = parse_info(&info).expect("the file has to be read");
        assert_eq!(path, PathBuf::from(original));
        assert_eq!(size, 99);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(windows))]
    #[test]
    fn freedesktop_trash_round_trips_unicode_and_spaces() {
        let base = std::env::temp_dir().join(format!("filepilot-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let work = base.join("work");
        let trash = base.join("trash");
        std::fs::create_dir_all(&work).unwrap();
        let file = work.join("报告 2026 %.txt");
        std::fs::write(&file, "信创测试").unwrap();
        let original = file.clone();

        let refused = unix::trash_to_root(&[file.clone()], &trash);
        assert!(refused.is_empty(), "trashing must succeed");
        assert!(!file.exists(), "the file must leave its old place");

        let entries = unix::entries_in(&trash);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].original, original);
        assert_eq!(entries[0].size, "信创测试".len() as u64);
        assert!(entries[0].deleted.is_some());

        restore(&entries[0]).expect("restore must succeed");
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "信创测试");
        assert!(unix::entries_in(&trash).is_empty());

        // A second delete, then empty the bin.
        assert!(unix::trash_to_root(&[file.clone()], &trash).is_empty());
        assert_eq!(unix::empty_root(&trash).unwrap(), 2);
        assert!(unix::entries_in(&trash).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
