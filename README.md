# fastzip

Fast, parallel ZIP compression and extraction in pure Rust: a library, a command-line tool and a desktop app.

- Splits large files across all cores, not just many small ones.
- Reads and writes standard ZIP files, including ZIP64.
- Safe with untrusted archives: nothing escapes the target folder, and every checksum is verified.

## Benchmarks

Speed from disk to disk in MB/s, against the fastest other Rust library in each test:

| Test | fastzip | Best other library |
|---|---:|---:|
| Unzip a project (4,820 files, 489 MB) | **738** | 504 (`ripzip`) |
| Unzip a database (1 file, 1,056 MB) | **1,994** | 390 (`ripzip`) |
| Unzip a jar (25,142 files, 157 MB) | **68** | 53 (`ripzip`) |
| Zip a project | **780** | 166 (`zip` with zlib-ng) |
| Zip a database | **697** | 55 (`ripzip`) |
| Zip a jar | **321** | 265 (`zip`) |

8-core Intel i7-7820X, Windows 10. [Method and all results](bench/README.md)

## Command line

```sh
cargo install --locked fastzip-cli
```

```sh
fastzip compress my-folder              # writes my-folder.zip
fastzip compress src docs -o backup.zip
fastzip extract backup.zip -d restored
fastzip list backup.zip
fastzip test backup.zip                 # checks for damage
```

## Library

```sh
cargo add fastzip
```

```rust
use fastzip::{Archive, Compressor, Extractor, Level};

fn main() -> Result<(), fastzip::Error> {
    Compressor::new()
        .level(Level::SMALLEST)
        .exclude("target")
        .compress(["my-folder"], "backup.zip")?;

    let archive = Archive::open("backup.zip")?;
    Extractor::new().extract(&archive, "restored")?;
    Ok(())
}
```

## Desktop app

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/open-archive-dark.png">
  <img src="docs/screenshots/open-archive-light.png" width="49%" alt="An open archive with two folders selected for extraction">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-archive-dark.png">
  <img src="docs/screenshots/new-archive-light.png" width="49%" alt="Creating a new archive from a folder and three files">
</picture>

[Download for Windows, Linux and macOS](https://github.com/Fee0/fastzip/releases/latest), which includes the command-line tool.

The downloads are not signed, so Windows and macOS may warn when you first open them.

## Limitations

- Only stored and Deflate entries, no encryption.
- Modification times are restored only with `--timestamps`.
- Building needs Rust 1.89, or 1.95 for the desktop app.
