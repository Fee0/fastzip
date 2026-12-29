use std::fmt::Display;

use fastzip::{Entry, EntryKind, without_control_characters};

use crate::report::{Totals, local_time};
use crate::text::{count, percent_smaller};

const SIZE: &str = "Size";
const COMPRESSED: &str = "Compressed";
const SAVED: &str = "Saved";
const ENCRYPTED: &str = "Enc";
const NAME: &str = "Name";
const NOTHING: &str = "-";
const MODIFIED_COLUMNS: usize = "2026-12-29 18:06".len();

pub struct Table {
    size_columns: usize,
    compressed_columns: usize,
}

impl Table {
    pub fn fitting(totals: &Totals) -> Self {
        let columns = |title: &str, largest: u64| title.len().max(largest.to_string().len());
        Self {
            size_columns: columns(SIZE, totals.content_bytes),
            compressed_columns: columns(COMPRESSED, totals.compressed_bytes.unwrap_or(0)),
        }
    }

    pub fn header(&self) -> String {
        self.row([&SIZE, &COMPRESSED, &SAVED, &ENCRYPTED, &"Modified", &NAME])
    }

    pub fn entry(&self, entry: &Entry) -> String {
        let is_folder = entry.kind() == EntryKind::Directory;
        let modified = local_time(entry).map(|time| time.strftime("%Y-%m-%d %H:%M").to_string());
        self.row([
            &entry.size(),
            &entry.compressed_size(),
            &saved(entry.size(), entry.compressed_size(), is_folder),
            &if entry.is_encrypted() { "yes" } else { NOTHING },
            &modified.as_deref().unwrap_or(NOTHING),
            &without_control_characters(entry.name()),
        ])
    }

    pub fn footer(&self, totals: &Totals) -> [String; 2] {
        let compressed = totals.compressed_bytes.unwrap_or(0);
        [
            self.row([
                &"-".repeat(self.size_columns),
                &"-".repeat(self.compressed_columns),
                &"-".repeat(SAVED.len()),
                &"-".repeat(ENCRYPTED.len()),
                &"-".repeat(MODIFIED_COLUMNS),
                &"-".repeat(NAME.len()),
            ]),
            self.row([
                &totals.content_bytes,
                &compressed,
                &saved(totals.content_bytes, compressed, false),
                &"",
                &"",
                &count(totals.files, "file"),
            ]),
        ]
    }

    fn row(&self, cells: [&dyn Display; 6]) -> String {
        let [size, compressed, saved, encrypted, modified, name] = cells.map(ToString::to_string);
        let (size_columns, compressed_columns) = (self.size_columns, self.compressed_columns);
        let (saved_columns, encrypted_columns) = (SAVED.len(), ENCRYPTED.len());
        format!(
            "{size:>size_columns$}  {compressed:>compressed_columns$}  {saved:>saved_columns$}  \
             {encrypted:encrypted_columns$}  {modified:MODIFIED_COLUMNS$}  {name}"
        )
    }
}

fn saved(size: u64, compressed: u64, is_folder: bool) -> String {
    if is_folder || size == 0 {
        NOTHING.to_owned()
    } else {
        format!("{}%", percent_smaller(size, compressed).unwrap_or(0))
    }
}
