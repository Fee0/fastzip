use harness::*;
use std::io::Cursor;
use zipcore::{Archive, FileOptions, ZipWriter};
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = Archive::new(Cursor::new(d))?;
    for i in 0..a.len() {
        s.entry(&a.read_entry(i)?);
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()))?;
    for (n, d) in files {
        w.add_file(n, d, &FileOptions::deflate(6))?;
    }
    Ok(w.finish()?.into_inner())
}
fn main() {
    harness::main(&[
        ("zipcore", false, Op::Read(read)),
        ("zipcore", false, Op::Write(write)),
        ("zipcore", false, Op::Extract(|z, d| { Archive::open(z)?.extract_all(d)?; Ok(()) })),
    ])
}
