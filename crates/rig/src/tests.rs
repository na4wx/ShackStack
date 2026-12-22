use super::*;
use std::collections::VecDeque;

/// Answers each exact query with scripted bytes and records what was written.
struct Fake {
    script: Vec<(Vec<u8>, Vec<u8>)>,
    pending: VecDeque<u8>,
    written: Vec<Vec<u8>>,
}

impl Fake {
    fn new(script: &[(&[u8], &[u8])]) -> Self {
        let script = script.iter().map(|(q, r)| (q.to_vec(), r.to_vec())).collect();
        Self { script, pending: VecDeque::new(), written: Vec::new() }
    }
}

impl Read for Fake {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(next) = self.pending.pop_front() else { return Ok(0) };
        buf[0] = next;
        Ok(1)
    }
}

impl Write for Fake {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.push(buf.to_vec());
        if let Some((_, reply)) = self.script.iter().find(|(q, _)| q == buf) {
            self.pending.extend(reply);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn reading(dial_hz: u64, mode: &str, ptt: Option<bool>) -> Reading {
    Reading { dial_hz, mode: mode.into(), ptt }
}

#[test]
fn kenwood_status_skips_unsolicited_reports() {
    let status = b"FA00007000000;IF00014074000     +000000000020000000 ;";
    let mut radio = Fake::new(&[(b"IF;", status)]);
    assert_eq!(read(&mut radio, Protocol::Kenwood).unwrap(), reading(14_074_000, "USB", Some(false)));
    assert_eq!(radio.written, [b"IF;".to_vec()]);
}

#[test]
fn yaesu_frequency_and_mode() {
    let mut radio = Fake::new(&[(b"FA;", b"FA014074000;"), (b"MD0;", b"MD0C;")]);
    assert_eq!(read(&mut radio, Protocol::Yaesu).unwrap(), reading(14_074_000, "PKTUSB", None));
    assert_eq!(radio.written, [b"FA;".to_vec(), b"MD0;".to_vec()]);
}

#[test]
fn classic_yaesu_five_byte_status() {
    let query: &[u8] = &[0, 0, 0, 0, 3];
    let mut radio = Fake::new(&[(query, &[0x01, 0x40, 0x74, 0x00, 0x01])]);
    assert_eq!(read(&mut radio, Protocol::YaesuClassic).unwrap(), reading(14_074_000, "USB", None));
    assert_eq!(radio.written, [query.to_vec()]);
}

#[test]
fn civ_ignores_echo_and_broadcasts() {
    let freq: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x03, 0xFD];
    let mode: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x04, 0xFD];
    let ptt: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x1C, 0x00, 0xFD];
    // Echo, a transceive broadcast addressed to 00, then the answer.
    let mut answer = freq.to_vec();
    answer.extend([0xFE, 0xFE, 0x00, 0x94, 0x00, 0, 0, 0, 7, 0, 0xFD]);
    answer.extend([0xFE, 0xFE, 0xE0, 0x94, 0x03, 0x00, 0x40, 0x07, 0x14, 0x00, 0xFD]);
    let mut radio = Fake::new(&[
        (freq, &answer),
        (mode, &[0xFE, 0xFE, 0xE0, 0x94, 0x04, 0x01, 0x01, 0xFD]),
        (ptt, &[0xFE, 0xFE, 0xE0, 0x94, 0xFA, 0xFD]),
    ]);
    assert_eq!(read(&mut radio, Protocol::CiV(0x94)).unwrap(), reading(14_074_000, "USB", None));
    assert_eq!(radio.written, [freq.to_vec(), mode.to_vec(), ptt.to_vec()]);
}

#[test]
fn silence_and_garbage_are_errors_not_readings() {
    for model in MODELS {
        assert!(read(&mut Fake::new(&[]), model.protocol).is_err(), "{}", model.id);
        let mut noise = Fake::new(&[]);
        noise.pending.extend([0xFFu8; 2000]);
        assert!(read(&mut noise, model.protocol).is_err(), "{}", model.id);
    }
    let mut short = Fake::new(&[(b"IF;", b"IF0001;")]);
    assert!(read(&mut short, Protocol::Kenwood).is_err());
}

#[test]
fn keying_uses_the_data_input() {
    let sent = |protocol, on| {
        let mut radio = Fake::new(&[]);
        set_ptt(&mut radio, protocol, on).map(|()| radio.written.concat())
    };
    assert_eq!(sent(Protocol::Kenwood, true).unwrap(), b"TX1;");
    assert_eq!(sent(Protocol::Kenwood, false).unwrap(), b"RX;");
    assert_eq!(sent(Protocol::Elecraft, true).unwrap(), b"TX;");
    assert_eq!(sent(Protocol::Yaesu, true).unwrap(), b"TX1;");
    assert_eq!(sent(Protocol::Yaesu, false).unwrap(), b"TX0;");
    assert_eq!(sent(Protocol::CiV(0x94), true).unwrap(), [0xFE, 0xFE, 0x94, 0xE0, 0x1C, 0x00, 1, 0xFD]);
    // The TS-2000's TX1 is its sub receiver's side.
    assert_eq!(sent(Protocol::KenwoodTs2000, true).unwrap(), b"TX;");
    assert_eq!(sent(Protocol::YaesuClassic, true).unwrap(), [0, 0, 0, 0, 0x08]);
    assert_eq!(sent(Protocol::YaesuClassic, false).unwrap(), [0, 0, 0, 0, 0x88]);
}

use crate::control::*;

#[test]
fn tuning_writes_each_familys_format_and_is_read_back() {
    let status: &[u8] = b"IF00014074000     +000000000020000000 ;";
    let mut radio = Fake::new(&[(b"IF;", status)]);
    set_frequency(&mut radio, Protocol::Kenwood, 14_074_000).unwrap();
    assert_eq!(radio.written[0], b"FA00014074000;");
    let mut radio = Fake::new(&[(b"IF;", status)]);
    assert!(set_frequency(&mut radio, Protocol::Kenwood, 7_074_000).is_err(), "unchanged is an error");

    let mut radio = Fake::new(&[(b"FA;", b"FA014074000;"), (b"MD0;", b"MD0C;")]);
    set_mode(&mut radio, Protocol::Yaesu, Mode::DataUsb).unwrap();
    assert_eq!(radio.written[0], b"MD0C;");

    let ack: &[u8] = &[0xFE, 0xFE, 0xE0, 0x94, 0xFB, 0xFD];
    let set: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x05, 0x00, 0x40, 0x07, 0x14, 0x00, 0xFD];
    let freq: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x03, 0xFD];
    let mode: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x04, 0xFD];
    let ptt: &[u8] = &[0xFE, 0xFE, 0x94, 0xE0, 0x1C, 0x00, 0xFD];
    let mut radio = Fake::new(&[
        (set, ack),
        (freq, &[0xFE, 0xFE, 0xE0, 0x94, 0x03, 0x00, 0x40, 0x07, 0x14, 0x00, 0xFD]),
        (mode, &[0xFE, 0xFE, 0xE0, 0x94, 0x04, 0x01, 0x01, 0xFD]),
        (ptt, &[0xFE, 0xFE, 0xE0, 0x94, 0xFA, 0xFD]),
    ]);
    set_frequency(&mut radio, Protocol::CiV(0x94), 14_074_000).unwrap();
}

#[test]
fn repeater_settings_say_what_they_cannot_do() {
    let repeater = Repeater {
        shift: Shift::Minus,
        offset_hz: 600_000,
        tone: Tone::Encode,
        tone_dhz: 1000,
        dcs_code: 23,
    };
    let mut radio = Fake::new(&[]);
    assert!(set_repeater(&mut radio, Protocol::Kenwood, &repeater).is_err());
    assert!(radio.written.is_empty());

    let mut radio = Fake::new(&[(b"CT0;", b"CT02;")]);
    assert!(set_repeater(&mut radio, Protocol::Yaesu, &repeater).unwrap().is_some());
    assert_eq!(radio.written.concat(), b"OS02;CN00012;CT02;CT0;");

    let mut radio = Fake::new(&[]);
    set_repeater(&mut radio, Protocol::YaesuClassic, &repeater).unwrap();
    assert_eq!(radio.written[0], [0x09, 0, 0, 0, 0x09]);
    assert_eq!(radio.written[1], [0x00, 0x06, 0x00, 0x00, 0xF9]);
    assert_eq!(radio.written[2], [0x10, 0x00, 0x10, 0x00, 0x0B]);

    let odd = Repeater { tone_dhz: 1001, ..repeater };
    assert!(set_repeater(&mut Fake::new(&[]), Protocol::Yaesu, &odd).is_err());
}

/// A radio that keeps each ASCII setting and answers queries with it.
struct Memory {
    held: std::collections::HashMap<String, String>,
    pending: VecDeque<u8>,
    written: String,
}

impl Read for Memory {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(next) = self.pending.pop_front() else { return Ok(0) };
        buf[0] = next;
        Ok(1)
    }
}

impl Write for Memory {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf).into_owned();
        self.written.push_str(&text);
        let command = text.trim_end_matches(';');
        let (name, value) = command.split_at(2);
        if value.is_empty() {
            let held = self.held.get(name).cloned().unwrap_or_default();
            self.pending.extend(format!("{name}{held};").into_bytes());
        } else {
            self.held.insert(name.into(), value.into());
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn memory() -> Memory {
    Memory { held: Default::default(), pending: VecDeque::new(), written: String::new() }
}

fn fm(shift: Shift, tone: Tone) -> Repeater {
    Repeater { shift, offset_hz: 600_000, tone, tone_dhz: 1000, dcs_code: 754 }
}

#[test]
fn kenwood_tones_use_each_models_numbering_and_are_read_back() {
    let mut radio = memory();
    set_repeater(&mut radio, Protocol::Kenwood, &fm(Shift::Simplex, Tone::Encode)).unwrap();
    assert_eq!(radio.written, "TO0;TO;CT0;CT;TN12;TN;TO1;TO;");
    let mut radio = memory();
    set_repeater(&mut radio, Protocol::Kenwood, &fm(Shift::Simplex, Tone::Squelch)).unwrap();
    assert!(radio.written.ends_with("CN12;CN;CT1;CT;"));

    let mut radio = memory();
    set_repeater(&mut radio, Protocol::KenwoodTs2000, &fm(Shift::Minus, Tone::Encode)).unwrap();
    assert_eq!(radio.written, "OS2;OS;OF000600000;OF;TO0;TO;CT0;CT;DQ0;DQ;TN12;TN;TO1;TO;");
    let mut radio = memory();
    set_repeater(&mut radio, Protocol::KenwoodTs2000, &fm(Shift::Plus, Tone::DcsSquelch)).unwrap();
    assert!(radio.written.ends_with("QC103;QC;DQ1;DQ;"), "{}", radio.written);

    // A radio that ignores the setting is an error.
    let mut silent = Fake::new(&[(b"TO;", b"TO1;")]);
    assert!(set_repeater(&mut silent, Protocol::Kenwood, &fm(Shift::Simplex, Tone::Off)).is_err());
}

#[test]
fn what_a_radio_cannot_do_is_refused_before_anything_is_written() {
    let refused = [
        (Protocol::Elecraft, fm(Shift::Simplex, Tone::Encode)),
        (Protocol::Kenwood, fm(Shift::Plus, Tone::Off)),
        (Protocol::Kenwood, fm(Shift::Simplex, Tone::DcsSquelch)),
        (Protocol::KenwoodTs2000, fm(Shift::Simplex, Tone::DcsEncode)),
        (Protocol::CiV(0x94), fm(Shift::Simplex, Tone::DcsSquelch)),
        (Protocol::Yaesu, Repeater { dcs_code: 24, ..fm(Shift::Simplex, Tone::DcsSquelch) }),
        // 69.3 Hz is not in the TS-2000's list.
        (Protocol::KenwoodTs2000, Repeater { tone_dhz: 693, ..fm(Shift::Simplex, Tone::Encode) }),
    ];
    for (protocol, settings) in refused {
        let mut radio = Fake::new(&[]);
        assert!(set_repeater(&mut radio, protocol, &settings).is_err(), "{protocol:?} {settings:?}");
        assert!(radio.written.is_empty(), "{protocol:?}");
    }
}

#[test]
fn dcs_formats_for_yaesu_and_icom() {
    let mut radio = Fake::new(&[(b"CT0;", b"CT03;")]);
    set_repeater(&mut radio, Protocol::Yaesu, &fm(Shift::Simplex, Tone::DcsSquelch)).unwrap();
    assert_eq!(radio.written.concat(), b"OS00;CN01103;CT03;CT0;");

    let mut radio = Fake::new(&[]);
    set_repeater(&mut radio, Protocol::YaesuClassic, &fm(Shift::Simplex, Tone::DcsEncode)).unwrap();
    assert_eq!(radio.written[1], [0x07, 0x54, 0x07, 0x54, 0x0C]);
    assert_eq!(radio.written[2], [0x0C, 0, 0, 0, 0x0A]);

    // Every setting is acknowledged by the simulated IC-705.
    struct Ack(Vec<Vec<u8>>, VecDeque<u8>);
    impl Read for Ack {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let Some(next) = self.1.pop_front() else { return Ok(0) };
            buf[0] = next;
            Ok(1)
        }
    }
    impl Write for Ack {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.push(buf[4..buf.len() - 1].to_vec());
            self.1.extend([0xFE, 0xFE, 0xE0, 0xA4, 0xFB, 0xFD]);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut radio = Ack(Vec::new(), VecDeque::new());
    set_repeater(&mut radio, Protocol::CiV(0xA4), &fm(Shift::Simplex, Tone::DcsSquelch)).unwrap();
    let expected: [&[u8]; 6] = [
        &[0x0F, 0x10],
        &[0x16, 0x5D, 0],
        &[0x16, 0x42, 0],
        &[0x16, 0x43, 0],
        &[0x1B, 2, 0, 7, 0x54],
        &[0x16, 0x4B, 1],
    ];
    assert_eq!(radio.0, expected);

    // Sent only: the combined tone setting, with receive squelch left open.
    radio.0.clear();
    set_repeater(&mut radio, Protocol::CiV(0xA4), &fm(Shift::Simplex, Tone::DcsEncode)).unwrap();
    assert_eq!(radio.0[5], [0x16, 0x5D, 0x06]);
    assert_eq!(radio.0.len(), 6);
    // The IC-7100 has no such command here.
    let settings = fm(Shift::Simplex, Tone::DcsEncode);
    assert!(check_repeater(Protocol::CiV(0x88), &settings).is_err());
}

#[test]
fn classic_transmit_status_is_read_from_its_top_bit() {
    let query: &[u8] = &[0, 0, 0, 0, 0xF7];
    let status = |byte: u8| read_ptt(&mut Fake::new(&[(query, &[byte])]), Protocol::YaesuClassic);
    assert_eq!(status(0xFF), Ok(false));
    assert_eq!(status(0x05), Ok(true));
    assert!(read_ptt(&mut Fake::new(&[]), Protocol::YaesuClassic).is_err());
}

#[test]
fn a_network_link_has_no_control_lines() {
    assert!(connect("tcp://127.0.0.1:1", 9600, Some((Line::Rts, ""))).is_err());
}

/// A radio whose reply loses its first byte on the first `damaged` asks of each query, as an FT-991A
/// did on real hardware (`A014074000;` for `FA014074000;`). Like a serial port, an empty read times out.
struct Lossy {
    replies: Vec<(Vec<u8>, Vec<u8>)>,
    damaged: usize,
    /// Which byte of a damaged reply goes missing.
    lose: usize,
    /// The one query whose replies are damaged; all of them when `None`.
    only: Option<&'static [u8]>,
    asked: Vec<Vec<u8>>,
    pending: VecDeque<u8>,
}

impl Lossy {
    fn new(damaged: usize, replies: &[(&[u8], &[u8])]) -> Self {
        Self::losing(0, damaged, replies)
    }

    fn losing(lose: usize, damaged: usize, replies: &[(&[u8], &[u8])]) -> Self {
        let replies = replies.iter().map(|(q, r)| (q.to_vec(), r.to_vec())).collect();
        Self { replies, damaged, lose, only: None, asked: Vec::new(), pending: VecDeque::new() }
    }
}

impl Read for Lossy {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(next) = self.pending.pop_front() else {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "Operation timed out"));
        };
        buf[0] = next;
        Ok(1)
    }
}

impl Write for Lossy {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let times = self.asked.iter().filter(|q| q.as_slice() == buf).count();
        self.asked.push(buf.to_vec());
        if let Some((_, reply)) = self.replies.iter().find(|(q, _)| q == buf) {
            let mut reply = reply.clone();
            if times < self.damaged && self.only.is_none_or(|q| q == buf) {
                reply.remove(self.lose);
            }
            self.pending.extend(reply);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn yaesu_reply_that_lost_its_first_byte_is_asked_for_again() {
    let mut radio = Lossy::new(1, &[(b"FA;", b"FA014074000;"), (b"MD0;", b"MD0C;")]);
    assert_eq!(read(&mut radio, Protocol::Yaesu).unwrap(), reading(14_074_000, "PKTUSB", None));
    let asked: Vec<&[u8]> = radio.asked.iter().map(Vec::as_slice).collect();
    assert_eq!(
        asked,
        [&b"FA;"[..], b"FA;", b"MD0;", b"MD0;"],
        "each query is repeated once, nothing else is sent"
    );
}

#[test]
fn yaesu_reply_that_always_arrives_damaged_gives_up_after_three_asks() {
    let mut radio = Lossy::new(usize::MAX, &[(b"FA;", b"FA014074000;")]);
    let error = read(&mut radio, Protocol::Yaesu).unwrap_err();
    assert!(error.contains("kept arriving damaged") && error.contains("FA;"), "{error}");
    assert_eq!(radio.asked.len(), 3, "three asks and no more");
}

#[test]
fn yaesu_silent_radio_still_fails_without_repeating() {
    let mut radio = Lossy::new(0, &[]);
    let error = read(&mut radio, Protocol::Yaesu).unwrap_err();
    assert!(error.contains("no reply from the radio"), "{error}");
    assert_eq!(radio.asked.len(), 1, "silence is not a damaged reply");
}

#[test]
fn only_a_reply_missing_its_start_counts_as_damaged() {
    assert!(lost_its_start("A014074000", "FA"));
    assert!(lost_its_start("D0C", "MD0"));
    assert!(lost_its_start("0C", "MD0"));
    assert!(!lost_its_start("", "FA"));
    assert!(!lost_its_start("IF00014074000", "FA"), "another command's report is left alone");
    assert!(!lost_its_start("FA014074000", "FA"), "an intact reply is not damaged");
}

#[test]
fn yaesu_reply_missing_a_digit_is_not_taken_for_a_frequency() {
    // 7.030 MHz is `FA007030000;`; with a digit gone it would read as 703 kHz.
    for lose in [2, 5, 8, 11] {
        let mut radio = Lossy::losing(lose, 1, &[(b"FA;", b"FA007030000;"), (b"MD0;", b"MD0C;")]);
        radio.only = Some(b"FA;");
        assert_eq!(
            read(&mut radio, Protocol::Yaesu).unwrap(),
            reading(7_030_000, "PKTUSB", None),
            "byte {lose}"
        );
        assert_eq!(radio.asked[..2], [b"FA;".to_vec(), b"FA;".to_vec()], "byte {lose}: asked again");
    }
}

#[test]
fn yaesu_reply_with_a_byte_too_many_is_asked_for_again() {
    let mut radio = Lossy::new(0, &[(b"FA;", b"FA0070300000;"), (b"MD0;", b"MD0C;")]);
    let error = read(&mut radio, Protocol::Yaesu).unwrap_err();
    assert!(error.contains("kept arriving damaged"), "{error}");
    assert_eq!(radio.asked.len(), 3);
}

#[test]
fn yaesu_reply_that_always_loses_a_digit_never_gives_a_wrong_frequency() {
    let mut radio = Lossy::losing(6, usize::MAX, &[(b"FA;", b"FA007030000;")]);
    assert!(read(&mut radio, Protocol::Yaesu).is_err());
}

/// A Yaesu that reports the dial 700 Hz above the carrier in data and AM modes, as an FT-991A did on
/// real hardware: a mode change after setting the frequency moved the reported dial by 700 Hz.
struct Shifting {
    carrier: i64,
    mode: char,
    pending: VecDeque<u8>,
}

impl Shifting {
    fn shift(mode: char) -> i64 {
        if matches!(mode, 'C' | '8' | 'A' | '5') {
            700
        } else {
            0
        }
    }
}

impl Read for Shifting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(next) = self.pending.pop_front() else {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "Operation timed out"));
        };
        buf[0] = next;
        Ok(1)
    }
}

impl Write for Shifting {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf).into_owned();
        if text == "FA;" {
            self.pending.extend(format!("FA{:09};", self.carrier + Self::shift(self.mode)).bytes());
        } else if text == "MD0;" {
            self.pending.extend(format!("MD0{};", self.mode).bytes());
        } else if let Some(hz) = text.strip_prefix("FA") {
            self.carrier = hz.trim_end_matches(';').parse::<i64>().unwrap() - Self::shift(self.mode);
        } else if let Some(code) = text.strip_prefix("MD0") {
            self.mode = code.chars().next().unwrap();
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn tuning_to_a_new_mode_and_frequency_ends_on_the_frequency_asked_for() {
    for (mode, name) in
        [(control::Mode::Usb, "USB"), (control::Mode::DataUsb, "PKTUSB"), (control::Mode::Am, "AM")]
    {
        let mut radio = Shifting { carrier: 14_074_000, mode: '2', pending: VecDeque::new() };
        control::tune(&mut radio, Protocol::Yaesu, Some(14_285_000), Some(mode)).unwrap();
        let now = read(&mut radio, Protocol::Yaesu).unwrap();
        assert_eq!((now.dial_hz, now.mode.as_str()), (14_285_000, name));
    }
}

#[test]
fn yaesu_meters_and_power_use_the_manual_formats() {
    use crate::meters::{read_meter, read_power, set_power, Meter};
    let mut radio = Fake::new(&[
        (b"SM0;", b"SM0123;"),
        (b"RM4;", b"RM4045;"),
        (b"RM5;", b"RM5200;"),
        (b"RM6;", b"RM6010000;"),
        (b"PC;", b"PC050;"),
    ]);
    assert_eq!(read_meter(&mut radio, Protocol::Yaesu, Meter::Signal), Ok(123));
    assert_eq!(read_meter(&mut radio, Protocol::Yaesu, Meter::Alc), Ok(45));
    assert_eq!(read_meter(&mut radio, Protocol::Yaesu, Meter::Power), Ok(200));
    assert_eq!(read_meter(&mut radio, Protocol::Yaesu, Meter::Swr), Ok(10));
    assert_eq!(read_power(&mut radio, Protocol::Yaesu), Ok(50));
    assert!(read_meter(&mut radio, Protocol::Kenwood, Meter::Signal).is_err());
    assert!(set_power(&mut radio, Protocol::Yaesu, 101).is_err());
}
