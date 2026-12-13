//! The parts of codec2 and libm17 this crate calls.

use std::ffi::{c_char, c_int, c_void};

pub const FREEDV_MODE_1600: c_int = 0;
pub const FREEDV_MODE_700C: c_int = 6;
pub const FREEDV_MODE_700D: c_int = 7;
pub const FREEDV_MODE_700E: c_int = 13;
pub const CODEC2_MODE_3200: c_int = 0;
pub const CODEC2_MODE_1600: c_int = 2;
/// LSF bytes: destination 6, source 6, type 2, meta 14, CRC 2.
pub type Lsf = [u8; 30];

#[repr(C)]
pub struct FreeDv {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Codec2 {
    _private: [u8; 0],
}

extern "C" {
    pub fn freedv_open(mode: c_int) -> *mut FreeDv;
    pub fn freedv_close(f: *mut FreeDv);
    pub fn freedv_tx(f: *mut FreeDv, mod_out: *mut i16, speech_in: *mut i16);
    pub fn freedv_rx(f: *mut FreeDv, speech_out: *mut i16, demod_in: *mut i16) -> c_int;
    pub fn freedv_nin(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_n_speech_samples(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_n_max_speech_samples(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_n_nom_modem_samples(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_speech_sample_rate(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_modem_sample_rate(f: *mut FreeDv) -> c_int;
    pub fn freedv_get_modem_stats(f: *mut FreeDv, sync: *mut c_int, snr_est: *mut f32);
    pub fn freedv_set_squelch_en(f: *mut FreeDv, on: bool);
    pub fn freedv_set_snr_squelch_thresh(f: *mut FreeDv, db: f32);
    pub fn freedv_set_clip(f: *mut FreeDv, on: bool);
    pub fn freedv_set_tx_bpf(f: *mut FreeDv, on: c_int);
    pub fn freedv_set_callback_txt(
        f: *mut FreeDv,
        rx: Option<unsafe extern "C" fn(*mut c_void, c_char)>,
        tx: Option<unsafe extern "C" fn(*mut c_void) -> c_char>,
        state: *mut c_void,
    );

    pub fn codec2_create(mode: c_int) -> *mut Codec2;
    pub fn codec2_destroy(c: *mut Codec2);
    pub fn codec2_encode(c: *mut Codec2, bytes: *mut u8, speech_in: *mut i16);
    pub fn codec2_decode(c: *mut Codec2, speech_out: *mut i16, bytes: *const u8);
    pub fn codec2_samples_per_frame(c: *mut Codec2) -> c_int;

    pub static rrc_taps_10: [f32; 81];
    pub fn set_LSF(
        lsf: *mut u8,
        src: *const c_char,
        dst: *const c_char,
        lsf_type: u16,
        meta: *const u8,
    ) -> i8;
    pub fn decode_callsign_bytes(out: *mut c_char, bytes: *const u8);
    pub fn CRC_M17(data: *const u8, len: u16) -> u16;
    pub fn gen_preamble_i8(out: *mut i8, count: *mut u32, preamble: c_int);
    pub fn gen_eot_i8(out: *mut i8, count: *mut u32);
    pub fn gen_frame_i8(
        out: *mut i8,
        data: *const u8,
        frame_type: c_int,
        lsf: *const u8,
        lich_cnt: u8,
        fn_: u16,
    ) -> i8;
    pub fn sdv_m17_decode_lsf(lsf: *mut u8, pld: *const f32) -> u32;
    pub fn sdv_m17_decode_stream(
        data: *mut u8,
        lich: *mut u8,
        fn_: *mut u16,
        lich_cnt: *mut u8,
        pld: *const f32,
    ) -> u32;
}

/// A codec2 vocoder, freed on drop.
pub struct Vocoder {
    raw: *mut Codec2,
    /// Speech samples per codec frame, at 8 kHz.
    pub samples: usize,
}

// SAFETY: the state is owned by this value alone and codec2 keeps no thread-local data.
unsafe impl Send for Vocoder {}

impl Vocoder {
    pub fn new(mode: c_int) -> Option<Self> {
        // SAFETY: plain constructor; null is checked.
        let raw = unsafe { codec2_create(mode) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` is a live codec2 state.
        let samples = unsafe { codec2_samples_per_frame(raw) } as usize;
        Some(Self { raw, samples })
    }

    /// `speech` holds one frame; `bytes` receives the codec's packed bits (8 bytes at most).
    pub fn encode(&mut self, speech: &mut [i16], bytes: &mut [u8]) {
        assert!(speech.len() == self.samples && bytes.len() >= 8);
        // SAFETY: sizes checked above; both modes used here produce 8 bytes.
        unsafe { codec2_encode(self.raw, bytes.as_mut_ptr(), speech.as_mut_ptr()) }
    }

    pub fn decode(&mut self, bytes: &[u8], speech: &mut [i16]) {
        assert!(speech.len() == self.samples && bytes.len() >= 8);
        // SAFETY: sizes checked above.
        unsafe { codec2_decode(self.raw, speech.as_mut_ptr(), bytes.as_ptr()) }
    }
}

impl Drop for Vocoder {
    fn drop(&mut self) {
        // SAFETY: created by codec2_create and dropped once.
        unsafe { codec2_destroy(self.raw) }
    }
}
