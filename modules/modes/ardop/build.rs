fn main() {
    let mut build = cc::Build::new();
    build.include("vendor/src").include("vendor/lib").file("csrc/host.c").opt_level(3).warnings(false);
    build.flag_if_supported("-fno-common");
    for dir in ["vendor/src/common", "vendor/lib/rockliff"] {
        for file in std::fs::read_dir(dir).expect("vendored sources") {
            let path = file.expect("readable").path();
            if path.extension().is_some_and(|e| e == "c") {
                build.file(path);
            }
        }
    }
    // Match the deployment target Rust links for.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build.flag_if_supported("-mmacosx-version-min=11.0");
    }
    build.compile("shackstack_ardop");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=csrc");
}
