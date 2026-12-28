//! One foreign deflate stream on several threads, in a pipeline. Three ways:
//!   markers: each piece is decoded once into 16-bit values; bytes copied from the unknown window become 0x8000 + position.
//!            Once 32 KiB in a row are known, sirocco takes over. Gaps are filled in parallel, as soon as the window is known.
//!   tokens:  pieces are only decoded into literals and copy commands, which one thread at a time carries out in order.
//!   pairs:   like markers, but sirocco decodes twice after different made-up windows (see main.rs) instead of our decoder.
//! Usage: own-decoder <work dir> <rounds> <ways: p, m, t> <archive.zip=entry>...
#[path = "../shared.rs"]
mod shared;
use crc_fast::{CrcAlgorithm::Crc32IsoHdlc, checksum_combine, crc32_iso_hdlc};
use shared::*;
use fastzip_core::{Archive, Extractor, Threads};
use std::{fs::{self, File}, io::Read, path::Path, sync::{Condvar, Mutex, OnceLock}, thread, time::Instant};

// Table entries: bits 0-4 code length, 5-7 kind, 8-15 first literal or number of extra bits, 16-31 second literal, base or subtable.
const LIT1: u32 = 0;
const LIT2: u32 = 1;
const COPY: u32 = 2;
const END: u32 = 3;
const SUB: u32 = 4;
const BAD: u32 = 5;
const LIT_BITS: usize = 11;
const DIST_BITS: usize = 9;
fn kind(e: u32) -> u32 { e >> 5 & 7 }

struct Tables { lit: Vec<u32>, dist: Vec<u32>, single: Vec<u32> }

fn build(lens: &[u8], bits: usize, table: &mut Vec<u32>, entry: impl Fn(usize) -> u32) {
    let mut count = [0usize; 16];
    for &l in lens { count[l as usize] += 1 }
    count[0] = 0;
    let (mut next, mut code) = ([0usize; 16], 0);
    for l in 1..16 { code = (code + count[l - 1]) << 1; next[l] = code }
    table.clear();
    table.resize(1 << bits, BAD << 5);
    let sub_bits = 15 - bits;
    for (s, &l) in lens.iter().enumerate().filter(|(_, l)| **l > 0) {
        let l = l as usize;
        let r = next[l].reverse_bits() >> (usize::BITS as usize - l);
        next[l] += 1;
        let e = entry(s) | l as u32;
        if l <= bits { for i in (r..1 << bits).step_by(1 << l) { table[i] = e } }
        else {
            let p = r & ((1 << bits) - 1);
            if kind(table[p]) != SUB { table[p] = SUB << 5 | (table.len() as u32) << 16; let n = table.len() + (1 << sub_bits); table.resize(n, BAD << 5) }
            let at = (table[p] >> 16) as usize;
            for i in (r >> bits..1 << sub_bits).step_by(1 << (l - bits)) { table[at + i] = e }
        }
    }
}

impl Tables {
    fn new() -> Self { Tables { lit: vec![], dist: vec![], single: vec![] } }
    fn set(&mut self, lits: &[u8], dists: &[u8]) {
        build(lits, LIT_BITS, &mut self.lit, |s| match s {
            0..256 => LIT1 << 5 | (s as u32) << 8,
            256 => END << 5,
            285 => COPY << 5 | 258 << 16,
            286.. => BAD << 5,
            _ => { let s = s as u32 - 257; let x = if s < 8 { 0 } else { s / 4 - 1 }; let base = if s < 8 { s + 3 } else { ((4 + s % 4) << x) + 3 }; COPY << 5 | x << 8 | base << 16 }
        });
        // Two literals at once where both codes fit.
        self.single.clear();
        self.single.extend_from_slice(&self.lit[..1 << LIT_BITS]);
        for i in 0..1 << LIT_BITS {
            let a = self.single[i];
            if kind(a) == LIT1 {
                let b = self.single[i >> (a & 31)];
                if kind(b) == LIT1 && (a & 31) + (b & 31) <= LIT_BITS as u32 { self.lit[i] = LIT2 << 5 | (a & 31) + (b & 31) | a & 0xff00 | (b & 0xff00) << 8 }
            }
        }
        build(dists, DIST_BITS, &mut self.dist, |s| {
            let s = s as u32;
            if s > 29 { return BAD << 5 }
            let x = if s < 4 { 0 } else { s / 2 - 1 };
            let base = if s < 4 { s + 1 } else { ((2 + s % 2) << x) + 1 };
            COPY << 5 | x << 8 | base << 16
        });
    }
}

struct Input<'d> { data: &'d [u8], at: usize, bits: u64, n: usize }
impl<'d> Input<'d> {
    fn new(data: &'d [u8], bit: usize) -> Self {
        let mut i = Input { data, at: bit / 8, bits: 0, n: 0 };
        i.fill();
        i.skip(bit % 8);
        i
    }
    /// At least 56 bits afterwards; zeros follow the data.
    #[inline(always)]
    fn fill(&mut self) {
        if let Some(b) = self.data.get(self.at..self.at + 8) {
            self.bits |= u64::from_le_bytes(b.try_into().unwrap()) << self.n;
            self.at += (63 - self.n) >> 3;
            self.n |= 56;
        } else { self.fill_at_end() }
    }
    #[cold]
    fn fill_at_end(&mut self) {
        while self.n < 56 { self.bits |= (*self.data.get(self.at).unwrap_or(&0) as u64) << self.n; self.at += 1; self.n += 8 }
    }
    #[inline(always)]
    fn skip(&mut self, n: usize) { self.bits >>= n; self.n -= n }
    #[inline(always)]
    fn take(&mut self, n: usize) -> usize { let v = self.bits & ((1 << n) - 1); self.skip(n); v as usize }
    fn position(&self) -> usize { self.at * 8 - self.n }
}

trait Sink {
    /// Room for eight literals and one copy.
    fn room(&mut self);
    fn literals(&mut self, entry: u32);
    fn copy(&mut self, len: usize, dist: usize);
    fn bytes(&mut self, b: &[u8]);
}

/// The first WINDOW values are markers; output follows.
struct Marked { buf: Vec<u16>, len: usize }
impl Sink for Marked {
    #[inline(always)]
    fn room(&mut self) { if self.buf.len() - self.len < 320 { let n = self.buf.len() * 2; self.buf.resize(n, 0) } }
    #[inline(always)]
    fn literals(&mut self, e: u32) {
        // SAFETY: room() left space for more values than one round of the decoder writes.
        unsafe { self.buf.as_mut_ptr().add(self.len).cast::<u32>().write_unaligned(e >> 8 & 0xff | e & 0xff_0000) }
        self.len += 1 + (kind(e) == LIT2) as usize;
    }
    #[inline(always)]
    fn copy(&mut self, len: usize, dist: usize) {
        let from = self.len - dist; // the window comes first, so this cannot underflow
        // SAFETY: room() left space for 258 values plus 16 of overshoot, and the source lies before the target.
        unsafe {
            let (s, d) = (self.buf.as_ptr().add(from), self.buf.as_mut_ptr().add(self.len));
            if dist >= 16 { let mut i = 0; while i < len { d.add(i).cast::<[u16; 16]>().write_unaligned(s.add(i).cast::<[u16; 16]>().read_unaligned()); i += 16 } }
            else { for i in 0..len { *d.add(i) = *s.add(i) } }
        }
        self.len += len;
    }
    fn bytes(&mut self, b: &[u8]) {
        if self.buf.len() < self.len + b.len() + 320 { let n = (self.len + b.len()) * 2; self.buf.resize(n, 0) }
        for (d, s) in self.buf[self.len..].iter_mut().zip(b) { *d = *s as u16 }
        self.len += b.len();
    }
}

/// Commands: bits 0-14 distance - 1, 15-23 length to copy, 24-31 literals before it.
struct Tokens { literals: Vec<u8>, n: usize, commands: Vec<u32>, before: usize, total: usize }
impl Tokens {
    fn flush(&mut self) { while self.before > 0 { let n = self.before.min(255); self.commands.push((n as u32) << 24); self.before -= n } }
}
impl Sink for Tokens {
    #[inline(always)]
    fn room(&mut self) { if self.literals.len() - self.n < 64 { let n = self.literals.len() * 2; self.literals.resize(n, 0) } }
    #[inline(always)]
    fn literals(&mut self, e: u32) {
        let k = 1 + (kind(e) == LIT2) as usize;
        self.literals[self.n..self.n + 2].copy_from_slice(&((e >> 8) as u16).to_le_bytes());
        self.n += k;
        self.before += k;
    }
    #[inline(always)]
    fn copy(&mut self, len: usize, dist: usize) {
        while self.before > 255 { self.commands.push(255 << 24); self.before -= 255 }
        self.commands.push((self.before as u32) << 24 | (len as u32) << 15 | (dist as u32 - 1));
        self.total += len;
        self.before = 0;
    }
    fn bytes(&mut self, b: &[u8]) {
        if self.literals.len() < self.n + b.len() + 64 { let n = (self.n + b.len()) * 2 + 64; self.literals.resize(n, 0) }
        self.literals[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
        self.before += b.len();
    }
}

fn block_codes<S: Sink>(i: &mut Input, t: &Tables, out: &mut S) -> Option<()> {
    let (lit, dist) = (&t.lit[..], &t.dist[..]);
    let first: &[u32; 1 << LIT_BITS] = lit[..1 << LIT_BITS].try_into().unwrap();
    let first_dist: &[u32; 1 << DIST_BITS] = dist[..1 << DIST_BITS].try_into().unwrap();
    let look = |i: &Input| first[i.bits as usize & ((1 << LIT_BITS) - 1)];
    loop {
        i.fill();
        out.room();
        let mut e = look(i);
        if kind(e) <= LIT2 {
            i.skip(e as usize & 31); out.literals(e); e = look(i);
            if kind(e) <= LIT2 {
                i.skip(e as usize & 31); out.literals(e); e = look(i);
                if kind(e) <= LIT2 { i.skip(e as usize & 31); out.literals(e); continue }
            }
            i.fill();
        }
        if kind(e) == SUB {
            e = lit[(e >> 16) as usize + (i.bits >> LIT_BITS) as usize % (1 << (15 - LIT_BITS))];
            if kind(e) == LIT1 { i.skip(e as usize & 31); out.literals(e); continue }
        }
        i.skip(e as usize & 31);
        match kind(e) {
            COPY => {
                let len = (e >> 16) as usize + i.take((e >> 8 & 255) as usize);
                let mut d = first_dist[i.bits as usize & ((1 << DIST_BITS) - 1)];
                if kind(d) == SUB { d = dist[(d >> 16) as usize + (i.bits >> DIST_BITS) as usize % (1 << (15 - DIST_BITS))] }
                if kind(d) != COPY { return None }
                i.skip(d as usize & 31);
                out.copy(len, (d >> 16) as usize + i.take((d >> 8 & 255) as usize));
            }
            END => return Some(()),
            _ => return None,
        }
        if i.at > i.data.len() + 16 { return None }
    }
}

/// Decodes one block; says whether it was the last one.
fn block<S: Sink>(i: &mut Input, t: &mut Tables, out: &mut S) -> Option<bool> {
    i.fill();
    let last = i.take(1) == 1;
    match i.take(2) {
        0 => {
            let at = i.position().div_ceil(8);
            let h = i.data.get(at..at + 4)?;
            let len = u16::from_le_bytes([h[0], h[1]]);
            if len != !u16::from_le_bytes([h[2], h[3]]) { return None }
            out.bytes(i.data.get(at + 4..at + 4 + len as usize)?);
            *i = Input::new(i.data, (at + 4 + len as usize) * 8);
        }
        1 => {
            let mut l = [8u8; 288];
            l[144..256].fill(9);
            l[256..280].fill(7);
            t.set(&l, &[5; 30]);
            block_codes(i, t, out)?;
        }
        2 => {
            let (lits, dists, n) = (i.take(5) + 257, i.take(5) + 1, i.take(4) + 4);
            let mut l = [0u8; 19];
            i.fill();
            for s in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15].into_iter().take(n) { if i.n < 8 { i.fill() } l[s] = i.take(3) as u8 }
            let mut codes = vec![];
            build(&l, 7, &mut codes, |s| (s as u32) << 16);
            let (mut all, mut k) = ([0u8; 320], 0);
            while k < lits + dists {
                i.fill();
                let e = codes[i.bits as usize & 127];
                if kind(e) == BAD { return None }
                i.skip(e as usize & 31);
                let (v, c) = match e >> 16 { 16 => (*all.get(k.checked_sub(1)?)?, 3 + i.take(2)), 17 => (0, 3 + i.take(3)), 18 => (0, 11 + i.take(7)), v => (v as u8, 1) };
                if k + c > lits + dists { return None }
                all[k..k + c].fill(v);
                k += c;
            }
            t.set(&all[..lits], &all[lits..lits + dists]);
            block_codes(i, t, out)?;
        }
        _ => return None,
    }
    (i.position() <= i.data.len() * 8).then_some(last)
}

#[derive(Clone, Copy, PartialEq)]
enum Way { Pairs, Markers, Tokens }

enum Content { Marked { marked: Marked, known: Option<Run> }, Tokens(Tokens), Pairs { a: Run, b: Run } }
struct Piece { content: Content, next: usize }

static WIDE: Mutex<Vec<Vec<u16>>> = Mutex::new(Vec::new());
static TOKENS: Mutex<Vec<(Vec<u8>, Vec<u32>)>> = Mutex::new(Vec::new());

struct Job<'d> { data: &'d [u8], chunk: usize, starts: Vec<OnceLock<Option<usize>>>, guess: usize }
impl Job<'_> {
    fn start(&self, i: usize) -> Option<usize> {
        *self.starts[i].get_or_init(|| if i == 0 { Some(0) } else { find_header(self.data, i * self.chunk * 8, ((i + 1) * self.chunk).min(self.data.len()) * 8) })
    }
    /// The first later piece that starts at or after `bit`.
    fn next(&self, mut i: usize, bit: usize) -> usize {
        i += 1;
        while i < self.starts.len() && self.start(i).is_none_or(|s| s < bit) { i += 1 }
        i
    }
    fn decode(&self, i: usize, way: Way) -> Option<Piece> {
        let start = self.start(i)?;
        if way == Way::Pairs {
            let mut next = self.next(i, start + 1);
            loop {
                let end = if next < self.starts.len() { self.start(next) } else { None };
                if let Some((a, b)) = self.twice(start, end, i == 0) { return Some(Piece { content: Content::Pairs { a, b }, next }) }
                if next >= self.starts.len() { return None }
                next = self.next(next, start + 1);
            }
        }
        let (mut input, mut tables) = (Input::new(self.data, start), Tables::new());
        // Goes on until a block ends where a later piece starts.
        let mut next = self.next(i, start + 1);
        let mut run = |out: &mut dyn FnMut(&mut Input) -> Option<(bool, bool)>| -> Option<(usize, bool)> {
            loop {
                let (last, stop) = out(&mut input)?;
                let at = input.position();
                if last { return Some((self.starts.len(), false)) }
                next = if next < self.starts.len() && self.start(next)? < at { self.next(next, at) } else { next };
                if next < self.starts.len() && self.start(next)? == at { return Some((next, false)) }
                if stop { return Some((next, true)) }
            }
        };
        if way == Way::Tokens {
            let (mut literals, mut commands) = TOKENS.lock().unwrap().pop().unwrap_or_default();
            if literals.len() < self.guess { literals.resize(self.guess, 0) }
            commands.clear();
            let mut t = Tokens { literals, n: 0, commands, before: 0, total: 0 };
            let (next, _) = run(&mut |i| Some((block(i, &mut tables, &mut t)?, false)))?;
            t.flush();
            t.total += t.n;
            return Some(Piece { content: Content::Tokens(t), next });
        }
        let mut buf = WIDE.lock().unwrap().pop().unwrap_or_default();
        if buf.len() < WINDOW + self.guess { buf.resize(WINDOW + self.guess, 0) }
        for (k, v) in buf[..WINDOW].iter_mut().enumerate() { *v = if i == 0 { 0 } else { 0x8000 | k as u16 } }
        let mut m = Marked { buf, len: WINDOW };
        let (mut next, stopped) = run(&mut |i| {
            let last = block(i, &mut tables, &mut m)?;
            let clean = m.len >= 2 * WINDOW && m.buf[m.len - WINDOW..m.len].iter().fold(0, |a, b| a | b) < 0x8000;
            Some((last, clean || i.data.len() == 0))
        })?;
        let mut known = None;
        if stopped {
            let window: Vec<u8> = m.buf[m.len - WINDOW..m.len].iter().map(|v| *v as u8).collect();
            let at = input.position();
            while known.is_none() {
                known = self.rest(at, self.starts.get(next).and_then(|_| self.start(next)), &window);
                if known.is_none() { if next >= self.starts.len() { return None } next = self.next(next, at) }
            }
        }
        Some(Piece { content: Content::Marked { marked: m, known }, next })
    }
    /// The second run stops once 32 KiB in a row agree.
    fn twice(&self, start: usize, end: Option<usize>, first: bool) -> Option<(Run, Run)> {
        let windows = [(0..WINDOW).map(|i| i as u8).collect::<Vec<_>>(), (0..WINDOW).map(|i| i as u8 ^ ((i >> 8) as u8 + 1)).collect()];
        let (mut a, mut b) = (Run::new(WINDOW + self.guess), Run::new(if first { 0 } else { WINDOW + self.guess }));
        a.feed(&beginning(self.data, start, &windows[0]), false)?;
        if !first { b.feed(&beginning(self.data, start, &windows[1]), false)? }
        let (mut stopped, stop) = (first, end.map_or(self.data.len(), |e| e / 8));
        let mut at = start.div_ceil(8);
        if at > stop { return None }
        while at < stop {
            let s = &self.data[at..(at + STEP).min(stop)];
            at += s.len();
            let last = at == stop && end.is_none();
            a.feed(s, last)?;
            if !stopped { b.feed(s, last)?; stopped = b.len >= 2 * WINDOW && a.tail() == b.tail() }
        }
        if let Some(e) = end { let t = ending(self.data, e); a.feed(&t, true)?; if !stopped { b.feed(&t, true)? } }
        a.done.then_some((a, b))
    }
    /// The rest of a piece with sirocco, now that the window is known.
    fn rest(&self, start: usize, end: Option<usize>, window: &[u8]) -> Option<Run> {
        let mut run = Run::new(WINDOW + self.guess);
        run.feed(&beginning(self.data, start, window), false)?;
        let stop = end.map_or(self.data.len(), |e| e / 8);
        let mut at = start.div_ceil(8);
        if at > stop { return None }
        while at < stop { let s = &self.data[at..(at + STEP).min(stop)]; at += s.len(); run.feed(s, at == stop && end.is_none())? }
        if let Some(e) = end { run.feed(&ending(self.data, e), true)? }
        run.done.then_some(run)
    }
}

/// The output, which every piece fills in its own part of.
#[derive(Clone, Copy)]
struct Out(*mut u8, usize);
impl Out { fn start(self) -> *mut u8 { self.0 } }
// SAFETY: threads only write to separate parts, which `State` hands out.
unsafe impl Sync for Out {}
unsafe impl Send for Out {}

/// Carries out the commands. `out` has SLACK bytes after its end.
const SLACK: usize = 64;
fn replay(t: &Tokens, out: Out, mut at: usize) -> Option<()> {
    if at + t.total > out.1 { return None }
    let mut lit = 0;
    for &c in &t.commands {
        let (before, len, dist) = ((c >> 24) as usize, (c >> 15 & 511) as usize, (c & 0x7fff) as usize + 1);
        // SAFETY: the total was checked, both sides have at least 32 bytes of slack, and copies stay behind `at`.
        unsafe {
            let (s, d) = (t.literals.as_ptr().add(lit), out.0.add(at));
            let mut i = 0;
            loop { d.add(i).cast::<[u8; 16]>().write_unaligned(s.add(i).cast::<[u8; 16]>().read_unaligned()); i += 16; if i >= before { break } }
            lit += before;
            at += before;
            if len > 0 {
                if dist > at { return None }
                let (s, d) = (out.0.add(at - dist), out.0.add(at));
                if dist >= 16 { let mut i = 0; while i < len { d.add(i).cast::<[u8; 16]>().write_unaligned(s.add(i).cast::<[u8; 16]>().read_unaligned()); i += 16 } }
                else { for i in 0..len { *d.add(i) = *s.add(i) } }
                at += len;
            }
        }
    }
    Some(())
}

struct Fill { piece: Piece, window: Option<Vec<u8>>, at: usize, order: usize }
struct State { next: usize, decoded: Vec<Option<Option<Piece>>>, skip_to: usize, chain: usize, chaining: bool, fills: Vec<Fill>, waiting: usize, filling: usize, at: usize, window: Vec<u8>, sums: Vec<(usize, u32, usize)>, failed: bool, order: usize }

/// How the output gets to disk: as pieces finish, only in order by one thread at a time, or straight into a mapped file.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Disk { No, Loose, Ordered, Mapped }

/// Writes parts in order. Whoever finishes the next part writes it and all that wait behind it; the others go on.
#[derive(Default)]
struct InOrder { at: usize, waiting: std::collections::BTreeMap<usize, usize>, busy: bool }

fn inflate(data: &[u8], out: &mut [u8], threads: usize, chunk: usize, way: Way, file: Option<&File>, ordered: bool) -> Option<u32> {
    let len = out.len() - SLACK;
    let n = data.len().div_ceil(chunk);
    let job = Job { data, chunk, starts: (0..n).map(|_| OnceLock::new()).collect(), guess: (chunk as f64 * len as f64 / data.len() as f64 * 1.3) as usize + 1024 };
    let out = Out(out.as_mut_ptr(), len);
    let state = Mutex::new(State { next: 0, decoded: (0..n).map(|_| None).collect(), skip_to: 0, chain: 0, chaining: false, fills: vec![], waiting: 0, filling: 0, at: 0, window: vec![0; WINDOW], sums: vec![], failed: false, order: 0 });
    let changed = Condvar::new();
    let queue = Mutex::new(InOrder::default());
    let finish = |part: &[u8], at: usize| {
        let write = |f: &File, at: usize, size: usize| {
            // SAFETY: the part is finished and stays in place until the threads end.
            let part = unsafe { std::slice::from_raw_parts(out.start().add(at), size) };
            for (i, p) in part.chunks(1 << 20).enumerate() { write_at(f, p, (at + (i << 20)) as u64) }
        };
        let crc = crc32_iso_hdlc(part);
        match file {
            None => {}
            Some(f) if !ordered => write(f, at, part.len()),
            Some(f) => {
                let mut q = queue.lock().unwrap();
                q.waiting.insert(at, part.len());
                if !q.busy {
                    q.busy = true;
                    loop {
                        let next = q.at;
                        let Some(size) = q.waiting.remove(&next) else { break };
                        drop(q);
                        write(f, next, size);
                        q = queue.lock().unwrap();
                        q.at += size;
                    }
                    q.busy = false;
                }
            }
        }
        crc
    };
    thread::scope(|scope| for _ in 0..threads {
        scope.spawn(|| {
            let mut lut = vec![0u8; 1 << 16];
            for i in 0..256 { lut[i] = i as u8 }
            let mut pair_lut = lut.clone();
            let mut s = state.lock().unwrap();
            loop {
                if s.failed || (s.chain >= n && s.fills.is_empty() && !s.chaining) { changed.notify_all(); return }
                if !s.chaining && s.chain < n && s.decoded[s.chain].is_some() { // the next piece in order: find out its window
                    let i = s.chain;
                    let Some(piece) = s.decoded[i].take().unwrap() else { s.failed = true; continue };
                    s.waiting -= 1;
                    s.chaining = true;
                    let (at, window) = (s.at, std::mem::take(&mut s.window));
                    drop(s);
                    let (size, next_window, ok) = match &piece.content {
                        Content::Pairs { a, b } => {
                            let from = a.len - WINDOW;
                            let mut w = a.tail().to_vec();
                            for (k, x) in w.iter_mut().enumerate().take(b.len.saturating_sub(from)) { let y = b.buf[from + k]; if *x != y { *x = window[(((*x ^ y) - 1) as usize) << 8 | *x as usize] } }
                            (from, w, true)
                        }
                        Content::Tokens(t) => (t.total, vec![], replay(t, out, at).is_some()),
                        Content::Marked { marked, known } => {
                            let real = |v: u16| if v < 256 { v as u8 } else { window[v as usize & 0x7fff] };
                            let w = match known { Some(r) => r.tail().to_vec(), None => marked.buf[marked.len - WINDOW..marked.len].iter().map(|&v| real(v)).collect() };
                            (marked.len - WINDOW + known.as_ref().map_or(0, |r| r.len - WINDOW), w, true)
                        }
                    };
                    s = state.lock().unwrap();
                    s.chaining = false;
                    if !ok || at + size > len { s.failed = true; continue }
                    s.at += size;
                    s.window = next_window;
                    s.chain = piece.next;
                    for k in i + 1..piece.next { if let Some(p) = s.decoded[k].take() { s.waiting -= 1; drop(p) } }
                    s.skip_to = piece.next;
                    let order = s.order;
                    s.order += 1;
                    s.fills.push(Fill { piece, window: (way != Way::Tokens).then_some(window), at, order });
                    changed.notify_all();
                } else if let Some(f) = s.fills.pop() {
                    s.filling += 1;
                    drop(s);
                    let (size, crc) = match f.piece.content {
                        Content::Pairs { a, b } => {
                            // Equal bytes stand for themselves, all other pairs for a position in the window.
                            pair_lut[256..256 + WINDOW].copy_from_slice(f.window.as_ref().unwrap());
                            let table: &[u8; 1 << 16] = pair_lut[..].try_into().unwrap();
                            // SAFETY: `at + size` was checked, and no other piece covers this part.
                            let part = unsafe { std::slice::from_raw_parts_mut(out.0.add(f.at), a.len - WINDOW) };
                            let both = b.len.max(WINDOW) - WINDOW;
                            let a = &a.buf[WINDOW..a.len];
                            for ((d, x), y) in part.iter_mut().zip(a).zip(&b.buf[WINDOW.min(b.buf.len())..][..both]) { *d = table[((x ^ y) as usize) << 8 | *x as usize] }
                            part[both..].copy_from_slice(&a[both..]);
                            (part.len(), finish(part, f.at))
                        }
                        Content::Tokens(t) => {
                            // SAFETY: this part is finished, and later copies only read it.
                            let part = unsafe { std::slice::from_raw_parts(out.0.add(f.at), t.total) };
                            let r = (t.total, finish(part, f.at));
                            TOKENS.lock().unwrap().push((t.literals, t.commands));
                            r
                        }
                        Content::Marked { marked, known } => {
                            lut[1 << 15..].copy_from_slice(f.window.as_ref().unwrap());
                            let table: &[u8; 1 << 16] = lut[..].try_into().unwrap();
                            let m = &marked.buf[WINDOW..marked.len];
                            let size = m.len() + known.as_ref().map_or(0, |r| r.len - WINDOW);
                            // SAFETY: `at + size` was checked, and no other piece covers this part.
                            let part = unsafe { std::slice::from_raw_parts_mut(out.0.add(f.at), size) };
                            let (a, b) = part.split_at_mut(m.len());
                            for (d, v) in a.iter_mut().zip(m) { *d = table[*v as usize] }
                            if let Some(r) = &known { b.copy_from_slice(&r.buf[WINDOW..r.len]) }
                            WIDE.lock().unwrap().push(marked.buf);
                            (size, finish(part, f.at))
                        }
                    };
                    s = state.lock().unwrap();
                    s.filling -= 1;
                    s.sums.push((f.order, crc, size));
                } else if s.next < n && s.waiting < 2 * threads {
                    let i = s.next;
                    s.next += 1;
                    if i < s.skip_to { continue }
                    s.waiting += 1;
                    drop(s);
                    let p = job.decode(i, way);
                    s = state.lock().unwrap();
                    if i < s.skip_to { s.waiting -= 1 } else { s.decoded[i] = Some(p) }
                    changed.notify_all();
                } else { s = changed.wait(s).unwrap() }
            }
        });
    });
    let mut s = state.into_inner().unwrap();
    if s.failed || s.at != len { return None }
    s.sums.sort();
    Some(s.sums.iter().fold(0, |c, s| checksum_combine(Crc32IsoHdlc, c as u64, s.1 as u64, s.2 as u64) as u32))
}

/// Start of each piece in the stream and in the output, as an index from an earlier run would hold them.
fn index_of(data: &[u8], len: usize, chunk: usize) -> Option<Vec<(usize, usize)>> {
    let n = data.len().div_ceil(chunk);
    let job = Job { data, chunk, starts: (0..n).map(|_| OnceLock::new()).collect(), guess: (chunk as f64 * len as f64 / data.len() as f64 * 1.3) as usize + 1024 };
    let (mut i, mut at, mut marks) = (0, 0, vec![]);
    while i < n {
        marks.push((job.start(i)?, at));
        let p = job.decode(i, Way::Pairs)?;
        let Content::Pairs { a, .. } = &p.content else { return None };
        at += a.len - WINDOW;
        i = p.next;
    }
    Some(marks)
}

/// Unpacks with an index that also holds the 32 KiB before each piece, taken from `plain` here.
fn with_index(data: &[u8], marks: &[(usize, usize)], plain: &[u8], out: &mut [u8], threads: usize) -> u32 {
    let len = plain.len();
    let job = Job { data, chunk: 0, starts: vec![], guess: marks.windows(2).map(|w| w[1].1 - w[0].1).max().unwrap_or(len) + 1024 };
    let (next, out, sums) = (std::sync::atomic::AtomicUsize::new(0), Out(out.as_mut_ptr(), len), Mutex::new(vec![]));
    thread::scope(|s| for _ in 0..threads {
        s.spawn(|| loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(&(bit, at)) = marks.get(i) else { break };
            let mut w = vec![0; WINDOW];
            if at >= WINDOW { w.copy_from_slice(&plain[at - WINDOW..at]) }
            let run = job.rest(bit, marks.get(i + 1).map(|m| m.0), &w).unwrap();
            assert!(at + run.len - WINDOW == marks.get(i + 1).map_or(len, |m| m.1));
            // SAFETY: the assertion shows that this part ends where the next one starts.
            let part = unsafe { std::slice::from_raw_parts_mut(out.start().add(at), run.len - WINDOW) };
            part.copy_from_slice(&run.buf[WINDOW..run.len]);
            sums.lock().unwrap().push((i, crc32_iso_hdlc(part), part.len()));
        });
    });
    let mut sums = sums.into_inner().unwrap();
    sums.sort();
    sums.iter().fold(0, |c, s| checksum_combine(Crc32IsoHdlc, c as u64, s.1 as u64, s.2 as u64) as u32)
}

#[cfg(windows)]
fn write_at(f: &File, mut b: &[u8], mut at: u64) { use std::os::windows::fs::FileExt; while !b.is_empty() { let n = f.seek_write(b, at).unwrap(); b = &b[n..]; at += n as u64 } }
#[cfg(unix)]
fn write_at(f: &File, b: &[u8], at: u64) { std::os::unix::fs::FileExt::write_all_at(f, b, at).unwrap() }

fn sequential(data: &[u8], out: &mut [u8]) -> u32 {
    assert!(sirocco::inflate::Decoder::new(sirocco::Format::Deflate).decompress(data, out, true).unwrap().done);
    crc32_iso_hdlc(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (work, rounds) = (Path::new(&args[1]), args[2].parse::<usize>().unwrap());
    let ways: Vec<Way> = args[3].chars().map(|c| match c { 'p' => Way::Pairs, 'm' => Way::Markers, _ => Way::Tokens }).collect();
    let median = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
    const THREADS: [usize; 3] = [4, 8, 16];
    const PIECES: [usize; 3] = [256, 512, 1024];
    fs::create_dir_all(work).unwrap();
    for file in &args[4..] {
        let (path, name) = file.rsplit_once('=').unwrap();
        let mut zip = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        let i = (0..zip.len()).find(|&i| zip.by_index_raw(i).unwrap().name().unwrap().ends_with(name)).unwrap();
        let mut f = zip.by_index_raw(i).unwrap();
        let (len, crc) = (f.size() as usize, f.crc32());
        let mut data = vec![];
        f.read_to_end(&mut data).unwrap();
        let (mb, ratio) = (len as f64 / 1e6, len as f64 / data.len() as f64);
        let mut want = vec![0; len];
        assert_eq!(sequential(&data, &mut want), crc);
        let mut configs = vec![];
        for disk in [Disk::No, Disk::Loose, Disk::Ordered, Disk::Mapped] { for &w in &ways { for t in THREADS { for c in PIECES { configs.push((disk, w, t, c << 10)) } } } }
        let (mut one, mut now, mut many, mut out) = (vec![], [vec![], vec![]], vec![vec![]; configs.len()], vec![0; len + SLACK]);
        for round in 0..rounds {
            let t = Instant::now();
            assert_eq!(sequential(&data, &mut out[..len]), crc);
            one.push(t.elapsed().as_secs_f64());
            for (k, threads) in [3, 16].into_iter().enumerate() { // today's fastzip, to disk
                let d = work.join("now");
                let t = Instant::now();
                Extractor::new().threads(Threads::Exactly(threads.try_into().unwrap())).include(format!("**{name}")).extract(&Archive::open(path).unwrap(), &d).unwrap();
                now[k].push(t.elapsed().as_secs_f64());
                fs::remove_dir_all(d).unwrap();
            }
            for k in 0..configs.len() {
                let k = (k * 7 + round) % configs.len();
                let (disk, way, threads, chunk) = configs[k];
                out.fill(0);
                let target = work.join("out");
                let t = Instant::now();
                let f = (disk != Disk::No).then(|| { let f = File::options().read(true).write(true).create_new(true).open(&target).unwrap(); f.set_len(len as u64).unwrap(); f });
                let c = if disk == Disk::Mapped {
                    // SAFETY: nothing else uses this new file. Ways p and m write nothing beyond the end, so SLACK is only counted.
                    let mut m = unsafe { memmap2::MmapOptions::new().map_mut(f.as_ref().unwrap()) }.unwrap();
                    let whole = unsafe { std::slice::from_raw_parts_mut(m.as_mut_ptr(), len + SLACK) };
                    inflate(&data, whole, threads, chunk, way, None, false)
                } else { inflate(&data, &mut out, threads, chunk, way, f.as_ref(), disk == Disk::Ordered) };
                drop(f);
                many[k].push(t.elapsed().as_secs_f64());
                assert!(c == Some(crc) && (disk == Disk::Mapped || out[..len] == want), "{name}: wrong output, {threads} threads, {chunk}");
                if disk != Disk::No { assert!(round > 0 || fs::read(&target).unwrap() == want); fs::remove_file(&target).unwrap() }
            }
        }
        let base = [median(&mut one), median(&mut now[0]).min(median(&mut now[1]))];
        println!("{name}: {mb:.0} MB, ratio {ratio:.1}. In memory, one thread {:.0} MB/s. To disk, fastzip now {:.0} MB/s with 3 threads, {:.0} with 16", mb / base[0], mb / median(&mut now[0]), mb / median(&mut now[1]));
        if let Some(marks) = index_of(&data, len, 1 << 20) {
            for threads in THREADS {
                let mut t: Vec<f64> = (0..rounds).map(|_| { out.fill(0); let t = Instant::now(); let c = with_index(&data, &marks, &want, &mut out, threads); let t = t.elapsed().as_secs_f64(); assert!(c == crc && out[..len] == want); t }).collect();
                let m = median(&mut t);
                println!("  in memory        with an index of {} pieces, {threads:2} threads: {:5.0} ({:.2}x)", marks.len(), mb / m, base[0] / m);
            }
        }
        for (k, c) in configs.iter().enumerate().step_by(3) {
            let base = base[(c.0 != Disk::No) as usize];
            let cells: Vec<String> = (0..3).map(|c| { let m = median(&mut many[k + c]); format!("{:5.0} ({:.2}x)", mb / m, base / m) }).collect();
            println!("  {} {} {:2} threads, pieces of 256 / 512 / 1024 KiB: {}", match c.0 { Disk::No => "in memory       ", Disk::Loose => "disk, any order ", Disk::Ordered => "disk, in order  ", Disk::Mapped => "disk, mapped    " }, match c.1 { Way::Pairs => "pairs  ", Way::Markers => "markers", Way::Tokens => "tokens " }, c.2, cells.join("  "));
        }
    }
}
