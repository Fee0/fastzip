use harness::*;
fn main() {
    harness::main(&[("unzip", false, Op::Extract(|z, d| {
        unzip::Unzipper::new(std::fs::File::open(z)?, d).unzip()?;
        Ok(())
    }))])
}
