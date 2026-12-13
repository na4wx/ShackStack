# Relay | Master implementation prompt for Claude Code

Act as the lead software architect, amateur radio DSP engineer, desktop product designer, and test engineer for Relay. Work directly in the supplied repository. Build a full-screen amateur radio station application for macOS, Linux, and Windows, plus a headless station service and remote client. Relay is a working name. Keep branding replaceable.

The operator should be able to connect a radio once, inspect the spectrum, choose a mode, work a station, and log the contact without reconfiguring devices or arranging multiple windows. Make the common operations obvious. Preserve access to advanced controls. The platform must remain useful in the field without internet access or a vendor account.

## 1. How to execute this assignment

1. Inspect repository instructions, existing files, branch state, toolchains, OS, and attached references. Preserve unrelated work. If the repository is empty, initialize an ordinary maintainable workspace. If it already has a compatible foundation, extend it.
2. Read this whole brief. Create a short architecture decision record, a dependency diagram, a feature ledger, and a phased implementation plan. Then start writing and running code in the same session. Do not spend the first session solely on documentation or a visual prototype.
3. Implement the first end-to-end milestone below before expanding horizontally. Continue through subsequent milestones as resources permit. Work independently on reversible engineering choices. Record assumptions and alternatives that materially affect portability, distribution, performance, safety, or interoperability.
4. Keep the application runnable between milestones. Use small changes and run relevant checks after each. Do not create dozens of empty crates, inactive controls, or fake integrations. Do not delete failing tests to make a build pass.
5. Use a developer simulator, deterministic recordings, virtual clocks, and non-radiating test sinks for development. Never key a physical transmitter, move hardware, publish a spot, upload a contact, or send a real message as part of automated development. Require deliberate operator action in the finished product.
6. If a device, credential, license decision, platform runner, or reference implementation is unavailable, record the precise limitation, implement and verify the independent portions, and continue. Avoid claiming an implementation works because a menu entry or interface exists.
7. Keep a compact repository instruction file and a durable progress file for future Claude sessions. Record the current milestone, last verified commit or working-tree state, exact commands, results, outstanding failures, decisions, next executable task, and relevant file paths. On resumption inspect actual code and test results before relying on that file.
8. At each handoff report what works, how to run it, what was tested on which platform, what remains simulated or unverified, and the next step. Distinguish feature completion from release readiness.

## 2. First runnable milestone

Deliver a usable offline receiver and logbook slice with a real signal-processing path. A developer with no radio should be able to perform the following walkthrough from a clean checkout.

1. Run one documented bootstrap command and one development command. Launch Relay in Midnight with a visible full-screen toggle. Choose **Explore a recording** without granting microphone access or creating an account.
2. Load a supplied or reproducibly generated, redistributable WAV fixture with independently known tones, pauses, and a frequency change. Show source, sample rate, timeline, UTC origin if known, and an unmistakable REPLAY badge. Keep the transmit path physically disconnected.
3. See an FFT trace and scrolling waterfall calculated from the samples. Pause, seek, resume, zoom, move the cursor over a peak, and read its frequency. A selected audio tone changes the analysis frequency. It must never masquerade as a CAT dial change.
4. Select a working signal inspector and a second real module such as a CW practice decoder or a verified FT8 receive backend. The second module must produce results from input samples. Do not synthesize decoded rows based on filenames, elapsed time, or prewritten UI responses. If FT8 is blocked, prioritize it in the next milestone.
5. Change modes and return. Preserve the source, valid tuning state, and each workspace's draft. Remove old subscriptions. Verify stale results cannot populate the new session.
6. Open a manual contact form, validate call, time, band, frequency, mode, and reports, save a practice contact, restart, find it, and export it to ADIF. Isolate practice data from live logs, awards, uploads, and spotted stations.
7. Run a test that registers a third example analysis module without editing core routing or adding a mode-specific conditional to the shell. Disable the module and prove the receiver continues.
8. Supply screenshots at desktop and compact sizes, fixture generation instructions, actual test results, and a short demo walkthrough. If screenshot capture is unavailable, provide the command and mark visual verification pending.

## 3. Product design

Use the supplied mockups as visual direction if present. This specification stands on its own. Treat sample callsigns, grids, frequency labels, meter values, and messages in pictures as illustrative. Use NA4WX only in example profiles. Ask the operator to configure their actual identity and location. Never infer a grid from a callsign.

### Persistent layout

- Default to a polished 16:9 full-screen operating console. Also support normal windows, multiple monitors, OS-native full-screen shortcuts, remembering last window geometry, and recovery when a display disappears.
- Top bar, about 48 px on desktop. Small waveform mark and Relay wordmark, workspace navigation, active source or connection health, station identity, UTC clock and clock quality. Keep a highly visible STOP TX control accessible throughout the app, including dialogs and compact views.
- Tuning strip, about 80–96 px. Large tabular frequency such as 14.074 000 MHz, band, radio mode such as USB-D, separate searchable operating mode such as FT8, calibrated S-meter where available, forward power or configured power with an explicit label. Show unknown values as unavailable. Never manufacture a meter reading.
- Spectrum and waterfall across the width. Start around one third of the usable height with draggable dividers, a shared frequency axis, independent RX and TX markers, and a clear selected passband. Allow collapsing, enlarging, and restoring.
- Lower workspace changes with the selected mode. Keep the radio controls spatially stable. Use quiet separators, restrained spacing, aligned tables, readable monospace text for figures and messages, and one obvious primary action.
- Bottom status strip. Show RX, pending TX, TX, inhibited, replay, or fault in text and color. Show relevant timing, offset, audio health, connection latency, or capture gaps. Allow details on demand.
- Avoid ornamental gauges, oversized empty cards, cluttered ribbons, gratuitous animations, nested settings walls, and constant popups. Make frequent actions reachable by keyboard or touch. Put specialist controls in a contextual drawer. Support resetting the layout.

### Workspaces

| Workspace | Operator tasks |
|---|---|
| Operate | Tune, decode, converse, control a QSO, log, switch receivers and modes |
| Explore | Wide spectrum, signal inspection, recording, replay and comparison |
| Map | Contacts, stations, reports, satellites, propagation, antenna bearing |
| Logbook | Search, edit, import, export, confirm, track awards and activations |
| Messages | Unified inbox, conversations, outbox, drafts, forms and delivery state |
| Station | Rig inventory, audio routing, station profiles, accessories, remote sessions and diagnostics |
| Settings | Appearance, controls, privacy, plugins, integrations, storage and advanced preferences |

### Mode-specific interaction

- FT8 and FT4 use the Midnight reference. Left pane about 58% with sortable UTC, dB, DT, Hz, message, filters and muted worked-before indicators. Right pane shows the selected call, grid if known, RX/TX history, exchange step, next message, a single mutually exclusive even/odd selection, auto-sequence, Enable TX, halt, and Log QSO. Show 15 s and 7.5 s cycles respectively. Selecting a decode prepares a contact without keying. Preserve manual control over offsets, messages and completion.
- JS8Call uses a heard-stations list on the left, directed conversation and composer in the center, and a slim station inspector on the right. Include speed, heartbeat, query SNR, inbox, group addressing, message storage and supported relay operations. Show queued, sent, acknowledged, expired, and failed states only when the protocol supports them. Make automatic RF responses opt-in.
- Keyboard modes use the Amber reference layout. Large receive transcript, separate transmit draft and queued text, editable macro strip for CQ, Answer, Report, Station and 73, plus AFC, squelch, tuning and modem-specific settings. Distinguish typed, queued and actually sent text. Support keyboard-first operation.
- The mode picker opens over the existing workspace with search, favorites, recent modes, families, variants, RX/TX availability, and concise reasons for missing capabilities. Include a shortcut to install or configure a missing backend where permitted. Switching modes must not require opening another application's UI for built-in modes.
- Voice mode emphasizes level, filtering, PTT, monitor and recording. Packet and messaging show routing and queues. Image modes show a progressive image canvas. Satellite mode shows pass geometry, uplink/downlink and tracking state. Adapt each view to its actual tasks.
- Provide a multi-radio overview with clear per-radio labels and an unmistakable active control target. Never let focus changes silently redirect PTT.

### Themes and accessibility

Implement design tokens with Midnight as default, cyan on graphite. Include Amber, Daylight, Night Vision in dim red, Field in high contrast, and OLED in true black. Themes are independent of modes. Use locally packaged licensed fonts or system fallbacks. Support keyboard traversal, visible focus, accessible names, reduced motion, color-independent state cues, adjustable type, touch-friendly actions and a textual equivalent of signal selection. Aim for WCAG AA contrast.

Test 1920×1080, 1440×900, 1366×768, 1024×600, and 800×480 plus high-DPI scaling. At 800×480 use compact navigation, a condensed tuning strip, collapsible spectrum, and tabbed activity/contact panes. Keep frequency, radio identity, TX state, and STOP TX visible. Do not shrink a desktop screenshot to fit.

## 4. Mandatory modular architecture

Treat modularity as a tested product requirement. The core coordinates resources, timing, state, policy, and events. It must not know how individual protocols encode a message, how a particular radio speaks CAT, how a map provider authenticates, or how a specific workspace draws its controls.

### Recommended technology

- Desktop shell in Tauri 2, React, TypeScript in strict mode, Vite, Tailwind CSS and reusable accessible components. Use pnpm and Cargo workspaces with pinned compatible versions and lockfiles.
- Rust core and DSP orchestration. Use proven optimized Rust, C, C++ or Fortran implementations where justified. Isolate foreign code behind small documented interfaces with ownership, error and cancellation rules.
- CPAL or tested native audio backends, Hamlib and selected native CAT drivers, SoapySDR and device-specific adapters. SQLite with migrations. MapLibre with authorized offline assets. Axum for the remote service, REST and WebSockets for control and events, WebRTC for real-time audio where suitable.
- Prefer WebGPU where the actual webview supports it. Include WebGL2 and a reduced CPU rendering path. Verify WKWebView, WebView2 and WebKitGTK independently. Do not require a discrete GPU.
- Use WebAssembly with explicit host capabilities for suitable third-party extensions. Prefer isolated processes for untrusted native decoders or drivers. Document alternatives when a platform or measured performance warrants a change.

### Suggested ownership boundaries

| Area | Owns | Must remain independent of |
|---|---|---|
| domain and contracts | IDs, units, typed commands, events, errors, schemas | UI, SQL, device libraries |
| station engine | Session orchestration, arbitration, lifecycle, clock and TX policy | Desktop shell and individual modes |
| signal pipeline | Sampling, channelization, filters, resampling, FFT, recording | React, network providers, logbook |
| mode modules | Protocol state, decoder, encoder, message validation, timing requests | Hardware handles and direct PTT |
| hardware adapters | Rig, SDR, audio, GPS, accessory capabilities and telemetry | Workspace components |
| application services | Contacts, awards, messaging, profiles, mapping, automation | Vendor-specific APIs |
| infrastructure | SQLite, secret store, file formats, provider clients, transports | Presentation |
| clients | Desktop, browser, headless CLI and accessible views | Direct device access |
| extension host | Discovery, compatibility, permission grants, quotas and isolation | Assumptions about a specific plugin |

Use a workspace such as apps/desktop, apps/stationd, apps/web, crates/domain, crates/engine, crates/dsp, crates/storage, crates/transports, modules/modes, modules/devices, modules/providers, packages/ui, packages/contracts, fixtures, tests and docs. Create packages as needed. Share the same engine implementation between local desktop and headless operation. Only one owner can claim a physical device at a time. Local operation must work without exposing a network port.

### Contracts to define and exercise

Define typed, versioned interfaces with a stable identifier, capability discovery, configuration schema, lifecycle, health reporting, cancellation and structured errors. Use Rust traits internally. Do not distribute Rust trait objects across an unstable dynamic library ABI. Generate TypeScript bindings or validate both sides against one shared schema.

| Contract | Required behavior |
|---|---|
| ModeProvider and ModeSession | Describe families, variants, sample formats, bandwidth, timing, RX/TX, configuration and UI contributions. Create isolated sessions, accept sample blocks, emit decodes and progress, validate messages, prepare timed audio or data, cancel, drain and close |
| WorkspaceContribution | Register a view by descriptor, supported actions, panels, shortcuts, settings and fallbacks. Resolve by capability through a registry |
| RigDriver | Enumerate, connect, negotiate capabilities, read state, tune, set supported parameters, return readback and disconnect. Restrict keying to the engine's privileged controller |
| SampleSource and SampleSink | Negotiate channels, sample type, rates, timestamp origin and clock. Report gaps, overruns, underruns, latency and loss |
| AccessoryDriver | Provide rotator, antenna, amplifier, tuner, GPS, battery or sensor capabilities, limits, telemetry and acknowledgments |
| ClockProvider | Supply UTC, monotonic time, uncertainty, provenance, health and discontinuity events. Include a controllable test clock |
| Recorder and ReplaySource | Index blocks, seek, define retention, preserve provenance and enforce replay isolation |
| ContactStore and SyncProvider | Transactions, queries, revisions, external IDs, conflict handling and retryable synchronization |
| MessageTransport | Model addressing, payload constraints, supported receipts, retries, draft conversion and expiration |
| MapLayer and SpotProvider | Advertise coverage, attribution, freshness, offline policy, rate limits and provenance |
| AutomationProvider | Subscribe to allowed events and submit typed intents through normal policy checks |

Each module manifest needs a namespaced ID, display name, semantic version, host API range, entry point, supported targets, dependencies, license, capabilities, requested permissions, configuration version, and resource requirements. Validate duplicate IDs, unmet dependencies, cycles, incompatible versions and invalid settings. Implement discover, validate, configure, start, suspend, resume, stop, unload, and recovery where applicable. Document which changes require restart. Keep per-instance state separate.

Built-in first-party modules may be compiled and registered through generated manifests. A new built-in mode may add its own package, descriptor, view, test vectors and build registration. It must require no changes to the engine, global mode switch, radio driver, shared toolbar or logbook schema. Third-party runtime plugins should use sandboxed declarative views or isolated surfaces. Never execute arbitrary plugin JavaScript in the privileged desktop context.

Give extensions no default access to raw devices, PTT, credentials, unrestricted files or networking. Authorize scoped permissions explicitly. Enforce CPU, memory, queue and execution limits. Quarantine repeatedly crashing plugins. A failing optional module must leave unrelated sessions usable. Publish an SDK, manifest schema, minimal sample mode, sample provider, contract test suite, migration guide, and compatibility policy.

### Event and data flow

- A client submits a typed intent. The engine checks identity, station, target receiver, ownership, expected revision, capabilities, current state and policy. The adapter applies an allowed operation. Emit success only after the appropriate acknowledgment. Distinguish requested, pending, observed, failed and unknown states.
- Include version, command or event ID, correlation ID, station ID, receiver/session ID, source, sequence, timestamp, payload and typed failure reasons as applicable. Provide snapshots and ordered deltas. On reconnect resynchronize state, discard obsolete commands and never replay a transmit request.
- Keep sample blocks and large FFT arrays off the general JSON event bus. Use bounded ring buffers or binary streams, single-owner device workers, reusable buffers and explicit backpressure. Drop stale display frames before sacrificing audio. Mark sample gaps for decoders. Keep allocation, logging, database work, blocking locks and network calls out of audio callbacks.
- Represent RF frequencies in integer Hz with explicit precision for fractional offsets or Doppler corrections. Distinguish dial frequency, SDR center, transverter offset, signed audio offset, sideband, occupied bandwidth, actual RF and displayed units. Use explicit dBFS, dBm, S units and calibration state.
- On mode change, cancel pending transmissions, confirm idle, snapshot settings, validate new requirements, prepare the pipeline, swap subscriptions atomically, and retire old workers. If preparation fails, restore a usable receive state and explain why. Never auto-rearm. Tag output with a session generation so delayed results cannot leak across switches.

## 5. RF, audio, spectrum and replay

- Support real audio input, complex IQ, compatible radio spectrum feeds, recorded sources and deterministic fixtures. Discover sample formats and supported rates. Provide channel selection, mono/stereo routing, gain and clipping indicators, resampling, latency and drift estimates, loopback diagnostics and safe device recovery. Never silently fall back to a laptop microphone or speakers after a USB device disappears.
- Clearly label audio passband versus wideband RF. A sound card receiving 3 kHz of radio audio cannot provide a panoramic view of the band. A rig's display-only spectrum stream may support visualization without raw samples for decoding. Disable unsupported operations with an explanation.
- Implement configurable FFT size, window function, overlap, averaging, peak hold, scale, noise floor, waterfall speed, sensitivity, palettes and dynamic range. Make the axis agree with zoom, pan, orientation and sideband. Include cursor readouts, adjustable passband edges, calibration corrections, band plan overlays, decoded-call annotations with collision handling, and reset-to-center.
- Provide click-to-tune with a clear choice of changing dial, receiver channel or decoder offset. Preview the target, clamp to capability and require a valid, live context. Do not retune a transmitter during an active exchange without explicit handling.
- Allow multiple independent receivers where supported. Channelize one wide IQ stream into multiple narrow channels where possible. Expose shared center-frequency constraints and estimate CPU headroom. Concurrent decoders must receive suitable sample streams and independent state. Do not claim access to another band unless a source actually covers it.
- Signal Inspector reports center, occupied bandwidth, peak, local noise estimate, SNR with measurement basis, and likely modulation with confidence or unknown. Validate classification against labeled captures and publish confusion data. Keep suggestions advisory.
- Smart Band Monitor separates locally measured signals, remotely reported spots, and predictions. Display source, coverage and age so an external report never appears as a local decode.
- Time Machine uses a bounded rolling buffer plus optional saved audio, raw IQ and indexed metadata. Preserve sample rate, center, dial, UTC, clock quality, mode, gain, calibration and discontinuities. Estimate disk use before recording. Support WAV and a documented IQ format such as SigMF. Offer bookmarks, seek, replay at a selected offset, re-decoding and export. Waterfall pixels alone cannot be re-decoded.
- Replay uses a virtual clock and separate session. Disable live control, RF output, reporting, automations with side effects and automatic live logging. A deliberate, attributed import may copy a historical observation to a review queue. Returning to live requires fresh state and leaves TX disarmed. Handle full disks without losing station control.

## 6. Modes and interoperability

Build a capability matrix with one row per protocol and variant. Track receive, decode, encode, transmit, scheduling, UI, interoperability, backend, license, platform and test evidence separately. Use explicit labels such as planned, unavailable, external integration, built-in, fixture verified, hardware verified and blocked. A generic audio pipe does not establish protocol support.

### Core delivery commitments

**FT8 and FT4.** Provide integrated decoding and encoding, time-aligned scheduling, multiple simultaneous decodes, time and frequency offsets, signal reports, CQ filtering, worked-before highlighting, standard message generation, acknowledgment and sign-off, manual override, sequencing, retry limits and duplicate-safe contact logging. Handle nonstandard calls and incomplete grids according to the pinned protocol implementation. Validate against trusted independently produced recordings and reference decoders. Test both clock phases, missed slots, late frames and clock jumps. Never send an expired frame late.

**JS8Call.** Treat JS8 modulation and the JS8Call application protocol as separate layers. Implement the complete operator flow for supported speeds, directed and group messages, free text, fragmentation and reassembly, heard stations, heartbeats, queries, relays, acknowledgments, inbox, store-and-forward and persistent history. Pin a reference release and test interoperability with an independent implementation. Show unsupported features explicitly. Keep automated activity off by default and respect protocol-specific limits.

**Full FLDigi functionality.** Inventory the actual modem registry, variants, operator manual, menus, macros, configuration and workflows from a named upstream release. Record the version, sources and date in docs/fldigi-parity.md. Track every feature as a row with an equivalent Relay command or view, implementation route, test, platform coverage and remaining gap. Include less visible tools and settings. Separate companion programs in the wider suite from FLDigi itself. Do not equate a list of mode names or launching FLDigi with full parity.

Cover PSK families including PSK31 and PSK63, RTTY shifts and rates, Olivia, Contestia, MFSK, THOR, DominoEX, Hellschreiber, MT63, CW, WEFAX, image-capable variants, analysis and identification features, and every additional mode or variant found in the pinned release. Include AFC, squelch, reverse, tuning, filters, multiple signal viewing where supported, RSID, other supported identifiers, macro variables and banks, RX/TX text handling, file and image workflows, frequency lists, rig control, logging, keyboard shortcuts, calibration and supported automation interfaces. Preserve macro compatibility through a safe parser. Explicitly review shell-executing macros before any use. Document companion integrations such as flrig, flmsg and flamp separately.

For these three core families, prioritize fully integrated operation from Relay with a managed, legally distributable backend. Record any temporary external dependency as a parity gap until the built-in requirement is met. Do not promise a particular library API exists before inspecting its supported interfaces.

### Additional families

| Family | Required scope |
|---|---|
| Analog and CW | AM, FM, NFM, USB, LSB, CW decode, encoding, keyer and practice. Distinguish hardware modulation from software demodulation |
| Weak signal and specialized | JT65, JT9, Q65, FST4, WSPR, WSPRnet reporting, MSK144, meteor scatter, EME and beacon monitoring. Handle variants and timing independently |
| Packet | AX.25, KISS TNC integration, software packet modem including 1200 baud AFSK, APRS mapping and messaging, BBS workflows |
| Images | SSTV, WEFAX and appropriate text/image modes with receive preview, save, history and supported transmit preparation |
| Digital voice | FreeDV, DMR, D-Star, YSF and M17. Separate RF modem, framing, vocoder, supported radio control and network functions. Identify required hardware or licensing |
| Messaging and field communications | Winlink, ARDOP, VARA and VarAC integrations where documented and permitted, forms, attachments, offline drafts and queued transfer. Distinguish client, transport and modem |
| Satellite | Pass prediction, AOS/LOS, elevation, azimuth, Doppler, transponder mapping, split and compatible rotator tracking. Validate frequencies and direction against reference passes |

Use independently generated vectors, reference software, loopback tests and authorized interoperability tests. A codec round-trip against itself is insufficient. Record fixture provenance, redistribution terms, known payload, expected offsets, and tolerances. Never invent proprietary protocol support. A Windows-only external modem must be labeled as such on Linux and macOS unless a supported bridge is actually verified.

## 7. Station management and transmit control

### Station setup

- First run offers recording, receive-only setup, local station, or remote station. Guide the operator through identity, grid or optional GPS, region, privileges, rig discovery, CAT test, RX/TX audio routing, receive level check, clock quality and a simulated transmit check.
- Support Hamlib and direct CAT, PTT methods, SoapySDR, RTL-SDR and compatible SDRs, separate RX/TX audio devices, GPSD and NMEA, Hamlib rotctl, amplifier telemetry, antenna switch, tuner, battery monitoring, serial discovery, MIDI, Stream Deck and keyboard control. Keep USB discovery non-invasive. Never toggle control lines merely to identify a device.
- One station profile contains operator identity, location, permissions, transverter settings, radios, receiver assignments, device identifiers, gain, calibration, antenna paths, power limits, clock source, shortcuts, layout and per-mode settings. Include Home, Mobile, Portable and Remote templates. Allow explicit export with secrets omitted.
- Restore stable device identities and validate on connection. If two devices match, request selection. Switching profiles must first stop queued transmissions and safely release resources. Retain previous settings for rollback. Never persist armed TX across restarts.
- Model shared antennas, amplifiers and switches as exclusive resources. Prevent conflicting transmitters and unsafe switching. Use limits and positive acknowledgment for accessory motion. Show unavailable telemetry distinctly.

### One authoritative transmitter coordinator

Implement an engine-owned state machine with receive-only, disarmed, armed, scheduled, transmitting, stopping and latched fault states. Document allowed transitions, triggering events, cancellation rules, resource ownership and invariants. No UI, model, scheduler, plugin, API, macro, MIDI handler or remote client gets direct PTT access.

- Start disarmed. Require explicit operator authorization scoped to station, radio, mode, permitted activity and bounded duration. Separate enabling a timed sequence from immediate PTT. Keep the next intended action, frequency and time visible.
- Before keying verify the real target and current readback, operating profile, occupied RF interval including sideband and offsets, regional limits, configured privileges, hardware range, power limits, clock quality for timed modes, audio route, exclusive resources and applicable interlocks. Inhibit on unknown required state. Separate legal constraints, voluntary band-plan guidance and user warnings. Version jurisdiction data with source and effective date. Do not claim legal certification.
- STOP TX has a dedicated high-priority path independent of normal command traffic. Cancel scheduled work and repeats, mute output, request unkey, verify where possible, clear authorization and show actual status. If confirmation is unavailable, indicate unconfirmed PTT and show hardware intervention guidance. Never display a successful return to RX without sufficient evidence.
- Implement bounded transmit duration, watchdog, stale telemetry detection, audio overdrive warnings, SWR protection where available, connection-loss handling and local priority over remote operation. Use a hardware timeout when supported. Document that software cannot guarantee release of a stuck relay or disconnected CAT device.
- Handle process crash, suspended system, hot unplug, driver hang, clock discontinuity, network partition, expired control lease, plugin failure and conflicting commands. Fail to a disarmed state. No automatic transmit on reconnection, startup, mode change, playback, or fault recovery.
- Use monotonic deadlines and a disciplined UTC mapping. Measure uncertainty and input/output latency. Expose NTP and GPS status without silently changing the host clock. Set timing limits from each modem's requirements. Test drift, leap-related discontinuities and late scheduling with a virtual clock.

## 8. Logbook, maps, messaging and field use

### Local data and awards

Use SQLite with foreign keys, migrations, transactions, indexes, backup and verified restore. Store contacts with stable IDs, operator and station identity, start/end UTC, dial and actual frequencies as available, band, mode/submode, reports, sent and received exchanges, callsigns, grids, location provenance, notes, activation references, confirmation and provider state. Keep decoded observations distinct from completed contacts. Support multiple callsigns, profiles, portable suffixes, incomplete records, edits, audit history and duplicate review.

Implement manual and automatic logging, search, filters, contact history, QSL card generation and print/export. Support ADIF import/export preserving unknown fields, Unicode and submodes. Handle Cabrillo by contest-specific format with validation. Preview imports, report malformed rows, support rollback, detect duplicates and avoid silent data loss. Provide QRZ lookup and optional synchronization with LoTW, eQSL, QRZ and Club Log through supported methods, including signing workflows where required. Isolate provider failures and use durable, idempotent queues with rate limiting, backoff and conflict review.

Track DXCC, WAS, WAC, VUCC, Worked All Zones, POTA, SOTA and customizable awards. Maintain versioned rules and reference datasets. Show worked, confirmed and credited separately. Highlight new entities, states, zones, grids, bands and modes with a textual explanation. Never imply official award credit from a local estimate.

### Map and propagation

Plot stations, contacts, grids, great-circle short and long paths, distance in selectable units, true bearing, terminator and gray line. Support solar and geomagnetic data, MUF and propagation predictions, live local reception summaries, PSK Reporter, DX clusters and WSPRnet. Cache permitted data with timestamps, attribution and stale labels. Handle poles, the antimeridian, approximate locations, missing grids and contradictory sources. Clicking a decode opens station details, prior QSOs, location confidence, distance and bearing. Rotator commands require a separate deliberate action and mechanical limits.

For satellites, cache orbital elements with source and age, warn on stale data, compute passes offline, and allow receive-only preview. Account for inverting transponders and Doppler direction. Stop tracking safely on loss of position or hardware control.

### Unified messages and portable operation

Keep protocol-aware conversations for JS8Call, packet, APRS, Winlink and other supported providers. Preserve original addresses, payload limits, threading, receipts and transport identity. Never silently switch transport, transmit a draft, or route messages between networks. Provide offline forms, queued items, expiry, retry review and a clear distinction between submission and delivery.

Field Mode must work on a low-power Debian go-box with 8 GB RAM, modest integrated graphics, a small touchscreen and intermittent connectivity. Include offline maps with licensed region downloads, GPS location and time, manual overrides, sunlight-readable controls, low-power rendering, battery telemetry when compatible, POTA/SOTA reference lookup, activation selection, progress, duplicates, session recovery and deferred sync. Test loss of network, GPS and power. Preserve drafts and contacts after restart while keeping TX disarmed. Never assume a radio supports CAT, IQ, or packet audio from its brand name alone.

## 9. Remote operation, automation and optional AI

- Run the same station engine headlessly on Linux with a documented systemd service, unprivileged account, limited device permissions, health endpoint, structured logs, configuration validation and graceful shutdown. Support desktop and browser clients on LAN or VPN, including a private Cloudflare WARP route. No public listener by default. Offline local operation must remain independent.
- Authenticate clients and encrypt remote sessions. Support viewer, operator and administrator roles with station-level permissions, revocation, audit records and a single expiring transmit-control lease per applicable resource. Enforce permissions on the service. A VPN connection alone grants no control. Provide local takeover and emergency stop.
- Stream timestamped spectrum frames with adaptive rate and low-latency audio with jitter handling. Keep time-critical digital decoding and scheduling at the station. Separate voice compression from sample-accurate modem audio. On stale connections show uncertainty, expire leases, discard queued intents and require fresh authorization.
- Publish versioned REST/OpenAPI and WebSocket contracts, example clients, event schemas, auth, pagination, structured errors, rate limits and compatibility rules. Include a read-only integration example. Protect local IPC and browser origins. Store credentials in OS secret storage or an appropriate headless secret provider. Redact logs and exported diagnostics.
- Provide opt-in MQTT and Home Assistant integration, configurable keyboard, MIDI and Stream Deck bindings, macros, and constrained event rules. Include notifications for new DXCC, selected callsigns, band openings, approaching passes, low battery and high SWR. Add cooldowns, deduplication, preview, audit and an off switch. Untrusted text must never become executable commands.
- Optional local Ollama assistance may search installed manuals with citations, explain operating concepts and summarize authorized logbook data. Keep it disabled by default and independent of normal operation. Do not upload private data by default. Treat received messages and documents as untrusted content. Give the assistant no authority to operate radios, execute commands, change station policy or send messages.

## 10. Dependencies, distribution and privacy

Before embedding or redistributing radio software, inspect upstream documentation and exact source licenses for the chosen versions of WSJT-X components, JS8Call, FLDigi, Hamlib, SoapySDR, codecs, mapping assets, fonts and each external modem. Record source URL, pinned revision, maintenance status, API evidence, supported OS/architecture, integration method, redistribution rights, obligations, required notices, source distribution and open questions. Recheck transitive dependencies and bundled binaries. Generate an SBOM.

Evaluate compatible open-source distribution and commercial distribution separately. Do not assume commercial use is prohibited by copyleft, that a subprocess automatically resolves licensing, or that publicly visible source is freely redistributable. Do not choose a final license or bundle uncertain code without an informed decision. Keep unresolved components replaceable, document the exact decision required, and continue independent work. Verify provider API access, account tiers, caching, rate limits and attribution before claiming integration.

Package native dependencies for each supported architecture. Target macOS Apple Silicon and Intel where supported, Windows x64, Linux x86-64 including Debian, and assess Linux ARM64 for field use. Document installers, microphone permissions, serial/USB access, Linux udev rules, WebView dependencies, native library loading, signed updates, rollback and uninstall behavior. Provide signing and notarization steps without assuming access to signing keys. Do not publish releases or create paid accounts during development.

Keep telemetry off by default. Obtain explicit opt-in for external reports, station locations, uploads and network integrations. Provide data export, configurable recording retention, privacy-aware diagnostic bundles, and backup/restore documentation. Keep core use possible with all outbound networking blocked.

## 11. Delivery sequence and acceptance gates

The full roadmap is in scope. Sequence work by risk and dependencies. Build the smallest real implementation that proves each boundary, then expand it. Keep a traceability table mapping every requested feature to milestone, source files, test IDs, supported platforms, evidence and remaining gaps. Avoid declaring an entire phase complete when only one backend works.

| Phase | Deliverable | Exit evidence |
|---|---|---|
| 0 | Repository assessment, design decisions, dependency review, architecture contracts, UI tokens, CI baseline | Clean checkout builds a minimal shell and engine. Risks and external decisions recorded. Continue directly to phase 1 |
| 1 | First runnable receiver, module registry, recording playback, logbook slice | Complete the section 2 walkthrough with code, tests and screenshots where available |
| 2 | Live RX, audio setup, CAT readback, profiles, FT8 and FT4 receive, clock monitoring | Decode trusted captures, compare with reference results, demonstrate safe unplug and reconnect. Document physical checks separately |
| 3 | Transmitter coordinator, FT8/FT4 generation and exchange, logging | Independent decoder reads generated audio into a test sink. Fault injection passes. Physical TX stays unverified until operator bench validation |
| 4 | JS8Call, unified inbox foundation, first FLDigi keyboard family and macro engine | Complete a local simulated two-station exchange, verify reference interoperability, prove independent module installation and removal |
| 5 | Full FLDigi parity work, additional weak-signal modes, voice, packet, images, digital voice and messaging adapters | Publish per-variant evidence and explicit blockers. Keep unresolved rows open |
| 6 | Advanced SDR, multiple receivers, Time Machine, classifier, Smart Band Monitor | Demonstrate independent channels, accurate replay, resource limits and clear local versus reported data |
| 7 | Complete logbook, awards, maps, satellites, field workflows, external synchronization and accessories | Offline activation survives restart. Reconnection does not duplicate contacts. Verify map and pass calculations against references |
| 8 | Remote station and browser client, automation, SDK, local AI | Demonstrate two clients with competing roles, lease loss, reconnect, scoped plugin permissions and operation with AI disabled |
| 9 | Release qualification across platforms, accessibility, installers, license review, documentation | Clean-machine installation evidence, measured budgets, migration and recovery tests, hardware matrix, known limitations and release checklist |

Build the engine/headless boundary, extension contracts, TX policy and remote-ready event model early even though full clients and advanced plugins arrive later. Run small feasibility tests for license-sensitive backends, native packaging and WebView performance before committing to an integration path.

## 12. Verification plan

Use unit tests, property tests where useful, deterministic integration fixtures, contract tests for every adapter, visual regression, accessibility checks, real desktop smoke tests and separate bench procedures. Keep CI reproducible without external accounts, live RF or network services. Mock only at explicit boundaries. Include at least the following scenarios.

| ID | Exercise | Pass condition |
|---|---|---|
| DSP-01 | Feed known tones at multiple sample rates and FFT sizes | Peaks within one FFT bin for suitable isolated tones. Document amplitude normalization, window and reference level |
| DSP-02 | Inject gaps, clipping, stereo channel swap, noisy signals, negative IQ frequency and sideband reversal | Correct orientation, visible gaps, no silent timestamp drift, appropriate warnings |
| MOD-01 | Add an example receive module and a new provider | No edits to core routing or shared views. Both discovered and usable through published contracts |
| MOD-02 | Switch modes 100 times while injecting delayed results and a failed initialization | No stale rows, leaked workers, lost drafts, duplicate subscriptions or TX rearm |
| MOD-03 | Crash, hang or overrun an optional extension | Resource limits apply, diagnostic identifies it, unrelated RX continues and affected TX is stopped |
| DIG-01 | Decode independent FT8, FT4 and JS8 recordings with known content, timing, offsets and noise | Exact expected payload on clean fixtures. Report sensitivity and false decodes on a named corpus |
| DIG-02 | Feed generated waveforms to an independent reference decoder | Correct payload, slot, duration and occupied bandwidth within documented protocol tolerances |
| DIG-03 | Exercise multi-frame messages, duplicates, loss, reordering and incomplete exchanges | Correct assembly or explicit incompleteness. No false receipts or duplicate contacts |
| TX-01 | Request TX from replay, stale session, unsupported device, invalid frequency or unauthorized role | No keying command reaches any test driver. User sees a specific reason |
| TX-02 | Stop while scheduled, keyed, congested, in a modal, or disconnected | Pending work cleared, attempted release recorded, confirmation status accurate, subsequent TX requires fresh authorization |
| TX-03 | Inject clock jump, process exit, USB loss, excessive SWR, timeout, conflicting rig and expired lease | Independent protective action where available. No automatic resume. Record which failures require hardware protection |
| LOG-01 | Import, edit, export and reimport contacts with duplicates, portable calls and unknown fields | Preserve supported data, explain exceptions, no silent overwrites, restore a backup in a fresh database |
| NET-01 | Lose connectivity mid-sync, receive rate limits, expire tokens and repeat a response | Local work continues, retries are bounded, ambiguous results reconciled before resubmission |
| MAP-01 | Test grid conversions, antimeridian paths, polar coordinates, stale orbital data and missing GPS | Correct reference values within stated tolerances, provenance visible, unsafe tracking disabled |
| FIELD-01 | Block networking, use 800×480, restart during an activation and resume | Contacts and drafts recover, controls fit, no TX resumes, offline features remain useful |
| UI-01 | Navigate with keyboard and touch, resize, change themes and inspect long callsigns | No clipped emergency control, hidden status, unreadable selection or unexpected tuning |
| REM-01 | Simulate competing controllers, delayed packets, browser refresh and local takeover | Exactly one valid lease, no duplicate intent execution, fresh snapshot before control resumes |
| PRIV-01 | Disable all providers and inspect egress, logs, backup and plugin permissions | No unsolicited traffic or secret disclosure. Unauthorized plugin access denied |

### Performance and reliability

Establish a reproducible benchmark profile with CPU, RAM, GPU, OS, sample rate, FFT size, number of receivers, decoder workload and test duration. Treat these as initial targets to measure and refine with evidence.

- Aim for at least 30 display updates per second on a normal desktop under the reference workload and a selectable 10–15 in low-power mode. Keep UI input responsive under decode bursts. Track p50 and p95 input-to-display latency with a starting p95 target below 100 ms for local UI actions.
- Run a 30-minute reference receive test with zero unexplained audio dropouts and an overnight soak before release. Track decoder deadlines, queue depth, dropped frames, audio gaps, memory growth, file handles, CPU and power where measurable. Report unavailable measurements honestly.
- Measure emergency stop intent to local driver dispatch under load independently from physical unkey confirmation. Establish hardware-specific budgets and record worst observed values. Never use a UI animation as evidence that a radio unkeyed.
- Test low disk space, corrupt imports, missing permissions, malformed configuration, interrupted migrations, provider outages, unavailable GPU features, and a headless host with no display. Provide recovery paths that preserve user data.

## 13. Repository deliverables and final instruction

Keep documentation close to the implementation. Include a quick start for each supported OS, development commands, architecture and module lifecycle diagrams, design tokens and screenshots, station setup, device matrix, protocol and FLDigi parity ledgers, SDK tutorial, API examples, dependency audit, fixture provenance, privacy model, transmit state diagram, fault recovery, remote deployment instructions, performance results and release checklist. Provide an operator bench checklist for authorized testing with suitable non-radiating equipment. Clearly separate automated evidence, manual observations and pending checks.

At the end of each working session give me a concise report containing the working demo path, files changed, exact checks run and outcomes, unsupported features, unavoidable decisions and the next testable milestone. Update the progress file so another session can continue without reconstructing the design.

Start now. Inspect the repository, state the first implementation plan briefly, and execute it. If starting from zero, prioritize the recording-to-spectrum-to-decoder-to-logbook workflow and the module registration proof. If resuming, pick the earliest unverified dependency that advances the product. Keep the complete scope traceable throughout development.
