//! Antennas, the external switch, the radio's tuner, an amplifier and the
//! computer's battery, and the interlock they place on transmit. The interlock
//! only ever refuses or stops; it adds no way to key.
//!
//! The switch and amplifier daemons are each spoken to on their own thread, so
//! a slow one never holds up receive or STOP TX. Nothing is connected until the
//! operator asks.

use crate::stop::lock;
use crate::Station;
use shackstack_domain::accessory::*;
use shackstack_domain::protocol::{Reply, StationError, TxState};
use shackstack_services::battery::{self, Battery};
use shackstack_services::hamlib::Daemon;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: &str = "station.accessories.";
const POLL: Duration = Duration::from_secs(1);
/// A reading older than this no longer counts.
const STALE: Duration = Duration::from_secs(8);
const BATTERY_EVERY: Duration = Duration::from_secs(60);

/// What a daemon thread last read.
struct Latest<T> {
    reading: T,
    at: Option<Instant>,
    error: Option<String>,
    /// Outcome of the last change asked for.
    outcome: Option<String>,
}

struct Device<T> {
    latest: Arc<Mutex<Latest<T>>>,
    /// Dropping it ends the thread.
    wanted: Sender<u8>,
}

impl<T: Clone + Default + Send + 'static> Device<T> {
    fn start(
        address: SocketAddr,
        name: &'static str,
        read: fn(&mut Daemon) -> shackstack_services::Result<T>,
        change: fn(&mut Daemon, u8) -> shackstack_services::Result<()>,
    ) -> Self {
        let latest =
            Arc::new(Mutex::new(Latest { reading: T::default(), at: None, error: None, outcome: None }));
        let (wanted, asked): (Sender<u8>, Receiver<u8>) = channel();
        let shared = latest.clone();
        std::thread::spawn(move || {
            let mut daemon: Option<Daemon> = None;
            let mut request = None;
            loop {
                let result = match daemon.take().map_or_else(|| Daemon::connect(address), Ok) {
                    Ok(mut d) => {
                        if let Some(value) = request.take() {
                            let said = change(&mut d, value)
                                .map_or_else(|e| format!("{name}: {e}"), |()| format!("{name} accepted."));
                            lock(&shared).outcome = Some(said);
                        }
                        let reading = read(&mut d);
                        if reading.is_ok() {
                            daemon = Some(d);
                        }
                        reading
                    }
                    Err(e) => {
                        if request.take().is_some() {
                            lock(&shared).outcome = Some(format!("{name}: {e}"));
                        }
                        Err(e)
                    }
                };
                let mut now = lock(&shared);
                match result {
                    Ok(reading) => (now.reading, now.at, now.error) = (reading, Some(Instant::now()), None),
                    Err(e) => (now.reading, now.at, now.error) = (T::default(), None, Some(e.to_string())),
                }
                drop(now);
                match asked.recv_timeout(POLL) {
                    Ok(value) => request = Some(value),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self { latest, wanted }
    }

    /// The reading, if it is current.
    fn current(&self) -> Result<T, String> {
        let now = lock(&self.latest);
        match now.at {
            Some(at) if at.elapsed() < STALE => Ok(now.reading.clone()),
            _ => Err(now.error.clone().unwrap_or_else(|| "no reading yet".into())),
        }
    }
}

fn read_switch(d: &mut Daemon) -> shackstack_services::Result<Option<u8>> {
    d.antenna().map(Some)
}

fn change_switch(d: &mut Daemon, position: u8) -> shackstack_services::Result<()> {
    d.set_antenna(position)
}

fn read_amplifier(d: &mut Daemon) -> shackstack_services::Result<AmplifierStatus> {
    Ok(AmplifierStatus {
        power: d.power()?,
        swr: d.level("SWR")?,
        forward_w: d.level("PWRFORWARD")?,
        reflected_w: d.level("PWRREFLECTED")?,
        fault: d.fault()?,
        error: None,
    })
}

fn change_amplifier(d: &mut Daemon, operate: u8) -> shackstack_services::Result<()> {
    d.set_operate(operate != 0)
}

#[derive(Default)]
pub(crate) struct Accessories {
    /// The profile the settings and connections belong to.
    profile: Option<String>,
    config: AccessoryConfig,
    switch: Option<Device<Option<u8>>>,
    amplifier: Option<Device<AmplifierStatus>>,
    battery: Arc<Mutex<Option<Battery>>>,
    battery_asked: Option<Instant>,
    battery_warned: bool,
}

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("accessory", message)
}

fn resolve(address: &str) -> Result<SocketAddr, StationError> {
    address
        .trim()
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or_else(|| fail("Give the daemon's address as host:port."))
}

fn check(config: &mut AccessoryConfig) -> Result<(), StationError> {
    if config.antennas.len() > 16 {
        return Err(fail("Up to 16 antennas."));
    }
    for a in &mut config.antennas {
        a.label = a.label.trim().to_string();
        if a.label.is_empty() || a.label.chars().count() > 30 {
            return Err(fail("Name each antenna, in up to 30 characters."));
        }
        if a.radio_port > 2 || a.switch_position > 8 {
            return Err(fail("Radio antenna sockets are 1 or 2; switch positions 1 to 8."));
        }
        let known = |b: &String| shackstack_domain::bands::BANDS.iter().any(|k| k.0 == b);
        if let Some(bad) = a.bands.iter().find(|b| !known(b)) {
            return Err(fail(format!("{bad:.10} is not a band name such as 20m or 70cm.")));
        }
    }
    if config.switch_address.len() > 200 || config.amplifier_address.len() > 200 {
        return Err(fail("That address is too long."));
    }
    if config.battery_warn_percent > 90 {
        return Err(fail("The battery warning level is 0 to 90 %."));
    }
    config.selected = config.selected.filter(|&i| usize::from(i) < config.antennas.len());
    Ok(())
}

impl Station {
    /// Follows the active profile: its settings are loaded and the previous
    /// profile's connections are dropped.
    pub(crate) fn sync_accessories(&mut self) {
        if self.accessories.profile.as_deref() != Some(self.profile.name.as_str()) {
            let name = self.profile.name.clone();
            let stored = self.kv().load_draft(&format!("{KEY}{name}")).ok().flatten();
            let config = match stored.map(|t| serde_json::from_str(&t)) {
                Some(Ok(config)) => config,
                Some(Err(e)) => {
                    // Unreadable settings must not silently remove the interlock.
                    self.notice = Some(format!("Antenna settings are unreadable: {e}"));
                    AccessoryConfig {
                        antennas: vec![Antenna {
                            label: "unreadable settings".into(),
                            in_use_elsewhere: true,
                            ..Antenna::default()
                        }],
                        selected: Some(0),
                        ..AccessoryConfig::default()
                    }
                }
                None => AccessoryConfig::default(),
            };
            self.accessories =
                Accessories { profile: Some(name), config, ..std::mem::take(&mut self.accessories) };
            self.accessories.switch = None;
            self.accessories.amplifier = None;
        }
        if let Some(rig) = self.rig.as_ref() {
            if self.accessories.config.antennas.iter().any(|a| a.radio_port > 0) {
                lock(&rig.fitted).watch = true;
            }
        }
        self.watch_battery();
    }

    fn store_accessories(&mut self) -> Result<(), StationError> {
        let text = serde_json::to_string(&self.accessories.config).map_err(|e| fail(e.to_string()))?;
        self.kv().save_draft(&format!("{KEY}{}", self.profile.name), &text)?;
        Ok(())
    }

    /// Why the accessories forbid transmitting now.
    pub(crate) fn interlock(&self) -> Option<String> {
        if let Some(amp) = &self.accessories.amplifier {
            match amp.current() {
                Err(e) => return Some(format!("The amplifier's state is unknown ({e}).")),
                Ok(a) => {
                    if let Some(fault) = a.fault.filter(|f| !f.is_empty()) {
                        return Some(format!("The amplifier reports a fault: {fault}."));
                    }
                }
            }
        }
        let config = &self.accessories.config;
        if config.antennas.is_empty() {
            return None;
        }
        let Some(antenna) = config.selected.and_then(|i| config.antennas.get(usize::from(i))) else {
            return Some("Choose the antenna in use (Settings, Accessories).".into());
        };
        let name = &antenna.label;
        if antenna.in_use_elsewhere {
            return Some(format!("Antenna {name} is marked as in use by other equipment."));
        }
        if !antenna.bands.is_empty() {
            // Nothing can be sent without an authorised frequency, so this is
            // only unknown while there is nothing to inhibit.
            let rig = self.rig.as_ref().filter(|r| r.status.connected);
            let dial = self.tx.authorised_dial().or_else(|| rig.and_then(|r| r.status.dial_hz));
            if let Some(dial) = dial {
                let band = shackstack_domain::bands::band_of(dial);
                if !band.is_some_and(|b| antenna.bands.iter().any(|a| a == b)) {
                    let band = band.unwrap_or("this frequency");
                    return Some(format!("Antenna {name} is not marked for {band}."));
                }
            }
        }
        if antenna.radio_port > 0 {
            let rig = self.rig.as_ref().filter(|r| r.status.connected);
            let on = rig.and_then(|r| lock(&r.fitted).antenna);
            if on != Some(antenna.radio_port) {
                return Some(match on {
                    Some(n) => {
                        format!("The radio is on antenna {n}, not {} for {name}.", antenna.radio_port)
                    }
                    None => format!("The radio has not confirmed it is on antenna {name}."),
                });
            }
        }
        if antenna.switch_position > 0 {
            let on = self.accessories.switch.as_ref().map(Device::current);
            match on {
                Some(Ok(Some(n))) if n == antenna.switch_position => {}
                Some(Ok(Some(n))) => {
                    return Some(format!("The antenna switch is on {n}, not on {name}."));
                }
                _ => return Some(format!("The antenna switch has not confirmed it is on {name}.")),
            }
        }
        None
    }

    fn not_transmitting(&self) -> Result<(), StationError> {
        if matches!(self.tx.state(), TxState::Scheduled | TxState::Transmitting) {
            return Err(fail("Stop the transmission before switching anything."));
        }
        Ok(())
    }

    /// What was armed was armed for the old arrangement.
    fn disarm_for_switching(&mut self) {
        self.exchange = None;
        self.tx.disarm();
    }

    fn select_antenna(&mut self, index: u8) -> Result<(), StationError> {
        self.not_transmitting()?;
        let antenna = self.accessories.config.antennas.get(usize::from(index)).cloned();
        let antenna = antenna.ok_or_else(|| fail("No such antenna."))?;
        self.disarm_for_switching();
        // Remembered even if the hardware then fails: the interlock compares
        // what the hardware reports with this.
        self.accessories.config.selected = Some(index);
        self.store_accessories()?;
        if antenna.switch_position > 0 {
            let switch = self.accessories.switch.as_ref();
            let switch = switch.ok_or_else(|| fail("Connect the antenna switch first."))?;
            let _ = switch.wanted.send(antenna.switch_position);
        }
        if antenna.radio_port > 0 {
            let rig = self.rig.as_mut().filter(|r| r.status.connected);
            let rig = rig.ok_or_else(|| fail("Connect the radio first."))?;
            rig.set_antenna(antenna.radio_port).map_err(fail)?;
        }
        Ok(())
    }

    pub(crate) fn accessory(&mut self, request: AccessoryRequest) -> Result<Reply, StationError> {
        match request {
            AccessoryRequest::ReadRadio => {
                if let Some(rig) = self.rig.as_ref() {
                    lock(&rig.fitted).watch = true;
                }
            }
            AccessoryRequest::Status => {
                if self.accessories.battery_asked.is_none_or(|t| t.elapsed() > BATTERY_EVERY) {
                    self.read_battery();
                }
            }
            AccessoryRequest::Configure { mut config } => {
                self.not_transmitting()?;
                check(&mut config)?;
                self.disarm_for_switching();
                if config.switch_address != self.accessories.config.switch_address {
                    self.accessories.switch = None;
                }
                if config.amplifier_address != self.accessories.config.amplifier_address {
                    self.accessories.amplifier = None;
                }
                self.accessories.config = config;
                self.accessories.battery_warned = false;
                self.store_accessories()?;
            }
            AccessoryRequest::SelectAntenna { index } => self.select_antenna(index)?,
            AccessoryRequest::SetTuner { on } => {
                self.not_transmitting()?;
                if !self.rig.as_ref().is_some_and(|r| r.status.connected) {
                    return Err(fail("Connect the radio first."));
                }
                self.disarm_for_switching();
                if let Some(rig) = self.rig.as_mut() {
                    rig.set_tuner(on).map_err(fail)?;
                }
            }
            AccessoryRequest::ConnectSwitch => {
                let address = resolve(&self.accessories.config.switch_address)?;
                self.accessories.switch =
                    Some(Device::start(address, "Antenna switch", read_switch, change_switch));
            }
            AccessoryRequest::DisconnectSwitch => self.accessories.switch = None,
            AccessoryRequest::ConnectAmplifier => {
                let address = resolve(&self.accessories.config.amplifier_address)?;
                self.not_transmitting()?;
                self.accessories.amplifier =
                    Some(Device::start(address, "Amplifier", read_amplifier, change_amplifier));
            }
            AccessoryRequest::DisconnectAmplifier => {
                self.not_transmitting()?;
                self.disarm_for_switching();
                self.accessories.amplifier = None;
            }
            AccessoryRequest::SetAmplifier { operate } => {
                self.not_transmitting()?;
                self.disarm_for_switching();
                let amp = self.accessories.amplifier.as_ref();
                let amp = amp.ok_or_else(|| fail("Connect the amplifier first."))?;
                let _ = amp.wanted.send(u8::from(operate));
            }
        }
        Ok(Reply::Accessories(Box::new(self.accessory_status())))
    }

    fn accessory_status(&self) -> AccessoryStatus {
        use shackstack_rig::accessory as acc;
        let a = &self.accessories;
        let rig = self.rig.as_ref().filter(|r| r.status.connected);
        let fitted = rig.map(|r| {
            let f = lock(&r.fitted);
            (f.antenna, f.tuner)
        });
        let switch = a.switch.as_ref().map(|d| match d.current() {
            Ok(position) => SwitchStatus { position, error: None },
            Err(e) => SwitchStatus { position: None, error: Some(e) },
        });
        let amplifier = a.amplifier.as_ref().map(|d| {
            d.current().unwrap_or_else(|e| AmplifierStatus { error: Some(e), ..AmplifierStatus::default() })
        });
        let outcomes = [
            a.switch.as_ref().and_then(|d| lock(&d.latest).outcome.clone()),
            a.amplifier.as_ref().and_then(|d| lock(&d.latest).outcome.clone()),
        ];
        let message = outcomes.into_iter().flatten().collect::<Vec<_>>().join(" ");
        AccessoryStatus {
            config: a.config.clone(),
            radio_connected: rig.is_some(),
            radio_antennas: rig.map_or(0, |r| acc::antennas(r.protocol)),
            radio_antenna: fitted.and_then(|f| f.0),
            radio_has_tuner: rig.is_some_and(|r| acc::has_tuner(r.protocol)),
            tuner_on: fitted.and_then(|f| f.1),
            switch,
            amplifier,
            battery: lock(&a.battery).map(|b| BatteryStatus { percent: b.percent, on_battery: b.on_battery }),
            interlock: self.interlock(),
            message: (!message.is_empty()).then_some(message),
        }
    }

    fn read_battery(&mut self) {
        self.accessories.battery_asked = Some(Instant::now());
        let found = self.accessories.battery.clone();
        std::thread::spawn(move || {
            let now = battery::read();
            *lock(&found) = now;
        });
    }

    /// Only when the operator set a warning level.
    fn watch_battery(&mut self) {
        let level = self.accessories.config.battery_warn_percent;
        if level == 0 {
            return;
        }
        if self.accessories.battery_asked.is_none_or(|t| t.elapsed() > BATTERY_EVERY) {
            self.read_battery();
        }
        let now = *lock(&self.accessories.battery);
        let low = now.is_some_and(|b| b.on_battery == Some(true) && b.percent.is_some_and(|p| p <= level));
        if low && !self.accessories.battery_warned {
            let percent = now.and_then(|b| b.percent).unwrap_or(level);
            self.alerts.push_back(format!("Battery low: {percent} %."));
            if self.alerts.len() > 10 {
                self.alerts.pop_front();
            }
        }
        self.accessories.battery_warned = low;
    }
}
