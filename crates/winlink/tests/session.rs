//! Sessions against a fake gateway on 127.0.0.1 that speaks the protocol by
//! hand: it shares only the compressor and the message format with the client.

use shackstack_winlink::{lzhuf, secure, telnet, Config, Error, Event, Exchange, Message};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const PASSWORD: &str = "not-a-real-password";

fn message(mid: &str, from: &str, to: &str, body: &str) -> Message {
    Message {
        mid: mid.into(),
        date: "2026/12/13 12:00".into(),
        from: from.into(),
        to: vec![to.into()],
        subject: format!("subject of {mid}"),
        mbo: from.into(),
        body: body.into(),
        ..Message::default()
    }
}

struct Gateway(TcpStream);

impl Gateway {
    fn send(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).unwrap();
    }

    fn byte(&mut self) -> u8 {
        let mut b = [0];
        self.0.read_exact(&mut b).unwrap();
        b[0]
    }

    fn line(&mut self) -> String {
        std::iter::from_fn(|| Some(self.byte())).take_while(|&b| b != b'\r').map(char::from).collect()
    }

    /// Reads one transferred message and returns its title and plain bytes.
    fn transfer(&mut self) -> (String, Vec<u8>) {
        assert_eq!(self.byte(), 1);
        let n = self.byte();
        let header: Vec<u8> = (0..n).map(|_| self.byte()).collect();
        let mut fields = header.split(|&b| b == 0);
        let title = String::from_utf8(fields.next().unwrap().to_vec()).unwrap();
        assert_eq!(fields.next().unwrap(), b"0");
        let mut data = Vec::new();
        loop {
            match self.byte() {
                2 => {
                    let n = match self.byte() {
                        0 => 256,
                        n => usize::from(n),
                    };
                    data.extend((0..n).map(|_| self.byte()));
                }
                4 => {
                    let sum = data.iter().fold(self.byte(), |a, &b| a.wrapping_add(b));
                    assert_eq!(sum, 0, "block checksum");
                    return (title, lzhuf::decompress(&data, 1 << 20).unwrap());
                }
                other => panic!("block {other}"),
            }
        }
    }

    /// Logs the client in and returns what it sent before its first turn ends.
    fn login(&mut self) {
        self.send(b"Callsign :");
        assert_eq!(self.line(), "N0CALL");
        self.send(b"Password :");
        assert_eq!(self.line(), "TELNET");
        self.send(b"[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rFake CMS via 127.0.0.1 >\r");
        assert_eq!(self.line(), ";FW: N0CALL");
        let sid = self.line();
        assert!(sid.starts_with("[ShackStack-") && sid.ends_with("-B2FHM$]"), "{sid}");
        assert_eq!(self.line(), format!(";PR: {}", secure::response("23753528", PASSWORD)));
        assert_eq!(self.line(), "; FAKE DE N0CALL (FM18)");
    }
}

fn checksum(lines: &[String]) -> String {
    let sum: u32 = lines.iter().flat_map(|l| l.bytes().chain(*b"\r")).map(u32::from).sum();
    format!("F> {:02X}", (0x100 - sum % 0x100) % 0x100)
}

fn config(password: Option<&str>) -> Config {
    Config {
        my_call: "N0CALL".into(),
        target: "FAKE".into(),
        locator: "FM18".into(),
        password: password.map(str::to_string),
    }
}

fn run(
    exchange: &mut Exchange,
    gateway: impl FnOnce(Gateway) + Send + 'static,
) -> (Result<(), Error>, Vec<Event>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        gateway(Gateway(stream));
    });
    let mut events = Vec::new();
    let result =
        telnet::connect(address, "TELNET", "N0CALL", exchange, Duration::from_secs(5), |e| events.push(e));
    server.join().unwrap();
    (result, events)
}

#[test]
fn sends_and_receives_with_secure_login() {
    let outbox = [
        message("OUT000000001", "N0CALL", "N0AAA", &"outgoing body ".repeat(200)),
        message("OUT000000002", "N0CALL", "N0AAA", "already there"),
    ];
    let inbound = message("IN0000000001", "N0AAA", "N0CALL", &"incoming body ".repeat(300));
    let expected_out = outbox[0].to_bytes().unwrap();
    let expected_in = inbound.clone();
    let mut exchange = Exchange::new(config(Some(PASSWORD)), &outbox, vec!["SEEN00000001".into()]).unwrap();

    let (result, events) = run(&mut exchange, move |mut gateway| {
        gateway.login();
        let proposals = [gateway.line(), gateway.line()];
        assert!(proposals[0].starts_with(&format!("FC EM OUT000000001 {} ", expected_out.len())));
        assert_eq!(gateway.line(), checksum(&proposals));
        // Take the first, refuse the second.
        gateway.send(b"FS +-\r");
        let (title, plain) = gateway.transfer();
        assert_eq!((title.as_str(), plain), ("subject of OUT000000001", expected_out));

        // Our turn: a note, one message the client has and one it has not.
        let plain = inbound.to_bytes().unwrap();
        let packed = lzhuf::compress(&plain);
        let lines = [
            "FC EM SEEN00000001 100 90 0".to_string(),
            format!("FC EM {} {} {} 0", inbound.mid, plain.len(), packed.len()),
        ];
        let text = format!(";PM: note\r{}\r{}\r{}\r", lines[0], lines[1], checksum(&lines));
        gateway.send(text.as_bytes());
        assert_eq!(gateway.line(), "FS -+");
        // Delivered in small pieces, so blocks straddle reads.
        let mut bytes = b"\x01\x07hi\x00000\x00".to_vec();
        for chunk in packed.chunks(125) {
            bytes.extend([2, chunk.len() as u8]);
            bytes.extend(chunk);
        }
        bytes.extend([4, packed.iter().fold(0u8, |a, &b| a.wrapping_add(b)).wrapping_neg()]);
        for piece in bytes.chunks(7) {
            gateway.send(piece);
        }
        // The client has nothing left; we have nothing more.
        assert_eq!(gateway.line(), "FF");
        gateway.send(b"FQ\r");
    });
    result.unwrap();
    let seen: Vec<String> = events
        .iter()
        .map(|e| match e {
            Event::Sent(m) => format!("sent {m}"),
            Event::Rejected(m) => format!("rejected {m}"),
            Event::Received(m) => {
                assert_eq!(**m, expected_in);
                format!("received {}", m.mid)
            }
            Event::Note(n) => format!("note {n}"),
            Event::Deferred(m) => format!("deferred {m}"),
            Event::Done => "done".into(),
        })
        .collect();
    assert_eq!(
        seen,
        ["sent OUT000000001", "rejected OUT000000002", "note ;PM: note", "received IN0000000001", "done"]
    );
}

#[test]
fn nothing_either_way_ends_with_fq() {
    let mut exchange = Exchange::new(config(Some(PASSWORD)), &[], Vec::new()).unwrap();
    let (result, events) = run(&mut exchange, |mut gateway| {
        gateway.login();
        assert_eq!(gateway.line(), "FF");
        gateway.send(b"FF\r");
        assert_eq!(gateway.line(), "FQ");
    });
    result.unwrap();
    assert!(matches!(events.as_slice(), [Event::Done]));
}

#[test]
fn failures_are_reported_and_no_password_is_sent_unasked() {
    // No password for a gateway that challenges.
    let mut exchange = Exchange::new(config(None), &[], Vec::new()).unwrap();
    let error = exchange.receive(b"[WL2K-5.0-B2FWIHJM$]\r;PQ: 1\r>\r").unwrap_err();
    assert!(matches!(error, Error::PasswordRequired));
    // No B2 offered.
    let mut exchange = Exchange::new(config(None), &[], Vec::new()).unwrap();
    assert!(exchange.receive(b"[FBB-7.0-FHM$]\r>\r").is_err());
    // Without a challenge the password is not used.
    let mut exchange = Exchange::new(config(Some(PASSWORD)), &[], Vec::new()).unwrap();
    let reply = exchange.receive(b"[WL2K-5.0-B2FWIHJM$]\rWelcome>\r").unwrap();
    assert!(!String::from_utf8_lossy(&reply).contains(";PR"));
    // The gateway's error text.
    let error = exchange.receive(b"*** Secure login failed\r").unwrap_err();
    assert_eq!(error.to_string(), "The gateway reported: Secure login failed");

    // A damaged proposal checksum.
    let mut exchange = Exchange::new(config(None), &[], Vec::new()).unwrap();
    exchange.receive(b"[WL2K-5.0-B2F$]\r>\r").unwrap();
    assert!(exchange.receive(b"FC EM ABC 10 10 0\rF> 00\r").is_err());

    // A connection that drops mid-session.
    let mut exchange = Exchange::new(config(Some(PASSWORD)), &[], Vec::new()).unwrap();
    let (result, _) = run(&mut exchange, |mut gateway| gateway.login());
    assert!(result.is_err());
}
