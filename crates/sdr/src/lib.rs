//! IQ sources, IQ recordings, channelizer, software demodulators and wideband
//! spectrum. Receive only: nothing here can transmit, and nothing opens an
//! audio device or serial port. No engine or UI knowledge.
//!
//! Sign convention: a positive frequency in the complex samples (I + jQ,
//! rotating anticlockwise) is above the centre frequency.
//!
//! Level reference: a full-scale complex tone (magnitude 1) reads 0 dBFS in
//! the spectrum and in the receiver level meter, and demodulates on SSB or CW
//! to a full-scale audio sine.

mod bookmarks;
mod filter;
mod receiver;
mod recording;
mod rtltcp;
mod session;
mod spectrum;

pub use bookmarks::{sidecar_path, Bookmark, Bookmarks};
pub use receiver::{Demod, ReceiverAudio, ReceiverConfig, ReceiverId, ReceiverSet, AUDIO_RATES};
pub use recording::{
    estimate_bytes, IqFormat, IqReader, IqRecordingInfo, IqWriter, RecordingMeta, Segment, WavIqWriter,
};
pub use rtltcp::{RtlTcp, RtlTcpConfig, Tuner};
pub use rustfft::num_complex::Complex32;
pub use session::{Block, IqSource, Read, SdrSession, SourceInfo};
pub use spectrum::{bin_offset_hz, IqSpectrum, SpectrumRows};

#[derive(Debug, thiserror::Error)]
pub enum SdrError {
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
    #[error("WAV: {0}")]
    Wav(#[from] hound::Error),
    #[error("metadata: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("out of range: {0}")]
    OutOfRange(String),
    #[error("rtl_tcp: {0}")]
    Network(String),
}
