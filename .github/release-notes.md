ShackStack 0.2.0, an amateur radio station application. Still an early release.

**New since 0.1.3**
- Run a station from another computer: the desktop app remembers stations and their tokens, plays the received audio
  (up to 400%), sends your microphone, and chooses the radio's audio devices.
- A radio-style operating panel. Choosing a mode sets the radio's mode and tunes to the usual frequency.
- S meter, power out, ALC, SWR and a power setting for current Yaesu radios.
- A calling queue, repeated CQ and beacons, a macro editor, and country and distance on decodes.
- A microphone level bar beside Hold to talk.
- Voice to text for a remote station runs on the computer you are at, not the one at the radio.
- The headless station service can transmit, only if started with `--allow-radio-transmit`.
- Fixes for FT-991A CAT dropping, audio falling behind on slow computers, and live decoding.

**Please read before installing**
- **FT-991A, no audio on transmit in FM:** set radio menu 074 (FM MIC SELECT) to `REAR` and 077 (FM PKT PORT SELECT)
  to `USB`. See `docs/remote.md`.
- **Transmit has had little testing on a real radio** (FT8 from the headless service). Use a dummy load and low power
  first, and follow `docs/bench-checklist.md`.
- ALC and SWR have no units, so there is no high-SWR warning.
- Most modes have only been checked against their own signals. See `docs/BLOCKERS.md`.
- Use 0.2.0 on both ends of a remote connection.
- The installers are **not signed**, so macOS and Windows will warn that the developer is unknown. On macOS, after the
  first attempt to open it, allow it under System Settings > Privacy & Security.
- Linux needs Debian 12, Ubuntu 22.04 or newer. The Windows app has never been opened by a person.

**Which file**
| System | File |
|---|---|
| Mac with Apple Silicon | `.dmg` (Intel Macs are not built) |
| Windows | `.msi`, or `-setup.exe` |
| Debian, Ubuntu | `.deb` |
| Fedora, openSUSE | `.rpm` |
| Arch | `.tar.gz` with `PKGBUILD` |
| Other Linux | `.AppImage` (larger; carries its own libraries) |

ShackStack is GPL-3.0-or-later. The source for this release is attached below; third-party work is listed in
`CREDITS.md`.
