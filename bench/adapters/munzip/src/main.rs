use harness::*;
fn read(z: &std::path::Path, s: &mut Sink) -> Res {
    let mut f = std::fs::File::open(z)?;
    for e in munzip::IterableArchive::new(&mut f).map_err(|e| format!("{e:?}"))? {
        s.entry(&e.map_err(|e| format!("{e:?}"))?.buffer().map_err(|e| format!("{e:?}"))?);
    }
    Ok(())
}
fn main() {
    harness::main(&[("munzip", false, Op::ReadFile(read))])
}
