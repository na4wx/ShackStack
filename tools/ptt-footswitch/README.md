# USB PTT footswitch (Arduino Nano)

A push-to-talk pedal for ShackStack. The Nano reports its switches over USB serial, and `ptt_host.py` on the computer
you operate from turns them into key presses:

| Pedal | Key | In ShackStack |
|---|---|---|
| PTT (hold) | F13 | Talk, in a voice mode, like **Hold to talk** |
| Action (press) | F14 | STOP TX |

## Build
An Arduino Nano v3 (ATmega328P), one or two footswitches and an optional LED:

| Nano pin | Connect to |
|---|---|
| D2 | PTT footswitch to GND |
| D3 | Action footswitch to GND |
| D4 | 220 to 470 ohm resistor, LED, GND (lit while PTT is held) |

Upload `PTT_Switch/PTT_Switch.ino` with the Arduino IDE.

## Run
```bash
pip install pyserial pynput
```
```bash
python3 tools/ptt-footswitch/ptt_host.py
```
It finds the Nano by itself; `--port COM5` (or a `/dev/...` name) picks one.

## Good to know
- The keys go to whichever window has the focus. ShackStack must be in front, and talking stops if it loses the focus.
- macOS: give the terminal running the script Accessibility permission (System Settings > Privacy & Security). If F14
  dims the screen, turn that shortcut off under System Settings > Keyboard > Keyboard Shortcuts > Displays.
- A microphone must be chosen in Settings > Audio.
