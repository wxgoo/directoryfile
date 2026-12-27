//! Browse ZIP / TAR / TAR.GZ archives as if they were folders
//! (Double Commander's "archives like subdirectories").
//!
//! A location inside an archive is encoded as a virtual path starting with
//! `:archive:`, which cannot collide with a real Windows path:
//! `:archive:C:\Work\demo.zip!sub/file.txt`. The path flows through the tab's
//! normal history, back/forward and selection machinery.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::model::Entry;

pub const VIRTUAL_PREFIX: &str = ":archive:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub archive: PathBuf,
    /// Folder path inside the archive using `/`, empty for the archive root.
    pub inner: String,
}

impl Location {
    pub fn child(&self, name: &str) -> Location {
        let inner = if self.inner.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", self.inner, name)
        };
        Location { archive: self.archive.clone(), inner }
    }

    pub fn parent(&self) -> Option<Location> {
        if self.inner.is_empty() {
            None
        } else {
            let inner = self.inner.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
            Some(Location { archive: self.archive.clone(), inner })
        }
    }
}

pub fn encode(loc: &Location) -> PathBuf {
    PathBuf::from(format!("{}{}!{}", VIRTUAL_PREFIX, loc.archive.display(), loc.inner))
}

pub fn parse(p: &Path) -> Option<Location> {
    let s = p.to_string_lossy();
    let rest = s.strip_prefix(VIRTUAL_PREFIX)?;
    let (archive, inner) = rest.split_once('!')?;
    if archive.is_empty() {
        return None;
    }
    let inner = inner.replace('\\', "/").trim_matches('/').to_string();
    Some(Location { archive: PathBuf::from(archive), inner })
}

pub fn is_virtual(p: &Path) -> bool {
    p.to_string_lossy().starts_with(VIRTUAL_PREFIX)
}

/// Which archive formats the virtual browser reads directly.
pub fn supported(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let lower = p.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "jar" | "cbz" | "tar" => true,
        "gz" | "tgz" => lower.ends_with(".tar.gz") || lower.ends_with(".tgz"),
        _ => false,
    }
}

fn is_tar_gz(p: &Path) -> bool {
    let lower = p.to_string_lossy().to_ascii_lowercase();
    lower.ends_with(".tar.gz") || lower.ends_with(".tgz")
}

/// Collect `(name, path_in_archive, is_dir, size)` for every member.
fn raw_members(archive: &Path) -> Result<Vec<(String, String, bool, u64)>, String> {
    let file = File::open(archive).map_err(|e| e.to_string())?;
    let ext = archive.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut out = Vec::new();
    if ext == "zip" || ext == "jar" || ext == "cbz" {
        let mut z = zip::ZipArchive::new(file).map_err(|e| format!("ZIP: {e}"))?;
        for i in 0..z.len() {
            let Ok(f) = z.by_index(i) else { continue };
            let name = f.name().replace('\\', "/");
            let is_dir = f.is_dir();
            let size = f.size();
            out.push((name.clone(), name, is_dir, size));
        }
    } else {
        let reader: Box<dyn Read> = if is_tar_gz(archive) {
            Box::new(flate2::read::GzDecoder::new(file))
        } else {
            Box::new(file)
        };
        let mut ar = tar::Archive::new(reader);
        let entries = ar.entries().map_err(|e| format!("TAR: {e}"))?;
        for entry in entries.flatten() {
            let Ok(name) = entry.path().map(|p| p.to_string_lossy().replace('\\', "/")) else { continue };
            let is_dir = entry.header().entry_type().is_dir();
            let size = entry.header().size().unwrap_or(0);
            out.push((name.clone(), name, is_dir, size));
        }
    }
    Ok(out)
}

fn direct_children(loc: &Location) -> Result<Vec<Entry>, String> {
    let members = raw_members(&loc.archive)?;
    let prefix = if loc.inner.is_empty() {
        String::new()
    } else {
        format!("{}/", loc.inner)
    };
    let mut folders: BTreeSet<String> = BTreeSet::new();
    let mut files: BTreeMap<String, u64> = BTreeMap::new();
    for (name, _, is_dir, size) in members {
        let Some(rest) = name.strip_prefix(&prefix) else { continue };
        let rest = rest.trim_start_matches('/');
        if rest.is_empty() {
            continue;
        }
        let (first, deeper) = match rest.split_once('/') {
            Some((a, _)) => (a, true),
            None => (rest, false),
        };
        if first.is_empty() {
            continue;
        }
        if deeper || is_dir {
            folders.insert(first.to_string());
        } else {
            files.insert(first.to_string(), size);
        }
    }
    let mut out = Vec::new();
    for name in folders {
        let child = loc.child(&name);
        out.push(Entry {
            path: encode(&child),
            name: name.clone(),
            is_dir: true,
            size: 0,
            modified: None,
            ext: String::new(),
            hidden: false,
            system: false,
            is_link: false,
        });
    }
    for (name, size) in files {
        let child = loc.child(&name);
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        out.push(Entry {
            path: encode(&child),
            name,
            is_dir: false,
            size,
            modified: None,
            ext,
            hidden: false,
            system: false,
            is_link: false,
        });
    }
    Ok(out)
}

/// List a virtual archive directory (or a real archive file's root).
pub fn list(path: &Path) -> Result<Vec<Entry>, String> {
    let loc = if let Some(loc) = parse(path) {
        loc
    } else if supported(path) {
        Location { archive: path.to_path_buf(), inner: String::new() }
    } else {
        return Err("不是可浏览的压缩包".into());
    };
    direct_children(&loc)
}

/// Extract one virtual file or folder into `dest_dir`. Returns paths written.
pub fn extract(virtual_path: &Path, dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    extract_to(virtual_path, dest_dir, true)
}

/// Extract with explicit overwrite control (false never replaces existing files).
pub fn extract_to(
    virtual_path: &Path,
    dest_dir: &Path,
    overwrite: bool,
) -> Result<Vec<PathBuf>, String> {
    let loc = parse(virtual_path).ok_or("不是压缩包内的项目")?;
    let members = raw_members(&loc.archive)?;
    let folder_sel = !loc.inner.is_empty()
        && members
            .iter()
            .any(|(_, n, _, _)| n.starts_with(&format!("{}/", loc.inner)));
    let prefix = loc.inner
        .rsplit_once('/')
        .map(|(p, _)| if p.is_empty() { String::new() } else { format!("{p}/") })
        .unwrap_or_default();
    let only = format!("{}/", loc.inner);
    let rel_of = |name: &str| -> Option<PathBuf> {
        if loc.inner.is_empty() {
            return safe_relative(name, "");
        }
        if folder_sel {
            if !name.starts_with(&only) {
                return None;
            }
            return safe_relative(name, &prefix);
        }
        if name == loc.inner {
            return Some(PathBuf::from(loc.inner.rsplit('/').next().unwrap_or("")));
        }
        None
    };
    let file = File::open(&loc.archive).map_err(|e| e.to_string())?;
    let ext = loc.archive.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let leaf = loc.inner.rsplit('/').next().unwrap_or("");
    let mut written = Vec::new();
    if ext == "zip" || ext == "jar" || ext == "cbz" {
        let mut z = zip::ZipArchive::new(file).map_err(|e| format!("ZIP: {e}"))?;
        for i in 0..z.len() {
            let Ok(mut f) = z.by_index(i) else { continue };
            let name = f.name().replace('\\', "/");
            let Some(rel) = rel_of(&name) else { continue };
            let target = dest_dir.join(&rel);
            if f.is_dir() {
                let _ = std::fs::create_dir_all(&target);
            } else {
                if !overwrite && target.exists() {
                    continue;
                }
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_err() {
                    continue;
                }
                if std::fs::write(&target, &buf).is_ok() {
                    written.push(target);
                }
            }
        }
    } else {
        let reader: Box<dyn Read> = if is_tar_gz(&loc.archive) {
            Box::new(flate2::read::GzDecoder::new(file))
        } else {
            Box::new(file)
        };
        let mut ar = tar::Archive::new(reader);
        for entry in ar.entries().map_err(|e| format!("TAR: {e}"))?.flatten() {
            let Ok(name) = entry.path().map(|p| p.to_string_lossy().replace('\\', "/")) else { continue };
            let Some(rel) = rel_of(&name) else { continue };
            let mut out = entry;
            let target = dest_dir.join(&rel);
            if out.header().entry_type().is_dir() {
                let _ = std::fs::create_dir_all(&target);
            } else {
                if !overwrite && target.exists() {
                    continue;
                }
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if out.unpack(&target).is_ok() {
                    written.push(target);
                }
            }
        }
    }
    if written.is_empty() {
        return Err(format!("未找到可解压的项目：{leaf}"));
    }
    Ok(written)
}

/// Map an archive member name to a safe relative path under `dest_dir`,
/// keeping only members at or below `prefix` (which is the selected item).
fn safe_relative(name: &str, prefix: &str) -> Option<PathBuf> {
    let rel = name.strip_prefix(prefix)?;
    if rel.is_empty() {
        return None;
    }
    let mut out = PathBuf::new();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_path_round_trips() {
        let loc = Location {
            archive: PathBuf::from(r"C:\Work\demo.zip"),
            inner: "sub/深 色/a.txt".into(),
        };
        let encoded = encode(&loc);
        assert!(is_virtual(&encoded));
        assert_eq!(parse(&encoded), Some(loc.clone()));
        assert_eq!(loc.parent().unwrap().inner, "sub/深 色");
        assert_eq!(loc.parent().unwrap().parent().unwrap().inner, "sub");
        assert_eq!(loc.parent().unwrap().parent().unwrap().parent().unwrap().inner, "");
        assert!(loc.parent().unwrap().parent().unwrap().parent().unwrap().parent().is_none());
    }

    #[test]
    fn zip_lists_and_extracts_direct_children() {
        let dir = std::env::temp_dir().join("df-archive-view-test");
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("demo.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("sub/hello.txt", opts).unwrap();
            std::io::Write::write_all(&mut z, b"hello world").unwrap();
            z.start_file("top.txt", opts).unwrap();
            std::io::Write::write_all(&mut z, b"top").unwrap();
            z.finish().unwrap();
        }
        assert!(supported(&zip_path));
        let root = list(&zip_path).unwrap();
        assert_eq!(root.len(), 2);
        assert!(root.iter().any(|e| e.name == "sub" && e.is_dir));
        assert!(root.iter().any(|e| e.name == "top.txt" && !e.is_dir));
        let sub = root.iter().find(|e| e.name == "sub").unwrap();
        let inner = list(&sub.path).unwrap();
        assert_eq!(inner.len(), 1);
        assert_eq!(inner[0].name, "hello.txt");
        let dest = dir.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        let extracted = extract(&sub.path, &dest).unwrap();
        assert_eq!(extracted.len(), 1);
        assert_eq!(std::fs::read_to_string(&dest.join("sub/hello.txt")).unwrap(), "hello world");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
