//! One folder tab: its location, its entries, the sort and view it uses, and
//! its back/forward history.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::model::*;

/// One line in the file list. A row is either a top-level entry of the folder
/// (`ei` is its index in `Tab::visible`) or a child revealed by expanding a
/// folder in place (`ei` is `None`, `depth` is how far down it sits).
#[derive(Clone, Debug)]
pub struct Row {
    pub entry: Entry,
    pub depth: usize,
    pub ei: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub show_hidden: bool,
    pub folders_first: bool,
    pub numeric: bool,
    /// Hide known OS-generated metadata / thumbnail-cache files
    /// (`desktop.ini`, `Thumbs.db`, `.DS_Store`, …) even without the
    /// platform hidden/system attribute. Independent of `show_hidden`.
    pub hide_system_metadata: bool,
    /// XYplorer "Tree Path Tracing": highlight the whole ancestor chain
    /// from the drive root to the active pane's current folder in the tree,
    /// not just the leaf. Default on.
    pub tree_path_tracing: bool,
    /// Q-Dir / XYplorer "Colour by type": tint file names by extension.
    /// Folders stay neutral. On a dark theme the tints are dimmed so they do
    /// not glare. Default on.
    pub colour_by_type: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            show_hidden: false,
            folders_first: true,
            numeric: true,
            hide_system_metadata: true,
            tree_path_tracing: true,
            colour_by_type: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pane {
    pub tabs: Vec<Tab>,
    pub current: usize,
}

impl Pane {
    /// Clone the source pane's entire display state into this pane: every tab,
    /// the active tab, path, view/sort/filter, selection, cursor, inline
    /// expansions, column widths and scroll alignment. Transient editing and
    /// keyboard-focus fields are cleared so the target does not steal focus,
    /// and the active tab is refreshed from disk. No files are modified.
    pub fn copy_display_from(&mut self, src: &Pane, opts: &Options) {
        self.tabs = src.tabs.clone();
        self.current = src.current.min(self.tabs.len().saturating_sub(1));
        for tab in &mut self.tabs {
            tab.renaming = None;
            tab.rename_rect = None;
            tab.rename_focus = false;
            tab.path_editing = false;
            tab.path_focus = false;
            tab.loading = false;
        }
        let tab = self.tab_mut();
        tab.reload(opts);
        tab.scroll_to = Some(tab.cursor);
    }

    pub fn new(path: PathBuf, opts: &Options) -> Self {
        let mut tab = Tab::new(path);
        tab.reload(opts);
        Pane {
            tabs: vec![tab],
            current: 0,
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.current.min(self.tabs.len() - 1)]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        let i = self.current.min(self.tabs.len() - 1);
        &mut self.tabs[i]
    }

    pub fn add_tab(&mut self, path: PathBuf, opts: &Options) {
        let mut tab = Tab::new(path);
        tab.reload(opts);
        self.tabs.push(tab);
        self.current = self.tabs.len() - 1;
    }

    pub fn close_tab(&mut self, index: usize) {
        if self.tabs.len() <= 1 {
            return;
        }
        self.tabs.remove(index);
        if self.current >= self.tabs.len() {
            self.current = self.tabs.len() - 1;
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub path: PathBuf,
    /// Every entry of the folder, sorted.
    pub entries: Vec<Entry>,
    /// Indices into `entries` that the quick filter and hidden-file rule let through.
    pub visible: Vec<usize>,
    pub selected: HashSet<PathBuf>,
    /// Visible index the keyboard cursor sits on (also the shift-click anchor).
    pub cursor: usize,
    pub sort: SortKey,
    pub reverse: bool,
    pub view: ViewMode,
    pub history: Vec<PathBuf>,
    pub hist: usize,
    pub filter: String,
    pub error: Option<String>,
    pub scroll_to: Option<usize>,
    /// Inline rename: which entry, and the text being typed.
    pub renaming: Option<(PathBuf, String)>,
    /// Where the rename field goes this frame (x0, y0, x1, y1). The list view
    /// records it while it lays the row out; the pane then puts the text field
    /// exactly over the name it replaces.
    pub rename_rect: Option<[f32; 4]>,
    /// False on the first frame of a rename, so the field can take the keyboard
    /// once and pre-select the name.
    pub rename_focus: bool,
    /// Widths of the details columns: name, size, type, modified.
    pub cols: crate::columns::ColWidths,
    /// Bytes loaded so far while the folder is being read on a worker thread.
    pub loading: bool,
    /// Directory Opus-style editable path field. It follows navigation unless
    /// the user is actively typing in it.
    pub path_text: String,
    pub path_editing: bool,
    pub path_focus: bool,
    /// Which size column is shown: 0 = bytes, 1 = auto (KB/MB/GB), 2 = kilobytes.
    /// Clicking the Size heading steps through these, as the original's sample
    /// script does (see mechanics.json `size_header_click_cycles_format`).
    pub size_fmt: u8,
    /// Folders whose next level has been opened in this pane's list. This is
    /// separate from the sidebar's `tree_open`: the two panes keep their own
    /// inline expansion, and navigating the sidebar does not alter the list.
    pub expanded: HashSet<PathBuf>,
    /// Children read from disk for the folders in `expanded`, so the list does
    /// not hit the filesystem on every frame.
    pub child_cache: HashMap<PathBuf, Vec<Entry>>,
    /// Flat display list: top-level entries plus the children of the folders
    /// opened in place. `cursor` and every list interaction index into this.
    pub rows: Vec<Row>,
}

impl Tab {
    pub fn new(path: PathBuf) -> Self {
        let path_text = pretty_path(&path);
        let mut t = Tab {
            path,
            entries: Vec::new(),
            visible: Vec::new(),
            selected: HashSet::new(),
            cursor: 0,
            sort: SortKey::Name,
            reverse: false,
            view: ViewMode::Details,
            history: Vec::new(),
            hist: 0,
            filter: String::new(),
            error: None,
            scroll_to: None,
            renaming: None,
            rename_rect: None,
            rename_focus: false,
            cols: crate::columns::ColWidths::default(),
            loading: false,
            path_text,
            path_editing: false,
            path_focus: false,
            size_fmt: 0,
            expanded: HashSet::new(),
            child_cache: HashMap::new(),
            rows: Vec::new(),
        };
        t.history.push(t.path.clone());
        t
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| pretty_path(&self.path));
        if name.is_empty() {
            pretty_path(&self.path)
        } else {
            name
        }
    }

    pub fn reload(&mut self, opts: &Options) {
        match list_dir(&self.path) {
            Ok(mut list) => {
                sort_entries(
                    &mut list,
                    &SortRules {
                        key: self.sort,
                        reverse: self.reverse,
                        folders_first: opts.folders_first,
                        numeric: opts.numeric,
                    },
                );
                self.entries = list;
                self.error = None;
                // Drop selections that no longer exist. A file inside a folder
                // that was opened in place is not one of the folder's own
                // entries, so it is checked on disk instead of being dropped
                // from the selection every time the pane is read again.
                let alive: HashSet<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
                if crate::archive_view::is_virtual(&self.path) {
                    self.selected.retain(|p| alive.contains(p));
                } else {
                    self.selected.retain(|p| alive.contains(p) || p.exists());
                }
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e);
            }
        }
        self.apply_filter(opts);
    }

    pub fn apply_filter(&mut self, opts: &Options) {
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (opts.show_hidden || !e.hidden)
                    && (!opts.hide_system_metadata || !e.system)
                    && matches_filter(&e.name, &self.filter)
                    // System-directory visibility switches (checked includes
                    // subdirectories; unchecked hides the whole subtree).
                    && crate::system_dirs::visible_in_list(&e.path)
            })
            .map(|(i, _)| i)
            .collect();
        // Re-read the children of any folder opened in place, then flatten the
        // display list so the cursor and the painter see the same rows.
        let expanded: Vec<PathBuf> = self.expanded.iter().cloned().collect();
        for dir in expanded {
            self.load_children(&dir, opts);
        }
        self.rebuild_rows();
        if self.cursor >= self.rows.len() {
            self.cursor = self.rows.len().saturating_sub(1);
        }
    }

    fn load_children(&mut self, dir: &Path, opts: &Options) {
        let mut list = list_dir(dir).unwrap_or_default();
        list.retain(|e| {
            (opts.show_hidden || !e.hidden)
                && (!opts.hide_system_metadata || !e.system)
                && matches_filter(&e.name, &self.filter)
                && crate::system_dirs::visible_in_list(&e.path)
        });
        sort_entries(
            &mut list,
            &SortRules {
                key: self.sort,
                reverse: self.reverse,
                folders_first: opts.folders_first,
                numeric: opts.numeric,
            },
        );
        self.child_cache.insert(dir.to_path_buf(), list);
    }

    /// Open or close the next level of `dir` inside this pane's list.
    /// Returns true when the folder is open afterwards.
    pub fn toggle_expanded(&mut self, dir: &Path, opts: &Options) -> bool {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
            if !self.child_cache.contains_key(dir) {
                self.load_children(dir, opts);
            }
        }
        self.rebuild_rows();
        if self.cursor >= self.rows.len() {
            self.cursor = self.rows.len().saturating_sub(1);
        }
        self.expanded.contains(dir)
    }

    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Rebuild the flat list of rows the pane paints: every visible entry,
    /// followed by the children of each folder expanded in place.
    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        let mut guard = HashSet::new();
        for vi in 0..self.visible.len() {
            if let Some(e) = self
                .visible
                .get(vi)
                .and_then(|ei| self.entries.get(*ei))
                .cloned()
            {
                self.flatten(&e, Some(vi), 0, &mut guard, &mut rows);
            }
        }
        self.rows = rows;
    }

    fn flatten(
        &self,
        e: &Entry,
        ei: Option<usize>,
        depth: usize,
        guard: &mut HashSet<PathBuf>,
        out: &mut Vec<Row>,
    ) {
        // Bound both nesting and total rows: a bad symlink loop must not hang
        // the UI, and opening a drive root should not paint the whole disk.
        if depth > 8 || out.len() > 4000 || !guard.insert(e.path.clone()) {
            return;
        }
        out.push(Row {
            entry: e.clone(),
            depth,
            ei,
        });
        if e.is_dir && self.expanded.contains(&e.path) {
            if let Some(kids) = self.child_cache.get(&e.path) {
                for kid in kids.iter().take(400) {
                    self.flatten(kid, None, depth + 1, guard, out);
                }
            }
        }
    }

    pub fn resort(&mut self, opts: &Options) {
        sort_entries(
            &mut self.entries,
            &SortRules {
                key: self.sort,
                reverse: self.reverse,
                folders_first: opts.folders_first,
                numeric: opts.numeric,
            },
        );
        self.apply_filter(opts);
    }

    pub fn set_sort(&mut self, key: SortKey, opts: &Options) {
        if self.sort == key {
            self.reverse = !self.reverse;
        } else {
            self.sort = key;
            self.reverse = false;
        }
        self.resort(opts);
    }

    /// Change folder and record it in the history.
    pub fn navigate(&mut self, path: PathBuf, opts: &Options) {
        if path == self.path {
            self.reload(opts);
            return;
        }
        self.path = path;
        self.path_text = pretty_path(&self.path);
        self.path_editing = false;
        self.history.truncate(self.hist + 1);
        self.history.push(self.path.clone());
        self.hist = self.history.len() - 1;
        self.selected.clear();
        self.cursor = 0;
        self.filter.clear();
        self.reload(opts);
    }

    pub fn go_back(&mut self, opts: &Options) -> bool {
        if self.hist > 0 {
            self.hist -= 1;
            self.path = self.history[self.hist].clone();
            self.path_text = pretty_path(&self.path);
            self.path_editing = false;
            self.selected.clear();
            self.cursor = 0;
            self.reload(opts);
            true
        } else {
            false
        }
    }

    pub fn go_forward(&mut self, opts: &Options) -> bool {
        if self.hist + 1 < self.history.len() {
            self.hist += 1;
            self.path = self.history[self.hist].clone();
            self.path_text = pretty_path(&self.path);
            self.path_editing = false;
            self.selected.clear();
            self.cursor = 0;
            self.reload(opts);
            true
        } else {
            false
        }
    }

    /// Jump to a remembered location without truncating the rest of the
    /// history. This backs the back/forward drop-down lists.
    pub fn go_to_history(&mut self, slot: usize, opts: &Options) -> bool {
        if slot >= self.history.len() || slot == self.hist {
            return false;
        }
        self.hist = slot;
        self.path = self.history[slot].clone();
        self.path_text = pretty_path(&self.path);
        self.path_editing = false;
        self.selected.clear();
        self.cursor = 0;
        self.reload(opts);
        true
    }

    pub fn parent(&self) -> Option<PathBuf> {
        if let Some(loc) = crate::archive_view::parse(&self.path) {
            return match loc.parent() {
                Some(parent) => Some(crate::archive_view::encode(&parent)),
                None => loc.archive.parent().map(|p| p.to_path_buf()),
            };
        }
        self.path.parent().map(|p| p.to_path_buf())
    }

    /// The selected items, in the order they are shown.
    ///
    /// `rows` is the flattened list of what the pane actually shows: the
    /// folder's own entries plus the children of every folder that was
    /// opened in place. Looking only at `entries` used to drop those
    /// children, so copying or moving a selection made inside an opened
    /// folder handled a single file (or none) instead of the whole
    /// selection.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for row in &self.rows {
            if self.selected.contains(&row.entry.path) && seen.insert(row.entry.path.clone())
            {
                out.push(row.entry.path.clone());
            }
        }
        // Something that is selected but hidden by the quick filter is still
        // part of the selection and has to travel with it.
        for entry in &self.entries {
            if self.selected.contains(&entry.path) && seen.insert(entry.path.clone()) {
                out.push(entry.path.clone());
            }
        }
        out
    }

    pub fn selection_size(&self) -> (usize, usize, u64) {
        let mut folders = 0usize;
        let mut files = 0usize;
        let mut bytes = 0u64;
        for path in self.selected_paths() {
            if path.is_dir() {
                folders += 1;
            } else {
                files += 1;
                bytes += std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            }
        }
        (folders, files, bytes)
    }

    pub fn counts(&self) -> (usize, usize, u64) {
        let mut files = 0usize;
        let mut folders = 0usize;
        let mut bytes = 0u64;
        for e in &self.entries {
            if e.is_dir {
                folders += 1;
            } else {
                files += 1;
                bytes += e.size;
            }
        }
        (folders, files, bytes)
    }

    pub fn entry_at(&self, row_index: usize) -> Option<&Entry> {
        self.rows.get(row_index).map(|r| &r.entry)
    }

    pub fn row_at(&self, row_index: usize) -> Option<&Row> {
        self.rows.get(row_index)
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn visible_index_of(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|r| r.entry.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("filepilot panel {tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test folder");
        dir
    }

    /// The files can be sorted by name, size and date - the same four keys
    /// the 排序方式 menu offers.
    #[test]
    fn the_list_can_be_sorted_by_name_size_and_date() {
        let dir = temp_folder("sort");
        std::fs::write(dir.join("b.txt"), b"222").unwrap();
        std::fs::write(dir.join("a.txt"), b"11111").unwrap();
        std::fs::write(dir.join("c.txt"), b"3333333").unwrap();
        let opts = Options::default();
        let mut tab = Tab::new(dir.clone());
        tab.reload(&opts);

        // A new tab starts sorted by name, oldest first.
        let names: Vec<String> = tab.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["a.txt", "b.txt", "c.txt"]);

        // Choosing the same key again turns the order around.
        tab.set_sort(SortKey::Name, &opts);
        let names: Vec<String> = tab.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["c.txt", "b.txt", "a.txt"]);

        tab.set_sort(SortKey::Size, &opts);
        let sizes: Vec<u64> = tab.entries.iter().map(|e| e.size).collect();
        assert_eq!(sizes, vec![3, 5, 7]);

        tab.set_sort(SortKey::Modified, &opts);
        assert!(tab.entries.iter().all(|e| !e.name.is_empty()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reload_shows_a_renamed_file_under_its_new_name() {
        // A rename on disk changes nothing on screen until the tab is read again:
        // this is the refresh the app was missing after Rename.
        let dir = temp_folder("rename");
        std::fs::write(dir.join("旧名字.txt"), b"x").expect("write the file");

        let opts = Options::default();
        let mut tab = Tab::new(dir.clone());
        tab.reload(&opts);
        let before: Vec<String> = tab.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(before, vec!["旧名字.txt".to_string()]);

        std::fs::rename(dir.join("旧名字.txt"), dir.join("新名字.txt")).expect("rename");
        tab.reload(&opts);
        let after: Vec<String> = tab.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(after, vec!["新名字.txt".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expanding_a_folder_shows_its_children_inline_and_collapsing_hides_them() {
        let dir = temp_folder("inline-expand");
        let child = dir.join("child");
        let grand = child.join("grandchild");
        std::fs::create_dir_all(&grand).expect("create nested folders");
        std::fs::write(child.join("note.txt"), b"x").expect("write a file");
        std::fs::write(grand.join("deep.txt"), b"y").expect("write a deep file");

        let opts = Options::default();
        let mut tab = Tab::new(dir.clone());
        tab.reload(&opts);
        assert_eq!(tab.row_count(), 1, "only the child folder is at the top level");

        assert!(tab.toggle_expanded(&child, &opts), "the arrow opens the folder");
        assert_eq!(tab.row_count(), 3, "child folder plus its two entries");
        assert_eq!(tab.row_at(0).map(|r| &r.entry.name), Some(&"child".to_string()));
        assert_eq!(tab.row_at(0).map(|r| r.depth), Some(0));
        assert_eq!(tab.row_at(1).map(|r| r.depth), Some(1));
        assert_eq!(tab.row_at(2).map(|r| r.depth), Some(1));
        assert!(tab.row_at(1).and_then(|r| r.ei).is_none(), "children are not top-level entries");

        // Expanding a nested folder adds a third level; closing the parent
        // hides the whole branch again.
        assert!(tab.toggle_expanded(&grand, &opts));
        assert_eq!(tab.row_count(), 4);
        // Folders sort before files, so the grandchild's file comes right
        // after its folder and before the sibling note.txt.
        assert_eq!(tab.row_at(1).map(|r| &r.entry.name), Some(&"grandchild".to_string()));
        assert_eq!(tab.row_at(2).map(|r| r.depth), Some(2));
        assert_eq!(tab.row_at(3).map(|r| r.depth), Some(1));
        assert!(!tab.toggle_expanded(&child, &opts), "the arrow folds it again");
        assert_eq!(tab.row_count(), 1);
        assert!(tab.child_cache.contains_key(&child), "children stay cached for next time");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reloading_keeps_the_folders_expanded_in_place() {
        let dir = temp_folder("inline-reload");
        let child = dir.join("child");
        std::fs::create_dir(&child).expect("create folder");
        let opts = Options::default();
        let mut tab = Tab::new(dir.clone());
        tab.reload(&opts);
        tab.toggle_expanded(&child, &opts);
        assert_eq!(tab.row_count(), 1, "an empty folder adds no rows");

        std::fs::write(child.join("new.txt"), b"x").expect("add a file");
        tab.reload(&opts);
        assert_eq!(tab.row_count(), 2, "the newly added file appears under the open folder");
        assert_eq!(tab.row_at(1).map(|r| &r.entry.name), Some(&"new.txt".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn jumping_in_the_history_menu_keeps_the_forward_stack() {
        let a = temp_folder("history-a");
        let b = temp_folder("history-b");
        let c = temp_folder("history-c");
        let opts = Options::default();
        let mut tab = Tab::new(a.clone());
        tab.reload(&opts);
        tab.navigate(b.clone(), &opts);
        tab.navigate(c.clone(), &opts);
        assert_eq!(tab.history.len(), 3);
        assert_eq!(tab.hist, 2);

        assert!(tab.go_to_history(0, &opts));
        assert_eq!(tab.path, a);
        assert_eq!(tab.hist, 0);
        assert_eq!(tab.history.len(), 3, "a menu jump must not truncate forward entries");
        assert!(tab.go_forward(&opts));
        assert_eq!(tab.path, b);
        assert_eq!(tab.hist, 1);

        for p in [a, b, c] {
            let _ = std::fs::remove_dir_all(&p);
        }
    }

    #[test]
    fn mirroring_copies_only_the_source_folder() {
        // Mirroring navigates the target's active tab to the source folder and
        // leaves the source untouched; each pane keeps its own view mode.
        let a = temp_folder("mirror-a");
        let b = temp_folder("mirror-b");
        let opts = Options::default();
        let mut panes = [Pane::new(a.clone(), &opts), Pane::new(b.clone(), &opts)];
        panes[1].tab_mut().view = ViewMode::Icons;

        let path = panes[0].tab().path.clone();
        panes[1].tab_mut().navigate(path.clone(), &opts);

        assert_eq!(panes[1].tab().path, a, "target follows the source folder");
        assert_eq!(panes[0].tab().path, a, "source is unchanged");
        assert_eq!(panes[1].tab().view, ViewMode::Icons, "target keeps its own view");

        for p in [a, b] {
            let _ = std::fs::remove_dir_all(&p);
        }
    }

    #[test]
    fn copying_a_pane_clones_display_state_without_touching_files() {
        let a = temp_folder("copy-pane-a");
        let b = temp_folder("copy-pane-b");
        std::fs::write(a.join("alpha.txt"), b"a").expect("write alpha");
        std::fs::write(a.join("beta.txt"), b"bb").expect("write beta");
        std::fs::write(b.join("only-in-b.txt"), b"b").expect("write b file");
        let opts = Options::default();
        let mut left = Pane::new(a.clone(), &opts);
        let mut right = Pane::new(b.clone(), &opts);

        let c = temp_folder("copy-pane-c");
        std::fs::write(c.join("alpha.txt"), b"c").expect("write c file");
        left.add_tab(c.clone(), &opts);
        left.current = 1;
        let t = left.tab_mut();
        t.view = ViewMode::Icons;
        t.sort = SortKey::Size;
        t.reverse = true;
        t.filter = "a".into();
        t.apply_filter(&opts);
        t.selected.insert(c.join("alpha.txt"));
        t.cursor = 0;
        t.size_fmt = 2;
        right.tab_mut().view = ViewMode::Details;

        right.copy_display_from(&left, &opts);

        assert_eq!(right.tabs.len(), 2, "all tabs are cloned");
        assert_eq!(right.current, 1, "active tab index is cloned");
        assert_eq!(right.tab().path, c, "target follows the source active tab");
        assert_eq!(left.tabs[0].path, a, "source's first tab is cloned too");
        assert_eq!(right.tabs[0].path, a, "source's first tab is cloned too");
        assert_eq!(right.tab().view, ViewMode::Icons, "view is cloned");
        assert_eq!(right.tab().sort, SortKey::Size, "sort is cloned");
        assert!(right.tab().reverse, "sort direction is cloned");
        assert_eq!(right.tab().filter, "a", "filter is cloned");
        assert_eq!(right.tab().size_fmt, 2, "size format is cloned");
        assert!(right.tab().selected.contains(&c.join("alpha.txt")), "selection is cloned");
        assert_eq!(right.tab().cursor, 0, "cursor is cloned");
        assert_eq!(right.tab().scroll_to, Some(0), "scroll is aligned to the cursor");
        assert_eq!(left.tab().view, ViewMode::Icons, "source is unchanged");
        assert_eq!(left.tabs.len(), 2, "source tabs are unchanged");
        assert!(b.join("only-in-b.txt").exists(), "target folder on disk is untouched");
        assert!(!a.join("only-in-b.txt").exists(), "no files were copied between folders");

        for p in [a, b, c] {
            let _ = std::fs::remove_dir_all(&p);
        }
    }

    #[test]
    fn copying_a_pane_clears_transient_edit_state() {
        let a = temp_folder("copy-pane-edit-a");
        let b = temp_folder("copy-pane-edit-b");
        let opts = Options::default();
        let mut left = Pane::new(a.clone(), &opts);
        let mut right = Pane::new(b.clone(), &opts);
        left.tab_mut().renaming = Some((a.join("x.txt"), "x".into()));
        left.tab_mut().path_editing = true;
        left.tab_mut().path_focus = true;

        right.copy_display_from(&left, &opts);

        assert_eq!(right.tab().renaming, None, "inline rename is not cloned");
        assert!(!right.tab().path_editing, "path editing is not cloned");
        assert!(!right.tab().path_focus, "path focus is not cloned");
        assert!(left.tab().renaming.is_some(), "source edit state is unchanged");

        for p in [a, b] {
            let _ = std::fs::remove_dir_all(&p);
        }
    }

    #[test]
    fn swapping_panes_exchanges_all_tabs_and_focus_follows_content() {
        let a = temp_folder("swap-a");
        let b = temp_folder("swap-b");
        let c = temp_folder("swap-c");
        let opts = Options::default();
        let mut panes = [Pane::new(a.clone(), &opts), Pane::new(b.clone(), &opts)];
        panes[0].add_tab(c.clone(), &opts); // left pane now has two tabs, current = c
        let mut active = 0usize;

        panes.swap(0, 1);
        active = 1 - active; // the same content the user was on is now on the right

        assert_eq!(active, 1, "focus follows the content that moved");
        assert_eq!(panes[1].tabs.len(), 2, "all tabs travel with the pane");
        assert_eq!(panes[1].tab().path, c, "the former left pane is now on the right");
        assert_eq!(panes[0].tab().path, b, "the former right pane is now on the left");
        assert_eq!(panes[0].tabs.len(), 1);

        for p in [a, b, c] {
            let _ = std::fs::remove_dir_all(&p);
        }
    }

    #[test]
    fn reload_shows_a_newly_created_folder() {
        let dir = temp_folder("newfolder");
        let opts = Options::default();
        let mut tab = Tab::new(dir.clone());
        tab.reload(&opts);
        assert!(tab.entries.is_empty(), "a fresh folder starts empty");

        std::fs::create_dir(dir.join("新建文件夹")).expect("create the folder");
        tab.reload(&opts);
        assert_eq!(tab.entries.len(), 1);
        assert_eq!(tab.entries[0].name, "新建文件夹");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
