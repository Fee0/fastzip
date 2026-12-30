use fastzip::{Archive, ArchiveReader, Compressor, Entry, Extractor, Input, Level, Threads, Timestamps};
use harness::*;
use rayon::prelude::*;
use std::{num::NonZeroUsize, path::Path};

/// As many threads as fastzip picks itself, unless cores.py asks for a number.
fn all() -> Threads {
    let asked = std::env::var("FASTZIP_THREADS").ok().map(|n| n.parse().unwrap());
    asked.map_or(Threads::Auto, Threads::Exactly)
}

const ONE: Threads = Threads::Exactly(NonZeroUsize::MIN);

/// Large entries are read piece by piece, small ones at once.
fn one(r: &mut ArchiveReader, e: &Entry, s: &mut Sink) -> Res {
    if e.size() > 1 << 20 {
        r.read_to(e, &mut Pieces(s))?;
        s.end();
    } else {
        s.entry(r.read(e)?);
    }
    Ok(())
}
struct Pieces<'a>(&'a mut Sink);
impl std::io::Write for Pieces<'_> {
    fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
        self.0.chunk(d);
        Ok(d.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = Archive::from_bytes(d)?;
    let mut r = a.reader();
    for e in a.entries() {
        one(&mut r, e, s)?;
    }
    Ok(())
}
/// One reader per rayon chunk, as in the piz and rawzip adapters.
fn read_par(d: &'static [u8], s: &mut Sink) -> Res {
    let a = Archive::from_bytes(d)?;
    let proto: &Sink = s;
    let parts: Vec<_> = a.entries().par_iter()
        .fold(|| None, |k, e| {
            let (mut r, mut k) = k.unwrap_or_else(|| (a.reader(), proto.fork()));
            one(&mut r, e, &mut k).unwrap();
            Some((r, k))
        })
        .filter_map(|k| k.map(|k| k.1))
        .collect();
    parts.into_iter().for_each(|k| s.merge(k));
    Ok(())
}
fn write(files: &Files, t: Threads) -> Res<Vec<u8>> {
    let inputs = files.iter().map(|(n, d)| Input::memory(n.as_str(), d.as_slice()));
    Ok(Compressor::new().threads(t).compress_to_writer(inputs, Vec::new())?.1)
}
fn extract(z: &Path, d: &Path, t: Threads) -> Res {
    Extractor::new().threads(t).extract(&Archive::open(z)?, d)?;
    Ok(())
}
/// No other library here restores timestamps, nor does fastzip by default.
fn extract_timed(z: &Path, d: &Path, t: Threads) -> Res {
    Extractor::new().threads(t).timestamps(Timestamps::Restore).extract(&Archive::open(z)?, d)?;
    Ok(())
}
fn create(d: &Path, o: &Path, t: Threads) -> Res {
    Compressor::new().threads(t).compress([d], o)?;
    Ok(())
}
/// About as large as ISA-L's archives at its highest level.
fn fast(t: Threads) -> Compressor<'static> {
    Compressor::new().threads(t).level(Level::new(1).unwrap())
}
fn write_fast(files: &Files, t: Threads) -> Res<Vec<u8>> {
    let inputs = files.iter().map(|(n, d)| Input::memory(n.as_str(), d.as_slice()));
    Ok(fast(t).compress_to_writer(inputs, Vec::new())?.1)
}
fn create_fast(d: &Path, o: &Path, t: Threads) -> Res {
    fast(t).compress([d], o)?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("fastzip[1 thread]", false, Op::Read(read)),
        ("fastzip[1 thread]", false, Op::Write(|f| write(f, ONE))),
        ("fastzip[1 thread]", false, Op::Extract(|z, d| extract(z, d, ONE))),
        ("fastzip[1 thread]", false, Op::CreateFolder(|d, o| create(d, o, ONE))),
        ("fastzip[1 thread, timestamps]", false, Op::Extract(|z, d| extract_timed(z, d, ONE))),
        ("fastzip[timestamps]", true, Op::Extract(|z, d| extract_timed(z, d, all()))),
        ("fastzip[1 thread, level 1]", false, Op::Write(|f| write_fast(f, ONE))),
        ("fastzip[1 thread, level 1]", false, Op::CreateFolder(|d, o| create_fast(d, o, ONE))),
        ("fastzip[level 1]", true, Op::Write(|f| write_fast(f, all()))),
        ("fastzip[level 1]", true, Op::CreateFolder(|d, o| create_fast(d, o, all()))),
        ("fastzip", true, Op::Read(read_par)),
        ("fastzip", true, Op::Write(|f| write(f, all()))),
        ("fastzip", true, Op::Extract(|z, d| extract(z, d, all()))),
        ("fastzip", true, Op::CreateFolder(|d, o| create(d, o, all()))),
    ])
}
