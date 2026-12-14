An early build of ShackStack, an amateur radio station application.

**Changed in 0.1.2** (not yet tried on the radio that showed the faults)
- A sound card that drops out is now reopened every 2 s. This does not stop a USB link from dropping: check the
  cable, port and hub.
- New setting, Settings > Radio Settings > "Radio needs RTS high", for a Yaesu with CAT RTS enabled (FT-991A).
  Off by default. Leave it off if RTS keys your radio.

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
