use super::bytes::{Cursor, PutLittleEndian};
use super::zip64::{ZipField32, entry_count_field, is_escaped_u16, is_escaped_u32};
use super::{ArchiveOffset, ClaimedEntry, FormatError};

const END_SIGNATURE: u32 = 0x0605_4B50;
const END_LEN: usize = 22;
const ZIP64_END_SIGNATURE: u32 = 0x0606_4B50;
const ZIP64_END_LEN: usize = 56;
const ZIP64_END_LEN_AFTER_SIZE_FIELD: u64 = 44;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4B50;
const ZIP64_LOCATOR_LEN: usize = 20;
const VERSION_ZIP64: u16 = 45;
const MAX_COMMENT_LEN: usize = u16::MAX as usize;
const SMALLEST_CENTRAL_HEADER_LEN: u64 = 46;
pub(crate) const LONGEST_ARCHIVE_END: usize =
    END_LEN + MAX_COMMENT_LEN + ZIP64_LOCATOR_LEN + ZIP64_END_LEN;

pub(crate) fn put_archive_end(
    directory_start: ArchiveOffset,
    directory_len: u64,
    entry_count: u64,
    out: &mut Vec<u8>,
) {
    let start = ZipField32::new(directory_start.0);
    let len = ZipField32::new(directory_len);
    let count = entry_count_field(entry_count);
    if start.moved().is_some() || len.moved().is_some() || is_escaped_u16(count) {
        let zip64_end = directory_start.after(directory_len);
        out.put_u32(ZIP64_END_SIGNATURE);
        out.put_u64(ZIP64_END_LEN_AFTER_SIZE_FIELD);
        out.put_u16(VERSION_ZIP64);
        out.put_u16(VERSION_ZIP64);
        out.put_u32(0);
        out.put_u32(0);
        out.put_u64(entry_count);
        out.put_u64(entry_count);
        out.put_u64(directory_len);
        out.put_u64(directory_start.0);

        out.put_u32(ZIP64_LOCATOR_SIGNATURE);
        out.put_u32(0);
        out.put_u64(zip64_end.0);
        out.put_u32(1);
    }
    out.put_u32(END_SIGNATURE);
    out.put_u16(0);
    out.put_u16(0);
    out.put_u16(count);
    out.put_u16(count);
    out.put_u32(len.field());
    out.put_u32(start.field());
    out.put_u16(0);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirectoryLocation {
    pub(crate) start_in_file: u64,
    pub(crate) len: u64,
    pub(crate) entry_count: u64,
    pub(crate) bytes_before_archive: u64,
}

impl DirectoryLocation {
    pub(crate) fn start_in_archive(&self) -> ArchiveOffset {
        ArchiveOffset(self.start_in_file - self.bytes_before_archive)
    }
}

struct EndFields {
    entry_count: u64,
    len: u64,
    start: u64,
}

pub(crate) fn locate_directory(
    tail: &[u8],
    tail_start: u64,
) -> Result<DirectoryLocation, FormatError> {
    let end = find_end_record(tail).ok_or(FormatError::NotAZip)?;
    let mut cursor = Cursor::new(&tail[end..]);
    cursor.skip(10)?;
    let count = cursor.u16()?;
    let len = cursor.u32()?;
    let start = cursor.u32()?;

    let needs_zip64 = is_escaped_u16(count) || is_escaped_u32(len) || is_escaped_u32(start);
    let zip64 = if needs_zip64 {
        read_zip64_end(tail, end)?
    } else {
        None
    };
    let (fields, directory_end) = zip64.unwrap_or((
        EndFields {
            entry_count: count.into(),
            len: len.into(),
            start: start.into(),
        },
        end,
    ));

    let start_in_file = (tail_start + directory_end as u64)
        .checked_sub(fields.len)
        .ok_or(FormatError::DamagedDirectory)?;
    let bytes_before_archive = start_in_file
        .checked_sub(fields.start)
        .ok_or(FormatError::DamagedDirectory)?;
    if fields.entry_count > fields.len / SMALLEST_CENTRAL_HEADER_LEN {
        return Err(FormatError::DamagedDirectory);
    }
    Ok(DirectoryLocation {
        start_in_file,
        len: fields.len,
        entry_count: fields.entry_count,
        bytes_before_archive,
    })
}

fn find_end_record(tail: &[u8]) -> Option<usize> {
    let last_possible = tail.len().checked_sub(END_LEN)?;
    (0..=last_possible).rev().find(|&at| {
        tail[at..].starts_with(&END_SIGNATURE.to_le_bytes()) && {
            let comment_len = u16::from_le_bytes([tail[at + END_LEN - 2], tail[at + END_LEN - 1]]);
            at + END_LEN + usize::from(comment_len) <= tail.len()
        }
    })
}

fn read_zip64_end(tail: &[u8], end: usize) -> Result<Option<(EndFields, usize)>, FormatError> {
    let Some(locator) = end.checked_sub(ZIP64_LOCATOR_LEN) else {
        return Ok(None);
    };
    if Cursor::new(&tail[locator..]).u32()? != ZIP64_LOCATOR_SIGNATURE {
        return Ok(None);
    }
    let record = locator
        .checked_sub(ZIP64_END_LEN)
        .ok_or(FormatError::DamagedDirectory)?;
    let mut cursor = Cursor::new(&tail[record..]);
    if cursor.u32()? != ZIP64_END_SIGNATURE {
        return Err(FormatError::DamagedDirectory);
    }
    cursor.skip(28)?;
    let fields = EndFields {
        entry_count: cursor.u64()?,
        len: cursor.u64()?,
        start: cursor.u64()?,
    };
    Ok(Some((fields, record)))
}

pub(crate) struct ClaimedDirectory {
    pub(super) names: String,
    pub(super) entries: Vec<ClaimedEntry>,
}

pub(crate) fn parse_directory(
    bytes: &[u8],
    entry_count: u64,
) -> Result<ClaimedDirectory, FormatError> {
    let mut cursor = Cursor::new(bytes);
    let mut names = String::with_capacity(bytes.len());
    let possible_entry_count = entry_count.min(bytes.len() as u64 / SMALLEST_CENTRAL_HEADER_LEN);
    let mut entries = Vec::with_capacity(possible_entry_count as usize);
    for _ in 0..entry_count {
        entries.push(ClaimedEntry::parse(&mut cursor, &mut names)?);
    }
    if cursor.is_empty() {
        Ok(ClaimedDirectory { names, entries })
    } else {
        Err(FormatError::DamagedDirectory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end_for(start: u64, len: u64, count: u64) -> Vec<u8> {
        let mut out = Vec::new();
        put_archive_end(ArchiveOffset(start), len, count, &mut out);
        out
    }

    fn escaped_fields(end: &[u8]) -> (bool, bool, bool) {
        let end = &end[end.len() - END_LEN..];
        (
            end[10..12] == [0xFF; 2],
            end[12..16] == [0xFF; 4],
            end[16..20] == [0xFF; 4],
        )
    }

    #[test]
    fn small_archives_have_no_zip64_record() {
        assert_eq!(end_for(1000, 460, 10).len(), END_LEN);
    }

    #[test]
    fn only_values_that_do_not_fit_are_escaped_because_7zip_rejects_others() {
        assert_eq!(
            escaped_fields(&end_for(1 << 33, 460, 10)),
            (false, false, true)
        );
        assert_eq!(
            escaped_fields(&end_for(1000, 100_000 * 46, 100_000)),
            (true, false, false)
        );
    }

    #[test]
    fn directory_is_found_behind_a_comment_and_prepended_data() {
        let mut tail = end_for(500, 460, 10);
        tail[END_LEN - 2] = 5;
        tail.extend_from_slice(b"hello");
        let location = locate_directory(&tail, 7 + 500 + 460).unwrap();
        assert_eq!(
            (location.start_in_file, location.bytes_before_archive),
            (507, 7)
        );
    }

    #[test]
    fn zip64_values_are_read_back() {
        let (start, len, count) = (1 << 33, 100_000 * 46, 100_000);
        let location = locate_directory(&end_for(start, len, count), start + len).unwrap();
        assert_eq!(location.start_in_archive(), ArchiveOffset(start));
        assert_eq!((location.len, location.entry_count), (len, count));
    }

    #[test]
    fn impossible_locations_are_errors() {
        assert_eq!(
            locate_directory(&end_for(9000, 460, 10), 460),
            Err(FormatError::DamagedDirectory)
        );
        assert_eq!(
            locate_directory(b"not a zip, just some text", 0),
            Err(FormatError::NotAZip)
        );
    }
}
