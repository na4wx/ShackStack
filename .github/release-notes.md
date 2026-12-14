An early build of ShackStack, an amateur radio station application.

**Please read before installing**
- **Transmit has never been tried on a real radio.** For a first test use a dummy load and low power, and follow
  `docs/bench-checklist.md`.
- Most modes have only been checked against their own signals. See `docs/BLOCKERS.md`.
- The installers are **not signed**, so macOS and Windows will warn that the developer is unknown. On macOS,
  after the first attempt to open it, allow it under System Settings > Privacy & Security.
- The Linux and Windows apps are built and tested automatically but have not yet been run by a person.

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
