//! Compiles the vendored whisper.cpp and its ggml CPU backend, unmodified.

use std::path::Path;

fn main() {
    let vendor = Path::new("vendor/whisper");
    let ggml = vendor.join("ggml/src");
    let cpu = ggml.join("ggml-cpu");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => Some("arm"),
        Ok("x86_64") => Some("x86"),
        _ => None,
    };

    let build = |cpp: bool| {
        let mut b = cc::Build::new();
        b.cpp(cpp)
            .include(vendor.join("include"))
            .include(vendor.join("ggml/include"))
            .include(&ggml)
            .include(&cpu)
            .include("csrc")
            .include(vendor.join("src"))
            .define("GGML_USE_CPU", None)
            .define("WHISPER_VERSION", "\"1.9.6\"")
            // Far too slow unoptimised, even in debug builds.
            .opt_level(3)
            .warnings(false);
        if cpp {
            b.std("c++17");
        }
        if os == "macos" {
            b.define("_DARWIN_C_SOURCE", None).flag_if_supported("-mmacosx-version-min=11.0");
        } else if os == "linux" {
            b.define("_GNU_SOURCE", None);
        }
        if arch.is_none() {
            b.define("GGML_CPU_GENERIC", None);
        }
        b
    };

    let mut c = build(false);
    for file in ["ggml.c", "ggml-alloc.c", "ggml-quants.c"] {
        c.file(ggml.join(file));
    }
    c.file(cpu.join("ggml-cpu.c")).file(cpu.join("quants.c"));
    let mut cpp = build(true);
    cpp.file("csrc/wrapper.cpp").file(vendor.join("src/whisper.cpp"));
    for file in [
        "ggml.cpp",
        "ggml-backend.cpp",
        "ggml-backend-meta.cpp",
        "ggml-backend-dl.cpp",
        "ggml-backend-reg.cpp",
        "ggml-opt.cpp",
        "ggml-threading.cpp",
        "gguf.cpp",
    ] {
        cpp.file(ggml.join(file));
    }
    for file in [
        "ggml-cpu.cpp",
        "repack.cpp",
        "hbm.cpp",
        "traits.cpp",
        "amx/amx.cpp",
        "amx/mmq.cpp",
        "binary-ops.cpp",
        "unary-ops.cpp",
        "vec.cpp",
        "ops.cpp",
        "tiled/tiled.cpp",
        "tiled/tiled-kernel.cpp",
    ] {
        cpp.file(cpu.join(file));
    }
    if let Some(arch) = arch {
        let dir = cpu.join("arch").join(arch);
        c.file(dir.join("quants.c"));
        cpp.file(dir.join("repack.cpp"));
    }
    // The C++ library comes first: it calls into the C one.
    cpp.compile("shackstack_whisper");
    c.compile("shackstack_ggml");

    // ggml reads the processor's name from the registry.
    if os == "windows" {
        println!("cargo:rustc-link-lib=advapi32");
    }
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=csrc");
}
