use harness::*;
use paperpaw_platform::{DirEntry, Storage, StorageError};
struct Mem(&'static [u8]);
impl Storage for Mem {
    fn read_at(&self, _: &str, o: u64, b: &mut [u8]) -> Result<usize, StorageError> {
        let s = self.0.get(o as usize..).unwrap_or(&[]);
        let n = s.len().min(b.len());
        b[..n].copy_from_slice(&s[..n]);
        Ok(n)
    }
    fn size(&self, _: &str) -> Result<u64, StorageError> { Ok(self.0.len() as u64) }
    fn write(&self, _: &str, _: &[u8]) -> Result<(), StorageError> { Err(StorageError::Unsupported) }
    fn append(&self, _: &str, _: &[u8]) -> Result<(), StorageError> { Err(StorageError::Unsupported) }
    fn list(&self, _: &str, _: &mut dyn FnMut(DirEntry<'_>)) -> Result<(), StorageError> { Err(StorageError::Unsupported) }
    fn remove(&self, _: &str) -> Result<(), StorageError> { Err(StorageError::Unsupported) }
}
fn read(d: &'static [u8], s: &mut Sink) -> Res {
    let m = Mem(d);
    let a = paperpaw_zip::ZipArchive::open(&m, "a").map_err(|e| format!("{e:?}"))?;
    for e in a.entries(&m) {
        let e = e.map_err(|e| format!("{e:?}"))?;
        a.stream(&m, &e, &mut |c| { s.chunk(c); true }).map_err(|e| format!("{e:?}"))?;
        s.end();
    }
    Ok(())
}
fn main() {
    harness::main(&[("paperpaw-zip", false, Op::Read(read))])
}
