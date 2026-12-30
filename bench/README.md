# Benchmarks

fastzip compared with more than 30 other Rust ZIP libraries, 22 for other languages, and with Zipflare, 7-Zip and pigz.

## fastzip against other Rust libraries

MB/s of uncompressed data, higher is faster. These are the fastest rivals in each test; [RESULTS.md](results/RESULTS.md) has all libraries. A dash means not measured.

### All threads

**Unzip to disk**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **738** | **68** | **458** | **1,994** |
| `ripzip` | 504 | 53 | 269 | 390 |
| `zip[zlib-ng]+rayon` | 260 | 15 | 150 | 324 |
| `arcforge-zip+rayon` | 248 | 15 | 146 | 295 |
| `piz+rayon` | 277 | – | – | 221 |

**Zip from disk**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **757** | **365** | **579** | **667** |
| `zip[zlib-ng]+rayon` | 155 | 203 | 130 | 52 |
| `arcforge-zip+rayon` | 152 | 193 | 126 | 52 |
| `zip+rayon` | 153 | 184 | 127 | 52 |
| `ripzip` | 146 | 160 | 126 | 55 |

**Unzip in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **2,845** | **5,236** | **2,282** | **1,138** |
| `rawzip+libdeflater+rayon` | 1,517 | 4,752 | 1,207 | 641 |
| `lzip-parallel` | 880 | 337 | 461 | 452 |
| `piz+rayon` | 811 | 588 | 524 | 316 |

**Zip in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **780** | **839** | **762** | **686** |
| `ldeflate` | 302 | 487 | 184 | 235 |
| `zip[zlib-ng]+rayon` | 168 | 545 | 159 | 54 |
| `zip+rayon` | 166 | 499 | 155 | 54 |
| `arcforge-zip+rayon` | 163 | 488 | 155 | 54 |

### One thread

**Unzip in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **1,262** | **639** | **1,435** | **1,134** |
| `rawzip+libdeflater` | 772 | 584 | 744 | 628 |
| `tinyzip+flate2[zlib-rs]` | 646 | 395 | 708 | 583 |
| `zip[zlib-ng]` | 541 | 378 | 582 | 432 |
| `zip` | 459 | 314 | 464 | 400 |

**Zip in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | **93** | **106** | **93** | **76** |
| `arcforge-zip` | 70 | 76 | 78 | 56 |
| `zip` | 71 | 75 | 76 | 56 |
| `rawzip+flate2[zlib-rs]` | 71 | 71 | 76 | 54 |
| `zip[zlib-ng]` | 70 | 69 | 74 | 55 |
| `ldeflate` | 33 | 58 | 31 | 24 |

## fastzip against other languages

Tested: libzip, minizip-ng, libarchive and miniz (C), `archive/zip`, `klauspost/zip`, `pzip` and `saracen/fastzip` (Go), `java.util.zip`, commons-compress and zip4j (Java), System.IO.Compression, SharpZipLib, SharpCompress and PowerPlayZipper (.NET), `zipfile` and `zipfile-isal` (Python), and fflate, jszip, adm-zip, yauzl and yazl (Node.js).

ISA-L and libdeflate are compression libraries without ZIP support. We added a minimal ZIP reader and writer and a parallel loop to see what the fastest C code can do.

The tables show the fastest of them, measured in turns with fastzip, on Windows only.

**All threads, disk to disk**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| **Unzip:** fastzip | **785** | **71** | **487** | **2,018** |
| ISA-L, our wrapper | 540 | 52 | 331 | 483 |
| libdeflate, our wrapper | 441 | 53 | 306 | – |
| Best ZIP library, any language | 528 (`ripzip`) | 53 (`ripzip`) | 286 (`ripzip`) | 397 (`ripzip`) |
| **Zip:** fastzip | 786 | 397 | 622 | 661 |
| fastzip, level 1 | **1,407** | **507** | **1,037** | **1,437** |
| ISA-L level 1, our wrapper | 594 | 458 | 563 | 274 |
| ISA-L level 3, our wrapper | 537 | 427 | 479 | 267 |
| `klauspost/zip`, parallel loop (Go) | 197 | 255 | 190 | 72 |

**One thread, in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| **Unzip:** fastzip | **1,320** | **672** | **1,465** | **1,121** |
| ISA-L, our wrapper | 762 | 467 | 735 | 641 |
| libdeflate, our wrapper | 754 | 577 | 668 | 610 |
| System.IO.Compression (.NET) | 558 | 332 | 600 | 445 |
| **Zip:** fastzip | 79 | 105 | 91 | 72 |
| fastzip, level 1 | 186 | 169 | 195 | 160 |
| ISA-L level 1, our wrapper | **433** | **250** | **349** | 306 |
| `zipfile-isal` (Python) | 211 | 105 | 249 | **310** |

**ZIP size in MB**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | 165.2 | 58.8 | 16.2 | 443.6 |
| fastzip, level 1 | 183.7 | 62.3 | 18.5 | 493.3 |
| ISA-L level 1 | 184.3 | 61.9 | 18.7 | 509.4 |
| ISA-L level 3 | 177.7 | 61.2 | 17.9 | 485.2 |
| `zipfile-isal` | 178.3 | 61.2 | 18.0 | 485.5 |
| `klauspost/zip` | 169.3 | 58.9 | 16.7 | 479.3 |

## Summary

- **Unzipping, any language:** ahead in 15 of 16 comparisons, on all threads and on one. The exception is `jar` to disk on one thread: 0.93x ISA-L with our wrapper. The four comparisons to disk on one thread include no other Rust library.
- **Zipping on all threads:** ahead of every ZIP library to disk, and at level 1 also of ISA-L. In memory, `klauspost/zip` in our parallel loop is ahead on `jar` (we reach 0.93x).
- **Rust: fastest in 94 of 96 comparisons** with the best rival libraries on Windows, over two series of data sets. One was a tie: unzipping `incompressible` to disk on one thread.
- **Smallest leads:** data that can't be compressed (from 1.02x) and many small files, such as `jar` and `tiny` (from 1.1x).
- **Largest leads:** single large files, such as `database` (5x unzipping, 13x zipping), because most rivals keep one file on one thread.
- **ZIP size:** up to 6.5% smaller than the `zip` crate's. Only `tiny` is 8% larger, because each file carries an exact timestamp.
- **Fewer cores:** also ahead on 1, 2 and 4 cores.
- **Other programs:** at default level, faster than Zipflare and 7-Zip (`-mx1`) in every test on Windows, and 2.1x as fast as `pigz -6` with one text file on Linux.

Where fastzip is weak:

- Zipping on one thread: ISA-L with our wrapper is 1.3 to 5.5 times as fast, and `zipfile-isal` up to 4.3 times, with ZIP files 5 to 15% larger. At level 1, with similar sizes, fastzip reaches 0.4x to 1.0x the fastest.
- Zipping many small files such as `jar` on all threads: ISA-L with our wrapper is 1.2 times as fast to disk and 1.9 times in memory. At level 1, fastzip is ahead to disk and reaches 0.8x in memory.
- Reading `docx` in memory on all threads: 0.91x the best rival.
- Unzipping `tiny` with `--timestamps`: 0.87x the best rival, which doesn't restore timestamps.
- Zipping `incompressible` in memory is slower on all threads than on one.
- On Linux, unzipping `incompressible` and `media` is about a quarter slower with 16 threads than with 6 to 8.

| File | Content |
|---|---|
| [compare.jsonl](results/compare.jsonl) | fastzip against the best rivals; the most reliable comparison |
| [others-compare.jsonl](results/others-compare.jsonl) | fastzip against the fastest libraries of other languages |
| [others.jsonl](results/others.jsonl) | first round with all libraries of other languages |
| [RESULTS.md](results/RESULTS.md) | all Rust libraries; the "Unzip to disk" tables use an older, less reliable method |
| [cores.jsonl](results/cores.jsonl) | 1 to 8 cores |
| [tools.jsonl](results/tools.jsonl), [linux.txt](results/linux.txt) | other programs, Linux |

## Run it

Needs Python and Rust, and Git Bash on Windows.

```sh
python make_corpus.py   # downloads and builds the data sets, several GB
./build.sh              # builds every library
python compare.py       # fastzip against its best rivals
python run.py           # all libraries, about an hour
python report.py        # writes results/RESULTS.md

others/build.sh                          # fetches and builds the libraries of other languages (Windows)
python run.py --others                   # all of them
python compare.py --others               # fastzip against the fastest of them
```

More scripts, each explained at its top: `cores.py` (fewer cores), `tools.py` (other programs), `duel.py` (close cases), `linux.sh`, `page/build.py` (charts), `proof/` (compatibility and limits), `fuzz/`, and `spikes/` (early experiments).

## Data sets

| Set | Files | Size | Content |
|---|---:|---:|---|
| `silesia` | 12 | 212 MB | Silesia corpus: text, programs, images, database |
| `source` | 4,768 | 106 MB | CPython source code |
| `enwik8` | 1 | 100 MB | Wikipedia text |
| `logs` | 4 | 67 MB | Generated log files |
| `tiny` | 8,000 | 2 MB | Generated JSON files of about 260 bytes |
| `incompressible` | 10 | 58 MB | Random bytes |
| `media` | 8 | 72 MB | Photos, a video and an archive |
| `mixed` | 4,820 | 489 MB | `source` plus the Rust compiler |
| `foreign_*` | 4,820 | 489 MB | `mixed`, packed by 7-Zip, Info-ZIP, .NET and Windows tar |
| `database` | 1 | 1,056 MB | Generated SQLite database |
| `jar` | 25,142 | 157 MB | Kotlin compiler |
| `wheel` | 819 | 55 MB | numpy |
| `apk` | 973 | 26 MB | F-Droid app; in memory only |
| `docx` | 30 | 5 MB | Word document; in memory only |

## Method

- **Computer:** Intel i7-7820X (8 cores, 16 threads), 64 GB RAM, Windows 10. Input files were in the system's cache, and the work folder was excluded from Windows Defender.
- **Order:** one program at a time in random order. The numbers are medians of at least 2 runs per round.
- **Settings:** Deflate level 6 or the closest setting for other libraries, fastzip's default. Each library is built on its own, with pinned versions.
- **Parallel rivals:** libraries without their own threading run in a simple parallel loop over the files, marked `+rayon`.
- **Listing the files** is part of the time when zipping from disk. The tables here follow that. The older results in RESULTS.md, others.jsonl and most of compare.jsonl, including the 94 of 96, gave most other libraries a finished list, which made fastzip look slower.
- **Versions:** the tables for zipping from disk use fastzip after 0.1.1, with a faster folder search.
- **Warm-up:** Java, .NET and Node.js libraries get an untimed run first.
- **Checks:** unzipped files are compared with the originals, and written archives are read again with Python.
