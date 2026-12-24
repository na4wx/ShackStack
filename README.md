# ShackStack

**An amateur radio station in one app: decode, transmit, tune the radio and keep the log.**

[![CI](https://github.com/na4wx/ShackStack/actions/workflows/ci.yml/badge.svg)](https://github.com/na4wx/ShackStack/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/na4wx/ShackStack?include_prereleases)](https://github.com/na4wx/ShackStack/releases)
[![License: GPL v3+](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

> [!WARNING]
> **Early build.** Transmit has had very little use on a real radio. Do the
> [first test](docs/bench-checklist.md) into a dummy load at low power.

![FT8 decodes with country and distance, the calling queue and the log](docs/screenshots/readme-ft8.png)

## Contents

[Overview](#overview) · [Screenshots](#screenshots) · [Status](#status) · [Install](#install) ·
[Build from source](#build-from-source) · [Remote station](#remote-station) · [Roadmap](#roadmap) ·
[Troubleshooting](#troubleshooting) · [Documentation](#documentation)

## Overview

ShackStack takes audio from your radio's sound card, a recording or an SDR, and puts the whole station on one
screen. It runs as a desktop app on macOS, Linux and Windows, or as a headless service you use from a browser or
from another computer.

- **Over 200 operating modes** ([list](docs/MODES.md)): FT8, FT4 and the other WSJT-X modes, JS8, PSK, RTTY, CW,
  the fldigi modes, SSTV, weather fax, packet and APRS, ARDOP, FreeDV and M17.
- **Operating aids:** a calling queue, repeated CQ and beacons, standard messages, macros, voice memories and
  contest logging.
- **Radio control:** a radio-style panel with a large frequency display and band and mode keys, over CAT. Choosing
  an operating mode also sets the radio mode and tunes to where that mode is used. On
  current Yaesu radios, also S meter, power meter, ALC, SWR and a power setting.
- **Logbook:** country and distance lookup, confirmations, QSL cards and uploads to online logs.
- **More:** maps, satellite passes, DX cluster, reception reports, Winlink, SDR and IQ receive, and on-device voice
  to text.

No radio? The app includes practice recordings, which it logs separately from your real contacts.

## Screenshots

| Start screen | Keyboard modes, daylight theme |
|---|---|
| [![Start screen with three setup steps](docs/screenshots/readme-start.png)](docs/screenshots/readme-start.png) | [![CW decoding with macro buttons](docs/screenshots/readme-cw-daylight.png)](docs/screenshots/readme-cw-daylight.png) |

These are taken from practice recordings with the test callsign `N0CALL`. The radio and its meter readings in
the pictures are simulated.

## Status

| Mark | Meaning |
|:-:|---|
| ✅ | Checked on a real radio |
| 🧪 | Built, tested only with recordings, simulations or its own signals. Try it before you rely on it |
| 🚧 | Not built yet |

The radio checks were made with a Yaesu FT-991A on Linux Mint 22, mostly through the headless service
([details](docs/BLOCKERS.md)).

### Receive and radio control

| Feature | Status | Notes |
|---|:-:|---|
| Audio from the radio's USB sound card | ✅ | 30 minutes with no lost samples; resumes after the cable is replugged |
| CAT frequency and mode | ✅ | Read and set |
| Tuning to a mode's usual frequency when you choose it | 🧪 | |
| FT8 and FT4 decoding off air | ✅ | About 69% as many messages as WSJT-X in one FT8 comparison |
| Other digital modes off air | 🧪 | |
| S meter, power out, ALC, SWR and power setting | 🧪 | Current Yaesu only; S units and watts are approximate, ALC and SWR have no units |
| Other makes of radio | 🧪 | Icom, Kenwood, Elecraft, FT-817/818/857/897 |

### Transmit

| Feature | Status | Notes |
|---|:-:|---|
| Sending FT8 | ✅ | One short test only: a CQ sent twice at low power. Reception elsewhere was not checked |
| Push to talk, typed and timed modes, voice memories | 🧪 | PTT by CAT, RTS, DTR or VOX |
| STOP TX and time-out timer | 🧪 | |
| FT8/FT4 auto sequencing and calling queue | 🧪 | |
| Repeated CQ and beacons | 🧪 | |
| [ShackStack Net](docs/net-protocol.md): group chat, files and pictures with other stations | 🧪 | Our own [published protocol](docs/net-protocol-spec.md). Simulated only; never transmitted. US rules |

### Station and network

| Feature | Status |
|---|:-:|
| Logbook, contest logging, confirmations, QSL cards, uploads | 🧪 |
| DX cluster, reception reports, Winlink | 🧪 |
| Maps, satellite passes, SDR receive, antenna and amplifier control | 🧪 |
| Web interface, and the desktop app as a remote screen | 🧪 |

### Platforms

| Platform | State |
|---|---|
| Linux | Used with a real radio, mostly as the headless service |
| macOS (Apple Silicon) | Built and used locally; no radio checks recorded |
| Windows | Built and tested in CI only |

## Install

Download an installer from the [releases page](https://github.com/na4wx/ShackStack/releases). Installers are
**unsigned**, so your system will warn you, and they can be behind the `main` branch. For the newest features,
build from source.

## Build from source

You need C, C++ and Fortran compilers, Rust 1.97 or newer and Node 24 or newer (with corepack).
Python 3 is needed only to regenerate test fixtures.

| System | Also install |
|---|---|
| macOS | Xcode command line tools and `brew install gcc` |
| Debian 12, Ubuntu 22.04 or newer | `libwebkit2gtk-4.1-dev libasound2-dev build-essential gfortran libssl-dev librsvg2-dev libayatana-appindicator3-dev` |
| Windows | MSVC build tools, LLVM `clang-cl` and WebView2 |

```bash
corepack pnpm run bootstrap
```

```bash
corepack pnpm run dev
```

To run the headless service with the browser interface instead:

```bash
corepack pnpm run dev:web
```

## Remote station

Run the service on the computer at the radio, then connect from a browser or the desktop app on another one. You
hear the station's audio on your own speakers.

- Transmit is **off** unless the service is started with `--allow-radio-transmit`.
- Without access tokens the service accepts only connections from its own computer.
- There is no built-in encryption, so use SSH or a VPN across networks you don't trust.
- Run the same version on both computers.

Read [remote use](docs/remote.md) before setting it up.

## Roadmap

Everything here is 🚧 not built.

| Area | Planned |
|---|---|
| FT8 and FT4 | Fox/Hound; Field Day, RTTY Roundup, EU VHF and WW contest messages; separate transmit and receive frequencies; a receive-frequency pane; new country and grid highlighting |
| Other modes | OFDM-3500, SCAMP OOK, SCAMP FSK fast, FreeDV 2020; JS8 heard-stations list; APRS position beacon builder; WSPR random transmit percentage; FSQ pictures and remaining commands |
| Radio control | Meters and power for other makes; tuning cycle for the antenna tuner; Elecraft repeater settings; cross-band, HF and TS-480/590 split; DCS send-only on the IC-7100; transmit block on high SWR; vendor amplifier and switch protocols |
| Maps and propagation | Offline roads and regions; MUF estimates |
| Platform | Built-in TLS; signed installers; MIDI on Linux and Windows desktop; battery status on Windows |
| Extending | WebGL waterfall; plugin screens and permissions; protocol versioning |

**Not planned:** VARA, D-STAR, DMR, Fusion and PACTOR, which need proprietary software or hardware.

## Troubleshooting

**Linux: the radio's sound card keeps disconnecting.** If the kernel log repeats `reset full-speed USB device`,
the cause may be outside ShackStack. On one FT-991A it was the `usbhid` driver claiming the codec's HID interface,
and the audio also ran slow until the cable was moved to a port directly on the PC. See B2 and B21 in
[blockers](docs/BLOCKERS.md).

## Documentation

| For operators | For developers |
|---|---|
| [Modes](docs/MODES.md) | [Plan](docs/PLAN.md) and [feature ledger](docs/feature-ledger.md) |
| [Demo walkthrough](docs/DEMO.md) | [Architecture decisions](docs/adr/0001-architecture.md) |
| [ShackStack Net design](docs/net-protocol.md) and [specification](docs/net-protocol-spec.md) |  |
| [First transmit test](docs/bench-checklist.md) | [Progress](docs/PROGRESS.md) and [blockers](docs/BLOCKERS.md) |
| [Remote use and API](docs/remote.md) | [Plugin SDK](sdk/README.md) and [packaging](docs/packaging.md) |
| [USB PTT footswitch](tools/ptt-footswitch/README.md) | [Dependencies and licensing](docs/dependencies.md) |

## Credits and license

FT8/FT4 decoding is built on ft8_lib (MIT) and KISS FFT (BSD-3-Clause). Other modes use code from WSJT-X, fldigi,
JS8Call and more; see [CREDITS.md](CREDITS.md).

ShackStack is licensed under [GPL-3.0-or-later](LICENSE).
