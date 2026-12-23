# First test on a real radio

ShackStack has keyed a real radio only by CAT on an FT-991A, and the checks below have not all been done. With a radio connected and its audio chosen in Settings, talk and
send transmit on it. For the first test use a **dummy load, minimum power**, and keep a way to remove power
from the radio within reach.

1. Receive: open the radio's audio input, confirm level without clipping, run FT8 for several slots and compare
   with WSJT-X on the same audio.
2. Unplug the audio interface while receiving: the app must say the input was lost and must not use another.
3. Before connecting: disable any "USB SEND" / "PTT via DTR or RTS" radio menu you do not mean to use (Yaesu:
   "CAT RTS" off). Set the radio's own time-out timer. VOX off unless you chose VOX.
4. CAT: connect the radio and confirm it does **not** key while connecting. Confirm frequency, mode and PTT
   readback; unplug and reconnect.
5. Clock: check against an NTP server; confirm the offset is plausible.
6. Radio settings: feed transmit audio from the USB/data input, **not the microphone** (Icom: DATA MOD /
   MOD input = USB).
7. In Settings > Audio choose the radio's audio device for transmit (never the computer's speakers), level 10 %.
8. Choose CW and send one short message. Confirm: it keys, the message is heard on a second receiver or monitor,
   it returns to receive.
9. Release, one at a time, during a long message: STOP TX; quit the app; unplug the radio's USB/CAT cable;
   unplug the audio device. **Force-quitting or a crash of the app cannot release the radio**: confirm the
   radio's time-out timer does.
10. Raise the level until the radio's ALC just stays at rest. Repeat for voice and FT8. Confirm the microphone
    is silent while the app transmits.
11. Live voice and voice memories: use headphones, never speakers. Hold to talk, then confirm release when you
    let go, when you switch to another window while holding, and on STOP TX. Record a memory and send it. Check
    that the headset is silent while transmitting.
12. Tuning: for each of tune, step, band button, mode and repeater **Apply**, confirm the radio's display
    matches. Check on a second receiver that the repeater shift and tone are right before using a repeater.
13. Automatic sending (auto replies, heartbeats, relaying): leave off until the steps above pass.
