//! Safe wrapper over `csrc/wrapper.h`.

use std::ffi::{c_char, c_int, CString};

const TEXT: usize = 36;
const SYMBOLS: usize = 105;
const CALLS: usize = 256;
const MAX_DECODES: usize = 50;

#[repr(C)]
#[derive(Clone, Copy)]
struct RawDecode {
    freq_hz: f32,
    time_s: f32,
    score: i32,
    text: [c_char; TEXT],
    tones: [u8; SYMBOLS],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Call {
    call: [c_char; 12],
    hash: u32,
}

#[repr(C)]
pub struct Calls {
    entry: [Call; CALLS],
    next: u32,
}

impl Calls {
    pub fn new() -> Box<Self> {
        Box::new(Self { entry: [Call { call: [0; 12], hash: 0 }; CALLS], next: 0 })
    }
}

extern "C" {
    fn shackstack_ft8_decode(
        samples: *const f32,
        count: c_int,
        sample_rate: c_int,
        ft4: c_int,
        calls: *mut Calls,
        out: *mut RawDecode,
        max_out: c_int,
    ) -> c_int;
}

#[derive(Debug, Clone)]
pub struct Decode {
    pub freq_hz: f32,
    pub time_s: f32,
    pub score: i32,
    pub message: String,
    /// Channel symbols (79 for FT8, 105 for FT4).
    pub tones: Vec<u8>,
}

extern "C" {
    fn shackstack_ft8_encode(
        message: *const c_char,
        ft4: c_int,
        calls: *mut Calls,
        tones: *mut u8,
        max_tones: c_int,
        canonical: *mut c_char,
    ) -> c_int;
}

/// Channel symbols for a message and the text a receiver will show for it.
pub fn encode(message: &str, ft4: bool) -> Option<(String, Vec<u8>)> {
    let message = CString::new(message).ok()?;
    let mut tones = [0u8; 128];
    let mut canonical = [0 as c_char; TEXT];
    let mut calls = Calls::new();
    // SAFETY: the string is NUL-terminated and both outputs have the advertised sizes.
    let n = unsafe {
        shackstack_ft8_encode(
            message.as_ptr(),
            c_int::from(ft4),
            &mut *calls,
            tones.as_mut_ptr(),
            tones.len() as c_int,
            canonical.as_mut_ptr(),
        )
    };
    let n = usize::try_from(n).ok()?;
    let bytes: Vec<u8> = canonical.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect();
    Some((String::from_utf8_lossy(&bytes).into_owned(), tones[..n].to_vec()))
}

/// One pass. `None` if the sample rate is unsupported or memory ran out.
pub(crate) fn decode_once(
    samples: &[f32],
    sample_rate: u32,
    ft4: bool,
    calls: &mut Calls,
) -> Option<Vec<Decode>> {
    let empty = RawDecode { freq_hz: 0.0, time_s: 0.0, score: 0, text: [0; TEXT], tones: [0; SYMBOLS] };
    let mut out = [empty; MAX_DECODES];
    let count = c_int::try_from(samples.len()).ok()?;
    let rate = c_int::try_from(sample_rate).ok()?;
    // SAFETY: pointers and lengths describe live buffers; `Calls` matches the C layout.
    let n = unsafe {
        shackstack_ft8_decode(
            samples.as_ptr(),
            count,
            rate,
            c_int::from(ft4),
            calls,
            out.as_mut_ptr(),
            MAX_DECODES as c_int,
        )
    };
    let n = usize::try_from(n).ok()?;
    Some(
        out[..n.min(MAX_DECODES)]
            .iter()
            .map(|d| {
                let bytes: Vec<u8> = d.text.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect();
                Decode {
                    freq_hz: d.freq_hz,
                    time_s: d.time_s,
                    score: d.score,
                    message: String::from_utf8_lossy(&bytes).into_owned(),
                    tones: d.tones[..if ft4 { 105 } else { 79 }].to_vec(),
                }
            })
            .collect(),
    )
}
