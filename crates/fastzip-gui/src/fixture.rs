use std::path::PathBuf;

use fastzip_core::Input;
use tempfile::TempDir;

pub fn zip<N: Into<String>, C: Into<Vec<u8>>>(
    folder: &TempDir,
    name: &str,
    files: impl IntoIterator<Item = (N, C)>,
) -> PathBuf {
    let path = folder.path().join(name);
    let inputs = files
        .into_iter()
        .map(|(name, content)| Input::memory(name.into(), content.into()));
    fastzip_core::compress(inputs, &path).unwrap();
    path
}
