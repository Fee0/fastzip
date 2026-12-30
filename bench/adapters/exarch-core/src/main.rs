use exarch_core::*;
use harness::*;
fn main() {
    harness::main(&[
        ("exarch-core", false, Op::Extract(|z, d| { extract_archive(z, d, &SecurityConfig::permissive().with_max_file_size(1 << 30).with_max_total_size(4 << 30))?; Ok(()) })),
        ("exarch-core", false, Op::CreateFolder(|d, o| {
            create_archive(o, &[d], &CreationConfig::default().with_exclude_patterns(vec![]).with_include_hidden(true).with_compression_level(6)?)?;
            Ok(())
        })),
    ])
}
