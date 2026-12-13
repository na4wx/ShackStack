# Vendored: ardopcf

- Source: https://github.com/pflarue/ardop
- Commit: e27af046c04f973ed8958a219844f655ead6c419
- Licence: MIT (`vendor/LICENSE`), Copyright (c) 2014-2024 Rick Muething, John Wiseman, Peter LaRue.
  GPL-compatible.
- `vendor/lib/rockliff`: Reed-Solomon coder by Simon Rockliff (1991), modified by Peter LaRue; "may be
  freely modified and/or given to whoever wants it" provided his name stays in the comments.
- `vendor/lib/zf_log/zf_log/zf_log.h`: header only, MIT (`vendor/lib/zf_log/LICENSE`), wonder-mice. The
  logging implementation is not built.

Files under `vendor/` are unmodified. Only the modem and protocol sources are taken: not the ALSA/Windows
audio, serial, TCP host interface, web GUI, WAV or logging code. `csrc/host.c` supplies what those provided:
audio in memory, a sample-counting clock, and a PTT function that only marks the end of a burst. It opens no
device or socket.

The upstream `ardopcf` asks that software incompatible with ARDOP not use the name; this is the upstream
modem itself.

One upstream behaviour the shim works around: `StartFEC` leaves its frame and repeat counters from the last
transmission unless a `FECMODE` host command reset them, so `csrc/host.c` zeroes them.
