# Running the station service

```bash
corepack pnpm --filter @shackstack/desktop build
```

```bash
cargo run --release -p shackstack-stationd -- add-token me admin
```

```bash
cargo run --release -p shackstack-stationd -- --web apps/desktop/dist
```

Open http://127.0.0.1:14747 and paste the token when asked. `SHACKSTACK_DATA_DIR` holds logs, `tokens.json` (hashes
only) and `audit.log`; `SHACKSTACK_FIXTURES` points at the bundled recordings.

## From another computer
The service speaks plain HTTP. **Do not put it on an open network.** Keep it on loopback and tunnel:

```bash
ssh -L 14747:127.0.0.1:14747 user@station
```

To listen on a VPN address (tokens required): `--listen 100.64.0.5:14747`. Add `--host name:14747` for a DNS name.
Built-in TLS is not implemented (docs/BLOCKERS.md).

## The desktop app as the screen
The desktop app can run another computer's station instead of its own. In **Settings > Station > Station location**
choose "Run another computer's station", give the address (`10.0.0.231:14747`) and an access token. The next start asks
again, with the address filled in; choose "Use this computer" to go back. The token is asked for at every start and is
never saved.

- The radio, the sound card, the decoders and the logbook stay on the station's computer. The window is its screen: the
  audio input, radio and frequency you pick are the station's.
- Nothing is sent to the radio's transmit side: the service never allows keying to a network client, so a remote
  window cannot transmit. STOP TX still reaches it.
- Only plain `http://host:port` is understood, as the service has no TLS. To keep the token off the network, tunnel
  (`ssh -L 14747:127.0.0.1:14747 user@station`) and give the address `127.0.0.1:14747`.
- A token needs the administrator role to connect the radio or tune it; an operator can choose modes and audio.

## Starting at boot (Linux)
A system unit running as the operator's account, with the `audio` and `dialout` groups, that starts
`shackstack-stationd --listen <address>:14747 --web apps/desktop/dist`. The service does not remember the radio or
audio choice: after a restart, connect them again from the window.

## Rules
- Roles: viewer (look, STOP TX), operator (receive, log, transmit with the lease), administrator (everything).
- One transmit lease, 30 s, renewed by any request from its holder. Lapse, release or takeover stops and disarms.
- Every changing request carries a unique `x-shackstack-request-id`; repeats are refused.
- Revoke by deleting the entry from `tokens.json` and restarting.

## HTTP API (protocol version 1)
| Method and path | Body | Reply |
|---|---|---|
| GET /api/health | | `ok` (no sign-in) |
| POST /api/command | `Command` JSON | `Reply` JSON, or `StationError` with 401/403/409/422 |
| GET /api/spectrum?from=N | | binary: u32 generation, bins, rows, first sequence, then f32 dBFS (little endian) |
| POST /api/lease | `true` to take, `false` to release | current holder or null |

Headers: `x-shackstack-client` (any value, required), `authorization: Bearer <token>`, `x-shackstack-request-id`.
Types are generated in `packages/contracts/generated`. Read-only example:

```bash
curl -s -H 'x-shackstack-client: example' -H 'authorization: Bearer TOKEN' -H 'content-type: application/json' -d '{"type":"snapshot","after":0}' http://127.0.0.1:14747/api/command
```
