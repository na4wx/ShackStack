<h1 align="center">ShackStack</h1>

<p align="center"><b>Your whole amateur radio station in one app.</b><br>
Decode, transmit, tune the radio, chat, map and log, on macOS, Linux and Windows.</p>

<p align="center">
<a href="https://github.com/na4wx/ShackStack/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/na4wx/ShackStack?label=download&color=2ea44f"></a>
<a href="https://github.com/na4wx/ShackStack/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/na4wx/ShackStack/actions/workflows/ci.yml/badge.svg"></a>
<a href="LICENSE"><img alt="License: GPL v3 or later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
</p>

<p align="center">
<a href="#features">Features</a> · <a href="#install">Install</a> · <a href="#get-started">Get started</a> ·
<a href="#what-has-been-tested">What has been tested</a> · <a href="#remote-station">Remote station</a> ·
<a href="#build-from-source">Build</a> · <a href="#roadmap">Roadmap</a> · <a href="#documentation">Documentation</a>
</p>

![FT8 decodes with country and distance, the calling queue, the log and the radio panel](docs/screenshots/readme-ft8.png)

> [!WARNING]
> **Early release.** Receiving FT8 and FT4 works on the air. Transmitting has had very little use on a real
> radio, and most other modes have only read their own test signals. Do the
> [first transmit test](docs/bench-checklist.md) into a dummy load at low power.

## Why ShackStack

- **One window for everything.** Over 200 operating modes, radio control and the logbook work together: choose a
  mode and the radio tunes to it, click a station and the log fills in.
- **Leave the radio where it is.** Run the station on a small computer beside the radio, and operate it from the
  desktop app or a browser somewhere else.
- **No other radio software needed.** Radio control and every decoder are built in.
- **No accounts, no surprises.** It goes online only for things you ask for.
- **Free and open source**, GPL-3.0-or-later.

No radio yet? Practice recordings are included, with a separate practice log.

## Features

Everything in this section is built. How far each part has been proven is in
[What has been tested](#what-has-been-tested).

### Operating modes

| Family | Modes |
|---|---|
| Weak signal | FT8, FT4, WSPR, JT4, JT65, JT9, Q65, FST4, FST4W, MSK144 |
| Messaging | JS8 with an inbox, store-and-forward and automatic replies; [ADRL](#adrl-chat-and-files-over-the-air) |
| Keyboard | CW, RTTY, PSK, QPSK, 8PSK, MFSK, Olivia, Contestia, DominoEX, THOR, MT63, Throb, IFKP, FSQ, SCAMP |
| Pictures and fax | SSTV, weather fax, Hellschreiber |
| Packet | APRS and AX.25 at 300, 1200 and 9600 baud; ARDOP |
| Voice | USB, LSB, AM, FM; FreeDV and M17 digital voice |
| Tools | Signal inspector, mode identifier, NAVTEX, WWV time ticks, frequency measurement |

The [full list](docs/MODES.md) has every variant and what is receive only.

### Making contacts

- **Calling queue:** collect stations from the decode list and work them in order, by hand or automatically.
- **Automatic sequencing** for FT8, FT4 and other timed modes, with country and distance beside each decode.
- **Repeated CQ and beacons**, standard messages, and macros you can edit.
- **Voice:** hold to talk, a microphone level bar, and voice memories to transmit.
- **CW:** use the computer keyboard as a hand key, or type and send at the speed you set.
- **Contests:** serial numbers, exchanges and Cabrillo export for 20 contests.
- **Alerts** when your callsign, or one you watch for, is decoded.

### Radio control

- A panel laid out like a radio: large frequency display, band and mode keys, and a tuning step.
- **Choosing an operating mode sets the radio** to the right mode and usual frequency.
- S meter, power out, ALC, SWR and a power setting on current Yaesu radios.
- Saved channels and repeaters, with offset, CTCSS and DCS.
- PTT by CAT, RTS, DTR or VOX, or with a [USB footswitch](tools/ptt-footswitch/README.md) you can build.
- Rotator, amplifier and antenna switch control.

| Make | Radios |
|---|---|
| Yaesu | FT-991A, FT-710, FTDX10, FTDX101, FT-817, FT-818, FT-857, FT-897 |
| Icom | IC-7300, IC-705, IC-7100, IC-7610, IC-9700 |
| Kenwood | TS-480, TS-590, TS-890, TS-2000 |
| Elecraft | K3, KX3, K4 |

Only the FT-991A has been tried for real. Other radios work for receiving through any sound card or USB audio.

### ADRL: chat and files over the air

![An ADRL net: group messages, a picture sent to one station, and the list of stations](docs/screenshots/readme-adrl.png)

ADRL (Adaptive Digital Radio Line) is ShackStack's own mode: a group chat for up to 16 stations that also carries
bulletins, pictures and files. It needs no internet and no extra hardware, only a radio connected for data:
sideband on HF, FM on VHF and UHF, direct or through a repeater.

#### How it works

One station, the **host**, keeps the net in order, much as a net control operator does. The software does that job
by itself:

```mermaid
sequenceDiagram
    participant B as New station
    participant A as Host
    participant C as Member
    B->>A: Is there a net here?
    A->>B: Heartbeat: who is on the net
    B->>A: May I join?
    A->>B: Welcome, you are station 3
    C->>A: I have a picture to send
    A->>C: Go ahead, you have 20 seconds
    C->>B: The picture, in small numbered pieces
    B->>C: All received, except pieces 4 and 9
    Note over A,C: The member asks for another turn
    C->>B: Pieces 4 and 9
    B->>C: Delivered
```

1. **Finding the net.** Switch the net on and your station listens, then calls. If a host answers, you join. If
   nobody does, your station becomes the host, if you allow it.
2. **Staying together.** About once a minute the host sends a heartbeat of up to 5 seconds that says who is on the
   net and who would take over.
3. **Taking turns.** A short text usually goes straight out. For anything longer, your station asks and the host
   grants a turn of 20 seconds on HF or 30 on FM, so a long file leaves gaps for other people's messages.
4. **Getting there whole.** Everything is cut into small pieces, each checked on arrival. Only the missing ones are
   sent again. A message to one station is marked when delivered; one to the group is not, but stations that missed
   part of it ask for the rest.
5. **Finding the right speed.** Each station measures how well it hears the others and tells them how fast to send.
   There are eight speeds, from about 660 to 4,600 bit/s on HF, and audio tones that arrive badly are left out.
6. **Reaching further.** If two members cannot hear each other, the host passes messages on. A newcomer that cannot
   hear the host can join through a member that hears both. On a repeater this is off, since everyone hears it.
7. **Surviving a lost host.** If the heartbeats stop, for example in a power cut, the next station in line checks
   that the host is really gone and takes over after about three minutes. Everyone else stays on the net.

#### What to expect

| | |
|---|---|
| **Speed** | About 1,200 to 3,000 bit/s on a typical HF path; a 4 KB picture took 9 to 18 seconds. Both are from simulation |
| **Size limit** | 32 KB for each message or file. Pictures are shrunk to fit, to 16 KB at most |
| **Privacy** | None. Nothing is encrypted, and a message to one station can be read by anyone listening |
| **Before sending** | It waits while the frequency is in use, and checks your US license class, the band and the signal's width |
| **Airtime** | It transmits for at most half of any five minutes |
| **Listen only** | Follows a net without ever transmitting |

To use it, choose **ADRL** in the mode list, pick your license class and switch the net on. If the app is connected
to a remote station, that station's service needs version 0.3.0 or later.

The [design notes](docs/adrl.md) give the reasons and the US rules it follows. The
[full specification](docs/adrl-spec.md) describes everything sent on the air, so anyone can build their own.

> [!NOTE]
> ADRL has been tested in simulation only and has never been on the air. Its rules cover the US only.

### Logbook

- Country, distance and bearing filled in from the callsign and grid.
- ADIF import and export, backups, edit history and award progress.
- POTA and SOTA activations.
- Confirmations from LoTW, eQSL and QRZ; uploads to eQSL, QRZ and Club Log.
- QSL cards to print or save.

### Maps, spots and mail

- World map with day and night, grid squares and your contacts.
- Satellite passes over your station.
- DX cluster with click to tune, reception reports, and solar conditions.
- APRS messages, and Winlink mail over the internet or ARDOP.
- MQTT and Home Assistant status, and position from GPS.

### Listening and recording

- Live waterfall fitted to each mode's audio.
- **Time machine:** go back over audio you just heard and decode it again.
- Record audio or IQ, bookmark moments, and replay anything through any decoder.
- Receive from an SDR through `rtl_tcp`.
- **Voice to text** on your own computer, after downloading a speech model.
- Optional assistant that searches your manuals using your own [Ollama](https://ollama.com).

### Built for the shack

- Six themes, including sunlight-readable **Field** and red **Night**.
- Fits small 800×480 screens, with a low-power setting for small computers.
- **STOP TX** is always on screen, backed by a time-out timer, band-edge checks and antenna checks.
- [Plugins](sdk/README.md) run in a sandbox (early).

## Screenshots

| Start screen | CW, daylight theme |
|---|---|
| [![Start screen with three setup steps](docs/screenshots/readme-start.png)](docs/screenshots/readme-start.png) | [![CW decoding with macro buttons](docs/screenshots/readme-cw-daylight.png)](docs/screenshots/readme-cw-daylight.png) |

The pictures use practice recordings, a simulated radio and the test callsign `N0CALL`. The ADRL net shown is made up.

## Install

Download the newest version from the **[releases page](https://github.com/na4wx/ShackStack/releases/latest)**.

| System | File |
|---|---|
| Mac with Apple silicon | `.dmg` |
| Windows, 64-bit | `.msi` or `-setup.exe` |
| Debian 12, Ubuntu 22.04 or newer | `.deb` |
| Fedora, openSUSE | `.rpm` |
| Arch | `.tar.gz` with `PKGBUILD` |
| Other Linux, 64-bit Intel or AMD | `.AppImage` |

The installers are **unsigned**, so your system will warn you the first time. On a Mac, try to open the app once, then
allow it under **System Settings > Privacy & Security**. On Linux, add yourself to the `dialout` and `audio` groups
to use the radio.

## Get started

1. **Enter your callsign and grid** on the start screen.
2. **Connect the radio** by choosing its model and port, then choose its sound card.
3. **Pick a mode.** The radio tunes to it, and decodes appear.

To look around without a radio, click one of the practice recordings instead. The
[walkthrough](docs/DEMO.md) shows more.

**Before transmitting:** check the clock for FT8 and FT4, and follow the
[first transmit test](docs/bench-checklist.md). On an FT-991A, FM through USB also needs
[two menu settings](docs/remote.md#ft-991a-no-audio-on-transmit-in-fm).

## What has been tested

Checks on a real radio used one Yaesu FT-991A, mostly on Linux Mint 22 with the headless service.
[Blockers](docs/BLOCKERS.md) has the details.

| Mark | Meaning |
|:-:|---|
| ✅ | Checked on a real radio |
| 🧪 | Tested only with recordings, simulations or its own signals. Try it before you rely on it |

| Area | | Notes |
|---|:-:|---|
| FT8 and FT4 decoding | ✅ | About 69% as many messages as WSJT-X in one FT8 comparison |
| Radio's USB sound card | ✅ | 30 minutes with no lost samples; resumes after the cable is replugged |
| CAT frequency and mode | ✅ | Read and set |
| Sending FT8 | ✅ | One short low-power test. Nobody is known to have decoded it |
| Talking in FM from another computer | ✅ | SSB and AM voice are not confirmed |
| All other modes, receiving and sending | 🧪 | |
| Calling queue, automatic sequencing, beacons | 🧪 | |
| Mode choice tuning the radio | 🧪 | |
| Meters and power setting | 🧪 | S meter seen working. Scales are approximate; ALC and SWR have no units, so there is no high-SWR warning |
| STOP TX and time-out timer | 🧪 | Do the [bench checklist](docs/bench-checklist.md) first |
| Other makes of radio | 🧪 | |
| ADRL | 🧪 | Simulated only |
| Logbook uploads, confirmations, cluster, Winlink | 🧪 | Local stand-ins only, no real accounts |
| Satellites, SDR, rotator, amplifier, voice to text | 🧪 | |

| Platform | State |
|---|---|
| Linux | Used with a real radio, mostly as the headless service |
| macOS, Apple silicon | Used as the remote screen for a real station |
| Windows | Built and tested automatically; never opened by a person |

## Remote station

Run the headless service on the computer at the radio, then connect from the desktop app or a browser on another one.
You hear the station on your own speakers and talk through your own microphone.

On a Linux computer, one script installs the service, and running it again updates it:

```bash
curl -fsSL https://raw.githubusercontent.com/na4wx/ShackStack/main/install.sh -o install.sh
```

```bash
bash install.sh
```

- Transmit is **off** unless you allow it when installing.
- Without access tokens the service accepts only connections from its own computer.
- There is no built-in encryption, so use SSH or a VPN across networks you don't trust.
- Run the same version on both computers.

Read [remote use](docs/remote.md) before setting it up.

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

## Roadmap

None of this is built yet.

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
| [ADRL design](docs/adrl.md) and [specification](docs/adrl-spec.md) |  |
| [First transmit test](docs/bench-checklist.md) | [Progress](docs/PROGRESS.md) and [blockers](docs/BLOCKERS.md) |
| [Remote use and API](docs/remote.md) | [Plugin SDK](sdk/README.md) and [packaging](docs/packaging.md) |
| [USB PTT footswitch](tools/ptt-footswitch/README.md) | [Dependencies and licensing](docs/dependencies.md) |

## Contributing

Bug reports and on-air results are very welcome, above all from radios other than the FT-991A: please
[open an issue](https://github.com/na4wx/ShackStack/issues) with your radio, system and version. For code, run
`corepack pnpm run check` before sending a pull request.

## Credits and license

FT8/FT4 decoding is built on ft8_lib (MIT) and KISS FFT (BSD-3-Clause). Other modes use code from WSJT-X, fldigi,
JS8Call and more; see [CREDITS.md](CREDITS.md).

ShackStack is licensed under [GPL-3.0-or-later](LICENSE).
