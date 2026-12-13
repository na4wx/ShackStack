#!/usr/bin/env python3
"""RTTY receive fixture from an implementation separate from the Rust modem.
Only the ITA2 letters used here are listed. Deterministic, CC0."""
import math, random, struct, wave
from pathlib import Path

RATE, BAUD, MARK, SPACE = 12000, 45.45, 2125.0, 2295.0
LETTERS = {"R": 0b01010, "Y": 0b10101, " ": 0b00100, "T": 0b10000, "E": 0b00001, "S": 0b00101,
           "D": 0b01001, "N": 0b01100, "X": 0b11101, "Z": 0b10001}
TEXT = "RYRYRY TEST DE NXZ RYRY"

cells = [(MARK, 20.0), (MARK, 0.0)]
for code in [0b11111, 0b11111] + [LETTERS[c] for c in TEXT]:
    cells.append((SPACE, 1.0))
    cells += [(MARK if code >> b & 1 else SPACE, 1.0) for b in range(5)]
    cells.append((MARK, 1.5))
cells.append((MARK, 10.0))

rng = random.Random(2)
out, phase, edge = [], 0.0, 0.0
for hz, bits in cells:
    edge += bits * RATE / BAUD
    while len(out) < edge:
        phase += 2 * math.pi * hz / RATE
        out.append(0.3 * math.sin(phase) + rng.gauss(0, 0.05))

path = Path(__file__).resolve().parent.parent / "fixtures" / "rtty-2125.wav"
with wave.open(str(path), "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(b"".join(struct.pack("<h", int(max(-1, min(1, s)) * 32767)) for s in out))
print(f"wrote {path} ({len(out) / RATE:.1f} s)")
