//! B2F over TCP, the way Winlink's telnet service is reached: a callsign and
//! password prompt, then the ordinary exchange. The address and the telnet
//! password are the caller's; nothing is built in.

use crate::{Error, Event, Exchange};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// How long the whole session may take.
const SESSION_LIMIT: Duration = Duration::from_secs(600);

fn protocol(text: &str) -> Error {
    Error::Protocol(text.into())
}

/// Reads until the text so far ends with `prompt` (spaces aside).
fn expect(stream: &mut TcpStream, prompt: &str) -> Result<(), Error> {
    let mut seen = Vec::new();
    let mut byte = [0];
    loop {
        if stream.read(&mut byte)? == 0 {
            return Err(protocol("the server closed before logging in"));
        }
        seen.push(byte[0]);
        let text: String = seen.iter().filter(|&&b| b != b' ').map(|&b| char::from(b)).collect();
        if text.to_ascii_lowercase().ends_with(prompt) {
            return Ok(());
        }
        if seen.len() > 4096 {
            return Err(protocol("no login prompt"));
        }
    }
}

/// Runs one whole session. Events are passed to `on_event` as they happen, so
/// messages received before a failure are not lost. `idle` bounds each wait.
pub fn connect(
    address: impl ToSocketAddrs,
    telnet_password: &str,
    my_call: &str,
    exchange: &mut Exchange,
    idle: Duration,
    mut on_event: impl FnMut(Event),
) -> Result<(), Error> {
    let address = address.to_socket_addrs()?.next().ok_or_else(|| protocol("no such address"))?;
    let mut stream = TcpStream::connect_timeout(&address, idle)?;
    stream.set_read_timeout(Some(idle))?;
    stream.set_write_timeout(Some(idle))?;
    expect(&mut stream, "callsign:")?;
    stream.write_all(format!("{my_call}\r").as_bytes())?;
    expect(&mut stream, "password:")?;
    stream.write_all(format!("{telnet_password}\r").as_bytes())?;

    let started = Instant::now();
    let mut buffer = [0; 4096];
    while !exchange.is_done() {
        if started.elapsed() > SESSION_LIMIT {
            return Err(protocol("the session took too long"));
        }
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            return Err(protocol("the connection closed before the session ended"));
        }
        let result = exchange.receive(&buffer[..n]);
        exchange.events().into_iter().for_each(&mut on_event);
        stream.write_all(&result?)?;
    }
    Ok(())
}
