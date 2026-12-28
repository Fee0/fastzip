use futures_lite::{future::block_on, io::{AsyncReadExt, Cursor}};
use harness::*;
use async_zip::{base::{read::seek::ZipFileReader, write::ZipFileWriter}, Compression, DeflateOption, ZipEntryBuilder};

fn read(d: &'static [u8], s: &mut Sink) -> Res {
    block_on(async {
        let mut a = ZipFileReader::new(Cursor::new(d)).await?;
        let mut buf = vec![0; 64 << 10];
        for i in 0..a.file().entries().len() {
            let mut r = a.reader_with_entry(i).await?;
            loop {
                let n = r.read(&mut buf).await?;
                if n == 0 { break; }
                s.chunk(&buf[..n]);
            }
            s.end();
        }
        Ok(())
    })
}
fn write(files: &Files) -> Res<Vec<u8>> {
    block_on(async {
        let mut w = ZipFileWriter::new(Cursor::new(Vec::new()));
        for (n, d) in files {
            let e = ZipEntryBuilder::new(n.as_str().into(), Compression::Deflate).deflate_option(DeflateOption::Other(6));
            w.write_entry_whole(e, d).await?;
        }
        Ok(w.close().await?.into_inner())
    })
}
fn main() {
    harness::main(&[("astral_async_zip", false, Op::Read(read)), ("astral_async_zip", false, Op::Write(write))])
}
