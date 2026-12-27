//! A small built-in text editor (Double Commander's F4 editor) for quick
//! edits to config files, scripts and logs without leaving the file manager.

use std::path::{Path, PathBuf};

/// Refuse very large files: the editor is meant for text configs and scripts,
/// not multi-hundred-megabyte logs.
pub const MAX_EDIT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct EditorState {
    pub path: PathBuf,
    pub text: String,
    pub original: String,
    pub message: Option<String>,
    pub save_as: String,
    pub show_save_as: bool,
    pub confirm_close: bool,
}

impl EditorState {
    pub fn modified(&self) -> bool {
        self.text != self.original
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        let path = self.path.clone();
        std::fs::write(&path, &self.text)?;
        self.original = self.text.clone();
        self.message = Some("已保存 / Saved".into());
        Ok(())
    }

    pub fn save_as(&mut self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, &self.text)?;
        self.path = path.to_path_buf();
        self.original = self.text.clone();
        self.message = Some("已另存 / Saved as".into());
        Ok(())
    }
}

/// Read a text file into the editor; refuse binary content and huge files.
pub fn open(path: &Path) -> Result<EditorState, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_EDIT_BYTES {
        return Err("文件过大，编辑器仅支持 4 MB 以内的文本文件".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("二进制文件，不能用文本编辑器打开".into());
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(EditorState {
        path: path.to_path_buf(),
        original: text.clone(),
        text,
        message: None,
        save_as: String::new(),
        show_save_as: false,
        confirm_close: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_and_saves_a_text_file() {
        let dir = std::env::temp_dir().join("df-editor-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.txt");
        std::fs::write(&path, "hello\n").unwrap();
        let mut st = open(&path).unwrap();
        assert!(!st.modified());
        st.text.push_str("world\n");
        assert!(st.modified());
        st.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello\nworld\n");
        assert!(!st.modified());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_binary_content() {
        let dir = std::env::temp_dir().join("df-editor-bin-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.bin");
        std::fs::write(&path, [0u8, 1, 2, 3]).unwrap();
        assert!(open(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
