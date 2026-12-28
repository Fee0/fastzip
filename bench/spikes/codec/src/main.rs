//! Codec spike: which pure Rust DEFLATE codec suits 1 MiB blocks that join into one raw stream?
//! Usage: spike-codec enc|small|dec|join <corpus dir>
//! Speeds are MB/s of uncompressed data, best of the repeats. No CRC, no I/O.
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use rayon::prelude::*;
use std::{fs, path::Path, time::Instant};

const BLOCK: usize = 1 << 20;

/// Compresses `buf[start..]`; `buf[..start]` is history, if the codec can use it.
trait Enc: Send {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>);
}
/// Decompresses one whole deflate stream into exactly `out`; returns whether it filled it.
type Dec = Box<dyn FnMut(&[u8], &mut [u8]) -> bool>;

fn room(out: &mut Vec<u8>, n: usize) {
    out.resize(n + n / 256 + 4096, 0);
}

struct ZlibRs(Compress);
impl Enc for ZlibRs {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        let c = &mut self.0;
        c.reset();
        if start > 0 {
            c.set_dictionary(&buf[start.saturating_sub(32768)..start]).unwrap();
        }
        room(out, buf.len() - start);
        let f = if last { FlushCompress::Finish } else { FlushCompress::Sync };
        let st = c.compress(&buf[start..], out, f).unwrap();
        assert!(c.total_in() as usize == buf.len() - start && (!last || st == Status::StreamEnd));
        out.truncate(c.total_out() as usize);
    }
}
struct Sirocco(sirocco::deflate::Encoder);
impl Enc for Sirocco {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        use sirocco::deflate::Flush;
        assert!(start == 0);
        self.0.reset();
        room(out, buf.len());
        let p = self.0.compress(buf, out, if last { Flush::Finish } else { Flush::Sync });
        assert!(!p.full && p.consumed == buf.len() && p.done == last);
        let n = p.output.len();
        out.truncate(n);
    }
}
struct Turbo(deflate_turbo::CompressStream);
impl Enc for Turbo {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        use deflate_turbo::{Flush, Status};
        assert!(start == 0);
        self.0.reset();
        room(out, buf.len());
        let (mut i, mut o) = (0, 0);
        loop {
            let r = self.0.compress(&buf[i..], &mut out[o..], if last { Flush::Finish } else { Flush::Sync });
            i += r.consumed;
            o += r.written;
            if if last { r.status == Status::StreamEnd } else { i == buf.len() && r.written == 0 } {
                break;
            }
        }
        out.truncate(o);
    }
}
struct Zen(zenflate::png::StripCompressor);
impl Enc for Zen {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        use zenflate::{Unstoppable, png::{StripHistory, StripKind}};
        room(out, buf.len() - start);
        let k = StripKind::from_is_last(last);
        let n = if start > 0 {
            self.0.compress_with_history(StripHistory::new(&buf[start.saturating_sub(32768)..start]), &buf[start..], out, k, Unstoppable)
        } else {
            self.0.compress(buf, out, k, Unstoppable)
        };
        out.truncate(n.unwrap());
    }
}
struct Ld(ldeflate::deflate::Deflater);
impl Enc for Ld {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        use ldeflate::deflate::End;
        let from = start.saturating_sub(32768);
        out.clear();
        self.0.deflate_after(&buf[from..], start - from, if last { End::Finish } else { End::FullFlush }, out);
    }
}
/// Vendored copy, patched to end a piece without ending the stream.
struct Zflate(zflate::Compressor);
impl Enc for Zflate {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        assert!(start == 0);
        room(out, buf.len());
        let n = if last { self.0.deflate_compress(buf, out) } else { self.0.deflate_compress_piece(buf, out) }.unwrap();
        out.truncate(n);
    }
}
/// No flush: every block is a complete stream, so blocks do not join.
struct CLibdeflate(libdeflater::Compressor);
impl Enc for CLibdeflate {
    fn block(&mut self, buf: &[u8], _: usize, _: bool, out: &mut Vec<u8>) {
        room(out, buf.len());
        let n = self.0.deflate_compress(buf, out).unwrap();
        out.truncate(n);
    }
}
/// Port of libdeflate; no flush either.
struct Nrp(libdeflate_nrp::Compressor);
impl Enc for Nrp {
    fn block(&mut self, buf: &[u8], _: usize, _: bool, out: &mut Vec<u8>) {
        room(out, buf.len());
        let n = self.0.deflate_compress_into(buf, out).unwrap();
        out.truncate(n);
    }
}
struct CZlibNg(Box<libz_ng_sys::z_stream>);
unsafe impl Send for CZlibNg {}
fn zng_stream() -> Box<libz_ng_sys::z_stream> {
    use std::{alloc::*, ffi::{c_uint, c_void}, ptr::null_mut};
    // The size is kept in front of each allocation, for freeing it.
    extern "C" fn zalloc(_: *mut c_void, n: c_uint, size: c_uint) -> *mut c_void {
        let len = n as usize * size as usize + 64;
        unsafe {
            let p = alloc_zeroed(Layout::from_size_align(len, 64).unwrap());
            *(p as *mut usize) = len;
            p.add(64) as *mut c_void
        }
    }
    extern "C" fn zfree(_: *mut c_void, p: *mut c_void) {
        unsafe {
            let p = (p as *mut u8).sub(64);
            dealloc(p, Layout::from_size_align(*(p as *mut usize), 64).unwrap());
        }
    }
    Box::new(libz_ng_sys::z_stream {
        next_in: null_mut(), avail_in: 0, total_in: 0, next_out: null_mut(), avail_out: 0, total_out: 0,
        msg: null_mut(), state: null_mut(), zalloc, zfree, opaque: null_mut(), data_type: 0, adler: 0, reserved: 0,
    })
}
impl Drop for CZlibNg {
    fn drop(&mut self) {
        unsafe { libz_ng_sys::deflateEnd(&mut *self.0) };
    }
}
impl CZlibNg {
    fn new(level: i32) -> Self {
        let mut s = zng_stream();
        assert_eq!(0, unsafe { libz_ng_sys::zng_deflateInit2(&mut *s, level, 8, -15, 8, 0) });
        CZlibNg(s)
    }
}
impl Enc for CZlibNg {
    fn block(&mut self, buf: &[u8], start: usize, last: bool, out: &mut Vec<u8>) {
        assert!(start == 0);
        room(out, buf.len());
        let s = &mut *self.0;
        unsafe {
            libz_ng_sys::deflateReset(s);
            (s.next_in, s.avail_in, s.next_out, s.avail_out) = (buf.as_ptr() as *mut _, buf.len() as _, out.as_mut_ptr(), out.len() as _);
            libz_ng_sys::deflate(s, if last { 4 } else { 2 });
        }
        assert!(s.avail_in == 0 && s.avail_out > 0);
        out.truncate(out.len() - s.avail_out as usize);
    }
}

/// (name, blocks join, takes history, levels to try)
const CODECS: &[(&str, bool, bool, &[u32])] = &[
    ("zlib-rs", true, true, &[4, 5, 6, 7]),
    ("sirocco", true, false, &[4, 5, 6, 7]),
    ("deflate-turbo", true, false, &[4, 5, 6, 7]),
    ("zenflate", true, true, &[4, 5, 6, 7]),
    ("ldeflate", true, true, &[4, 5, 6]),
    ("zflate", true, false, &[4, 5, 6, 7]),
    ("C zlib-ng", true, false, &[5, 6, 7]),
    ("C libdeflate", false, false, &[4, 5, 6, 7]),
];
fn enc(name: &str, l: u32) -> Box<dyn Enc> {
    match name {
        "zlib-rs" => Box::new(ZlibRs(Compress::new(Compression::new(l), false))),
        "sirocco" => Box::new(Sirocco(sirocco::deflate::Encoder::new(sirocco::Format::Deflate, sirocco::deflate::Level::new(l as u8)))),
        "deflate-turbo" => Box::new(Turbo(deflate_turbo::CompressStream::new(deflate_turbo::Level::new(l as u8).unwrap(), deflate_turbo::Format::Deflate))),
        "zenflate" => Box::new(Zen(zenflate::png::StripCompressor::new(zenflate::CompressionLevel::libdeflate(l)))),
        "ldeflate" => Box::new(Ld(ldeflate::deflate::Deflater::new(l, 15))),
        "zflate" => Box::new(Zflate(zflate::Compressor::new(zflate::CompressionLevel::new(l as u8).unwrap()))),
        "libdeflate_nrp" => Box::new(Nrp(libdeflate_nrp::Compressor::new(libdeflate_nrp::Level::new(l as u8).unwrap()))),
        "C zlib-ng" => Box::new(CZlibNg::new(l as i32)),
        "C libdeflate" => Box::new(CLibdeflate(libdeflater::Compressor::new(libdeflater::CompressionLvl::new(l as i32).unwrap()))),
        _ => panic!("{name}"),
    }
}

const DECS: &[&str] = &["zlib-rs", "sirocco", "deflate-turbo", "zenflate", "zflate", "linflate", "zune-inflate", "C zlib-ng", "C libdeflate"];
fn dec(name: &str) -> Dec {
    match name {
        "zlib-rs" => {
            let mut d = Decompress::new(false);
            Box::new(move |z, o| {
                d.reset(false);
                d.decompress(z, o, FlushDecompress::Finish).is_ok() && d.total_out() as usize == o.len()
            })
        }
        "sirocco" => {
            let mut d = Box::new(sirocco::inflate::Decoder::new(sirocco::Format::Deflate));
            Box::new(move |z, o| {
                d.reset();
                let n = o.len();
                d.decompress(z, o, true).is_ok_and(|p| p.output.len() == n)
            })
        }
        "deflate-turbo" => {
            let mut d = Box::new(deflate_turbo::Decompressor::new());
            Box::new(move |z, o| d.decompress_into(z, o, deflate_turbo::Format::Deflate) == Ok(o.len()))
        }
        "zenflate" => {
            let mut d = Box::new(zenflate::Decompressor::new());
            Box::new(move |z, o| {
                let n = o.len();
                d.deflate_decompress(z, o, zenflate::Unstoppable).is_ok_and(|r| r.output_written == n)
            })
        }
        "zflate" => {
            let mut d = zflate::Decompressor::new();
            Box::new(move |z, o| d.deflate_decompress(z, o).is_ok_and(|n| n == o.len()))
        }
        "linflate" => Box::new(|z, o| linflate::inflate_segment(z, o).is_ok_and(|n| n == o.len())),
        "zune-inflate" => Box::new(|z, o| {
            let opt = zune_inflate::DeflateOptions::default().set_size_hint(o.len()).set_limit(o.len() + 1);
            zune_inflate::DeflateDecoder::new_with_options(z, opt).decode_deflate().is_ok_and(|v| {
                o.copy_from_slice(&v); // it only returns a Vec
                true
            })
        }),
        "C zlib-ng" => {
            let mut s = zng_stream();
            assert_eq!(0, unsafe { libz_ng_sys::zng_inflateInit2(&mut *s, -15) });
            Box::new(move |z, o| unsafe {
                libz_ng_sys::inflateReset(&mut *s);
                (s.next_in, s.avail_in, s.next_out, s.avail_out) = (z.as_ptr() as *mut _, z.len() as _, o.as_mut_ptr(), o.len() as _);
                libz_ng_sys::inflate(&mut *s, 4) >= 0 && s.avail_out == 0
            })
        }
        "C libdeflate" => {
            let mut d = libdeflater::Decompressor::new();
            Box::new(move |z, o| d.deflate_decompress(z, o).is_ok_and(|n| n == o.len()))
        }
        _ => panic!("{name}"),
    }
}

fn walk(d: &Path, v: &mut Vec<Vec<u8>>) {
    let mut e: Vec<_> = fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect();
    e.sort();
    for p in e {
        if p.is_dir() { walk(&p, v) } else { v.push(fs::read(p).unwrap()) }
    }
}
fn load(c: &Path, set: &str) -> Vec<Vec<u8>> {
    let mut v = vec![];
    walk(&c.join(set), &mut v);
    v
}
/// (file, start, end) of every block.
fn blocks(files: &[Vec<u8>]) -> Vec<(usize, usize, usize)> {
    files.iter().enumerate().flat_map(|(i, f)| (0..f.len().div_ceil(BLOCK).max(1)).map(move |b| (i, b * BLOCK, ((b + 1) * BLOCK).min(f.len())))).collect()
}
fn best(reps: usize, mut f: impl FnMut() -> usize) -> (f64, usize) {
    let mut b = (f64::MAX, 0);
    for _ in 0..reps {
        let t = Instant::now();
        let n = f();
        b = (b.0.min(t.elapsed().as_secs_f64()), n);
    }
    b
}
fn mb(n: usize, s: f64) -> f64 {
    n as f64 / 1e6 / s
}

fn encode(c: &Path) {
    let sets: Vec<_> = ["silesia", "enwik8", "source"].iter().map(|s| load(c, s)).collect();
    println!("{:14}{:>3} | {:>30} | {:>21} | {:>21}", "codec", "L", "silesia 1T* 16T size%", "enwik8 16T size%", "source 16T size%");
    for &(name, _, hist, levels) in CODECS {
        for &l in levels {
            let mut row = format!("{name:14}{l:3} |");
            for (k, files) in sets.iter().enumerate() {
                let bl = blocks(files);
                let total: usize = files.iter().map(|f| f.len()).sum();
                let one = |e: &mut Box<dyn Enc>, o: &mut Vec<u8>, &(i, s, t): &(usize, usize, usize)| {
                    e.block(&files[i][s..t], 0, t == files[i].len(), o);
                    o.len()
                };
                if k == 0 {
                    // every 8th block, one thread
                    let some: Vec<_> = bl.iter().step_by(8).collect();
                    let n = some.iter().map(|b| b.2 - b.1).sum();
                    let (mut e, mut o) = (enc(name, l), vec![]);
                    row += &format!("{:9.1}", mb(n, best(3, || some.iter().map(|b| one(&mut e, &mut o, b)).sum()).0));
                }
                let (t, z) = best(5, || bl.par_iter().map_init(|| (enc(name, l), vec![]), |(e, o), b| one(e, o, b)).sum());
                row += &format!("{:12.0}{:9.3} |", mb(total, t), 100.0 * z as f64 / total as f64);
                if k == 1 && hist {
                    let f = &files[0];
                    let (t, z) = best(3, || bl.par_iter().map_init(|| (enc(name, l), vec![]), |(e, o), b| { let h = b.1.min(32768); e.block(&f[b.1 - h..b.2], h, b.2 == f.len(), o); o.len() }).sum());
                    row += &format!(" [+32K history {:.0} {:.3}] |", mb(total, t), 100.0 * z as f64 / total as f64);
                }
            }
            println!("{row}");
        }
    }
    println!("* 1T on every 8th block only");
}

/// The contenders in turn, several rounds, so that drift hits all alike. Medians, 16 threads.
fn duel(c: &Path) {
    let who = [("zflate", 5), ("zflate", 6), ("sirocco", 6), ("sirocco", 7), ("deflate-turbo", 6), ("zenflate", 6), ("libdeflate_nrp", 6), ("zlib-rs", 6), ("C libdeflate", 5), ("C libdeflate", 6)];
    for set in ["silesia", "enwik8", "source", "logs"] {
        let files = load(c, set);
        let whole: usize = files.par_iter().map_init(|| (enc("zlib-rs", 6), vec![]), |(e, o), f| { e.block(f, 0, true, o); o.len() }).sum();
        let bl = blocks(&files);
        let total: usize = files.iter().map(|f| f.len()).sum();
        let mut t = vec![vec![]; who.len()];
        let mut size = vec![0; who.len()];
        for _ in 0..11 {
            for (k, &(name, l)) in who.iter().enumerate() {
                let (s, z) = best(1, || bl.par_iter().map_init(|| (enc(name, l), vec![]), |(e, o), &(i, s, t)| { e.block(&files[i][s..t], 0, t == files[i].len(), o); o.len() }).sum());
                t[k].push(mb(total, s));
                size[k] = z;
            }
        }
        for (k, (name, l)) in who.iter().enumerate() {
            t[k].sort_by(f64::total_cmp);
            println!("{set:9}{name:>13} {l}: {:5.0} MB/s (quartiles {:.0}-{:.0})  {:.3}%  {:+.2}% vs whole-file zlib-rs 6", t[k][5], t[k][2], t[k][8], 100.0 * size[k] as f64 / total as f64, 100.0 * (size[k] as f64 / whole as f64 - 1.0));
        }
    }
}

/// Random blocks and 8,000 tiny files, one reused compressor.
fn small(c: &Path) {
    let (tiny, rnd) = (load(c, "tiny"), load(c, "incompressible"));
    println!("{:14}{:>12}{:>10}{:>18}{:>12}", "level 6", "tiny 1T", "size%", "random 1T", "size%");
    for &(name, ..) in CODECS {
        let (mut e, mut o) = (enc(name, 6), vec![]);
        let n: usize = tiny.iter().map(|f| f.len()).sum();
        let (t, z) = best(5, || tiny.iter().map(|f| { e.block(f, 0, true, &mut o); o.len() }).sum());
        let r = &rnd[0][..rnd[0].len().min(4 * BLOCK)];
        let (t2, z2) = best(3, || r.chunks(BLOCK).map(|b| { e.block(b, 0, false, &mut o); o.len() }).sum());
        println!("{name:14}{:12.1}{:10.2}{:18.0}{:12.3}", mb(n, t), 100.0 * z as f64 / n as f64, mb(r.len(), t2), 100.0 * z2 as f64 / r.len() as f64);
    }
}

/// Decoding single joined-style blocks: one ends in a sync flush and gets the empty final block `03 00`.
fn decode(c: &Path) {
    for set in ["silesia", "enwik8", "source"] {
        let files = load(c, set);
        let bl = blocks(&files);
        let total: usize = files.iter().map(|f| f.len()).sum();
        let z: Vec<(Vec<u8>, &[u8])> = bl.par_iter().map_init(|| enc("zlib-rs", 6), |e, &(i, s, t)| {
            let mut o = vec![];
            e.block(&files[i][s..t], 0, false, &mut o);
            o.extend([3, 0]);
            (o, &files[i][s..t])
        }).collect();
        println!("{set}: {} blocks\n{:14}{:>9}{:>9}  ok  without `03 00`", z.len(), "", "1T*", "16T");
        for &name in DECS {
            let mut d = dec(name);
            let mut buf = vec![0; BLOCK];
            let ok = z.iter().all(|(z, r)| d(z, &mut buf[..r.len()]) && buf[..r.len()] == **r);
            let bare = z.iter().take(20).all(|(z, r)| d(&z[..z.len() - 2], &mut buf[..r.len()]) && buf[..r.len()] == **r);
            let some: Vec<_> = z.iter().step_by(4).collect();
            let n = some.iter().map(|b| b.1.len()).sum();
            let (t, _) = best(5, || some.iter().map(|(z, r)| d(z, &mut buf[..r.len()]) as usize).sum());
            let (t2, _) = best(9, || z.par_iter().map_init(|| (dec(name), vec![0; BLOCK]), |(d, b), (z, r)| d(z, &mut b[..r.len()]) as usize).sum());
            println!("{name:14}{:9.0}{:9.0}  {ok}  {bare}", mb(n, t), mb(total, t2));
        }
    }
}

/// Every joinable codec, every set: the joined stream must decode in two unrelated decoders.
fn join(c: &Path) {
    for set in ["silesia", "enwik8", "source", "logs", "tiny", "incompressible"] {
        let files = load(c, set);
        for &(name, joins, hist, _) in CODECS {
            if !joins { continue; }
            for h in if hist { vec![0, 32768] } else { vec![0] } {
                let bad = files.par_iter().filter(|f| {
                    let mut e = enc(name, 6);
                    let (mut z, mut o) = (vec![], vec![]);
                    for (_, s, t) in blocks(std::slice::from_ref(f)) {
                        let from = s - s.min(h);
                        e.block(&f[from..t], s - from, t == f.len(), &mut o);
                        z.extend_from_slice(&o);
                    }
                    let mut r = vec![0; f.len()];
                    !["C libdeflate", "zlib-rs"].iter().all(|n| f.is_empty() || { r.fill(0); dec(n)(&z, &mut r) && r == **f })
                }).count();
                println!("{set:15}{name:14} history {h:5}: {} files, {bad} bad", files.len());
            }
        }
    }
}

/// The pairing fastzip would ship: zflate and sirocco pieces at every level and several block sizes, joined (two other
/// decoders) and piece by piece in sirocco with `03 00` appended. Prints sizes against whole-file zlib-rs 6.
fn ship(c: &Path) {
    for set in ["silesia", "enwik8", "source", "logs", "tiny", "incompressible"] {
        let files = load(c, set);
        let whole: usize = files.par_iter().map_init(|| (enc("zlib-rs", 6), vec![]), |(e, o), f| { e.block(f, 0, true, o); o.len() }).sum();
        for (who, (l, bs)) in ["zflate", "sirocco"].into_iter().flat_map(|w| (1..=9).map(|l| (l, BLOCK)).chain([(5, 64 << 10), (6, 64 << 10), (5, 300_000), (6, 4 << 20)]).map(move |x| (w, x))) {
            let r: Vec<(usize, bool)> = files.par_iter().map_init(|| (enc(who, l), dec("sirocco"), dec("C libdeflate"), dec("zlib-rs")), |(e, sir, a, b), f| {
                let (mut z, mut o, mut ok) = (vec![], vec![], true);
                let mut r = vec![0; f.len()];
                let n = f.len().div_ceil(bs).max(1);
                for i in 0..n {
                    let p = &f[i * bs..((i + 1) * bs).min(f.len())];
                    e.block(p, 0, i + 1 == n, &mut o);
                    z.extend_from_slice(&o);
                    if i + 1 < n { o.extend([3, 0]); }
                    ok &= p.is_empty() || sir(&o, &mut r[..p.len()]) && r[..p.len()] == *p;
                }
                for d in [a, b] { r.fill(0); ok &= f.is_empty() || d(&z, &mut r) && r == **f; }
                (z.len(), ok)
            }).collect();
            let size: usize = r.iter().map(|r| r.0).sum();
            println!("{set:15} {who} {l} blocks {:5} KiB: {} bad, size {:+.2}% vs whole-file zlib-rs 6", bs >> 10, r.iter().filter(|r| !r.1).count(), 100.0 * (size as f64 / whole as f64 - 1.0));
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = Path::new(&a[2]);
    match a[1].as_str() {
        "enc" => encode(c),
        "ship" => ship(c),
        "duel" => duel(c),
        "small" => small(c),
        "dec" => decode(c),
        "join" => join(c),
        _ => panic!("enc|small|dec|join"),
    }
}
