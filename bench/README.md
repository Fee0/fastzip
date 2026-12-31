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
| fastzip | **891** | **386** | **653** | **926** |
| `zip[zlib-ng]+rayon` | 152 | 221 | 131 | 52 |
| `zip+rayon` | 150 | 209 | 123 | 51 |
| `arcforge-zip+rayon` | 146 | 207 | 125 | 51 |
| `ripzip` | 147 | 185 | 125 | 54 |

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
| fastzip | **864** | **796** | **772** | **898** |
| `ldeflate` | 301 | 465 | 179 | 229 |
| `zip[zlib-ng]+rayon` | 166 | 537 | 154 | 53 |
| `zip+rayon` | 156 | 482 | 148 | 52 |
| `arcforge-zip+rayon` | 157 | 480 | 144 | 52 |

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
| fastzip | **132** | **115** | **118** | **137** |
| `zip[zlib-ng]` | 71 | 69 | 73 | 54 |
| `zip` | 68 | 75 | 72 | 53 |
| `rawzip+flate2[zlib-rs]` | 69 | 72 | 70 | 54 |
| `arcforge-zip` | 68 | 75 | 69 | 54 |
| `ldeflate` | 31 | 58 | 30 | 24 |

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
| **Zip:** fastzip | 913 | 346 | 672 | 824 |
| fastzip, level 1 | **2,443** | **502** | **1,330** | **2,601** |
| ISA-L level 1, our wrapper | 612 | 405 | 558 | 263 |
| ISA-L level 3, our wrapper | 529 | 360 | 485 | 247 |
| `klauspost/zip`, parallel loop (Go) | 215 | 228 | 189 | 66 |

**One thread, in memory**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| **Unzip:** fastzip | **1,320** | **672** | **1,465** | **1,121** |
| ISA-L, our wrapper | 762 | 467 | 735 | 641 |
| libdeflate, our wrapper | 754 | 577 | 668 | 610 |
| System.IO.Compression (.NET) | 558 | 332 | 600 | 445 |
| **Zip:** fastzip | 135 | 116 | 127 | 139 |
| fastzip, level 1 | 421 | **376** | **457** | **421** |
| ISA-L level 1, our wrapper | **438** | 241 | 344 | 323 |
| `zipfile-isal` (Python) | 268 | – | 267 | 316 |

**ZIP size in MB**

| Library | `mixed` | `jar` | `wheel` | `database` |
|---|---:|---:|---:|---:|
| fastzip | 158.6 | 57.7 | 15.6 | 437.1 |
| fastzip, level 1 | 182.3 | 65.1 | 18.5 | 482.1 |
| ISA-L level 1 | 184.3 | 61.9 | 18.7 | 509.4 |
| ISA-L level 3 | 177.7 | 61.2 | 17.9 | 485.2 |
| `zipfile-isal` | 178.3 | 61.2 | 18.0 | 485.5 |
| `klauspost/zip` | 169.3 | 58.9 | 16.7 | 479.3 |

## Summary

- **Unzipping, any language:** ahead in 15 of 16 comparisons, on all threads and on one. The exception is `jar` to disk on one thread: 0.93x ISA-L with our wrapper. The four comparisons to disk on one thread include no other Rust library.
- **Zipping on all threads:** ahead of every ZIP library to disk, and at level 1 also of ISA-L. In memory, `klauspost/zip` in our parallel loop is ahead on `jar` (we reach 0.91x).
- **Rust: fastest in 94 of 96 comparisons** with the best rival libraries on Windows, over two series of data sets. One was a tie: unzipping `incompressible` to disk on one thread.
- **Smallest leads:** data that can't be compressed (from 1.02x) and many small files, such as `jar` and `tiny` (from 1.1x).
- **Largest leads:** single large files, such as `database` (5x unzipping, 17x zipping), because most rivals keep one file on one thread.
- **ZIP size:** up to 10% smaller than the `zip` crate's. Only `tiny` is noticeably larger (6%), because each file carries an exact timestamp.
- **Fewer cores:** also ahead on 1, 2 and 4 cores.
- **Other programs:** at default level, faster than Zipflare and 7-Zip (`-mx1`) in every test on Windows but one, and 2.4x as fast as `pigz -6` with one text file on Linux. The exception, Zipflare unzipping `jar`, came from deleting files right before: with pauses in between, fastzip was 4x as fast there.

Where fastzip is weak:

- Zipping on one thread at the default level: ISA-L with our wrapper is 1.3 to 3.2 times as fast, and `zipfile-isal` up to 2.3 times, with ZIP files 6 to 20% larger. At level 1, with similar sizes, fastzip is ahead except for `mixed` in memory (0.96x).
- Zipping many small files such as `jar` on all threads: ISA-L with our wrapper is 1.2 times as fast to disk and 1.9 times in memory. At level 1, fastzip is ahead to disk and reaches 0.97x in memory.
- Zipping `logs`, which is very repetitive: slower than with fastzip 0.1.1 (0.7x to 0.9x), with an 8% smaller ZIP.
- Level 9 takes 4 to 6 times as long as the default level, for ZIP files about 2% smaller.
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
- **Listing the files** is part of the time when zipping from disk. The tables here follow that. The older results in RESULTS.md, others.jsonl and most of compare.jsonl gave most other libraries a finished list, which made fastzip look slower. In the 94 of 96, all zipping tests include it.
- **Versions:** all zipping tests use the code of fastzip 0.2.0, which has a faster folder search and the `zmash` compressor. For these, fastzip and the main Rust rivals were built with Rust 1.101. Unzipping hasn't changed since and wasn't measured again.
- **Warm-up:** Java, .NET and Node.js libraries get an untimed run first.
- **Checks:** unzipped files are compared with the originals, and written archives are read again with Python.
