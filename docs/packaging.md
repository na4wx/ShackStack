# Packaging

```bash
corepack pnpm --filter @shackstack/desktop tauri build
```

Output is in `target/release/bundle/`. Builds are **unsigned**; no keys are in this repository.

## Where each system is built
- **Windows:** GitHub Actions (`.github/workflows/ci.yml`), on every push.
- **macOS:** the operator's Mac.
- **Linux:** the operator's Linux machine, or an x86-64 container on the Mac. For a release, the newest GLIBC symbol needed by
  `shackstack-desktop` must be 2.35 or older (`objdump -T`), so it runs on Debian 12 and Ubuntu 22.04; build in
  an `ubuntu:22.04` container on a newer system.

GitHub no longer tests macOS or Linux, so run `corepack pnpm run check` on both before pushing changes that could
affect them. To release, push the version tag, add the macOS and Linux files to the draft release
(`gh release upload vX.Y.Z FILE...`), then publish it.

| Platform | Artifact | State | Signing |
|---|---|---|---|
| macOS arm64 | .app, .dmg | released, unsigned | Developer ID certificate, then set `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` for Tauri to sign and notarise |
| macOS Intel | .app, .dmg | not built | as above (`--target x86_64-apple-darwin`) |
| Windows x64 | .msi / .exe | released, unsigned; never opened by a person | Authenticode certificate, `bundle.windows.certificateThumbprint` |
| Linux x86-64 | .deb, .AppImage, .rpm, .tar.gz | released, unsigned | detached signature |
| Linux ARM64 | | not assessed | |

- macOS asks for microphone access the first time an audio input is opened (`src-tauri/Info.plist`).
- Linux serial/audio access for radio control: add the user to `dialout` and `audio`.
- No automatic updates. Uninstall by removing the app; data stays in the app data folder
  (macOS `~/Library/Application Support/com.shekinatech.shackstack`), delete it separately.
- Before distributing: `python3 tools/notices.py` writes the SBOM and notices to `dist-meta/`; ship the notices,
  fill in packages listed without a licence file, and choose a project licence.
