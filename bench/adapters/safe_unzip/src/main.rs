use harness::*;
fn main() {
    harness::main(&[("safe_unzip", false, Op::Extract(|z, d| { safe_unzip::extract_file(d, z)?; Ok(()) }))])
}
