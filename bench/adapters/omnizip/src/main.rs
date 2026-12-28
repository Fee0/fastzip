//! omnizip has no level setting for deflate in ZIP.
use harness::*;
use omnizip::{archive_core::{write_options::WriteOptions, NewEntry}, zip::*};
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = ZipStreamReader::new(std::io::Cursor::new(d))?;
    for i in 0..a.entries().len() {
        s.drain(&mut a.open_entry(i)?)?;
    }
    Ok(())
}
/// The API wants owned (entry, data) pairs, so this includes one copy of the input.
fn write(files: &Files, threads: usize) -> Res<Vec<u8>> {
    let o = WriteOptions::deterministic();
    let v: Vec<_> = files.iter().map(|(n, d)| (NewEntry::file(n.clone(), &o), d.clone())).collect();
    Ok(parallel_create(&v, ZipMethod::Deflate, threads)?)
}
fn main() {
    harness::main(&[
        ("omnizip", false, Op::Read(read)),
        ("omnizip", false, Op::Write(|f| write(f, 1))),
        ("omnizip+parallel(16)", true, Op::Write(|f| write(f, 16))),
    ])
}
