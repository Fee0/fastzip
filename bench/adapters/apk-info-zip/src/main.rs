use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = apk_info_zip::ZipEntry::from_reader(std::io::Cursor::new(d)).map_err(|e| format!("{e:?}"))?;
    for n in a.namelist() {
        s.entry(&a.read(n).map_err(|e| format!("{e:?}"))?.0);
    }
    Ok(())
}
fn main() {
    harness::main(&[("apk-info-zip", false, Op::Read(read))])
}
