use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = zip_core::ZipArchive::new(std::io::Cursor::new(d))?;
    for i in 0..a.len() {
        s.drain(&mut a.by_index(i)?)?;
    }
    Ok(())
}
fn main() {
    harness::main(&[("zip-forensic-core", false, Op::Read(read))])
}
