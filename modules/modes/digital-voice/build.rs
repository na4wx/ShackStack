//! Compiles the vendored codec2 (LGPL-2.1) and libm17 (GPL-2.0-or-later)
//! sources. codec2's codebook tables are generated the way its own build does
//! it: its `generate_codebook` tool is compiled for the build machine and run
//! over the text tables. Neither project's build system is used.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The library sources listed in codec2's src/CMakeLists.txt.
const CODEC2: &[&str] = &[
    "dump",
    "lpc",
    "nlp",
    "postfilter",
    "sine",
    "codec2",
    "codec2_fft",
    "cohpsk",
    "codec2_fifo",
    "fdmdv",
    "fm",
    "fsk",
    "fmfsk",
    "kiss_fft",
    "kiss_fftr",
    "linreg",
    "interp",
    "lsp",
    "mbest",
    "newamp1",
    "ofdm",
    "ofdm_mode",
    "phase",
    "quantise",
    "pack",
    "golay23",
    "freedv_api",
    "freedv_1600",
    "freedv_700",
    "freedv_2020",
    "freedv_fsk",
    "freedv_vhf_framing",
    "freedv_data_channel",
    "varicode",
    "modem_stats",
    "mpdecode_core",
    "phi0",
    "gp_interleaver",
    "interldpc",
    "filter",
    "HRA_112_112",
    "HRA_56_56",
    "HRAb_396_504",
    "H_256_768_22",
    "H_256_512_4",
    "HRAa_1536_512",
    "H_128_256_5",
    "H_2064_516_sparse",
    "H_4096_8192_3d",
    "H_16200_9720",
    "H_1024_2048_4f",
    "H_212_158",
    "ldpc_codes",
    "lpcnet_freq",
    "reliable_text",
];

/// Output file, table name and input files, as in the same CMakeLists.txt.
const CODEBOOKS: &[(&str, &str, &[&str])] = &[
    (
        "codebook",
        "lsp_cb",
        &["lsp1", "lsp2", "lsp3", "lsp4", "lsp5", "lsp6", "lsp7", "lsp8", "lsp9", "lsp10"],
    ),
    (
        "codebookd",
        "lsp_cbd",
        &["dlsp1", "dlsp2", "dlsp3", "dlsp4", "dlsp5", "dlsp6", "dlsp7", "dlsp8", "dlsp9", "dlsp10"],
    ),
    ("codebookjmv", "lsp_cbjmv", &["lspjmv1", "lspjmv2", "lspjmv3"]),
    ("codebookge", "ge_cb", &["gecb"]),
    ("codebooknewamp1", "newamp1vq_cb", &["train_120_1", "train_120_2"]),
    ("codebooknewamp1_energy", "newamp1_energy_cb", &["newamp1_energy_q"]),
    ("codebooknewamp2", "newamp2vq_cb", &["codes_450"]),
    ("codebooknewamp2_energy", "newamp2_energy_cb", &["newamp2_energy_q"]),
];

/// Kept apart from the kiss_fft that another mode links.
const RENAMED: &[&str] = &[
    "kiss_fft",
    "kiss_fft_alloc",
    "kiss_fft_stride",
    "kiss_fft_cleanup",
    "kiss_fft_next_fast_size",
    "kiss_fftr",
    "kiss_fftr_alloc",
    "kiss_fftri",
];

fn main() {
    let src = Path::new("vendor/codec2/src");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));

    let generator = build_generator(&src.join("generate_codebook.c"), &out);
    let mut tables = Vec::new();
    for (file, name, inputs) in CODEBOOKS {
        let run = Command::new(&generator)
            .arg(name)
            .args(inputs.iter().map(|i| src.join("codebook").join(format!("{i}.txt"))))
            .output()
            .expect("run generate_codebook");
        assert!(run.status.success(), "generate_codebook: {}", String::from_utf8_lossy(&run.stderr));
        let path = out.join(format!("{file}.c"));
        std::fs::write(&path, run.stdout).expect("write codebook");
        tables.push(path);
    }

    // codec2.h includes <codec2/version.h>; version 1.2.0 per its CMakeLists.txt.
    let version = std::fs::read_to_string("vendor/codec2/cmake/version.h.in")
        .expect("version template")
        .replace("@CODEC2_VERSION_MAJOR@", "1")
        .replace("@CODEC2_VERSION_MINOR@", "2")
        .replace("#cmakedefine CODEC2_VERSION_PATCH @CODEC2_VERSION_PATCH@", "")
        .replace("@CODEC2_VERSION@", "1.2");
    std::fs::create_dir_all(out.join("codec2")).expect("create include dir");
    std::fs::write(out.join("codec2/version.h"), version).expect("write version.h");

    let mut codec2 = library();
    codec2.include(&out).include(src).flag_if_supported("-std=gnu11").define("GIT_HASH", "\"d582201\"");
    // As codec2's build: only where the C library is glibc.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        codec2.define("_GNU_SOURCE", "1");
    }
    for name in RENAMED {
        codec2.define(name, format!("shackstack_c2_{name}").as_str());
    }
    codec2.files(CODEC2.iter().map(|f| src.join(format!("{f}.c")))).files(tables);
    codec2.compile("shackstack_codec2");

    let m17 = Path::new("vendor/libm17");
    let mut lib = library();
    lib.include(m17).file("csrc/m17_shim.c").file(m17.join("m17.c"));
    for dir in ["decode", "encode", "math", "payload", "phy"] {
        for file in std::fs::read_dir(m17.join(dir)).expect("vendored sources") {
            lib.file(file.expect("readable").path());
        }
    }
    lib.compile("shackstack_m17");

    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("unix") {
        println!("cargo:rustc-link-lib=m");
    }
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=csrc");
}

fn library() -> cc::Build {
    let mut build = cc::Build::new();
    build.opt_level(3).warnings(false);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Our <complex.h>, and complex arithmetic without calls into a runtime
        // library Microsoft's linker does not have.
        build.include("csrc/windows").flag("/clang:-fcx-limited-range");
    }
    // Match the deployment target Rust links for.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build.flag_if_supported("-mmacosx-version-min=11.0");
    }
    build
}

/// The generator runs during the build, so it is compiled for the build machine.
fn build_generator(source: &Path, out: &Path) -> PathBuf {
    let host = std::env::var("HOST").expect("set by cargo");
    let compiler = cc::Build::new().target(&host).host(&host).opt_level(1).warnings(false).get_compiler();
    let exe = out.join(format!("generate_codebook{}", std::env::consts::EXE_SUFFIX));
    let mut command = compiler.to_command();
    command.arg(source);
    if compiler.is_like_msvc() {
        command.arg(format!("/Fe{}", exe.display()));
        command.arg(format!("/Fo{}\\", out.display()));
    } else {
        command.arg("-o").arg(&exe).arg("-lm");
    }
    assert!(command.status().expect("run the C compiler").success(), "compiling generate_codebook failed");
    exe
}
