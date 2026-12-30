//! Runs a C library through its shim.c, on one thread, or with one handle per thread for unpacking.
pub use harness;
use harness::*;
use std::{collections::HashSet, ffi::{c_char, c_int, c_void, CStr, CString}, fs::{self, File}, io::Write, path::{Path, PathBuf}, ptr::null, sync::atomic::{AtomicUsize, Ordering::Relaxed}};

#[repr(C)]
struct Out {
    ctx: *mut c_void,
    next: unsafe extern "C" fn(*mut c_void) -> usize,
    begin: unsafe extern "C" fn(*mut c_void, *const c_char),
    chunk: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    end: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct In {
    name: *const c_char,
    path: *const c_char,
    data: *const u8,
    size: usize,
}
extern "C" {
    fn shim_unpack(path: *const c_char, d: *const u8, n: usize, o: *const Out) -> c_int;
    fn shim_pack(i: *const In, count: usize, path: *const c_char, ctx: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> c_int;
}

enum To<'a> {
    Sink(Sink),
    Dir { root: &'a Path, made: HashSet<PathBuf>, file: Option<File> },
}
struct Worker<'a> {
    counter: &'a AtomicUsize,
    to: To<'a>,
}
unsafe extern "C" fn next(c: *mut c_void) -> usize {
    (*(c as *mut Worker)).counter.fetch_add(1, Relaxed)
}
unsafe extern "C" fn begin(c: *mut c_void, name: *const c_char) {
    if let To::Dir { root, made, file } = &mut (*(c as *mut Worker)).to {
        let p = root.join(CStr::from_ptr(name).to_str().unwrap());
        let dir = p.parent().unwrap();
        if !made.contains(dir) {
            fs::create_dir_all(dir).unwrap();
            made.insert(dir.into());
        }
        *file = Some(File::create(p).unwrap());
    }
}
unsafe extern "C" fn chunk(c: *mut c_void, d: *const u8, n: usize) {
    let d = if n == 0 { &[] } else { std::slice::from_raw_parts(d, n) };
    match &mut (*(c as *mut Worker)).to {
        To::Sink(s) => s.chunk(d),
        To::Dir { file, .. } => file.as_mut().unwrap().write_all(d).unwrap(),
    }
}
unsafe extern "C" fn end(c: *mut c_void) {
    match &mut (*(c as *mut Worker)).to {
        To::Sink(s) => s.end(),
        To::Dir { file, .. } => *file = None,
    }
}
fn cstr(p: &Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}
fn work(path: Option<&CString>, d: &[u8], counter: &AtomicUsize, to: To) -> Sink {
    let mut w = Worker { counter, to };
    let o = Out { ctx: &mut w as *mut _ as *mut c_void, next, begin, chunk, end };
    assert_eq!(unsafe { shim_unpack(path.map_or(null(), |p| p.as_ptr()), d.as_ptr(), d.len(), &o) }, 0, "library reported an error");
    match w.to {
        To::Sink(s) => s,
        _ => Sink::default(),
    }
}
fn threads(mt: bool) -> usize {
    if mt { std::thread::available_parallelism().unwrap().get() } else { 1 }
}
fn read(d: &'static [u8], s: &mut Sink, mt: bool) -> Res {
    let counter = AtomicUsize::new(0);
    let parts: Vec<Sink> = std::thread::scope(|t| {
        let v: Vec<_> = (0..threads(mt)).map(|_| { let (k, c) = (s.fork(), &counter); t.spawn(move || work(None, d, c, To::Sink(k))) }).collect();
        v.into_iter().map(|h| h.join().unwrap()).collect()
    });
    parts.into_iter().for_each(|p| s.merge(p));
    Ok(())
}
fn extract(z: &Path, d: &Path, mt: bool) -> Res {
    let (counter, z) = (AtomicUsize::new(0), cstr(z));
    std::thread::scope(|t| {
        for _ in 0..threads(mt) {
            t.spawn(|| work(Some(&z), &[], &counter, To::Dir { root: d, made: HashSet::new(), file: None }));
        }
    });
    Ok(())
}
unsafe extern "C" fn emit(c: *mut c_void, d: *const u8, n: usize) {
    (*(c as *mut Vec<u8>)).extend_from_slice(std::slice::from_raw_parts(d, n));
}
fn pack(files: &[(CString, CString, Option<&[u8]>)], to: Option<CString>) -> Vec<u8> {
    let v: Vec<In> = files.iter().map(|(n, p, d)| In { name: n.as_ptr(), path: p.as_ptr(), data: d.map_or(null(), |d| d.as_ptr()), size: d.map_or(0, |d| d.len()) }).collect();
    let mut out: Vec<u8> = vec![];
    let r = unsafe { shim_pack(v.as_ptr(), v.len(), to.as_ref().map_or(null(), |p| p.as_ptr()), &mut out as *mut _ as *mut c_void, emit) };
    assert_eq!(r, 0, "library reported an error");
    out
}
pub fn write(files: &Files) -> Res<Vec<u8>> {
    let v: Vec<_> = files.iter().map(|(n, d)| (CString::new(n.as_str()).unwrap(), CString::default(), Some(d.as_slice()))).collect();
    Ok(pack(&v, None))
}
pub fn create(_: &Path, files: &Paths, out: &Path) -> Res {
    let v: Vec<_> = files.iter().map(|(n, p)| (CString::new(n.as_str()).unwrap(), cstr(p), None)).collect();
    pack(&v, Some(cstr(out)));
    Ok(())
}
pub fn main(one: &'static str, all: &'static str) {
    harness::main(&[
        (one, false, Op::Read(|d, s| read(d, s, false))),
        (all, true, Op::Read(|d, s| read(d, s, true))),
        (one, false, Op::Extract(|z, d| extract(z, d, false))),
        (all, true, Op::Extract(|z, d| extract(z, d, true))),
        (one, false, Op::Write(write)),
        (one, false, Op::Create(create)),
    ])
}
