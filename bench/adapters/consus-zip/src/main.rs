use consus_zip::{Method, ZipReader, ZipWriter};
use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = ZipReader::new(std::io::Cursor::new(d))?;
    for i in 0..a.entries().len() {
        s.entry(&a.read_entry(i)?);
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = ZipWriter::new(Vec::new());
    for (n, d) in files {
        w.add_entry(n, d, Method::Deflated)?;
    }
    Ok(w.finish()?)
}
fn main() {
    harness::main(&[("consus-zip", false, Op::Read(read)), ("consus-zip", false, Op::Write(write))])
}
