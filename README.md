# ShackStack

An amateur radio station application for desktop, with a headless service.

**State:** over 200 operating modes ([list](docs/MODES.md)), from a sound card, a recording or an SDR; a
logbook with contest, QSL and upload tools; DX cluster, reception reports, Winlink mail, maps and satellite
passes; radio tuning; optional on-device voice-to-text for FM, AM and SSB. Talk and send transmit on a connected radio, but **it has never keyed a real one**: do the
[first test](docs/bench-checklist.md) into a dummy load.
Most of it has only been tested against simulations or its own signals. See
[what is blocked or unbuilt](docs/BLOCKERS.md).

## Quick start

Needs C, C++ and Fortran compilers (for the decoders), Rust 1.97+, Node 24+ (with corepack) and Python 3 (only to regenerate fixtures).

- macOS (tested on Apple Silicon): Xcode command line tools and `brew install gcc` (gfortran).
- Linux (Debian 12, Ubuntu 22.04 or newer): Tauri 2 packages, on Debian `libwebkit2gtk-4.1-dev build-essential libssl-dev librsvg2-dev`.
- Windows (built and tested in CI only): MSVC build tools, LLVM `clang-cl` and WebView2.

```bash
corepack pnpm run bootstrap
```

```bash
corepack pnpm run dev
```

Headless service plus browser UI instead of the desktop shell:

```bash
corepack pnpm run dev:web
```

Without access tokens the service is loopback only with no sign-in. See [remote use](docs/remote.md).

## Credits

FT8/FT4 decoding is built on ft8_lib (MIT) and KISS FFT (BSD-3-Clause); see [CREDITS.md](CREDITS.md).

## Documents
- [Demo walkthrough](docs/DEMO.md)
- [Progress and next step](docs/PROGRESS.md)
- [Plan](docs/PLAN.md) and [feature ledger](docs/feature-ledger.md)
- [Architecture decisions](docs/adr/0001-architecture.md)
- [Blockers](docs/BLOCKERS.md) and [bench checklist](docs/bench-checklist.md)
- [Remote use and API](docs/remote.md), [plugin SDK](sdk/README.md), [packaging](docs/packaging.md)
- [Dependencies and licensing](docs/dependencies.md)

## Building
The WSJT-X modes need a Fortran compiler: `brew install gcc` on macOS, the `gfortran` package on Linux.
ShackStack is licensed GPL-3.0-or-later (`LICENSE`).
