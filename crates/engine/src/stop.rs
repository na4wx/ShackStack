//! STOP that does not wait for the engine lock.
//!
//! A [`StopHandle`] can only release: it marks STOP as pending, asks the radio
//! thread to unkey and silences the transmit audio. It holds no `TxSink` and has
//! no way to key. The engine sees the mark at its next command or tick and stops
//! through the coordinator, which confirms the release as usual; until then the
//! radio thread and the radio sink refuse to key.

use crate::live::Playback;
use crate::rig::Ptt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(crate) type SharedPlayback = Arc<Mutex<Box<dyn Playback>>>;
type Silencer = Weak<Mutex<Box<dyn Playback>>>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
pub struct StopHandle {
    pending: Arc<AtomicBool>,
    rig: Arc<Mutex<Option<Ptt>>>,
    audio: Arc<Mutex<Option<Silencer>>>,
}

impl StopHandle {
    /// Releases now. Safe to call from any thread at any time.
    pub fn stop(&self) {
        self.pending.store(true, Ordering::SeqCst);
        if let Some(ptt) = lock(&self.rig).as_ref() {
            ptt.release();
        }
        let audio = lock(&self.audio).as_ref().and_then(Weak::upgrade);
        if let Some(audio) = audio {
            lock(&audio).stop();
        }
    }

    pub(crate) fn flag(&self) -> Arc<AtomicBool> {
        self.pending.clone()
    }

    /// Whether STOP was pressed since the last call.
    pub(crate) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn watch_rig(&self, ptt: Option<Ptt>) {
        *lock(&self.rig) = ptt;
    }

    pub(crate) fn watch_audio(&self, audio: &SharedPlayback) {
        *lock(&self.audio) = Some(Arc::downgrade(audio));
    }
}
