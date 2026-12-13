//! HTTP requests as plain values, sent through a [`Transport`].
//!
//! The dependency lock holds no TLS library, so this crate cannot speak HTTPS.
//! The application supplies a [`Transport`] that can; [`PlainHttp`] covers the
//! `http://` services (WSPRnet) and refuses everything else.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::{Error, Result};

/// A request. `Debug` hides the query string and body, which can hold passwords.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let url = self.url.split('?').next().unwrap_or_default();
        write!(f, "{} {url} ({} body bytes, secrets hidden)", self.method, self.body.len())
    }
}

pub const USER_AGENT: &str = concat!("ShackStack/", env!("CARGO_PKG_VERSION"));

impl Request {
    pub fn get(base: &str, query: &[(&str, &str)]) -> Self {
        let url = if query.is_empty() { base.to_string() } else { format!("{base}?{}", form(query)) };
        Request {
            method: "GET",
            url,
            headers: vec![("User-Agent".into(), USER_AGENT.into())],
            body: Vec::new(),
        }
    }

    pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Self {
        Request {
            method: "POST",
            url: url.to_string(),
            headers: vec![
                ("User-Agent".into(), USER_AGENT.into()),
                ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
            ],
            body: form(fields).into_bytes(),
        }
    }
}

/// A secret such as a password or API key; never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

pub trait Transport {
    fn send(&self, request: &Request) -> Result<Response>;
}

pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn form(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// Replies larger than this are refused.
const MAX_REPLY: u64 = 32 * 1024 * 1024;

/// Minimal HTTP/1.1 over TCP. It does not follow redirects.
pub struct PlainHttp {
    pub timeout: Duration,
}

impl Default for PlainHttp {
    fn default() -> Self {
        PlainHttp { timeout: Duration::from_secs(30) }
    }
}

impl Transport for PlainHttp {
    fn send(&self, request: &Request) -> Result<Response> {
        let rest = request
            .url
            .strip_prefix("http://")
            .ok_or_else(|| Error::Invalid("This transport only speaks plain http.".into()))?;
        let split = rest.find(['/', '?']).unwrap_or(rest.len());
        let (host, path) = rest.split_at(split);
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        let authority = if host.contains(':') { host.to_string() } else { format!("{host}:80") };
        if request.url.contains(['\r', '\n', ' ']) {
            return Err(Error::Invalid("The address contains spaces or line breaks.".into()));
        }
        let address = authority.to_socket_addrs()?.next().ok_or_else(|| Error::Io("Unknown host.".into()))?;
        let mut stream = TcpStream::connect_timeout(&address, self.timeout)?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;
        // HTTP/1.0 keeps the reply unchunked.
        let mut head = format!("{} {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n", request.method);
        for (k, v) in &request.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n", request.body.len()));
        stream.write_all(head.as_bytes())?;
        stream.write_all(&request.body)?;
        let mut raw = Vec::new();
        stream.take(MAX_REPLY + 1).read_to_end(&mut raw)?;
        if raw.len() as u64 > MAX_REPLY {
            return Err(Error::Protocol("The reply is too large.".into()));
        }
        let text = String::from_utf8_lossy(&raw);
        let (head, body) =
            text.split_once("\r\n\r\n").ok_or_else(|| Error::Protocol("No HTTP header.".into()))?;
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| Error::Protocol("No HTTP status.".into()))?;
        Ok(Response { status, body: body.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::http_once;

    #[test]
    fn posts_a_form_and_hides_secrets() {
        let (address, server) = http_once("200 OK", "hello");
        let request = Request::post_form(&format!("http://{address}/x"), &[("pw", "a b&c")]);
        assert!(!format!("{request:?}").contains("a+b"));
        let reply = PlainHttp::default().send(&request).unwrap();
        assert_eq!(reply, Response { status: 200, body: "hello".into() });
        let seen = server.join().unwrap();
        assert!(seen.starts_with("POST /x HTTP/1.0\r\n"));
        assert!(seen.ends_with("pw=a+b%26c"));
        assert!(PlainHttp::default().send(&Request::get("https://127.0.0.1/", &[])).is_err());
    }
}
