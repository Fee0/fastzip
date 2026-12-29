# Rust ZIP library benchmark

Measures how fast Rust libraries unzip and zip the same data. Results: [results/RESULTS.md](results/RESULTS.md).

    python make_corpus.py        # downloads about 200 MB, builds corpus/
    ./build.sh                   # one release build per library (Git Bash on Windows)
    python run.py                # about 60 min, one job at a time; appends to results/results.jsonl
    python run.py --noisy --seed 1   # repeat multi-threaded and noisy cases
    python report.py

More scripts, all for fastzip itself:

| Script | What it does |
|---|---|
| `compare.py` | fastzip and its best rival libraries, taking turns in random order; the fairest speed comparison |
| `duel.py <set> <rounds> [minutes] [library:variant,...]` | unzipping to disk against `piz` and `ripzip`, or the named libraries, over many paired rounds, with an interval |
| `versions.py <folder> <rounds> <old.exe> <new.exe>` | two builds of fastzip, unzipping large files to disk, over paired rounds |
| `cores.py [rounds] [sets] [ops]` | fastzip and a rival limited to fewer processor cores (Windows) |
| `page/build.py` | the page with charts, from the stored results; `page/compat.py` checks which library reads which archive |
| `tools.py <zipflare.exe>` | whole programs: fastzip, Zipflare and 7-Zip |
| `levels.py <zipflare.exe>` | speed and size at the fastest, default and smallest level |
| `linux.sh` | fastzip and pigz on Linux |
| `linux_small.py [rounds] [sets]` | unzipping many small files on Linux, where disk times are steady |
| `proof/exchange.py [zipflare.exe]` | archives exchanged with 7-Zip, Info-ZIP, Windows tar, Explorer, .NET, PowerShell, Python and Zipflare |
| `proof/limits.py [folder]` | files over 4 GB, 70,000 files, and peak memory |
| `proof/interrupt.py` | Ctrl+C at different moments, and what is left behind |
| `fuzz/run.sh [seconds]` | fuzzing on Linux: any bytes, crafted indexes, split streams, and round trips checked by C libdeflate |

## Test sets

| Set | Files | Size | Content |
|---|---:|---:|---|
| silesia | 12 | 212 MB | Silesia corpus: text, binaries, database, medical images |
| source | 4,768 | 106 MB | CPython 3.13.1 source tree |
| enwik8 | 1 | 100 MB | One large text entry; shows who can parallelise inside an entry |
| logs | 4 | 67 MB | Synthetic log lines, very compressible |
| tiny | 8,000 | 2 MB | Synthetic JSON records of about 260 bytes; per-entry overhead |
| incompressible | 10 | 58 MB | Random bytes, stored in the archive for unzip tests |
| media | 8 | 72 MB | Photos from Wikimedia Commons, the Sintel trailer and a .tgz; already compressed, but real |
| mixed | 4,820 | 489 MB | `source` plus the Rust 1.89 compiler: thousands of small files beside two of 150 and 186 MB |
| foreign_* | 4,820 | 489 MB | the files of `mixed`, packed by 7-Zip, Info-ZIP, .NET Framework and Windows tar; unzip only |
| database | 1 | 1,056 MB | generated SQLite shop database with indexes, random keys and real text |
| jar | 25,142 | 157 MB | the Kotlin compiler jar, as published |
| wheel | 819 | 55 MB | the numpy wheel, as published |
| apk, docx | 973, 30 | 26, 5 MB | the F-Droid app and a Word document, as published; read in memory only |

Archives for the unzip tests are written by Python's `zipfile` at level 6, except `foreign_*` and the published ones.

## Where fastzip stands (2026-12-28)

- **Libraries, Windows:** ahead of the best rival in 55 of 56 cases and even in one: unzipping `incompressible` to disk on
  one thread. The closest lead is 1.5%, reading `incompressible` in memory on all threads (`results/compare.jsonl`).
- **Close cases** have 25 rounds in `duel.py` (`results/duel.txt`). Ahead means that the whole 95% interval is above 1.0,
  even that the estimate is at least 0.95x and the interval includes 1.0. Both rules were set before measuring.

  | Unzipping to disk | Against | Speed | 95% interval |
  |---|---|---:|---:|
  | `source`, all threads | `piz` | 1.26x | 1.17 to 1.34 |
  | | `ripzip` | 1.29x | 1.25 to 1.31 |
  | `tiny`, all threads | `piz` | 1.11x | 1.10 to 1.14 |
  | | `ripzip` | 1.21x | 1.19 to 1.24 |
  | `incompressible`, one thread | `zip` | 1.01x | 0.97 to 1.07 |
  | | `zip[miniz_oxide]` | 1.02x | 0.96 to 1.06 |
  | `incompressible`, all threads | `zip[zlib-ng]` + rayon | 1.10x | 1.07 to 1.12 |
  | | `arcforge-zip` + rayon | 1.09x | 1.06 to 1.11 |

  `compare.py`, with 3 rounds, showed 0.91x for `incompressible` on one thread.
- **With `--timestamps`**, unzipping `tiny` on all threads is at 0.87x the best rival, none of which restore timestamps.
- **Timestamps:** fastzip restores them only on request, like every library here. `fastzip[timestamps]` measures that.
- **`zip-codec`** counts as multi-threaded for unzipping to disk, as its async runtime keeps 7 threads busy there.
- **Libraries, Linux, many small files (`results/linux.txt`):** against the best rival: `tiny` one 1.13x `zip-codec`, `tiny` all 1.29x `piz+rayon`,
  `source` one 1.44x `zip-codec`, `source` all 1.35x `ripzip`. `ripunzip` failed once on `source` with an "Invalid local file header" error.
- **Programs, Windows:** ahead of Zipflare and 7-Zip in all 21 cases of `tools.py` (measured before the new work split), at default level against `-mx1` for 7-Zip.
  The lead over Zipflare for zipping `enwik8` and `logs` was confirmed with pauses between the runs.
- **Other levels (`results/levels.txt`):** Zipflare's level 1 is 9% faster on `silesia`, but its output is 22% larger.
  Its level 9 is 1% smaller there and takes twice as long. On `source`, fastzip is faster and smaller at every level.
- **pigz, Linux:** one 100 MB text file at 567 MB/s against 265 for `pigz -6`, output 0.4% larger.
- **Size against the `zip` crate:** 0.03% to 2% smaller, `media` equal, `tiny` 8% larger, because each file carries
  an exact timestamp.
- **One large file on Windows:** if exactly one file of 64 MiB or more is unpacked from fastzip's own archive, or a stored one, its
  blocks are written strictly in order (`results/versions-windows.txt`). Against the build before that, with 95% intervals:
  418 MB file 1.10x with 4 threads (1.05 to 1.14) and 1.14x with 16 (1.05 to 1.18); `enwik8` 1.19x (1.10 to 1.29) and 1.20x (1.15 to 1.46);
  stored `enwik8` 1.27x (1.17 to 1.33) and 1.39x (1.29 to 1.44). Peak memory is about 10 MB higher. Four large files at once were slower
  in order (0.93x), and medium files and Linux did not gain, so those keep writing blocks as they finish.
- **One large file from another program** is unpacked by several threads (`results/split-windows.txt`, `results/split-linux.txt`), if its
  stream is at least 16 MB, holds over half of the compressed bytes, has a ratio of 1.25 to 16, and there are 6 or more threads,
  or 4 on at least 4 real cores (not on macOS). With 4 threads, unzipping `database` to disk on Windows got 1.29x faster on 4 real cores (95% interval 1.28 to 1.31)
  and stayed the same on 2 cores with 4 threads, where splitting would cost 15%. On Linux with 4 real cores: 1.04x to disk, within noise, and 1.15x when checking.
  Unpacking to disk with 16 threads, Windows and Linux: 418 MB file 1.69x and 1.56x, `enwik8` 1.32x and 1.40x, 268 MB of logs 1.91x and 1.05x,
  `mozilla` 1.23x and 1.24x. Checking without writing: 418 MB file 2.2x and 2.6x, `enwik8` 1.6x and 1.9x. A 4.6 GB file on Windows takes 2.1 s
  instead of 4.4 s. Peak memory for a 379 MB file with 16 threads is about 90 MB when writing and 150 MB when checking.
  Streams without dynamic block headers, such as level 1 of zlib-ng, cannot be split. Noticing that costs 2-6%.
- **Known weak spots:** zipping `incompressible` in memory is slower on all threads than on one (626 against 1,080 MB/s),
  and Linux unzips `incompressible` and `media` about a quarter slower with 16 threads than with 6 to 8.

## The sets added on 2026-12-29

`compare.py --against`, 3 to 5 rounds, rivals chosen by their speed on the older sets (the last 40 lines of `results/compare.jsonl`).

- **Ahead of the best rival in 39 of 40 cases**, median 1.77x. Behind in one: reading `docx` in memory on all threads, 0.91x `rawzip+libdeflater`.
- **The packing tool does not slow fastzip down:** unzipping the same files to disk ran at 738 MB/s for Python's archive and 860 to 1,078 for the others.
- **`database`:** 5.1x to disk and 12.7x zipping from disk, as the rivals there keep one file on one thread. The ZIP is 6.5% smaller than the `zip` crate's.
- **`jar`** is the closest set: 1.09x to 1.54x.
- fastzip and 20 of 27 other libraries read all eight new archives. `eazip`, `munzip`, `piz`, `stream-unzip`, `astral_async_zip`, `unzipper` and
  `zip-codec` refuse or misread at least one. Our adapters for `unzipper` and `zip-codec` cannot try every set, and `piz` has no
  disk results where archives contain folder entries.
- `tools.py` unzips `mixed` at 346 MB/s from fastzip's own archive. With pauses it is 876, against 760 for Python's: the script deletes folders right before timing.

## Method

- Each library is its own Cargo package with default features, so one crate cannot change another's `flate2` backend.
  Plain `--release`, no `target-cpu`. Versions are pinned in `adapters/*/Cargo.toml`.
- Four operations where the library offers them: unzip and zip in memory, unzip to and zip from disk
  with the library's own function. Deflate level 6 where there is a setting (`consus-zip` and `omnizip` have none).
- At least 3 timed runs (2 if they take over 15 s), repeated for 1.5 s when short. Tables show the median.
- Unzipping to disk always takes 3 runs with pauses of 3 s, into new folders. Those are deleted only between rounds,
  followed by 30 s of waiting. Until the evening of 2026-12-28 they were deleted right before the next timed run, which makes
  NTFS stall for up to 2 s: with fastzip on `source`, 12 of 20 runs were free of stalls that way, 20 of 20 after 30 s of
  waiting. By the old method fastzip was at 0.94x `ripzip` and `piz` on `source`. `duel.py`, `compare.py` and `run.py` use the
  new method, but the "Unzip to disk" tables in `results/RESULTS.md` and all of `tools.py` still come from the old one.
- Unzipped content is checked against the originals, and written archives are re-read with Python's `zipfile`.
- Readers that return a stream are drained in 64 KiB pieces; those that return a `Vec` are used that way.
- `rawzip` and `tinyzip` leave compression to the caller, so their speed is mostly that of the codec they are
  paired with here. This `tinyzip` pairing does not check CRCs; the `rawzip` ones do.
- Rayon variants of `rawzip` and `piz` are loops written here (for `piz`, following its README).
- `munzip`, `s-zip` and `unzipper` only read files, so their in-memory unzip includes reading a cached file.

- fastzip hands out entries over 1 MiB in pieces and smaller ones at once.

`ldeflate`, `fastzip` and the `media` set were added on 2026-12-28, in one pass each, so `results/RESULTS.md`
compares runs from different times. Where that matters, trust `results/compare.jsonl`.
Programs take turns in random order, because with a fixed order some results depended on which program ran before.
The experiments that prepare fastzip are in [spikes/](spikes/README.md).

## zlib-ng on Windows

With the Visual Studio generator, the `cmake` crate drops `/O2`, and zlib-ng is built unoptimised: writing `logs`
ran at 22 MB/s instead of 87. `build.sh` uses Ninja to avoid this. Anyone enabling `zip`'s zlib-ng feature with MSVC should check.

## Not benchmarked

| Crate | Reason |
|---|---|
| `libarchive2` 0.2.1 | Does not compile with MSVC (type mismatch in its own code) |
| `unzip-rs` 0.2.0 | Its 2019 C build fails with MSVC |
| `streaming-zip` 0.5.0, `zip-rs` 0.1.1 | Unix only |
| `compress-tools` | Needs a system libarchive |
| `hayazip` | Not on crates.io |
| `zip_next`, `zip-extract`, `zip-extensions`, `zipcrawl`, `simple-zip`, `zip-lzma` | Wrappers or old forks of `zip` |
| `rc-zip` | Measured through its I/O layers `rc-zip-sync` and `rc-zip-tokio` |
| `zip-core`, `zip_structs`, `zip-framing`, `znippy-zip-core` | Parsing only; no decompression of their own |
| `zipit` | Store only, no deflate |
| `hatchzip` | Command-line tool that destroys its input archive |
| `rustfs-zip` | Refuses the ZIP format despite its name |
| `exav-unpack`, `alice-zip`, `jflib-compress` | Malware scanner, codec collections; not ZIP libraries |
| `exarch-core` 0.15 | Needs Rust 1.100; 0.8.0 is measured instead |

## Machine and limits

- Intel i7-7820X (8 cores, 16 threads), 64 GB RAM, Windows 10, Rust 1.99, balanced power plan, one machine only.
- Disk tests ran with `work/` and `corpus/` excluded from Windows Defender. In-memory tests ran without exclusions.
  Results from before the exclusion are in `results/defender-on/`. Median speedup from excluding, across libraries:
  unzip `tiny` 3.2x parallel and 1.5x single-threaded, unzip `source` 1.9x and 1.2x; every other disk case within about 6%.
- Parallel unzip of `source` and `incompressible` stays noisy (typical interquartile range 60-75% of the median),
  so small differences there mean nothing.
- Input files were in the OS cache, so these are not cold-disk numbers. Memory was only measured for fastzip (`proof/limits.py`).
