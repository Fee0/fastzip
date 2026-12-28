use harness::*;
use rc_zip_tokio::ReadZip;
use tokio::io::AsyncReadExt;
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    tokio::runtime::Builder::new_current_thread().build()?.block_on(async {
        let a = d.read_zip().await?;
        let mut buf = vec![0; 64 << 10];
        for e in a.entries() {
            let mut r = e.reader();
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
fn main() {
    harness::main(&[("rc-zip-tokio", false, Op::Read(read))])
}
