fn main() {
    let vendor = std::path::Path::new("vendor/fldigi");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include("csrc/shim")
        .include(vendor.join("include"))
        .include(vendor.join("mt63"))
        .file("csrc/host.cxx")
        .file("csrc/mode_info.cxx")
        .opt_level(3)
        .warnings(false);
    for dir in std::fs::read_dir(vendor).expect("vendored sources") {
        let dir = dir.expect("readable").path();
        if !dir.is_dir() || dir.ends_with("include") {
            continue;
        }
        for file in std::fs::read_dir(dir).expect("readable") {
            let path = file.expect("readable").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // Some upstream files are #included by another, not built alone.
            let included = name.starts_with("Feld")
                || matches!(name, "ifkp_varicode.cxx" | "fsq_varicode.cxx" | "rsid_defs.cxx");
            if !included && path.extension().is_some_and(|e| e == "cxx") {
                build.file(path);
            }
        }
    }
    // Headers the sources assume are already included.
    let forced =
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { "-FI" } else { "-include" };
    build.flag(forced).flag("std_includes.h");
    // Stand-ins for the Unix headers Microsoft's compiler does not have.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.include("csrc/windows");
    }
    // Match the deployment target Rust links for.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build.flag_if_supported("-mmacosx-version-min=11.0");
    }
    build.compile("shackstack_fldigi");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=csrc");
}
