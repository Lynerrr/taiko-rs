use crate::library::Entry;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct LibraryIndices {
    by_set: HashMap<u32, Vec<usize>>,
    by_folder: HashMap<OsString, Vec<usize>>,
    folders: Arc<Vec<PathBuf>>,
    own_folders: Arc<Vec<PathBuf>>,
    indexed_len: usize,
    indexed_ptr: usize,
    installed_sets: Option<HashSet<u32>>,
}

impl LibraryIndices {
    pub(super) fn rebuild(&mut self, library: &[Entry]) {
        self.invalidate_installed();
        self.by_set.clear();
        self.by_folder.clear();
        let mut folders = Vec::new();
        let mut own_folders = Vec::new();
        let mut seen_folders: HashSet<&OsStr> = HashSet::new();
        let mut seen_own: HashSet<&OsStr> = HashSet::new();
        for (i, e) in library.iter().enumerate() {
            if let Some(set) = e.set_id() {
                self.by_set.entry(set).or_default().push(i);
            }
            if let Some(parent) = e.path.parent() {
                let key = parent.as_os_str();
                self.by_folder
                    .entry(key.to_os_string())
                    .or_default()
                    .push(i);
                if seen_folders.insert(key) {
                    folders.push(parent.to_path_buf());
                }
                if e.is_own() && seen_own.insert(key) {
                    own_folders.push(parent.to_path_buf());
                }
            }
        }
        self.folders = Arc::new(folders);
        self.own_folders = Arc::new(own_folders);
        self.indexed_len = library.len();
        self.indexed_ptr = library.as_ptr() as usize;
    }

    pub(super) fn extend(&mut self, library: &[Entry], start: usize) {
        self.invalidate_installed();
        if self.indexed_len != start || start > library.len() {
            self.rebuild(library);
            return;
        }
        let folders = Arc::make_mut(&mut self.folders);
        let own_folders = Arc::make_mut(&mut self.own_folders);
        for (i, e) in library.iter().enumerate().skip(start) {
            if let Some(set) = e.set_id() {
                self.by_set.entry(set).or_default().push(i);
            }
            if let Some(parent) = e.path.parent() {
                let key = parent.as_os_str();
                let new_folder = !self.by_folder.contains_key(key);
                self.by_folder
                    .entry(key.to_os_string())
                    .or_default()
                    .push(i);
                if new_folder {
                    folders.push(parent.to_path_buf());
                    if e.is_own() {
                        own_folders.push(parent.to_path_buf());
                    }
                } else if e.is_own() && !own_folders.iter().any(|p| p == parent) {
                    own_folders.push(parent.to_path_buf());
                }
            }
        }
        self.indexed_len = library.len();
        self.indexed_ptr = library.as_ptr() as usize;
    }

    // An in-place replacement can change membership without changing length or allocation.
    pub(super) fn invalidate(&mut self) {
        self.invalidate_installed();
        self.indexed_len = usize::MAX;
    }

    pub(super) fn is_current(&self, library: &[Entry]) -> bool {
        self.indexed_len == library.len() && self.indexed_ptr == library.as_ptr() as usize
    }

    pub(super) fn set_entries(&self, id: u32) -> &[usize] {
        self.by_set.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(super) fn folder_entries(&self, dir: &Path) -> Option<&[usize]> {
        self.by_folder.get(dir.as_os_str()).map(Vec::as_slice)
    }

    pub(super) fn folders(&self) -> Arc<Vec<PathBuf>> {
        Arc::clone(&self.folders)
    }

    pub(super) fn own_folders(&self) -> Arc<Vec<PathBuf>> {
        Arc::clone(&self.own_folders)
    }

    // Deferred removals hide maps while their slots still belong to the set and folder.
    pub(super) fn invalidate_installed(&mut self) {
        self.installed_sets = None;
    }

    pub(super) fn installed(
        &mut self,
        library: &[Entry],
        gone: &HashSet<PathBuf>,
    ) -> &HashSet<u32> {
        self.installed_mut(library, gone)
    }

    pub(super) fn record_install(&mut self, library: &[Entry], gone: &HashSet<PathBuf>, id: u32) {
        // Archives opened from disk can have a placeholder ID.
        if id != 0 {
            self.installed_mut(library, gone).insert(id);
        }
    }

    fn installed_mut(&mut self, library: &[Entry], gone: &HashSet<PathBuf>) -> &mut HashSet<u32> {
        self.installed_sets.get_or_insert_with(|| {
            library
                .iter()
                .filter(|e| !gone.contains(&e.path))
                .filter_map(Entry::set_id)
                .collect()
        })
    }

    #[cfg(test)]
    pub(super) fn assert_membership(
        &self,
        sets: &HashMap<u32, Vec<usize>>,
        folders: &HashMap<OsString, Vec<usize>>,
    ) {
        assert_eq!(&self.by_set, sets);
        assert_eq!(&self.by_folder, folders);
    }

    #[cfg(test)]
    pub(super) fn installed_cached(&self) -> bool {
        self.installed_sets.is_some()
    }
}
