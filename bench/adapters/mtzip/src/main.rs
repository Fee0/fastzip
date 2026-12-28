use harness::*;
use mtzip::{level::CompressionLevel, ZipArchive};
use std::io::{BufWriter, Cursor, Write};
fn lvl() -> CompressionLevel { CompressionLevel::new(6).unwrap() }
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut a = ZipArchive::new();
    for (n, d) in files {
        a.add_file_from_memory(d.as_slice(), n.clone()).compression_level(lvl()).done();
    }
    let mut c = Cursor::new(Vec::new());
    a.write(&mut c)?;
    Ok(c.into_inner())
}
fn create(_: &std::path::Path, files: &Paths, out: &std::path::Path) -> Res {
    let mut a = ZipArchive::new();
    for (n, p) in files {
        a.add_file_from_fs(p.as_path(), n.clone()).compression_level(lvl()).done();
    }
    let mut f = BufWriter::new(std::fs::File::create(out)?);
    a.write(&mut f)?;
    f.flush()?;
    Ok(())
}
fn main() {
    harness::main(&[("mtzip", true, Op::Write(write)), ("mtzip", true, Op::Create(create))])
}
