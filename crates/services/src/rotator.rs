//! A client for the operator's own `rotctld` daemon (Hamlib network protocol).
//! Nothing moves unless `move_to` is called, and every target is held to the
//! configured mechanical limits.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Azimuth travel, for example 0..450 or -180..180.
    pub azimuth_min: f64,
    pub azimuth_max: f64,
    pub elevation_min: f64,
    pub elevation_max: f64,
}

impl Default for Limits {
    /// Azimuth only, no overlap.
    fn default() -> Self {
        Limits { azimuth_min: 0.0, azimuth_max: 360.0, elevation_min: 0.0, elevation_max: 0.0 }
    }
}

impl Limits {
    /// The position to command for a bearing: the equivalent azimuth within
    /// travel nearest to `current`, and the elevation if it is within limits.
    pub fn target(&self, azimuth: f64, elevation: f64, current: f64) -> Result<(f64, f64)> {
        if !azimuth.is_finite() || !elevation.is_finite() {
            return Err(Error::Invalid("The bearing is not a number.".into()));
        }
        if !(self.elevation_min..=self.elevation_max).contains(&elevation) {
            return Err(Error::Invalid(format!("Elevation {elevation:.0} is outside the rotator limits.")));
        }
        (-3..=3)
            .map(|turn| azimuth.rem_euclid(360.0) + f64::from(turn) * 360.0)
            .filter(|a| (self.azimuth_min..=self.azimuth_max).contains(a))
            .min_by(|a, b| (a - current).abs().total_cmp(&(b - current).abs()))
            .map(|a| (a, elevation))
            .ok_or_else(|| Error::Invalid(format!("Azimuth {azimuth:.0} is outside the rotator limits.")))
    }
}

pub struct Rotator {
    reader: BufReader<TcpStream>,
    pub limits: Limits,
}

impl Rotator {
    pub fn connect(address: SocketAddr, limits: Limits) -> Result<Rotator> {
        let timeout = Duration::from_secs(3);
        let stream = TcpStream::connect_timeout(&address, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Rotator { reader: BufReader::new(stream), limits })
    }

    fn line(&mut self) -> Result<String> {
        let mut line = String::new();
        if (&mut self.reader).take(256).read_line(&mut line)? == 0 {
            return Err(Error::Io("rotctld closed the connection.".into()));
        }
        Ok(line.trim().to_string())
    }

    fn report(line: &str) -> Result<()> {
        match line.strip_prefix("RPRT ").map(str::trim) {
            Some("0") => Ok(()),
            Some(code) => Err(Error::Rejected(format!("rotctld error {code}."))),
            None => Err(Error::Protocol(format!("Expected RPRT, got {line:.40}"))),
        }
    }

    fn command(&mut self, text: &str) -> Result<()> {
        self.reader.get_mut().write_all(text.as_bytes())?;
        let line = self.line()?;
        Self::report(&line)
    }

    /// Azimuth and elevation as the daemon reads them.
    pub fn position(&mut self) -> Result<(f64, f64)> {
        self.reader.get_mut().write_all(b"p\n")?;
        let first = self.line()?;
        if first.starts_with("RPRT") {
            Self::report(&first)?;
        }
        let parse = |s: &str| s.parse::<f64>().map_err(|_| Error::Protocol(format!("Bad position {s:.40}")));
        let azimuth = parse(&first)?;
        let elevation = parse(&self.line()?)?;
        Ok((azimuth, elevation))
    }

    /// Reads the position, then commands the move. Returns the commanded target.
    pub fn move_to(&mut self, azimuth: f64, elevation: f64) -> Result<(f64, f64)> {
        let (current, _) = self.position()?;
        let (az, el) = self.limits.target(azimuth, elevation, current)?;
        self.command(&format!("P {az:.1} {el:.1}\n"))?;
        Ok((az, el))
    }

    pub fn stop(&mut self) -> Result<()> {
        self.command("S\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{read_line, serve};

    #[test]
    fn obeys_limits() {
        let l = Limits { azimuth_min: 0.0, azimuth_max: 450.0, ..Limits::default() };
        assert_eq!(l.target(20.0, 0.0, 400.0).unwrap().0, 380.0);
        assert_eq!(l.target(20.0, 0.0, 10.0).unwrap().0, 20.0);
        assert!(l.target(20.0, 5.0, 0.0).is_err());
        let narrow = Limits { azimuth_min: 90.0, azimuth_max: 270.0, ..Limits::default() };
        assert!(narrow.target(0.0, 0.0, 100.0).is_err());
        assert!(narrow.target(f64::NAN, 0.0, 100.0).is_err());
    }

    #[test]
    fn talks_to_a_fake_rotctld() {
        let (address, server) = serve(|mut s| {
            let mut seen = Vec::new();
            for reply in ["10.0\n0.0\n", "10.0\n0.0\n", "RPRT 0\n", "RPRT -1\n"] {
                seen.push(read_line(&mut s));
                s.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        let mut r = Rotator::connect(address, Limits::default()).unwrap();
        assert_eq!(r.position().unwrap(), (10.0, 0.0));
        assert_eq!(r.move_to(-90.0, 0.0).unwrap(), (270.0, 0.0));
        assert!(matches!(r.stop(), Err(Error::Rejected(_))));
        assert_eq!(server.join().unwrap(), ["p\n", "p\n", "P 270.0 0.0\n", "S\n"]);
    }
}
