use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    for e in lzip_parallel::decompress_zip(d).map_err(|e| format!("{e:?}"))? {
        s.entry(&e.data);
    }
    Ok(())
}
fn main() {
    harness::main(&[("lzip-parallel", true, Op::Read(read))])
}
