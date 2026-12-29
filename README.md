# fastzip

Fast, parallel ZIP compression and extraction in pure Rust: a library, a command-line tool and a desktop app.

- **Parallel inside files too.** Large files are compressed in blocks on all cores. When one large file makes up most of an archive from another ZIP tool, it can usually be unpacked on several threads as well.
- **Compatible.** Reads and writes standard ZIP files, including ZIP64. Tested with archives from 7-Zip, Info-ZIP, Windows, .NET and Python.
- **Safe with untrusted archives.** Entries and links can't escape the target folder, checksums are always verified, and you can limit the size and number of entries.
- **No C code** in the library and the command-line tool.

## Benchmarks

Disk to disk on all threads, in MB/s of uncompressed data, against the fastest other Rust library in each test:

| Test | Data | fastzip | Best other library | |
|---|---|---:|---:|---:|
| Unzip | Project, 4,820 files, 489 MB | **738** | 504 (`ripzip`) | 1.5x |
| Unzip | Database, 1 file, 1,056 MB | **1,994** | 390 (`ripzip`) | 5.1x |
| Unzip | Kotlin jar, 25,142 files, 157 MB | **68** | 53 (`ripzip`) | 1.3x |
| Zip | Project, 4,820 files, 489 MB | **780** | 166 (`zip` with zlib-ng) | 4.7x |
| Zip | Database, 1 file, 1,056 MB | **697** | 55 (`ripzip`) | 12.7x |
| Zip | Kotlin jar, 25,142 files, 157 MB | **321** | 265 (`zip`) | 1.2x |

Measured on an 8-core Intel i7-7820X with Windows 10. Libraries without their own threading ran in a parallel loop over the files. fastzip was fastest in 39 of the 40 tests in this series, which also covers single-threaded and in-memory use. [Method and all results](bench/README.md)

## Command line

Install with Rust 1.89 or newer:

```sh
cargo install --locked --git https://github.com/Fee0/fastzip fastzip-cli
```

```sh
fastzip compress my-folder                      # writes my-folder.zip
fastzip compress src docs -o backup.zip -l 9    # smallest size
fastzip compress my-folder --exclude target
fastzip extract backup.zip -d restored
fastzip list backup.zip
fastzip test backup.zip                         # checks for damage
```

Existing files are never replaced unless you pass `--overwrite`. Add `--json` for machine-readable output, and see `fastzip help` for all options.

## Library

```toml
[dependencies]
fastzip-core = { git = "https://github.com/Fee0/fastzip" }
```

```rust
use fastzip_core::{Archive, Compressor, Extractor, Level};

fn main() -> Result<(), fastzip_core::Error> {
    Compressor::new()
        .level(Level::SMALLEST)
        .exclude("target")
        .compress(["my-folder"], "backup.zip")?;

    let archive = Archive::open("backup.zip")?;
    for entry in archive.entries() {
        println!("{} ({} bytes)", entry.name(), entry.size());
    }

    Extractor::new()
        .max_total_bytes(10 << 30)
        .extract(&archive, "restored")?;
    Ok(())
}
```

For the defaults, `fastzip_core::compress` and `fastzip_core::extract` do it in one call. Progress events, cancellation, thread count and reading single entries into memory are supported too.

## Desktop app

Open, search and extract archives, or drop files into the window to create a new one.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/open-archive-dark.png">
  <img src="docs/screenshots/open-archive-light.png" width="49%" alt="An open archive with two folders selected for extraction">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-archive-dark.png">
  <img src="docs/screenshots/new-archive-light.png" width="49%" alt="Creating a new archive from a folder and three files">
</picture>

Needs Rust 1.95 or newer:

```sh
git clone https://github.com/Fee0/fastzip
cd fastzip
cargo run --release -p fastzip-gui
```

## Limitations

- Only stored and Deflate entries, the two common ZIP methods. No encryption.
- Modification times are restored only on request (`--timestamps`), because that is slower with many small files.
- The library and the command-line tool are tested on Windows and Linux. macOS is untested.
- Version 0.1, not on crates.io yet. The API may still change.

## Development

[AGENTS.md](AGENTS.md) has the code rules and the checks to run before each commit. The benchmarks are in [`bench/`](bench/README.md).
