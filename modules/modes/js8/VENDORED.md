# Vendored sources

## JS8Call

- Source: https://github.com/js8call/js8call.git
- Commit: a7ff1be0b389d287fdc56e2ea0d06962aa68127d (2025-12-05)
- Licence: GPL-3.0 (`vendor/js8call/COPYING`); (C) Jordan Sherer KN4CRD and the JS8Call contributors.

Unmodified copies, in `vendor/js8call/`:

| File | Use |
|---|---|
| `JS8.cpp`, `JS8.hpp`, `commons.h` | decoder and tone encoder |
| `jsc_map.cpp`, `jsc_list.cpp` | text compression dictionary |
| `lib/js8/genjs8.f90`, `js8_params.f90` | not built; the reference encoder behind the test vectors |

`build.rs` compiles the parts of `JS8.cpp` that need no Qt: everything before
`class Worker`, and the encoding section. The one change made to that copy: the
decoder's `s` and `cd0` arrays are zero-initialised, because both are read in
parts the decoder never writes (an upstream defect that fresh memory hides). `csrc/shim` stands in for the few Qt
declarations, for Boost (CRC, round, multi-index) and for the FFTW calls, which
`csrc/fftw_shim.c` provides over the KISS FFT vendored by `modules/modes/ft8`
(its symbols renamed with a `js8_` prefix).

Ported to Rust: `varicode.cpp` and `decodedtext.cpp` (`src/varicode.rs`),
`jsc.cpp` (`src/jsc.rs`), the message grouping of `mainwindow.cpp`
(`src/assembly.rs`) and the submode table of `JS8Submode.cpp`
(`src/submode.rs`).

The test vectors in `src/tests.rs` were printed by `genjs8.f90` with JS8Call's
`lib/crc.f90`, `lib/ft8/encode174.f90` and `ldpc_174_87_params.f90`, built with
gfortran and a C stand-in for its Boost CRC-12.

## Eigen

- Copied from JS8Call's `vendor/Eigen` at the commit above (`vendor/js8call/vendor/Eigen`), unmodified.
- Licence: MPL-2.0 (file headers); https://eigen.tuxfamily.org
