# ADR 0001: Phase 0/1 architecture

## Dependencies
```mermaid
graph TD
  desktop[apps/desktop Tauri + React] --> engine
  stationd[apps/stationd] --> engine
  desktop --> builtins[modules/builtins]
  stationd --> builtins
  builtins --> cw[modes/cw] & insp[modes/signal-inspector]
  engine --> domain & dsp & storage
  cw --> domain
  insp --> domain & dsp
  storage --> domain
```

## Decisions
1. One synchronous `Station` behind a mutex, advanced by `tick(elapsed)`. Tests drive a virtual clock.
   Revisit when live audio arrives: capture must use lock-free ring buffers and decoder worker threads.
2. Outputs pass through a bounded channel tagged with a session generation; mode change, seek and source
   change bump it, so late results are dropped.
3. Commands are a typed enum; TypeScript is generated with ts-rs. Spectrum is a separate binary call.
4. First-party modules are registered in `modules/builtins`; third-party ones load as sandboxed WASM.
5. UI contribution is declarative (`ViewKind`); the shell never branches on module id.
6. Practice data is a separate SQLite file.
7. Desktop uses IPC only. `stationd` is a loopback development bridge behind the same engine.

## Deviations from the recommended stack (reversible)
- Plain CSS tokens instead of Tailwind and a component library.
- Canvas 2D waterfall (the reduced CPU path). WebGL2/WebGPU wait for measurements.
- Command envelopes have no version, command ID, correlation ID or sequence yet. Needed before remote use.

## Module lifecycle
```mermaid
stateDiagram-v2
  [*] --> Registered: validated as a set
  Registered --> Running: create session
  Running --> Registered: switch / close
  Registered --> Disabled: operator
  Running --> Disabled: operator
  Running --> Quarantined: panic
  Disabled --> Registered: enable
  Quarantined --> Registered: enable
```
Suspend/resume is not implemented. CPU and memory limits apply to WASM plugins only; a hung built-in module
would stall the engine.

## Transmit states
```mermaid
stateDiagram-v2
  [*] --> ReceiveOnly: no output attached
  ReceiveOnly --> Disarmed: attach test-file sink
  Disarmed --> Armed: operator, mode + dial + at most 15 min
  Armed --> Scheduled: job passes every check
  Scheduled --> Transmitting: on time, checks pass again
  Scheduled --> Armed: slot missed (never sent late)
  Transmitting --> Armed: audio done, release confirmed
  Armed --> Disarmed: stop, expiry, mode/source change, clock jump
  Scheduled --> Disarmed: stop, failed check, clock jump
  Transmitting --> Disarmed: stop, watchdog, expiry
  Transmitting --> Fault: release unconfirmed (latched)
```
STOP shares the engine lock with other commands; a priority path is not built.

## Later decisions (phases 2-8)
- Live audio: device callback writes a lock-free ring; the engine drains it under its lock. FT8 decode (about
  30 ms) runs there; the 10 s ring makes dropouts from that unlikely, but it is not measured under load.
- Modules may declare settings, prepare transmit audio, run a two-way exchange and report faults. The shell
  still renders by `ViewKind` and capabilities (`transmit`, `slotted`, `exchange`).
- Third-party modules are WebAssembly with no imports, fuel and memory limits (wasmi).
- Practice and live logs are separate databases.
