//! A simple, append-only file-operations log (Double Commander's operations
//! log). Stored at `%APPDATA%/DirectoryFile/operations.log`, one line per
//! operation, so it survives restarts and can be opened in any text editor.

use std::path::PathBuf;

const MAX_LINES: usize = 2000;

fn state_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DirectoryFile")
}

pub fn file() -> PathBuf {
    state_dir().join("operations.log")
}

/// Local time `YYYY-MM-DD HH:MM:SS`.
fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn append(action: &str, detail: &str) {
    let dir = state_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let detail = detail.replace(['\r', '\n'], " ");
    let line = format!("{}  {}  {}\n", now(), action, detail.trim());
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) {
        let _ = f.write_all(line.as_bytes());
    }
    trim();
}

/// Keep the log bounded so a busy session never fills the disk.
fn trim() {
    let Ok(text) = std::fs::read_to_string(file()) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= MAX_LINES {
        return;
    }
    let kept = &lines[lines.len() - MAX_LINES..];
    let _ = std::fs::write(file(), kept.join("\n") + "\n");
}

/// Most recent `limit` lines, oldest first.
pub fn load(limit: usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file()) else {
        return Vec::new();
    };
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    if lines.len() > limit {
        lines[lines.len() - limit..].to_vec()
    } else {
        lines
    }
}

pub fn clear() {
    let _ = std::fs::write(file(), "");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_format_is_stable() {
        let s = now();
        assert_eq!(s.len(), 19);
        assert_eq!(&s[4..5], "-");
        assert_eq!(&s[7..8], "-");
        assert_eq!(&s[10..11], " ");
    }
}
