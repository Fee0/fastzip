# Changelog

## 0.2.0 (2026-12-31)

- Zipping folders with many subfolders is faster, because several of them are searched at once.
- Zipping is faster in most cases, because a new compressor (`zmash`) replaces the one used so far. ZIPs are smaller at the default level. Level 9 makes the smallest ZIPs, but takes up to 5 times as long as before. Very repetitive files such as logs zip more slowly at the default level, into smaller ZIPs.
- The bytes of a ZIP can now differ between processors. Its content is the same.
- Building needs Rust 1.100 or newer.

## 0.1.1 (2026-12-29)

**Command-line tool**

- Classic Windows console windows no longer show stray characters such as `←[2K`.
- `extract`, `list` and `test` take the names of single files and folders, and all three support `--include` and `--exclude`.
- `extract` looks for existing files first and writes nothing if it finds one, unless `--overwrite` or `--skip-existing` is given.
- Selecting nothing with `--include` is now a failure (exit code 1) instead of an extraction of 0 files.
- `test` names every damaged file, not just the first.
- The progress fits the width of the terminal and shows the amount done and the time left.
- New option `--quiet`. Sizes can be written as `500MiB` as well as `500m`.
- Clearer summaries, errors with the archive's name and tips, colours in terminals, and help with examples and exit codes.
- The table of `list` has the new columns `Saved` and `Enc` before the date.
- JSON: `archiveBytes` of `list` is now the size of the archive, as in the other commands. The sum it held before is in `compressedBytes`. Entries have a `kind` and a `method`, warnings have a `code`, and `test` writes a `damaged` line for each damaged file.

**Library and desktop app**

- New functions `Extractor::selected`, `Extractor::damaged_entries` and `Method::number`.
- New errors `NoSuchFolder` and `NotAFolder` instead of unclear system errors.
- An archive that holds only the file it is named after no longer gets a folder: `notes.txt.zip` gives `notes.txt`. This applies to the command-line tool too.
- Patterns may start with `./`.
- Names that change the direction of text can no longer disguise a file extension on screen.
- New type `fastzip::Result<T>`, which all fallible functions of the library return.
- On Windows, old dates are no longer up to an hour off. In Central Europe, this affected dates before 1996.
- Entries dated within the hour that is skipped when clocks go forward now have a date.

## 0.1.0 (2026-12-29)

First release.

- **Library:** compress, extract, list, read and check ZIP archives on all cores, with progress, cancellation, filters and size limits.
- **Command-line tool:** `compress`, `extract`, `list` and `test`, with optional JSON output.
- **Desktop app** for Windows, Linux and macOS: browse, search, extract and create archives.

Known limits: only stored and Deflate entries, no encryption. The downloads are not signed, so Windows and macOS may warn when you first open them.
