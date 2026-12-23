#!/usr/bin/env python3
"""PC-side helper for the Nano PTT switch.

Reads P1/P0/A1/A0 lines from the Nano and presses/releases keys.
PTT holds its key down while the footswitch is held; Action taps its key.

Setup:   pip install pyserial pynput
Run:     python3 ptt_host.py            (auto-detects the Nano)
         python3 ptt_host.py --port COM5
Note:    on macOS, grant your terminal Accessibility permission
         (System Settings > Privacy & Security > Accessibility).
"""
import argparse
import sys
import time

import serial
from serial.tools import list_ports
from pynput.keyboard import Controller, Key

# ---- Change these to suit ------------------------------------------------
PTT_KEY = Key.f13       # held while the PTT footswitch is held
ACTION_KEY = Key.f14    # tapped when the action footswitch is pressed
# --------------------------------------------------------------------------

CH340_VID = 0x1A86      # most Nano v3 clones; FTDI clones use 0x0403


def find_port():
    for p in list_ports.comports():
        if p.vid in (CH340_VID, 0x0403) or "usbserial" in p.device or "wchusbserial" in p.device:
            return p.device
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", help="serial port (default: auto-detect)")
    args = ap.parse_args()

    kb = Controller()
    while True:
        port = args.port or find_port()
        if not port:
            print("Nano not found, retrying...", file=sys.stderr)
            time.sleep(2)
            continue
        try:
            with serial.Serial(port, 115200, timeout=1) as ser:
                print(f"Connected on {port}")
                ptt_down = False
                try:
                    while True:
                        line = ser.readline().decode(errors="ignore").strip()
                        if line == "P1" and not ptt_down:
                            kb.press(PTT_KEY)
                            ptt_down = True
                        elif line == "P0" and ptt_down:
                            kb.release(PTT_KEY)
                            ptt_down = False
                        elif line == "A1":
                            kb.press(ACTION_KEY)
                            kb.release(ACTION_KEY)
                finally:
                    if ptt_down:        # never leave the key stuck down
                        kb.release(PTT_KEY)
        except serial.SerialException as e:
            print(f"Serial error: {e}; reconnecting...", file=sys.stderr)
            time.sleep(2)
        except KeyboardInterrupt:
            break


if __name__ == "__main__":
    main()
