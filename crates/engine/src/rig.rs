//! Owns the radio's port on its own thread: polls it, and keys or unkeys on
//! request. The thread releases the radio by itself if the engine goes away,
//! the link fails or a transmission overruns.

use shackstack_domain::protocol::RigStatus;
use shackstack_rig::control::{set_frequency, set_mode, set_repeater, Mode, Repeater};
use shackstack_rig::{Connection, ControlLine, Line, Port, Protocol};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(500);
const REPLY: Duration = Duration::from_secs(5);
/// Longest the thread leaves the radio keyed, whatever else happens.
const MAX_KEYED: Duration = Duration::from_secs(crate::tx::MAX_TX_S as u64 + 3);
/// How many times a release is sent before it is reported unconfirmed.
const RELEASE_TRIES: u32 = 3;
/// Time for the radio to report a change made by a control line.
const LINE_SETTLE: Duration = Duration::from_secs(2);
/// Time for the radio's VOX to drop after the audio stops.
const VOX_HANG: Duration = Duration::from_secs(3);

/// Opens a radio: the address, baud rate, for line keying the line and its
/// port, and whether to use RTS/CTS flow control. Replaceable so tests use a
/// simulated line.
pub type RigOpener =
    Arc<dyn Fn(&str, u32, Option<(Line, &str)>, bool) -> Result<Connection, String> + Send + Sync>;

pub(crate) fn system_opener() -> RigOpener {
    Arc::new(shackstack_rig::connect_with)
}

/// How this station keys its radio.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum PttMethod {
    #[default]
    Cat,
    Line(Line),
    /// The radio keys itself from the audio.
    Vox,
}

impl PttMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "" | "cat" => Self::Cat,
            "rts" => Self::Line(Line::Rts),
            "dtr" => Self::Line(Line::Dtr),
            "vox" => Self::Vox,
            _ => return None,
        })
    }
}

pub(crate) struct Setup {
    pub address: String,
    pub baud: u32,
    pub ptt: PttMethod,
    pub ptt_port: String,
    /// The PTT line is opened only where the radio may be transmitted with.
    pub open_line: bool,
}

/// What the radio thread keys with.
enum Keying {
    Cat,
    Line(Box<dyn ControlLine>),
    Vox,
    /// Line keying was chosen but the line is not open.
    Closed,
}

enum Op {
    Ptt(bool),
    /// STOP: unkey if this program keyed. Nothing waits for the answer.
    Release,
    Tune {
        dial_hz: Option<u64>,
        mode: Option<Mode>,
    },
    Repeater(Repeater),
    Antenna(u8),
    Tuner(bool),
}

/// The radio's antenna and tuner, shared with the radio thread.
#[derive(Default)]
pub(crate) struct Fitted {
    /// Set by the engine when a configured antenna depends on the radio's socket
    /// or the screen wants the tuner; nothing is asked for otherwise.
    pub watch: bool,
    pub antenna: Option<u8>,
    pub tuner: Option<bool>,
}

struct Request {
    op: Op,
    /// A success may carry a note about something left to set on the radio.
    done: Sender<Result<Option<&'static str>, String>>,
}

fn ask(
    requests: &Sender<Request>,
    lost: &Mutex<Option<String>>,
    op: Op,
) -> Result<Option<&'static str>, String> {
    let (done, reply) = channel();
    let gone = || lost.lock().ok().and_then(|l| l.clone()).unwrap_or_else(|| "the radio link stopped".into());
    requests.send(Request { op, done }).map_err(|_| gone())?;
    reply.recv_timeout(REPLY).map_err(|_| gone())?
}

/// Asks the radio thread to key or unkey and waits for the radio to confirm.
#[derive(Clone)]
pub(crate) struct Ptt {
    requests: Sender<Request>,
    lost: Arc<Mutex<Option<String>>>,
}

impl Ptt {
    pub fn set(&self, on: bool) -> Result<(), String> {
        ask(&self.requests, &self.lost, Op::Ptt(on)).map(drop)
    }

    /// Asks for an immediate release without waiting.
    pub fn release(&self) {
        let (done, _) = channel();
        let _ = self.requests.send(Request { op: Op::Release, done });
    }

    /// Why the link ended, if it has.
    pub fn failure(&self) -> Option<String> {
        self.lost.lock().ok().and_then(|l| l.clone())
    }
}

fn lock(fitted: &Mutex<Fitted>) -> std::sync::MutexGuard<'_, Fitted> {
    crate::stop::lock(fitted)
}

/// Waits for the radio to report the state asked for.
fn confirm(port: &mut dyn Port, protocol: Protocol, on: bool, within: Duration) -> Result<(), String> {
    let end = Instant::now() + within;
    loop {
        match shackstack_rig::read_ptt(port, protocol) {
            Ok(state) if state == on => return Ok(()),
            Ok(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            Ok(_) => return Err("the radio did not change transmit state".into()),
            Err(e) => return Err(e),
        }
    }
}

fn switch(port: &mut dyn Port, protocol: Protocol, keying: &mut Keying, on: bool) -> Result<(), String> {
    match keying {
        Keying::Cat => switch_cat(port, protocol, on),
        Keying::Line(line) => {
            let mut wrote = line.set(on);
            for _ in 1..RELEASE_TRIES {
                if on || wrote.is_ok() {
                    break;
                }
                wrote = line.set(false);
            }
            wrote.and_then(|()| confirm(port, protocol, on, LINE_SETTLE))
        }
        // The audio itself keys and unkeys; only the release can be checked.
        Keying::Vox if on => Ok(()),
        Keying::Vox => confirm(port, protocol, false, VOX_HANG),
        Keying::Closed if on => Err("the PTT line is not open".into()),
        Keying::Closed => Ok(()),
    }
}

fn switch_cat(port: &mut dyn Port, protocol: Protocol, on: bool) -> Result<(), String> {
    let mut outcome = Err(String::new());
    for _ in 0..if on { 1 } else { RELEASE_TRIES } {
        outcome =
            shackstack_rig::set_ptt(port, protocol, on).and_then(|()| {
                match shackstack_rig::read_ptt(port, protocol)? {
                    state if state == on => Ok(()),
                    _ => Err("the radio did not change transmit state".into()),
                }
            });
        if outcome.is_ok() {
            break;
        }
    }
    outcome
}

fn serve(
    setup: &Setup,
    opener: &RigOpener,
    protocol: Protocol,
    stopped: &AtomicBool,
    requests: &Receiver<Request>,
    updates: &Sender<RigStatus>,
    fitted: &Mutex<Fitted>,
) -> Result<(), String> {
    let line_request = match setup.ptt {
        PttMethod::Line(line) if setup.open_line => Some((line, setup.ptt_port.as_str())),
        _ => None,
    };
    let (mut port, mut line) = opener(&setup.address, setup.baud, line_request, false)?;
    // A radio set to CAT RTS "enable" says nothing while RTS is low. Try again with RTS/CTS flow
    // control, unless RTS keys this radio: holding it high would transmit.
    let may_flow = !matches!(setup.ptt, PttMethod::Line(Line::Rts)) && !setup.address.starts_with("tcp://");
    if may_flow && shackstack_rig::read(port.as_mut(), protocol).is_err() {
        drop((port, line));
        (port, line) = opener(&setup.address, setup.baud, line_request, true)?;
    }
    let mut keying = match (&setup.ptt, line) {
        (PttMethod::Cat, _) => Keying::Cat,
        (PttMethod::Vox, _) => Keying::Vox,
        (PttMethod::Line(_), Some(line)) => Keying::Line(line),
        (PttMethod::Line(_), None) => Keying::Closed,
    };
    let mut keyed: Option<Instant> = None;
    let outcome = loop {
        let status = match shackstack_rig::read(port.as_mut(), protocol) {
            Ok(reading) => RigStatus {
                connected: true,
                dial_hz: Some(reading.dial_hz),
                mode: Some(reading.mode),
                ptt: reading.ptt,
                error: None,
            },
            Err(e) => break Err(e),
        };
        if lock(fitted).watch {
            use shackstack_rig::accessory as acc;
            // A radio that will not say leaves the value unknown.
            let antenna = (acc::antennas(protocol) > 0)
                .then(|| acc::read_antenna(port.as_mut(), protocol).ok())
                .flatten();
            let tuner =
                acc::has_tuner(protocol).then(|| acc::read_tuner(port.as_mut(), protocol).ok()).flatten();
            let mut f = lock(fitted);
            (f.antenna, f.tuner) = (antenna, tuner);
        }
        if updates.send(status.clone()).is_err() {
            break Ok(()); // the engine dropped the link
        }
        match requests.recv_timeout(POLL) {
            Ok(Request { op: Op::Release, .. }) => {
                if keyed.is_some() && switch(port.as_mut(), protocol, &mut keying, false).is_ok() {
                    keyed = None;
                }
            }
            Ok(Request { op: Op::Ptt(true), done }) if stopped.load(Ordering::SeqCst) => {
                let _ = done.send(Err("STOP was pressed".into()));
            }
            Ok(Request { op: Op::Ptt(on), done }) => {
                if on {
                    // Set first: a failed or half-heard key must still be released.
                    keyed = Some(Instant::now());
                }
                let result = switch(port.as_mut(), protocol, &mut keying, on);
                if result.is_ok() {
                    if !on {
                        keyed = None;
                    }
                    // So a stale "transmitting" never blocks the next transmission.
                    let ptt = status.ptt.map(|_| on);
                    let _ = updates.send(RigStatus { ptt, ..status });
                }
                let _ = done.send(result.map(|()| None));
            }
            Ok(Request { op, done }) => {
                let port = port.as_mut();
                let result = if keyed.is_some() || status.ptt == Some(true) {
                    Err("the radio is transmitting".into())
                } else {
                    match op {
                        Op::Tune { dial_hz, mode } => dial_hz
                            .map_or(Ok(()), |hz| set_frequency(port, protocol, hz))
                            .and_then(|()| mode.map_or(Ok(()), |m| set_mode(port, protocol, m)))
                            .map(|()| None),
                        Op::Repeater(r) => set_repeater(port, protocol, &r),
                        Op::Antenna(n) => {
                            let done = shackstack_rig::accessory::set_antenna(port, protocol, n);
                            lock(fitted).antenna = done.is_ok().then_some(n);
                            done.map(|()| None)
                        }
                        Op::Tuner(on) => {
                            let done = shackstack_rig::accessory::set_tuner(port, protocol, on);
                            lock(fitted).tuner = done.is_ok().then_some(on);
                            done.map(|()| None)
                        }
                        Op::Ptt(_) | Op::Release => Ok(None),
                    }
                };
                // Report where the radio is now before anyone acts on the answer.
                if let Ok(now) = shackstack_rig::read(port, protocol) {
                    let _ = updates.send(RigStatus {
                        dial_hz: Some(now.dial_hz),
                        mode: Some(now.mode),
                        ptt: now.ptt,
                        ..status
                    });
                }
                let _ = done.send(result);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
        if keyed.is_some_and(|since| since.elapsed() > MAX_KEYED)
            && switch(port.as_mut(), protocol, &mut keying, false).is_ok()
        {
            keyed = None;
        }
    };
    if keyed.is_some() {
        let _ = switch(port.as_mut(), protocol, &mut keying, false);
    }
    outcome
}

pub(crate) struct RigLink {
    updates: Receiver<RigStatus>,
    requests: Sender<Request>,
    lost: Arc<Mutex<Option<String>>>,
    pub status: RigStatus,
    pub can_key: bool,
    pub protocol: Protocol,
    pub fitted: Arc<Mutex<Fitted>>,
}

impl RigLink {
    pub fn start(
        model: &str,
        setup: Setup,
        opener: RigOpener,
        stopped: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let protocol = shackstack_rig::find(model).ok_or("Choose a radio model.")?.protocol;
        let (tx, updates) = channel();
        let (requests, inbox) = channel();
        let lost = Arc::new(Mutex::new(None));
        let failed = lost.clone();
        let can_key = setup.open_line || !matches!(setup.ptt, PttMethod::Line(_));
        let fitted = Arc::new(Mutex::new(Fitted::default()));
        let shared = fitted.clone();
        std::thread::spawn(move || {
            if let Err(e) = serve(&setup, &opener, protocol, &stopped, &inbox, &tx, &shared) {
                if let Ok(mut slot) = failed.lock() {
                    *slot = Some(e.clone());
                }
                let _ = tx.send(RigStatus::lost(e));
            }
        });
        let status = RigStatus::lost("connecting".into());
        Ok(Self { updates, requests, lost, status, can_key, protocol, fitted })
    }

    pub fn ptt(&self) -> Ptt {
        Ptt { requests: self.requests.clone(), lost: self.lost.clone() }
    }

    fn ask(&mut self, op: Op) -> Result<Option<&'static str>, String> {
        let result = ask(&self.requests, &self.lost, op);
        self.poll();
        result
    }

    pub fn tune(&mut self, dial_hz: Option<u64>, mode: Option<Mode>) -> Result<(), String> {
        self.ask(Op::Tune { dial_hz, mode }).map(drop)
    }

    pub fn repeater(&mut self, settings: Repeater) -> Result<Option<&'static str>, String> {
        self.ask(Op::Repeater(settings))
    }

    pub fn set_antenna(&mut self, number: u8) -> Result<(), String> {
        self.ask(Op::Antenna(number)).map(drop)
    }

    pub fn set_tuner(&mut self, on: bool) -> Result<(), String> {
        self.ask(Op::Tuner(on)).map(drop)
    }

    pub fn poll(&mut self) {
        loop {
            match self.updates.try_recv() {
                Ok(status) => self.status = status,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.status.connected {
                        self.status = RigStatus::lost("link stopped".into());
                    }
                    break;
                }
            }
        }
    }
}
