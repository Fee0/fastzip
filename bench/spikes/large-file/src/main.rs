//! Where does the time go when one large file is unpacked, and what is the fastest way to write one?
//! Usage: spike-large-file stages <corpus> <work> [fastzip executable] | write <corpus> <work> <MB> [rounds]
use fastzip_core::{Archive, Extractor, Threads};
use std::{fs::{self, File, OpenOptions}, hint::black_box, path::Path, process::Command, sync::atomic::{AtomicUsize, Ordering::Relaxed}, thread, time::{Duration, Instant}};

const PIECE: usize = 1 << 20;

fn ms(f: impl FnOnce()) -> f64 { let t = Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 }
fn median(v: &mut [f64]) -> f64 { v.sort_by(f64::total_cmp); v[v.len() / 2] }

/// Runs all cases in turn, in changing order.
fn compare(rounds: usize, bytes: usize, mut cases: Vec<(String, Box<dyn FnMut() -> f64 + '_>)>) {
    let mut times = vec![vec![]; cases.len()];
    for r in 0..rounds {
        for k in 0..cases.len() {
            let k = (k * 7 + r * 3) % cases.len(); // needs a number of cases that 7 does not divide
            times[k].push(cases[k].1());
            thread::sleep(Duration::from_millis(100));
        }
    }
    for ((name, _), t) in cases.iter().zip(&mut times) {
        assert!(t.len() == rounds);
        let m = median(t);
        println!("{name:46} {m:7.1} ms (best {:6.1}) {:6.0} MB/s", t[0], bytes as f64 / 1e3 / m);
    }
}

fn threads(n: usize) -> Threads { Threads::Exactly(n.try_into().unwrap()) }

fn stages(corpus: &Path, work: &Path, exe: Option<&String>) {
    let zip = corpus.join("enwik8.zip");
    let bytes = fs::read(&zip).unwrap();
    let archive = Archive::from_bytes(&bytes[..]).unwrap();
    let entry = &archive.entries()[0];
    let (size, name_len) = (entry.size() as usize, entry.name().len());
    let start = 30 + name_len + u16::from_le_bytes([bytes[28], bytes[29]]) as usize;
    let data = &bytes[start..start + entry.compressed_size() as usize];
    let mut plain = vec![0u8; size];
    let decode = |out: &mut [u8]| assert!(sirocco::inflate::Decoder::new(sirocco::Format::Deflate).decompress(data, out, true).unwrap().done);
    decode(&mut plain);
    let mut reused = vec![0u8; size];
    let mut runs = 0;
    let mut out = |t: usize| { runs += 1; let d = work.join(format!("s{runs}")); let r = ms(|| { Extractor::new().threads(threads(t)).extract(&Archive::open(&zip).unwrap(), &d).unwrap(); }); fs::remove_dir_all(&d).unwrap(); r };
    let mut to_disk: Vec<f64> = vec![];
    let mut cases: Vec<(String, Box<dyn FnMut() -> f64>)> = vec![
        ("read the archive, 1 MiB at a time".into(), Box::new(|| ms(|| { use std::io::Read; let (mut f, mut b) = (File::open(&zip).unwrap(), vec![0; PIECE]); while f.read(&mut b).unwrap() > 0 {} }))),
        ("sirocco, all into reused memory".into(), Box::new(|| ms(|| decode(&mut reused)))),
        ("sirocco, all into new memory".into(), Box::new(|| ms(|| { let mut o = vec![0u8; size]; decode(&mut o); black_box(o); }))),
        ("checksum".into(), Box::new(|| ms(|| { black_box(crc_fast::crc32_iso_hdlc(&plain)); }))),
        ("copy 1 MiB pieces".into(), Box::new(|| { let mut b = vec![0u8; PIECE]; ms(|| for p in plain.chunks(PIECE) { b[..p.len()].copy_from_slice(p); black_box(&b); }) })),
    ];
    for t in [1, 2, 4, 16] {
        let (archive, zip) = (&archive, &zip);
        cases.push((format!("fastzip verify, archive in memory, {t} threads"), Box::new(move || ms(|| { Extractor::new().threads(threads(t)).verify(archive).unwrap(); }))));
        cases.push((format!("fastzip verify, archive on disk, {t} threads"), Box::new(move || ms(|| { Extractor::new().threads(threads(t)).verify(&Archive::open(zip).unwrap()).unwrap(); }))));
    }
    if let Some(exe) = exe {
        let zip = zip.clone();
        cases.push(("program: only --version".into(), Box::new(move || ms(|| { Command::new(exe).arg("--version").output().unwrap(); }))));
        cases.push(("program: test enwik8.zip, 1 thread".into(), Box::new(move || ms(|| { assert!(Command::new(exe).arg("t").arg(&zip).args(["-t", "1"]).output().unwrap().status.success()); }))));
    }

    compare(9, size, cases);
    for t in [1, 2, 3, 4, 8, 16] {
        to_disk.clear();
        for _ in 0..7 { to_disk.push(out(t)); thread::sleep(Duration::from_millis(300)); }
        let m = median(&mut to_disk);
        println!("{:46} {m:7.1} ms (best {:6.1}) {:6.0} MB/s", format!("fastzip extract to disk, {t} threads"), to_disk[0], size as f64 / 1e3 / m);
    }
}

#[repr(align(4096))]
#[derive(Clone, Copy)]
struct Page([u8; 4096]);

#[derive(Clone, Copy, PartialEq)]
enum How { Append, Presized, Growing, Reserved, Mapped, Direct }

#[cfg(windows)]
mod os {
    use std::{fs::{File, OpenOptions}, os::windows::{fs::{FileExt, OpenOptionsExt}, io::AsRawHandle}};
    pub const DIRECT: &str = "unbuffered (FILE_FLAG_NO_BUFFERING)";
    pub fn direct(o: &mut OpenOptions) -> &mut OpenOptions { o.custom_flags(0x2000_0000) }
    pub fn write_at(f: &File, mut b: &[u8], mut at: u64) { while !b.is_empty() { let n = f.seek_write(b, at).unwrap(); b = &b[n..]; at += n as u64 } }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn SetFileInformationByHandle(h: *mut std::ffi::c_void, class: i32, info: *const i64, len: u32) -> i32; }
    /// Reserves space without changing the file's length.
    pub fn reserve(f: &File, len: u64) {
        let len = len as i64;
        // SAFETY: FileAllocationInfo (5) takes one i64, which outlives the call.
        assert!(unsafe { SetFileInformationByHandle(f.as_raw_handle(), 5, &len, 8) } != 0);
    }
}
#[cfg(target_os = "linux")]
mod os {
    use std::{fs::{File, OpenOptions}, os::{fd::AsRawFd, unix::fs::{FileExt, OpenOptionsExt}}};
    pub const DIRECT: &str = "unbuffered (O_DIRECT)";
    pub fn direct(o: &mut OpenOptions) -> &mut OpenOptions { o.custom_flags(0o40000) }
    pub fn write_at(f: &File, b: &[u8], at: u64) { f.write_all_at(b, at).unwrap() }
    unsafe extern "C" { fn fallocate(fd: i32, mode: i32, offset: i64, len: i64) -> i32; }
    pub fn reserve(f: &File, len: u64) {
        // SAFETY: no pointers are passed.
        assert!(unsafe { fallocate(f.as_raw_fd(), 0, 0, len as i64) } == 0);
    }
}

fn write_file(path: &Path, source: &[Page], len: usize, how: How, writers: usize) -> f64 {
    // SAFETY: Page is plain bytes without padding.
    let bytes = unsafe { std::slice::from_raw_parts(source.as_ptr().cast::<u8>(), source.len() * 4096) };
    let piece = |i: usize| { let at = i * PIECE % bytes.len(); &bytes[at..at + PIECE] };
    let pieces = len / PIECE;
    ms(|| {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        if how == How::Direct { os::direct(&mut options); }
        let file = options.open(path).unwrap();
        match how {
            How::Presized | How::Mapped | How::Direct => file.set_len(len as u64).unwrap(),
            How::Reserved => os::reserve(&file, len as u64),
            How::Append | How::Growing => {}
        }
        if how == How::Append {
            use std::io::Write;
            for i in 0..pieces { (&file).write_all(piece(i)).unwrap() }
            return;
        }
        let next = AtomicUsize::new(0);
        // SAFETY: nothing else uses this new file.
        let mapped = (how == How::Mapped).then(|| unsafe { memmap2::MmapOptions::new().map_mut(&file) }.unwrap());
        let target = mapped.as_ref().map_or(0, |m| m.as_ptr() as usize);
        thread::scope(|s| for _ in 0..writers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Relaxed);
                if i >= pieces { break }
                if how == How::Mapped {
                    // SAFETY: each piece is written by one thread and lies inside the mapping.
                    unsafe { std::ptr::copy_nonoverlapping(piece(i).as_ptr(), (target + i * PIECE) as *mut u8, PIECE) }
                } else { os::write_at(&file, piece(i), (i * PIECE) as u64) }
            });
        });
    })
}

fn write(corpus: &Path, work: &Path, mb: usize, rounds: usize) {
    let text = fs::read(corpus.join("enwik8/enwik8")).unwrap();
    let source: Vec<Page> = text.chunks_exact(4096).map(|c| Page(c.try_into().unwrap())).take(90 << 8).collect();
    let len = mb * PIECE;
    let mut cases: Vec<(String, Box<dyn FnMut() -> f64>)> = vec![];
    let mut add = |name: &str, how: How, writers: usize| {
        let (path, source) = (work.join("large"), &source);
        cases.push((format!("{name}, {writers} threads"), Box::new(move || {
            let t = write_file(&path, source, len, how, writers);
            assert_eq!(fs::metadata(&path).unwrap().len(), len as u64);
            fs::remove_file(&path).unwrap();
            thread::sleep(Duration::from_millis(200));
            t
        })));
    };
    add("one piece after the other", How::Append, 1);
    for w in [1, 2, 4, 8] { add("full length first (fastzip now)", How::Presized, w) }
    add("growing", How::Growing, 4);
    for w in [1, 4] { add("space reserved, growing", How::Reserved, w) }
    for w in [1, 4, 8, 16] { add("memory-mapped", How::Mapped, w) }
    for w in [1, 2, 4, 8] { add(os::DIRECT, How::Direct, w) }
    if cases.len() % 7 == 0 { panic!("add a case") }
    compare(rounds, len, cases);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (corpus, work) = (Path::new(&a[2]), Path::new(&a[3]));
    fs::create_dir_all(work).unwrap();
    match a[1].as_str() {
        "stages" => stages(corpus, work, a.get(4)),
        "write" => write(corpus, work, a[4].parse().unwrap(), a.get(5).map_or(7, |r| r.parse().unwrap())),
        other => panic!("{other}?"),
    }
    fs::remove_dir_all(work).unwrap();
}
