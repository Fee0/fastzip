use harness::*;
use std::io::{BufWriter, Write};
fn create(files: &Paths, out: &std::path::Path, threads: usize) -> Res {
    let v: Vec<_> = files.iter().map(|(n, p)| fbz::zip::PathInput { source: p.clone(), archive_path: n.into() }).collect();
    let mut w = BufWriter::new(std::fs::File::create(out)?);
    fbz::zip::create_to_writer(&v, &mut w, fbz::EncodeOptions { threads, level: Some(6), ..Default::default() })?;
    w.flush()?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("fbz", true, Op::Create(|_, f, o| create(f, o, 0))),
        ("fbz[1 thread]", false, Op::Create(|_, f, o| create(f, o, 1))),
    ])
}
