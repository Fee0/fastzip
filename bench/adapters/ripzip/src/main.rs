use harness::*;
use ripzip::{compress_directory, extract_to_directory, CompressionMethod, NoProgress};
fn main() {
    harness::main(&[
        ("ripzip", true, Op::Extract(|z, d| Ok(extract_to_directory(z, d, &NoProgress)?))),
        ("ripzip", true, Op::Create(|d, _, o| Ok(compress_directory(d, o, 6, CompressionMethod::Deflate, &NoProgress)?))),
    ])
}
