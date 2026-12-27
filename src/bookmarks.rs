//! Persistent folder bookmarks (Oxide Explorer's Ctrl+D idea, on Ctrl+B so
//! the existing Ctrl+D dual-pane shortcut does not change).
//!
//! Stored as one plain path per line in `%APPDATA%/DirectoryFile/bookmarks.txt`
//! so the list can also be edited by hand.

use std::path::{Path, PathBuf};

pub const MAX_BOOKMARKS: usize = 100;

fn state_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DirectoryFile")
}

pub fn file() -> PathBuf {
    state_dir().join("bookmarks.txt")
}

/// Case-insensitive, trailing-slash-insensitive key for deduplication.
pub fn key(p: &Path) -> String {
    p.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub fn contains(list: &[PathBuf], path: &Path) -> bool {
    let k = key(path);
    list.iter().any(|p| key(p) == k)
}

pub fn load() -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(file()) else {
        return Vec::new();
    };
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let p = PathBuf::from(trimmed);
        // Virtual tree nodes (:quick:, :bookmarks:, :recycle:) start with ':',
        // which no Windows path can.
        if p.as_os_str().is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let k = key(&p);
        if seen.contains(&k) {
            continue;
        }
        seen.push(k);
        out.push(p);
        if out.len() >= MAX_BOOKMARKS {
            break;
        }
    }
    out
}

pub fn save(list: &[PathBuf]) {
    let dir = state_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut text = String::new();
    for p in list.iter().take(MAX_BOOKMARKS) {
        text.push_str(&p.to_string_lossy());
        text.push('\n');
    }
    let _ = std::fs::write(file(), text);
}

/// Toggle a folder in the list. Returns `true` when it was added.
pub fn toggle(list: &mut Vec<PathBuf>, path: &Path) -> bool {
    let k = key(path);
    if let Some(i) = list.iter().position(|p| key(p) == k) {
        list.remove(i);
        false
    } else {
        if list.len() >= MAX_BOOKMARKS {
            list.remove(0);
        }
        list.push(path.to_path_buf());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_adds_and_removes_case_insensitively() {
        let mut list = Vec::new();
        assert!(toggle(&mut list, Path::new(r"C:\Work\Notes")));
        assert!(contains(&list, Path::new(r"c:\work\notes\")));
        assert_eq!(list.len(), 1);
        assert!(!toggle(&mut list, Path::new(r"c:\work\notes")));
        assert!(list.is_empty());
    }

    #[test]
    fn key_strips_verbatim_prefix_and_trailing_slash() {
        assert_eq!(key(Path::new(r"\\?\C:\A\")), key(Path::new(r"c:\a")));
    }
}
