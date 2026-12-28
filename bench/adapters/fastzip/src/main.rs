use fastzip_core::{Archive, Compressor, Extractor, Input, Threads};
use harness::*;
use rayon::prelude::*;
use std::{num::NonZeroUsize, path::Path};

const ONE: Threads = Threads::Exactly(NonZeroUsize::MIN);

fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = Archive::from_bytes(d)?;
    let mut r = a.reader();
    for e in a.entries() {
        s.entry(r.read(e)?);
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
            k.entry(r.read(e).unwrap());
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
fn create(d: &Path, o: &Path, t: Threads) -> Res {
    Compressor::new().threads(t).compress([d], o)?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("fastzip[1 thread]", false, Op::Read(read)),
        ("fastzip[1 thread]", false, Op::Write(|f| write(f, ONE))),
        ("fastzip[1 thread]", false, Op::Extract(|z, d| extract(z, d, ONE))),
        ("fastzip[1 thread]", false, Op::Create(|d, _, o| create(d, o, ONE))),
        ("fastzip", true, Op::Read(read_par)),
        ("fastzip", true, Op::Write(|f| write(f, Threads::Auto))),
        ("fastzip", true, Op::Extract(|z, d| extract(z, d, Threads::Auto))),
        ("fastzip", true, Op::Create(|d, _, o| create(d, o, Threads::Auto))),
    ])
}
