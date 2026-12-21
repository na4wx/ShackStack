# ShackStack repository

Master specification: `ShackStack-Prompt.md`. It wins over any other doc here.
Resume from `docs/PROGRESS.md`, but check code and test results before trusting it.

## Commands (from the repo root)
- `corepack pnpm run bootstrap` — install locked dependencies
- `corepack pnpm run dev` — desktop app
- `corepack pnpm run dev:web` — station service + web UI at http://127.0.0.1:1420
- `corepack pnpm run check` — fmt, clippy, tests, web build
- `node tools/check-contrast.mjs`, `python3 tools/notices.py`
- `node tools/ui-smoke.mjs` — real-UI walkthrough and screenshots (needs `dev:web` running, macOS Chrome or `CHROME=`)

## Rules
- Never key a transmitter, move hardware, upload, spot or send anything in development.
- Only `crates/engine/src/tx.rs` may hold a `TxSink`. The one sink that drives hardware
  (`engine/src/radio.rs`) is for the desktop host, and for the station service only when the operator starts it
  with `--allow-radio-transmit` (operator's decision, 2026-12-21): off by default, needs access tokens, sending
  needs the transmit lease, and losing the lease stops it. Never start it with that flag in development.
  Transmit behaves like a transceiver (operator's decision, 2026-12-13): no unlock file and no arm step; the radio is readied when the operator sends or talks,
  and automatic sending only while its switch is on. Keep STOP, the time-out timer, the band-edge and antenna
  checks, and no transmitting while a recording is open except voice memories. Never run it against a real port
  or audio device in development, except as in the next rule.
- Receive-only testing (operator's decision, 2026-12-14): on the operator's Linux go box, you may capture audio
  from the radio's sound card, and open its CAT port to read frequency and mode. Never key, send, tune, change the
  mode or any radio setting, and never select a radio output or a PTT port. Prefer `shackstack-stationd` without
  `--allow-radio-transmit`, which cannot transmit; if the desktop app is needed, leave its radio output unset and its transmit and tuning controls
  alone. Opening a port can raise RTS or DTR and key some radios, so before the first CAT test ask the operator to
  connect a dummy load and set low power, and wait for their answer. Holding RTS high stays the operator's choice.
- A new mode is a crate under `modules/modes/` plus one line in `modules/builtins`. No engine or shell changes,
  no per-mode conditionals in the UI (render by `ViewKind`).
- Record anything blocked or unverified in `docs/BLOCKERS.md`.
- Protocol types live in `crates/domain`; `packages/contracts/generated` is produced by `cargo test`. Do not hand-edit.
- Never synthesize decodes or meter readings. Unknown is shown as unavailable.
- Do not delete failing tests. No empty crates or inactive controls.
- `NA4WX` belongs only in example profiles; test data uses `N0CALL`.
- `modules/modes/*/vendor` is unmodified upstream; adapt in `csrc/`, never in place.
- ShackStack is GPL-3.0-or-later (operator's decision, 2026-12-13). Code from GPL projects (fldigi, WSJT-X,
  JS8Call) may be ported: keep its notices, record the source and commit in `VENDORED.md` and CREDITS.
