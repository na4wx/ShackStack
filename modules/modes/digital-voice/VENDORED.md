# Vendored sources

Files under `vendor/` are unmodified upstream. `build.rs` compiles them; neither
project's build system is run.

## codec2 (vendor/codec2)
- Source: https://github.com/drowe67/codec2.git
- Commit: d5822013b381c85040e741438e80dcd1e7ba77a2 (version 1.2)
- Licence: LGPL-2.1 (`vendor/codec2/COPYING`)
- Taken: the library sources and headers of `src/`, `generate_codebook.c`, the codebook
  tables it is run over, and `cmake/version.h.in`.
- Built differently: `build.rs` generates the codebook C files and `codec2/version.h`,
  and renames the kiss_fft symbols so they cannot collide with another module's.
- Not built: FreeDV 2020/2020B (need the separate LPCNet library).

## libm17 (vendor/libm17)
- Source: https://github.com/M17-Project/libm17.git
- Commit: c749bb409c624baf3c189156c1c930630e981db1 (version 1.4.5)
- Licence: GPL-2.0-or-later (`vendor/libm17/LICENSE`, SPDX headers)
- Taken: `m17.c`, `m17.h` and the `decode`, `encode`, `math`, `payload`, `phy` sources.

## Test material (tests/fixtures)
- `hts1a.raw`: `raw/hts1a.raw` from the codec2 repository at the commit above (8 kHz, 16-bit
  mono speech).
