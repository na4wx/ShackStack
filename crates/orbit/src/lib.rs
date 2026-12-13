//! Satellite passes and Doppler from two-line elements, computed offline with
//! SGP4. Elements are supplied by the operator; nothing is downloaded.

use shackstack_domain::protocol::{Pass, Satellite};

const LIGHT_KM_S: f64 = 299_792.458;
const WGS84_A: f64 = 6378.137;
const WGS84_E2: f64 = 0.006_694_379_990_14;
/// Elements older than this give poor times.
pub const STALE_DAYS: f64 = 14.0;

pub struct Orbit {
    name: String,
    constants: sgp4::Constants,
    epoch_unix_s: f64,
}

/// Where the satellite is as seen from the observer.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub range_km: f64,
    /// Positive while receding.
    pub range_rate_km_s: f64,
}

impl Look {
    /// Frequency received for a signal transmitted by the satellite on `hz`.
    pub fn downlink_hz(&self, hz: f64) -> f64 {
        hz * (1.0 - self.range_rate_km_s / LIGHT_KM_S)
    }

    /// Frequency to transmit so the satellite receives `hz`.
    pub fn uplink_hz(&self, hz: f64) -> f64 {
        hz / (1.0 - self.range_rate_km_s / LIGHT_KM_S)
    }
}

/// Parses sets of name line, line 1, line 2 (the name line is optional).
pub fn parse(text: &str) -> Result<Vec<Orbit>, String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let name = (!lines[i].starts_with("1 ")).then(|| {
            i += 1;
            lines[i - 1].trim().to_string()
        });
        let (Some(a), Some(b)) = (lines.get(i), lines.get(i + 1)) else {
            return Err("Incomplete element set.".into());
        };
        let elements = sgp4::Elements::from_tle(name.clone(), a.as_bytes(), b.as_bytes())
            .map_err(|e| format!("Bad element set: {e}"))?;
        let constants = sgp4::Constants::from_elements(&elements).map_err(|e| e.to_string())?;
        out.push(Orbit {
            name: name.unwrap_or_else(|| format!("NORAD {}", elements.norad_id)),
            constants,
            epoch_unix_s: elements.datetime.and_utc().timestamp_millis() as f64 / 1000.0,
        });
        i += 2;
    }
    Ok(out)
}

/// Greenwich mean sidereal angle in radians.
fn gmst(unix_s: f64) -> f64 {
    let d = unix_s / 86_400.0 - 10_957.5;
    (280.460_618_37 + 360.985_647_366_29 * d).rem_euclid(360.0).to_radians()
}

/// Observer position in Earth-fixed kilometres, at sea level.
fn site(lat: f64, lon: f64) -> [f64; 3] {
    let n = WGS84_A / (1.0 - WGS84_E2 * lat.sin().powi(2)).sqrt();
    [n * lat.cos() * lon.cos(), n * lat.cos() * lon.sin(), n * (1.0 - WGS84_E2) * lat.sin()]
}

impl Orbit {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn age_days(&self, now: f64) -> f64 {
        (now - self.epoch_unix_s) / 86_400.0
    }

    /// Earth-fixed position, km.
    fn position(&self, unix_s: f64) -> Option<[f64; 3]> {
        let minutes = (unix_s - self.epoch_unix_s) / 60.0;
        let p = self.constants.propagate(sgp4::MinutesSinceEpoch(minutes)).ok()?.position;
        // TEME to Earth-fixed: rotate by sidereal angle (polar motion ignored).
        let (s, c) = gmst(unix_s).sin_cos();
        Some([c * p[0] + s * p[1], -s * p[0] + c * p[1], p[2]])
    }

    fn range_vector(&self, unix_s: f64, lat: f64, lon: f64) -> Option<([f64; 3], f64)> {
        let (p, o) = (self.position(unix_s)?, site(lat, lon));
        let r = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
        Some((r, (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt()))
    }

    pub fn look(&self, unix_s: f64, observer: (f64, f64)) -> Option<Look> {
        let (lat, lon) = (observer.0.to_radians(), observer.1.to_radians());
        let (r, range_km) = self.range_vector(unix_s, lat, lon)?;
        let east = -lon.sin() * r[0] + lon.cos() * r[1];
        let north = -lat.sin() * lon.cos() * r[0] - lat.sin() * lon.sin() * r[1] + lat.cos() * r[2];
        let up = lat.cos() * lon.cos() * r[0] + lat.cos() * lon.sin() * r[1] + lat.sin() * r[2];
        let later = self.range_vector(unix_s + 0.5, lat, lon)?.1;
        let earlier = self.range_vector(unix_s - 0.5, lat, lon)?.1;
        Some(Look {
            azimuth_deg: east.atan2(north).to_degrees().rem_euclid(360.0),
            elevation_deg: (up / range_km).asin().to_degrees(),
            range_km,
            range_rate_km_s: later - earlier,
        })
    }

    /// Passes above the horizon starting within `hours` of `from`, to about a second.
    pub fn passes(&self, from: f64, hours: f64, observer: (f64, f64)) -> Vec<Pass> {
        let elevation = |t: f64| self.look(t, observer).map_or(-90.0, |l| l.elevation_deg);
        let azimuth = |t: f64| self.look(t, observer).map_or(0.0, |l| l.azimuth_deg);
        let crossing = |mut lo: f64, mut hi: f64| {
            let rising = elevation(hi) > 0.0;
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                if (elevation(mid) > 0.0) == rising {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            hi
        };
        const STEP: f64 = 20.0;
        let end = from + hours.clamp(0.0, 240.0) * 3600.0;
        let mut out = Vec::new();
        let mut t = from;
        let mut aos: Option<f64> = (elevation(from) > 0.0).then_some(from);
        let mut peak = (from, -90.0);
        while t < end || aos.is_some() {
            let next = t + STEP;
            let e = elevation(next);
            if aos.is_none() && e > 0.0 {
                aos = Some(crossing(t, next));
                peak = (next, e);
            }
            if let Some(start) = aos {
                if e > peak.1 {
                    peak = (next, e);
                }
                // The second bound ends passes of satellites that never set.
                if e <= 0.0 || next - start > 86_400.0 {
                    let los = if e <= 0.0 { crossing(t, next) } else { next };
                    out.push(Pass {
                        aos_unix_s: start,
                        los_unix_s: los,
                        max_elevation_deg: peak.1,
                        aos_azimuth_deg: azimuth(start),
                        max_azimuth_deg: azimuth(peak.0),
                        los_azimuth_deg: azimuth(los),
                    });
                    aos = None;
                    peak = (next, -90.0);
                }
            }
            t = next;
            if out.len() >= 40 {
                break;
            }
        }
        out
    }

    pub fn summary(&self, now: f64, observer: (f64, f64), hours: f64) -> Satellite {
        let look = self.look(now, observer);
        Satellite {
            name: self.name.clone(),
            element_age_days: self.age_days(now),
            stale: self.age_days(now).abs() > STALE_DAYS,
            azimuth_deg: look.map(|l| l.azimuth_deg),
            elevation_deg: look.map(|l| l.elevation_deg),
            range_rate_km_s: look.map(|l| l.range_rate_km_s),
            passes: self.passes(now, hours, observer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The widely published ISS example set (2008 epoch).
    const ISS: &str = "ISS (ZARYA)\n\
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927\n\
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537\n";

    #[test]
    fn geometry_is_self_consistent() {
        // Not a comparison with another predictor; see docs/BLOCKERS.md.
        let orbit = &parse(ISS).unwrap()[0];
        let t0 = orbit.epoch_unix_s;
        let observer = (40.0, -75.0);
        // Ground track stays within the inclination; height is that of the ISS.
        let mut highest: f64 = 0.0;
        for k in 0..600 {
            let p = orbit.position(t0 + f64::from(k) * 10.0).unwrap();
            let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            assert!((6650.0..6800.0).contains(&r), "{r}");
            highest = highest.max((p[2] / r).asin().to_degrees().abs());
        }
        assert!((highest - 51.6).abs() < 0.3, "{highest}");
        // Directly beneath the satellite it is overhead.
        let p = orbit.position(t0).unwrap();
        // Geodetic latitude, which differs from geocentric by up to 0.2 degrees.
        let below = (
            (p[2] / (p[0].hypot(p[1]) * (1.0 - WGS84_E2))).atan().to_degrees(),
            p[1].atan2(p[0]).to_degrees(),
        );
        assert!(orbit.look(t0, below).unwrap().elevation_deg > 88.0);

        let passes = orbit.passes(t0, 24.0, observer);
        assert!((3..=10).contains(&passes.len()), "{}", passes.len());
        for pass in passes {
            let minutes = (pass.los_unix_s - pass.aos_unix_s) / 60.0;
            assert!((0.1..12.0).contains(&minutes), "{minutes}");
            assert!(orbit.look(pass.aos_unix_s, observer).unwrap().elevation_deg.abs() < 0.2);
            // Approaching at rise (received high), receding at set (received low).
            assert!(orbit.look(pass.aos_unix_s, observer).unwrap().downlink_hz(145e6) > 145e6);
            assert!(orbit.look(pass.los_unix_s, observer).unwrap().downlink_hz(145e6) < 145e6);
        }
        assert!(parse("1 garbage\n2 garbage").is_err());
    }
}
