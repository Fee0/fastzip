use harness::*;
use s_zip::{StreamingZipReader, StreamingZipWriter};
fn read(z: &std::path::Path, s: &mut Sink) -> Res {
    let mut a = StreamingZipReader::open(z)?;
    for e in a.entries().to_vec() {
        s.drain(&mut a.read_entry_streaming(&e)?)?;
    }
    Ok(())
}
fn write(files: &Files) -> Res<Vec<u8>> {
    let mut w = StreamingZipWriter::from_writer_with_compression(std::io::Cursor::new(Vec::new()), 6)?;
    for (n, d) in files {
        w.start_entry(n)?;
        w.write_data(d)?;
    }
    Ok(w.finish()?.into_inner())
}
fn extract(z: &std::path::Path, d: &std::path::Path) -> Res {
    Ok(StreamingZipReader::open(z)?.extract_all(d)?)
}
fn create_par(_: &std::path::Path, files: &Paths, out: &std::path::Path) -> Res {
    tokio::runtime::Runtime::new()?.block_on(async {
        let mut w = s_zip::AsyncStreamingZipWriter::with_compression(out, 6).await?;
        let c = s_zip::ParallelConfig::default().with_max_concurrent(16)?.with_compression_level(6);
        w.write_entries_parallel(files.iter().map(|(n, p)| s_zip::ParallelEntry::new(n.clone(), p)).collect(), c).await?;
        w.finish().await?;
        Ok(())
    })
}
fn main() {
    harness::main(&[
        ("s-zip", false, Op::ReadFile(read)),
        ("s-zip", false, Op::Write(write)),
        ("s-zip", false, Op::Extract(extract)),
        ("s-zip+parallel(16)", true, Op::Create(create_par)),
    ])
}
