use std::path::{Path, PathBuf};

use fastzip_core::ARCHIVE_EXTENSION;
use iced::{Task, window};
use rfd::{AsyncFileDialog, FileHandle};

pub fn pick_archive() -> Task<Option<PathBuf>> {
    let dialog = AsyncFileDialog::new()
        .set_title("Open archive")
        .add_filter("ZIP archives", &[ARCHIVE_EXTENSION])
        .add_filter("All files", &["*"]);
    over_the_window(dialog, |dialog| dialog.pick_file()).map(|file| file.map(into_path))
}

pub fn pick_files() -> Task<Vec<PathBuf>> {
    let dialog = AsyncFileDialog::new().set_title("Add files");
    over_the_window(dialog, |dialog| dialog.pick_files()).map(into_paths)
}

pub fn pick_folders() -> Task<Vec<PathBuf>> {
    let dialog = AsyncFileDialog::new().set_title("Add folders");
    over_the_window(dialog, |dialog| dialog.pick_folders()).map(into_paths)
}

pub fn pick_destination(title: &str, current: &Path) -> Task<Option<PathBuf>> {
    let existing = current.ancestors().find(|folder| folder.is_dir());
    let mut dialog = AsyncFileDialog::new().set_title(title);
    if let Some(folder) = existing {
        dialog = dialog.set_directory(folder);
    }
    over_the_window(dialog, |dialog| dialog.pick_folder()).map(|folder| folder.map(into_path))
}

fn over_the_window<T, F>(
    dialog: AsyncFileDialog,
    show: impl Fn(AsyncFileDialog) -> F + Clone + Send + 'static,
) -> Task<T>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    window::latest().and_then(move |window| {
        let dialog = dialog.clone();
        let show = show.clone();
        window::run(window, move |window| show(dialog.set_parent(&window))).then(Task::future)
    })
}

fn into_path(file: FileHandle) -> PathBuf {
    file.path().to_path_buf()
}

fn into_paths(files: Option<Vec<FileHandle>>) -> Vec<PathBuf> {
    files.into_iter().flatten().map(into_path).collect()
}
