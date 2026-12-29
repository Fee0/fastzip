# fastzip spikes (2026-12-28)

Three experiments done before writing fastzip, and two on large files after it. Raw output is in `results/`. Speeds are MB/s of uncompressed data.
Machine as in [../README.md](../README.md); output went to the Defender-excluded `work/`.

    cd codec && CMAKE_GENERATOR=Ninja cargo build --release --ignore-rust-version --target-dir ../../target
    ../../target/release/spike-codec join|ship|duel|enc|small|dec ../../corpus
    python compat/compat.py [path to zipflare.exe]
    cd files && cargo build --release --target-dir ../../target
    ../../target/release/spike-files ../../corpus ../../work tiny 5

## 1. Codec: use `sirocco` (pure Rust) for both directions

1 MiB independent blocks, 16 threads, median of 11 interleaved rounds, no CRC or I/O. Percentages: output size against
whole-file zlib-rs 6, which is what the `zip` crate writes. Run-to-run differences of 5-10% are normal here.

| Codec | Silesia | enwik8 | source | logs | Joins blocks | `unsafe` uses |
|---|---:|---:|---:|---:|---|---|
| **sirocco 7** | 820 (-0.2%) | 564 (-0.4%) | 772 (-0.8%) | 995 (-2.1%) | yes | 1 |
| sirocco 6 | 845 (+0.2%) | 622 (-0.2%) | 810 (-0.5%) | 1,084 (+1.1%) | yes | 1 |
| zflate 5 | 1,043 (+0.7%) | 811 (+0.4%) | 833 (+0.1%) | 1,316 (+4.5%) | with our patch | 156 |
| zflate 6 | 775 (-1.8%) | 573 (-0.5%) | 622 (-1.2%) | 841 (-5.3%) | with our patch | 156 |
| deflate-turbo 6 | 718 (-1.8%) | 544 (-0.6%) | 631 (-1.2%) | 870 (-6.1%) | yes | 0 |
| zenflate 6 | 662 (-1.8%) | 504 (-0.5%) | 685 (-1.2%) | 843 (-5.3%) | yes | 0 |
| zlib-rs 6 | 650 (+0.3%) | 523 (+0.3%) | 577 (0.0%) | 718 (+0.3%) | yes | not counted |
| libdeflate_nrp 6 | 424 (-1.8%) | 319 (-0.5%) | 384 (-1.2%) | 506 (-5.3%) | no | 0 |
| C libdeflate 5 | 897 (-0.8%) | 690 (0.0%) | 794 (-0.3%) | 1,104 (+2.0%) | no | C |
| C libdeflate 6 | 829 (-1.8%) | 668 (-0.5%) | 767 (-1.2%) | 903 (-5.3%) | no | C |

- **Pass mark, set beforehand:** within 10% of C libdeflate's speed, output at most 0.5% larger than zlib-rs 6 (on Silesia,
  enwik8, source). zflate 5 passes against block-wise zlib-rs. sirocco 6 is borderline: 88-90% of libdeflate 5 on enwik8 in
  two runs, 94% or more elsewhere. Against whole-file zlib-rs, zflate 5 misses the size limit on Silesia and badly on logs.
- At the very same output size C libdeflate stays ahead: zflate 6 was 7-19% slower than libdeflate 6.
- **Why sirocco 7 as the default:** never larger than the `zip` crate's deflate data on any of the six sets, no patch, hardly any `unsafe`.
- zflate 5 is the faster choice where size matters less. `vendor/zflate` is 1.2.0 plus `deflate_compress_piece`
  (`vendor/zflate-joinable.patch`), kept for the experiment only.
- **Correctness:** sirocco and zflate at levels 1-9 and four block sizes, on all six sets: the joined stream decodes with C
  libdeflate and zlib-rs, and each piece plus `03 00` with sirocco. No failure.
- **Block size:** 64 KiB blocks cost 3-4% in size on Silesia and enwik8; 4 MiB instead of 1 MiB saves about 0.2%.
- **Decoding, one thread:** sirocco 1,560 on Silesia, zflate 1,350, C libdeflate 1,054, zlib-rs 621.
- Tiny files, one reused compressor: sirocco 45, zenflate 33, zflate 28, zlib-rs 21.
- Random bytes still compress at only 49-102, so early detection stays worthwhile.

## 2. Compatibility: everything planned is readable

11 kinds of archive, each extracted and compared, with no errors or warnings: 7-Zip, Info-ZIP unzip, Windows `tar`, .NET,
Python, Zipflare, and Explorer's zip code (driven through its COM interface, not by hand).

- Covers joined blocks, stored blocks inside a stream, empty files, Zip64, data descriptors and entries out of order.
- **Index:** put it between the last entry and the central directory, as Zipflare does. An extra field also reads
  fine but holds at most 64 KB, about 16,000 blocks or 16 GB.
- **Zip64:** mark only the values that do not fit. 7-Zip rejects an archive whose end record marks everything.
- Not tested: real archives over 4 GB or 65,535 entries, macOS.

## 3. File creation: about 10,000 files/s, and tricks do not help

8,000 tiny files, median of 5 rounds in changing order:

| Way | Threads | Files/s |
|---|---:|---:|
| Plain `File::create` | 1 / 4 / 8 / 16 / 32 | 4,663 / 9,410 / 7,785 / 9,934 / 10,636 |
| `NtCreateFile` relative to the directory | 8 / 16 | 11,690 / 8,246 |
| One directory per thread | 8 / 16 | 11,435 / 8,659 |
| Closing on other threads | 16 | 9,317 |
| Temp file, then rename | 16 | **5,482** |

- Ranges overlap widely (typically 6,000-12,000), so apart from too few threads and temp-and-rename no difference is established.
- On `source` the same way of writing varied between 1,000 and 10,000 files/s, and deleting slowed down with it. With files
  cut to 256 bytes it stayed near 10,000, so it depends on the amount of data (106 MB per run). Neutral file names changed
  nothing. **The cause is not established:** SSD write-back and programs watching the folder (an IDE was running) both fit.
- So methods cannot be compared on full-size `source` here, and the `source` disk rows in `../results/RESULTS.md` probably
  contain such stalls too.

## 4. One foreign stream on several threads, first version: correct, but too slow

    cd parallel-inflate && cargo build --release --target-dir ../../target
    ../../target/release/spike-parallel-inflate ../../corpus 7
    python ceiling.py

Large files in archives from other programs are one deflate stream, which fastzip unpacks on one thread. The idea: cut the
stream at block headers, decode each piece twice with `sirocco` after two different made-up 32 KiB windows, and use the
differences to see which bytes come from the real window. This needs no decoder of our own.

- **Correct:** byte-identical output for 7 files with 1 to 16 threads and three piece sizes. Every piece is checked to end
  exactly where the next one starts.
- **Pass mark, set beforehand:** 2x one thread on `enwik8`, including CRC, and never below 0.9x. **Missed on both counts.**

  | File | One thread, MB/s | Best on 8 threads | Best on 16 threads |
  |---|---:|---:|---:|
  | `enwik8` | 1,369 | 0.92x | 1.30x |
  | `mozilla` | 1,122 | 1.37x | 1.94x |
  | `webster` | 1,605 | 0.70x | 0.80x |
  | `nci` | 3,232 | 0.28x | 0.28x |
  | `app-0.log` | 2,385 | 0.26x | 0.25x |

- **Why:** in text, copies of copies reach back to the unknown window for a whole piece, so the second run covers 99% of
  the output and 19 to 66% of all bytes must be filled in. `sirocco` on one thread is hard to beat with that much extra work.
  Files that hardly compress have few dynamic block headers and did worse still.
- Section 5 improves on this, and shows that the disk is less of a limit than it seemed here.

## 5. One foreign stream on several threads, second version: worth it for large files

Built into fastzip on 2026-12-29. Tuning there showed that small files lose, not highly compressible ones: large ones up to a ratio of 10.7 gained.

    cd large-file && cargo build --release --target-dir ../../target
    ../../target/release/spike-large-file stages ../../corpus ../../work/large ../../../target/release/fastzip.exe
    ../../target/release/spike-large-file write ../../corpus ../../work/large 1000 3
    cd ../parallel-inflate && cargo build --release --target-dir ../../target && python make_big.py <folder>
    ../../target/release/own-decoder ../../work/pi 5 pmt <folder>/big.zip=big.tar ../../corpus/enwik8.zip=enwik8

**Today's route has little left to gain** (`large-file-stages-*.txt`): decoding `enwik8` takes 86 ms, unpacking it to disk
90 ms with 3 threads. 16 threads take 106 ms. Starting the program costs 15 ms on Windows, 3 on Linux.

**Writing one large file** (`large-file-write-*.txt`): more threads do not help ordinary writes. 1 GB reaches 2,980 MB/s on
Windows with one thread, and 3,830 through a mapped file with 16. Linux: 3,760 and 4,690. Unbuffered writing is slower on both.

**Order matters on Windows:** a piece written far past the end so far makes NTFS fill the space before it. Pieces written as
they finish came to 1,200-1,350 MB/s, written strictly in order to 2,160-2,230. fastzip writes its own archives as they finish too.

Ways to decode, all in a pipeline that fills gaps as soon as the window is known, against one thread in memory (`enwik8`, 16 threads):

| Way | Best |
|---|---:|
| First version, section 4 | 1.30x |
| `tokens`: decode to copy commands in parallel, one thread copies | 1.07x |
| `markers`: our own decoder, unknown bytes marked in 16-bit values | 1.9x at best, varies a lot |
| **`pairs`: `sirocco` twice as in section 4, gaps filled through a table** | **1.8-2.0x** |

Our decoder is about four times slower than `sirocco` on one thread, so running `sirocco` twice wins. AVX2 and BMI2 changed little.

`pairs`, 1 MiB pieces, 8 threads, written in order, against today's fastzip to disk (`parallel-inflate-*.txt`):

| File | Ratio | Deflated | In memory | To disk |
|---|---:|---:|---:|---:|
| `big.tar`, 418 MB | 3.1 | 135 MB | 2.0-2.1x | **1.72x**, Linux 1.77x |
| `enwik8`, 100 MB, from Python, 7-Zip and Windows PowerShell | 2.7 | 35-37 MB | 2.0x | 1.2-1.3x, Linux 1.77x |
| `mozilla`, 51 MB | 2.6 | 19 MB | 3.0x | 1.24x (1.67x with 512 KiB pieces) |
| `webster`, 41 MB | 3.4 | 12 MB | 1.6x | 0.92x |
| `nci`, 34 MB | 10.7 | 3 MB | 0.44x | 0.78x |
| `app-0.log`, 17 MB | 7.6 | 2 MB | 0.20x | 0.55x |
| `python.tgz`, `trailer.mp4` | 1.0 | 15-29 MB | 0.1-0.2x | 0.2-0.4x |

- Output was byte-identical in every run, for all files, ways, thread counts and piece sizes.
- **When to use it:** at least 16 MB deflated and a ratio between about 1.5 and 5, with 8 threads. Otherwise today's route.
  These limits come from only seven files and need checking on others.
- **Mapped file:** up to 1.9x with 16 threads on Windows, but only 1.5x with 8, and slower than ordered writes on Linux.
  A write error there is a crash instead of an error value. Not worth it.
- **With an index from an earlier run** (block starts and 32 KiB each), unpacking in memory reaches 2.7-3.7x with 8 threads and
  3.8-4.1x with 16. That only helps when the same archive is unpacked again.
- Kinder than reality: buffers are reused between runs, and the whole output is kept in memory. Not tested: Java's archives.
