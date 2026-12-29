# Changelog

## Unreleased

- New type `fastzip::Result<T>`, which all fallible functions of the library return.
- On Windows, old dates are no longer up to an hour off. In Central Europe, this affected dates before 1996.
- Entries dated within the hour that is skipped when clocks go forward now have a date.

## 0.1.0 (2026-12-29)

First release.

- **Library:** compress, extract, list, read and check ZIP archives on all cores, with progress, cancellation, filters and size limits.
- **Command-line tool:** `compress`, `extract`, `list` and `test`, with optional JSON output.
- **Desktop app** for Windows, Linux and macOS: browse, search, extract and create archives.

Known limits: only stored and Deflate entries, no encryption. The downloads are not signed, so Windows and macOS may warn when you first open them.
