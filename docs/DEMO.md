# Demo walkthrough

1. `corepack pnpm run dev`, then **Play a recording… → Explore a recording**. A REPLAY badge appears; TX is inhibited.
2. In the top bar, set **Operating mode** to **CW**. Press **Play**.
3. The fixture is 24.8 s: 700 Hz tone (0-3 s), silence, 1500 Hz tone (4-7 s), silence, then CW at 700 Hz.
   The transcript reads `CQ CQ DE N0CALL N0CALL K`.
4. Drag the timeline to 5 s, pick **Signal inspector**, click the 1500 Hz peak (or type the tone). Peak reads
   about 1500 Hz. The recorded dial frequency does not change.
5. Enter a callsign, **Replay time**, **Save practice contact**. Restart the app, open **Logbook**, **Export ADIF**.
6. **STOP TX** (Ctrl/Cmd + .) reports that nothing was keyed.

## Other things to try
- **RTTY recording:** mode RTTY 45, tone 2125. **Packet recording:** mode Packet 1200 / APRS.
- **Test-file transmit:** close any recording, save a profile with callsign and grid (Settings), check the clock,
  choose FT8, **Test to file**, **Call CQ**. Audio appears in `tx-test/` in the data folder. Nothing radiates.
- **Live input:** **Listen to…**, then pick the device by name. The desktop app reopens it at the next launch.

- **CW and voice transmit:** pick CW or a Voice mode, **Test to file**, and send. For voice, first add a WAV file, or
  listen to a microphone and press **Keep last 10 s as a message**. Test files only.

## FT8
Close the source, choose **Play a recording… → Explore an FT8 recording**, select **FT8 receive**, press **Play**. Decodes appear at
15 s and 30 s. Clicking a message marks its audio frequency; nothing is keyed. Seeking into the middle of a slot
skips that slot.

## Fixture
`python3 tools/generate_fixtures.py` regenerates `fixtures/practice-receive.wav` and `.json` deterministically
(seed 1, stdlib only, CC0). The generator shares no code with the decoder. It is synthetic and clean, so it
shows the path works and says nothing about weak-signal performance.

`fixtures/ft8-offair.wav` is two consecutive off-air slots from ft8_lib's test set (MIT, commit 9fec6ca), with
their decode lists (`*.reference.txt`, WSJT-X output format). It contains real stations' callsigns.

## Screenshots
`docs/screenshots/`, produced by `node tools/ui-smoke.mjs` in headless Chrome (not the macOS WKWebView).
