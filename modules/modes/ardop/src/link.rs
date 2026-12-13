//! [`ArqLink`] behind the station's mode-independent [`Link`] contract.

use crate::arq::{ArqConfig, ArqEvent, ArqLink};
use crate::resample::Resampler;
use crate::RATE;
use shackstack_domain::operating::{Link, LinkConfig, LinkEvent};

/// Times a connect request is repeated before giving up.
const CALL_ATTEMPTS: u32 = 5;

pub(crate) struct Station {
    arq: ArqLink,
    resampler: Option<(u32, Resampler)>,
    half_width: f64,
}

impl Station {
    pub(crate) fn open(config: &LinkConfig) -> Result<Self, String> {
        let arq = ArqLink::open(&ArqConfig {
            my_call: config.my_call.clone(),
            grid: config.grid.clone(),
            bandwidth_hz: config.bandwidth_hz,
            listen: config.listen,
        })
        .map_err(|e| e.to_string())?;
        Ok(Self { arq, resampler: None, half_width: f64::from(config.bandwidth_hz) / 2.0 })
    }
}

impl Link for Station {
    fn connect(&mut self, target: &str) -> Result<(), String> {
        self.arq.connect(target, CALL_ATTEMPTS).map_err(|e| e.to_string())
    }

    fn send(&mut self, data: &[u8]) {
        self.arq.send(data);
    }

    fn disconnect(&mut self) -> Result<(), String> {
        self.arq.disconnect().map_err(|e| e.to_string())
    }

    fn feed(&mut self, samples: &[f32], sample_rate: u32) -> Vec<LinkEvent> {
        if self.resampler.as_ref().is_none_or(|r| r.0 != sample_rate) {
            self.resampler = Some((sample_rate, Resampler::new(sample_rate, RATE)));
        }
        let mut at_modem_rate = Vec::new();
        if let Some((_, resampler)) = self.resampler.as_mut() {
            resampler.push(samples, &mut at_modem_rate);
        }
        self.arq
            .feed(&at_modem_rate)
            .into_iter()
            .map(|event| match event {
                ArqEvent::Transmit(samples) => LinkEvent::Transmit { samples, sample_rate: RATE },
                ArqEvent::Connected { peer, bandwidth_hz } => LinkEvent::Connected { peer, bandwidth_hz },
                ArqEvent::Disconnected => LinkEvent::Disconnected,
                ArqEvent::Data(bytes) => LinkEvent::Data(bytes),
                ArqEvent::Status(line) => LinkEvent::Status(line),
            })
            .collect()
    }

    fn band_hz(&self) -> (f64, f64) {
        (crate::CENTRE_HZ - self.half_width, crate::CENTRE_HZ + self.half_width)
    }
}
