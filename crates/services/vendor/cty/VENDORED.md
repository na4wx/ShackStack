# Vendored data

## cty.dat (callsign prefix / country file)

- Author: Jim Reisert, AD1C. Source site: https://www.country-files.com/
- File version marker inside the file: `VER20261130`.
- sha256: c3765c1ea8dd53a3753af85f853d37e2d2d2465fdfff88de2b3cd28181009433
- Unmodified (CRLF line endings kept). It was supplied to the build from a local copy; no commit id exists.
- Licence: `cty.dat_copyright.txt` is the notice that ships beside cty.dat in WSJT-X
  (https://git.code.sf.net/p/wsjt/wsjtx, commit b4f9a431bcf6449df8f37b56de79d48b665b044c). It is an MIT-style
  permission notice and must be distributed with the file. The WSJT-X copy of the data is older
  (`VER20250115`); the newer file carries no notice of its own, so the terms are taken from that
  WSJT-X notice and have not been re-checked against the website (no network in development).

## Ported code

`src/pskreporter.rs` (IPFIX layout) and `src/wspr.rs` (form fields) follow WSJT-X
`Network/PSKReporter.cpp` and `Network/wsprnet.cpp`, commit b4f9a431bcf6449df8f37b56de79d48b665b044c,
GPL-3.0-or-later. Interfaces by Edson Pereira PY2SDR, updated by Bill Somerville G4WJS.
