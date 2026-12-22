//! Live voice: hold-to-talk from a microphone to the transmit output, and
//! received audio to the operator's headset.

use crate::live::{Capture, Playback};
use crate::Station;
use shackstack_domain::module::VoiceModulator;
use shackstack_domain::protocol::{StationError, TxState};

/// Without word from the operator's button for this long, the radio is released.
const HOLD_S: f64 = 1.0;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("voice", message)
}

/// The operator's callsign as a base-40 number, for voice encoders that carry it.
fn packed_callsign(call: &str) -> Option<f64> {
    const ALPHABET: &str = " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-/.";
    let call = call.trim().to_ascii_uppercase();
    if call.is_empty() || call.len() > 9 {
        return None;
    }
    let value = call.chars().rev().try_fold(0u64, |v, c| ALPHABET.find(c).map(|d| v * 40 + d as u64));
    value.map(|v| v as f64)
}

pub(crate) struct Talk {
    mic: Box<dyn Capture>,
    held_at: f64,
    /// Present in digital voice modes: speech goes through it before the radio.
    modulator: Option<Box<dyn VoiceModulator>>,
}

/// The most the received audio is amplified on its way to the headset.
const MAX_VOLUME: f32 = 4.0;

pub(crate) struct Monitor {
    pub id: String,
    audio: Box<dyn Playback>,
    volume: f32,
}

impl Station {
    /// Opens the microphone and keys. It stays keyed only while [`Self::hold_talk`]
    /// keeps arriving.
    pub(crate) fn start_talk(&mut self, mic_id: &str) -> Result<(), StationError> {
        if self.talk.is_some() {
            return Ok(());
        }
        if self.source.as_ref().is_some_and(|s| s.live.is_some()) && self.input_id == mic_id {
            return Err(fail("That is the input being received; choose your own microphone."));
        }
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let mut settings = self.settings_for(&id);
        if let Some(value) = packed_callsign(&self.profile.callsign) {
            settings.insert("operator_callsign".into(), value);
        }
        let digital = self.registry.has_capability(&id, "digital_voice");
        let modulator = self.registry.get_mut(&id).and_then(|e| e.provider.voice_modulator(&settings));
        if digital && modulator.is_none() {
            return Err(fail("This mode could not start its voice encoder."));
        }
        let (low, high) = self
            .registry
            .get_mut(&id)
            .and_then(|e| e.provider.voice_band())
            .ok_or_else(|| fail("Choose a voice mode to talk."))?;
        self.ready_radio()?;
        if self.tx.state() != TxState::Armed {
            return Err(StationError::new(
                "tx_not_armed",
                "Connect the radio and choose its audio in Settings.",
            ));
        }
        let mic = self.backend()?.open(mic_id).map_err(fail)?;
        if let Some(rig) = self.rig.as_mut() {
            rig.poll();
        }
        let c = self.conditions();
        self.exchange = None;
        self.tx.begin_live(low, high, &c)?;
        self.talk = Some(Talk { mic, held_at: (self.clock)(), modulator });
        Ok(())
    }

    pub(crate) fn hold_talk(&mut self) {
        let now = (self.clock)();
        if let Some(talk) = self.talk.as_mut() {
            talk.held_at = now;
        }
    }

    /// Sends what is left, releases and closes the microphone.
    pub(crate) fn stop_talk(&mut self) {
        self.pump_talk();
        if let Some(talk) = self.talk.take() {
            let drain = talk.modulator.is_some();
            if let Some(mut modulator) = talk.modulator {
                let mut tail = Vec::new();
                modulator.finish(&mut tail);
                self.tx.feed_live(&tail, modulator.sample_rate());
            }
            self.tx.end_live(drain);
        }
    }

    fn pump_talk(&mut self) {
        let Some(talk) = self.talk.as_mut() else { return };
        let mut speech = Vec::new();
        let health = talk.mic.read(&mut speech);
        let rate = talk.mic.sample_rate();
        if !speech.is_empty() {
            match talk.modulator.as_mut() {
                None => self.tx.feed_live(&speech, rate),
                Some(modulator) => {
                    let mut signal = Vec::new();
                    modulator.modulate(&speech, rate, &mut signal);
                    self.tx.feed_live(&signal, modulator.sample_rate());
                }
            }
        }
        if let Some(error) = health.error {
            self.talk = None;
            self.tx.disarm();
            self.notice = Some(format!("Microphone lost: {error}."));
        }
    }

    pub(crate) fn drive_talk(&mut self) {
        // Anything else that ended the transmission also closes the microphone.
        if self.tx.state() != TxState::Transmitting {
            self.talk = None;
            return;
        }
        if self.talk.as_ref().is_some_and(|t| (self.clock)() - t.held_at > HOLD_S) {
            self.stop_talk();
            return;
        }
        self.pump_talk();
    }

    /// Plays the received audio to `output_id`, or stops when `None`.
    pub(crate) fn set_monitor(&mut self, output_id: Option<String>, volume: f32) -> Result<(), StationError> {
        let Some(id) = output_id else {
            self.monitor = None;
            return Ok(());
        };
        if self.tx.status().radiates && self.radio_output.as_deref() == Some(id.as_str()) {
            return Err(fail("That device feeds the radio; choose your headset."));
        }
        let volume = volume.clamp(0.0, MAX_VOLUME);
        // Changing only the volume must not reopen the device: that drops audio.
        if let Some(monitor) = self.monitor.as_mut().filter(|m| m.id == id && m.audio.failure().is_none()) {
            monitor.volume = volume;
            return Ok(());
        }
        let audio = self.backend()?.open_output(&id).map_err(fail)?;
        self.monitor = Some(Monitor { id, audio, volume });
        Ok(())
    }

    /// The received audio itself. Digital voice modes play their decoded speech
    /// instead, from [`Self::play_decoded_speech`].
    pub(crate) fn play_monitor(&mut self, from: usize) {
        if self.digital_voice_active() {
            return;
        }
        let Some(source) = self.source.as_ref() else { return };
        let heard = source.samples[from..].to_vec();
        let rate = source.info.sample_rate;
        self.play_to_headset(heard, rate);
    }

    pub(crate) fn play_decoded_speech(&mut self) {
        let mut speech = Vec::new();
        if let Some(rate) = self.take_speech(&mut speech) {
            self.play_to_headset(speech, rate);
        }
    }

    fn digital_voice_active(&self) -> bool {
        self.active.as_ref().is_some_and(|a| self.registry.has_capability(&a.id, "digital_voice"))
    }

    /// Silent while transmitting, so nothing feeds back.
    fn play_to_headset(&mut self, heard: Vec<f32>, rate: u32) {
        if self.tx.state() != TxState::Transmitting {
            self.feed_headset(heard, rate);
        }
    }

    /// The hand key's own tone. It goes to the headset and nowhere else: never to
    /// the output that feeds the radio, even if that was chosen for both.
    pub(crate) fn play_sidetone(&mut self, tone: Vec<f32>, rate: u32) {
        let radio = self.radio_output.as_deref().filter(|_| self.tx.status().radiates);
        if self.monitor.as_ref().is_some_and(|m| radio != Some(m.id.as_str())) {
            self.feed_headset(tone, rate);
        }
    }

    fn feed_headset(&mut self, mut heard: Vec<f32>, rate: u32) {
        if heard.is_empty() {
            return;
        }
        let Some(monitor) = self.monitor.as_mut() else { return };
        // Above 1 the peaks flatten at full scale.
        heard.iter_mut().for_each(|v| *v = (*v * monitor.volume).clamp(-1.0, 1.0));
        if let Err(e) = monitor.audio.feed(&heard, rate) {
            self.notice = Some(format!("Headset stopped: {e}."));
            self.monitor = None;
        } else if let Some(e) = monitor.audio.failure() {
            self.notice = Some(format!("Headset lost: {e}."));
            self.monitor = None;
        }
    }
}
