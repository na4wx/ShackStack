//! The C interface of `csrc/`: JS8Call's decoder, encoder and word tables.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};

type Found = unsafe extern "C" fn(*mut c_void, c_int, f32, f32, c_int, f32, *const c_char);

extern "C" {
    fn js8_decode(
        submode: c_int,
        samples: *const i16,
        count: usize,
        low: c_int,
        high: c_int,
        near: c_int,
        found: Found,
        context: *mut c_void,
        error: *mut c_char,
        error_size: usize,
    ) -> c_int;
    fn js8_tones(kind: c_int, modified: c_int, frame: *const c_char, tones: *mut c_int) -> c_int;
    fn js8_jsc(table: c_int, at: c_uint, size: *mut c_int, index: *mut c_int) -> *const c_char;
}

/// One frame as the decoder reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub snr_db: i32,
    pub dt_s: f32,
    pub freq_hz: f32,
    /// The three frame-type bits: first, last and data.
    pub bits: u8,
    /// Below [`crate::submode::LOW_QUALITY`] the decode is doubtful.
    pub quality: f32,
    pub frame: String,
}

unsafe extern "C" fn collect(
    context: *mut c_void,
    snr_db: c_int,
    dt_s: f32,
    freq_hz: f32,
    kind: c_int,
    quality: f32,
    frame: *const c_char,
) {
    // SAFETY: `context` is the vector passed to `js8_decode` below, which calls
    // back only while it runs, with a terminated string.
    let (out, frame) = unsafe { (&mut *context.cast::<Vec<Raw>>(), CStr::from_ptr(frame)) };
    let frame = frame.to_string_lossy().into_owned();
    out.push(Raw { snr_db, dt_s, freq_hz, bits: kind as u8, quality, frame });
}

/// Decodes one period of 12 kHz audio.
pub fn decode(submode: i32, samples: &[i16], low: i32, high: i32, near: i32) -> Result<Vec<Raw>, String> {
    let mut out: Vec<Raw> = Vec::new();
    let mut error = [0 as c_char; 160];
    // SAFETY: the pointers and lengths describe live buffers, and `collect`
    // receives the vector it expects.
    let status = unsafe {
        js8_decode(
            submode,
            samples.as_ptr(),
            samples.len(),
            low,
            high,
            near,
            collect,
            (&mut out as *mut Vec<Raw>).cast(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        // SAFETY: the callee terminates what it writes, and the buffer starts zeroed.
        return Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned());
    }
    Ok(out)
}

/// The 79 tones of a frame, or `None` if it is not 12 characters of the set.
pub fn tones(bits: u8, modified_costas: bool, frame: &str) -> Option<[u8; 79]> {
    if frame.len() != 12 || frame.contains('\0') {
        return None;
    }
    let frame = std::ffi::CString::new(frame).ok()?;
    let mut tones = [0 as c_int; 79];
    // SAFETY: the frame holds 12 characters and `tones` has room for 79.
    let status = unsafe {
        js8_tones(c_int::from(bits), c_int::from(modified_costas), frame.as_ptr(), tones.as_mut_ptr())
    };
    (status == 0).then(|| tones.map(|t| t as u8))
}

#[derive(Debug, Clone, Copy)]
pub enum Table {
    Map = 0,
    List = 1,
    Prefix = 2,
}

/// An entry of a JSC table: its Latin-1 bytes, its size and its index.
pub fn jsc(table: Table, at: u32) -> Option<(&'static [u8], usize, usize)> {
    let (mut size, mut index) = (0, 0);
    // SAFETY: the callee checks the bounds; the strings are static.
    unsafe {
        let text = js8_jsc(table as c_int, at, &mut size, &mut index);
        (!text.is_null()).then(|| (CStr::from_ptr(text).to_bytes(), size as usize, index as usize))
    }
}
