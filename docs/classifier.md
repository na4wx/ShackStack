# Signal classifier

The signal inspector names the likely modulation near the selected tone. It is advisory: nothing in the
station acts on it, and it says "unknown" when no rule fits.

**It has been validated only on synthetic signals made by this program.** No off-air recording and no other
program's transmitter has been tried. Fading, multipath, neighbouring signals, receiver filters, AGC and
other stations' keying are all untested, and each can be expected to make results worse.

## What it claims to separate

| Answer | What it looks for | Also answered for |
|---|---|---|
| steady carrier or very narrow FSK | width under about 20 Hz, level steady | WSPR, JT9, JT4A, FST4/FST4W 60-300 s, Q65-300A |
| on-off keying (CW) | level falls away, one frequency, nothing else nearby | slow Hellschreiber, SCAMP OOK |
| phase keying, 31 baud | a 31.25 baud beat in the level, steady frequency | QPSK31 |
| phase keying, 63 baud | the same at 62.5 baud | QPSK63, PSK63F |
| phase keying, 125 baud | the same at 125 baud | QPSK125, PSK125R, 8PSK125 |
| two-tone FSK (RTTY) | two frequencies 150 Hz or more apart, steady level | SITOR-B, NAVTEX |
| FT8 or JS8 Normal | about 50 Hz wide, steady level, 6.25 baud tone changes | |
| FT4 | about 83 Hz wide, steady level, 20.8 baud tone changes | |

FT8 and JS8 Normal have the same waveform and cannot be told apart this way. Everything else (SSB, AM, FM,
packet, MFSK, Olivia, SSTV, digital voice and so on) is not a class; the right answer for it is "unknown".
RTTY with 425 or 850 Hz shift is not claimed. The classifier listens to the last 6 s (at least 4 s), needs
the selected tone within about 100 Hz of the signal, and is worked out once a second. Audio faster than
12 kHz is brought down to 12 kHz first.

The percentage shown with an answer says how well the measurements fit the rules. It is not a probability;
the table below shows how often answers at each level were right in this test.

## How it was tested

`modules/builtins/tests/classifier.rs` generates audio from every built-in mode that can produce it, adds
white noise at -5, 0, 5, 10, 20 and 30 dB SNR in 2500 Hz, places the signal at a random audio frequency
(700-1450 Hz), selects a tone up to 20 Hz away from it, and cuts a random 6 s window. Modes with a claimed
class are heard 60 times each (five messages), others 12 times. The rules in `classify.rs` were adjusted by
hand while looking at seed set 0; the tables are from seed set 7000, which was not used to choose them. The
signals are still the same generators, so this shows that the rules are not fitted to particular noise or
messages, and nothing about real signals.

Reproduce with:

    cargo test -p shackstack-builtins --release --test classifier confusion -- --ignored --nocapture

## Reading the results

- Windows of a claimed class named correctly: 21% at -5 dB, 38% at 0 dB, 85% at 5 dB, 94-96% at 10 dB and
  above. The rest are mostly "unknown"; under 1% were given another class's name.
- NAVTEX was often called a steady carrier in windows that held only a steady tone from its generator.
- "Anything else" is wrongly named in a few percent of windows, mostly wide MFSK modes (JT65, SSTV, FSQ)
  taken for two-tone FSK, and very narrow or slow modes taken for a carrier or FT8.
- "Not generated" lists modes with nothing to send here: receive-only, live voice, longer than the limit, or
  a tone range that excludes the frequencies used. They are untested as confusers.

## Results (seed set 7000)

### Confusion matrix (all SNRs)

| sent \ answered | steady carrier or very narrow FSK | on-off keying (CW) | phase keying, 31 baud (PSK31) | phase keying, 63 baud (PSK63) | phase keying, 125 baud (PSK125) | two-tone FSK (RTTY) | FT8 or JS8 Normal | FT4 | unknown | total |
|---|---|---|---|---|---|---|---|---|---|---|
| steady carrier or very narrow FSK | 525 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 75 | 600 |
| on-off keying (CW) | 0 | 133 | 0 | 0 | 0 | 0 | 0 | 0 | 47 | 180 |
| phase keying, 31 baud (PSK31) | 0 | 0 | 89 | 0 | 0 | 0 | 0 | 0 | 31 | 120 |
| phase keying, 63 baud (PSK63) | 0 | 0 | 0 | 120 | 0 | 0 | 0 | 0 | 60 | 180 |
| phase keying, 125 baud (PSK125) | 0 | 0 | 0 | 0 | 227 | 0 | 0 | 0 | 133 | 360 |
| two-tone FSK (RTTY) | 10 | 0 | 0 | 0 | 0 | 169 | 0 | 0 | 121 | 300 |
| FT8 or JS8 Normal | 0 | 0 | 0 | 0 | 0 | 0 | 70 | 0 | 50 | 120 |
| FT4 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 40 | 20 | 60 |
| anything else | 17 | 0 | 0 | 1 | 0 | 29 | 9 | 3 | 2161 | 2220 |

### By SNR in 2500 Hz

| SNR dB | claimed: right | unknown | wrong | other: unknown | wrongly named |
|---|---|---|---|---|---|
| -5 | 66 | 252 | 2 | 367 | 3 |
| 0 | 123 | 194 | 3 | 362 | 8 |
| 5 | 272 | 48 | 0 | 361 | 9 |
| 10 | 302 | 17 | 1 | 359 | 11 |
| 20 | 306 | 11 | 3 | 359 | 11 |
| 30 | 304 | 15 | 1 | 353 | 17 |

### Answers by stated confidence

| confidence | right | answers |
|---|---|---|
| 0.40-0.59 | 4 | 11 |
| 0.60-0.84 | 157 | 172 |
| 0.85-1.00 | 1212 | 1259 |

### Each claimed mode, and every other mode that was ever named

| sent | ought to be | answers |
|---|---|---|
| unmodulated tone | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| cw | on-off keying (CW) | unknown 10, on-off keying (CW) 50 |
| ft8 | FT8 or JS8 Normal | unknown 19, FT8 or JS8 Normal 41 |
| ft4 | FT4 | unknown 20, FT4 40 |
| wspr | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| jt65a | unknown | unknown 11, two-tone FSK (RTTY) 1 |
| jt65b | unknown | unknown 9, two-tone FSK (RTTY) 3 |
| jt65c | unknown | unknown 9, two-tone FSK (RTTY) 3 |
| jt9 | steady carrier or very narrow FSK | unknown 17, steady carrier or very narrow FSK 43 |
| jt4a | steady carrier or very narrow FSK | unknown 32, steady carrier or very narrow FSK 28 |
| jt4c | unknown | unknown 11, FT8 or JS8 Normal 1 |
| q65-30b | unknown | unknown 11, two-tone FSK (RTTY) 1 |
| q65-60a | unknown | unknown 11, FT8 or JS8 Normal 1 |
| q65-60b | unknown | unknown 5, two-tone FSK (RTTY) 7 |
| q65-60c | unknown | unknown 10, two-tone FSK (RTTY) 2 |
| q65-120a | unknown | unknown 11, steady carrier or very narrow FSK 1 |
| q65-120b | unknown | unknown 9, FT8 or JS8 Normal 1, FT4 2 |
| q65-120c | unknown | unknown 10, steady carrier or very narrow FSK 1, two-tone FSK (RTTY) 1 |
| q65-120d | unknown | unknown 11, two-tone FSK (RTTY) 1 |
| q65-120e | unknown | unknown 10, steady carrier or very narrow FSK 2 |
| q65-300a | steady carrier or very narrow FSK | unknown 16, steady carrier or very narrow FSK 44 |
| q65-300b | unknown | unknown 7, steady carrier or very narrow FSK 4, FT8 or JS8 Normal 1 |
| q65-300c | unknown | unknown 9, steady carrier or very narrow FSK 2, FT8 or JS8 Normal 1 |
| q65-300d | unknown | unknown 9, steady carrier or very narrow FSK 3 |
| q65-300e | unknown | unknown 7, steady carrier or very narrow FSK 3, two-tone FSK (RTTY) 2 |
| fst4-60 | steady carrier or very narrow FSK | unknown 10, steady carrier or very narrow FSK 50 |
| fst4-120 | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| fst4-300 | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| fst4w-120 | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| fst4w-300 | steady carrier or very narrow FSK | steady carrier or very narrow FSK 60 |
| js8-normal | FT8 or JS8 Normal | unknown 31, FT8 or JS8 Normal 29 |
| js8-fast | unknown | unknown 11, FT4 1 |
| js8-slow | unknown | unknown 11, steady carrier or very narrow FSK 1 |
| psk31 | phase keying, 31 baud (PSK31) | unknown 20, phase keying, 31 baud (PSK31) 40 |
| psk63 | phase keying, 63 baud (PSK63) | unknown 20, phase keying, 63 baud (PSK63) 40 |
| psk125 | phase keying, 125 baud (PSK125) | unknown 20, phase keying, 125 baud (PSK125) 40 |
| rtty45 | two-tone FSK (RTTY) | unknown 17, two-tone FSK (RTTY) 43 |
| rtty50 | two-tone FSK (RTTY) | unknown 20, two-tone FSK (RTTY) 40 |
| rtty75 | two-tone FSK (RTTY) | unknown 20, two-tone FSK (RTTY) 40 |
| mfsk64l | unknown | unknown 10, two-tone FSK (RTTY) 2 |
| thor-micro | unknown | unknown 9, FT8 or JS8 Normal 3 |
| throb1 | unknown | unknown 11, phase keying, 63 baud (PSK63) 1 |
| qpsk31 | phase keying, 31 baud (PSK31) | unknown 11, phase keying, 31 baud (PSK31) 49 |
| qpsk63 | phase keying, 63 baud (PSK63) | unknown 20, phase keying, 63 baud (PSK63) 40 |
| qpsk125 | phase keying, 125 baud (PSK125) | unknown 20, phase keying, 125 baud (PSK125) 40 |
| psk63f | phase keying, 63 baud (PSK63) | unknown 20, phase keying, 63 baud (PSK63) 40 |
| psk125r | phase keying, 125 baud (PSK125) | unknown 29, phase keying, 125 baud (PSK125) 31 |
| 8psk125 | phase keying, 125 baud (PSK125) | unknown 23, phase keying, 125 baud (PSK125) 37 |
| 8psk125fl | phase keying, 125 baud (PSK125) | unknown 21, phase keying, 125 baud (PSK125) 39 |
| 8psk125f | phase keying, 125 baud (PSK125) | unknown 20, phase keying, 125 baud (PSK125) 40 |
| scamp-ook-slow | on-off keying (CW) | unknown 10, on-off keying (CW) 50 |
| scamp-fsk-veryslow | unknown | unknown 11, FT8 or JS8 Normal 1 |
| slowhell | on-off keying (CW) | unknown 27, on-off keying (CW) 33 |
| fsq | unknown | unknown 10, two-tone FSK (RTTY) 2 |
| navtex | two-tone FSK (RTTY) | unknown 34, steady carrier or very narrow FSK 10, two-tone FSK (RTTY) 16 |
| sitorb | two-tone FSK (RTTY) | unknown 30, two-tone FSK (RTTY) 30 |
| sstv-robot-36 | unknown | unknown 10, two-tone FSK (RTTY) 2 |
| sstv-pd90 | unknown | unknown 11, two-tone FSK (RTTY) 1 |
| sstv-pd240 | unknown | unknown 11, two-tone FSK (RTTY) 1 |

Kinds tried: 217. Not generated: shackstack.analysis.signal-inspector, fst4-900, fst4-1800, fst4w-900, fst4w-1800, olivia-32-2000, contestia-16-2000, contestia-32-2000, psk-7xpsk250r, psk-20xpsk63r, psk-32xpsk63r, psk-12xpsk125r, psk-4xpsk500r, psk-4xpsk500, psk-2xpsk1000, psk-2xpsk1000r, psk-6xpsk250, psk-12xpsk125, hellx9, rsid, wwv, freq-analysis, fmt, usb, lsb, am, fm, sstv-auto, freedv-700d-usb, freedv-700d-lsb, freedv-700e-usb, freedv-700e-lsb, freedv-1600-usb, freedv-1600-lsb, freedv-700c-usb, freedv-700c-lsb, m17
