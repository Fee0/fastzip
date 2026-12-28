use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = unarc_rs::unified::ArchiveFormat::Zip.open(std::io::Cursor::new(d))?;
    while let Some(e) = a.next_entry()? {
        s.entry(&a.read(&e)?);
    }
    Ok(())
}
fn main() {
    harness::main(&[("unarc-rs", false, Op::Read(read))])
}
