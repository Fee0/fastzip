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
| `duel.py <set> <rounds> [minutes] [pause]` | unzipping to disk against `piz` and `ripzip` over many paired rounds, with an interval |
| `tools.py <zipflare.exe>` | whole programs: fastzip, Zipflare and 7-Zip |
| `levels.py <zipflare.exe>` | speed and size at the fastest, default and smallest level |
| `linux.sh` | fastzip and pigz on Linux |
| `linux_small.py [rounds] [sets]` | unzipping many small files on Linux, where disk times are steady |
| `proof/exchange.py [zipflare.exe]` | archives exchanged with 7-Zip, Info-ZIP, Windows tar, Explorer, .NET, PowerShell, Python and Zipflare |
| `proof/limits.py [folder]` | files over 4 GB, 70,000 files, and peak memory |
| `proof/interrupt.py` | Ctrl+C at different moments, and what is left behind |
| `fuzz/run.sh [seconds]` | fuzzing on Linux: any bytes, crafted indexes, and round trips checked by C libdeflate |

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

Archives for the unzip tests are written by Python's `zipfile` at level 6.

## Where fastzip stands (2026-12-28)

- **Libraries, Windows:** ahead of the best rival in 54 of 56 cases. The closest lead is 1.5%, reading `incompressible` in
  memory on all threads. The other two, unzipping `source` and `tiny` to disk on all threads, are decided by drive stalls of
  up to 2 s that hit every library, so `duel.py` measures them over many rounds (`results/duel.txt`, `results/duel.jsonl`):

  | Set | Conditions | Against `piz` | Against `ripzip` |
  |---|---|---:|---:|
  | `source` | 8 s pause before each program, 48 rounds | 1.33x (95% interval 1.14 to 1.57) | 1.07x (0.79 to 1.30) |
  | `source` | no pause, 56 rounds | 0.94x (0.86 to 0.99) | 0.94x (0.87 to 1.04) |
  | `tiny` | no pause, 20 rounds | 1.10x (0.96 to 1.25) | 1.20x (1.04 to 1.34) |

- **Behind in one case:** `source` without pauses, by about 6%.
  `source` was at 0.58x `ripzip` while threads took neighbouring batches of 64 files. Batches of 8 from 16 distant parts of
  the archive fixed most of that. Fewer threads, not reserving file sizes and another access mode made no difference.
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
- **Known weak spots:** zipping `incompressible` in memory is slower on all threads than on one (626 against 1,080 MB/s),
  and Linux unzips `incompressible` and `media` about a quarter slower with 16 threads than with 6 to 8.

## Method

- Each library is its own Cargo package with default features, so one crate cannot change another's `flate2` backend.
  Plain `--release`, no `target-cpu`. Versions are pinned in `adapters/*/Cargo.toml`.
- Four operations where the library offers them: unzip and zip in memory, unzip to and zip from disk
  with the library's own function. Deflate level 6 where there is a setting (`consus-zip` and `omnizip` have none).
- At least 3 timed runs (2 if they take over 15 s), repeated for 1.5 s when short. Tables show the median.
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
