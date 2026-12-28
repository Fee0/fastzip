//! File-creation spike: what limits writing many small files on Windows?
//! Usage: spike-files <corpus dir> <work dir> <set> <rounds> [pause seconds [max file size [neutral]]]
//! `neutral` names the files 00000.bin and so on, which editors and indexers ignore.
//! With a pause: only the plain way on 16 threads, printed run by run.
//! Contents are in memory already. Deleting the tree is not timed. Files per second, median of the rounds.
use rayon::prelude::*;
use std::{collections::BTreeMap, fs::{self, File, FileTimes}, io::Write, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering::Relaxed}, time::{Instant, SystemTime}};
use windows_sys::{Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::NtCreateFile}, Win32::Foundation::UNICODE_STRING};

struct F { rel: PathBuf, dir: usize, name: Vec<u16>, data: Vec<u8> }
struct Set { files: Vec<F>, dirs: Vec<PathBuf> }

fn load(root: &Path) -> Set {
    fn walk(d: &Path, v: &mut Vec<PathBuf>) {
        for e in fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p, v) } else { v.push(p) }
        }
    }
    let mut v = vec![];
    walk(root, &mut v);
    v.sort();
    let mut dirs = BTreeMap::new();
    for p in &v { let n = dirs.len(); dirs.entry(p.parent().unwrap().strip_prefix(root).unwrap().to_path_buf()).or_insert(n); }
    let files = v.iter().map(|p| {
        let rel = p.strip_prefix(root).unwrap().to_path_buf();
        F { dir: dirs[rel.parent().unwrap()], name: p.file_name().unwrap().encode_wide().collect(), data: fs::read(p).unwrap(), rel }
    }).collect();
    let mut by = vec![PathBuf::new(); dirs.len()];
    for (d, i) in dirs { by[i] = d; }
    Set { files, dirs: by }
}
fn mkdirs(s: &Set, out: &Path) { for d in &s.dirs { fs::create_dir_all(out.join(d)).unwrap(); } }
fn plain(out: &Path, f: &F) { File::create(out.join(&f.rel)).unwrap().write_all(&f.data).unwrap(); }


/// NtCreateFile relative to an open directory, so the path is not parsed again for every file.
fn nt_create(dir: &File, name: &[u16]) -> File {
    unsafe {
        let mut us = UNICODE_STRING { Length: name.len() as u16 * 2, MaximumLength: name.len() as u16 * 2, Buffer: name.as_ptr() as *mut _ };
        let oa = OBJECT_ATTRIBUTES { Length: size_of::<OBJECT_ATTRIBUTES>() as u32, RootDirectory: dir.as_raw_handle(), ObjectName: &mut us, Attributes: 0x40, SecurityDescriptor: std::ptr::null_mut(), SecurityQualityOfService: std::ptr::null_mut() };
        let (mut h, mut io) = (std::ptr::null_mut(), std::mem::zeroed());
        // GENERIC-write rights + SYNCHRONIZE, FILE_CREATE, non-directory + synchronous
        let st = NtCreateFile(&mut h, 0x0010_0000 | 0x2 | 0x4 | 0x100, &oa, &mut io, std::ptr::null(), 0x80, 0, 2, 0x40 | 0x20, std::ptr::null(), 0);
        assert!(st >= 0, "NtCreateFile {st:x}");
        File::from(OwnedHandle::from_raw_handle(h))
    }
}

type Way = (&'static str, usize, fn(&Set, &Path));
fn each(s: &Set, f: impl Fn(&F) + Sync + Send) { s.files.par_iter().for_each(f) }
/// Whole directories as units of work, so threads seldom write to the same one.
fn by_dir(s: &Set, f: impl Fn(&F) + Sync + Send) {
    let mut g: Vec<Vec<&F>> = vec![vec![]; s.dirs.len()];
    for x in &s.files { g[x.dir].push(x); }
    g.sort_by_key(|v| std::cmp::Reverse(v.len()));
    g.par_iter().with_max_len(1).for_each(|v| v.iter().for_each(|x| f(x)));
}
fn std_ways(s: &Set, o: &Path) { mkdirs(s, o); each(s, |f| plain(o, f)) }

const WAYS: &[Way] = &[
    ("std, dirs once", 1, std_ways),
    ("std, dirs once", 2, std_ways),
    ("std, dirs once", 4, std_ways),
    ("std, dirs once", 8, std_ways),
    ("std, dirs once", 16, std_ways),
    ("std, dirs once", 32, std_ways),
    ("create_dir_all per file", 16, |s, o| each(s, |f| { fs::create_dir_all(o.join(&f.rel).parent().unwrap()).unwrap(); plain(o, f) })),
    ("one directory per thread", 16, |s, o| { mkdirs(s, o); by_dir(s, |f| plain(o, f)) }),
    ("one directory per thread", 8, |s, o| { mkdirs(s, o); by_dir(s, |f| plain(o, f)) }),
    ("no sharing", 16, |s, o| { mkdirs(s, o); each(s, |f| File::options().write(true).create_new(true).share_mode(0).open(o.join(&f.rel)).unwrap().write_all(&f.data).unwrap()) }),
    ("NtCreateFile by dir handle", 1, nt),
    ("NtCreateFile by dir handle", 8, nt),
    ("NtCreateFile by dir handle", 16, nt),
    ("NtCreateFile + mtime", 16, |s, o| { let d = open_dirs(s, o); let t = FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)); each(s, |f| { let mut h = nt_create(&d[f.dir], &f.name); h.write_all(&f.data).unwrap(); h.set_times(t).unwrap() }) }),
    ("+ set mtime", 16, |s, o| { mkdirs(s, o); let t = FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)); each(s, |f| { let mut h = File::create(o.join(&f.rel)).unwrap(); h.write_all(&f.data).unwrap(); h.set_times(t).unwrap() }) }),
    ("+ set_len first", 16, |s, o| { mkdirs(s, o); each(s, |f| { let mut h = File::create(o.join(&f.rel)).unwrap(); h.set_len(f.data.len() as u64).unwrap(); h.write_all(&f.data).unwrap() }) }),
    ("temp file + rename", 16, |s, o| { mkdirs(s, o); each(s, |f| { let p = o.join(&f.rel); let mut t = p.clone().into_os_string(); t.push(".tmp"); fs::write(&t, &f.data).unwrap(); fs::rename(&t, &p).unwrap() }) }),
    ("close on other threads", 16, |s, o| {
        mkdirs(s, o);
        let (tx, rx) = std::sync::mpsc::sync_channel::<File>(4096);
        let rx = std::sync::Mutex::new(rx);
        std::thread::scope(|sc| {
            for _ in 0..8 { sc.spawn(|| while let Ok(f) = { let r = rx.lock().unwrap().recv(); r } { drop(f) }); }
            s.files.par_iter().for_each_with(tx, |tx, f| { let mut h = File::create(o.join(&f.rel)).unwrap(); h.write_all(&f.data).unwrap(); tx.send(h).unwrap() });
        })
    }),
];
fn open_dirs(s: &Set, o: &Path) -> Vec<File> {
    mkdirs(s, o);
    s.dirs.iter().map(|d| File::options().read(true).custom_flags(0x0200_0000).open(o.join(d)).unwrap()).collect()
}
fn nt(s: &Set, o: &Path) {
    let d = open_dirs(s, o);
    each(s, |f| nt_create(&d[f.dir], &f.name).write_all(&f.data).unwrap())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut s = load(&Path::new(&a[1]).join(&a[3]));
    if let Some(max) = a.get(6) { // cut every file to this size
        for (i, f) in s.files.iter_mut().enumerate() {
            f.data.truncate(max.parse().unwrap());
            if a.len() > 7 { f.rel.set_file_name(format!("{i:05}.bin")); }
        }
    }
    let s = s;
    let rounds: usize = a[4].parse().unwrap();
    let n = s.files.len();

    println!("{}: {n} files, {} directories, {} bytes", a[3], s.dirs.len(), s.files.iter().map(|f| f.data.len()).sum::<usize>());
    let pools: BTreeMap<usize, rayon::ThreadPool> = WAYS.iter().map(|w| (w.1, rayon::ThreadPoolBuilder::new().num_threads(w.1).build().unwrap())).collect();
    let base = Path::new(&a[2]).join("files");
    let fresh = |k: usize| { let p = base.join(format!("{k}")); fs::create_dir_all(&p).unwrap(); p };
    let clean = |p: &Path| { pools[&16].install(|| s.files.par_iter().for_each(|f| { let _ = fs::remove_file(p.join(&f.rel)); })); fs::remove_dir_all(p).unwrap() };
    if let Some(pause) = a.get(5) {
        // Series: the same way (std, 16 threads) again and again, with a pause before each
        let pause = std::time::Duration::from_secs_f64(pause.parse().unwrap());
        for k in 0..rounds {
            std::thread::sleep(pause);
            let o = fresh(k);
            let at = Instant::now();
            pools[&16].install(|| std_ways(&s, &o));
            let e = at.elapsed().as_secs_f64();
            let at = Instant::now();
            clean(&o);
            print!("{:.0} (delete {:.1}s)  ", n as f64 / e, at.elapsed().as_secs_f64());
        }
        println!();
        return;
    }
    let mut t = vec![vec![]; WAYS.len()];
    for r in 0..rounds {
        for i in 0..WAYS.len() {
            let i = (i * 7 + r * 5) % WAYS.len(); // another order each round (7 is coprime to the count)
            let o = fresh(i);
            let w = &WAYS[i];
            let at = Instant::now();
            pools[&w.1].install(|| (w.2)(&s, &o));
            t[i].push(n as f64 / at.elapsed().as_secs_f64());
            if r == 0 { assert!(s.files.par_iter().all(|f| fs::read(o.join(&f.rel)).unwrap() == f.data), "{}", w.0); }
            clean(&o);
        }
    }
    for (w, v) in WAYS.iter().zip(&mut t) {
        v.sort_by(f64::total_cmp);
        println!("{:28}{:3} threads {:7.0} files/s  (range {:.0}-{:.0})", w.0, w.1, v[v.len() / 2], v[0], v[v.len() - 1]);
    }
    // Where the time of one file goes
    for th in [1usize, 16] {
        let o = fresh(99);
        mkdirs(&s, &o);
        let c: [AtomicU64; 3] = Default::default();
        let pool = &pools[&th];
        pool.install(|| each(&s, |f| {
            let p = o.join(&f.rel);
            let t0 = Instant::now(); let mut h = File::create(p).unwrap();
            let t1 = Instant::now(); h.write_all(&f.data).unwrap();
            let t2 = Instant::now(); drop(h);
            for (c, d) in c.iter().zip([t1 - t0, t2 - t1, t2.elapsed()]) { c.fetch_add(d.as_nanos() as u64, Relaxed); }
        }));
        println!("{th:2} threads, mean per file: create {} us, write {} us, close {} us", c[0].load(Relaxed) / n as u64 / 1000, c[1].load(Relaxed) / n as u64 / 1000, c[2].load(Relaxed) / n as u64 / 1000);
        clean(&o);
    }
    fs::remove_dir_all(&base).unwrap();
}
