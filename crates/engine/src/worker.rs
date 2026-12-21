//! Runs a mode's session on its own thread, so that a long decode (a whole FT8
//! slot, say) does not hold up the engine: the waterfall, the headset and the
//! radio poll carry on while it works.
//!
//! Calls are queued and carried out in the order they were made. A recording is
//! not paced by the clock, so the engine [`Worker::settle`]s after each block of
//! one, and also before a guided exchange keys, so that a repeat is never sent
//! while its answer is still being decoded.

use shackstack_domain::module::ModeSession;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Audio a decoder may fall behind by before blocks are dropped instead of queued.
const MAX_BEHIND_S: usize = 60;
/// The longest the engine waits for a decoder; a wedged one must not wedge the station.
const SETTLE: Duration = Duration::from_secs(30);

enum Job {
    Process(Vec<f32>, f64),
    Frequency(f64),
    Gap,
    SourceEnded(f64),
    Close,
}

#[derive(Default)]
struct State {
    /// Jobs queued or running.
    pending: usize,
    /// Samples among them.
    samples: usize,
    fault: Option<String>,
    speech: Vec<f32>,
    speech_rate: Option<u32>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    idle: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) struct Worker {
    jobs: Sender<Job>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    max_samples: usize,
    /// A block was dropped: the session must be told before it gets more.
    dropped: bool,
}

impl Worker {
    pub(crate) fn new(session: Box<dyn ModeSession>, sample_rate: u32) -> Self {
        let (jobs, queue) = channel::<Job>();
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let thread = std::thread::spawn(move || {
            let mut session = session;
            while let Ok(job) = queue.recv() {
                let close = matches!(job, Job::Close);
                let samples = match &job {
                    Job::Process(block, _) => block.len(),
                    _ => 0,
                };
                let faulted = theirs.lock().fault.is_some();
                let mut speech = Vec::new();
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    match job {
                        Job::Close => session.close(),
                        // A session that has failed is given nothing more.
                        _ if faulted => return (None, None),
                        Job::Process(block, start_s) => session.process(&block, start_s),
                        Job::Frequency(hz) => session.set_analysis_frequency(hz),
                        Job::Gap => session.gap(),
                        Job::SourceEnded(at_s) => session.source_ended(at_s),
                    }
                    if close {
                        return (None, None);
                    }
                    (session.take_audio(&mut speech), session.fault())
                }));
                let mut state = theirs.lock();
                match outcome {
                    Ok((rate, fault)) => {
                        if rate.is_some() {
                            state.speech_rate = rate;
                            state.speech.append(&mut speech);
                        }
                        if state.fault.is_none() {
                            state.fault = fault;
                        }
                    }
                    Err(_) => state.fault = Some("module panicked while processing samples".into()),
                }
                state.pending -= 1;
                state.samples -= samples;
                theirs.idle.notify_all();
                drop(state);
                if close {
                    break;
                }
            }
        });
        let max_samples = MAX_BEHIND_S * sample_rate as usize;
        Self { jobs, shared, thread: Some(thread), max_samples, dropped: false }
    }

    fn send(&self, job: Job) {
        let mut state = self.shared.lock();
        state.pending += 1;
        if let Job::Process(block, _) = &job {
            state.samples += block.len();
        }
        // The thread only ends after `Close`, which is the last job sent.
        if self.jobs.send(job).is_err() {
            state.pending = 0;
            state.samples = 0;
        }
    }

    /// Waits until everything asked for so far has been done.
    pub(crate) fn settle(&self) {
        let state = self.shared.lock();
        let _ = self.shared.idle.wait_timeout_while(state, SETTLE, |s| s.pending > 0);
    }
}

impl ModeSession for Worker {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        if self.shared.lock().samples + samples.len() > self.max_samples {
            self.dropped = true;
            return;
        }
        if std::mem::take(&mut self.dropped) {
            self.send(Job::Gap);
        }
        self.send(Job::Process(samples.to_vec(), start_s));
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.send(Job::Frequency(hz));
    }

    fn source_ended(&mut self, at_s: f64) {
        self.send(Job::SourceEnded(at_s));
    }

    fn gap(&mut self) {
        self.send(Job::Gap);
    }

    fn take_audio(&mut self, out: &mut Vec<f32>) -> Option<u32> {
        let mut state = self.shared.lock();
        out.append(&mut state.speech);
        state.speech_rate.take()
    }

    fn fault(&self) -> Option<String> {
        self.shared.lock().fault.clone()
    }

    /// An idle session is closed before this returns. A busy one finishes what it
    /// has and closes by itself; what it still prints belongs to no one.
    fn close(&mut self) {
        let idle = self.shared.lock().pending == 0;
        self.send(Job::Close);
        let thread = self.thread.take();
        if let Some(thread) = thread.filter(|_| idle) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    /// Records what it is asked, and waits to be let go before each block.
    struct Slow {
        go: Receiver<()>,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl ModeSession for Slow {
        fn process(&mut self, samples: &[f32], start_s: f64) {
            let _ = self.go.recv();
            assert!(start_s >= 0.0, "told to fail");
            self.seen.lock().unwrap().push(format!("{} at {start_s}", samples.len()));
        }
        fn set_analysis_frequency(&mut self, hz: f64) {
            self.seen.lock().unwrap().push(format!("tone {hz}"));
        }
        fn gap(&mut self) {
            self.seen.lock().unwrap().push("gap".into());
        }
        fn close(&mut self) {
            self.seen.lock().unwrap().push("closed".into());
        }
    }

    fn slow(rate: u32) -> (Worker, Sender<()>, Arc<Mutex<Vec<String>>>) {
        let (go, wait) = channel();
        let seen = Arc::new(Mutex::new(Vec::new()));
        (Worker::new(Box::new(Slow { go: wait, seen: seen.clone() }), rate), go, seen)
    }

    #[test]
    fn a_slow_session_holds_up_nobody_and_is_called_in_order() {
        let (mut w, go, seen) = slow(100);
        // Would block for ever if the calls ran here.
        w.process(&[0.0; 3], 0.0);
        w.set_analysis_frequency(700.0);
        w.process(&[0.0; 4], 1.0);
        assert!(seen.lock().unwrap().is_empty());
        go.send(()).unwrap();
        go.send(()).unwrap();
        w.settle();
        assert_eq!(*seen.lock().unwrap(), ["3 at 0", "tone 700", "4 at 1"]);
        w.close();
        assert_eq!(seen.lock().unwrap().last().unwrap(), "closed");
    }

    #[test]
    fn a_session_too_far_behind_loses_audio_and_is_told() {
        let (mut w, go, seen) = slow(1); // room for 60 samples
        w.process(&[0.0; 60], 0.0);
        w.process(&[0.0; 1], 60.0); // no room
        go.send(()).unwrap();
        w.settle();
        go.send(()).unwrap();
        w.process(&[0.0; 2], 61.0);
        w.settle();
        assert_eq!(*seen.lock().unwrap(), ["60 at 0", "gap", "2 at 61"]);
    }

    #[test]
    fn a_panic_is_reported_as_a_fault_and_closing_a_busy_session_does_not_wait() {
        let (mut w, go, _) = slow(100);
        w.process(&[0.0], -1.0);
        go.send(()).unwrap();
        w.settle();
        assert!(w.fault().unwrap().contains("panicked"));

        let (mut busy, go, seen) = slow(100);
        busy.process(&[0.0], 0.0);
        busy.close(); // returns although the block has not been let go
        go.send(()).unwrap();
        busy.settle();
        assert_eq!(*seen.lock().unwrap(), ["1 at 0", "closed"]);
    }
}
