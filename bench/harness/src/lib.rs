//! Shared timing and checking code. Every adapter binary is one library in its own Cargo
//! package, so Cargo features (such as flate2 backends) never leak between libraries.
//!
//! Usage: <adapter> list | <adapter> run <variant> <op> <set> <corpus dir> <work dir>
use std::{
    error::Error,
    fs,
    hint::black_box,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub type Res<T = ()> = Result<T, Box<dyn Error>>;
pub type Files = [(String, Vec<u8>)];
pub type Paths = [(String, PathBuf)];

/// Receives decompressed entries. Hashes only during the untimed check run.
#[derive(Default)]
pub struct Sink {
    pub bytes: u64,
    sum: u64,
    check: bool,
    buf: Vec<u8>,
    crc: crc32fast::Hasher,
}

impl Sink {
    /// An empty sink for a worker thread; hand it back with `merge`.
    pub fn fork(&self) -> Sink {
        Sink { check: self.check, ..Default::default() }
    }
    pub fn merge(&mut self, o: Sink) {
        self.bytes += o.bytes;
        self.sum = self.sum.wrapping_add(o.sum);
    }
    /// Part of the current entry.
    pub fn chunk(&mut self, d: &[u8]) {
        self.bytes += black_box(d).len() as u64;
        if self.check {
            self.crc.update(d);
        }
    }
    pub fn end(&mut self) {
        if self.check {
            self.sum = self.sum.wrapping_add(std::mem::take(&mut self.crc).finalize() as u64);
        }
    }
    /// A whole entry the library returned in memory.
    pub fn entry(&mut self, d: &[u8]) {
        self.chunk(d);
        self.end();
    }
    /// A whole entry the library exposes as a reader; read in 64 KiB pieces.
    pub fn drain(&mut self, r: &mut dyn Read) -> Res {
        let mut buf = std::mem::take(&mut self.buf);
        buf.resize(64 << 10, 0);
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            self.chunk(&buf[..n]);
        }
        self.buf = buf;
        self.end();
        Ok(())
    }
}

pub enum Op {
    /// Decompress every entry of an archive held in memory.
    Read(fn(&'static [u8], &mut Sink) -> Res),
    /// The same for libraries that only accept a file. The file is in the OS cache.
    ReadFile(fn(&Path, &mut Sink) -> Res),
    /// Compress files held in memory into an archive in memory, deflate level 6.
    Write(fn(&Files) -> Res<Vec<u8>>),
    /// Library's own archive-to-directory function (archive, new directory).
    Extract(fn(&Path, &Path) -> Res),
    /// Files on disk to an archive (directory, files, archive). Listing the files is part of the time.
    Create(fn(&Path, &Paths, &Path) -> Res),
    /// The same for libraries that list the files themselves (directory, archive).
    CreateFolder(fn(&Path, &Path) -> Res),
}

impl Op {
    fn name(&self) -> &'static str {
        match self {
            Op::Read(_) | Op::ReadFile(_) => "read",
            Op::Write(_) => "write",
            Op::Extract(_) => "extract",
            Op::Create(_) | Op::CreateFolder(_) => "create",
        }
    }
}

/// variant name, whether it uses several threads, operation
pub type Case = (&'static str, bool, Op);

/// Kept lean, because it is part of the time when files are zipped from disk.
fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let mut v: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), e)).collect();
    v.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for (name, e) in v {
        let name = format!("{prefix}{name}");
        if e.file_type().unwrap().is_dir() {
            walk(&e.path(), &(name + "/"), out);
        } else {
            out.push((name, e.path()));
        }
    }
}

fn tree_sum(dir: &Path) -> (u64, u64, usize) {
    let mut v = vec![];
    walk(dir, "", &mut v);
    let mut s = Sink { check: true, ..Default::default() };
    for (_, p) in &v {
        s.entry(&fs::read(p).unwrap());
    }
    (s.bytes, s.sum, v.len())
}

/// Three timed runs at least; short ones repeat for 1.5 s; very slow ones stop after two.
fn sample(mut f: impl FnMut() -> Res<Duration>) -> Res<Vec<f64>> {
    let (mut t, mut total) = (vec![], 0.0);
    while (t.len() < 3 && !(t.len() == 2 && total > 15.0)) || (total < 1.5 && t.len() < 50) {
        let d = f()?.as_secs_f64();
        total += d;
        t.push(d);
    }
    Ok(t)
}

fn run(op: &Op, set: &str, corpus: &Path, work: &Path) -> Res<String> {
    let zip = corpus.join(format!("{set}.zip"));
    let dir = corpus.join(set);
    let out_zip = work.join("out.zip");
    let (times, extra) = match op {
        Op::Read(_) | Op::ReadFile(_) => {
            let data: &'static [u8] = Box::leak(fs::read(&zip)?.into_boxed_slice());
            let go = |s: &mut Sink| match op {
                Op::Read(f) => f(data, s),
                Op::ReadFile(f) => f(&zip, s),
                _ => unreachable!(),
            };
            let mut s = Sink { check: true, ..Default::default() };
            go(&mut s)?;
            let times = sample(|| {
                let mut s = Sink::default();
                let t = Instant::now();
                go(&mut s)?;
                Ok(t.elapsed())
            })?;
            (times, format!("\"bytes\":{},\"sum\":{}", s.bytes, s.sum))
        }
        Op::Write(f) => {
            let mut v = vec![];
            walk(&dir, "", &mut v);
            let files: Vec<_> = v.into_iter().map(|(n, p)| (n, fs::read(p).unwrap())).collect();
            let mut last = vec![];
            let times = sample(|| {
                last = vec![];
                let t = Instant::now();
                last = f(&files)?;
                Ok(t.elapsed())
            })?;
            fs::write(&out_zip, &last)?;
            (times, format!("\"zip_bytes\":{}", last.len()))
        }
        Op::Extract(f) => {
            fs::read(&zip)?; // warm the cache
            let mut n = 0;
            let mut check = None;
            // Deleting a tree makes NTFS stall for seconds afterwards, so the trees stay until run.settle().
            let mut times = vec![];
            while times.len() < 3 && times.iter().sum::<f64>() < 15.0 {
                if n > 0 {
                    std::thread::sleep(Duration::from_secs(3));
                }
                n += 1;
                let d = work.join(format!("x{n}"));
                fs::create_dir_all(&d)?;
                let t = Instant::now();
                f(&zip, &d)?;
                times.push(t.elapsed().as_secs_f64());
                if check.is_none() {
                    check = Some(tree_sum(&d));
                }
            }
            let (b, s, c) = check.unwrap();
            (times, format!("\"bytes\":{b},\"sum\":{s},\"files\":{c}"))
        }
        Op::Create(_) | Op::CreateFolder(_) => {
            let mut v = vec![];
            walk(&dir, "", &mut v);
            v.iter().for_each(|(_, p)| drop(fs::read(p).unwrap())); // warm the cache
            let times = sample(|| {
                let _ = fs::remove_file(&out_zip);
                let t = Instant::now();
                match op {
                    Op::Create(f) => {
                        let mut files = vec![];
                        walk(&dir, "", &mut files);
                        f(&dir, &files, &out_zip)?
                    }
                    Op::CreateFolder(f) => f(&dir, &out_zip)?,
                    _ => unreachable!(),
                }
                Ok(t.elapsed())
            })?;
            (times, format!("\"zip_bytes\":{}", fs::metadata(&out_zip)?.len()))
        }
    };
    Ok(format!("{{\"times\":{times:?},{extra}}}"))
}

pub fn main(cases: &[Case]) {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "list" {
        for (v, mt, op) in cases {
            println!("{{\"variant\":\"{v}\",\"mt\":{mt},\"op\":\"{}\"}}", op.name());
        }
        return;
    }
    let case = cases.iter().find(|c| c.0 == a[2] && c.2.name() == a[3]).expect("no such case");
    match run(&case.2, &a[4], Path::new(&a[5]), Path::new(&a[6])) {
        Ok(s) => println!("\n@@{s}"),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1)
        }
    }
}
