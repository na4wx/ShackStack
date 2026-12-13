//! Only ever talks to a fake server on 127.0.0.1.

use shackstack_sdr::*;
use std::{
    io::{Read as _, Write},
    net::TcpListener,
    sync::mpsc,
    time::{Duration, Instant},
};

fn config() -> RtlTcpConfig {
    RtlTcpConfig {
        center_hz: 145_000_000.0,
        sample_rate: 250_000,
        gain_db: Some(20.0),
        ppm: -2,
        direct_sampling: 0,
    }
}

fn command(code: u8, value: u32) -> Vec<u8> {
    [&[code][..], &value.to_be_bytes()].concat()
}

fn read_until(client: &mut RtlTcp, want: usize) -> Vec<Complex32> {
    let mut out = Vec::new();
    let started = Instant::now();
    while out.len() < want {
        assert!(started.elapsed() < Duration::from_secs(5), "got {}", out.len());
        let left = want - out.len();
        client.read(&mut out, left).unwrap();
        std::thread::yield_now();
    }
    out
}

#[test]
fn speaks_the_protocol_keeps_pairs_aligned_and_reports_the_end() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (commands, received) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d").unwrap();
        let mut got = [0u8; 30];
        s.read_exact(&mut got).unwrap();
        commands.send(got.to_vec()).unwrap();
        // I = 255, Q = 0, split mid-pair.
        s.write_all(&[255, 0, 255]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        s.write_all(&[0, 255, 0]).unwrap();
        let mut tune = [0u8; 5];
        s.read_exact(&mut tune).unwrap();
        commands.send(tune.to_vec()).unwrap();
        s.write_all(&[255, 0]).unwrap();
        finished.recv().unwrap();
    });

    let mut client = RtlTcp::connect(&address, config()).unwrap();
    assert_eq!(client.tuner(), Tuner { kind: 5, gain_steps: 29 });
    let expected = [
        command(0x02, 250_000),
        command(0x05, -2i32 as u32),
        command(0x09, 0),
        command(0x01, 145_000_000),
        command(0x03, 1),
        command(0x04, 200),
    ]
    .concat();
    assert_eq!(received.recv().unwrap(), expected);
    let iq = read_until(&mut client, 3);
    assert!(iq.iter().all(|c| *c == Complex32::new(1.0, -1.0)), "{iq:?}");

    client.tune(146_520_000.0).unwrap();
    assert_eq!(received.recv().unwrap(), command(0x01, 146_520_000));
    assert_eq!(client.info().center_hz, Some(146_520_000.0));
    assert_eq!(read_until(&mut client, 1).len(), 1);

    finish.send(()).unwrap();
    server.join().unwrap();
    let started = Instant::now();
    while client.read(&mut Vec::new(), 100).is_ok() {
        assert!(started.elapsed() < Duration::from_secs(5), "closure not reported");
        std::thread::yield_now();
    }
}

#[test]
fn a_slow_reader_is_told_what_it_lost() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (finish, finished) = mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d").unwrap();
        let block = vec![128u8; 16_384];
        for _ in 0..600 {
            s.write_all(&block).unwrap();
        }
        finished.recv().unwrap();
        // Something after the overflow, so the gap has somewhere to appear.
        s.write_all(&block).unwrap();
        finished.recv().unwrap();
    });
    let mut client = RtlTcp::connect(&address, config()).unwrap();
    let started = Instant::now();
    while client.lost() == 0 {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::yield_now();
    }
    // Drain what was queued, then ask for more.
    std::thread::sleep(Duration::from_millis(200));
    let mut sink = Vec::new();
    while client.read(&mut sink, 1_000_000).unwrap().samples > 0 {}
    let lost = client.lost();
    finish.send(()).unwrap();
    let mut reported = 0;
    while reported < lost {
        assert!(started.elapsed() < Duration::from_secs(5), "{reported} of {lost}");
        let read = client.read(&mut Vec::new(), 1_000).unwrap();
        assert_eq!(read.discontinuity, read.lost_before > 0);
        reported += read.lost_before;
    }
    assert_eq!(reported, lost);
    finish.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn bad_settings_and_strangers_are_refused() {
    let bad = RtlTcpConfig { sample_rate: 500_000, ..config() };
    assert!(matches!(RtlTcp::connect("127.0.0.1:1", bad), Err(SdrError::OutOfRange(_))));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.write_all(b"HTTP/1.1 200 OK\r\n").unwrap();
    });
    assert!(RtlTcp::connect(&address, config()).is_err());
    server.join().unwrap();
}
