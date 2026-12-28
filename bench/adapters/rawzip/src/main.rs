//! rawzip leaves compression to the caller, so it is paired with two decoders.
use harness::*;
use rawzip::{CompressionMethod, ZipArchive, ZipArchiveWriter};
use rayon::prelude::*;
use std::io::Write;

fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let a = ZipArchive::from_slice(d)?;
    let mut es = a.entries();
    while let Some(e) = es.next_entry()? {
        let l = a.get_entry(e.wayfinder())?;
        if e.compression_method() == CompressionMethod::STORE {
            s.drain(&mut l.verifying_reader(l.data()))?;
        } else {
            s.drain(&mut l.verifying_reader(flate2::bufread::DeflateDecoder::new(l.data())))?;
        }
    }
    Ok(())
}
type E = (&'static [u8], usize, u32, bool);
fn index(d: &'static [u8]) -> Res<Vec<E>> {
    let a = ZipArchive::from_slice(d)?;
    let mut es = a.entries();
    let mut v = vec![];
    while let Some(e) = es.next_entry()? {
        let (start, end) = a.get_entry(e.wayfinder())?.compressed_data_range();
        v.push((&d[start as usize..end as usize], e.uncompressed_size_hint() as usize, e.crc32(), e.compression_method() == CompressionMethod::STORE));
    }
    Ok(v)
}
fn one(z: &mut libdeflater::Decompressor, buf: &mut Vec<u8>, s: &mut Sink, e: &E) {
    let out = if e.3 { e.0 } else {
        if buf.len() < e.1 { buf.resize(e.1, 0); }
        let n = z.deflate_decompress(e.0, &mut buf[..e.1]).unwrap();
        &buf[..n]
    };
    assert_eq!(libdeflater::crc32(out), e.2);
    s.entry(out);
}
fn read_ld(d: &'static [u8], s: &mut Sink) -> Res {
    let (mut z, mut buf) = (libdeflater::Decompressor::new(), vec![]);
    for e in &index(d)? {
        one(&mut z, &mut buf, s, e);
    }
    Ok(())
}
fn read_ld_par(d: &'static [u8], s: &mut Sink) -> Res {
    let proto: &Sink = s;
    let parts: Vec<Sink> = index(d)?.par_iter()
        .fold(|| (libdeflater::Decompressor::new(), vec![], Forked(None)), |(mut z, mut b, mut k), e| {
            one(&mut z, &mut b, k.0.get_or_insert_with(|| proto.fork()), e);
            (z, b, k)
        })
        .filter_map(|t| t.2 .0)
        .collect();
    parts.into_iter().for_each(|p| s.merge(p));
    Ok(())
}
struct Forked(Option<Sink>);

fn write(files: &Files) -> Res<Vec<u8>> {
    let mut out = Vec::new();
    let mut a = ZipArchiveWriter::new(&mut out);
    for (n, d) in files {
        let (mut e, c) = a.new_file(n.as_str()).compression_method(CompressionMethod::DEFLATE).start()?;
        let mut w = c.wrap(flate2::write::DeflateEncoder::new(&mut e, flate2::Compression::new(6)));
        w.write_all(d)?;
        let (enc, desc) = w.finish()?;
        enc.finish()?;
        e.finish(desc)?;
    }
    a.finish()?;
    Ok(out)
}
fn main() {
    harness::main(&[
        ("rawzip+flate2[zlib-rs]", false, Op::Read(read)),
        ("rawzip+flate2[zlib-rs]", false, Op::Write(write)),
        ("rawzip+libdeflater", false, Op::Read(read_ld)),
        ("rawzip+libdeflater+rayon", true, Op::Read(read_ld_par)),
    ])
}
