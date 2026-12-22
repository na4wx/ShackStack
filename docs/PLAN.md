# Phased plan (spec section 11)

Last updated 2026-12-13. "Built" means the code exists and passes its own tests; it does not mean proven on
real hardware or against other software. No phase has all of its exit evidence. Details:
[BLOCKERS.md](BLOCKERS.md), [MODES.md](MODES.md).

| Phase | Status | Main gap |
|---|---|---|
| 0 Foundation | Built; CI builds and tests Linux, Windows and macOS | |
| 1 Receiver, registry, replay, logbook | Built | full-screen check by a person |
| 2 Live RX, audio, CAT, profiles, FT8/FT4 RX | Built | real sound card and radio; FT4 recordings |
| 3 TX coordinator, FT8/FT4 TX, logging | Built, radio output included | never keyed a real radio; independent decoder |
| 4 JS8, inbox, keyboard family, macros | Built | interoperability with JS8Call and fldigi |
| 5 FLDigi parity, weak-signal, voice, packet, images, digital voice, messaging | Mostly built | off-air checks; some modes left out (MODES.md) |
| 6 Advanced SDR, multiple receivers, time machine, classifier, band monitor | Built | real SDR; classifier only on synthetic signals |
| 7 Logbook, awards, maps, satellites, field, sync, accessories | Built in most parts | accounts and hardware; offline map regions |
| 8 Remote station, automation, SDK, local AI | Partial | built-in TLS, plugin UI and permissions, a real Ollama |
| 9 Release qualification | Started: unsigned installers from CI | signing, Linux and Windows on real machines, soak and performance |
