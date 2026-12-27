//! Which drives this computer has, and which one a path is on.
//!
//! A pane can jump to another drive from the picker at the left of its path bar,
//! so the list of drives has to come from the system rather than from a fixed set.
//! Windows is asked directly (four calls into kernel32); elsewhere there is just
//! the root folder.

use std::path::{Path, PathBuf};

/// What a drive is, as Windows describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    CdRom,
    Ram,
    Other,
}

/// One drive the person can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// The letter a Windows path starts with, or '/' where there are no letters.
    pub letter: char,
    /// The folder that opens this drive, e.g. `C:\`.
    pub root: PathBuf,
    /// What sort of drive it is; used for the little coloured mark in the picker.
    pub kind: DriveKind,
    /// Free and total bytes, when the system is willing to say.
    pub free: Option<u64>,
    pub total: Option<u64>,
}

impl Drive {
    /// `C:` on Windows, or the mount point (`/`, `/mnt/data`) on Unix.
    pub fn short(&self) -> String {
        #[cfg(windows)]
        {
            format!("{}:", self.letter)
        }
        #[cfg(not(windows))]
        {
            let text = self.root.to_string_lossy();
            if text == "/" {
                text.into_owned()
            } else {
                text.trim_end_matches('/').to_string()
            }
        }
    }

    /// `C:  120.4 GB free of 465.8 GB`, or just `C:` when the system won't say.
    pub fn detail(&self) -> String {
        match (self.free, self.total) {
            (Some(free), Some(total)) if total > 0 => format!(
                "{}  {} free of {}",
                self.short(),
                crate::model::format_size_auto(free),
                crate::model::format_size_auto(total)
            ),
            (Some(free), _) => format!(
                "{}  {} free",
                self.short(),
                crate::model::format_size_auto(free)
            ),
            _ => self.short(),
        }
    }
}

/// The letter a path starts with (`C:\Users` → `C`), when it has one.
pub fn drive_of(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let mut chars = text.chars();
    let letter = chars.next()?;
    if chars.next()? != ':' || !letter.is_ascii_alphabetic() {
        return None;
    }
    Some(letter.to_ascii_uppercase())
}

/// Every drive this computer reports, in letter order (or mount-point order).
pub fn drives() -> Vec<Drive> {
    let mut out = windows_drives();
    #[cfg(windows)]
    out.sort_by_key(|d| d.letter);
    #[cfg(not(windows))]
    out.sort_by(|a, b| a.root.cmp(&b.root));
    out
}

/// The drive or mount point that holds `path`, used for free-space display.
pub fn drive_for_path(path: &Path) -> Option<Drive> {
    #[cfg(windows)]
    {
        let letter = drive_of(path)?;
        drives().into_iter().find(|d| d.letter == letter)
    }
    #[cfg(not(windows))]
    {
        let mut best: Option<Drive> = None;
        for drive in drives() {
            if path.starts_with(&drive.root) {
                let better = best.as_ref().map(|b| {
                    drive.root.components().count() > b.root.components().count()
                }).unwrap_or(true);
                if better {
                    best = Some(drive);
                }
            }
        }
        best
    }
}

#[cfg(windows)]
fn windows_drives() -> Vec<Drive> {
    let mut out = Vec::new();
    let mask = unsafe { win::GetLogicalDrives() };
    if mask == 0 {
        return out;
    }
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = PathBuf::from(format!("{letter}:\\"));
        let wide = win::wide(root.as_os_str());
        let kind = match unsafe { win::GetDriveTypeW(wide.as_ptr()) } {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => DriveKind::Network,
            5 => DriveKind::CdRom,
            6 => DriveKind::Ram,
            _ => DriveKind::Other,
        };
        let mut free = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let said = unsafe {
            win::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free)
        };
        out.push(Drive {
            letter,
            root,
            kind,
            free: if said != 0 { Some(free) } else { None },
            total: if said != 0 { Some(total) } else { None },
        });
    }
    out
}

#[cfg(not(windows))]
fn unix_disk_usage(path: &Path) -> (Option<u64>, Option<u64>) {
    let mount = path.to_string_lossy();
    #[cfg(target_os = "macos")]
    let args = ["-Pk", &mount];
    #[cfg(not(target_os = "macos"))]
    let args = ["-PB1", "--", &mount];
    let Ok(out) = std::process::Command::new("df").args(args).output() else {
        return (None, None);
    };
    if !out.status.success() {
        return (None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    lines.next(); // header
    let Some(line) = lines.next() else { return (None, None) };
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 4 {
        return (None, None);
    }
    let scale: u64 = if cfg!(target_os = "macos") { 1024 } else { 1 };
    let total = cols[1].parse::<u64>().ok().map(|n| n.saturating_mul(scale));
    let free = cols[3].parse::<u64>().ok().map(|n| n.saturating_mul(scale));
    (free, total)
}

#[cfg(not(windows))]
fn windows_drives() -> Vec<Drive> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(text) = std::fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 3 {
                continue;
            }
            let (fs, mount) = (cols[2], cols[1]);
            if !mount.starts_with('/') {
                continue;
            }
            let virtual_fs = matches!(
                fs,
                "tmpfs" | "devtmpfs" | "proc" | "sysfs" | "cgroup" | "cgroup2"
                    | "devpts" | "securityfs" | "pstore" | "efivarfs" | "bpf"
                    | "tracefs" | "debugfs" | "mqueue" | "hugetlbfs" | "autofs"
                    | "overlay" | "squashfs"
            ) && mount != "/";
            if virtual_fs {
                continue;
            }
            let root = PathBuf::from(mount.replace("\\040", " "));
            if root.is_dir() && !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    if roots.is_empty() {
        roots.push(PathBuf::from("/"));
    }
    roots
        .into_iter()
        .map(|root| {
            let (free, total) = unix_disk_usage(&root);
            Drive {
                letter: '/',
                root,
                kind: DriveKind::Fixed,
                free,
                total,
            }
        })
        .collect()
}

#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    // kernel32 is linked into every Windows program already, so these are just
    // declarations of calls the system provides.
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetLogicalDrives() -> u32;
        pub fn GetDriveTypeW(root: *const u16) -> u32;
        pub fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_available: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }

    /// The path as the NUL-terminated wide text Windows expects.
    pub fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_path_knows_its_drive() {
        assert_eq!(drive_of(Path::new("C:\\Users\\someone")), Some('C'));
        assert_eq!(drive_of(Path::new("d:\\")), Some('D'));
        // A network share has no letter, and neither has a Unix path.
        assert_eq!(drive_of(Path::new("\\\\server\\share")), None);
        assert_eq!(drive_of(Path::new("/home/someone")), None);
        assert_eq!(drive_of(Path::new("")), None);
    }

    #[test]
    fn the_drives_list_is_never_empty_and_is_sorted() {
        let all = drives();
        assert!(!all.is_empty(), "a computer always has somewhere to look");
        let mut sorted: Vec<char> = all.iter().map(|d| d.letter).collect();
        let before = sorted.clone();
        sorted.sort();
        assert_eq!(before, sorted, "drives come in letter order");
        for d in &all {
            assert!(d.root.is_absolute(), "{:?} must be an absolute folder", d.root);
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_drive_holding_the_temp_folder_is_in_the_list() {
        let temp = std::env::temp_dir();
        let wanted = drive_of(&temp).expect("the temp folder is on a lettered drive");
        let all = drives();
        assert!(
            all.iter().any(|d| d.letter == wanted),
            "{wanted}: should be among {:?}",
            all.iter().map(|d| d.letter).collect::<Vec<_>>()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_describes_itself_with_and_without_space_figures() {
        let quiet = Drive {
            letter: 'Z',
            root: PathBuf::from("Z:\\"),
            kind: DriveKind::Network,
            free: None,
            total: None,
        };
        assert_eq!(quiet.short(), "Z:");
        assert_eq!(quiet.detail(), "Z:");

        let loud = Drive {
            letter: 'C',
            root: PathBuf::from("C:\\"),
            kind: DriveKind::Fixed,
            free: Some(5_000_000_000),
            total: Some(20_000_000_000),
        };
        assert!(loud.detail().starts_with("C:  "), "got {:?}", loud.detail());
        assert!(loud.detail().contains("free of"), "got {:?}", loud.detail());
    }
}
