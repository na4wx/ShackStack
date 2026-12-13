//! The band monitor: what this receiver decoded, and separately what others
//! reported. The two are never merged, so a report cannot pass for a decode.

use crate::Station;
use shackstack_domain::module::Output;
use shackstack_domain::protocol::ClusterSpot;
use shackstack_domain::records::{BandReport, HeardStation, RemoteSpot};

/// Older entries are dropped.
const KEEP_S: f64 = 3600.0;
const MAX: usize = 300;

#[derive(Default)]
pub(crate) struct Book {
    /// With the time of the last decode.
    local: Vec<(f64, HeardStation)>,
    remote: Vec<(f64, ClusterSpot)>,
}

impl Station {
    pub(crate) fn note_station(&mut self, output: &Output) {
        let Output::Decode { caller: Some(call), snr_db, freq_hz, .. } = output else { return };
        let Some(source) = self.source.as_ref() else { return };
        let replayed = !source.info.live;
        let dial = source.info.dial_hz.filter(|d| *d > 0);
        let mode = self
            .active
            .as_ref()
            .and_then(|a| self.registry.status().into_iter().find(|m| m.manifest.id == a.id))
            .map_or_else(String::new, |m| m.manifest.name);
        let now = self.utc();
        let entry = HeardStation {
            call: call.clone(),
            freq_hz: dial.map(|d| d + freq_hz.max(0.0) as u64),
            audio_hz: *freq_hz,
            snr_db: *snr_db,
            mode,
            age_s: 0.0,
            count: 1,
            replayed,
        };
        let same = |h: &HeardStation| h.call == entry.call && h.mode == entry.mode && h.replayed == replayed;
        let before = self.band.local.iter().position(|(_, h)| same(h));
        let count = before.map_or(0, |i| self.band.local.remove(i).1.count);
        self.band.local.push((now, HeardStation { count: count + 1, ..entry }));
        if self.band.local.len() > MAX {
            self.band.local.remove(0);
        }
    }

    pub(crate) fn note_spot(&mut self, spot: &ClusterSpot) {
        let now = self.utc();
        self.band
            .remote
            .retain(|(_, s)| s.call != spot.call || s.frequency_hz.abs_diff(spot.frequency_hz) > 500);
        self.band.remote.push((now, spot.clone()));
        if self.band.remote.len() > MAX {
            self.band.remote.remove(0);
        }
    }

    /// Newest first.
    pub(crate) fn band_report(&mut self) -> BandReport {
        let now = self.utc();
        self.band.local.retain(|(at, _)| now - at < KEEP_S);
        self.band.remote.retain(|(at, _)| now - at < KEEP_S);
        let age = |at: f64| (now - at).max(0.0);
        let cluster = match self.spots() {
            shackstack_domain::protocol::Reply::Spots { connected, .. } => connected,
            _ => None,
        };
        BandReport {
            local: self
                .band
                .local
                .iter()
                .rev()
                .map(|(at, h)| HeardStation { age_s: age(*at), ..h.clone() })
                .collect(),
            remote: self
                .band
                .remote
                .iter()
                .rev()
                .map(|(at, s)| RemoteSpot {
                    call: s.call.clone(),
                    freq_hz: s.frequency_hz,
                    spotter: s.spotter.clone(),
                    comment: s.comment.clone(),
                    age_s: age(*at),
                })
                .collect(),
            cluster,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;

    #[test]
    fn reports_and_decodes_stay_apart_and_age() {
        let dir = std::env::temp_dir().join(format!("shackstack-band-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let registry = Registry::new(shackstack_builtins::providers()).unwrap();
        let mut s = Station::new(registry, dir.clone(), fixtures).unwrap();
        let time = std::sync::Arc::new(std::sync::Mutex::new(1_000_000.0));
        let clock = time.clone();
        s.set_clock(Box::new(move || *clock.lock().unwrap()));
        let spot = ClusterSpot {
            spotter: "N0SPT".into(),
            call: "N0DX".into(),
            frequency_hz: 14_025_000,
            comment: "up 1".into(),
            time_utc: "1200Z".into(),
        };
        s.note_spot(&spot);
        s.note_spot(&spot);
        let report = s.band_report();
        assert_eq!((report.local.len(), report.remote.len()), (0, 1), "a report is not a decode");

        s.handle(shackstack_domain::protocol::Command::SelectModule { id: "shackstack.mode.ft8".into() })
            .unwrap();
        s.handle(shackstack_domain::protocol::Command::LoadRecording { id: "ft8-offair".into() }).unwrap();
        s.handle(shackstack_domain::protocol::Command::Play).unwrap();
        for _ in 0..400 {
            s.tick(0.1);
        }
        *time.lock().unwrap() += 90.0;
        let report = s.band_report();
        assert!(report.local.len() > 5);
        // The fixture records no dial frequency, so none is claimed.
        assert!(report.local.iter().all(|h| h.replayed && h.age_s >= 90.0 && h.freq_hz.is_none()));
        assert!(report.local.iter().all(|h| h.call != "N0DX"));
        assert!(report.remote[0].age_s >= 90.0);
        *time.lock().unwrap() += KEEP_S;
        let report = s.band_report();
        assert!(report.local.is_empty() && report.remote.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
