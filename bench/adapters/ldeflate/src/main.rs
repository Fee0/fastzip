use harness::*;
use ldeflate::{Config, ZipEntry};
fn write(files: &Files, workers: usize) -> Res<Vec<u8>> {
    let e: Vec<_> = files.iter().map(|(n, d)| ZipEntry::new(n, d)).collect();
    Ok(ldeflate::zip_write(&e, &Config { workers, ..Default::default() })?) // level 6
}
fn main() {
    harness::main(&[
        ("ldeflate[1 worker]", false, Op::Write(|f| write(f, 1))),
        ("ldeflate", true, Op::Write(|f| write(f, 0))),
    ])
}
