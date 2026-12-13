//! A receive-only DX cluster telnet client. The only thing it ever sends is the
//! login callsign (and telnet refusals); it cannot post a spot or a message.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub spotter: String,
    pub frequency_hz: u64,
    pub call: String,
    pub comment: String,
    /// `HHMM` as given; cluster spots carry no date.
    pub time_utc: String,
    pub grid: Option<String>,
}

fn time_token(t: &str) -> Option<String> {
    let digits = t.strip_suffix('Z')?;
    (digits.len() == 4
        && digits.bytes().all(|b| b.is_ascii_digit())
        && &digits[..2] < "24"
        && &digits[2..] < "60")
        .then(|| digits.to_string())
}

/// Parses a live `DX de` line.
pub fn parse_spot(line: &str) -> Option<Spot> {
    let rest = line.trim_start().strip_prefix("DX de ")?;
    let (spotter, rest) = rest.split_once(':')?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let khz: f64 = words.first()?.parse().ok()?;
    let call = (*words.get(1)?).to_ascii_uppercase();
    if !(khz > 0.0 && khz < 1e9) {
        return None;
    }
    let time_at = words.iter().rposition(|w| time_token(w).is_some()).filter(|i| *i >= 2)?;
    Some(Spot {
        spotter: spotter.trim().to_ascii_uppercase(),
        frequency_hz: (khz * 1000.0).round() as u64,
        call,
        comment: words[2..time_at].join(" "),
        time_utc: time_token(words[time_at])?,
        grid: words.get(time_at + 1).filter(|g| g.len() == 4 || g.len() == 6).map(|g| g.to_string()),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Spot(Spot),
    /// Any other line, such as an announcement. Untrusted text: display only.
    Line(String),
}

pub struct Client {
    stream: TcpStream,
    call: String,
    buffer: Vec<u8>,
    /// Telnet command bytes not yet complete.
    command: Vec<u8>,
    logged_in: bool,
}

const IAC: u8 = 255;

impl Client {
    /// `call` is sent when the node asks for it. `poll` bounds each `next` call.
    pub fn connect(address: SocketAddr, call: &str, poll: Duration) -> Result<Client> {
        let call = call.trim().to_ascii_uppercase();
        if call.is_empty() || !call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'/') {
            return Err(Error::Invalid("Enter your callsign to log in to a cluster.".into()));
        }
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(20))?;
        stream.set_read_timeout(Some(poll))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        Ok(Client { stream, call, buffer: Vec::new(), command: Vec::new(), logged_in: false })
    }

    pub fn logged_in(&self) -> bool {
        self.logged_in
    }

    /// Strips telnet commands, refusing every option offered or requested.
    fn accept(&mut self, bytes: &[u8]) -> Result<()> {
        for &b in bytes {
            if self.command.is_empty() {
                match b {
                    IAC => self.command.push(b),
                    0 | b'\r' => {}
                    _ => self.buffer.push(b),
                }
                continue;
            }
            self.command.push(b);
            match self.command[1..] {
                // DO/DONT are refused with WONT, WILL/WONT with DONT.
                [253, option] => self.stream.write_all(&[IAC, 252, option])?,
                [251, option] => self.stream.write_all(&[IAC, 254, option])?,
                [252 | 254, _] => {}
                [251..=254] => continue,
                [IAC] => self.buffer.push(IAC),
                [250, ..] if !self.command.ends_with(&[IAC, 240]) && self.command.len() < 512 => continue,
                _ => {}
            }
            self.command.clear();
        }
        Ok(())
    }

    fn take_line(&mut self) -> Option<Event> {
        loop {
            let end = self.buffer.iter().position(|&b| b == b'\n')?;
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line: String = String::from_utf8_lossy(&line).chars().filter(|c| !c.is_control()).collect();
            if !line.trim().is_empty() {
                return Some(match parse_spot(&line) {
                    Some(spot) => Event::Spot(spot),
                    None => Event::Line(line),
                });
            }
        }
    }

    /// The next line, or `None` if nothing complete arrived within `poll`.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Event>> {
        loop {
            if let Some(event) = self.take_line() {
                return Ok(Some(event));
            }
            let mut chunk = [0; 2048];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Error::Io("The cluster closed the connection.".into())),
                Ok(n) => self.accept(&chunk[..n])?,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
            if self.buffer.len() > 65_536 {
                return Err(Error::Protocol("A cluster line is far too long.".into()));
            }
            // The login prompt has no line ending.
            if !self.logged_in {
                let start = self.buffer.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
                let prompt = String::from_utf8_lossy(&self.buffer[start..]).trim_end().to_ascii_lowercase();
                if (prompt.ends_with(':') || prompt.ends_with('>'))
                    && (prompt.contains("call") || prompt.contains("login"))
                {
                    self.stream.write_all(format!("{}\r\n", self.call).as_bytes())?;
                    self.buffer.truncate(start);
                    self.logged_in = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{read_line, serve};

    const LINE: &str = "DX de N0CALL-#:  14025.3  N0CALL/2     CW 12 dB 25 WPM CQ           1234Z EM48";

    #[test]
    fn parses_spots() {
        let s = parse_spot(LINE).unwrap();
        assert_eq!(
            (s.spotter.as_str(), s.frequency_hz, s.call.as_str()),
            ("N0CALL-#", 14_025_300, "N0CALL/2")
        );
        assert_eq!(
            (s.comment.as_str(), s.time_utc.as_str(), s.grid.as_deref()),
            ("CW 12 dB 25 WPM CQ", "1234", Some("EM48"))
        );
        assert!(parse_spot("DX de N0CALL: nothing").is_none());
        assert!(parse_spot("To ALL de N0CALL: 14025 test 1234Z").is_none());
    }

    #[test]
    fn logs_in_and_reads_spots() {
        let (address, server) = serve(|mut s| {
            s.write_all(&[IAC, 253, 1]).unwrap();
            s.write_all(b"Welcome\r\nPlease enter your call: ").unwrap();
            let mut refusal = [0; 3];
            s.read_exact(&mut refusal).unwrap();
            let login = read_line(&mut s);
            s.write_all(format!("{LINE}\r\n").as_bytes()).unwrap();
            (refusal, login)
        });
        let mut client = Client::connect(address, "n0call", Duration::from_secs(2)).unwrap();
        assert_eq!(client.next().unwrap(), Some(Event::Line("Welcome".into())));
        assert!(matches!(client.next().unwrap(), Some(Event::Spot(_))));
        assert!(client.logged_in());
        let (refusal, login) = server.join().unwrap();
        assert_eq!((refusal, login.as_str()), ([IAC, 252, 1], "N0CALL\r\n"));
        assert!(Client::connect(address, "bad call", Duration::from_secs(1)).is_err());
    }
}
