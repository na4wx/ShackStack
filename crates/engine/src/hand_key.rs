//! A straight key or paddles (from the operator's keyboard) sent as a tone
//! through the live path of the transmit coordinator. It keys only while armed,
//! only when a contact newly closes, and ends by itself when the key goes quiet,
//! when the screen stops reporting a held contact, or at the coordinator's time
//! limit. The same tone is played to the operator's headset, if one is chosen.

use crate::Station;
use shackstack_domain::protocol::{StationError, TxState};
use shackstack_services::keyer::{Iambic, Mode};

const RATE: u32 = 12_000;
/// Queued ahead of the keying, so the radio has switched to transmit and a late
/// timer does not leave a gap inside an element.
const LEAD_S: f64 = 0.15;
/// Without word from the screen for this long, a held contact is released.
const HOLD_S: f64 = 1.0;
/// Shortest pause that ends the over.
const HANG_S: f64 = 1.5;
/// Silence queued in the headset first, so uneven ticks do not break up the sidetone.
const CUSHION_S: f64 = 0.03;
/// Rise and fall of each element, so the signal does not click.
const RAMP_S: f64 = 0.005;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("hand_key", message)
}

pub(crate) struct HandKey {
    /// `None` for a straight key.
    paddles: Option<Iambic>,
    contacts: (bool, bool),
    tone_hz: f64,
    hang_s: f64,
    origin: f64,
    produced: u64,
    last_down: u64,
    held_at: f64,
    envelope: f64,
    phase: f64,
}

impl HandKey {
    fn micros(&self, now: f64) -> u64 {
        ((now - self.origin).max(0.0) * 1e6) as u64
    }

    /// The tone up to `now`.
    fn render(&mut self, now: f64) -> Vec<f32> {
        let due = ((now - self.origin).max(0.0) * f64::from(RATE)) as u64;
        // A stalled machine does not make a long burst afterwards.
        let due = due.min(self.produced + u64::from(RATE));
        let step = 1.0 / (RAMP_S * f64::from(RATE));
        let mut out = Vec::new();
        while self.produced < due {
            let at = self.produced * 1_000_000 / u64::from(RATE);
            let straight = self.contacts.0 || self.contacts.1;
            let down = self.paddles.as_mut().map_or(straight, |k| k.poll(at));
            if down {
                self.last_down = self.produced;
            }
            let target = if down { 1.0 } else { 0.0 };
            self.envelope += (target - self.envelope).clamp(-step, step);
            self.phase =
                (self.phase + std::f64::consts::TAU * self.tone_hz / f64::from(RATE)) % std::f64::consts::TAU;
            out.push((0.8 * self.envelope * self.phase.sin()) as f32);
            self.produced += 1;
        }
        out
    }

    fn set(&mut self, dit: bool, dah: bool, now: f64) {
        let at = self.micros(now);
        if let Some(k) = self.paddles.as_mut() {
            k.paddles(dit, dah, at);
        }
        self.contacts = (dit, dah);
        self.held_at = now;
    }

    fn quiet(&self) -> bool {
        !self.contacts.0
            && !self.contacts.1
            && (self.produced - self.last_down) as f64 / f64::from(RATE) > self.hang_s
    }
}

impl Station {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hand_key_input(
        &mut self,
        dit: bool,
        dah: bool,
        key: &str,
        wpm: f64,
        tone_hz: f64,
        generation: u64,
    ) -> Result<(), StationError> {
        let before = std::mem::replace(&mut self.hand_contacts, (dit, dah));
        if self.hand.is_some() {
            self.pump_hand();
            let now = (self.clock)();
            if let Some(hand) = self.hand.as_mut() {
                hand.set(dit, dah, now);
            }
            return Ok(());
        }
        // Only a contact newly closing starts an over: a key held through STOP or
        // the time limit does not key again.
        if !(dit && !before.0 || dah && !before.1) {
            return Ok(());
        }
        self.fresh(generation)?;
        let paddles = match key {
            "straight" => None,
            "iambic-a" => Some(Iambic::new(Mode::A, wpm)),
            "iambic-b" => Some(Iambic::new(Mode::B, wpm)),
            _ => return Err(fail("Unknown key type.")),
        };
        if !(5.0..=40.0).contains(&wpm) || !(300.0..=1500.0).contains(&tone_hz) {
            return Err(fail("Speed must be 5-40 WPM and the tone 300-1500 Hz."));
        }
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        if !self.registry.has_capability(&id, "hand_key") {
            return Err(fail("Choose CW to use the hand key."));
        }
        self.ready_radio()?;
        if self.tx.state() != TxState::Armed {
            return Err(StationError::new(
                "tx_not_armed",
                "Connect the radio and choose its audio in Settings.",
            ));
        }
        if let Some(rig) = self.rig.as_mut() {
            rig.poll();
        }
        let c = self.conditions();
        self.exchange = None;
        self.tx.begin_live(tone_hz - 75.0, tone_hz + 75.0, &c)?;
        self.tx.name_live("hand key");
        self.tx.feed_live(&vec![0.0; (LEAD_S * f64::from(RATE)) as usize], RATE);
        // Timed from here: keying the radio takes a moment.
        let now = (self.clock)();
        let mut hand = HandKey {
            paddles,
            contacts: (false, false),
            tone_hz,
            hang_s: HANG_S.max(7.0 * 1.2 / wpm),
            origin: now,
            produced: 0,
            last_down: 0,
            held_at: now,
            envelope: 0.0,
            phase: 0.0,
        };
        hand.set(dit, dah, now);
        self.hand = Some(hand);
        self.play_sidetone(vec![0.0; (CUSHION_S * f64::from(RATE)) as usize], RATE);
        Ok(())
    }

    fn pump_hand(&mut self) {
        let now = (self.clock)();
        let Some(hand) = self.hand.as_mut() else { return };
        let tone = hand.render(now);
        if !tone.is_empty() {
            self.tx.feed_live(&tone, RATE);
            self.play_sidetone(tone, RATE);
        }
    }

    pub(crate) fn drive_hand_key(&mut self) {
        let Some(hand) = self.hand.as_ref() else { return };
        // Anything else that ended the transmission drops the key.
        if self.tx.state() != TxState::Transmitting {
            self.hand = None;
            return;
        }
        let held = hand.contacts.0 || hand.contacts.1;
        if held && (self.clock)() - hand.held_at > HOLD_S {
            self.hand = None;
            self.tx.end_live(false);
            return;
        }
        self.pump_hand();
        if self.hand.as_ref().is_some_and(HandKey::quiet) {
            self.hand = None;
            self.tx.end_live(true);
        }
    }
}
