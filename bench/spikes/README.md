# fastzip spikes (2026-12-28)

Three experiments done before writing fastzip, and a fourth one after it. Raw output is in `results/`. Speeds are MB/s of uncompressed data.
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

## 4. One foreign stream on several threads: works, but not worth it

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
- **Little to gain on disk:** fastzip's own archives have independent blocks, so they show the limit. On Windows, `enwik8`
  went from about 800 to 1,060 MB/s, 1.3x, because writing the file takes over. In memory it was 2.0 against 0.8 GB/s.
- **Not tried:** a decoder of our own that marks unknown bytes in one run, as `rapidgzip` does. The limit on disk stays.
