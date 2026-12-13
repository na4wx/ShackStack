//! Saved frequencies, kept in `<data>/frequencies.json`. Recalling one tunes the
//! radio and sets its repeater shift and tone. Nothing is transmitted.

use crate::Station;
use shackstack_domain::bands::band_of;
use shackstack_domain::frequency::SavedFrequency;
use shackstack_domain::protocol::{Reply, StationError};
use std::path::PathBuf;

const MOST: usize = 500;

fn fail(message: impl ToString) -> StationError {
    StationError::new("frequencies", message.to_string())
}

fn check(f: &SavedFrequency) -> Result<(), StationError> {
    let in_range = |hz: u64| (30_000..=470_000_000).contains(&hz);
    if f.name.trim().is_empty() || f.name.len() > 60 || f.notes.len() > 200 {
        return Err(fail("Give a name (up to 60 characters) and keep notes under 200."));
    }
    if !in_range(f.rx_hz) || f.tx_hz.is_some_and(|hz| !in_range(hz)) {
        return Err(fail("Frequencies from 0.03 to 470 MHz can be saved."));
    }
    if !["usb", "lsb", "am", "fm"].contains(&f.mode.as_str()) {
        return Err(fail("Choose USB, LSB, AM or FM."));
    }
    if !["off", "encode", "squelch", "dcs-encode", "dcs-squelch"].contains(&f.tone.as_str()) {
        return Err(fail("Unknown tone setting."));
    }
    if f.mode != "fm" && (f.tx_hz.is_some() || f.tone != "off") {
        return Err(fail("Repeater shift and tones are set for FM only."));
    }
    // The radio does the split with its repeater offset, which stays on one band.
    if f.tx_hz.is_some_and(|tx| tx != f.rx_hz && (band_of(tx).is_none() || band_of(tx) != band_of(f.rx_hz))) {
        return Err(fail(
            "The transmit frequency must be in the same amateur band as the receive frequency.",
        ));
    }
    if (f.tone == "encode" || f.tone == "squelch") && !(600..=2600).contains(&f.tone_dhz) {
        return Err(fail("CTCSS tones run from 67.0 to 254.1 Hz."));
    }
    if f.tone.starts_with("dcs") && !(1..=754).contains(&f.dcs_code) {
        return Err(fail("Choose a DCS code."));
    }
    Ok(())
}

impl Station {
    fn frequency_file(&self) -> PathBuf {
        self.data_dir.join("frequencies.json")
    }

    fn frequencies(&self) -> Result<Vec<SavedFrequency>, StationError> {
        match std::fs::read_to_string(self.frequency_file()) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| fail(format!("The saved frequencies file is damaged: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(fail(e)),
        }
    }

    fn keep_frequencies(&self, mut list: Vec<SavedFrequency>) -> Result<Reply, StationError> {
        list.sort_by_key(|f| (f.rx_hz, f.name.to_lowercase()));
        let text = serde_json::to_string_pretty(&list).map_err(fail)?;
        // Written beside and renamed, so a crash cannot leave half a list.
        let part = self.frequency_file().with_extension("part");
        std::fs::write(&part, text).map_err(fail)?;
        std::fs::rename(part, self.frequency_file()).map_err(fail)?;
        Ok(Reply::Frequencies(list))
    }

    pub(crate) fn list_frequencies(&self) -> Result<Reply, StationError> {
        Ok(Reply::Frequencies(self.frequencies()?))
    }

    pub(crate) fn save_frequency(&mut self, mut entry: SavedFrequency) -> Result<Reply, StationError> {
        entry.name = entry.name.trim().to_string();
        entry.tx_hz = entry.tx_hz.filter(|&tx| tx != entry.rx_hz);
        check(&entry)?;
        let mut list = self.frequencies()?;
        if entry.id == 0 {
            if list.len() >= MOST {
                return Err(fail("The list is full."));
            }
            entry.id = list.iter().map(|f| f.id).max().unwrap_or(0) + 1;
            list.push(entry);
        } else {
            let slot = list.iter_mut().find(|f| f.id == entry.id);
            *slot.ok_or_else(|| fail("That saved frequency no longer exists."))? = entry;
        }
        self.keep_frequencies(list)
    }

    pub(crate) fn delete_frequency(&mut self, id: u64) -> Result<Reply, StationError> {
        let mut list = self.frequencies()?;
        list.retain(|f| f.id != id);
        self.keep_frequencies(list)
    }

    pub(crate) fn recall_frequency(&mut self, id: u64) -> Result<(), StationError> {
        let f = self.frequencies()?.into_iter().find(|f| f.id == id);
        let f = f.ok_or_else(|| fail("That saved frequency no longer exists."))?;
        check(&f)?;
        self.tune(Some(f.rx_hz), Some(&f.mode))?;
        // The matching voice mode, so talk goes out the right way.
        let module = format!("shackstack.mode.{}", f.mode);
        if self.active.as_ref().is_none_or(|a| a.id != module) && self.registry.can_transmit(&module) {
            self.select_module(&module)?;
        }
        if f.mode != "fm" {
            return Ok(());
        }
        let (shift, offset) = match f.tx_hz {
            None => ("simplex", 0),
            Some(tx) if tx > f.rx_hz => ("plus", tx - f.rx_hz),
            Some(tx) => ("minus", f.rx_hz - tx),
        };
        let by_hand = |why: &str| {
            let mut wanted = Vec::new();
            if let Some(tx) = f.tx_hz {
                wanted.push(format!("transmit on {:.4} MHz", tx as f64 / 1e6));
            }
            if f.tone.starts_with("dcs") {
                wanted.push(format!("DCS {:03}", f.dcs_code));
            } else if f.tone != "off" {
                wanted.push(format!("tone {:.1} Hz", f64::from(f.tone_dhz) / 10.0));
            }
            (!wanted.is_empty()).then(|| format!("Set on the radio: {}. {why}", wanted.join(", ")))
        };
        if self.repeater_support().is_none() {
            self.notice = by_hand("This radio's repeater settings cannot be changed from here.");
        } else if let Err(e) = self.set_repeater(shift, offset as u32, &f.tone, f.tone_dhz, f.dcs_code) {
            self.notice = by_hand(&e.message).or(Some(e.message));
        }
        Ok(())
    }
}
