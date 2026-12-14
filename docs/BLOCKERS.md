# Blockers and unverified items

Come back to these. "Blocked" needs something from the operator or outside this machine; "Not built" is
remaining work with nothing in the way but effort. Last updated 2026-12-13.

## Blocked
| # | Item | Needs | What exists now |
|---|---|---|---|
| B1 | Keying a real transmitter | Operator bench test into a dummy load (docs/bench-checklist.md) | Audio output with CAT, RTS, DTR or VOX PTT, FT-817/857/897 included; tested only against simulations; no unlock step since 2026-12-13. Bench-check each, including the pulse when a port opens, VOX release (a delay over 3 s latches a fault) and FT-857 transmit status. A killed app cannot release PTT |
| B2 | Live sound-card capture on real hardware | Operator to try an input and grant microphone access | Tested with a simulated card. 2026-12-14, Linux, FT-991A: the radio's USB hub was resetting the PCM2903B codec every few seconds (kernel `reset full-speed USB device`, hub error -71), so capture dropped after about 2 s. A dropped card is now reopened by id every 2 s; clean capture on a stable USB link is still unverified (the audio crate needs libasound2-dev to build here, so it was not rebuilt) |
| B3 | Real radio CAT/CI-V | A radio and its serial cable | Own library `crates/rig`, written from the makers' command formats. 2026-12-14: read `FA;`/`ID;` from an FT-991A (CP2105 enhanced port, 9600, CAT RTS enable, PTT DAKY) only with RTS high, so Settings has "Radio needs RTS high", off by default and refused when RTS is the PTT line (not yet tried on the radio); other radios, CI-V and keying are still simulated only. Opening a serial port raises DTR/RTS inside the kernel `open()` (seen on CP210x), which some interfaces use as PTT: test on a dummy load first |
| B4 | FT8/FT4 transmit interoperability | WSJT-X (`jt9`) as independent decoder (not installed) | Generated audio decodes with ft8_lib, the same library |
| B5 | FT4 receive verification | Independent FT4 recordings | Self-consistency only |
| B6 | PSK31/63 interoperability, varicode table | fldigi or other recordings | Table entered from the published alphabet, structurally checked only |
| B7 | RTTY, packet against real signals | Off-air recordings or another modem | Separate Python generators only |
| B8 | Satellite pass accuracy | Reference predictor | Internal geometry checks only |
| B9 | DXCC and zones from callsigns | Verify the cty.dat licence on country-files.com | Built from cty.dat (VER20261130); prefix estimate only |
| B10 | Offline map regions | Licensed map data | Natural Earth 1:50m coastlines and grid; no roads or regions |
| B11 | LoTW, eQSL, QRZ, Club Log, PSK Reporter, cluster, WSPRnet | The operator's accounts; a Club Log API key | Uploads and confirmation downloads built, off until asked; tested only against local fakes |
| B12 | Propagation prediction | ITU-R maps or ionosonde data | NOAA K index, flux and X-ray only; no MUF estimate |
| B13 | JS8 against JS8Call | A second station or recording | Built; packing is unproven against JS8Call |
| B14 | VARA, DMR, D-Star, YSF | Vendor software, vocoder licensing, hardware | None |
| B15 | Signal classifier | Off-air labelled captures | Rule-based, validated on synthetic signals only (docs/classifier.md); 8 classes, otherwise unknown |
| B16 | Built-in TLS for remote access | Certificate approach | Tunnel over SSH/VPN (docs/remote.md) |
| B17 | Signed installers | Signing certificates | Unsigned builds |
| B18 | Linux and Windows on real machines | Someone to install and run them | CI builds and tests all three platforms (first green 2026-12-13); the Linux and Windows apps have never been opened by a person |
| B19 | Offering source with releases | Where the operator will publish it | GPL-3.0-or-later chosen 2026-12-13; nothing published |
| B20 | Full-screen toggle, native UI of the new screens | A person at the screen | Browser walkthrough passes; release app starts |
| B21 | 30-minute and overnight soak, performance budgets | Time on target hardware | Not measured |

## Not built
- Modes: see docs/MODES.md. OFDM-3500, SCAMP OOK and SCAMP FSK fast did not decode their own signal reliably,
  so they are left out.
- FT8 Fox/Hound and non-grid contest messages (Field Day, RTTY Roundup, EU VHF, WWROF): ft8_lib cannot pack or
  unpack them. FSQ `+ < > ~` commands; sending FSQ pictures.
- Elecraft repeater settings. Kenwood TS-480/590 split shift (needs the coordinator to read and check VFO B).
  DCS send-only on the IC-7100. A radio with no CAT: arming needs the radio to report its frequency. Radio
  transmit from the headless service.
- Starting an ATU tune from the app (it would key outside the coordinator). Vendor amplifier or switch
  protocols: only radio CAT and the operator's Hamlib daemons. Battery on Windows. SWR-based transmit inhibit.
- Time machine replays demodulated audio only. SoapySDR hardware only through the operator's rtl_tcp.
- Plugin UI contributions and per-plugin permissions, protocol envelope versioning, WebGL/WebGPU waterfall.
- MIDI on Linux and Windows desktop windows.

## Unverified (tested only against ourselves or a local fake)
- Every mode except FT8 receive: no off-air recordings or second implementation. Occasional false decodes
  appear in JT65B and FST4-300, as in WSJT-X.
- fldigi: THOR and FSQ pictures are aligned in loopback only; the FSQ picture start assumes fldigi's header
  ending. FSQ and weather fax dial frequencies are from memory.
- WSJT-X modes are not told the operator's callsign, so hashed calls print as <...>. An MSK144 reply can
  slip a period.
- Digital voice: no off-air or cross-software check. M17 needs the radio's flat data port; FreeDV and M17
  dial frequencies are from memory. The codec2 build needs GCC or Clang.
- Winlink: LZHUF and B2F never tried against a real gateway. Winlink may require the client to be registered.
- SSTV timings and APRS compressed/Mic-E examples were written from memory of the specifications.
- SDR: rtl_tcp never tried with a real server; SigMF interchange untested.
- HTTPS goes through the system `curl`; upload reply formats are from memory of each service.
- The time-out timer is 180 s (300 s for fixed-length modes). Use reduced power for long transmissions.
- Building needs gfortran.
- ARDOP connected sessions: only ever tried against itself over clean simulated audio; turnaround with real PTT
  and audio latency unknown. On a test file a session lasts at most 15 minutes.
- JS8 automatic replies (off by default): wording and throttling are ours or from memory of JS8Call.
- FT8/FT4 grid-contest sequencing: unverified against WSJT-X.
- Repeater CAT formats, tone numbering and the DCS list, FT-8x7 opcodes: written from memory, no hardware.
- Hand key, keyboard shortcuts and MIDI: timing over the app's IPC is untested; no MIDI device was used.
- Confirmation download formats, SigMF files and bookmarks in other programs, and printing cards from the app.
- SCAMP, WWV, analysis and FMT modes: no off-air or cross-software check; a just-started SCAMP receiver can
  miss the first transmission.
- FSQ commands and JS8 relaying (their own switch, off by default): never tried against fldigi or JS8Call. FSQ
  needs its signal selected (normally 1500 Hz) before it decodes.
- OFDM-500F often fails to read after a stretch of noise. The Hellschreiber loopback test failed once in about
  ten runs and appears to depend on test order.
- Antenna, tuner, amplifier and switch commands (CAT and Hamlib): written from memory, only simulated.
- Local assistant: tried only against a fake Ollama server; answer quality unmeasured.
- IC-705/9700 combined tone command; CW sidetone latency; a physical MIDI controller and hot-plug.
- Voice to text (optional `base.en` and other models): tried on one clean recorded sentence only, never on
  radio audio. Expect errors on weak or mistuned signals and callsigns; Whisper can invent words. Not fed by
  digital voice. Speed on slower computers is unmeasured; the whisper.cpp build has not been run by a person on Linux or Windows.
- Saved frequencies: recall tried only on a simulated radio. Split uses the repeater offset, so it stays on one
  band; cross-band and HF split are not supported.
