# Plugin SDK (host API 0.1)

A plugin is a folder with `plugin.json` and one WebAssembly module (`.wasm` or `.wat`). Copy it to
`<data folder>/plugins/` and restart. `sample-peak/` is a complete example.

## Module contract
No imports are allowed. Export:

| Export | Meaning |
|---|---|
| `memory` | linear memory, at most 16 MiB |
| `shackstack_input() -> i32` | address of a buffer for `f32` samples |
| `shackstack_capacity() -> i32` | its size in samples (1-65536) |
| `shackstack_output() -> i32` | address where result text is written |
| `shackstack_process(count: i32, sample_rate: i32) -> i32` | handle `count` samples; return the text length in bytes, or 0 |

Each call has a fixed instruction budget. A trap or exhausted budget disables that plugin and shows why; receive
and other modules keep running. Text is treated as untrusted: it is displayed, never interpreted.

## Compatibility
`host_api` is a semver requirement on the host API. While the host is 0.x, a minor bump may break plugins.
Plugins cannot transmit, decode into the contact log or contribute views beyond a text transcript.
