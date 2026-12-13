//! Compiles JS8Call's decoder, encoder and word tables. The vendored files stay
//! unmodified: the parts of JS8.cpp that need no Qt are copied out at build time.

use std::path::{Path, PathBuf};

/// Lines from `from` up to (not including) `to`, both matched from a line's start.
fn section<'a>(source: &'a str, from: &str, to: Option<&str>) -> &'a str {
    let at = |marker: &str| source.find(marker).unwrap_or_else(|| panic!("JS8.cpp: no {marker:?}"));
    &source[at(from)..to.map_or(source.len(), at)]
}

/// Two of the decoder's arrays are read where it never writes them: the symbol
/// spectra's last columns (`s`) and, in the faster speeds, the end of the
/// downsampled signal (`cd0`). In JS8Call they sit in fresh, zeroed memory; a
/// decoder made anew each period gets whatever the last one freed, and can then
/// miss signals. The copy built here starts them at zero.
fn zero_initialised(mut source: String) -> String {
    for (declared, name) in [("Mode::NSPS>", "s"), ("NP>", "cd0")] {
        let found = source
            .lines()
            .find(|l| l.contains(declared) && l.trim_end().ends_with(&format!(" {name};")))
            .unwrap_or_else(|| panic!("JS8.cpp: no member {name}"))
            .to_string();
        let started = format!("{}{{}};", found.trim_end().trim_end_matches(';'));
        source = source.replacen(&found, &started, 1);
    }
    source
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let vendor = Path::new("vendor/js8call");
    let source = std::fs::read_to_string(vendor.join("JS8.cpp")).expect("vendored source");
    let source = source.replace("\r\n", "\n");
    let decoder = section(&source, "#include \"JS8.hpp\"", Some("namespace JS8\n{\n    class Worker"));
    let encoder = section(&source, "// Public Interface - Encoding", None);
    // The encoder section starts inside its banner comment.
    let core = zero_initialised(format!("{decoder}\n{encoder}"));
    std::fs::write(out.join("js8_core.inc"), core).expect("writable");

    let kiss = Path::new("../ft8/vendor/ft8_lib");
    let macos = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");

    // So do the FFTW names, in case another module ever provides them.
    let fftw = ["plan_dft_1d", "plan_dft_r2c_1d", "execute", "destroy_plan"]
        .map(|n| (format!("fftwf_{n}"), format!("js8_fftwf_{n}")));

    let mut c = cc::Build::new();
    c.include("csrc/shim").include(kiss).opt_level(3).warnings(false);
    // Renamed so they do not collide with the copy the FT8 module links.
    for name in ["alloc", "stride", "cleanup", "next_fast_size"] {
        c.define(&format!("kiss_fft_{name}"), format!("js8_kiss_fft_{name}").as_str());
    }
    for name in ["kiss_fft", "kiss_fftr", "kiss_fftri", "kiss_fftr_alloc"] {
        c.define(name, format!("js8_{name}").as_str());
    }
    for (name, own) in &fftw {
        c.define(name, own.as_str());
    }
    c.file("csrc/fftw_shim.c").file(kiss.join("fft/kiss_fft.c")).file(kiss.join("fft/kiss_fftr.c"));
    if macos {
        c.flag_if_supported("-mmacosx-version-min=11.0");
    }

    let mut cpp = cc::Build::new();
    cpp.cpp(true)
        .std("c++20")
        .include("csrc/shim")
        .include("csrc")
        .include(vendor)
        .include(&out)
        .file("csrc/decoder.cpp")
        .file("csrc/jsc_tables.cpp")
        .file(vendor.join("jsc_map.cpp"))
        .file(vendor.join("jsc_list.cpp"))
        .opt_level(3)
        .warnings(false);
    for (name, own) in &fftw {
        cpp.define(name, own.as_str());
    }
    if macos {
        cpp.flag_if_supported("-mmacosx-version-min=11.0");
    }
    // The C++ library comes first: it calls into the C one.
    cpp.compile("shackstack_js8");
    c.compile("shackstack_js8_fft");

    for dir in ["vendor", "csrc"] {
        println!("cargo:rerun-if-changed={dir}");
    }
}
