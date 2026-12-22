# Credits

ShackStack's FT8/FT4 decoding is built on **ft8_lib** by Karlis Goba (MIT), with **KISS FFT** by Mark Borgerding
(BSD-3-Clause). The FT8 and FT4 protocols were designed by Steve Franke (K9AN), Bill Somerville (G4WJS) and
Joe Taylor (K1JT) and published in QEX (2020). No Hamlib code is used for them, and ShackStack does not depend on Hamlib.

The full list of other components is produced by `python3 tools/notices.py`.

## fldigi (GPL-3.0-or-later)
The MFSK, Olivia, Contestia, DominoEX, THOR, MT63, Throb, PSK1000, QPSK, 8PSK, PSK-R, multi-carrier PSK,
OFDM, SCAMP, Hellschreiber, IFKP, FSQ, NAVTEX/SITOR-B and weather fax modems and the RSID identifier are fldigi's
(https://sourceforge.net/projects/fldigi/), by Dave Freese W1HKJ and others, including code from gmfsk by
Tomi Manninen OH2BNS and the MFSK library by Pawel Jalocha SP9VRC; NAVTEX derives from JNX by Paul Lutus.
SCAMP's protocol is by Daniel Marks KW4TI (zlib-style licence, kept in the source). The WWV, frequency analysis
and frequency measurement modes and the FSQ directed commands are ports of fldigi's code, and THOR and FSQ
pictures are read with its mapping (commit in `modules/modes/fldigi/vendor/fldigi/VENDORED.md`).

ShackStack as a whole is distributed under the GNU General Public License, version 3 or later (`LICENSE`).
It comes with no warranty. Anyone given a copy is entitled to the corresponding source code.

## WSJT-X (GPL-3.0-or-later)
The JT4, JT65, JT9, Q65, FST4, FST4W, MSK144 and WSPR decoders and encoders are from WSJT-X
(https://wsjt.sourceforge.io/), by Joe Taylor K1JT, Steve Franke K9AN, Bill Somerville G4WJS and others.
The message forms and auto sequence for these modes follow WSJT-X's, as do the PSK Reporter datagram layout
and WSPRnet fields. The helper programs include the GNU Fortran runtime (GPL-3.0 with the GCC Runtime Library Exception).

## JS8Call (GPL-3.0-or-later)
The JS8 decoder, encoder and word dictionary are from JS8Call (https://github.com/js8call/js8call), by
Jordan Sherer KN4CRD and the JS8Call contributors; its message protocol is ported to Rust. The decoder
uses Eigen (https://eigen.tuxfamily.org, MPL-2.0).

## Digital voice
codec2 (LGPL-2.1), David Rowe and contributors: FreeDV modems and the Codec 2 vocoder
(https://github.com/drowe67/codec2, d582201), including the hts1a speech sample used in tests.
libm17 (GPL-2.0-or-later), Wojciech Kaczmarski SP5WWP and the M17 Project: M17 framing and coding
(https://github.com/M17-Project/libm17, c749bb4).

## ardopcf (MIT)
The ARDOP modem is ardopcf (https://github.com/pflarue/ardop), Copyright (c) 2014-2024 Rick Muething,
John Wiseman and Peter LaRue, with a Reed-Solomon coder by Simon Rockliff and the zf_log header by
wonder-mice.

## Voice to text
whisper.cpp and ggml (MIT), Georgi Gerganov and contributors (https://github.com/ggml-org/whisper.cpp,
c331e9c). The speech models are OpenAI's Whisper models (MIT), downloaded only if the operator asks.

## Other work followed or included
- SSTV is ShackStack's own code, from the timings in J. L. Barber N7CXI, "Proposal for an SSTV Mode
  Specification" (Dayton, 2000).
- Winlink secure login follows paclink-unix and wl2k-go; LZHUF follows LZHUF.C by Haruyasu Yoshizaki and
  Haruhiko Okumura.
- cty.dat country file by Jim Reisert, AD1C (https://www.country-files.com/), under the permission notice
  in `crates/services/vendor/cty/`.
- Map coastlines: Natural Earth (public domain).
- The S-meter and power-meter calibration points in `apps/desktop/src/calibration.ts` are Hamlib's, from
  `rigs/yaesu/ft991.h` at commit 928392489c260a795b812f3ffd9766cd3b06a2d5 (LGPL-2.1-or-later; (C) Frank
  Singleton, Nate Bargmann, Stephane Fillod; the power table is credited there to FLRig, W1HKJ).

## ft8_lib licence

MIT License

Copyright (c) 2018 Kārlis Goba

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## KISS FFT licence

`fft/` is KISS FFT, Copyright (c) 2003-2010 Mark Borgerding, BSD-3-Clause:

Redistribution and use in source and binary forms, with or without modification, are permitted provided that
the following conditions are met: (1) redistributions of source code must retain the above copyright notice,
this list of conditions and the following disclaimer; (2) redistributions in binary form must reproduce the
above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other
materials provided with the distribution; (3) neither the author nor the names of any contributors may be used
to endorse or promote products derived from this software without specific prior written permission.
THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED
WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY
DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES HOWEVER CAUSED AND ON ANY THEORY
OF LIABILITY, ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE.
