use harness::*;
use std::io::Cursor;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = eazip::Archive::new(Cursor::new(d))?;
    for i in 0..a.entries().len() {
        s.drain(&mut a.get_by_index(i).unwrap().read()?)?;
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = eazip::ArchiveWriter::new(Vec::new());
    let o = eazip::write::FileOptions::default().compression(eazip::CompressionMethod::DEFLATE, Some(6));
    for (n, d) in files {
        w.add_file(n, d.as_slice(), &o)?;
    }
    Ok(w.finish()?)
}
fn extract(z: &std::path::Path, d: &std::path::Path) -> Res {
    Ok(eazip::Archive::open(z)?.extract(d)?)
}
fn extract_par(z: &std::path::Path, d: &std::path::Path) -> Res {
    Ok(eazip::Archive::open_parallel(z)?.parallel_extract(d)?)
}
fn main() {
    harness::main(&[
        ("eazip", false, Op::Read(read)),
        ("eazip", false, Op::Write(write)),
        ("eazip", false, Op::Extract(extract)),
        ("eazip+parallel", true, Op::Extract(extract_par)),
    ])
}
