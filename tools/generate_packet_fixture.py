#!/usr/bin/env python3
"""AX.25 1200 baud AFSK fixture from an implementation separate from the Rust
modem (its own CRC, stuffing, NRZI and tones). Deterministic, CC0."""
import math, random, struct, wave
from pathlib import Path

RATE = 12000

def address(call, ssid, last):
    return bytes(ord(c) << 1 for c in call.ljust(6)) + bytes([0x60 | ssid << 1 | last])

def fcs(data):
    reg = 0xFFFF
    for byte in data:
        for i in range(8):
            feedback = (reg ^ (byte >> i)) & 1
            reg >>= 1
            if feedback:
                reg ^= 0x8408
    return struct.pack("<H", reg ^ 0xFFFF)

def bits_of(frame):
    flag = "01111110"
    stream = "".join(format(b, "08b")[::-1] for b in frame + fcs(frame))
    return flag * 30 + stream.replace("11111", "111110") + flag * 3

frames = [
    address("APRS", 0, 0) + address("N0XYZ", 9, 0) + address("WIDE1", 1, 1) + b"\x03\xf0!4903.50N/07201.75W>fixture one",
    address("APRS", 0, 0) + address("N0XYZ", 0, 1) + b"\x03\xf0:N0AAA    :second frame{7",
]
rng = random.Random(5)
samples, phase, tone = [0.0] * 2400, 0.0, 1200
for frame in frames:
    start, count = len(samples), 0
    for bit in bits_of(frame):
        if bit == "0":
            tone = 3400 - tone
        count += 1
        while len(samples) - start < count * RATE / 1200:
            phase += 2 * math.pi * tone / RATE
            samples.append(0.3 * math.sin(phase))
    samples += [0.0] * 3600

path = Path(__file__).resolve().parent.parent / "fixtures" / "packet-1200.wav"
with wave.open(str(path), "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(b"".join(struct.pack("<h", int(max(-1, min(1, s + rng.gauss(0, 0.03))) * 32767)) for s in samples))
print(f"wrote {path} ({len(samples) / RATE:.1f} s)")
