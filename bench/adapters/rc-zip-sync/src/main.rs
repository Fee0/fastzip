use harness::*;
use rc_zip_sync::ReadZip;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = d.read_zip()?;
    for e in a.entries() {
        s.drain(&mut e.reader())?;
    }
    Ok(())
}
fn main() {
    harness::main(&[("rc-zip-sync", false, Op::Read(read))])
}
