use async_deflate_zip::*;
use harness::*;
use tokio::io::AsyncWriteExt;
fn write(files: &Files) -> Res<Vec<u8>> {
    tokio::runtime::Builder::new_current_thread().build()?.block_on(async {
        let mut w = ZipWriter::new(Vec::new()).with_compression_level(CompressionLevel::new(6));
        for (n, d) in files {
            let mut e = w.start_file(n, &EntryOptions::file()).await?;
            e.write_all(d).await?;
            e.finish().await?;
        }
        Ok(w.finish().await?)
    })
}
fn main() {
    harness::main(&[("async-deflate-zip", false, Op::Write(write))])
}
