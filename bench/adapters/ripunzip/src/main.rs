use harness::*;
use ripunzip::{NullProgressReporter, UnzipEngine, UnzipOptions};
fn go(z: &std::path::Path, d: &std::path::Path, st: bool) -> Res {
    UnzipEngine::for_file(std::fs::File::open(z)?).map_err(|e| e.to_string())?.unzip(UnzipOptions {
        output_directory: Some(d.into()),
        password: None,
        single_threaded: st,
        filename_filter: None,
        progress_reporter: Box::new(NullProgressReporter),
    }).map_err(|e| e.to_string())?;
    Ok(())
}
fn main() {
    harness::main(&[
        ("ripunzip", true, Op::Extract(|z, d| go(z, d, false))),
        ("ripunzip[single]", false, Op::Extract(|z, d| go(z, d, true))),
    ])
}
