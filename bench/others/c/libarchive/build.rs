fn main() {
    let c = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/other/c/x64-windows-static-md");
    println!("cargo:rerun-if-changed=shim.c");
    cc::Build::new().file("shim.c").include("../common").include(c.join("include")).define("LIBARCHIVE_STATIC", None).define("ZIP_STATIC", None).define("MINIZ_STATIC_DEFINE", None).compile("shim");
    println!("cargo:rustc-link-search={}", c.join("lib").display());
    println!("cargo:rustc-link-lib=static=archive");
    println!("cargo:rustc-link-lib=static=libzs");
    println!("cargo:rustc-link-lib=advapi32");
    println!("cargo:rustc-link-lib=bcrypt");
    println!("cargo:rustc-link-lib=user32");
    println!("cargo:rustc-link-lib=crypt32");
    println!("cargo:rustc-link-lib=xmllite");
}
