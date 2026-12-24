# Progress

Last session: 2026-12-13. Git initialised, **nothing committed**. Blockers: [BLOCKERS.md](BLOCKERS.md).
Modes: [MODES.md](MODES.md).

## Done and checked (macOS 26, Apple Silicon)
- Round 1: all modes in MODES.md, station services, SDR/IQ receive, Winlink over telnet, pictures, digital
  voice, longer transmit for fixed-length modes.
- Round 2: JS8 automation, APRS ack, contest operating, ARDOP ARQ, repeater/DCS and PTT choices, click-to-tune,
  shortcuts/MIDI/hand key, fast STOP, IQ recording, bookmarks, time machine, confirmations, attachments,
  band monitor. On-air contacts are logged to the live log.
- Round 3: SCAMP and measurement modes, THOR/FSQ pictures, FSQ commands, JS8 relay, signal classifier,
  sidetone, IQ playback, CoreMIDI, antennas/amplifier/battery, local assistant.
- Transmit now works like a transceiver (no unlock file or arm step); one-press voice memories.
- Optional voice to text (whisper.cpp), saved frequencies, operating-screen layout, Hellschreiber fix.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (345 passed, 6 ignored), `node tools/ui-smoke.mjs`, release `ShackStack.app` builds and starts (window not inspected).

- ADRL (2026-12-24): own OFDM protocol for chat and files (`modules/modes/adrl`, `crates/engine/src/net.rs`,
  `NetPanel.tsx`). Modem, network, rules and engine tests pass against simulations only; never transmitted.
  Revised the same day (message format 1, specification 0.3): LDPC error correction, repair of group messages,
  short texts without a turn, speed reports, spectrum-based busy check, FM refused below 50 MHz, listen only,
  stored history, its own screen layout and unread notices.

## Next
1. Operator: bench checklist, off-air checks of the modes, accounts for uploads and Winlink.
2. Open the Linux and Windows installers from CI on real machines.
3. Remaining unbuilt items in BLOCKERS.md; feature-ledger.md has not been updated for this work.

## Key files
crates/engine/src/{station,txops,tx,source,online,sdr,mail,voice}.rs, crates/domain/src/{module,protocol}.rs,
modules/builtins/src/lib.rs, apps/desktop/src/App.tsx, apps/stationd/src/{main,access}.rs
