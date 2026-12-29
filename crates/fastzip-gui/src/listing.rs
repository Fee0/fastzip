use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fastzip_core::{Archive, Entry, ExtractionFolder, Folder, FolderId, FolderTree};

use crate::failure::Failure;

const FOLDER_SUFFIX_WITHOUT_EXTENSION: &str = " extracted";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Folder(FolderId),
    File(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    #[default]
    Name,
    Size,
    Compressed,
    Modified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub direction: Direction,
}

impl Sort {
    pub fn after_clicking(self, column: Column) -> Self {
        let direction = match self.direction {
            Direction::Ascending if self.column == column => Direction::Descending,
            _ => Direction::Ascending,
        };
        Self { column, direction }
    }
}

struct SearchableNames {
    lowercase: Vec<Box<str>>,
    ranks: Vec<usize>,
}

impl SearchableNames {
    fn of<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let lowercase: Vec<Box<str>> = names.map(|name| name.to_lowercase().into()).collect();
        let mut sorted: Vec<usize> = (0..lowercase.len()).collect();
        sorted.sort_by_key(|&position| &lowercase[position]);
        let mut ranks = vec![0; lowercase.len()];
        for (rank, position) in sorted.into_iter().enumerate() {
            ranks[position] = rank;
        }
        Self { lowercase, ranks }
    }
}

pub struct OpenedArchive {
    pub path: PathBuf,
    pub archive: Archive<'static>,
    pub tree: FolderTree,
    pub suggested_folder: ExtractionFolder,
    folder_names: SearchableNames,
    file_names: SearchableNames,
}

impl std::fmt::Debug for OpenedArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OpenedArchive").field(&self.path).finish()
    }
}

impl OpenedArchive {
    pub fn open(path: &Path) -> Result<Self, Failure> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let archive = Archive::open(&path)?;
        let tree = FolderTree::of(&archive);
        Ok(Self {
            suggested_folder: suggested_folder(&path, &archive),
            folder_names: SearchableNames::of(tree.folders().iter().map(Folder::name)),
            file_names: SearchableNames::of(archive.entries().iter().map(Entry::file_name)),
            path,
            archive,
            tree,
        })
    }

    pub fn name(&self, item: Item) -> &str {
        match item {
            Item::Folder(id) => self.tree.folder(id).name(),
            Item::File(position) => self.archive.entries()[position].file_name(),
        }
    }

    pub fn full_name(&self, item: Item) -> String {
        match item {
            Item::Folder(id) => self.tree.path(id),
            Item::File(position) => self.archive.entries()[position].name().to_owned(),
        }
    }

    pub fn size(&self, item: Item) -> u64 {
        match item {
            Item::Folder(id) => self.tree.folder(id).size(),
            Item::File(position) => self.archive.entries()[position].size(),
        }
    }

    pub fn compressed_size(&self, item: Item) -> u64 {
        match item {
            Item::Folder(id) => self.tree.folder(id).compressed_size(),
            Item::File(position) => self.archive.entries()[position].compressed_size(),
        }
    }

    pub fn modified(&self, item: Item) -> Option<SystemTime> {
        match item {
            Item::Folder(id) => self.tree.folder(id).modified(),
            Item::File(position) => self.archive.entries()[position].modified(),
        }
    }

    fn lowercase_name(&self, item: Item) -> &str {
        match item {
            Item::Folder(id) => &self.folder_names.lowercase[id.index()],
            Item::File(position) => &self.file_names.lowercase[position],
        }
    }

    fn name_rank(&self, item: Item) -> usize {
        match item {
            Item::Folder(id) => self.folder_names.ranks[id.index()],
            Item::File(position) => self.file_names.ranks[position],
        }
    }

    pub fn items_in(&self, folder: FolderId, sort: Sort) -> Vec<Item> {
        let (folders, files) = content(self.tree.folder(folder));
        self.sorted(folders.collect(), files.collect(), sort)
    }

    pub fn items_matching(&self, folder: FolderId, search: &str, sort: Sort) -> Vec<Item> {
        let wanted = search.to_lowercase();
        let is_match = |&item: &Item| self.lowercase_name(item).contains(&wanted);
        let (mut found_folders, mut found_files) = (Vec::new(), Vec::new());
        let mut pending = vec![folder];
        while let Some(id) = pending.pop() {
            let folder = self.tree.folder(id);
            pending.extend(folder.subfolders());
            let (folders, files) = content(folder);
            found_folders.extend(folders.filter(is_match));
            found_files.extend(files.filter(is_match));
        }
        self.sorted(found_folders, found_files, sort)
    }

    fn sorted(&self, mut folders: Vec<Item>, mut files: Vec<Item>, sort: Sort) -> Vec<Item> {
        for items in [&mut folders, &mut files] {
            match sort.column {
                Column::Name => match sort.direction {
                    Direction::Ascending => {
                        items.sort_unstable_by_key(|&item| self.name_rank(item))
                    }
                    Direction::Descending => {
                        items.sort_unstable_by_key(|&item| Reverse(self.name_rank(item)));
                    }
                },
                Column::Size => self.sort_by(items, sort.direction, |item| self.size(item)),
                Column::Compressed => {
                    self.sort_by(items, sort.direction, |item| self.compressed_size(item));
                }
                Column::Modified => self.sort_by(items, sort.direction, |item| self.modified(item)),
            }
        }
        folders.append(&mut files);
        folders
    }

    fn sort_by<K: Ord>(&self, items: &mut [Item], direction: Direction, key: impl Fn(Item) -> K) {
        match direction {
            Direction::Ascending => {
                items.sort_by_cached_key(|&item| (key(item), self.name_rank(item)));
            }
            Direction::Descending => {
                items.sort_by_cached_key(|&item| (Reverse(key(item)), self.name_rank(item)));
            }
        }
    }
}

fn suggested_folder(path: &Path, archive: &Archive<'_>) -> ExtractionFolder {
    let parent = path.parent().unwrap_or(Path::new("."));
    ExtractionFolder::suggested_by(path, archive, parent).unwrap_or_else(|| {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(FOLDER_SUFFIX_WITHOUT_EXTENSION);
        ExtractionFolder::exactly(parent.join(name))
    })
}

fn content(folder: &Folder) -> (impl Iterator<Item = Item>, impl Iterator<Item = Item>) {
    (
        folder.subfolders().iter().copied().map(Item::Folder),
        folder.entry_positions().iter().copied().map(Item::File),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn opened(files: &[(&'static str, usize)]) -> (tempfile::TempDir, OpenedArchive) {
        let folder = tempfile::tempdir().unwrap();
        let files = files.iter().map(|&(name, len)| (name, vec![b'a'; len]));
        let path = fixture::zip(&folder, "test.zip", files);
        let archive = OpenedArchive::open(&path).unwrap();
        (folder, archive)
    }

    fn names(archive: &OpenedArchive, items: &[Item]) -> Vec<String> {
        items.iter().map(|&item| archive.full_name(item)).collect()
    }

    #[test]
    fn folders_come_first_and_case_does_not_matter() {
        let (_folder, archive) = opened(&[("b", 1), ("A", 3), ("z/x", 2)]);
        let mut sort = Sort::default();
        let items = archive.items_in(FolderId::ROOT, sort);
        assert_eq!(names(&archive, &items), ["z", "A", "b"]);
        sort = sort.after_clicking(Column::Name);
        let items = archive.items_in(FolderId::ROOT, sort);
        assert_eq!(names(&archive, &items), ["z", "b", "A"]);
        sort = sort.after_clicking(Column::Size);
        let items = archive.items_in(FolderId::ROOT, sort);
        assert_eq!(names(&archive, &items), ["z", "b", "A"]);
    }

    #[test]
    fn searching_looks_below_the_current_folder_only() {
        let (_folder, archive) = opened(&[("a/Note.txt", 1), ("a/b/note.md", 1), ("note", 1)]);
        let Item::Folder(a) = archive.items_in(FolderId::ROOT, Sort::default())[0] else {
            panic!("the folder comes first");
        };
        let below = archive.items_matching(a, "NOTE", Sort::default());
        assert_eq!(names(&archive, &below), ["a/b/note.md", "a/Note.txt"]);
        let all = archive.items_matching(FolderId::ROOT, "note", Sort::default());
        assert_eq!(all.len(), 3);
    }
}
