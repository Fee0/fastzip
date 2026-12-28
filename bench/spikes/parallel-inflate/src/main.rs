//! Can one ordinary deflate stream be unpacked on several threads, using only sirocco's public decoder?
//! Usage: spike-parallel-inflate <corpus dir> [rounds]
//!
//! The stream is cut near every CHUNK bytes at a dynamic block header. Each piece is decoded twice, with two made-up
//! 32 KiB windows that differ in every byte: where both outputs agree the byte is real, elsewhere the pair of values
//! names the window position it was copied from. Real windows are then passed along and the gaps filled in parallel.
use crc_fast::{CrcAlgorithm::Crc32IsoHdlc, checksum_combine, crc32_iso_hdlc};
use sirocco::{Format, inflate::Decoder};
use std::{io::Read, sync::Mutex, sync::atomic::{AtomicUsize, Ordering::Relaxed}, thread, time::Instant};

const WINDOW: usize = 32 << 10;
const STEP: usize = 64 << 10; // compressed bytes between checks whether the second run can stop

/// Bits, least significant first.
#[derive(Default)]
struct Bits { bytes: Vec<u8>, len: usize }
impl Bits {
    fn put(&mut self, value: u64, n: usize) {
        for i in 0..n {
            if self.len % 8 == 0 { self.bytes.push(0) }
            *self.bytes.last_mut().unwrap() |= ((value >> i & 1) as u8) << (self.len % 8);
            self.len += 1;
        }
    }
}

/// Deflate data that outputs `window` and ends at bit `phase` of its last byte.
fn preamble(window: &[u8], phase: usize) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(0, 8); // stored block, padded to a byte
    b.put(window.len() as u64, 16);
    b.put(!window.len() as u64 & 0xffff, 16);
    b.bytes.extend_from_slice(window);
    b.len += 8 * window.len();
    if phase % 2 == 1 { // an empty dynamic block of 91 bits: literal 0 and end-of-block have 1-bit codes
        b.put(0b100, 3); b.put(0, 10); b.put(14, 4);
        for i in 0..18 { b.put((i == 2 || i == 17) as u64, 3) } // code lengths 18 and 1 are used
        b.put(0, 1); b.put(1, 1); b.put(127, 7); b.put(1, 1); b.put(106, 7); b.put(0, 1); b.put(0, 1);
        b.put(1, 1);
    }
    while b.len % 8 != phase { b.put(0b010, 10) } // empty fixed blocks of 10 bits
    b.bytes
}

/// Two windows; `source` recovers the position from the two different bytes.
fn made_up_windows() -> [Vec<u8>; 2] {
    let a: Vec<u8> = (0..WINDOW).map(|i| i as u8).collect();
    let b = (0..WINDOW).map(|i| i as u8 ^ ((i >> 8) as u8 + 1)).collect();
    [a, b]
}
fn source(a: u8, b: u8) -> usize { ((a ^ b).wrapping_sub(1) as usize) << 8 | a as usize }

/// Buffers are kept between pieces and rounds, so page faults are left out: slightly too kind to this method.
static BUFFERS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
fn take_buffer(len: usize) -> Vec<u8> {
    let mut b = BUFFERS.lock().unwrap().pop().unwrap_or_default();
    if b.len() < len { b.resize(len, 0) }
    b
}
impl Drop for Run { fn drop(&mut self) { BUFFERS.lock().unwrap().push(std::mem::take(&mut self.buf)) } }

struct Run { decoder: Box<Decoder>, buf: Vec<u8>, len: usize, done: bool }
impl Run {
    fn new(guess: usize) -> Self { Run { decoder: Box::new(Decoder::new(Format::Deflate)), buf: take_buffer(guess), len: 0, done: false } }
    fn feed(&mut self, mut input: &[u8], last: bool) -> Option<()> {
        if self.done { return None }
        loop {
            let p = self.decoder.decompress(input, &mut self.buf, last).ok()?;
            self.len += p.output.len();
            let full = p.full;
            input = &input[p.consumed..];
            if p.done { self.done = true; return input.is_empty().then_some(()) }
            if full { let n = self.buf.len() * 2; self.buf.resize(n, 0) } else if input.is_empty() { return Some(()) }
        }
    }
    fn tail(&self) -> &[u8] { &self.buf[self.len - WINDOW..self.len] }
}

/// Output starts after WINDOW bytes. `b` was decoded up to `b.len`; from there on `a` is real.
struct Piece { a: Run, b: Option<Run> }

/// Decodes the blocks from bit `start` to bit `end`; fails unless a block ends exactly there.
fn decode(data: &[u8], start: usize, end: Option<usize>, first: bool, guess: usize) -> Option<Piece> {
    let phase = start % 8;
    let begin = start / 8 + (phase > 0) as usize;
    let stop = end.map_or(data.len(), |e| e / 8);
    let tail = end.map(|e| { // the bits left over, then an empty final block
        let r = e % 8;
        let v = (0b011u32 << r) | if r > 0 { data[e / 8] as u32 & ((1 << r) - 1) } else { 0 };
        v.to_le_bytes()[..(r + 10).div_ceil(8)].to_vec()
    });
    let mut runs = vec![];
    for w in made_up_windows().iter().take(if first { 1 } else { 2 }) {
        let mut p = preamble(w, phase);
        if phase > 0 { *p.last_mut().unwrap() |= data[start / 8] >> phase << phase }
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

fn peek(data: &[u8], bit: usize) -> u64 {
    let i = bit / 8;
    let v = match data.get(i..i + 8) {
        Some(s) => u64::from_le_bytes(s.try_into().unwrap()),
        None => { let mut s = [0; 8]; let r = &data[i.min(data.len())..]; s[..r.len()].copy_from_slice(r); u64::from_le_bytes(s) }
    };
    v >> (bit % 8) // at least 57 bits
}

/// First plausible block header in the range. Tests 44 positions at once for the three header bits and both counts.
fn find_header(data: &[u8], from: usize, to: usize) -> Option<usize> {
    let mut at = from;
    while at < to {
        let v = peek(data, at);
        let too_many = |v: u64| v & v >> 1 & v >> 2 & v >> 3;
        let mut hits = !v & !(v >> 1) & v >> 2 & !too_many(v >> 4) & !too_many(v >> 9) & ((1 << 44) - 1);
        while hits > 0 {
            let b = at + hits.trailing_zeros() as usize;
            if is_header(data, b) { return (b < to).then_some(b) }
            hits &= hits - 1;
        }
        at += 44;
    }
    None
}

/// Kraft sums of four 3-bit code lengths at once.
static KRAFT: [u16; 4096] = {
    let (mut t, mut i) = ([0; 4096], 0);
    while i < 4096 {
        let mut k = 0;
        while k < 12 { let l = i >> k & 7; if l > 0 { t[i] += 128 >> l } k += 3; }
        i += 1;
    }
    t
};

/// Is there a plausible, not final, dynamic block header here?
fn is_header(data: &[u8], at: usize) -> bool {
    let v = peek(data, at);
    if v & 7 != 0b100 || v >> 3 & 31 > 29 || v >> 8 & 31 > 29 { return false }
    let (lits, dists, n) = ((v >> 3 & 31) as usize + 257, (v >> 8 & 31) as usize + 1, (v >> 13 & 15) as usize + 4);
    let codes = peek(data, at + 17);
    let used = codes & ((1 << (3 * n)) - 1);
    let kraft: u16 = (0..5).map(|i| KRAFT[(used >> (12 * i) & 4095) as usize]).sum();
    if kraft != 128 { return false }
    let mut lens = [0u8; 19];
    for (i, s) in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15].into_iter().take(n).enumerate() { lens[s] = (codes >> (3 * i) & 7) as u8 }
    let (mut table, mut code) = ([(0u8, 0u8); 128], 0usize);
    for l in 1..=7u8 {
        for s in (0..19).filter(|&s| lens[s] == l) {
            let r = code.reverse_bits() >> (usize::BITS - l as u32);
            for t in (r..128).step_by(1 << l) { table[t] = (s as u8, l) }
            code += 1;
        }
        code <<= 1;
    }
    let (mut at, mut out, mut i) = (at + 17 + 3 * n, [0u8; 320], 0);
    while i < lits + dists {
        let v = peek(data, at);
        let (s, l) = table[v as usize & 127];
        let x = v >> l;
        let (value, count, extra) = match s {
            16 => { if i == 0 { return false } (out[i - 1], 3 + (x & 3) as usize, 2) }
            17 => (0, 3 + (x & 7) as usize, 3),
            18 => (0, 11 + (x & 127) as usize, 7),
            _ => (s, 1, 0),
        };
        if i + count > lits + dists { return false }
        out[i..i + count].fill(value);
        i += count;
        at += l as usize + extra;
    }
    let kraft = |c: &[u8]| c.iter().filter(|&&l| l > 0).map(|&l| 32768u32 >> l).sum::<u32>();
    let used = out[lits..lits + dists].iter().filter(|&&l| l > 0).count();
    out[256] > 0 && kraft(&out[..lits]) == 32768 && (used <= 1 || kraft(&out[lits..lits + dists]) == 32768)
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
