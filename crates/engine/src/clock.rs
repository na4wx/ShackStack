//! Operator-initiated SNTP check. Measures the system clock; never changes it.

use shackstack_domain::protocol::ClockStatus;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds between 1900 (NTP) and 1970 (Unix).
const NTP_EPOCH: f64 = 2_208_988_800.0;

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn stamp(bytes: &[u8]) -> f64 {
    let word = |i: usize| f64::from(u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]));
    word(0) - NTP_EPOCH + word(4) / 4_294_967_296.0
}

fn query(server: &str) -> Result<ClockStatus, String> {
    let target = if server.contains(':') { server.to_string() } else { format!("{server}:123") };
    let address = target.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
    let bind = if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let socket = UdpSocket::bind(bind).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    socket.connect(address).map_err(|e| e.to_string())?;

    let mut request = [0u8; 48];
    request[0] = 0x23; // version 4, client
    let sent = unix_now();
    // A transmit timestamp the server must echo, so stray replies are rejected.
    request[40..48].copy_from_slice(&sent.to_bits().to_be_bytes());
    socket.send(&request).map_err(|e| e.to_string())?;
    let mut reply = [0u8; 48];
    let n = socket.recv(&mut reply).map_err(|e| format!("no reply: {e}"))?;
    let received = unix_now();
    let stratum = reply[1];
    if n < 48 || reply[0] & 7 != 4 || reply[24..32] != request[40..48] || !(1..=15).contains(&stratum) {
        return Err("invalid or unsynchronized reply".into());
    }
    let (t2, t3) = (stamp(&reply[32..40]), stamp(&reply[40..48]));
    let offset_s = ((t2 - sent) + (t3 - received)) / 2.0;
    let delay_s = (received - sent) - (t3 - t2);
    Ok(ClockStatus {
        server: server.to_string(),
        offset_s,
        uncertainty_s: delay_s.max(0.0) / 2.0,
        checked_unix_s: received,
    })
}

/// Runs the query off the engine thread.
pub(crate) fn start(server: String) -> Receiver<Result<ClockStatus, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(query(&server));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(skew: f64, echo: bool) -> String {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut buf = [0u8; 48];
            let (_, from) = socket.recv_from(&mut buf).unwrap();
            let mut reply = [0u8; 48];
            reply[0] = 0x24;
            reply[1] = 2;
            if echo {
                let origin: [u8; 8] = buf[40..48].try_into().unwrap();
                reply[24..32].copy_from_slice(&origin);
            }
            let t = unix_now() + skew + NTP_EPOCH;
            let mut ts = [0u8; 8];
            ts[..4].copy_from_slice(&(t as u32).to_be_bytes());
            ts[4..].copy_from_slice(&((t.fract() * 4_294_967_296.0) as u32).to_be_bytes());
            reply[32..40].copy_from_slice(&ts);
            reply[40..48].copy_from_slice(&ts);
            socket.send_to(&reply, from).unwrap();
        });
        address
    }

    #[test]
    fn measures_offset_against_a_local_server() {
        let status = query(&server(2.5, true)).unwrap();
        assert!((status.offset_s - 2.5).abs() < 0.2, "{}", status.offset_s);
        assert!(query(&server(0.0, false)).is_err());
    }
}
