// USB PTT footswitch for Arduino Nano v3 (ATmega328P + CH340).
//
// The classic Nano can't act as a USB keyboard, so it reports switch
// changes over serial and ptt_host.py on the PC turns them into key presses.
//
// Wiring (switches and LED use the Nano's internal pull-ups / a resistor):
//   PTT footswitch    : D2 <-> GND
//   Action footswitch : D3 <-> GND
//   PTT LED           : D4 -> 220-470 ohm resistor -> LED -> GND
//   (the on-board LED on D13 lights for PTT or Action)
//
// Serial protocol, 115200 baud, one line per event:
//   P1 / P0   PTT pressed / released
//   A1 / A0   Action pressed / released

const uint8_t PIN_PTT    = 2;
const uint8_t PIN_ACTION = 3;
const uint8_t PIN_LED    = 4;
const uint8_t PIN_LED_BUILTIN = LED_BUILTIN;

const unsigned long DEBOUNCE_MS = 20;

struct Button {
  uint8_t pin;
  char tag;                 // 'P' or 'A'
  bool stable;              // debounced state, true = pressed
  bool lastRaw;
  unsigned long changedAt;
};

Button buttons[] = {
  { PIN_PTT,    'P', false, false, 0 },
  { PIN_ACTION, 'A', false, false, 0 },
};

// External LED follows PTT only; the on-board LED lights for either switch.
void updateLeds() {
  digitalWrite(PIN_LED, buttons[0].stable);
  digitalWrite(PIN_LED_BUILTIN, buttons[0].stable || buttons[1].stable);
}

void setup() {
  Serial.begin(115200);
  pinMode(PIN_LED, OUTPUT);
  pinMode(PIN_LED_BUILTIN, OUTPUT);
  for (Button &b : buttons) pinMode(b.pin, INPUT_PULLUP);
}

void loop() {
  unsigned long now = millis();
  for (Button &b : buttons) {
    bool raw = (digitalRead(b.pin) == LOW);   // LOW = pressed
    if (raw != b.lastRaw) {
      b.lastRaw = raw;
      b.changedAt = now;
    }
    if (raw != b.stable && now - b.changedAt >= DEBOUNCE_MS) {
      b.stable = raw;
      Serial.print(b.tag);
      Serial.println(raw ? '1' : '0');
      updateLeds();
    }
  }
}
