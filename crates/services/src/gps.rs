//! Position and time from a GPS receiver: NMEA 0183 sentences (the caller reads
//! the port) or a `gpsd` daemon. Nothing sets the host clock.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde_json::Value;

use crate::{Error, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fix {
    /// Degrees north and east; `None` without a position fix.
    pub position: Option<(f64, f64)>,
    pub altitude_m: Option<f64>,
    /// Only when the sentence carries a date as well as a time.
    pub time: Option<DateTime<Utc>>,
    pub satellites: Option<u8>,
}

/// Six-character Maidenhead locator.
pub fn grid(latitude: f64, longitude: f64) -> Option<String> {
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return None;
    }
    let lon = (longitude + 180.0).min(359.999_999);
    let lat = (latitude + 90.0).min(179.999_999);
    let c = |base: u8, n: f64| (base + n as u8) as char;
    Some(
        [
            c(b'A', lon / 20.0),
            c(b'A', lat / 10.0),
            c(b'0', lon % 20.0 / 2.0),
            c(b'0', lat % 10.0),
            c(b'a', lon % 2.0 * 12.0),
            c(b'a', lat % 1.0 * 24.0),
        ]
        .iter()
        .collect(),
    )
}

/// `ddmm.mmm` plus hemisphere.
fn angle(value: &str, hemisphere: &str, limit: f64) -> Option<f64> {
    let raw: f64 = value.parse().ok()?;
    let degrees = (raw / 100.0).floor();
    let minutes = raw - degrees * 100.0;
    let out = degrees + minutes / 60.0;
    let sign = match hemisphere {
        "N" | "E" => 1.0,
        "S" | "W" => -1.0,
        _ => return None,
    };
    (minutes < 60.0 && (0.0..=limit).contains(&out)).then_some(sign * out)
}

fn position(f: &[&str]) -> Option<(f64, f64)> {
    Some((angle(f.first()?, f.get(1)?, 90.0)?, angle(f.get(2)?, f.get(3)?, 180.0)?))
}

fn clock(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H%M%S%.f").ok()
}

/// Reads a GGA, RMC, GLL or ZDA sentence. `None` for other sentences or a bad
/// or missing checksum.
pub fn nmea(sentence: &str) -> Option<Fix> {
    let body = sentence.trim().strip_prefix('$')?;
    let (body, checksum) = body.split_once('*')?;
    if body.bytes().fold(0, |a, b| a ^ b) != u8::from_str_radix(checksum, 16).ok()? {
        return None;
    }
    let f: Vec<&str> = body.split(',').collect();
    let kind = f.first()?.get(2..)?;
    let mut fix = Fix::default();
    match kind {
        "GGA" if f.len() >= 10 => {
            fix.satellites = f[7].parse().ok();
            if f[6] != "0" && !f[6].is_empty() {
                fix.position = position(&f[2..6]);
                fix.altitude_m = f[9].parse().ok();
            }
        }
        "RMC" if f.len() >= 10 => {
            if f[2] == "A" {
                fix.position = position(&f[3..7]);
                let date = NaiveDate::parse_from_str(f[9], "%d%m%y").ok();
                fix.time = date.zip(clock(f[1])).map(|(d, t)| d.and_time(t).and_utc());
            }
        }
        "GLL" if f.len() >= 7 => {
            if f[6] == "A" {
                fix.position = position(&f[1..5]);
            }
        }
        "ZDA" if f.len() >= 5 => {
            let date = NaiveDate::from_ymd_opt(f[4].parse().ok()?, f[3].parse().ok()?, f[2].parse().ok()?);
            fix.time = date.zip(clock(f[1])).map(|(d, t)| d.and_time(t).and_utc());
        }
        _ => return None,
    }
    Some(fix)
}

/// Reads one gpsd JSON report; only `TPV` carries a fix.
pub fn gpsd_report(line: &str) -> Option<Fix> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("class")?.as_str()? != "TPV" {
        return None;
    }
    let mode = v.get("mode").and_then(Value::as_u64).unwrap_or(0);
    let number = |k: &str| v.get(k).and_then(Value::as_f64);
    Some(Fix {
        position: number("lat").zip(number("lon")).filter(|_| mode >= 2),
        altitude_m: number("altMSL").or_else(|| number("alt")).filter(|_| mode >= 3),
        time: v
            .get("time")
            .and_then(Value::as_str)
            .filter(|_| mode >= 2)
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.with_timezone(&Utc)),
        satellites: None,
    })
}

pub struct Gpsd {
    reader: BufReader<TcpStream>,
    line: Vec<u8>,
}

impl Gpsd {
    /// Connects and asks gpsd to stream JSON.
    pub fn connect(address: SocketAddr, poll: Duration) -> Result<Gpsd> {
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
        stream.set_read_timeout(Some(poll))?;
        stream.write_all(b"?WATCH={\"enable\":true,\"json\":true};\n")?;
        Ok(Gpsd { reader: BufReader::new(stream), line: Vec::new() })
    }

    /// The next fix report, or `None` if none arrived within the poll time.
    pub fn next_fix(&mut self) -> Result<Option<Fix>> {
        loop {
            match (&mut self.reader).take(65_536).read_until(b'\n', &mut self.line) {
                Ok(0) => return Err(Error::Io("gpsd closed the connection.".into())),
                Ok(_) => {}
                Err(e)
                    if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(e.into()),
            }
            let fix = gpsd_report(&String::from_utf8_lossy(&self.line));
            self.line.clear();
            if fix.is_some() {
                return Ok(fix);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{read_line, serve};

    #[test]
    fn parses_nmea() {
        // The well-known example sentences from the NMEA format descriptions.
        let gga = nmea("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47").unwrap();
        let (lat, lon) = gga.position.unwrap();
        assert!((lat - 48.1173).abs() < 1e-4 && (lon - 11.516_67).abs() < 1e-4);
        assert_eq!((gga.altitude_m, gga.satellites, gga.time), (Some(545.4), Some(8), None));
        let rmc = nmea("$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A").unwrap();
        assert_eq!(rmc.time.unwrap().to_rfc3339(), "1994-03-23T12:35:19+00:00");
        assert!(nmea("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*48").is_none());
        assert!(nmea("$GPGSV,1*4B").is_none());
        assert_eq!(grid(48.1173, 11.5167).as_deref(), Some("JN58sc"));
        assert_eq!(grid(90.0, 180.0).as_deref(), Some("RR99xx"));
        assert_eq!(grid(91.0, 0.0), None);
    }

    #[test]
    fn reads_a_fake_gpsd() {
        let (address, server) = serve(|mut s| {
            let watch = read_line(&mut s);
            s.write_all(b"{\"class\":\"VERSION\"}\n{\"class\":\"TPV\",\"mode\":3,\"lat\":38.5,\"lon\":-90.5,\"altMSL\":150,\"time\":\"2026-12-13T12:00:00.000Z\"}\n").unwrap();
            watch
        });
        let mut gps = Gpsd::connect(address, Duration::from_secs(2)).unwrap();
        let fix = gps.next_fix().unwrap().unwrap();
        assert_eq!(fix.position, Some((38.5, -90.5)));
        assert!(fix.time.is_some());
        assert!(server.join().unwrap().starts_with("?WATCH="));
        assert_eq!(gpsd_report(r#"{"class":"TPV","mode":1,"lat":1,"lon":2}"#).unwrap().position, None);
    }
}
