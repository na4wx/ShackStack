//! Clients for the operator's own `ampctld` (amplifier) and `rigctld` (antenna
//! switch, through its antenna commands), using Hamlib's extended response
//! protocol, where every reply ends in an `RPRT` line. Written from memory of
//! that protocol and **not tried against either daemon**. Nothing here keys.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::{Error, Result};

/// Hamlib `powerstat_t` values.
const STANDBY: u8 = 2;
const OPERATE: u8 = 4;

pub struct Daemon {
    reader: BufReader<TcpStream>,
}

impl Daemon {
    pub fn connect(address: SocketAddr) -> Result<Daemon> {
        let timeout = Duration::from_secs(2);
        let stream = TcpStream::connect_timeout(&address, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Daemon { reader: BufReader::new(stream) })
    }

    /// The reply's lines before `RPRT 0`; a non-zero report is [`Error::Rejected`].
    fn ask(&mut self, command: &str) -> Result<Vec<String>> {
        self.reader.get_mut().write_all(format!("+\\{command}\n").as_bytes())?;
        let mut lines = Vec::new();
        for _ in 0..32 {
            let mut line = String::new();
            if (&mut self.reader).take(256).read_line(&mut line)? == 0 {
                return Err(Error::Io("The daemon closed the connection.".into()));
            }
            match line.trim().strip_prefix("RPRT ") {
                Some("0") => return Ok(lines),
                Some(code) => return Err(Error::Rejected(format!("Hamlib error {code}."))),
                None => lines.push(line.trim().to_string()),
            }
        }
        Err(Error::Protocol("The reply has no RPRT line.".into()))
    }

    /// The single value of a reply; the first line echoes the command.
    fn value(&mut self, command: &str) -> Result<String> {
        let lines = self.ask(command)?;
        if lines.len() < 2 {
            return Err(Error::Protocol(format!("No value for {command}.")));
        }
        let last = &lines[lines.len() - 1];
        Ok(last.rsplit_once(": ").map_or(last.as_str(), |v| v.1).trim().to_string())
    }

    /// `None` when the amplifier does not offer the reading; a broken link is
    /// an error.
    fn optional(&mut self, command: &str) -> Result<Option<String>> {
        match self.value(command) {
            Ok(v) => Ok(Some(v)),
            Err(Error::Rejected(_) | Error::Protocol(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// An amplifier level such as `SWR` or `PWRFORWARD`.
    pub fn level(&mut self, name: &str) -> Result<Option<f32>> {
        let text = self.optional(&format!("get_level {name}"))?;
        Ok(text.and_then(|t| t.parse().ok()).filter(|v: &f32| v.is_finite()))
    }

    /// The amplifier's fault text, empty when it reports none.
    pub fn fault(&mut self) -> Result<Option<String>> {
        let text = self.optional("get_level FAULT")?;
        Ok(text.map(|t| match t.to_ascii_lowercase().as_str() {
            "0" | "none" | "no fault" | "ok" => String::new(),
            _ => t.chars().take(80).collect(),
        }))
    }

    pub fn power(&mut self) -> Result<Option<String>> {
        let text = self.optional("get_powerstat")?;
        Ok(text.and_then(|t| {
            let name = match t.parse::<u8>().ok()? {
                0 => "off",
                1 => "on",
                STANDBY => "standby",
                OPERATE => "operate",
                _ => return None,
            };
            Some(name.to_string())
        }))
    }

    pub fn set_operate(&mut self, operate: bool) -> Result<()> {
        let state = if operate { OPERATE } else { STANDBY };
        self.ask(&format!("set_powerstat {state}")).map(drop)
    }

    /// The antenna `rigctld` reports, numbered from 1.
    pub fn antenna(&mut self) -> Result<u8> {
        let lines = self.ask("get_ant 0")?;
        let text = lines.iter().find_map(|l| l.strip_prefix("AntCurr:")).map(str::trim);
        let text = text.ok_or_else(|| Error::Protocol("No current antenna in the reply.".into()))?;
        let digits = text.trim_start_matches(|c: char| !c.is_ascii_digit());
        digits
            .parse()
            .ok()
            .filter(|n| (1..=8).contains(n))
            .ok_or_else(|| Error::Protocol(format!("Unreadable antenna {text:.20}")))
    }

    pub fn set_antenna(&mut self, number: u8) -> Result<()> {
        if !(1..=8).contains(&number) {
            return Err(Error::Invalid("Switch positions are 1 to 8.".into()));
        }
        self.ask(&format!("set_ant {number} 0")).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{read_line, serve};

    #[test]
    fn talks_to_a_fake_daemon() {
        let replies = [
            "get_level: SWR\n1.5\nRPRT 0\n",
            "get_level: PWRFORWARD\nRPRT -11\n",
            "get_powerstat:\nPower Status: 4\nRPRT 0\n",
            "get_ant: 0\nAntCurr: ANT2\nOption: 0\nRPRT 0\n",
            "set_ant: 3 0\nRPRT 0\n",
            "set_powerstat: 2\nRPRT -1\n",
        ];
        let (address, server) = serve(move |mut s| {
            replies.map(|reply| {
                let seen = read_line(&mut s);
                s.write_all(reply.as_bytes()).unwrap();
                seen
            })
        });
        let mut d = Daemon::connect(address).unwrap();
        assert_eq!(d.level("SWR").unwrap(), Some(1.5));
        assert_eq!(d.level("PWRFORWARD").unwrap(), None);
        assert_eq!(d.power().unwrap().as_deref(), Some("operate"));
        assert_eq!(d.antenna().unwrap(), 2);
        d.set_antenna(3).unwrap();
        assert!(matches!(d.set_operate(false), Err(Error::Rejected(_))));
        let seen = server.join().unwrap();
        assert_eq!(seen[0], "+\\get_level SWR\n");
        assert_eq!(seen[4], "+\\set_ant 3 0\n");
        assert_eq!(seen[5], "+\\set_powerstat 2\n");
        assert!(d.level("SWR").is_err(), "a closed link is not an absent reading");
    }
}
