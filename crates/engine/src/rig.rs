//! Owns the radio's port on its own thread: polls it, and keys or unkeys on
//! request. The thread releases the radio by itself if the engine goes away,
//! the link fails or a transmission overruns.

use shackstack_domain::protocol::{Meters, RigStatus};
use shackstack_rig::control::{set_repeater, tune, Mode, Repeater};
use shackstack_rig::meters::{self, Meter};
use shackstack_rig::{Connection, ControlLine, Line, Port, Protocol};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(500);
/// Polls in a row a radio may miss, after answering, before the link is given up. A radio sharing a USB
/// link with a sound card was seen to miss one poll in a few hundred; ending the link for that left
/// CAT dead until the operator reconnected.
const MAX_MISSED: u32 = 3;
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
/// port, and whether to hold RTS high on the CAT port. Replaceable so tests use
/// a simulated line.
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
    /// Hold RTS high on the CAT port; never set when RTS keys the radio.
    pub rts_high: bool,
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
    Power(u16),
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
    let line = match setup.ptt {
        PttMethod::Line(line) if setup.open_line => Some((line, setup.ptt_port.as_str())),
        _ => None,
    };
    let (mut port, line) = opener(&setup.address, setup.baud, line, setup.rts_high)?;
    let mut keying = match (&setup.ptt, line) {
        (PttMethod::Cat, _) => Keying::Cat,
        (PttMethod::Vox, _) => Keying::Vox,
        (PttMethod::Line(_), Some(line)) => Keying::Line(line),
        (PttMethod::Line(_), None) => Keying::Closed,
    };
    let mut keyed: Option<Instant> = None;
    let mut missed = 0;
    let mut previous: Option<RigStatus> = None;
    let outcome = loop {
        let status = match shackstack_rig::read(port.as_mut(), protocol) {
            Ok(reading) => {
                missed = 0;
                RigStatus {
                    connected: true,
                    dial_hz: Some(reading.dial_hz),
                    mode: Some(reading.mode),
                    ptt: reading.ptt,
                    error: None,
                    meters: None,
                    power_w: None,
                }
            }
            // One missed poll is not a lost radio. Only a radio that has answered, that is not (and was
            // not last heard) transmitting, and only for a silent or garbled reply: a closed connection
            // or a refused command ends the link at once, as does a transmitting radio gone quiet.
            Err(e) => match &previous {
                Some(last)
                    if missed < MAX_MISSED && keyed.is_none() && last.ptt != Some(true) && transient(&e) =>
                {
                    missed += 1;
                    last.clone()
                }
                _ => break Err(e),
            },
        };
        let mut status = status;
        // Not after a missed poll: a quiet radio is not asked for more.
        if missed == 0 && meters::supported(protocol) {
            (status.meters, status.power_w) = read_meters(port.as_mut(), protocol, keyed.is_some());
        }
        previous = Some(status.clone());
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
                        Op::Tune { dial_hz, mode } => tune(port, protocol, dial_hz, mode).map(|()| None),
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
                        Op::Power(watts) => meters::set_power(port, protocol, watts).map(|()| None),
                        Op::Ptt(_) | Op::Release => Ok(None),
                    }
                };
                // Report where the radio is now before anyone acts on the answer.
                if let Ok(now) = shackstack_rig::read(port, protocol) {
                    let power_w = meters::read_power(port, protocol).ok().or(status.power_w);
                    let _ = updates.send(RigStatus {
                        power_w,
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

/// The meters that mean something now, and the power setting. A radio that does not answer one
/// question is not asked the rest this time, so that STOP never waits behind a row of time-outs.
fn read_meters(port: &mut dyn Port, protocol: Protocol, keyed: bool) -> (Option<Meters>, Option<u16>) {
    // Also transmitting when keyed at the radio, by its microphone or MOX.
    let Ok(on_air) = shackstack_rig::read_ptt(port, protocol) else { return (None, None) };
    let mut found = Meters { transmitting: keyed || on_air, ..Meters::default() };
    let wanted: &[Meter] =
        if found.transmitting { &[Meter::Power, Meter::Alc, Meter::Swr] } else { &[Meter::Signal] };
    for &meter in wanted {
        let Ok(value) = meters::read_meter(port, protocol, meter) else { return (Some(found), None) };
        match meter {
            Meter::Signal => found.signal = Some(value),
            Meter::Alc => found.alc = Some(value),
            Meter::Power => found.power = Some(value),
            Meter::Swr => found.swr = Some(value),
        }
    }
    (Some(found), meters::read_power(port, protocol).ok())
}

/// A read that failed for want of an answer, which may come on the next poll.
fn transient(error: &str) -> bool {
    error.starts_with("no reply from the radio") || error.contains("kept arriving damaged")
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

    /// Whether the link's thread has stopped for good, as when its port went away.
    pub fn ended(&self) -> bool {
        self.lost.lock().is_ok_and(|slot| slot.is_some())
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

    pub fn set_power(&mut self, watts: u16) -> Result<(), String> {
        self.ask(Op::Power(watts)).map(drop)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::{Error, ErrorKind, Read, Write};
    use std::sync::atomic::AtomicUsize;

    /// A Yaesu answering `FA;` and `MD0;`. Polls (counted from 0) in `silent` get no answer, as a
    /// serial port that times out; from `closes_at` on the connection is closed.
    struct Radio {
        polls: Arc<AtomicUsize>,
        silent: std::ops::Range<usize>,
        closes_at: usize,
        queued: VecDeque<u8>,
        mute: bool,
        watts: u16,
    }

    impl Read for Radio {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.polls.load(Ordering::SeqCst) > self.closes_at {
                return Ok(0);
            }
            match self.queued.pop_front() {
                Some(b) => {
                    out[0] = b;
                    Ok(1)
                }
                None => Err(Error::new(ErrorKind::TimedOut, "Operation timed out")),
            }
        }
    }

    impl Write for Radio {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            match data {
                b"FA;" => {
                    let n = self.polls.fetch_add(1, Ordering::SeqCst);
                    self.mute = self.silent.contains(&n);
                    if !self.mute {
                        self.queued.extend(b"FA014074000;");
                    }
                }
                b"MD0;" if !self.mute => self.queued.extend(b"MD0C;"),
                b"TX;" if !self.mute => self.queued.extend(b"TX0;"),
                b"SM0;" if !self.mute => self.queued.extend(b"SM0100;"),
                b"PC;" if !self.mute => self.queued.extend(format!("PC{:03};", self.watts).into_bytes()),
                // Sets the power, as the manual's `PCnnn;` does.
                set if set.starts_with(b"PC") && set.len() == 6 => {
                    self.watts = std::str::from_utf8(&set[2..5]).unwrap().parse().unwrap();
                }
                _ => {}
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Starts a link to a simulated radio and watches it for `seconds`: the polls it saw, whether it
    /// ever reported itself disconnected after it first connected, and the last status.
    fn watch(silent: std::ops::Range<usize>, closes_at: usize, seconds: u64) -> (usize, bool, RigStatus) {
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = polls.clone();
        let opener: RigOpener = Arc::new(move |_, _, _, _| {
            let radio = Radio {
                polls: counter.clone(),
                silent: silent.clone(),
                closes_at,
                queued: VecDeque::new(),
                mute: false,
                watts: 50,
            };
            Ok((Box::new(radio) as Box<dyn shackstack_rig::Port>, None))
        });
        let setup = Setup {
            address: "simulated".into(),
            baud: 9600,
            ptt: PttMethod::Cat,
            ptt_port: String::new(),
            rts_high: true,
            open_line: false,
        };
        let mut link = RigLink::start("yaesu", setup, opener, Arc::new(AtomicBool::new(false))).unwrap();
        let (mut was_up, mut dropped) = (false, false);
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            link.poll();
            was_up |= link.status.connected;
            dropped |= was_up && !link.status.connected;
            std::thread::sleep(Duration::from_millis(25));
        }
        link.poll();
        (polls.load(Ordering::SeqCst), dropped, link.status.clone())
    }

    #[test]
    fn one_missed_poll_does_not_end_the_link() {
        let (polls, dropped, status) = watch(2..3, usize::MAX, 3);
        assert!(polls >= 5, "only {polls} polls");
        assert!(!dropped, "the link was reported lost");
        assert!(status.connected && status.dial_hz == Some(14_074_000), "{status:?}");
    }

    #[test]
    fn a_radio_that_stays_quiet_is_given_up_after_a_few_missed_polls() {
        let (polls, _, status) = watch(2..usize::MAX, usize::MAX, 4);
        assert!(!status.connected, "{status:?}");
        assert!(status.error.as_deref().is_some_and(|e| e.contains("no reply from the radio")), "{status:?}");
        assert_eq!(
            polls,
            2 + MAX_MISSED as usize + 1,
            "two answered, then three tolerated, then the fourth ends it"
        );
    }

    #[test]
    fn meters_are_read_and_the_power_is_set() {
        let opener: RigOpener = Arc::new(|_, _, _, _| {
            let radio = Radio {
                polls: Arc::default(),
                silent: 0..0,
                closes_at: usize::MAX,
                queued: VecDeque::new(),
                mute: false,
                watts: 50,
            };
            Ok((Box::new(radio) as Box<dyn shackstack_rig::Port>, None))
        });
        let setup = Setup {
            address: "simulated".into(),
            baud: 9600,
            ptt: PttMethod::Cat,
            ptt_port: String::new(),
            rts_high: true,
            open_line: false,
        };
        let mut link = RigLink::start("yaesu", setup, opener, Arc::new(AtomicBool::new(false))).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        while !link.status.connected && Instant::now() < end {
            link.poll();
            std::thread::sleep(Duration::from_millis(25));
        }
        let meters = link.status.meters.clone().expect("meters");
        assert_eq!((meters.transmitting, meters.signal, meters.swr), (false, Some(100), None));
        assert_eq!(link.status.power_w, Some(50));
        link.set_power(35).unwrap();
        assert_eq!(link.status.power_w, Some(35));
        assert!(link.set_power(200).is_err());
    }

    #[test]
    fn a_closed_connection_ends_the_link_at_once() {
        let (polls, _, status) = watch(usize::MAX..usize::MAX, 1, 2);
        assert!(!status.connected, "{status:?}");
        assert!(status.error.as_deref().is_some_and(|e| e.contains("closed")), "{status:?}");
        assert_eq!(polls, 2, "one answered, the second found it closed: no missed poll is put up with");
    }
}
