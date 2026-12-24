ShackStack 0.3.0, an amateur radio station application. Still an early release.

**New since 0.2.0**
- **ADRL**, a new mode of our own: group chat, pictures and files over the air, with automatic hosting, relaying and
  speed. The [protocol is published](https://github.com/na4wx/ShackStack/blob/main/docs/adrl-spec.md). It has been
  tested in simulation only and has never been on the air. **Listen only** never transmits. US rules only.
- Unread ADRL messages show on the Operate button and along the bottom of the window; history is under Messages.
- The scope takes less room, and shows only the audio each mode uses.
- Voice reports start at 59. The logbook and map open on your live log. Network is now called Online.
- The meter panel is hidden when no radio is set up, and Settings can search the modes.
- F13 talks and F14 stops, for a [USB footswitch](https://github.com/na4wx/ShackStack/blob/main/tools/ptt-footswitch/README.md)
  you can build (not yet tried with the pedal itself).
- Voice to text works again for a remote station, and no longer prints stray lines of "you".

**Please read before installing**
- **FT-991A, no audio on transmit in FM:** set radio menu 074 (FM MIC SELECT) to `REAR` and 077 (FM PKT PORT SELECT)
  to `USB`. See the [remote guide](https://github.com/na4wx/ShackStack/blob/main/docs/remote.md).
- **Transmit has had little testing on a real radio** (FT8 from the headless service). Use a dummy load and low power
  first, and follow the [bench checklist](https://github.com/na4wx/ShackStack/blob/main/docs/bench-checklist.md).
- ALC and SWR have no units, so there is no high-SWR warning.
- Most modes have only been checked against their own signals. See the [list of unproven items](https://github.com/na4wx/ShackStack/blob/main/docs/BLOCKERS.md).
- **Update both ends of a remote connection.** 0.3.0 does not work fully with an older station service.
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
