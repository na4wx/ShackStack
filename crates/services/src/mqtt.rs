//! An MQTT 3.1.1 publisher and Home Assistant discovery payloads. It never
//! subscribes, so nothing on the broker can control the station. Plain TCP
//! only (no TLS library), so use it on a trusted network.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{json, Value};

use crate::http::Secret;
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Options {
    pub client_id: String,
    pub user: Option<(String, Secret)>,
    /// The caller must `ping` or publish within this many seconds.
    pub keep_alive_s: u16,
    /// Topic set to `online` here and `offline` by the broker if we vanish.
    pub availability_topic: Option<String>,
}

fn string(out: &mut Vec<u8>, s: &str) -> Result<()> {
    let length = u16::try_from(s.len()).map_err(|_| Error::Invalid("MQTT string is too long.".into()))?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

pub fn packet(header: u8, body: &[u8]) -> Result<Vec<u8>> {
    if body.len() >= 268_435_456 {
        return Err(Error::Invalid("MQTT message is too large.".into()));
    }
    let mut out = vec![header];
    let mut left = body.len();
    loop {
        let byte = (left % 128) as u8;
        left /= 128;
        out.push(if left > 0 { byte | 128 } else { byte });
        if left == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    Ok(out)
}

pub fn connect_packet(o: &Options) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    string(&mut body, "MQTT")?;
    body.push(4); // protocol level 3.1.1
    let mut flags = 0x02; // clean session
    if o.availability_topic.is_some() {
        flags |= 0x04 | 0x20; // will, retained
    }
    if o.user.is_some() {
        flags |= 0xc0;
    }
    body.push(flags);
    body.extend_from_slice(&o.keep_alive_s.to_be_bytes());
    string(&mut body, &o.client_id)?;
    if let Some(topic) = &o.availability_topic {
        string(&mut body, topic)?;
        string(&mut body, "offline")?;
    }
    if let Some((user, password)) = &o.user {
        string(&mut body, user)?;
        string(&mut body, &password.0)?;
    }
    packet(0x10, &body)
}

/// `id` of `None` publishes at QoS 0, otherwise QoS 1.
pub fn publish_packet(topic: &str, payload: &[u8], retain: bool, id: Option<u16>) -> Result<Vec<u8>> {
    if topic.is_empty() || topic.contains(['+', '#', '\0']) {
        return Err(Error::Invalid("Bad MQTT topic.".into()));
    }
    let mut body = Vec::new();
    string(&mut body, topic)?;
    if let Some(id) = id {
        body.extend_from_slice(&id.to_be_bytes());
    }
    body.extend_from_slice(payload);
    packet(0x30 | u8::from(retain) | if id.is_some() { 2 } else { 0 }, &body)
}

pub struct Publisher {
    stream: TcpStream,
    next_id: u16,
    availability_topic: Option<String>,
}

impl Publisher {
    pub fn connect(address: SocketAddr, options: &Options) -> Result<Publisher> {
        let timeout = Duration::from_secs(5);
        let mut stream = TcpStream::connect_timeout(&address, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream.write_all(&connect_packet(options)?)?;
        let mut ack = [0; 4];
        stream.read_exact(&mut ack)?;
        if ack[..2] != [0x20, 2] {
            return Err(Error::Protocol("The broker did not acknowledge the connection.".into()));
        }
        if ack[3] != 0 {
            return Err(Error::Rejected(format!("MQTT broker return code {}.", ack[3])));
        }
        let mut p = Publisher { stream, next_id: 0, availability_topic: options.availability_topic.clone() };
        if let Some(topic) = p.availability_topic.clone() {
            p.publish(&topic, b"online", true)?;
        }
        Ok(p)
    }

    /// Publishes at QoS 1 and waits for the acknowledgement.
    pub fn publish(&mut self, topic: &str, payload: &[u8], retain: bool) -> Result<()> {
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id.to_be_bytes();
        self.stream.write_all(&publish_packet(topic, payload, retain, Some(self.next_id))?)?;
        loop {
            let mut head = [0; 2];
            self.stream.read_exact(&mut head)?;
            match head {
                // A late ping reply.
                [0xd0, 0] => continue,
                [0x40, 2] => {
                    let mut got = [0; 2];
                    self.stream.read_exact(&mut got)?;
                    if got == id {
                        return Ok(());
                    }
                }
                _ => return Err(Error::Protocol("Unexpected MQTT packet.".into())),
            }
        }
    }

    pub fn ping(&mut self) -> Result<()> {
        self.stream.write_all(&[0xc0, 0])?;
        let mut reply = [0; 2];
        self.stream.read_exact(&mut reply)?;
        if reply == [0xd0, 0] {
            Ok(())
        } else {
            Err(Error::Protocol("No ping reply.".into()))
        }
    }

    /// Marks the station offline and disconnects cleanly.
    pub fn close(mut self) -> Result<()> {
        if let Some(topic) = self.availability_topic.clone() {
            self.publish(&topic, b"offline", true)?;
        }
        self.stream.write_all(&[0xe0, 0])?;
        Ok(())
    }
}

/// One read-only value shown in Home Assistant.
#[derive(Debug, Clone)]
pub struct Sensor<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub unit: Option<&'a str>,
    /// `true` for an on/off `binary_sensor` with payloads `ON` and `OFF`.
    pub binary: bool,
}

fn slug(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// The retained discovery `(topic, payload)` for a sensor. Values go to
/// `<base>/<key>`; availability is `<base>/status`.
pub fn discovery(station: &str, base: &str, sensor: &Sensor<'_>) -> (String, String) {
    let node = format!("shackstack_{}", slug(station));
    let key = slug(sensor.key);
    let kind = if sensor.binary { "binary_sensor" } else { "sensor" };
    let mut payload = json!({
        "name": sensor.name,
        "unique_id": format!("{node}_{key}"),
        "state_topic": format!("{base}/{key}"),
        "availability_topic": format!("{base}/status"),
        "device": { "identifiers": [node], "name": format!("ShackStack {station}"), "manufacturer": "ShackStack" },
    });
    if let (Some(unit), Value::Object(map)) = (sensor.unit, &mut payload) {
        map.insert("unit_of_measurement".into(), unit.into());
    }
    (format!("homeassistant/{kind}/{node}/{key}/config"), payload.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::serve;

    fn read_packet(s: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut byte = [0];
        s.read_exact(&mut byte).unwrap();
        let header = byte[0];
        let (mut length, mut shift) = (0usize, 0);
        loop {
            s.read_exact(&mut byte).unwrap();
            length |= usize::from(byte[0] & 127) << shift;
            shift += 7;
            if byte[0] & 128 == 0 {
                break;
            }
        }
        let mut body = vec![0; length];
        s.read_exact(&mut body).unwrap();
        (header, body)
    }

    #[test]
    fn publishes_to_a_fake_broker() {
        let (address, server) = serve(|mut s| {
            let mut seen = vec![read_packet(&mut s)];
            s.write_all(&[0x20, 2, 0, 0]).unwrap();
            loop {
                let (header, body) = read_packet(&mut s);
                seen.push((header, body.clone()));
                if header == 0xe0 {
                    return seen;
                }
                let topic = usize::from(u16::from_be_bytes([body[0], body[1]]));
                s.write_all(&[0x40, 2, body[2 + topic], body[3 + topic]]).unwrap();
            }
        });
        let options = Options {
            client_id: "test".into(),
            user: None,
            keep_alive_s: 60,
            availability_topic: Some("shack/status".into()),
        };
        let mut p = Publisher::connect(address, &options).unwrap();
        p.publish("shack/frequency", &[b'x'; 200], false).unwrap();
        p.close().unwrap();
        let seen = server.join().unwrap();
        assert_eq!(seen[0].1[..10], [0, 4, b'M', b'Q', b'T', b'T', 4, 0x26, 0, 60]);
        assert_eq!(seen[1].0, 0x33);
        assert!(seen[1].1.ends_with(b"online"));
        assert_eq!(seen[2].1.len(), 2 + 15 + 2 + 200);
        assert!(publish_packet("a/#", b"", false, None).is_err());
    }

    #[test]
    fn discovery_payload() {
        let (topic, payload) = discovery(
            "N0CALL",
            "shack",
            &Sensor { key: "Dial", name: "Frequency", unit: Some("Hz"), binary: false },
        );
        assert_eq!(topic, "homeassistant/sensor/shackstack_n0call/dial/config");
        let v: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["state_topic"], "shack/dial");
        assert!(v.get("command_topic").is_none());
    }
}
