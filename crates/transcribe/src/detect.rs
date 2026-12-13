//! Finds stretches of speech in received audio, so that the recogniser is not
//! given noise or silence, from which it tends to invent words.

/// Analysis step.
const FRAME_S: f64 = 0.03;
/// Quiet this long ends a stretch.
const HANG_S: f64 = 0.8;
/// Shorter bursts are clicks and squelch tails.
const MIN_S: f64 = 0.6;
/// The longest the recogniser takes at once.
const MAX_S: f64 = 28.0;
/// Audio kept from before speech was noticed.
const LEAD_S: f64 = 0.25;
/// Speech must stand this far above the quietest the channel has been (10 dB in power).
const MARGIN: f32 = 3.2;
/// How fast a frame must change in level to sound like talking, not a tone or hiss.
const SWING: f32 = 1.8;

pub struct Utterance {
    pub samples: Vec<f32>,
}

pub struct Detector {
    rate: u32,
    frame: Vec<f32>,
    /// Recent quiet level of the channel.
    floor: f32,
    lead: std::collections::VecDeque<f32>,
    speech: Vec<f32>,
    levels: Vec<f32>,
    quiet_s: f64,
}

impl Detector {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            frame: Vec::new(),
            floor: f32::MAX,
            lead: Default::default(),
            speech: Vec::new(),
            levels: Vec::new(),
            quiet_s: 0.0,
        }
    }

    /// Feeds audio; returns any stretches that have just ended.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Utterance> {
        let size = (f64::from(self.rate) * FRAME_S) as usize;
        let mut done = Vec::new();
        for &s in samples {
            self.frame.push(if s.is_finite() { s } else { 0.0 });
            if self.frame.len() == size {
                done.extend(self.step());
                self.frame.clear();
            }
        }
        done
    }

    fn step(&mut self) -> Option<Utterance> {
        let level = (self.frame.iter().map(|s| s * s).sum::<f32>() / self.frame.len() as f32).sqrt();
        // The floor falls at once and creeps up, so it follows the noise, not the voice.
        self.floor = if level < self.floor { level } else { self.floor * 1.002 + 1e-7 };
        let loud = level > (self.floor * MARGIN).max(0.003);
        if self.speech.is_empty() {
            self.lead.extend(&self.frame);
            let keep = (f64::from(self.rate) * LEAD_S) as usize;
            while self.lead.len() > keep {
                self.lead.pop_front();
            }
            if loud {
                self.speech.extend(self.lead.drain(..));
                self.levels.push(level);
            }
            return None;
        }
        self.speech.extend_from_slice(&self.frame);
        if loud {
            self.levels.push(level);
            self.quiet_s = 0.0;
        } else {
            self.quiet_s += FRAME_S;
        }
        let seconds = self.speech.len() as f64 / f64::from(self.rate);
        (self.quiet_s >= HANG_S || seconds >= MAX_S).then(|| self.finish()).flatten()
    }

    /// Ends whatever is being gathered.
    pub fn finish(&mut self) -> Option<Utterance> {
        let samples = std::mem::take(&mut self.speech);
        let mut levels = std::mem::take(&mut self.levels);
        let quiet = std::mem::take(&mut self.quiet_s);
        let talked = samples.len() as f64 / f64::from(self.rate) - quiet - LEAD_S;
        if talked < MIN_S || levels.len() < 4 {
            return None;
        }
        // Speech rises and falls between syllables; a carrier or tone does not.
        levels.sort_by(f32::total_cmp);
        let (low, high) = (levels[levels.len() / 10], levels[levels.len() * 9 / 10]);
        (high > low * SWING).then_some(Utterance { samples })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, amplitude: f32) -> Vec<f32> {
        let mut x = 0x2545_f491u32;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amplitude * (x as f32 / u32::MAX as f32 - 0.5)
            })
            .collect()
    }

    fn found(audio: &[f32]) -> usize {
        let mut d = Detector::new(8000);
        let n = d.push(audio).len();
        n + usize::from(d.finish().is_some())
    }

    #[test]
    fn syllables_are_speech_but_hiss_and_a_steady_tone_are_not() {
        assert_eq!(found(&noise(8000 * 10, 0.1)), 0);
        let tone: Vec<f32> =
            (0..8000 * 6).map(|i| if i < 8000 { 0.001 } else { 0.3 } * (i as f32 * 0.6).sin()).collect();
        assert_eq!(found(&tone), 0);
        // Two bursts of syllable-like sound, apart by more than the hang time.
        let mut audio = noise(8000 * 8, 0.01);
        for (from, to) in [(1.0, 3.0), (5.0, 7.0)] {
            for (i, s) in
                audio.iter_mut().enumerate().take((to * 8000.0) as usize).skip((from * 8000.0) as usize)
            {
                let syllable = 0.5 + 0.5 * (i as f32 / 8000.0 * 25.0).sin();
                *s += 0.4 * syllable * syllable * (i as f32 * 0.9).sin();
            }
        }
        assert_eq!(found(&audio), 2);
    }
}
