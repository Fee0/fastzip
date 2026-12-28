//! Can one ordinary deflate stream be unpacked on several threads, using only sirocco's public decoder?
//! Usage: spike-parallel-inflate <corpus dir> [rounds]
//!
//! The stream is cut near every CHUNK bytes at a dynamic block header. Each piece is decoded twice, with two made-up
//! 32 KiB windows that differ in every byte: where both outputs agree the byte is real, elsewhere the pair of values
//! names the window position it was copied from. Real windows are then passed along and the gaps filled in parallel.
mod shared;
use shared::*;
use crc_fast::{CrcAlgorithm::Crc32IsoHdlc, checksum_combine, crc32_iso_hdlc};
use sirocco::{Format, inflate::Decoder};
use std::{io::Read, sync::Mutex, sync::atomic::{AtomicUsize, Ordering::Relaxed}, thread, time::Instant};


/// Two windows; `source` recovers the position from the two different bytes.
fn made_up_windows() -> [Vec<u8>; 2] {
    let a: Vec<u8> = (0..WINDOW).map(|i| i as u8).collect();
    let b = (0..WINDOW).map(|i| i as u8 ^ ((i >> 8) as u8 + 1)).collect();
    [a, b]
}
fn source(a: u8, b: u8) -> usize { ((a ^ b).wrapping_sub(1) as usize) << 8 | a as usize }

/// Output starts after WINDOW bytes. `b` was decoded up to `b.len`; from there on `a` is real.
struct Piece { a: Run, b: Option<Run> }

/// Decodes the blocks from bit `start` to bit `end`; fails unless a block ends exactly there.
fn decode(data: &[u8], start: usize, end: Option<usize>, first: bool, guess: usize) -> Option<Piece> {
    let phase = start % 8;
    let begin = start / 8 + (phase > 0) as usize;
    let stop = end.map_or(data.len(), |e| e / 8);
    let tail = end.map(|e| ending(data, e));
    let mut runs = vec![];
    for w in made_up_windows().iter().take(if first { 1 } else { 2 }) {
        let p = beginning(data, start, w);
        let mut run = Run::new(guess);
        run.feed(&p, false)?;
        runs.push(run);
    }
    let mut b = runs.pop();
    let mut a = if first { b.take()? } else { runs.pop()? };
    let mut stopped = first;
    let mut at = begin;
    while at < stop {
        let step = &data[at..(at + STEP).min(stop)];
        at += step.len();
        let last = at == stop && tail.is_none();
        a.feed(step, last)?;
        if !stopped {
            let b = b.as_mut()?;
            b.feed(step, last)?;
            stopped = b.len >= 2 * WINDOW && a.tail() == b.tail();
        }
    }
    if let Some(t) = &tail {
        a.feed(t, true)?;
        if !stopped { b.as_mut()?.feed(t, true)? }
    }
    a.done.then_some(Piece { a, b })
}

fn parallel<T: Send>(threads: usize, jobs: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new((0..jobs).map(|_| None).collect::<Vec<_>>()));
    thread::scope(|s| for _ in 0..threads.min(jobs) {
        s.spawn(|| loop {
            let i = next.fetch_add(1, Relaxed);
            if i >= jobs { break }
            let r = f(i);
            out.lock().unwrap()[i] = Some(r);
        });
    });
    out.into_inner().unwrap().into_iter().map(Option::unwrap).collect()
}

#[derive(Default)]
struct Stats { pieces: usize, redone: usize, second_run: f64, gaps: f64, ms: [f64; 4] }

fn inflate(data: &[u8], out: &mut [u8], threads: usize, chunk: usize) -> Option<(u32, Stats)> {
    let mut st = Stats::default();
    let t = Instant::now();
    let mut starts = vec![0];
    starts.extend(parallel(threads, data.len().div_ceil(chunk) - 1, |i| {
        let from = (i + 1) * chunk * 8;
        find_header(data, from, (from + chunk * 8).min(data.len() * 8))
    }).into_iter().flatten());
    st.ms[0] = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let guess = WINDOW + (chunk as f64 * out.len() as f64 / data.len() as f64 * 1.3) as usize;
    let mut found = parallel(threads, starts.len(), |i| decode(data, starts[i], starts.get(i + 1).copied(), i == 0, guess));
    st.ms[1] = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let mut pieces = vec![];
    let mut i = 0;
    while i < found.len() { // a piece fails if the next start was no real one: go on to the one after
        let (mut p, mut next) = (found[i].take(), i + 1);
        while p.is_none() {
            if next >= starts.len() { return None }
            next += 1;
            st.redone += 1;
            p = decode(data, starts[i], starts.get(next).copied(), i == 0, guess);
        }
        pieces.push(p?);
        i = next;
    }
    // Pass the real windows along, and hand out the output.
    let mut windows = vec![vec![0u8; WINDOW]];
    let (mut rest, mut slots) = (out, vec![]);
    for p in &pieces {
        let w = &windows.last()?[..WINDOW];
        let mut tail = p.a.tail().to_vec();
        if let Some(b) = &p.b {
            let from = p.a.len - WINDOW;
            for (k, x) in tail.iter_mut().enumerate().take(b.len.saturating_sub(from)) {
                let y = b.buf[from + k];
                if *x != y { *x = w[source(*x, y)] }
            }
        }
        windows.push(tail);
        let (slot, r) = rest.split_at_mut_checked(p.a.len - WINDOW)?;
        slots.push(Mutex::new(slot));
        rest = r;
    }
    if !rest.is_empty() { return None }
    st.ms[2] = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let sums = parallel(threads, pieces.len(), |i| {
        let (p, w, mut slot) = (&pieces[i], &windows[i][..WINDOW], slots[i].lock().unwrap());
        let a = &p.a.buf[WINDOW..p.a.len];
        slot.copy_from_slice(a);
        let mut gaps = 0;
        if let Some(b) = &p.b {
            let b = &b.buf[WINDOW..b.len];
            for ((s, a), b) in slot.chunks_mut(32).zip(a.chunks(32)).zip(b.chunks(32)) {
                if a.get(..b.len()) == Some(b) { continue }
                for ((s, &a), &b) in s.iter_mut().zip(a).zip(b) { 
                    let x = w[source(a, b.wrapping_add((a == b) as u8)) & (WINDOW - 1)];
                    *s = if a == b { a } else { x };
                    gaps += (a != b) as usize;
                }
            }
        }
        (crc32_iso_hdlc(&slot), slot.len(), gaps, p.b.as_ref().map_or(0, |b| b.len - WINDOW))
    });
    st.ms[3] = t.elapsed().as_secs_f64() * 1e3;
    let total: usize = sums.iter().map(|s| s.1).sum();
    st.pieces = pieces.len();
    st.gaps = sums.iter().map(|s| s.2).sum::<usize>() as f64 / total as f64;
    st.second_run = sums.iter().map(|s| s.3).sum::<usize>() as f64 / total as f64;
    Some((sums.iter().fold(0, |c, s| checksum_combine(Crc32IsoHdlc, c as u64, s.0 as u64, s.1 as u64) as u32), st))
}

fn sequential(data: &[u8], out: &mut [u8]) -> u32 {
    assert!(Decoder::new(Format::Deflate).decompress(data, out, true).unwrap().done);
    crc32_iso_hdlc(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rounds: usize = args.get(2).map_or(5, |r| r.parse().unwrap());
    let median = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
    for (set, name) in [("enwik8", "enwik8"), ("silesia", "mozilla"), ("silesia", "webster"), ("silesia", "nci"), ("logs", "app-0.log"), ("media", "python.tgz"), ("media", "trailer.mp4")] {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(format!("{}/{set}.zip", args[1])).unwrap()).unwrap();
        let i = (0..zip.len()).find(|&i| zip.by_index_raw(i).unwrap().name().unwrap().ends_with(name)).unwrap();
        let mut f = zip.by_index_raw(i).unwrap();
        let (len, crc) = (f.size() as usize, f.crc32());
        let mut data = vec![];
        f.read_to_end(&mut data).unwrap();
        let mb = len as f64 / 1e6;
        let mut want = vec![0; len];
        assert_eq!(sequential(&data, &mut want), crc);
        let configs: Vec<(usize, usize)> = [1, 4, 8, 16].iter().flat_map(|&t| [256usize, 512, 1024].map(|c| (t, c << 10))).collect();
        let (mut one, mut many, mut out) = (vec![], vec![vec![]; configs.len()], vec![0; len]);
        let mut stats = vec![];
        for round in 0..rounds {
            let t = Instant::now();
            assert_eq!(sequential(&data, &mut out), crc);
            one.push(t.elapsed().as_secs_f64());
            for k in 0..configs.len() {
                let k = (k * 7 + round) % configs.len();
                out.fill(0);
                let t = Instant::now();
                let (c, s) = inflate(&data, &mut out, configs[k].0, configs[k].1).expect("no result");
                many[k].push(t.elapsed().as_secs_f64());
                assert!(c == crc && out == want, "{name}: wrong output");
                if configs[k] == (8, 512 << 10) { stats.push(s) }
            }
        }
        let base = median(&mut one);
        println!("{name}: {mb:.0} MB, one thread {:.0} MB/s", mb / base);
        for (row, t) in [1, 4, 8, 16].iter().enumerate() {
            let cells: Vec<String> = (0..3).map(|c| { let m = median(&mut many[row * 3 + c]); format!("{:5.0} ({:.2}x)", mb / m, base / m) }).collect();
            println!("  {t:2} threads, pieces of 256 / 512 / 1024 KiB: {}", cells.join("  "));
        }
        if let Some(s) = stats.last() {
            println!("  8 threads, 512 KiB: {} pieces, {} redone, second run over {:.0}% of the output, {:.1}% gaps; ms: find {:.1}, decode {:.1}, chain {:.1}, fill {:.1}", s.pieces, s.redone, 100. * s.second_run, 100. * s.gaps, s.ms[0], s.ms[1], s.ms[2], s.ms[3]);
        }
    }
}
