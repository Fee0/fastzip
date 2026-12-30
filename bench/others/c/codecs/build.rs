fn main() {
    let c = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/other/c/x64-windows-static-md");
    println!("cargo:rerun-if-changed=shim.c");
    cc::Build::new().file("shim.c").include(c.join("include")).compile("shim");
    println!("cargo:rustc-link-search={}", c.join("lib").display());
    println!("cargo:rustc-link-lib=static=isa-l_static");
    println!("cargo:rustc-link-lib=static=deflatestatic");
}
