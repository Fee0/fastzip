//! Shared by the experiments: finding block headers, and decoding from the middle of a stream with sirocco.
use sirocco::{Format, inflate::Decoder};
use std::sync::Mutex;

pub const WINDOW: usize = 32 << 10;
pub const STEP: usize = 64 << 10; // compressed bytes per call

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
pub fn preamble(window: &[u8], phase: usize) -> Vec<u8> {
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

/// Buffers are kept between pieces and rounds, so page faults are left out: slightly too kind to this method.
static BUFFERS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
fn take_buffer(len: usize) -> Vec<u8> {
    let mut b = BUFFERS.lock().unwrap().pop().unwrap_or_default();
    if b.len() < len { b.resize(len, 0) }
    b
}
impl Drop for Run { fn drop(&mut self) { BUFFERS.lock().unwrap().push(std::mem::take(&mut self.buf)) } }

pub struct Run { decoder: Box<Decoder>, pub buf: Vec<u8>, pub len: usize, pub done: bool }
impl Run {
    pub fn new(guess: usize) -> Self { Run { decoder: Box::new(Decoder::new(Format::Deflate)), buf: take_buffer(guess), len: 0, done: false } }
    pub fn feed(&mut self, mut input: &[u8], last: bool) -> Option<()> {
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
    pub fn tail(&self) -> &[u8] { &self.buf[self.len - WINDOW..self.len] }
}

pub fn peek(data: &[u8], bit: usize) -> u64 {
    let i = bit / 8;
    let v = match data.get(i..i + 8) {
        Some(s) => u64::from_le_bytes(s.try_into().unwrap()),
        None => { let mut s = [0; 8]; let r = &data[i.min(data.len())..]; s[..r.len()].copy_from_slice(r); u64::from_le_bytes(s) }
    };
    v >> (bit % 8) // at least 57 bits
}

/// First plausible block header in the range. Tests 44 positions at once for the three header bits and both counts.
pub fn find_header(data: &[u8], from: usize, to: usize) -> Option<usize> {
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


/// The bits before `end` in its byte, then an empty final block.
pub fn ending(data: &[u8], e: usize) -> Vec<u8> {
    let r = e % 8;
    let v = (0b011u32 << r) | if r > 0 { data[e / 8] as u32 & ((1 << r) - 1) } else { 0 };
    v.to_le_bytes()[..(r + 10).div_ceil(8)].to_vec()
}

/// What to feed before `data[start.div_ceil(8)..]` so that decoding goes on at bit `start` after `window`.
pub fn beginning(data: &[u8], start: usize, window: &[u8]) -> Vec<u8> {
    let phase = start % 8;
    let mut p = preamble(window, phase);
    if phase > 0 { *p.last_mut().unwrap() |= data[start / 8] >> phase << phase }
    p
}
