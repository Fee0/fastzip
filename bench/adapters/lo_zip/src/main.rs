use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = lo_zip::ZipArchive::new(d).map_err(|e| format!("{e:?}"))?;
    for n in a.entries() {
        s.entry(&a.read(n).map_err(|e| format!("{e:?}"))?);
    }
    Ok(())
}
fn main() {
    harness::main(&[("lo_zip", false, Op::Read(read))])
}
