//! A client for the station service's HTTP API (`docs/remote.md`), so the desktop app can run
//! another computer's station. Plain HTTP over the standard library only: the service has no TLS,
//! and the same code runs on Windows, macOS and Linux. Nothing here can key a radio; the service
//! refuses that to any network client.

mod saved;
pub use saved::Saved;

use shackstack_domain::protocol::{Command, Reply, StationError};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_PORT: u16 = 14747;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// A spectrum frame is a few hundred kilobytes; anything near this is not a station service.
const MAX_REPLY: usize = 64 << 20;

#[derive(Debug, Clone)]
pub struct Remote {
    /// `host:port` as it is sent in the `Host` header, which the service checks.
    address: String,
    token: String,
}

fn unreachable(message: impl std::fmt::Display) -> StationError {
    StationError::new("unreachable", format!("Station service is not reachable: {message}"))
}

impl Remote {
    /// Accepts `http://host:port`, `host:port` or `host` (port 14747), with an optional trailing `/`.
    pub fn new(url: &str, token: &str) -> Result<Self, String> {
        let url = url.trim();
        if url.starts_with("https://") {
            return Err("The station service has no TLS: use http://, or tunnel over SSH.".into());
        }
        let rest = url.strip_prefix("http://").unwrap_or(url).trim_end_matches('/');
        if rest.is_empty() || rest.contains(['/', '?', '#', ' ', '@']) || rest.contains("://") {
            return Err("Give the station as host:port, for example 10.0.0.231:14747.".into());
        }
        let has_port = match rest.strip_prefix('[') {
            Some(v6) => v6.contains("]:"),
            None => rest.contains(':'),
        };
        let address = if has_port { rest.to_string() } else { format!("{rest}:{DEFAULT_PORT}") };
        address.to_socket_addrs().map_err(|e| format!("Cannot find {address}: {e}"))?;
        let token = token.trim();
        if token.contains(['\r', '\n']) {
            return Err("The access token has an invalid character.".into());
        }
        Ok(Self { address, token: token.to_string() })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Reaches the service and has the token accepted.
    pub fn verify(&self) -> Result<(), String> {
        let (status, _) = self.request("GET", "/api/health", None).map_err(|e| e.message)?;
        if status != 200 {
            return Err(format!(
                "{} answered, but it is not a station service (HTTP {status}).",
                self.address
            ));
        }
        self.command(&Command::Snapshot { after: 0, modules_rev: 0 }).map(drop).map_err(|e| e.message)
    }

    pub fn command(&self, command: &Command) -> Result<Reply, StationError> {
        let body = serde_json::to_vec(command).map_err(|e| StationError::new("encode", e.to_string()))?;
        let (status, reply) = self.request("POST", "/api/command", Some((&body, "application/json")))?;
        if status == 200 {
            return serde_json::from_slice(&reply).map_err(|e| {
                StationError::new("reply", format!("The station's reply was not understood: {e}"))
            });
        }
        Err(failure(status, &reply))
    }

    /// One frame of the waterfall, as the service sends it.
    pub fn spectrum(&self, from: u32) -> Result<Vec<u8>, StationError> {
        let (status, reply) = self.request("GET", &format!("/api/spectrum?from={from}"), None)?;
        if status == 200 {
            Ok(reply)
        } else {
            Err(failure(status, &reply))
        }
    }

    /// Takes (`true`) or gives up (`false`) transmit control; the holder afterwards.
    pub fn lease(&self, take: bool) -> Result<Option<String>, StationError> {
        let body = if take { "true" } else { "false" };
        let (status, reply) =
            self.request("POST", "/api/lease", Some((body.as_bytes(), "application/json")))?;
        if status == 200 {
            return serde_json::from_slice(&reply).map_err(|e| {
                StationError::new("reply", format!("The station's reply was not understood: {e}"))
            });
        }
        Err(failure(status, &reply))
    }

    /// Received audio from sample number `from` on: its rate, the number of its first
    /// sample, and the samples (mono). Not heard until the station has been asked to
    /// listen with a headset of `remote:headset`.
    pub fn audio(&self, from: u64) -> Result<(u32, u64, Vec<f32>), StationError> {
        let (status, reply) = self.request("GET", &format!("/api/audio?from={from}"), None)?;
        if status != 200 {
            return Err(failure(status, &reply));
        }
        let short = || StationError::new("reply", "The station's audio was not understood.");
        let head = reply.get(..16).ok_or_else(short)?;
        let rate = u32::from_le_bytes(head[0..4].try_into().map_err(|_| short())?);
        let count = u32::from_le_bytes(head[4..8].try_into().map_err(|_| short())?) as usize;
        let first = u64::from_le_bytes(head[8..16].try_into().map_err(|_| short())?);
        let pcm = reply.get(16..16 + count * 2).ok_or_else(short)?;
        let samples =
            pcm.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
        Ok((rate, first, samples))
    }

    /// Sends microphone audio (mono) for a talk. `false` when the station is not
    /// waiting for any.
    pub fn mic(&self, rate: u32, samples: &[f32]) -> Result<bool, StationError> {
        let pcm: Vec<u8> =
            samples.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
        let (status, reply) =
            self.request("POST", &format!("/api/mic?rate={rate}"), Some((&pcm, "application/octet-stream")))?;
        if status == 200 {
            return Ok(reply == b"true");
        }
        Err(failure(status, &reply))
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&[u8], &str)>,
    ) -> Result<(u16, Vec<u8>), StationError> {
        let addrs = self.address.to_socket_addrs().map_err(unreachable)?;
        let mut last = None;
        let mut stream = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = Some(e),
            }
        }
        let mut stream =
            stream.ok_or_else(|| unreachable(last.map_or("no address".into(), |e| e.to_string())))?;
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nx-shackstack-client: desktop\r\nx-shackstack-request-id: {}\r\n",
            self.address,
            request_id()
        );
        if !self.token.is_empty() {
            head.push_str(&format!("authorization: Bearer {}\r\n", self.token));
        }
        if let Some((body, kind)) = body {
            head.push_str(&format!("content-type: {kind}\r\ncontent-length: {}\r\n", body.len()));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(body.map_or(&[][..], |(b, _)| b));
        stream.write_all(&bytes).map_err(unreachable)?;
        let mut reply = Vec::new();
        stream.take(MAX_REPLY as u64 + 1).read_to_end(&mut reply).map_err(unreachable)?;
        if reply.len() > MAX_REPLY {
            return Err(unreachable("the reply is too large"));
        }
        parse(&reply).map_err(unreachable)
    }
}

/// A reply that is not a success: the service's own error when it sent one.
fn failure(status: u16, body: &[u8]) -> StationError {
    serde_json::from_slice::<StationError>(body).unwrap_or_else(|_| match status {
        401 => StationError::new("unauthorized", "The station did not accept the access token."),
        403 => StationError::new("forbidden", "The station refused this request."),
        _ => StationError::new("http", format!("The station answered HTTP {status}.")),
    })
}

/// Unique per request: the service refuses a repeated id on anything that changes state.
fn request_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{:x}-{nanos:x}-{:x}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))
}

fn parse(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("the reply ended early")?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| "the reply header is not text")?;
    let body = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("the reply is not HTTP")?;
    let header = |name: &str| {
        lines.clone().find_map(|l| {
            let (key, value) = l.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_string())
        })
    };
    if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        return Ok((status, dechunk(body)?));
    }
    if let Some(length) = header("content-length").and_then(|v| v.parse::<usize>().ok()) {
        if body.len() < length {
            return Err("the reply ended early".into());
        }
        return Ok((status, body[..length].to_vec()));
    }
    Ok((status, body.to_vec()))
}

fn dechunk(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let end = body.windows(2).position(|w| w == b"\r\n").ok_or("the reply ended early")?;
        let size = std::str::from_utf8(&body[..end]).map_err(|_| "bad chunk")?;
        let size = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "bad chunk")?;
        body = &body[end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if body.len() < size + 2 {
            return Err("the reply ended early".into());
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
    }
}

#[cfg(test)]
mod tests;
