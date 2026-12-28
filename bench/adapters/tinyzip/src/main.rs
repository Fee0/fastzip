//! tinyzip leaves decompression to the caller; paired with flate2 on zlib-rs. No CRC check.
use harness::*;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = tinyzip::Archive::open(d).map_err(|e| format!("{e:?}"))?;
    for e in a.entries() {
        let e = e.map_err(|e| format!("{e:?}"))?;
        let r = e.data_range().map_err(|e| format!("{e:?}"))?.data_range;
        let r = &d[r.start as usize..r.end as usize];
        match e.compression().map_err(|e| format!("{e:?}"))? {
            tinyzip::Compression::Stored => s.drain(&mut { r })?,
            _ => s.drain(&mut flate2::bufread::DeflateDecoder::new(r))?,
        }
    }
    Ok(())
}
fn main() {
    harness::main(&[("tinyzip+flate2[zlib-rs]", false, Op::Read(read))])
}
