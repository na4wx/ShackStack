An early build of ShackStack, an amateur radio station application.

**Changed in 0.1.3** (not yet tried on the computer that showed the faults)
- New setting, Settings > Appearance > "Low power", for a small computer or remote desktop: no waterfall, and
  the screen is redrawn less often.
- With the setting off, the screen is now redrawn only when something has changed, and less often.
- Linux: the sound card is read with a larger buffer, meant to stop samples being lost on a busy computer.
- Windows: fixed an occasional "Access is denied" when starting an FT8 or similar decoder.

**Please read before installing**
- **Transmit has never been tried on a real radio.** For a first test use a dummy load and low power, and follow
  `docs/bench-checklist.md`.
- Most modes have only been checked against their own signals. See `docs/BLOCKERS.md`.
- The installers are **not signed**, so macOS and Windows will warn that the developer is unknown. On macOS,
  after the first attempt to open it, allow it under System Settings > Privacy & Security.
- Linux needs Debian 12, Ubuntu 22.04 or newer (the 0.1.0 Linux packages only ran on very new systems).
- The Linux and Windows apps are built and tested automatically but have had little use by people.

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
