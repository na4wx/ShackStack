//! The radio's own antenna selector and internal tuner, written from the
//! makers' command formats and **not tried on any radio**. Nothing here keys:
//! the "start tuning" forms of these commands (Kenwood `AC..1`, Yaesu
//! `AC002`, Icom `1C 01 02`) are never sent.

use crate::{ascii, civ, civ_set, send, Port, Protocol};

const IC_7610: u8 = 0x98;
const IC_9700: u8 = 0xA2;

/// Antenna sockets that can be chosen; 0 if this program cannot choose.
pub fn antennas(protocol: Protocol) -> u8 {
    match protocol {
        Protocol::CiV(IC_7610) | Protocol::Kenwood | Protocol::KenwoodTs2000 | Protocol::Elecraft => 2,
        _ => 0,
    }
}

/// Whether the internal tuner can be switched in and out.
pub fn has_tuner(protocol: Protocol) -> bool {
    match protocol {
        Protocol::CiV(address) => address != IC_9700,
        Protocol::Kenwood | Protocol::KenwoodTs2000 | Protocol::Yaesu => true,
        Protocol::Elecraft | Protocol::YaesuClassic => false,
    }
}

fn unsupported() -> String {
    "this radio's antenna or tuner cannot be set from here".into()
}

/// The antenna socket in use, 1 or 2.
pub fn read_antenna(port: &mut dyn Port, protocol: Protocol) -> Result<u8, String> {
    if antennas(protocol) == 0 {
        return Err(unsupported());
    }
    let number = match protocol {
        Protocol::CiV(address) => civ(port, address, &[0x12])?.and_then(|d| d.first().map(|&b| b + 1)),
        _ => ascii(port, "AN;", "AN")?.bytes().next().map(|b| b.wrapping_sub(b'0')),
    };
    number.filter(|n| (1..=2).contains(n)).ok_or_else(|| "the radio did not report its antenna".into())
}

pub fn set_antenna(port: &mut dyn Port, protocol: Protocol, number: u8) -> Result<(), String> {
    if number == 0 || number > antennas(protocol) {
        return Err(unsupported());
    }
    match protocol {
        Protocol::CiV(address) => {
            // The second byte is the receive-antenna switch; leave it as it is.
            let now = civ(port, address, &[0x12])?.ok_or_else(unsupported)?;
            let receive = now.get(1).copied().unwrap_or(0);
            civ_set(port, address, &[0x12, number - 1, receive])?;
        }
        Protocol::Elecraft => send(port, format!("AN{number};").as_bytes())?,
        _ => {
            // The TS-480 and TS-2000 take one digit; the TS-590 takes three, 9
            // meaning "no change". Anything else is not a format known here.
            match ascii(port, "AN;", "AN")?.len() {
                1 => send(port, format!("AN{number};").as_bytes())?,
                3 => send(port, format!("AN{number}99;").as_bytes())?,
                _ => return Err(unsupported()),
            }
        }
    }
    if read_antenna(port, protocol)? != number {
        return Err("the radio did not change antenna".into());
    }
    Ok(())
}

/// Whether the internal tuner is in the transmit path.
pub fn read_tuner(port: &mut dyn Port, protocol: Protocol) -> Result<bool, String> {
    if !has_tuner(protocol) {
        return Err(unsupported());
    }
    let state = match protocol {
        Protocol::CiV(address) => civ(port, address, &[0x1C, 0x01])?.and_then(|d| d.first().map(|&b| b != 0)),
        // `AC P1 P2 P3`: P2 is the transmit side (Kenwood), P3 on/off (Yaesu).
        Protocol::Yaesu => ascii(port, "AC;", "AC")?.as_bytes().get(2).map(|&b| b != b'0'),
        _ => ascii(port, "AC;", "AC")?.as_bytes().get(1).map(|&b| b == b'1'),
    };
    state.ok_or_else(|| "the radio did not report its tuner".into())
}

pub fn set_tuner(port: &mut dyn Port, protocol: Protocol, on: bool) -> Result<(), String> {
    if !has_tuner(protocol) {
        return Err(unsupported());
    }
    match protocol {
        Protocol::CiV(address) => civ_set(port, address, &[0x1C, 0x01, u8::from(on)])?,
        Protocol::Yaesu => send(port, if on { b"AC001;" } else { b"AC000;" })?,
        _ => send(port, if on { b"AC110;" } else { b"AC000;" })?,
    }
    if read_tuner(port, protocol)? != on {
        return Err("the radio did not change its tuner".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::{Read, Write};

    /// A Kenwood-style radio that remembers what it was told.
    struct Radio {
        antenna: String,
        tuner: String,
        pending: VecDeque<u8>,
        written: Vec<String>,
    }

    impl Read for Radio {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let Some(next) = self.pending.pop_front() else { return Ok(0) };
            buf[0] = next;
            Ok(1)
        }
    }

    impl Write for Radio {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let text = String::from_utf8_lossy(buf).into_owned();
            match text.as_str() {
                "AN;" => self.pending.extend(format!("AN{};", self.antenna).bytes()),
                "AC;" => self.pending.extend(format!("AC{};", self.tuner).bytes()),
                t if t.starts_with("AN") => self.antenna.replace_range(0..1, &t[2..3]),
                t if t.starts_with("AC") => self.tuner = t[2..5].into(),
                _ => {}
            }
            self.written.push(text);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn radio(antenna: &str) -> Radio {
        Radio { antenna: antenna.into(), tuner: "000".into(), pending: VecDeque::new(), written: Vec::new() }
    }

    #[test]
    fn switches_antenna_in_the_format_the_radio_answers_with() {
        for (now, expected) in [("1", "AN2;"), ("111", "AN299;")] {
            let mut r = radio(now);
            set_antenna(&mut r, Protocol::Kenwood, 2).unwrap();
            assert!(r.written.iter().any(|w| w == expected), "{:?}", r.written);
        }
        assert!(set_antenna(&mut radio("12"), Protocol::Kenwood, 2).is_err());
        assert!(set_antenna(&mut radio("1"), Protocol::Kenwood, 3).is_err());
        assert!(set_antenna(&mut radio("1"), Protocol::Yaesu, 1).is_err());
    }

    #[test]
    fn tuner_is_switched_without_ever_starting_a_tune() {
        for (protocol, on) in [(Protocol::Kenwood, "AC110;"), (Protocol::Yaesu, "AC001;")] {
            let mut r = radio("1");
            set_tuner(&mut r, protocol, true).unwrap();
            set_tuner(&mut r, protocol, false).unwrap();
            assert!(r.written.iter().any(|w| w == on));
            assert!(r.written.iter().all(|w| !["AC111;", "AC002;"].contains(&w.as_str())));
        }
        assert!(set_tuner(&mut radio("1"), Protocol::Elecraft, true).is_err());
    }

    #[test]
    fn civ_keeps_the_receive_antenna_setting() {
        struct Civ(u8, VecDeque<u8>, Vec<Vec<u8>>);
        impl Read for Civ {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(next) = self.1.pop_front() else { return Ok(0) };
                buf[0] = next;
                Ok(1)
            }
        }
        impl Write for Civ {
            fn write(&mut self, f: &[u8]) -> std::io::Result<usize> {
                match f[4..f.len() - 1] {
                    [0x12] => self.1.extend([0xFE, 0xFE, 0xE0, IC_7610, 0x12, self.0, 1, 0xFD]),
                    [0x12, n, _] => {
                        self.0 = n;
                        self.1.extend([0xFE, 0xFE, 0xE0, IC_7610, 0xFB, 0xFD]);
                    }
                    _ => {}
                }
                self.2.push(f.to_vec());
                Ok(f.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut r = Civ(0, VecDeque::new(), Vec::new());
        set_antenna(&mut r, Protocol::CiV(IC_7610), 2).unwrap();
        assert!(r.2.contains(&vec![0xFE, 0xFE, IC_7610, 0xE0, 0x12, 1, 1, 0xFD]));
    }
}
