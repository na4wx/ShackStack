# ADRL (Adaptive Digital Radio Line): design

A group chat on the air. One station acts as host, others join it, and they send text, bulletins, text files,
pictures and other files to the group or to one station. Everything sent is described in
[adrl-spec.md](adrl-spec.md).

**Status, 2026-12-24:** built as the *ADRL* mode and tested only against simulated stations and
simulated radio paths. It has never transmitted on a real radio.

## What the operator decided

- HF first, then VHF and UHF with the same network and screens; simplex and repeaters.
- It works through the radio's USB audio and control. No special hardware.
- Top speed matters more than getting through in poor conditions.
- Everything is public. A "direct" message is only shown to its addressee; anyone can read it.
- The software listens, asks for a host, and becomes the host if there is none. Another station takes over
  when the host disappears without a word.
- The host sends a heartbeat once a minute, at most 5 seconds long.
- A newcomer that cannot hear the host joins through a member who can hear both.
- Stations talk directly when they can; otherwise the message is passed on.
- Members ask to send and the host grants turns.
- Speed and audio tones adjust themselves, with no settings.

## Choices made while building it

| Question | Choice | Why |
|---|---|---|
| Name | ADRL, Adaptive Digital Radio Line | Speed and tones adjust themselves; the operator's choice |
| Modem | Own OFDM modem in Rust | No existing open modem was both fast and usable over USB audio |
| Stations per net | 16 | Their callsigns fit the 5-second heartbeat |
| Largest message | 32 KB | About 2 minutes at 2.4 kbit/s; longer would tie up the channel |
| Pictures | Reduced to 640 pixels and 16 KB JPEG | About a minute on a fair HF path |
| Delivery marks | Only for messages to one station | Sixteen marks per group message would use more air than the message |
| Lost pieces of a group message | Stations ask for them; one question serves everyone missing the same | Costs nothing when all goes well |
| Error correction | A low-density parity-check code for data, built by a recipe in the specification | About 2 dB better than the first version: one speed step faster on the same path |
| Short texts | Sent without asking for a turn | Asking takes as long as the text |
| Starting speed | What the other end says it can copy | The two directions of a path differ |
| History | The last 1,000 messages and files are kept in the station's database | They used to vanish with the mode |
| Turn length | 20 s on HF, 30 s on FM | Short texts get in between pieces of a long file |
| Unattended use | Only where 47 CFR 97.221(b) allows | Elsewhere it switches off after 30 minutes without the operator |
| Airtime | At most half of any 5 minutes | Spares the transmitter |

## Using it

1. Connect the radio's control and audio. Set data USB (HF) or FM (VHF and UHF), flat audio, little or no
   ALC, and reduced power: the signal has sharp peaks.
2. Choose **ADRL**, listen to the radio, choose your license class, and switch the net on.
   **Listen only** follows a net and never transmits; it needs no license and no transmitter.
3. **STOP TX** ends everything at once. **Leave the net** says goodbye first.

Choosing ADRL on HF sets data USB and its usual frequency on that band. Above 50 MHz it keeps the channel you
are on and sets data FM. Unread messages show as a number beside **Operate** and in the status bar; everything
kept is under **Messages**, where it can be deleted.

*Frequency in use* means another signal is heard, and nothing is sent until it has been gone for 3 seconds. A
steady noise in the passband from your own surroundings does this too: move the dial a little.

A remote station also stops when the connecting computer lets go of transmit control or disappears.

## Speed, from simulation

Percentage of data blocks that arrived, narrow (HF) signal, signal-to-noise measured in 3 kHz. *Good* and
*poor* are two-path fading channels.

| Level | bit/s | Clean 10 / 20 dB | Good 10 / 20 dB | Poor 10 / 20 dB |
|---|---|---|---|---|
| 1 | 659 | 100 / 100 | 100 / 100 | 100 / 100 |
| 2 | 1,273 | 100 / 100 | 100 / 100 | 100 / 100 |
| 3 | 1,846 | 100 / 100 | 51 / 100 | 99 / 100 |
| 4 | 2,385 | 100 / 100 | 50 / 100 | 77 / 100 |
| 5 | 3,047 | 99 / 100 | 6 / 100 | 1 / 98 |
| 6 | 3,358 | 79 / 100 | 0 / 99 | 0 / 84 |
| 7 | 4,234 | 0 / 100 | 0 / 56 | 0 / 21 |
| 8 | 4,631 | 0 / 100 | 0 / 9 | 0 / 0 |

Expect about 1,200 to 3,000 bit/s on a typical HF path, and more only on strong, steady ones. A 4 KB picture,
through the whole station software with turns and delivery marks, took 9 to 18 seconds in simulation. The FM
tone set carries about half as much again, if the radio passes audio that wide; on the operator's FT-991A that
is not measured in data mode.

## US rules

Read from the Cornell LII copy of 47 CFR Part 97 on 2026-12-24; the footnotes to 97.303 were not read. The
operator is the control operator and is responsible (97.105). Other countries differ and are not supported.

| Rule | How it is met |
|---|---|
| Data only in data segments, by license class (97.301, 97.305) | Checked before every transmission against the radio's frequency |
| Widest data signal: 2.8 kHz below 50 MHz, 20 kHz on 6 m and 2 m, 100 kHz on 222 and 420 MHz (97.307(f)) | The occupied width is checked before every transmission, so FM is refused below 50 MHz, 10 m included |
| A publicly documented technique counts as a specified code (97.309(a)(4)) | The specification describes all of it, and must stay published |
| No encryption or obscured meaning (97.113(a)(4)) | None; compression and scrambling are published |
| Station identification (97.119) | Every transmission carries the callsign |
| Automatic control of this bandwidth only in certain segments (97.221(b)) | Elsewhere an operator must be present |
| No broadcasting; bulletins to amateurs allowed (97.111(b), 97.113(b)) | Messages go to amateurs on the net |
| Passing on others' messages (97.219) | Taken to cover relaying; each relay names author and relay |
| Repeaters (97.205) | Use one only with its owner's agreement |

Not checked by the software: the 200 W limit on 30 m and other power limits, band plans and courtesy, and
whether a frequency is already in use by others whose signals are too weak to hear. 60 m is left out.

## Still open

- On-air tests, by the operator, starting with two stations, low power and a clear frequency.
- Whether pictures count as data or image emission.
- A way to tell nets apart on neighbouring frequencies, and to share one with a hidden net.
- Lower sideband, and rules outside the United States.

## Related work

From memory; survey before claiming anything is new: D-RATS (chat and files, mainly D-STAR), VarAC (chat over
VARA), JS8Call (groups and relaying), FLAMP (broadcast file transfer), New Packet Radio, VARA and ARDOP (fast
HF modems).
