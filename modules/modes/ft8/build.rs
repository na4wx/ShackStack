fn main() {
    let lib = "vendor/ft8_lib";
    let mut build = cc::Build::new();
    for dir in ["ft8", "fft"] {
        for entry in std::fs::read_dir(format!("{lib}/{dir}")).expect("vendored sources") {
            let path = entry.expect("readable").path();
            if path.extension().is_some_and(|e| e == "c") {
                build.file(path);
            }
        }
    }
    build
        .file(format!("{lib}/common/monitor.c"))
        .file("csrc/wrapper.c")
        .include(lib)
        .include("csrc")
        .std("c11")
        .define("_GNU_SOURCE", None)
        .define("LOG_PRINTF(...)", "((void)0)")
        // Decoding is unusably slow unoptimised.
        .opt_level(3)
        .warnings(false);
    // The sources use variable-length arrays, which MSVC does not support.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.compiler("clang-cl");
        build.flag("-FIwindows_compat.h");
    }
    build.compile("shackstack_ft8");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:rustc-link-lib=m");
    }
    println!("cargo:rerun-if-changed={lib}");
    println!("cargo:rerun-if-changed=csrc");
}
