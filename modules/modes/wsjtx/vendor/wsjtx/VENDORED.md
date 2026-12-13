# WSJT-X sources

From https://git.code.sf.net/p/wsjt/wsjtx, commit b4f9a431bcf6449df8f37b56de79d48b665b044c (2025-02-04).
Copyright the WSJT-X authors (Joe Taylor K1JT and others, see `AUTHORS`). GPL-3.0-or-later, see `COPYING`.

Only the files Relay's helper programs need are copied, unmodified. In place of the rest:
`csrc/jt9.f90` (a one-line fix, see its header), `csrc/fftw_shim.c` (FFTW's calls on KISS FFT),
`csrc/crc.cpp` (in place of the Boost-based CRC files), `csrc/no_shmem.c`, and our drivers
`csrc/shackstack_gen.f90` and `csrc/shackstack_msk144.f90`.
`lib/gen4.f90` (the JT4 encoder) is from the same commit.
`src/sequence.rs` and `src/modes.rs` follow the message forms, auto-sequencing and mode limits of
`widgets/mainwindow.cpp` and `lib/jt4.f90` at that commit.
