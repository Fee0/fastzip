# Benchmarks

fastzip compared with more than 30 other Rust ZIP libraries, and with Zipflare, 7-Zip and pigz.

## fastzip against other libraries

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
| fastzip | **780** | **321** | **634** | **697** |
| `arcforge-zip+rayon` | 161 | 264 | 138 | 54 |
| `zip+rayon` | 161 | 265 | 136 | 53 |
| `zip[zlib-ng]+rayon` | 166 | 260 | 140 | 53 |
| `ripzip` | 157 | 186 | 130 | 55 |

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

## Summary

- **Fastest in 94 of 96 comparisons** with the best rival libraries on Windows, over two series of data sets. One was a tie: unzipping `incompressible` to disk on one thread.
- **Smallest leads:** data that can't be compressed (from 1.02x) and many small files, such as `jar` and `tiny` (from 1.1x).
- **Largest leads:** single large files, such as `database` (5x unzipping, 13x zipping), because most rivals keep one file on one thread.
- **ZIP size:** up to 6.5% smaller than the `zip` crate's. Only `tiny` is 8% larger, because each file carries an exact timestamp.
- **Fewer cores:** also ahead on 1, 2 and 4 cores.
- **Other programs:** at default level, faster than Zipflare and 7-Zip (`-mx1`) in every test on Windows, and 2.1x as fast as `pigz -6` with one text file on Linux.

Where fastzip is weak:

- Reading `docx` in memory on all threads: 0.91x the best rival.
- Unzipping `tiny` with `--timestamps`: 0.87x the best rival, which doesn't restore timestamps.
- Zipping `incompressible` in memory is slower on all threads than on one.
- On Linux, unzipping `incompressible` and `media` is about a quarter slower with 16 threads than with 6 to 8.

| File | Content |
|---|---|
| [compare.jsonl](results/compare.jsonl) | fastzip against the best rivals; the most reliable comparison |
| [RESULTS.md](results/RESULTS.md) | all libraries; the "Unzip to disk" tables use an older, less reliable method |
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
- **Checks:** unzipped files are compared with the originals, and written archives are read again with Python.
