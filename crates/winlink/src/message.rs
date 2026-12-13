//! The B2 message format: headers, then the body and each attachment at the
//! lengths the headers give.

use crate::{Error, MAX_MESSAGE};

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Message {
    /// Message identifier, at most 12 characters; see [`new_mid`].
    pub mid: String,
    /// `YYYY/MM/DD HH:MM`, UTC.
    pub date: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    /// The originating mailbox, normally the sender's callsign.
    pub mbo: String,
    pub body: String,
    pub attachments: Vec<Attachment>,
}

fn bad(text: &str) -> Error {
    Error::Message(text.into())
}

fn latin1(text: &str) -> Option<Vec<u8>> {
    text.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect()
}

/// A header value: one line, printable.
fn header_safe(value: &str) -> bool {
    !value.chars().any(char::is_control)
}

/// A new identifier of 12 letters and digits. `seed` must differ between
/// messages: callsign, time to the nanosecond and a counter will do.
pub fn new_mid(seed: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    crate::md5::md5(seed)[..12].iter().map(|b| ALPHABET[usize::from(b & 31)] as char).collect()
}

/// Formats a Unix time as the `Date` header wants it.
pub fn date(unix_s: i64) -> String {
    chrono::DateTime::from_timestamp(unix_s, 0).unwrap_or_default().format("%Y/%m/%d %H:%M").to_string()
}

impl Message {
    /// The bytes that are compressed and sent. Text is ISO-8859-1 where it can
    /// be, as Winlink clients expect, and UTF-8 (declared) otherwise.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        if self.mid.is_empty()
            || self.mid.len() > 12
            || !self.mid.bytes().all(|b| b.is_ascii_graphic() && b != b'/' && b != b'\\')
        {
            return Err(bad("the identifier must be 1 to 12 printable characters"));
        }
        if self.from.is_empty() || self.to.is_empty() {
            return Err(bad("a sender and at least one recipient are needed"));
        }
        let headers = [&self.date, &self.from, &self.mbo, &self.subject];
        let mut all = headers.into_iter().chain(&self.to).chain(&self.cc);
        if !all.all(|v| header_safe(v)) || self.attachments.iter().any(|a| !header_safe(&a.name)) {
            return Err(bad("a header cannot contain line breaks"));
        }
        if !self.subject.is_ascii() || self.subject.len() > 128 {
            return Err(bad("the subject is at most 128 ASCII characters"));
        }
        let text = self.body.replace("\r\n", "\n").replace('\n', "\r\n");
        let (charset, body) = match latin1(&text) {
            Some(bytes) => ("ISO-8859-1", bytes),
            None => ("UTF-8", text.into_bytes()),
        };
        let mut head =
            format!("Mid: {}\r\nDate: {}\r\nType: Private\r\nFrom: {}\r\n", self.mid, self.date, self.from);
        for to in &self.to {
            head += &format!("To: {to}\r\n");
        }
        for cc in &self.cc {
            head += &format!("Cc: {cc}\r\n");
        }
        head += &format!(
            "Subject: {}\r\nMbo: {}\r\nContent-Type: text/plain; charset={charset}\r\n\
             Content-Transfer-Encoding: 8bit\r\nBody: {}\r\n",
            self.subject,
            self.mbo,
            body.len()
        );
        for a in &self.attachments {
            if a.name.is_empty() || !a.name.is_ascii() {
                return Err(bad("attachment names must be ASCII"));
            }
            head += &format!("File: {} {}\r\n", a.data.len(), a.name);
        }
        head += "\r\n";
        let mut out = head.into_bytes();
        out.extend(body);
        out.extend_from_slice(b"\r\n");
        for a in &self.attachments {
            out.extend_from_slice(&a.data);
            out.extend_from_slice(b"\r\n");
        }
        if out.len() > MAX_MESSAGE {
            return Err(bad("larger than the size limit"));
        }
        Ok(out)
    }

    /// Parses a received message. Attachment names are reduced to their last
    /// path component.
    pub fn parse(data: &[u8]) -> Result<Self, Error> {
        let end =
            data.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| bad("no end to the headers"))?;
        let mut message = Message::default();
        let mut body_length = None;
        let mut files = Vec::new();
        let mut utf8 = false;
        for line in data[..end].split(|&b| b == b'\n') {
            let line: String = line.iter().filter(|&&b| b != b'\r').map(|&b| char::from(b)).collect();
            let Some((name, value)) = line.split_once(':') else { continue };
            let value = value.trim().to_string();
            match name.to_ascii_lowercase().as_str() {
                "mid" => message.mid = value,
                "date" => message.date = value,
                "from" => message.from = value,
                "to" => message.to.push(value),
                "cc" => message.cc.push(value),
                "subject" => message.subject = value,
                "mbo" => message.mbo = value,
                "content-type" => utf8 = value.to_ascii_lowercase().contains("utf-8"),
                "body" => body_length = value.parse::<usize>().ok(),
                "file" => {
                    let (size, file) = value.split_once(' ').ok_or_else(|| bad("bad File header"))?;
                    let size: usize = size.parse().map_err(|_| bad("bad File size"))?;
                    let file = file.rsplit(['/', '\\']).next().unwrap_or("").trim();
                    let file = match file {
                        "" | "." | ".." => "attachment",
                        other => other,
                    };
                    files.push((file.to_string(), size));
                }
                _ => {}
            }
        }
        if message.mid.is_empty() {
            return Err(bad("no Mid header"));
        }
        let mut rest = &data[end + 4..];
        let mut take = |length: usize| -> Result<Vec<u8>, Error> {
            if length > rest.len() {
                return Err(bad("shorter than its headers say"));
            }
            let (part, after) = rest.split_at(length);
            rest = after.strip_prefix(b"\r\n").unwrap_or(after);
            Ok(part.to_vec())
        };
        let body = take(body_length.ok_or_else(|| bad("no Body header"))?)?;
        message.body = if utf8 {
            String::from_utf8_lossy(&body).into_owned()
        } else {
            body.iter().map(|&b| char::from(b)).collect()
        };
        for (name, size) in files {
            message.attachments.push(Attachment { name, data: take(size)? });
        }
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_and_parses_with_attachments() {
        let message = Message {
            mid: new_mid(b"N0CALL 1"),
            date: date(1_700_000_000),
            from: "N0CALL".into(),
            to: vec!["N0AAA".into(), "SMTP:someone@example.com".into()],
            cc: vec!["N0BBB".into()],
            subject: "Test".into(),
            mbo: "N0CALL".into(),
            body: "Grüße\r\nsecond line".into(),
            attachments: vec![Attachment { name: "a b.bin".into(), data: vec![0, 13, 10, 255] }],
        };
        assert_eq!(message.date, "2023/11/14 22:13");
        assert_eq!(message.mid.len(), 12);
        let bytes = message.to_bytes().unwrap();
        assert!(bytes.starts_with(format!("Mid: {}\r\nDate: 2023/11/14", message.mid).as_bytes()));
        assert_eq!(Message::parse(&bytes).unwrap(), message);
        let mut utf8 = message.clone();
        utf8.body = "snow \u{2603}".into();
        assert_eq!(Message::parse(&utf8.to_bytes().unwrap()).unwrap(), utf8);
    }

    #[test]
    fn hostile_input_is_refused_or_made_harmless() {
        let parsed =
            Message::parse(b"Mid: A\r\nBody: 2\r\nFile: 1 ../../etc/passwd\r\n\r\nhi\r\nx\r\n").unwrap();
        assert_eq!(parsed.attachments[0].name, "passwd");
        assert!(Message::parse(b"Mid: A\r\nBody: 99999999\r\n\r\nhi").is_err());
        assert!(Message::parse(b"Mid: A\r\n\r\nhi").is_err());
        let mut injected = Message {
            mid: "A".into(),
            from: "N0CALL".into(),
            to: vec!["N0AAA".into()],
            subject: "x\r\nTo: other".into(),
            ..Message::default()
        };
        assert!(injected.to_bytes().is_err());
        injected.subject.clear();
        assert!(injected.to_bytes().is_ok());
    }
}
