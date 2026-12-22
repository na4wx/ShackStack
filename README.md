# ShackStack

An amateur radio station application for desktop, with a headless service.

Over 200 operating modes ([list](docs/MODES.md)) from a sound card, a recording or an SDR, with a logbook and
radio control. It runs on macOS, Windows and Linux. Installers are on the
[releases page](https://github.com/na4wx/ShackStack/releases); they are unsigned, and the newest code on `main`
may be ahead of them.

**This is an early build.** Transmit has had very little use on a real radio: do the
[first test](docs/bench-checklist.md) into a dummy load at low power.

## Working

### Checked on a real radio
Receive only, with a Yaesu FT-991A on Linux Mint 22, mostly through the headless service
([details](docs/BLOCKERS.md)).

- Live audio from the radio's USB sound card: 30 minutes with no lost samples.
- CAT: reading frequency and mode over the same 30 minutes, and setting both.
- FT8 and FT4 decoding off air. In one FT8 comparison it decoded about 69% as many messages as WSJT-X.
- Audio resuming by itself after the USB cable is unplugged.

Transmit has had one short test: one FT8 CQ, sent twice at low power from the headless service, with the radio
reporting that it was transmitting. Reception of it by another station was not checked.

### Built, but only tested with recordings, simulations or its own signals
These are in the app, but don't rely on them until you have tried them.

- **Transmit:** push to talk, typed and timed modes, voice memories, STOP TX and a time-out timer. PTT by CAT,
  RTS, DTR or VOX.
- **Modes:** FT8/FT4 contacts with auto sequencing, the other WSJT-X modes, JS8, PSK, RTTY, CW receive, the
  fldigi modes, SSTV and weather fax, packet and APRS, ARDOP, FreeDV and M17.
- **Operating aids:** a calling queue for FT8, FT4 and the other modes with a guided exchange, repeated CQ and
  beacon sending, FT8 standard messages, editable macros, and country and distance on decodes.
- **Radio meters and power (current Yaesu radios):** S meter, power out, ALC and SWR, shown unscaled, and a power
  setting that can be remembered per mode.
- **Logbook:** contest logging, confirmations, QSL cards, and uploads to online logs.
- **Network:** DX cluster, reception reports and Winlink mail.
- **Station:** maps, satellite passes, saved frequencies, SDR and IQ receive, antenna and amplifier control.
- **Extras:** on-device voice to text for FM, AM and SSB, a signal inspector, and a low power setting for
  small computers.
- **Remote use:** a web interface for the headless service, and the desktop app as the screen for another
  computer's station, with that station's sound on your speakers. Transmitting from either is off unless the
  station service is started with `--allow-radio-transmit` ([read this first](docs/remote.md)).

## To be built

- FT8 Fox/Hound, and the Field Day, RTTY Roundup, EU VHF and WW contest messages.
- OFDM-3500, SCAMP OOK, SCAMP FSK fast and FreeDV 2020.
- Built-in TLS for remote access, and signed installers.
- Offline maps with roads and regions, and propagation (MUF) estimates.
- Starting an antenna tuning cycle from the app (the tuner can already be switched in or out), and vendor amplifier and switch protocols.
- Elecraft repeater settings, and cross-band and HF split.
- MIDI controllers in the Linux and Windows desktop apps.
- A WebGL waterfall, plugin screens and per-plugin permissions.
- FT8 and FT4 separate transmit and receive frequencies, a receive-frequency pane, and highlighting of new
  countries and grids.
- A JS8 list of stations heard, an APRS position-beacon builder and WSPR's random transmit percentage.
- Meters and power control for other makes, Kenwood TS-480/590 split, and blocking transmit on high SWR.
- Sending FSQ pictures and the other FSQ commands, DCS send-only on the IC-7100, battery status on Windows, and
  protocol versioning.

Still to be proven, rather than built: transmit on a real radio beyond that one test, the queue, repeat, meters
and power control, the other digital modes off air, other radios, and the desktop app on real Windows and Linux
machines.

VARA, D-STAR, DMR, Fusion and PACTOR are not planned: they need proprietary software or hardware.

## Linux USB audio
If a radio's sound card keeps disconnecting and the kernel log repeats `reset full-speed USB device`, the
cause may be outside ShackStack. On one FT-991A it was the `usbhid` driver claiming the codec's HID interface,
and the radio's audio also ran slow until its cable was moved to a port directly on the PC. See B2 and B21 in
[blockers](docs/BLOCKERS.md).

## Quick start

Needs C, C++ and Fortran compilers (for the decoders), Rust 1.97+, Node 24+ (with corepack) and Python 3 (only to regenerate fixtures).

- macOS (tested on Apple Silicon): Xcode command line tools and `brew install gcc` (gfortran).
- Linux (Debian 12, Ubuntu 22.04 or newer): Tauri 2 packages, on Debian `libwebkit2gtk-4.1-dev libasound2-dev build-essential
  gfortran libssl-dev librsvg2-dev libayatana-appindicator3-dev`.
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

## License
ShackStack is licensed GPL-3.0-or-later (`LICENSE`).
