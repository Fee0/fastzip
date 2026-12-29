# fastzip

Fast, parallel ZIP compression and extraction in pure Rust.

```sh
cargo add fastzip
```

```rust,no_run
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

- Large files are compressed in blocks on all cores.
- Reads and writes standard ZIP files, including ZIP64.
- Entries and links can't escape the target folder, checksums are always verified, and you can limit the size and number of entries.
- Progress events, cancellation, and reading single entries into memory.

Only stored and Deflate entries are supported, and no encryption. Needs Rust 1.89 or newer.

[Benchmarks, command-line tool and desktop app](https://github.com/Fee0/fastzip)
