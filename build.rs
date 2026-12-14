fn main() {
    cc::Build::new()
        .file("c/aurora_shim.c")
        .opt_level(3)
        .compile("aurora");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("linux") {
        println!("cargo:rustc-link-lib=m");
    }
    println!("cargo:rerun-if-changed=c/aurora_shim.c");
    println!("cargo:rerun-if-changed=c/aurora.c");
    println!("cargo:rerun-if-changed=build.rs");
}
