//! ISA-L and libdeflate only know Deflate, not ZIP. rawzip reads the archives, and a minimal writer
//! makes them, so these numbers are close to the best a program built on the two can reach. Files are
//! shared out between threads; one file always stays on one thread, because neither library splits it.
use harness::*;
use std::{collections::{HashMap, HashSet}, ffi::{c_int, c_void}, fs::{self, File}, io::{BufWriter, Write}, path::{Path, PathBuf}, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, mpsc}};

type Raw = *mut c_void;
extern "C" {
    fn st_new(isal: c_int, level: c_int) -> Raw;
    fn st_free(s: Raw);
    fn st_crc(s: Raw, crc: u32, d: *const u8, n: usize) -> u32;
    fn st_bound(n: usize) -> usize;
    fn st_pack(s: Raw, i: *const u8, n: usize, o: *mut u8, cap: usize) -> usize;
    fn st_unpack(s: Raw, i: *const u8, n: usize, o: *mut u8, size: usize) -> c_int;
    fn st_stream(s: Raw, i: *const u8, n: usize, crc: *mut u32, ctx: Raw, piece: unsafe extern "C" fn(Raw, *const u8, usize)) -> c_int;
}
#[derive(Clone, Copy, PartialEq)]
struct Codec {
    isal: bool,
    level: i32,
}
const ISAL1: Codec = Codec { isal: true, level: 1 };
const ISAL3: Codec = Codec { isal: true, level: 3 };
const LIBDEFLATE: Codec = Codec { isal: false, level: 6 };

struct State(Raw, Codec, Vec<u8>);
impl State {
    fn new(c: Codec) -> State {
        State(unsafe { st_new(c.isal as c_int, c.level) }, c, vec![])
    }
    fn crc(&self, d: &[u8]) -> u32 {
        unsafe { st_crc(self.0, 0, d.as_ptr(), d.len()) }
    }
    fn pack(&mut self, d: &[u8]) -> Packed {
        let need = unsafe { st_bound(d.len()) };
        if self.2.len() < need {
            self.2.resize(need, 0);
        }
        let n = unsafe { st_pack(self.0, d.as_ptr(), d.len(), self.2.as_mut_ptr(), need) };
        assert!(n > 0, "compression failed");
        let stored = n >= d.len();
        Packed { crc: self.crc(d), size: d.len() as u32, stored, data: if stored { d.to_vec() } else { self.2[..n].to_vec() } }
    }
    fn unpack(&mut self, e: &Entry, to: &mut dyn FnMut(&[u8])) {
        if e.stored {
            assert_eq!(self.crc(e.data), e.crc);
            return to(e.data);
        }
        if self.1.isal && e.size > 1 << 20 {
            let (mut crc, mut to) = (0, to);
            unsafe extern "C" fn piece(c: Raw, d: *const u8, n: usize) {
                (*(c as *mut &mut dyn FnMut(&[u8])))(std::slice::from_raw_parts(d, n))
            }
            let r = unsafe { st_stream(self.0, e.data.as_ptr(), e.data.len(), &mut crc, &mut to as *mut _ as Raw, piece) };
            assert_eq!((r, crc), (0, e.crc));
            return;
        }
        if self.2.len() < e.size {
            self.2.resize(e.size, 0);
        }
        assert_eq!(unsafe { st_unpack(self.0, e.data.as_ptr(), e.data.len(), self.2.as_mut_ptr(), e.size) }, 0);
        let out = &self.2[..e.size];
        assert_eq!(self.crc(out), e.crc);
        to(out)
    }
}
impl Drop for State {
    fn drop(&mut self) {
        unsafe { st_free(self.0) }
    }
}
struct Packed {
    crc: u32,
    size: u32,
    stored: bool,
    data: Vec<u8>,
}
struct Entry<'a> {
    name: String,
    data: &'a [u8],
    size: usize,
    crc: u32,
    stored: bool,
}
fn index(d: &[u8]) -> Res<Vec<Entry<'_>>> {
    let a = rawzip::ZipArchive::from_slice(d)?;
    let mut es = a.entries();
    let mut v = vec![];
    while let Some(e) = es.next_entry()? {
        if e.is_dir() {
            continue;
        }
        let (start, end) = a.get_entry(e.wayfinder())?.compressed_data_range();
        v.push(Entry { name: e.file_path().try_normalize()?.as_ref().to_string(), data: &d[start as usize..end as usize], size: e.uncompressed_size_hint() as usize, crc: e.crc32(), stored: e.compression_method() == rawzip::CompressionMethod::STORE });
    }
    Ok(v)
}
fn threads(mt: bool) -> usize {
    if mt { std::thread::available_parallelism().unwrap().get() } else { 1 }
}
fn read(d: &'static [u8], s: &mut Sink, c: Codec, mt: bool) -> Res {
    let (v, next) = (index(d)?, AtomicUsize::new(0));
    let parts: Vec<Sink> = std::thread::scope(|t| {
        let h: Vec<_> = (0..threads(mt)).map(|_| {
            let (mut k, v, next) = (s.fork(), &v, &next);
            t.spawn(move || {
                let mut z = State::new(c);
                while let Some(e) = v.get(next.fetch_add(1, Relaxed)) {
                    z.unpack(e, &mut |d| k.chunk(d));
                    k.end();
                }
                k
            })
        }).collect();
        h.into_iter().map(|h| h.join().unwrap()).collect()
    });
    parts.into_iter().for_each(|p| s.merge(p));
    Ok(())
}
fn extract(z: &Path, d: &Path, c: Codec, mt: bool) -> Res {
    let map = unsafe { memmap2::Mmap::map(&File::open(z)?)? };
    let (v, next) = (index(&map)?, AtomicUsize::new(0));
    let dirs: HashSet<PathBuf> = v.iter().map(|e| d.join(&e.name).parent().unwrap().into()).collect();
    dirs.iter().for_each(|p| fs::create_dir_all(p).unwrap());
    std::thread::scope(|t| {
        for _ in 0..threads(mt) {
            t.spawn(|| {
                let mut z = State::new(c);
                while let Some(e) = v.get(next.fetch_add(1, Relaxed)) {
                    let mut f = File::create(d.join(&e.name)).unwrap();
                    z.unpack(e, &mut |d| f.write_all(d).unwrap());
                }
            });
        }
    });
    Ok(())
}
fn put16(o: &mut Vec<u8>, v: &[u16]) {
    v.iter().for_each(|x| o.extend(x.to_le_bytes()));
}
fn put32(o: &mut Vec<u8>, v: &[u32]) {
    v.iter().for_each(|x| o.extend(x.to_le_bytes()));
}
/// The fields that the local and the central header share.
fn common(p: &Packed, name: &str) -> Vec<u8> {
    let mut h = vec![];
    put16(&mut h, &[20, 1 << 11, if p.stored { 0 } else { 8 }, 0, 0x21]);
    put32(&mut h, &[p.crc, p.data.len() as u32, p.size]);
    put16(&mut h, &[name.len() as u16, 0]);
    h
}
/// Archives below 4 GiB and 65,536 files only.
fn pack(names: &[&str], content: &(dyn Fn(usize, &mut dyn FnMut(&[u8])) + Sync), out: &mut dyn Write, c: Codec, mt: bool) -> Res {
    let (next, (tx, rx)) = (AtomicUsize::new(0), mpsc::channel());
    std::thread::scope(|t| {
        for _ in 0..threads(mt) {
            let (tx, next) = (tx.clone(), &next);
            t.spawn(move || {
                let mut z = State::new(c);
                loop {
                    let i = next.fetch_add(1, Relaxed);
                    if i >= names.len() {
                        return;
                    }
                    content(i, &mut |d| tx.send((i, z.pack(d))).unwrap());
                }
            });
        }
        drop(tx);
        let (mut at, mut central, mut waiting) = (0u32, vec![], HashMap::new());
        for (i, name) in names.iter().enumerate() {
            while !waiting.contains_key(&i) {
                let (k, p) = rx.recv()?;
                waiting.insert(k, p);
            }
            let p: Packed = waiting.remove(&i).unwrap();
            let h = common(&p, name);
            out.write_all(b"PK\x03\x04")?;
            out.write_all(&h)?;
            out.write_all(name.as_bytes())?;
            out.write_all(&p.data)?;
            central.extend(b"PK\x01\x02\x14\0");
            central.extend(&h);
            put16(&mut central, &[0, 0, 0]);
            put32(&mut central, &[0, at]);
            central.extend(name.as_bytes());
            at += (4 + h.len() + name.len() + p.data.len()) as u32;
        }
        let n = names.len() as u16;
        let size = central.len() as u32;
        central.extend(b"PK\x05\x06\0\0\0\0");
        put16(&mut central, &[n, n]);
        put32(&mut central, &[size, at]);
        put16(&mut central, &[0]);
        out.write_all(&central)?;
        out.flush()?;
        Ok(())
    })
}
fn write(f: &Files, c: Codec, mt: bool) -> Res<Vec<u8>> {
    let mut out = vec![];
    let names: Vec<_> = f.iter().map(|(n, _)| n.as_str()).collect();
    pack(&names, &|i, to| to(&f[i].1), &mut out, c, mt)?;
    Ok(out)
}
fn create(f: &Paths, o: &Path, c: Codec, mt: bool) -> Res {
    let names: Vec<_> = f.iter().map(|(n, _)| n.as_str()).collect();
    pack(&names, &|i, to| to(&fs::read(&f[i].1).unwrap()), &mut BufWriter::with_capacity(1 << 20, File::create(o)?), c, mt)
}
macro_rules! cases {
    ($($name:literal $codec:ident),*) => { [$(
        ($name, false, Op::Write(|f| write(f, $codec, false))),
        (concat!($name, "+threads"), true, Op::Write(|f| write(f, $codec, true))),
        ($name, false, Op::Create(|_, f, o| create(f, o, $codec, false))),
        (concat!($name, "+threads"), true, Op::Create(|_, f, o| create(f, o, $codec, true))),
    )*] };
}
fn main() {
    let mut v = Vec::from(cases!("c:isa-l[level 1]" ISAL1, "c:isa-l" ISAL3, "c:libdeflate" LIBDEFLATE));
    v.extend([
        ("c:isa-l", false, Op::Read(|d, s| read(d, s, ISAL3, false))),
        ("c:isa-l+threads", true, Op::Read(|d, s| read(d, s, ISAL3, true))),
        ("c:isa-l", false, Op::Extract(|z, d| extract(z, d, ISAL3, false))),
        ("c:isa-l+threads", true, Op::Extract(|z, d| extract(z, d, ISAL3, true))),
        ("c:libdeflate", false, Op::Read(|d, s| read(d, s, LIBDEFLATE, false))),
        ("c:libdeflate+threads", true, Op::Read(|d, s| read(d, s, LIBDEFLATE, true))),
        ("c:libdeflate", false, Op::Extract(|z, d| extract(z, d, LIBDEFLATE, false))),
        ("c:libdeflate+threads", true, Op::Extract(|z, d| extract(z, d, LIBDEFLATE, true))),
    ]);
    harness::main(&v)
}
