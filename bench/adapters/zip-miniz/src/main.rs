use harness::*;
use rayon::prelude::*;
use std::{fs, fs::File, io::{BufReader, BufWriter, Cursor, Write}};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

fn opts() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).compression_level(Some(6))
}
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let mut a = ZipArchive::new(Cursor::new(d))?;
    for i in 0..a.len() {
        s.drain(&mut a.by_index(i)?)?;
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in files {
        w.start_file(n.as_str(), opts())?;
        w.write_all(d)?;
    }
    Ok(w.finish()?.into_inner())
}
fn write_par(files: &Files) -> Res<Vec<u8>> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.par_append_data(files.par_iter().map(|(n, d)| (n.as_str(), opts(), d.as_slice())))?;
    Ok(w.finish()?.into_inner())
}
fn extract(z: &std::path::Path, d: &std::path::Path) -> Res {
    Ok(ZipArchive::new(BufReader::new(File::open(z)?))?.extract(d)?)
}
fn extract_par(z: &std::path::Path, d: &std::path::Path) -> Res {
    let mut a = ZipArchive::new(BufReader::new(File::open(z)?))?;
    Ok(a.par_extract_with_reader_factory(d, || Ok(BufReader::new(File::open(z)?)))?)
}
fn create(_: &std::path::Path, files: &Paths, out: &std::path::Path) -> Res {
    let mut w = ZipWriter::new(BufWriter::new(File::create(out)?));
    for (n, p) in files {
        w.start_file(n.as_str(), opts())?;
        std::io::copy(&mut File::open(p)?, &mut w)?;
    }
    w.finish()?.flush()?;
    Ok(())
}
fn create_par(_: &std::path::Path, files: &Paths, out: &std::path::Path) -> Res {
    let mut w = ZipWriter::new(BufWriter::new(File::create(out)?));
    w.par_append_data(files.par_iter().map(|(n, p)| (n.as_str(), opts(), fs::read(p).unwrap())))?;
    w.finish()?.flush()?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("zip[miniz_oxide]", false, Op::Read(read)),
        ("zip[miniz_oxide]", false, Op::Write(write)),
        ("zip[miniz_oxide]", false, Op::Extract(extract)),
        ("zip[miniz_oxide]", false, Op::Create(create)),
        ("zip[miniz_oxide]+rayon", true, Op::Write(write_par)),
        ("zip[miniz_oxide]+rayon", true, Op::Extract(extract_par)),
        ("zip[miniz_oxide]+rayon", true, Op::Create(create_par)),
    ])
}
