# Running the station service

## Install or update with one script (Linux)
On the computer at the radio, as your normal user:

```bash
curl -fsSL https://raw.githubusercontent.com/na4wx/ShackStack/main/install.sh -o install.sh
```

```bash
bash install.sh
```

It asks whether other computers may connect and whether the radio may transmit (the default is receive only), installs
what is missing, builds the service in `~/ShackStack`, starts it at boot, checks that it answers and prints an access
token. It uses apt, dnf or pacman, and needs systemd and a 64-bit system.

**To update**, run `~/ShackStack/install.sh` again while the radio is not transmitting. It keeps your settings, tokens,
logbook and transmit choice. The logbook and settings are copied to `.shackstack-data/backups` first (the last three are
kept), and if the new version does not start, the previous one is put back. It stops without changing anything if the
checkout has changes of its own.

| Option | Does |
|---|---|
| `--lan`, `--local` | Let your network connect, or only this computer |
| `--interface NAME` | Use this network interface instead of the default route's |
| `--transmit`, `--no-transmit` | Allow or forbid keying the radio; read "Transmitting from another computer" first |
| `--token NAME` | Create another administrator token |
| `--no-update` | Build the checkout as it is |
| `--yes` | Ask nothing. This also confirms that the radio is not transmitting |
| `--uninstall` | Remove the service; the checkout, logbook and tokens stay |

After every restart, connect the radio and choose its audio again.

## By hand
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
choose "Run another computer's station", give the address (`10.0.0.231:14747`) and an access token. The app saves
both, so from then on you pick the station from a list, or "Use this computer". "Forget" removes a saved station and
its token. The next start after using another station shows the same choice.

The saved tokens are in `stations.json` in the app's data folder, which only your user account can read. They are not
encrypted. To cancel a token, remove it at the station.

- The radio, the sound card, the decoders and the logbook stay on the station's computer. The window is its screen: the
  audio input, radio and frequency you pick are the station's.
- A remote window cannot transmit unless the station allows it (see "Transmitting from another computer"). STOP TX
  always reaches the station.
- Only plain `http://host:port` is understood, as the service has no TLS. To keep the token off the network, tunnel
  (`ssh -L 14747:127.0.0.1:14747 user@station`) and give the address `127.0.0.1:14747`.
- A token needs the administrator role to connect the radio or tune it; an operator can choose modes and audio.

## Sound and microphone on the computer you are at
With the station elsewhere, "Your audio" in Settings > Audio lists *this* computer's devices, not the station's.
- **Listening:** the station plays what it hears to a virtual headset (`remote:headset`) and the window fetches it
  (`GET /api/audio`) and plays it on the speakers or headphones you chose. A browser offers only "This computer's
  speakers"; the desktop app lists your real devices. After a station restart the window asks for the sound again.
- **Talking:** while you hold the talk button the window sends your microphone (`POST /api/mic`) to a virtual
  microphone (`remote:mic`) that the station's talk reads. It needs an administrator token and transmit control
  (taken automatically when you press talk), and the station drops microphone audio unless a talk is open.
- **Browsers and the microphone:** a browser only allows a microphone on https or localhost, and the service is plain
  http. Reach it through an SSH tunnel, `ssh -L 14747:<station>:14747 <you>@<computer>`, and open
  `http://localhost:14747`: that counts as local, so the microphone works. Listening needs no tunnel.
- **Voice to text** is done on the computer you are at, by the desktop app: the speech model is downloaded and run
  there, from the same audio, and the station's own voice to text is turned off when you connect. It works only while
  you are connected. In a browser, voice to text still runs on the station.
- **Voice memories** are not recorded from a remote computer yet.

### FT-991A: no audio on transmit in FM
The radio takes its transmit audio from the microphone or the rear data jack unless told to use USB. Set menu **074 FM
MIC SELECT** to `REAR` and **077 FM PKT PORT SELECT** to `USB` (its factory value is `DATA`). This made FM talk work on
the operator's radio. SSB and AM have their own pairs of menus (106/109 and 045/048), not yet tried. Set 074 back to
`MIC` if the hand microphone stops working.

### Transmitting from another computer
Off by default: the service cannot key the radio, and talking goes to a test file. The operator at the station
turns it on by starting the service with the flag **`--allow-radio-transmit`**. It refuses to start with the
flag if no access tokens exist (`add-token`), so it is never open to everyone. Then an administrator chooses the
radio's sound card in the window (**Settings > Audio > To the radio**), connects the radio, and talks or sends as at
the station. Each window remembers that choice per station. The radio's own audio is a device on the station; the
virtual headset and microphone can never be chosen as the radio or as a receive input. STOP works for every role.

- An administrator has to connect the radio and choose its audio input. After that, an operator holding transmit
  control can send typed and timed modes; voice needs an administrator.
- A window takes transmit control by itself when you press talk or send. With two administrators, that takes it
  from the other one and stops their transmission.
- If the connection is lost, control lapses after 30 s and the station stops transmitting.
- The connection is not encrypted. Anyone who captures a token can key your radio, so use an SSH tunnel or a VPN.
- Anyone who can sign in as an administrator can put a signal on the air under the station's licence, so give
  administrator tokens only to licensed operators you trust.
- You are responsible for what an unattended station sends. A real radio has been keyed from the service once, not
  yet from a remote window (docs/BLOCKERS.md B24).

## Starting at boot (Linux)
`install.sh` sets this up. To do it by hand, use the unit `shackstack-stationd.service` and the launcher
`shackstack-stationd-run` in `deploy/systemd/`. The launcher finds the network address at each start and passes the
flags in `SHACKSTACK_STATIOND_ARGS` to the service; the settings it reads are listed at its top. Put the launcher in
`/usr/local/bin` and the unit in `/etc/systemd/system`, change `YOUR_USER`, then run
`sudo systemctl daemon-reload && sudo systemctl enable --now shackstack-stationd`. The unit as shipped has
`Environment=SHACKSTACK_STATIOND_ARGS=--allow-radio-transmit`; delete that line for a receive-only station.

The service does not remember the radio or audio choice: after a restart, connect them again from the window.

## Rules
- Roles: viewer (look, listen, STOP TX), operator (receive, log, listen to the headset, transmit with the lease), administrator (everything, including voice and arming the radio when the service allows it).
- One transmit lease, 30 s, renewed by any request from its holder. Lapse, release or takeover stops and disarms.
- Every changing request carries a unique `x-shackstack-request-id`; repeats are refused.
- Revoke by deleting the entry from `tokens.json` and restarting.

## HTTP API (protocol version 1)
| Method and path | Body | Reply |
|---|---|---|
| GET /api/health | | `ok` (no sign-in) |
| POST /api/command | `Command` JSON | `Reply` JSON, or `StationError` with 401/403/409/422 |
| GET /api/spectrum?from=N | | binary: u32 generation, bins, rows, first sequence, then f32 dBFS (little endian) |
| GET /api/audio?from=N | | binary: u32 rate, u32 count, u64 first sample number, then `count` samples as i16 (little endian); needs the headset to be `remote:headset` |
| POST /api/mic?rate=R | raw i16 little-endian mono PCM | `true` if a talk took it; administrator holding the lease only |
| POST /api/lease | `true` to take, `false` to release | current holder or null |

Headers: `x-shackstack-client` (any value, required), `authorization: Bearer <token>`, `x-shackstack-request-id`.
Types are generated in `packages/contracts/generated`. Read-only example:

```bash
curl -s -H 'x-shackstack-client: example' -H 'authorization: Bearer TOKEN' -H 'content-type: application/json' -d '{"type":"snapshot","after":0}' http://127.0.0.1:14747/api/command
```
