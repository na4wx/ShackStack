//! Joins frames on one audio frequency into messages, following the grouping in
//! JS8Call's main window (GPL-3.0-or-later). Nothing here replies to anything.

use crate::varicode::{self, Content, ELSEWHERE, FIRST, LAST};
use std::collections::VecDeque;

/// A message heard from its first frame to its last.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub from: String,
    /// A callsign or group; empty for free text with no addressee.
    pub to: String,
    /// Command and text, without the addressee.
    pub body: String,
    /// The line as JS8Call prints it.
    pub line: String,
    pub frames: usize,
}

struct Header {
    from: String,
    to: String,
    command: &'static str,
    number: Option<String>,
    /// The command frame also ended the transmission, so no check follows.
    alone: bool,
}

struct Buffer {
    freq_hz: f32,
    last_s: f64,
    calls: VecDeque<String>,
    header: Option<Header>,
    text: String,
    frames: usize,
}

pub struct Assembler {
    period_s: f64,
    /// How far a station may drift between frames.
    tolerance_hz: f32,
    buffers: Vec<Buffer>,
}

impl Assembler {
    pub fn new(period_s: f64, tolerance_hz: f32) -> Self {
        Self { period_s, tolerance_hz, buffers: Vec::new() }
    }

    /// Takes one frame, received at `at_s`, and returns the message it ends.
    pub fn frame(&mut self, at_s: f64, freq_hz: f32, bits: u8, content: &Content) -> Option<Message> {
        let timeout = (3.0 * self.period_s).max(90.0);
        self.buffers.retain(|b| at_s - b.last_s <= timeout);
        let near = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, b)| (b.freq_hz - freq_hz).abs() <= self.tolerance_hz)
            .min_by(|a, b| (a.1.freq_hz - freq_hz).abs().total_cmp(&(b.1.freq_hz - freq_hz).abs()))
            .map(|(i, _)| i);
        // Beacons stand alone and leave a message in progress untouched.
        if matches!(content, Content::Beacon { .. }) {
            return None;
        }
        let mut buffer = match near {
            Some(i) if bits & FIRST == 0 => self.buffers.remove(i),
            other => {
                if let Some(i) = other {
                    self.buffers.remove(i);
                }
                // Without the first frame the sender or addressee may be unknown;
                // only a command that names both is taken up midway.
                let complete = matches!(content, Content::Directed { from, .. } if !from.is_empty());
                if bits & FIRST == 0 && !complete {
                    return None;
                }
                Buffer {
                    freq_hz,
                    last_s: at_s,
                    calls: VecDeque::new(),
                    header: None,
                    text: String::new(),
                    frames: 0,
                }
            }
        };
        // A period with nothing heard means a frame was lost.
        if buffer.frames > 0 && at_s - buffer.last_s > 1.5 * self.period_s {
            buffer.text.push('…');
        }
        buffer.freq_hz = freq_hz;
        buffer.last_s = at_s;
        buffer.frames += 1;
        match content {
            Content::Beacon { .. } => {}
            Content::Compound { call, .. } => buffer.calls.push_back(call.clone()),
            Content::Directed { from, to, command, number } => {
                buffer.header = Some(Header {
                    from: if from.is_empty() { ELSEWHERE.into() } else { from.clone() },
                    to: to.clone(),
                    command,
                    number: number.clone(),
                    alone: bits & LAST != 0,
                });
                buffer.text.clear();
            }
            Content::Data { text } => buffer.text.push_str(text),
        }
        if bits & LAST == 0 {
            self.buffers.push(buffer);
            return None;
        }
        finish(buffer)
    }
}

fn finish(mut buffer: Buffer) -> Option<Message> {
    let text = buffer.text.trim().to_string();
    let Some(mut header) = buffer.header else {
        // Free text: "CALL: words".
        let (from, body) = text.split_once(':')?;
        varicode::callsign(from)?;
        let body = body.trim();
        let first = body.split([' ', '>']).next().unwrap_or("");
        let to = if varicode::callsign(first).is_some() { first } else { "" };
        let rest = body[to.len()..].trim();
        return Some(Message {
            from: from.to_string(),
            to: to.to_string(),
            body: rest.to_string(),
            line: text.clone(),
            frames: buffer.frames,
        });
    };
    for side in [&mut header.from, &mut header.to] {
        if side == ELSEWHERE {
            *side = buffer.calls.pop_front()?;
        }
    }
    let mut text = text;
    if !header.alone && !text.is_empty() && varicode::command_is_checked(header.command) {
        // "words ABC": a message whose check fails is discarded.
        let cut = text.len().checked_sub(4).filter(|&c| text.is_char_boundary(c))?;
        let (words, check) = text.split_at(cut);
        if check.strip_prefix(' ') != Some(&varicode::checksum16(words)) {
            return None;
        }
        text = words.to_string();
    }
    let number = header.number.unwrap_or_default();
    let body = [header.command.trim(), &number, &text]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let mut line = format!("{}: {}{}", header.from, header.to, header.command);
    for part in [&number, &text] {
        if !part.is_empty() {
            if !line.ends_with(' ') {
                line.push(' ');
            }
            line.push_str(part);
        }
    }
    Some(Message {
        from: header.from,
        to: header.to,
        body,
        line: line.trim_end().to_string(),
        frames: buffer.frames,
    })
}
