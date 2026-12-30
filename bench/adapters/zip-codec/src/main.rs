use harness::*;
use zip_codec::{extract::ExtractPolicy, Archive as _, ArchiveBuilder as _, ZipArchive, ZipEncoder};
fn rt() -> tokio::runtime::Runtime { tokio::runtime::Runtime::new().unwrap() }
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    rt().block_on(async {
        let mut a = ZipArchive::open(std::io::Cursor::new(d)).await?;
        let mut buf = vec![];
        for i in 0..a.entries().len() {
            let Some(zip_codec::Member::File { mut payload, .. }) = a.member(i).await? else { return Err("not a file".into()) };
            buf.clear();
            payload.read_to_end(&mut buf).await?;
            s.entry(&buf);
        }
        Ok(())
    })
}
fn extract(z: &std::path::Path, d: &std::path::Path) -> Res {
    rt().block_on(async {
        ZipArchive::open(tokio::fs::File::open(z).await?).await?.extract_in(d, ExtractPolicy::default()).await?;
        Ok(())
    })
}
/// Files are only compressed in parallel when added as a batch, so this hands over the directory.
fn create(dir: &std::path::Path, out: &std::path::Path, par: usize) -> Res {
    rt().block_on(async {
        let mut f = tokio::fs::File::create(out).await?;
        let mut e = ZipEncoder::new(&mut f).with_deflate_level(6)?.with_parallelism(par).builder();
        e.add_directory_all(dir).await?;
        e.finish().await?;
        Ok(())
    })
}
fn main() {
    harness::main(&[
        ("zip-codec", false, Op::Read(read)),
        // Tokio runs its file operations on a thread pool: 7 busy threads while extracting.
        ("zip-codec", true, Op::Extract(extract)),
        ("zip-codec", false, Op::CreateFolder(|d, o| create(d, o, 1))),
        ("zip-codec+parallelism(16)", true, Op::CreateFolder(|d, o| create(d, o, 16))),
    ])
}
