# Modes

The operator's goal (2026-12-13): every mode built in, as a complete operating solution.
Transmit to a radio stays locked until the bench check, whatever a mode can generate.

## Built (receive and transmit unless noted)
| Family | Modes | From |
|---|---|---|
| Weak signal | FT8, FT4 | ft8_lib |
| | WSPR, JT4 A-G, JT65 A/B/C, JT9, Q65 (15A-C, 30A-D, 60A-E, 120A-E, 300A-E), FST4 (15-1800 s), FST4W (120-1800 s), MSK144. FST4/FST4W 900 and 1800 s are receive only | WSJT-X |
| Messaging | JS8 Normal, Fast, Turbo, Slow, Ultra | JS8Call |
| Keyboard | PSK31/63/125/250/500, RTTY 45/50/75 | own |
| | MFSK, Olivia, Contestia, DominoEX, THOR, MT63, Throb, PSK1000, QPSK, PSK63F, PSK-R, 8PSK, multi-carrier PSK, OFDM-500F/750F (experimental), IFKP, FSQ, NAVTEX/SITOR-B | fldigi |
| | CW (receive only) | own |
| Pictures and fax | SSTV auto (receive), Martin M1/M2, Scottie S1/S2/DX, Robot 36/72, PD 50-290 | own |
| | Hellschreiber (7), WEFAX 576/288; pictures within MFSK16-128, THOR 16/44 and IFKP | fldigi |
| Packet | 1200 AFSK and APRS, 300 baud HF, 9600 G3RUH; ARDOP FEC | own, ardopcf |
| Voice | USB, LSB, AM, FM (the radio modulates) | own |
| Digital voice | FreeDV 700C/700D/700E/1600, M17 | codec2, libm17 |
| Analysis | Signal inspector, RSID identifier (receive only) | own, fldigi |

Guided exchanges (auto sequence): FT8, FT4, JT4, JT65, JT9, Q65, FST4, MSK144.

An IQ recording or an `rtl_tcp` server can feed any mode through a software USB, LSB, CW, AM or FM receiver.

ARDOP also has connected (ARQ) sessions, with Winlink over them. JS8 has an inbox, store-and-forward and
opt-in automatic replies. FT8 and FT4 sequence ARRL VHF grid contests.

Also: SCAMP (FSK, FSK slow, OOK slow, FSK very slow); WWV ticks, frequency analysis and frequency measurement
(receive only). FSQ directed commands and JS8 relaying are opt-in. The signal inspector names a likely
modulation (docs/classifier.md).

## Not built
- FT8 Fox/Hound and the other contest message forms.
- OFDM-3500, SCAMP OOK, SCAMP FSK fast, FreeDV 2020.

## Cannot be built in
- **VARA**: closed, proprietary software.
- **D-STAR, DMR, Yaesu Fusion (C4FM)** voice from a sound card: the AMBE vocoder is proprietary. A radio that
  has the mode works in it directly; the app can tune it.
- **PACTOR**: proprietary modem hardware.

## Licence
GPL-3.0-or-later, chosen by the operator 2026-12-13. Anyone given the app is entitled to its source.

## Proof
Only FT8 receive has been checked against independent recordings, and JS8's tones against vectors from
JS8Call's original encoder. Everything else has read its own or separately generated test signals. A mode
is not proven until it decodes a signal made by another program and another program decodes ours.
