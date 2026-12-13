//! The one ardopcf modem in this process. Upstream keeps all its state in C
//! globals, so every use goes through one lock and one owner.

use std::ffi::{c_char, c_int, CString};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The modem's sample rate.
pub const RATE: u32 = 12_000;
/// Samples handed to the modem at a time (20 ms).
pub(crate) const BLOCK: usize = 240;

extern "C" {
    fn ssk_reset(arq: c_int);
    fn ssk_command(text: *const c_char);
    fn ssk_rx(samples: *mut i16, n: c_int, timers: c_int);
    fn ssk_fec(data: *mut u8, len: c_int, mode: *const c_char, repeats: c_int, limit: usize) -> c_int;
    fn ssk_id();
    fn ssk_send(data: *mut u8, len: c_int) -> c_int;
    fn ssk_tx_len() -> usize;
    fn ssk_tx() -> *const i16;
    fn ssk_tx_clear();
    fn ssk_events_len() -> usize;
    fn ssk_events() -> *const u8;
    fn ssk_events_clear();
}

pub(crate) enum Event {
    /// Bytes for the host, tagged `FEC`, `ARQ`, `ERR` or `IDF` by the modem.
    Data { tag: [u8; 3], bytes: Vec<u8> },
    /// A command port line: replies, faults and link state.
    Line(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Owner {
    Nobody,
    Receiver(u64),
    Link(u64),
}

pub(crate) struct Modem {
    pub(crate) owner: Owner,
    serial: u64,
}

static MODEM: Mutex<Modem> = Mutex::new(Modem { owner: Owner::Nobody, serial: 0 });

pub(crate) fn lock() -> MutexGuard<'static, Modem> {
    MODEM.lock().unwrap_or_else(PoisonError::into_inner)
}

// Every method needs `&mut Modem`, which only the lock provides.
impl Modem {
    pub(crate) fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    pub(crate) fn reset(&mut self, arq: bool) {
        // SAFETY: the lock is held, so nothing else touches the C globals.
        unsafe { ssk_reset(c_int::from(arq)) }
    }

    /// Runs a host command; a `FAULT` reply is returned as the error.
    pub(crate) fn command(&mut self, text: &str) -> Result<(), String> {
        let text = CString::new(text).map_err(|_| "A command cannot contain NUL.".to_string())?;
        // SAFETY: lock held; the C side copies the string.
        unsafe { ssk_command(text.as_ptr()) }
        let fault = self.events().into_iter().find_map(|e| match e {
            Event::Line(line) => line.strip_prefix("FAULT ").map(str::to_string),
            Event::Data { .. } => None,
        });
        fault.map_or(Ok(()), Err)
    }

    /// `samples` is at most [`BLOCK`] long.
    pub(crate) fn receive(&mut self, samples: &[i16], timers: bool) {
        let mut block = [0i16; BLOCK];
        block[..samples.len()].copy_from_slice(samples);
        // SAFETY: lock held; the buffer holds `samples.len()` valid samples.
        unsafe { ssk_rx(block.as_mut_ptr(), samples.len() as c_int, c_int::from(timers)) }
    }

    pub(crate) fn fec(&mut self, data: &[u8], mode: &str, repeats: u32, limit: usize) -> bool {
        let Ok(mode) = CString::new(mode) else { return false };
        let mut data = data.to_vec();
        // SAFETY: lock held; upstream copies the data into its own queue.
        unsafe {
            ssk_fec(data.as_mut_ptr(), data.len() as c_int, mode.as_ptr(), repeats as c_int, limit) != 0
        }
    }

    pub(crate) fn id_frame(&mut self) {
        // SAFETY: lock held.
        unsafe { ssk_id() }
    }

    pub(crate) fn queue(&mut self, data: &[u8]) -> usize {
        let mut data = data.to_vec();
        // SAFETY: lock held; upstream copies the data into its own queue.
        unsafe { ssk_send(data.as_mut_ptr(), data.len() as c_int) as usize }
    }

    /// Takes the audio the modem has asked to transmit.
    pub(crate) fn transmitted(&mut self) -> Vec<f32> {
        // SAFETY: lock held; the pointer is valid for the reported length until
        // the next call into the modem.
        unsafe {
            let len = ssk_tx_len();
            if len == 0 {
                return Vec::new();
            }
            let out = std::slice::from_raw_parts(ssk_tx(), len).iter().map(|&s| f32::from(s) / 32_768.0);
            let out = out.collect();
            ssk_tx_clear();
            out
        }
    }

    pub(crate) fn events(&mut self) -> Vec<Event> {
        // SAFETY: as in `transmitted`.
        let raw = unsafe {
            let len = ssk_events_len();
            if len == 0 {
                return Vec::new();
            }
            let raw = std::slice::from_raw_parts(ssk_events(), len).to_vec();
            ssk_events_clear();
            raw
        };
        let mut events = Vec::new();
        let mut at = 0;
        while at + 3 <= raw.len() {
            let kind = raw[at];
            let len = usize::from(raw[at + 1]) | usize::from(raw[at + 2]) << 8;
            let Some(body) = raw.get(at + 3..at + 3 + len) else { break };
            at += 3 + len;
            match (kind, body.len()) {
                (1, 3..) => {
                    events.push(Event::Data { tag: [body[0], body[1], body[2]], bytes: body[3..].to_vec() })
                }
                (2, _) => events.push(Event::Line(String::from_utf8_lossy(body).into_owned())),
                _ => {}
            }
        }
        events
    }
}

pub(crate) fn to_i16(sample: f32) -> i16 {
    (sample * 32_767.0).clamp(-32_768.0, 32_767.0) as i16
}
