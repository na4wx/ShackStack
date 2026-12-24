# Blockers and unverified items

Only what is still open. Finished items are removed; the history is in git. "B" numbers are kept from the earlier
list because other documents refer to them. Last updated 2026-12-24.

## Open problems

**"Failed to start audio unit" (2026-12-22).** A macOS audio error the operator saw. It was not on screen when looked
for, and what triggers it is not known.

## To check on the radio

| # | Item | What is already known |
|---|---|---|
| B1 | Transmit safety: STOP, quitting the app, unplugging the cable while keyed; RTS, DTR and VOX PTT; the pulse when a port opens ([bench checklist](bench-checklist.md)) | CAT keying of an FT-991A worked from the headless service (2026-12-21). A killed app cannot release PTT |
| B4 | Another station decoding our FT8/FT4 | FT8 was sent twice on 14.074 MHz; no decode of it by anyone was seen. FT4 transmit never sent |
| B24 | Voice and other modes from the desktop app's remote mode, and from a browser | Listening works in the desktop app, and talking in FM worked from the Mac to an FT-991A (2026-12-23) after its [radio menus](remote.md) were set. SSB and AM voice are not confirmed. A browser microphone needs https or localhost; browser audio is untested. The transmit level chosen on the Linux machine was 60%, with the codec's ALSA `PCM` control at 100% (at 70% the ALC showed nothing). That is an estimate, not a measurement. Latency is not measured |
| - | Transmit meters and power slider | S meter seen moving (2026-12-22). PO, ALC and SWR simulated only. S and watt scales come from Hamlib's FT-991 tables (`apps/desktop/src/calibration.ts`, S table marked unconfirmed there), not compared with the radio; other models use them too, which is wrong for watts on a 200 W radio. ALC and SWR have no units, so there is no high-SWR warning |
| - | Mode selection tuning the radio | Tried with a pretend radio only |
| - | Calling queue **Work** and **Repeat** | Engine tests with a pretend radio; not used with a real one |
| B22 | Modes other than FT8 and FT4 receiving off air; USB and AM on the radio's display | 33 modes tuned on 14 MHz (2026-12-17): only FT8 and FT4 decoded, the rest heard nothing decodable in 30 s, so quiet band and broken decoder were not told apart. The display agreed in DATA-USB. CAT reads 700 Hz higher in data and AM modes than in USB. Automatic CAT reconnect after unplugging the cable has tests but was not re-tried with the cable |

## ADRL (2026-12-24): never on the air

| Item | What is known |
|---|---|
| The signal through real radios and real paths | Simulated only: added noise, two-path fading, tuning and clock error ([speeds](adrl.md)). Radio audio filters, ALC, the FM path and how much audio width the FT-991A passes in data mode are unmeasured |
| The timers and turn-taking with real stations | 28 network scenarios and 6,000 random ones in a simulated channel. Real transmit/receive switching times are guesses |
| Channel-busy detection | Looks for anything standing out in the spectrum, for loudness and for the S-meter rising. Tested on made-up tones, teletype, Morse, speech and noise, with the radio's gain imitated. Not tried on a radio; a signal too weak to hear is not noticed, and a birdie or other steady local noise holds transmission back |
| Group repair, texts without a turn, speed reports | Simulated only |
| **Listen only** | Not tried on the radio's audio. It cannot transmit, so it can be |
| US rules | Read from the Cornell LII copy of Part 97; 97.303 footnotes not read. Whether a picture file counts as data or image emission is not settled. Power limits are not checked |
| Repeaters | The 0.5 s lead and 2 s pause are not tried on one |
| Chat screen with a live net | Seen with made-up data only; no radio or audio device was opened |

## Needs something from outside

| # | Item | Needs | What exists now |
|---|---|---|---|
| B3 | Other radios, and Icom CI-V | Those radios | Written from the makers' command formats; simulated only |
| B8 | Satellite pass accuracy | A reference predictor | Internal geometry checks only |
| B9 | cty.dat licence | Re-check on country-files.com | Terms taken from the notice WSJT-X ships with it |
| B10 | Offline map roads and regions | Licensed map data | Natural Earth 1:50m coastlines and grid |
| B11 | LoTW, eQSL, QRZ, Club Log, PSK Reporter, cluster, WSPRnet | The operator's accounts; a Club Log API key | Off until asked; tested only against local fakes |
| B12 | MUF estimate | ITU-R maps or ionosonde data | NOAA K index, flux and X-ray only |
| B13 | JS8 against JS8Call | A second station or recording | Packing, relaying and automatic replies unproven |
| B14 | VARA, DMR, D-Star, YSF | Vendor software, vocoder licensing, hardware | None |
| B15 | Signal classifier | Labelled off-air captures | Rule-based, synthetic signals only ([classifier](classifier.md)) |
| B16 | Built-in TLS for remote access | A certificate approach | Tunnel over SSH or VPN ([remote](remote.md)) |
| B17 | Signed installers | Signing certificates | Unsigned builds (ad-hoc signed on macOS) |
| B18 | Windows on a real machine | Someone to install and run it | CI builds and tests it; never opened by a person |

## Only tested against ourselves or a local fake
- **Modes:** no off-air or cross-software check beyond FT8 receive, including PSK (and its varicode table), RTTY,
  packet, digital voice, SCAMP, WWV, analysis and FMT. Occasional false decodes appear in JT65B and FST4-300, as in
  WSJT-X. A just-started SCAMP receiver can miss the first transmission. OFDM-500F often fails to read after noise.
- **fldigi:** THOR and FSQ pictures are aligned in loopback only; the FSQ picture start assumes fldigi's header
  ending. FSQ commands were never tried against fldigi; FSQ needs its signal selected (normally 1500 Hz). The
  Hellschreiber loopback test failed once in about ten runs.
- **From memory of the specification or program:** SSTV timings, APRS compressed and Mic-E examples, FSQ, weather fax,
  M17 and FreeDV dial frequencies, repeater CAT formats and tones, FT-8x7 opcodes, antenna, tuner, amplifier and
  switch commands, upload and confirmation-download formats.
- **WSJT-X modes** are not told the operator's callsign, so hashed calls print as <...>. An MSK144 reply can slip a
  period. Grid-contest sequencing is unverified.
- **Winlink** never tried against a real gateway (it may require the client to be registered). **ARDOP** only against
  itself over clean audio; a test-file session lasts at most 15 minutes.
- **SDR:** no real rtl_tcp server; SigMF interchange untested.
- **Voice to text:** one clean recorded sentence, never radio audio. For a remote station the desktop app now does it,
  and that has not been run with a speech model against a live station.
- **Local assistant:** a fake Ollama server only; a server elsewhere on the network (plain HTTP, Ollama started with
  `OLLAMA_HOST=0.0.0.0`) has not been tried.
- **Input:** hand key and shortcut timing, CW sidetone latency, a physical MIDI controller; the IC-705/9700 combined
  tone command.
- **Other:** printing cards; split uses the repeater offset, tried on a simulated radio only.

## Not built
- **FT8/FT4:** separate transmit and receive audio frequencies ("hold Tx freq") and a receive-frequency pane;
  Fox/Hound; non-grid contest messages (ft8_lib cannot pack or unpack them).
- **Operating aids:** highlighting new countries and grids; a JS8 heard-stations list with quick actions; an APRS
  position-beacon builder; WSPR's random transmit percentage.
- **Modes:** see [MODES](MODES.md). OFDM-3500, SCAMP OOK and SCAMP FSK fast did not decode their own signal reliably.
  FSQ `+ < > ~` commands; sending FSQ pictures.
- **Radio:** Elecraft repeater settings; TS-480/590 split shift; DCS send-only on the IC-7100; transmit without CAT;
  starting an ATU tune; vendor amplifier or switch protocols; SWR-based transmit inhibit.
- **Other:** voice memories recorded from a remote computer; MIDI in Linux and Windows desktop windows; battery on
  Windows; time machine beyond demodulated audio; SoapySDR except through rtl_tcp; plugin UI and per-plugin
  permissions; protocol envelope versioning; WebGL/WebGPU waterfall.

## Known small defects
- Saving received audio keeps at most 120 s, whatever length is asked for, and does not say so.
- The lost-sample counter adds 1 per sample on overflow but 1 per xrun, so it can understate loss.
- On Linux the serial port list includes empty `/dev/ttyS*` entries, and one radio codec can appear as several
  audio inputs with the same name.
- At 1024x600 the FT8 decode list shows about one row under the queue bar; at 800x480 the band keys scroll sideways.

## Slow test machines
On the older Linux machines some JS8 engine tests fail on timing (heartbeat, relay and held-message tests), and the
`shackstack-mode-fldigi` tests can take over 25 minutes when run together. Each passes alone.

## Linux USB audio (B2, B21): fixed, kept for troubleshooting
On one FT-991A the codec reset every few seconds because the kernel's `usbhid` driver claimed its HID interface
(08bb:29b3); a udev rule keeping `usbhid` off it cured that. Its audio also ran about 2% slow until the cable moved
from a hub to a port directly on the PC, which stopped FT8 from decoding. After both, a 30-minute soak lost nothing
(2026-12-17). Why either happens is not known. The desktop app's CPU use has not been measured on such a machine.

## PTT footswitch (2026-12-23): not tried with the pedal
F13 (talk) and F14 (STOP) were checked with key events in a browser only. Whether the keys `ptt_host.py` presses
arrive as F13 and F14 in the desktop app, on macOS and Linux, has not been tried.
