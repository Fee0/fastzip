use harness::*;
fn read(z: &std::path::Path, s: &mut Sink) -> Res {
    // No way to list names, so they come from the corpus directory.
    let root = z.with_extension("");
    let mut a = unzipper::unzipper::Unzipper::new(z)?;
    let mut st = vec![root.clone()];
    while let Some(d) = st.pop() {
        for e in std::fs::read_dir(d)? {
            let p = e?.path();
            if p.is_dir() { st.push(p); continue; }
            s.entry(&a.get_file(&p.strip_prefix(&root)?.to_str().unwrap().replace('\\', "/"))?);
        }
    }
    Ok(())
}
fn main() {
    harness::main(&[("unzipper", false, Op::ReadFile(read))])
}
