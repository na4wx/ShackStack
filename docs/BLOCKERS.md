# Blockers and unverified items

Come back to these. "Blocked" needs something from the operator or outside this machine; "Not built" is
remaining work with nothing in the way but effort. Last updated 2026-12-17.

## Blocked
| # | Item | Needs | What exists now |
|---|---|---|---|
| B1 | Keying a real transmitter | Operator bench test into a dummy load (docs/bench-checklist.md) | Audio output with CAT, RTS, DTR or VOX PTT, FT-817/857/897 included; tested only against simulations; no unlock step since 2026-12-13. Bench-check each, including the pulse when a port opens, VOX release (a delay over 3 s latches a fault) and FT-857 transmit status. A killed app cannot release PTT |
| B2 | Live sound-card capture on real hardware | Operator to try an input and grant microphone access | Tested with a simulated card. 2026-12-14, Linux, FT-991A: the radio's USB hub was resetting the PCM2903B codec every few seconds (kernel `reset full-speed USB device`, hub error -71), so capture dropped after about 2 s. A dropped card is now reopened by id every 2 s; clean capture on a stable USB link is still unverified (the audio crate needs libasound2-dev to build here, so it was not rebuilt). 2026-12-15, Linux Mint 22 (kernel 6.14), FT-991A: the reset loop reproduced with plain `arecord` and no ShackStack running, and is the kernel `usbhid` driver on the codec's HID interface (08bb:29b3, class 03; unbinding it took resets from 8-12 a minute to 0, and `arecord` then captured 60 of 60 s). A system fault, not a ShackStack bug; fixed by keeping `usbhid` off that interface (udev rule). Why `usbhid` resets the device is not known. About 13 kernel `retire_capture_urb` frame-error summaries per minute of capture remain, cause unknown. Capture through ShackStack on the fixed link ran 30 minutes with no loss (see B21). The udev rule is installed but has not been seen to fire on a real add event; the manual unbind is what held during the test |
| B3 | Real radio CAT/CI-V | A radio and its serial cable | Own library `crates/rig`, written from the makers' command formats. 2026-12-14: read `FA;`/`ID;` from an FT-991A (CP2105 enhanced port, 9600, CAT RTS enable, PTT DAKY) only with RTS high, so Settings has "Radio needs RTS high", off by default and refused when RTS is the PTT line (tried 2026-12-15: it was not the whole story, see below); other radios, CI-V and keying are still simulated only. 2026-12-15, FT-991A, CP2105 enhanced port, 9600: CAT never connected with RTS high because the radio's reply often arrives without its first byte (`A014074000;` for `FA014074000;`), mostly after the line has sat idle; ShackStack threw the reply away, waited out the time-out and ended the link for good. Yaesu reads now ask again at once (3 tries), and a reply of the wrong length is asked for again too (a reply missing a digit, `FA00703000;`, used to read as 703 kHz). The engine's link also survives up to 3 missed polls in a row (one miss used to end CAT for good, 10-20 s after audio started); a closed connection, or any failure while keyed, still ends it at once. Confirmed through `shackstack-stationd`, release build: CAT read 7.030000 MHz PKTUSB in all 178 samples over a 30-minute run with live audio, never a wrong value; the radio's own display was not compared yet. Why the byte is lost is not known (not `IGNPAR`, not CPU load, not the delay after open); Opening a serial port raises DTR/RTS inside the kernel `open()` (seen on CP210x), which some interfaces use as PTT: test on a dummy load first |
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
| B21 | 30-minute and overnight soak, performance budgets | Time on target hardware | 2026-12-15, Pentium N3700 (4 cores, 1.6 GHz): live capture did not keep up in real time. The signal inspector's classifier resampled 6 s of audio every second, with a `sin` and `cos` per filter tap: 2.23 s of work per call, so audio was dropped (393,600 samples in 58 s on a release build). `resample` now keeps its weights (0.089 s per call, same output). Soak after the fix, 2026-12-15, release build, through `shackstack-stationd`: 30 min of live capture from the FT-991A codec with CAT polling, 1,791 s of audio in 1,807 s, 0 samples counted as lost, 0 faults, station service at 36% of one core on average (42% peak; it was 100% before). **The counter hides a real shortfall:** the codec delivers about 47,020 samples per wall-clock second, not 48,000 (ratio 0.979), measured the same way by ShackStack and by plain `arecord` (60.00 s of audio in 61.25 s, twice), and the audio clock was 16 minutes behind the wall clock after 13 hours. It matches the roughly 18-20 kernel `retire_capture_urb` frame errors per second (about 2% of the 1,000 USB frames a second), so about 1 ms gaps are being dropped without an xrun; that is a USB link problem, not ShackStack (same bus shows -71 errors on the CP2105 and the Wi-Fi dongles). FT8 still decoded despite it: 101 decodes naming 84 stations, 05:02-15:45 UTC, across 7.074 and 14.074 MHz (receive only; the radio's own display was not compared). **The shortfall was the USB path, not ShackStack:** moving the radio's USB cable to a root port on the PC (`1-2`) took the rate to 1.0001, kernel frame errors to 0, and start-up overhead to 0.05 s (`arecord` 30 s and 90 s runs). The slow clock had been pushing FT8 signals out of the decoder's slot window: before the move ShackStack decoded 0 live messages in 6 min while `jt9` decoded 4 from the same audio. After the move, 6 min live FT8 on 14.074 MHz: 214 decodes, 0 lost samples. Against WSJT-X's `jt9` (depth 3) on the same saved audio, in the 22 slots not cut by file boundaries: `jt9` 277, ShackStack 192, shared 191, ShackStack-only 1, `jt9`-only 86 (69% of `jt9`'s; 94% of those above -10 dB, about half of those below -15 dB; `ft8_lib` is the less sensitive decoder). Shared messages agree on `dt` (median 0.04 s) and on SNR (ShackStack +1 dB median, spread -8 to +10). ShackStack's FT8 on the `ft8_lib` reference set: 1,166 of 1,298 reference messages (89.8%), 59 extra, median `dt` error 0.04 s, frequency 0.125 Hz, SNR -0.5 dB; `crowded_slots_never_invent_a_message` passes. The old path (radio on a hub, port `1-1.4`) had the fault and the new one does not; why is still not known. The udev rule was seen to fire on a real add event at the new path (HID interface `authorized=0`, no driver after a sub-second `hid-generic` bind). Also found: `SaveRecording` silently keeps only 120 s however many are asked; closing the audio source clears the decode list; the first soak's 'flat' count hid the loss because ALSA drops frames without an xrun. **30-minute soak on the repaired link (2026-12-17 13:44-14:14, release build, station service, live FT8 on 14.074 MHz, antenna connected, receive only):** 151 samples, 0 lost samples, 0 faults, CAT connected with 14.074000 MHz PKTUSB in all 151, 0 USB resets and 0 kernel frame errors on the radio's path, 0 errors from the monitor; audio rate 0.997 over the run, with the audio-vs-wall lag a sawtooth between 0.1 s and about 8 s that rises with each crowded FT8 slot decode (CPU 50-57%, about 5 s on this Pentium) and returns to 0.1 s each time, so it is processing latency, not loss; station service CPU 37% mean, 71% peak. Not covered: the decode list is capped at 2,000 entries (oldest dropped), so decode counts above that are not shown; the radio's own display was still not compared with CAT. The first soak ran on a dummy load The desktop app's CPU use, with and without Low power, is **not measured**. On this box `Xorg` and `xrdp` together use about one core with ShackStack not running |
| B22 | Other digital modes decoding off air; radio display in USB and AM | A signal in each mode on air (or a recording), `fldigi` to compare, and a person to read the radio's display | 2026-12-17, FT-991A on 14.060-14.286 MHz: 33 modules selected with frequency and mode set together, CAT read back each time, 0 lost samples, no faults, radio never keyed. Only FT8 and FT4 decoded anything; the other 31 heard nothing decodable in 30 s (quiet frequencies or a decoder that does not work: not told apart). The radio reports its dial 700 Hz higher in data and AM modes than in USB for the same setting (mode-only changes confirmed it). ShackStack set the frequency before the mode, so every tune that changed mode landed 700 Hz off (4 of 33 steps, 11 of 11 fixed live): `control::tune` now sets the mode first, with a test that fails on the old order. The radio's display shows 14.074 DATA-USB when CAT says 14.074000 PKTUSB; USB and AM were not compared with the display. Unplug test (the one USB cable, audio and CAT together, out about 45 s): audio said it was lost, did not pick another input, and resumed by itself; CAT dropped ("radio write failed: Broken pipe") and stayed down until reconnected by hand, so the station now reopens a link that had answered every 2 s (not after an explicit disconnect, never-connected settings, a transmit fault, or while armed to transmit), with 4 tests. The real reconnect has not been re-tried with the cable. After 5.8 h of live running the lost-sample counter read 11,067,436 (about 230 s) with no USB errors in the kernel log; probably CPU starvation from builds and tests run alongside, not shown. `js8_messages_are_held_answered_only_when_switched_on_and_armed_and_stop_ends_it` (crates/engine/tests/operating.rs) fails about one run in three on this machine, with or without these changes, in about 13 s instead of 110 s; cause not found. 2026-12-21: `heartbeats_go_out_only_when_switched_on` (same file, line 152: the decoded heartbeat text does not contain HEARTBEAT) failed every time on this machine, also on the last pushed commit without the audio work, in about 100 s; both passed on 2026-12-18. A Mint tray applet (`mintreport-tray`) was using a whole core, and the `shackstack-mode-fldigi` tests did not finish in 25 minutes (debug) or 20 minutes (release) when run together, but each passes alone: `pictures_cross_the_keyboard_modes` took 894 s even in release, `hellschreiber_paints_what_it_sends` 78 s, the others seconds. Slow, not hung; the whole suite had not been shown to finish together today. |
| B23 | Desktop app in remote mode on Windows and macOS, and the window itself | A Windows PC and a Mac (or CI), and a person to click through the window | 2026-12-18, Linux only: the new `shackstack-remote` client (plain HTTP, token) passes 11 unit tests and one live run against a real `shackstack-stationd` (sign-in, snapshot, mode change, waterfall frame, wrong token refused, arming the radio refused with `tx_radio`, unreachable address). The desktop crate compiles and the TypeScript checks clean, and the full check passed (378 passed, 0 failed, 7 ignored). The window was never run, so the "Which station?" screen and Settings > Station card are unseen; Windows and macOS builds are unverified until CI runs. 2026-12-21: the app now saves addresses and tokens (`stations.json`, mode 600, not encrypted; the OS keychain is not used). The list was tried in a browser with a stand-in for the desktop host, not in the app window against a station. A remote window had no way to choose the radio's sound card, so nothing could be sent from it; fixed the same day and tried against a local service that could not transmit. Sending from a remote window to a real radio is untried. No TLS: use a trusted network or an SSH tunnel. |
| B24 | Listening and talking from another computer, in a browser and in the desktop app | A browser on another PC with speakers and a microphone, the desktop app on Windows, macOS and Linux, and a radio on air | 2026-12-20, Linux, no radio (it was not on the USB bus). Station side: virtual headset and microphone devices, `GET /api/audio`, `POST /api/mic`, `--allow-radio-transmit` (off by default). Tested: engine tests against the simulated radio (never the radio's input or a receive input; audio reaches the headset ring; microphone audio reaches a test file; with the host's permission it keys the simulated radio only while talking), service tests (roles, lease, bad rates), client tests, and an end-to-end run against a real service: a tone from a PipeWire virtual sink arrived as 288,000 samples in 6 s at 48 kHz with no gaps and the right level, microphone audio reached the transmit test file, the radio could not be armed over the network. Not tested: sound actually coming out of a browser or the desktop app's speakers, a browser or desktop microphone (the browser one needs https or localhost), the desktop bridge (`apps/desktop/src-tauri/src/here.rs`; it compiles), transmitting through the radio from a remote computer (never keyed, by rule), and Windows/macOS. Latency was not measured. The web page now also takes transmit control by itself when a send is refused for lack of it; before this the web page could not send at all. On 2026-12-21 a real radio was keyed from the headless service (started with `--allow-radio-transmit`) for the first time: one FT8 message, `CQ NA4WX EM85`, on 14.074 MHz PKTUSB at low power into an antenna, twice (on a build that decoded inline and on `e5ff127`, which decodes on its own thread). The engine reported it started 0.1 s into the slot, ran 13 s and finished. In CAT mode the engine sends `TX1;` and then asks the radio `TX;`, and refuses to go on unless the radio says it is transmitting, so the radio's own CAT report agreed it was keyed; the polled status field `ptt` stays empty for Yaesu radios and shows nothing. Afterwards the operator watched the radio and saw it go into transmit. The ALC showed nothing at first because the USB codec's playback volume (the ALSA `PCM` control) was at 70%, -23 dB, on top of the 20% and 40% levels used. With it at 100% (0 dB) the test was repeated at 40%; the operator then chose 60% for the Settings > Audio transmit level (the app's default is 10%). No power, ALC or SWR reading was recorded, 60% is an estimate and not a measurement, and no other station was seen to decode it. Not tested: a decode of it by another station, transmitting from a browser or the desktop app's remote mode, voice from a remote microphone, other modes. Before the decoder moved to its own thread, decode stalls of 3 to 11 s on this machine made every FT8 transmission fail ("clock jumped", then "missed the slot"). The JS8 tests `js8_relays_and_acknowledges_heartbeats_only_when_switched_on` and `js8_messages_are_held_answered_only_when_switched_on_and_armed_and_stop_ends_it` fail on this machine (slow-machine timing), also without any of this work. A native Linux deb (glibc 2.39, so not for Debian 12 or Ubuntu 22.04) was built; no container was available, and the AppImage and rpm were not built. |

## Not built
- Modes: see docs/MODES.md. OFDM-3500, SCAMP OOK and SCAMP FSK fast did not decode their own signal reliably,
  so they are left out.
- FT8 Fox/Hound and non-grid contest messages (Field Day, RTTY Roundup, EU VHF, WWROF): ft8_lib cannot pack or
  unpack them. FSQ `+ < > ~` commands; sending FSQ pictures.
- Elecraft repeater settings. Kenwood TS-480/590 split shift (needs the coordinator to read and check VFO B).
  DCS send-only on the IC-7100. A radio with no CAT: arming needs the radio to report its frequency.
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
- Local assistant: tried only against a fake Ollama server; answer quality unmeasured. A server elsewhere on the
  local network (allowed since 2026-12-21) has not been tried; it is reached over plain HTTP, and needs Ollama
  started with `OLLAMA_HOST=0.0.0.0`.
- IC-705/9700 combined tone command; CW sidetone latency; a physical MIDI controller and hot-plug.
- Voice to text (optional `base.en` and other models): tried on one clean recorded sentence only, never on
  radio audio. Expect errors on weak or mistuned signals and callsigns; Whisper can invent words. Not fed by
  digital voice. Speed on slower computers is unmeasured; the whisper.cpp build has not been run by a person on Linux or Windows.
- Saved frequencies: recall tried only on a simulated radio. Split uses the repeater offset, so it stays on one
  band; cross-band and HF split are not supported.
- Linux go box, FT-991A (2026-12-15): live signals have not been decoded (no antenna was connected), and the
  waterfall, frequency and mode were not compared with the radio's display. Starting live audio on an earlier build
  was followed by CAT reporting no reply; whether that was the overloaded engine or the shared USB link was not
  separated. The `dropped_samples` counter adds 1 per lost sample on a buffer overflow but 1 per event on an
  xrun, so it can understate loss. The audio input list shows the radio's codec as six entries with one name, all
  flagged ambiguous, and the serial port list includes 32 empty `/dev/ttyS*` entries. The signal inspector builds a
  new FFT planner on every classification.

## Mode features added 2026-12-21: not tried against a radio
The calling queue, repeated sending for CQ and beacons, the macro editor, FT8-style standard messages, and country
and distance on decodes. They pass the checks, and the queue and repeat have engine tests with a pretend radio.
The queue's **Work** button and **Repeat** have not been used with a real radio or clicked through with one armed.

Still missing against the standard programs: separate transmit and receive audio frequencies ("hold Tx freq") and a
receive-frequency pane for FT8/FT4; Fox/Hound; highlighting new countries and grids; a JS8 heard-stations list with
quick actions; an APRS position-beacon builder; WSPR's random transmit percentage.

## Radio meters and power (2026-12-21): simulated radio only
S meter, power out, ALC, SWR and the power setting for current Yaesu radios, from the FT-991A CAT manual (a copy at
rigpix.com). Tested with simulated radios; on 2026-12-22 the S meter was also seen moving on the operator's FT-991A
from the remote desktop app. To check on the FT-991A: that the transmit
meters appear while keyed (dummy load, low power), and that the power slider changes the radio. The manual gives no
conversion. S units and watts come from Hamlib's FT-991 tables (`apps/desktop/src/calibration.ts`; the S table is
marked unconfirmed there) and have not been compared with the radio's own meters. Other Yaesu models use the same
tables, which will be wrong for watts on a 200 W FTDX101MP. ALC and SWR are unscaled, so there is no high-SWR
warning. Other makes are not read.

- **Voice to text on the desktop app for a remote station** (2026-12-22): built and linted, but not run with a speech
  model against a live remote station, so no transcript has been seen this way.

## Open: no transmit audio from the remote desktop app (2026-12-22)
The operator reported that talking from the Mac desktop app, station on Linux, FT-991A in Voice (FM), sent no audio
out of the radio. On the Mac the built-in microphone opened on each press and macOS allowed it. Whether the audio
reached the station is not known. Not yet checked: radio menus 074 (FM mic select, REAR) and 077 (FM port select,
USB), from a community FT-991A wiki, not Yaesu; the Linux playback volume of the radio's USB codec and the app's
transmit level (see B24); the same in SSB (menus 106 and 109).

The level bar beside Hold to talk (2026-12-22) shows the microphone level and whether the station takes the audio.
It was checked with unit tests and a browser with a pretend microphone and a refusing station. It has not been seen
during a real talk.

## Reported, cause unknown (2026-12-22)
"Failed to start audio unit" (the macOS audio library) was reported by the operator. It was not on screen when
looked for, and what triggers it is not known.

## Operating panel and mode tuning (2026-12-22): tuning not tried on a radio
Choosing an operating mode sets the radio mode and tunes to the mode's usual frequency. Tried with a pretend radio
only. SSTV always selects USB; its frequencies are all on 20 m and above. At 1024x600 the FT8 decode list shows about
one row when the queue bar is present; at 800x480 the band keys scroll sideways.
