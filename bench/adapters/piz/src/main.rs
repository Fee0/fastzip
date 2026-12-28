use harness::*;
use piz::ZipArchive;
use rayon::prelude::*;
use std::fs;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = ZipArchive::new(d)?;
    for e in a.entries() {
        s.drain(&mut a.read(e)?)?;
    }
    Ok(())
}
fn read_par(d: &'static [u8], s: &mut Sink) -> Res {
    let a = ZipArchive::new(d)?;
    let proto: &Sink = s;
    // One sink per rayon chunk, so its buffer is not reallocated for every entry.
    let v: Vec<Sink> = a.entries().par_iter().fold(|| None, |k: Option<Sink>, e| {
        let mut k = k.unwrap_or_else(|| proto.fork());
        k.drain(&mut a.read(e).unwrap()).unwrap();
        Some(k)
    }).flatten().collect();
    v.into_iter().for_each(|k| s.merge(k));
    Ok(())
}
/// The parallel extraction loop from piz's README.
fn extract_par(z: &std::path::Path, d: &std::path::Path) -> Res {
    let m = unsafe { memmap2::Mmap::map(&fs::File::open(z)?)? };
    let a = ZipArchive::new(&m)?;
    a.entries().par_iter().try_for_each(|e| -> std::io::Result<()> {
        let p = d.join(e.path.as_std_path());
        fs::create_dir_all(p.parent().unwrap())?;
        std::io::copy(&mut a.read(e).map_err(std::io::Error::other)?, &mut fs::File::create(p)?)?;
        Ok(())
    })?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("piz", false, Op::Read(read)),
        ("piz+rayon", true, Op::Read(read_par)),
        ("piz+rayon", true, Op::Extract(extract_par)),
    ])
}
