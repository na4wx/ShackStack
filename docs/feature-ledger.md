# Feature ledger

Evidence levels: **ref** checked against an independent source; **sep** input from a separate generator written
here; **self** unit or round-trip tests; **ui** headless walkthrough only. Nothing is hardware verified.

| Feature | Phase | Level | Source | Tests |
|---|---|---|---|---|
| WAV replay, seek, spectrum | 1 | sep | engine/source.rs, dsp | DSP-01, milestone.rs |
| Module registry, lifecycle, quarantine | 1 | self | engine/registry.rs | MOD-01, MOD-02 |
| WASM plugin sandbox | 8 | self | crates/plugins | MOD-03 sandbox.rs |
| Live capture, gaps, device loss, recording buffer | 2 | self (simulated card) | audio, engine | live.rs |
| Clock check (SNTP) | 2 | self (local server) | engine/clock.rs | clock tests |
| Rig readback | 2 | self (simulated radio) | rig/src/lib.rs, engine/rig.rs | rig/src/tests.rs, station.rs |
| Profiles | 2 | self | engine/profiles.rs | station.rs |
| FT8 receive, SNR estimate | 2 | ref | modes/ft8 | reference.rs |
| FT4 receive | 2 | self | modes/ft8 | roundtrip.rs |
| TX coordinator | 3 | self (fake output) | engine/tx.rs | transmit.rs TX-01..03 |
| FT8 generation and exchange | 3 | self | modes/ft8, engine/txops.rs | DIG-03, transmit.rs |
| CW receive | 1 | sep | modes/cw | milestone.rs |
| PSK31/63 | 4 | self | modes/keyboard | modem.rs |
| RTTY | 4 | sep (RX) | modes/keyboard | modem.rs |
| Packet 1200, APRS, KISS | 5 | sep (RX) | modes/packet, engine/inbox.rs | modem.rs, station.rs |
| Logbook, ADIF, backup, awards | 7 | self | storage | LOG-01, awards |
| Grid, great circle, terminator, map | 7 | ref values / ui | domain/geo.rs | MAP-01 (partial) |
| Satellite passes, Doppler | 7 | self | crates/orbit | orbit tests |
| Messages, alerts | 7/8 | self | engine/inbox.rs, domain/alerts.rs | station.rs, alerts |
| Remote roles, lease, audit | 8 | self | apps/stationd | REM-01, request tests |
| Themes, compact layout | 1 | ui + contrast | apps/desktop | ui-smoke, check-contrast |
| SBOM, notices, packaging | 9 | partial | tools/notices.py | none |

## Protocol capability matrix
| Protocol | RX | TX (test file) | Backend | Level |
|---|---|---|---|---|
| FT8 | yes | yes | ft8_lib | RX ref, TX self |
| FT4 | yes | yes | ft8_lib | self |
| CW | yes | no | own | sep |
| PSK31/63 | yes | yes | own | self |
| RTTY 45 | yes | yes | own | RX sep, TX self |
| Packet 1200 AX.25/APRS | yes | yes | own | RX sep, TX self |
| JS8, other FLDigi modes, weak-signal others, images, digital voice, Winlink | no | no | none | planned |
