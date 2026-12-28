use harness::*;
use oxiarc_archive::zip::{ZipReader, ZipWriter};
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = ZipReader::new(std::io::Cursor::new(d))?;
    for e in a.entries().to_vec() {
        s.entry(&a.extract(&e)?);
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = ZipWriter::new(Vec::new());
    for (n, d) in files {
        w.add_file(n, d)?;
    }
    Ok(w.into_inner()?)
}
fn main() {
    harness::main(&[("oxiarc-archive", false, Op::Read(read)), ("oxiarc-archive", false, Op::Write(write))])
}
