# fastzip

Fast, parallel ZIP compression and extraction in pure Rust: a library, a command-line tool and a desktop app.

- The fastest ZIP library in [our benchmarks](#benchmarks) from disk to disk on all cores, against more than 50 others in 7 languages.
- Splits large files across all cores, not just many small ones.
- Reads and writes standard ZIP files, including ZIP64.
- Safe with untrusted archives: nothing escapes the target folder, and every checksum is verified.

## Benchmarks

We tested fastzip against more than 50 ZIP libraries: over 30 for Rust, and 22 for C, Go, Java, .NET, Python and Node.js.

Speed from disk to disk on all cores, in MB/s:

| Test | fastzip | Best other library | Speedup |
|---|---:|---:|---:|
| Unzip a project (4,820 files, 489 MB) | **785** | 528 (`ripzip`, Rust) | **1.5x** |
| Unzip a database (1 file, 1,056 MB) | **2,018** | 397 (`ripzip`, Rust) | **5.1x** |
| Unzip a jar (25,142 files, 157 MB) | **71** | 53 (`ripzip`, Rust) | **1.3x** |
| Zip a project | **913** | 215 (`klauspost/zip`, Go) | **4.2x** |
| Zip a database | **824** | 66 (`klauspost/zip`, Go) | **12.5x** |
| Zip a jar | **346** | 228 (`klauspost/zip`, Go) | **1.5x** |

Libraries without their own threading ran in a simple parallel loop. Zipping on a single thread at the default level, `zipfile-isal` for Python is up to 2.3 times as fast, with ZIP files 11 to 15% larger. Intel's compression library ISA-L, with a ZIP writer we built around it, is also faster there, and at zipping the jar on all cores. At level 1, fastzip is ahead of both in nearly every test.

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

fn main() -> fastzip::Result<()> {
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
- Building needs Rust 1.100 or newer.
