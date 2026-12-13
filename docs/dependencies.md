# Dependencies and licensing

ShackStack is GPL-3.0-or-later (`LICENSE`); fldigi's modems (modules/modes/fldigi/vendor) are GPL-3.0-or-later.
Anyone given the app is entitled to its source, so a release must publish it or offer it. `python3 tools/notices.py` writes a full SBOM and notices to `dist-meta/`
(470 components; 50 packages ship no licence file and need their text added by hand).

Added since phase 1: cpal (Apache-2.0), rtrb, sgp4 (MIT), wasmi, sha2, getrandom, tower-http.

Direct runtime dependencies (locked in Cargo.lock / pnpm-lock.yaml; licence as declared in package metadata):
tauri 2.13.0 (Apache-2.0 OR MIT), axum 0.8.9 (MIT), tokio 1.54.2 (MIT), rusqlite 0.37.0 (MIT, bundles SQLite,
public domain), rustfft 6.4.1 (MIT OR Apache-2.0), hound 3.5.1 (Apache-2.0), ts-rs 11.1.0 (MIT), serde,
semver, chrono (MIT OR Apache-2.0), React (MIT), @tauri-apps/api (Apache-2.0 OR MIT).

Transitive: 441 Cargo packages, mostly MIT/Apache; a few MPL-2.0 (file-level copyleft) need notices at
distribution. No SBOM, notices file or full review yet.

## Vendored
| Component | Licence | Where | Notes |
|---|---|---|---|
| ft8_lib @ 9fec6ca | MIT | modules/modes/ft8/vendor | unmodified; described upstream as not really a library yet |
| KISS FFT (in ft8_lib) | BSD-3-Clause | vendor/ft8_lib/fft | notice in VENDORED.md; must ship with binaries |
| ft8_lib test recordings | MIT (repository licence) | fixtures/ft8-offair* | off-air traffic with real callsigns |

## FT8 decision (2026-12-12)
Operator chose ft8_lib for receive. WSJT-X is not bundled or linked. Its decode lists are the reference.

Findings from inspection: MIT confirmed. ft8_lib converts levels to integers unchecked, so the wrapper clamps
input. ASan/UBSan over 3,000,000 random message payloads and 20 decoder runs on hostile audio found nothing after
that. SNR is not provided (upstream's demo derives a placeholder from sync score), so the app shows the score.

## Measured (full ft8_lib test/wav corpus, 60 files with lists, release build, Apple Silicon)
1298 reference messages, **1166 matched (89.8 %)**, each listed line counted once. Before multi-pass
subtraction (`src/multipass.rs`) and 4x time oversampling: 933 (71.9 %). 59 decodes are not in the lists
(before: 26); they read as ordinary exchanges but are not independently confirmed. DT error within 0.1 s and
frequency error within 2.2 Hz from the 1st to 99th percentile, slowest file 0.26 s (before: 31 ms).
SNR estimate within 3 dB of the median error for 70 % (before: 76 %; recovered signals are overlapped).
The subtraction and oversampling settings were tuned on this same corpus, so expect less on new audio.
The 0.66 s DT offset in the module was calibrated on it too. No invented message in 600 synthetic crowded
slots (FT8 and FT4). FT4 has no independent recordings.
Reproduce: `FT8_CORPUS=<ft8_lib>/test/wav cargo test --release -p shackstack-mode-ft8 -- --ignored --nocapture`

Build only: gfortran (WSJT-X modes; installed with Homebrew `gcc` 16.2.0 on 2026-12-13 with the operator's
approval). Its runtime is linked statically into the helpers, so users need nothing extra.
