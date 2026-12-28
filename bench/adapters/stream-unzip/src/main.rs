use harness::*;
fn take(r: &mut stream_unzip::ZipReader, s: &mut Sink) -> Res {
        for e in r.drain_entries() {
            if e.header().compression == 0 {
                s.entry(e.compressed_data());
            } else {
                s.entry(e.inflate().map_err(|e| format!("{e:?}"))?.data());
            }
        }
    Ok(())
}
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut r = stream_unzip::ZipReader::default();
    for c in d.chunks(64 << 10) {
        r.update(bytes::Bytes::from_static(c));
        take(&mut r, s)?;
    }
    r.finish();
    take(&mut r, s)
}
fn main() {
    harness::main(&[("stream-unzip", false, Op::Read(read))])
}
