# fldigi modem sources

From https://git.code.sf.net/p/fldigi/fldigi, commit e7c3ab3709ad62a7d91829364eb48a05fa325c0d
(2026-07-29). Copyright Dave Freese W1HKJ and the authors in `AUTHORS`; many modes derive from
gmfsk (Tomi Manninen OH2BNS) and from work by Pawel Jalocha SP9VRC. GPL-3.0-or-later, see `COPYING`.

Only the modem, filter and coding files Relay builds are copied, without modification.
The rest of fldigi (its interface, radio control and sound) is not used; `csrc/` stands in for it.
`csrc/shim` also stands in for fldigi's picture, weather fax, IFKP and FSQ windows; the picture
packing in `csrc/shim/mfsk-pic.cxx` and the picture sizes are taken from fldigi's `*-pic.cxx`.
The `feld` fonts, `ifkp`, `fsq`, `navtex`, `wefax` and `rsid` sources and their headers
(with `crc8.h` and `fontdef.h`) are from the same commit.
`csrc/mode_info.cxx` is the mode table from `src/globals/globals.cxx` with the modem pointers removed.

The `scamp` sources and headers are from the same commit (`scamp_protocol.*` carry their own zlib-style
notice); `csrc/shim` stands in for its signal browser.

Ported to Rust from the same commit, not copied: `wwv/wwv.cxx`, `wwv/analysis.cxx` and `fmt/fmt.cxx`
(`src/measure.rs`); the directed commands and header check of `fsq/fsq.cxx` and `crc8.h` (`src/fsq.rs`); the
pixel mapping and line order of THOR and FSQ pictures (`src/picture.rs`, which reads them from the audio).
