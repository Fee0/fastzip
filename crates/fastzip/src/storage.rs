use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::{Error, Result};

pub(crate) trait PositionalFile {
    fn read_some_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize>;
    fn write_some_at(&self, bytes: &[u8], offset: u64) -> io::Result<usize>;

    fn read_up_to(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        let mut filled = 0;
        while filled < buffer.len() {
            match self.read_some_at(&mut buffer[filled..], offset + filled as u64) {
                Ok(0) => break,
                Ok(len) => filled += len,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(filled)
    }

    fn read_exactly_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        if self.read_up_to(buffer, offset)? == buffer.len() {
            Ok(())
        } else {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }

    fn write_fully_at(&self, bytes: &[u8], offset: u64) -> io::Result<()> {
        let mut written = 0;
        while written < bytes.len() {
            match self.write_some_at(&bytes[written..], offset + written as u64) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(len) => written += len,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

pub(crate) fn temporary_name() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".fastzip-").suffix(".tmp");
    builder
}

#[cfg(not(windows))]
pub(crate) fn renamable(path: &Path) -> io::Result<PathBuf> {
    Ok(path.to_path_buf())
}

#[cfg(windows)]
pub(crate) fn renamable(path: &Path) -> io::Result<PathBuf> {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    let absolute = std::path::absolute(path)?;
    let Some(Component::Prefix(prefix)) = absolute.components().next() else {
        return Ok(absolute);
    };
    let (mut without_length_limit, is_network) = match prefix.kind() {
        Prefix::Disk(_) => (OsString::from(r"\\?\"), false),
        Prefix::UNC(server, share) => {
            let mut start = OsString::from(r"\\?\UNC\");
            start.push(server);
            start.push(r"\");
            start.push(share);
            (start, true)
        }
        _ => return Ok(absolute),
    };
    if is_network {
        for component in absolute.components().skip(1) {
            if let Component::Normal(name) = component {
                without_length_limit.push(r"\");
                without_length_limit.push(name);
            }
        }
    } else {
        without_length_limit.push(&absolute);
    }
    Ok(without_length_limit.into())
}

pub(crate) fn refuse_missing_folder(folder: &Path) -> Result<()> {
    refuse_file_as_folder(folder)?;
    if folder.exists() {
        Ok(())
    } else {
        Err(Error::NoSuchFolder(folder.to_path_buf()))
    }
}

pub(crate) fn refuse_file_as_folder(folder: &Path) -> Result<()> {
    let nearest_existing = folder
        .ancestors()
        .find_map(|ancestor| Some((ancestor, ancestor.metadata().ok()?)));
    match nearest_existing {
        Some((path, metadata)) if !metadata.is_dir() => Err(Error::NotAFolder(path.to_path_buf())),
        _ => Ok(()),
    }
}

pub(crate) fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

pub(crate) fn temporary_file_beside(
    path: &Path,
    unix_permissions: u32,
) -> io::Result<NamedTempFile> {
    let folder = folder_of(path);
    let builder = temporary_name();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(
            unix_permissions,
        ));
        builder
    };
    #[cfg(not(unix))]
    let _ = unix_permissions;
    builder
        .tempfile_in(renamable(folder)?)
        .map_err(without_temporary_path)
}

fn without_temporary_path(error: io::Error) -> io::Error {
    const SEPARATOR_BEFORE_PATH: &str = " at path ";
    match error.to_string().split_once(SEPARATOR_BEFORE_PATH) {
        Some((reason, _)) => io::Error::new(error.kind(), reason),
        None => error,
    }
}

#[cfg(unix)]
pub(crate) fn independent_handle(file: &File) -> io::Result<File> {
    file.try_clone()
}

#[cfg(windows)]
pub(crate) fn independent_handle(file: &File) -> io::Result<File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, ReOpenFile,
    };

    let sharing = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: `file` keeps its handle open during the call, and no pointers are passed.
    let handle = unsafe { ReOpenFile(file.as_raw_handle(), GENERIC_READ, sharing, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above succeeded, so this is a new open file handle that nothing else owns.
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(windows)]
impl PositionalFile for File {
    fn read_some_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(self, buffer, offset)
    }

    fn write_some_at(&self, bytes: &[u8], offset: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_write(self, bytes, offset)
    }
}

#[cfg(unix)]
impl PositionalFile for File {
    fn read_some_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(self, buffer, offset)
    }

    fn write_some_at(&self, bytes: &[u8], offset: u64) -> io::Result<usize> {
        std::os::unix::fs::FileExt::write_at(self, bytes, offset)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn paths_lose_their_length_limit_but_still_name_the_same_file() {
        for (path, expected) in [
            (r"C:\a\..\b/c.", r"\\?\C:\b\c"),
            (r"\\server\share\a/b", r"\\?\UNC\server\share\a\b"),
            (r"\\?\C:\a", r"\\?\C:\a"),
        ] {
            assert_eq!(renamable(Path::new(path)).unwrap(), Path::new(expected));
        }
    }
}
