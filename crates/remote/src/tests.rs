use super::*;
use std::net::TcpListener;
use std::sync::mpsc;

/// Answers one connection with `reply` and hands back what the client sent.
fn serve(reply: Vec<u8>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            seen.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&seen).into_owned();
            if let Some(at) = text.find("\r\n\r\n") {
                let length = text[..at]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0usize);
                if seen.len() >= at + 4 + length {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&seen).into_owned());
        stream.write_all(&reply).unwrap();
    });
    (address, rx)
}

fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n{headers}\r\n").into_bytes();
    out.extend_from_slice(body);
    out
}

fn remote(address: &str, token: &str) -> Remote {
    Remote::new(&format!("http://{address}"), token).unwrap()
}

#[test]
fn a_command_carries_the_token_host_and_a_body_and_returns_the_reply() {
    let body = br#"{"type":"ok"}"#;
    let (address, seen) = serve(http("200 OK", &format!("content-length: {}\r\n", body.len()), body));
    let reply = remote(&address, "secret-token").command(&Command::StopTx).unwrap();
    assert!(matches!(reply, Reply::Ok));
    let request = seen.recv().unwrap();
    let lower = request.to_ascii_lowercase();
    assert!(request.starts_with("POST /api/command HTTP/1.1\r\n"), "{request}");
    assert!(lower.contains(&format!("host: {address}\r\n")), "the service checks the Host header");
    assert!(lower.contains("authorization: bearer secret-token\r\n"));
    assert!(lower.contains("x-shackstack-client: desktop\r\n"));
    assert!(lower.contains("x-shackstack-request-id: "));
    assert!(request.ends_with(r#"{"type":"stop_tx"}"#), "{request}");
}

#[test]
fn a_chunked_reply_is_put_back_together() {
    let (address, _) = serve(http(
        "200 OK",
        "transfer-encoding: chunked\r\n",
        b"5\r\n{\"typ\r\n8\r\ne\":\"ok\"}\r\n0\r\n\r\n",
    ));
    assert!(matches!(remote(&address, "t").command(&Command::StopTx).unwrap(), Reply::Ok));
}

#[test]
fn a_reply_with_no_length_is_read_to_the_end() {
    let (address, _) = serve(http("200 OK", "", br#"{"type":"ok"}"#));
    assert!(matches!(remote(&address, "t").command(&Command::StopTx).unwrap(), Reply::Ok));
}

#[test]
fn the_services_own_error_is_passed_on() {
    let body = br#"{"code":"forbidden","message":"Viewers cannot control the transmitter."}"#;
    let (address, _) = serve(http("403 Forbidden", &format!("content-length: {}\r\n", body.len()), body));
    let error = remote(&address, "t").command(&Command::StopTx).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("forbidden", "Viewers cannot control the transmitter.")
    );
}

#[test]
fn a_refusal_without_a_body_still_says_why() {
    let (address, _) = serve(http("401 Unauthorized", "content-length: 0\r\n", b""));
    assert_eq!(remote(&address, "bad").command(&Command::StopTx).unwrap_err().code, "unauthorized");
}

#[test]
fn nothing_listening_is_unreachable_not_a_crash() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    let error = remote(&closed, "t").command(&Command::StopTx).unwrap_err();
    assert_eq!(error.code, "unreachable");
}

#[test]
fn a_reply_that_is_not_http_or_ends_early_is_an_error() {
    for garbage in [&b"hello"[..], b"HTTP/1.1 200 OK\r\ncontent-length: 50\r\n\r\n{\"type\"", b""] {
        let (address, _) = serve(garbage.to_vec());
        let error = remote(&address, "t").command(&Command::StopTx).unwrap_err();
        assert_eq!(error.code, "unreachable", "{garbage:?}");
    }
    let (address, _) = serve(http("200 OK", "content-length: 5\r\n", b"[1,2]"));
    assert_eq!(remote(&address, "t").command(&Command::StopTx).unwrap_err().code, "reply");
}

#[test]
fn the_waterfall_frame_comes_back_as_it_was_sent() {
    let frame: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    let (address, seen) = serve(http("200 OK", &format!("content-length: {}\r\n", frame.len()), &frame));
    assert_eq!(remote(&address, "t").spectrum(7).unwrap(), frame);
    assert!(seen.recv().unwrap().starts_with("GET /api/spectrum?from=7 HTTP/1.1\r\n"));
}

#[test]
fn verify_needs_the_service_and_the_token() {
    let (address, _) = serve(http("404 Not Found", "content-length: 0\r\n", b""));
    assert!(remote(&address, "t").verify().unwrap_err().contains("not a station service"));
}

#[test]
fn addresses_are_read_as_typed() {
    let ok = |s: &str| Remote::new(s, "").map(|r| r.address().to_string());
    assert_eq!(ok("http://127.0.0.1:14747/").unwrap(), "127.0.0.1:14747");
    assert_eq!(ok("127.0.0.1:9000").unwrap(), "127.0.0.1:9000");
    assert_eq!(ok("127.0.0.1").unwrap(), "127.0.0.1:14747");
    assert_eq!(ok("localhost").unwrap(), "localhost:14747");
    assert_eq!(ok("[::1]").unwrap(), "[::1]:14747");
    assert_eq!(ok("[::1]:9000").unwrap(), "[::1]:9000");
    assert!(ok("https://10.0.0.231:14747").unwrap_err().contains("TLS"));
    for bad in ["", "http://", "10.0.0.1/api", "a b", "user@host", "http://x/y"] {
        assert!(ok(bad).is_err(), "{bad:?}");
    }
    assert!(Remote::new("127.0.0.1", "a\r\nx-evil: 1").is_err(), "a token cannot add headers");
}

#[test]
fn every_request_has_its_own_id() {
    let ids: std::collections::HashSet<String> = (0..1000).map(|_| request_id()).collect();
    assert_eq!(ids.len(), 1000);
}

#[test]
fn received_audio_is_decoded_with_its_rate_and_position() {
    let mut body = Vec::new();
    body.extend(12_000u32.to_le_bytes());
    body.extend(3u32.to_le_bytes());
    body.extend(7_000u64.to_le_bytes());
    body.extend([0i16, 16384, -32768].iter().flat_map(|v| v.to_le_bytes()));
    let (address, seen) = serve(http("200 OK", &format!("content-length: {}\r\n", body.len()), &body));
    let (rate, first, samples) = remote(&address, "t").audio(6_000).unwrap();
    assert_eq!((rate, first), (12_000, 7_000));
    assert_eq!(samples, [0.0, 0.5, -1.0]);
    assert!(seen.recv().unwrap().starts_with("GET /api/audio?from=6000 HTTP/1.1\r\n"));

    // A reply that is cut short is an error, not silence.
    let (address, _) = serve(http("200 OK", "content-length: 10\r\n", &body[..10]));
    assert_eq!(remote(&address, "t").audio(0).unwrap_err().code, "reply");
}

#[test]
fn microphone_audio_goes_as_sixteen_bit_pcm_and_says_whether_it_was_wanted() {
    let (address, seen) = serve(http("200 OK", "content-length: 4\r\n", b"true"));
    assert!(remote(&address, "t").mic(48_000, &[0.0, 0.5, -1.0, 2.0]).unwrap());
    let request = seen.recv().unwrap();
    assert!(request.starts_with("POST /api/mic?rate=48000 HTTP/1.1\r\n"), "{request}");
    assert!(request.to_ascii_lowercase().contains("content-length: 8\r\n"));
    assert!(request.to_ascii_lowercase().contains("content-type: application/octet-stream"));

    let (address, _) = serve(http("200 OK", "content-length: 5\r\n", b"false"));
    assert!(!remote(&address, "t").mic(48_000, &[0.0]).unwrap());

    let body = br#"{"code":"lease_required","message":"Take transmit control first."}"#;
    let (address, _) = serve(http("409 Conflict", &format!("content-length: {}\r\n", body.len()), body));
    assert_eq!(remote(&address, "t").mic(48_000, &[0.0]).unwrap_err().code, "lease_required");
}

#[test]
fn transmit_control_is_taken_and_given_up_by_posting_true_or_false() {
    let (address, seen) = serve(http("200 OK", "content-length: 6\r\n", b"\"them\""));
    assert_eq!(remote(&address, "t").lease(true).unwrap().as_deref(), Some("them"));
    let request = seen.recv().unwrap();
    assert!(
        request.starts_with("POST /api/lease HTTP/1.1\r\n") && request.ends_with("\r\n\r\ntrue"),
        "{request}"
    );
    let (address, seen) = serve(http("200 OK", "content-length: 4\r\n", b"null"));
    assert_eq!(remote(&address, "t").lease(false).unwrap(), None);
    assert!(seen.recv().unwrap().ends_with("\r\n\r\nfalse"));
}
