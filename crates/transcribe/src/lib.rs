//! Speech to text with whisper.cpp, run on this computer. The model file is not
//! shipped; the operator downloads it (see [`MODELS`]).
//!
//! A transcript is a machine's guess, never a decode: callers must label it so
//! and must not log, report or transmit anything from it by itself.

mod detect;

pub use detect::{Detector, Utterance};

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

/// Sample rate the recogniser takes.
pub const RATE: u32 = 16_000;

/// A speech model that can be downloaded.
pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Where the model files come from, pinned to one revision.
pub const MODEL_BASE: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";

pub const MODELS: &[Model] = &[
    Model {
        id: "tiny.en",
        label: "Small and fast (tiny.en)",
        file: "ggml-tiny.en.bin",
        bytes: 77_704_715,
        sha256: "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
    },
    Model {
        id: "base.en",
        label: "Recommended (base.en)",
        file: "ggml-base.en.bin",
        bytes: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
    },
    Model {
        id: "small.en",
        label: "Most accurate, slower (small.en)",
        file: "ggml-small.en.bin",
        bytes: 487_614_201,
        sha256: "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
    },
];

extern "C" {
    fn shackstack_whisper_load(path: *const c_char) -> *mut c_void;
    fn shackstack_whisper_free(ctx: *mut c_void);
    fn shackstack_whisper_run(
        ctx: *mut c_void,
        samples: *const f32,
        n: c_int,
        threads: c_int,
        out: *mut c_char,
        size: c_int,
    ) -> c_int;
}

pub struct Recognizer(*mut c_void);

// SAFETY: the context is only used through `&mut self`, by one thread at a time.
unsafe impl Send for Recognizer {}

impl Recognizer {
    pub fn load(model: &Path) -> Result<Self, String> {
        let path = model.to_str().and_then(|p| CString::new(p).ok()).ok_or("Bad model path.")?;
        // SAFETY: `path` is a valid C string for the duration of the call.
        let ctx = unsafe { shackstack_whisper_load(path.as_ptr()) };
        if ctx.is_null() {
            return Err("The speech model could not be loaded.".into());
        }
        Ok(Self(ctx))
    }

    /// The words heard in 16 kHz mono audio; empty when there are none.
    pub fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        // whisper.cpp ignores less than a second.
        let mut audio = samples.to_vec();
        audio.resize(audio.len().max(RATE as usize + RATE as usize / 10), 0.0);
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8) / 2).max(1);
        let mut out = vec![0 as c_char; 8192];
        // SAFETY: both buffers outlive the call and their lengths are passed.
        let status = unsafe {
            shackstack_whisper_run(
                self.0,
                audio.as_ptr(),
                audio.len() as c_int,
                threads as c_int,
                out.as_mut_ptr(),
                out.len() as c_int,
            )
        };
        if status != 0 {
            return Err("Speech recognition failed.".into());
        }
        // SAFETY: the wrapper always terminates the buffer.
        let text = unsafe { CStr::from_ptr(out.as_ptr()) }.to_string_lossy();
        Ok(clean(&text))
    }
}

/// Removes the stage directions Whisper writes for sounds that are not words.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            '*' | '♪' => {}
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // A lone "you" is what the model says to tones, hiss and silence.
    let lone = out.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case("you");
    if !lone && out.chars().any(char::is_alphanumeric) {
        out
    } else {
        String::new()
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        // SAFETY: loaded once, freed once.
        unsafe { shackstack_whisper_free(self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_directions_are_not_words() {
        assert_eq!(clean(" [BLANK_AUDIO]"), "");
        assert_eq!(clean("(static) CQ CQ *beep*"), "CQ CQ beep");
        assert_eq!(clean(" ."), "");
        assert_eq!(clean(" you"), "");
        assert_eq!(clean(" You."), "");
        assert_eq!(clean("Thank you."), "Thank you.");
    }
}
