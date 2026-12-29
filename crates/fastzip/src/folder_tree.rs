use std::collections::HashMap;
use std::time::SystemTime;

use crate::{Archive, EntryKind};

/// Identifies a folder in a [`FolderTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderId(usize);

impl FolderId {
    pub const ROOT: Self = Self(0);

    pub fn index(self) -> usize {
        self.0
    }
}

/// A folder with the totals of everything inside it.
#[derive(Clone, Debug, Default)]
pub struct Folder {
    name: String,
    parent: Option<FolderId>,
    subfolders: Vec<FolderId>,
    entry_positions: Vec<usize>,
    file_count: u64,
    size: u64,
    compressed_size: u64,
    modified: Option<SystemTime>,
}

impl Folder {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn parent(&self) -> Option<FolderId> {
        self.parent
    }

    pub fn subfolders(&self) -> &[FolderId] {
        &self.subfolders
    }

    /// Positions of the files directly in this folder, for [`Archive::entries`].
    pub fn entry_positions(&self) -> &[usize] {
        &self.entry_positions
    }

    pub fn file_count(&self) -> u64 {
        self.file_count
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn compressed_size(&self) -> u64 {
        self.compressed_size
    }

    /// The modification time, if known.
    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
}

/// The folders of an archive, for browsing it like a file manager.
#[derive(Clone, Debug)]
pub struct FolderTree {
    folders: Vec<Folder>,
}

impl FolderTree {
    pub fn of(archive: &Archive<'_>) -> Self {
        let mut folders = vec![Folder::default()];
        let mut ids: HashMap<(FolderId, &str), FolderId> = HashMap::new();
        for (position, entry) in archive.entries().iter().enumerate() {
            let is_folder = entry.kind() == EntryKind::Directory;
            let name = entry.name().trim_end_matches('/');
            let folder_path = match (is_folder, name.rsplit_once('/')) {
                (true, _) => Some(name),
                (false, parent) => parent.map(|(parent, _)| parent),
            };
            let mut id = FolderId::ROOT;
            for component in folder_path.into_iter().flat_map(|path| path.split('/')) {
                id = *ids.entry((id, component)).or_insert_with(|| {
                    let child = FolderId(folders.len());
                    folders[id.0].subfolders.push(child);
                    folders.push(Folder {
                        name: component.to_owned(),
                        parent: Some(id),
                        ..Folder::default()
                    });
                    child
                });
            }
            let folder = &mut folders[id.0];
            if is_folder {
                folder.modified = entry.modified();
            } else {
                folder.entry_positions.push(position);
                folder.file_count += 1;
                folder.size = folder.size.saturating_add(entry.size());
                folder.compressed_size = folder
                    .compressed_size
                    .saturating_add(entry.compressed_size());
            }
        }
        add_totals_to_parents(&mut folders);
        Self { folders }
    }

    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    pub fn folder(&self, id: FolderId) -> &Folder {
        &self.folders[id.0]
    }

    /// The full path of a folder, without a trailing `/`.
    pub fn path(&self, id: FolderId) -> String {
        let mut names: Vec<&str> = self.lineage(id).iter().map(|&(_, name)| name).collect();
        names.remove(0);
        names.join("/")
    }

    /// The folder and all folders above it with their names, starting at the root.
    pub fn lineage(&self, id: FolderId) -> Vec<(FolderId, &str)> {
        let mut lineage: Vec<_> = std::iter::successors(Some(id), |&id| self.folder(id).parent)
            .map(|id| (id, self.folder(id).name()))
            .collect();
        lineage.reverse();
        lineage
    }
}

fn add_totals_to_parents(folders: &mut [Folder]) {
    for child in (1..folders.len()).rev() {
        let Folder {
            parent,
            file_count,
            size,
            compressed_size,
            ..
        } = folders[child];
        if let Some(parent) = parent {
            let parent = &mut folders[parent.0];
            parent.file_count += file_count;
            parent.size = parent.size.saturating_add(size);
            parent.compressed_size = parent.compressed_size.saturating_add(compressed_size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Compressor, Input, Level};

    fn tree_of(files: &[(&str, &str)]) -> (Archive<'static>, FolderTree) {
        let inputs = files
            .iter()
            .map(|(name, content)| Input::memory(*name, content.as_bytes()));
        let (_, bytes) = Compressor::new()
            .level(Level::STORE)
            .compress_to_writer(inputs, Vec::new())
            .unwrap();
        let archive = Archive::from_bytes(bytes).unwrap();
        let tree = FolderTree::of(&archive);
        (archive, tree)
    }

    #[test]
    fn folders_without_their_own_entry_are_found() {
        let (archive, tree) = tree_of(&[("a/b/one", "1"), ("a/two", "22"), ("three", "333")]);
        let root = tree.folder(FolderId::ROOT);
        assert_eq!(root.subfolders().len(), 1);
        let a = tree.folder(root.subfolders()[0]);
        assert_eq!(a.name(), "a");
        assert_eq!(archive.entries()[a.entry_positions()[0]].name(), "a/two");
        assert_eq!(tree.folder(a.subfolders()[0]).name(), "b");
        assert_eq!(tree.path(a.subfolders()[0]), "a/b");
        assert_eq!(tree.path(FolderId::ROOT), "");
    }

    #[test]
    fn a_folder_counts_everything_below_it() {
        let (_, tree) = tree_of(&[("a/b/one", "1"), ("a/two", "22"), ("three", "333")]);
        let root = tree.folder(FolderId::ROOT);
        let a = tree.folder(root.subfolders()[0]);
        assert_eq!((a.file_count(), a.size(), a.compressed_size()), (2, 3, 3));
        assert_eq!((root.file_count(), root.size()), (3, 6));
    }

    #[test]
    fn thousands_of_nested_folders_stay_small() {
        let name = format!("{}file", "a/".repeat(20_000));
        let (_, tree) = tree_of(&[(&name, "1")]);
        assert_eq!(tree.folder(FolderId::ROOT).file_count(), 1);
        assert_eq!(tree.folders.len(), 20_001);
    }
}
