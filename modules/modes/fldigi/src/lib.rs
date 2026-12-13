//! fldigi's modes, run from its unmodified modem sources (GPLv3): keyboard modes,
//! Hellschreiber, IFKP, FSQ, NAVTEX and SITOR-B, weather fax and the RSID
//! identifier, with picture transfer where fldigi has it, and ports of its
//! measuring modes.

mod fsq;
mod measure;
mod picture;

use picture::{Announced, PictureReceiver, Scheme};
use shackstack_domain::module::*;
use shackstack_dsp::{resample, Resampler};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_uchar, c_void, CStr, CString};
use std::sync::{Mutex, MutexGuard, OnceLock};

extern "C" {
    fn shackstack_fl_count() -> c_int;
    fn shackstack_fl_id(i: c_int) -> *const c_char;
    fn shackstack_fl_name(i: c_int) -> *const c_char;
    fn shackstack_fl_family(i: c_int) -> *const c_char;
    fn shackstack_fl_info(i: c_int, sample_rate: *mut c_int, bandwidth_hz: *mut f64, pictures: *mut c_int);
    fn shackstack_fl_open(i: c_int, center_hz: f64, squelch: f64, speed: f64, manual: c_int) -> *mut c_void;
    fn shackstack_fl_close(session: *mut c_void);
    fn shackstack_fl_receive(
        session: *mut c_void,
        audio: *const f64,
        n: c_int,
        squelch: f64,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
    fn shackstack_fl_flush(session: *mut c_void);
    fn shackstack_fl_row(session: *mut c_void, info: *mut c_int, rgb: *mut c_uchar, cap: c_int) -> c_int;
    fn shackstack_fl_announced(session: *mut c_void, info: *mut c_int, center_hz: *mut f64) -> c_int;
    fn shackstack_fl_fsq_db(session: *mut c_void, db: *mut f64) -> c_int;
    fn shackstack_fl_secondary(session: *mut c_void, out: *mut c_char, cap: c_int) -> c_int;
    fn shackstack_fl_transmit(
        i: c_int,
        center_hz: f64,
        text: *const c_uchar,
        len: c_int,
        speed: f64,
        call: *const c_char,
        rgb: *const c_uchar,
        width: c_int,
        height: c_int,
        identify: c_int,
        max_samples: c_int,
        out_len: *mut c_int,
    ) -> *mut f64;
    fn shackstack_fl_free(samples: *mut f64);
    fn shackstack_fl_rsid_open(center_hz: f64) -> *mut c_void;
    fn shackstack_fl_rsid_close(session: *mut c_void);
    fn shackstack_fl_rsid_receive(
        session: *mut c_void,
        audio: *const f32,
        n: c_int,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
}

/// fldigi keeps modem state in globals: one call into it at a time.
fn fldigi() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Copy)]
pub struct Mode {
    index: c_int,
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub sample_rate: u32,
    pub bandwidth_hz: f64,
    /// fldigi offers picture transfer in this mode.
    pictures: bool,
}

pub fn modes() -> &'static [Mode] {
    static MODES: OnceLock<Vec<Mode>> = OnceLock::new();
    MODES.get_or_init(|| {
        let _guard = fldigi();
        // SAFETY: indices are within the table and the strings are static.
        unsafe {
            let text = |p: *const c_char| CStr::from_ptr(p).to_str().unwrap_or("?");
            (0..shackstack_fl_count())
                .map(|i| {
                    let (mut rate, mut bandwidth, mut pictures) = (0, 0.0, 0);
                    shackstack_fl_info(i, &mut rate, &mut bandwidth, &mut pictures);
                    Mode {
                        index: i,
                        id: text(shackstack_fl_id(i)),
                        name: text(shackstack_fl_name(i)),
                        family: text(shackstack_fl_family(i)),
                        sample_rate: rate as u32,
                        bandwidth_hz: bandwidth,
                        pictures: pictures != 0,
                    }
                })
                .collect()
        }
    })
}

pub struct FldigiProvider(pub Mode);

pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    let mut all: Vec<Box<dyn ModeProvider>> =
        modes().iter().map(|&m| Box::new(FldigiProvider(m)) as Box<dyn ModeProvider>).collect();
    all.push(Box::new(RsidProvider));
    for kind in [measure::Kind::Wwv, measure::Kind::Analysis, measure::Kind::Fmt] {
        all.push(Box::new(measure::Measure(kind)));
    }
    all
}

/// Longest transmission, the station's hard ceiling.
const MAX_TRANSMIT_S: u32 = 300;
/// Where weather fax sits: black 1500 Hz, white 2300 Hz.
const FAX_HZ: f64 = 1900.0;
/// Where a picture in a keyboard mode is sent.
const PICTURE_HZ: f64 = 1500.0;
/// Picture lines in a fax at 120 per minute that fit the ceiling with the
/// start, phasing, stop and black tones around them.
const FAX_LINES: u32 = 480;

const DIALS: [u64; 8] =
    [3_580_000, 7_070_000, 10_142_000, 14_070_000, 18_100_000, 21_070_000, 24_920_000, 28_120_000];
const FSQ_DIALS: [u64; 4] = [3_594_000, 7_104_000, 10_144_000, 14_104_000];
/// 518, 490 and 4209.5 kHz heard at 1500 Hz.
const NAVTEX_DIALS: [u64; 3] = [516_500, 488_500, 4_208_000];
/// US Coast Guard broadcasts from Boston, New Orleans and Point Reyes, 1.9 kHz
/// below their assigned frequencies.
const FAX_DIALS: [u64; 8] =
    [4_233_100, 6_338_600, 9_108_100, 12_748_100, 4_316_000, 8_502_000, 8_680_100, 12_784_100];

impl Mode {
    fn family_is(&self, family: &str) -> bool {
        self.family == family
    }

    fn sends_pictures(&self) -> bool {
        self.pictures && matches!(self.family, "MFSK" | "THOR" | "IFKP" | "Weather fax")
    }

    /// How this mode's pictures are read from the audio, for the families where
    /// fldigi's own reading lands them shifted.
    fn picture_receiver(&self) -> Option<PictureReceiver> {
        let scheme = match self.family {
            // THOR spreads 18 tones over its bandwidth.
            "THOR" if self.pictures => Scheme::Thor {
                bandwidth: self.bandwidth_hz,
                symlen: (18.0 * f64::from(self.sample_rate) / self.bandwidth_hz).round() as usize,
            },
            "FSQ" => Scheme::Fsq,
            _ => return None,
        };
        Some(PictureReceiver::new(scheme, self.sample_rate))
    }

    fn speed(&self, settings: &BTreeMap<String, f64>) -> f64 {
        let default = match self.family {
            "IFKP" => 1.0,
            "FSQ" => 3.0,
            _ => 0.0,
        };
        settings.get("speed").copied().unwrap_or(default)
    }

    fn description(&self) -> String {
        match self.family {
            "MT63" => "MT63 from fldigi. Audio starts at 500 Hz, as is usual for MT63.".into(),
            "SCAMP" => "SCAMP from fldigi, a slow mode for very low power. Text is sent in capitals. A \
                        receiver that has just been started can miss the first transmission."
                .into(),
            "Hellschreiber" => "Text painted as pictures, from fldigi. Tune to the signal center.".into(),
            "FSQ" => "FSQ from fldigi, shown as the raw stream; directed messages to you go to the \
                      inbox. To send, start with your callsign and a colon, as in \"CALL: allcall \
                      hello\"."
                .into(),
            "NAVTEX" => "Marine broadcasts and SITOR-B text, from fldigi. Tune to 1500 Hz.".into(),
            "Weather fax" => "HF weather charts from fldigi, black 1500 Hz and white 2300 Hz. Waits for \
                              the start tone and phasing unless set to start at once."
                .into(),
            "OFDM" => "Experimental in fldigi itself. Tune to the signal center.".into(),
            family => format!("{family} from fldigi. Tune to the signal center."),
        }
    }

    /// The finished audio of fldigi's modem, at the station's rate and level.
    #[allow(clippy::too_many_arguments)]
    fn transmit(
        &self,
        audio_hz: f64,
        sample_rate: u32,
        text: &str,
        speed: f64,
        call: &str,
        picture: Option<&Picture>,
        identify: bool,
    ) -> Result<Vec<f32>, ModuleError> {
        let call = CString::new(call).map_err(|_| ModuleError("That callsign is not usable.".into()))?;
        let (rgb, width, height) = picture
            .map_or((std::ptr::null(), 0, 0), |p| (p.rgb.as_ptr(), p.width as c_int, p.height as c_int));
        let max = (MAX_TRANSMIT_S * self.sample_rate) as c_int;
        let audio = {
            let _guard = fldigi();
            let mut len = 0;
            // SAFETY: the strings and the pixels outlive the call, the pixels are
            // width by height RGB triples, and the returned block holds `len` samples.
            unsafe {
                let samples = shackstack_fl_transmit(
                    self.index,
                    audio_hz,
                    text.as_ptr(),
                    text.len() as c_int,
                    speed,
                    call.as_ptr(),
                    rgb,
                    width,
                    height,
                    c_int::from(identify),
                    max,
                    &mut len,
                );
                if samples.is_null() {
                    return Err(ModuleError("That would take more than five minutes to send.".into()));
                }
                let audio: Vec<f32> =
                    std::slice::from_raw_parts(samples, len as usize).iter().map(|&v| v as f32).collect();
                shackstack_fl_free(samples);
                audio
            }
        };
        let cutoff = 0.45 * f64::from(self.sample_rate.min(sample_rate));
        let mut samples = resample(&audio, self.sample_rate, sample_rate, cutoff);
        // Every mode leaves at the same peak level as ShackStack's other transmit audio.
        let peak = samples.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        if peak > 0.0 {
            samples.iter_mut().for_each(|v| *v *= 0.5 / peak);
        }
        Ok(samples)
    }

    fn prepared(&self, message: String, samples: Vec<f32>, sample_rate: u32, audio_hz: f64) -> Prepared {
        let half = self.bandwidth_hz / 2.0;
        Prepared {
            message,
            samples,
            sample_rate,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: self.bandwidth_hz,
            occupied_hz: Some((audio_hz - half, audio_hz + half)),
        }
    }
}

/// `picture` scaled into the middle of a `width` by `height` picture, keeping
/// its shape, on black.
fn fit(picture: &Picture, width: u32, height: u32) -> Picture {
    let scale =
        (f64::from(width) / f64::from(picture.width)).min(f64::from(height) / f64::from(picture.height));
    let w = ((f64::from(picture.width) * scale).round() as u32).clamp(1, width);
    let h = ((f64::from(picture.height) * scale).round() as u32).clamp(1, height);
    let (left, top) = ((width - w) / 2, (height - h) / 2);
    let mut rgb = vec![0; (width * height * 3) as usize];
    for y in 0..h {
        let sy = (u64::from(y) * u64::from(picture.height) / u64::from(h)) as u32;
        for x in 0..w {
            let sx = (u64::from(x) * u64::from(picture.width) / u64::from(w)) as u32;
            let from = ((sy * picture.width + sx) * 3) as usize;
            let to = (((top + y) * width + left + x) * 3) as usize;
            rgb[to..to + 3].copy_from_slice(&picture.rgb[from..from + 3]);
        }
    }
    Picture { width, height, rgb }
}

fn setting(key: &str, label: &str, min: f64, max: f64, default: f64) -> SettingSpec {
    SettingSpec { key: key.into(), label: label.into(), min, max, default }
}

impl ModeProvider for FldigiProvider {
    fn manifest(&self) -> ModuleManifest {
        let mode = self.0;
        let id = format!("shackstack.mode.{}", mode.id);
        let view = if matches!(mode.family, "Hellschreiber" | "Weather fax") {
            ViewKind::Picture
        } else {
            ViewKind::Transcript
        };
        let mut m = ModuleManifest::receive(&id, mode.name, mode.family, &mode.description(), view);
        m.capabilities.push("transmit".into());
        if mode.family_is("FSQ") {
            m.capabilities.push("auto_reply".into());
        }
        if mode.sends_pictures() {
            m.capabilities.push("image_send".into());
        }
        if mode.family_is("Weather fax") {
            m.settings = vec![setting("manual", "Start without start tone (1 = now)", 0.0, 1.0, 0.0)];
            return m.tuned("usb", &FAX_DIALS);
        }
        m.settings = vec![setting("squelch", "Squelch (0 open - 100)", 0.0, 100.0, 5.0)];
        match mode.family {
            "IFKP" => m.settings.push(setting("speed", "Speed (0.5, 1 or 2)", 0.5, 2.0, 1.0)),
            "FSQ" => m.settings.push(setting("speed", "Baud (2, 3, 4.5 or 6)", 2.0, 6.0, 3.0)),
            _ => {}
        }
        m.settings.push(setting("rsid", "Send RSID first (1 = yes)", 0.0, 1.0, 0.0));
        match mode.family {
            "FSQ" => m.tuned("data-usb", &FSQ_DIALS),
            "NAVTEX" => m.tuned("data-usb", &NAVTEX_DIALS),
            _ => m.tuned("data-usb", &DIALS),
        }
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(Session::new(self.0, &config, sink)))
    }

    fn max_transmit_s(&self) -> Option<f64> {
        let mode = self.0;
        let long =
            mode.sends_pictures() || matches!(mode.family, "Hellschreiber" | "IFKP" | "FSQ" | "NAVTEX");
        long.then_some(f64::from(MAX_TRANSMIT_S))
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        let mode = self.0;
        if mode.family_is("Weather fax") {
            return Err(ModuleError("Weather fax sends pictures, not text.".into()));
        }
        let half = mode.bandwidth_hz / 2.0;
        // MT63 has a fixed place; the chosen audio frequency does not move it.
        let audio_hz = if mode.family_is("MT63") { 500.0 + half } else { audio_hz };
        let (low, high) = (half.max(200.0), (3000.0 - half).min(2700.0));
        if low > high {
            if (audio_hz - 1500.0).abs() > 1.0 {
                return Err(ModuleError("This mode fills the passband; use 1500 Hz.".into()));
            }
        } else if !(low..=high).contains(&audio_hz) {
            return Err(ModuleError(format!(
                "Transmit audio frequency for {} must be {low:.0}-{high:.0} Hz.",
                mode.name
            )));
        }
        if message.trim().is_empty() || message.len() > 500 || !message.is_ascii() || message.contains('\0') {
            return Err(ModuleError("Send 1-500 plain ASCII characters.".into()));
        }
        // FSQ's header names the sender.
        let (call, body) = if mode.family_is("FSQ") {
            let usable = |c: &str| {
                (3..=12).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
            };
            match message.split_once(':') {
                // The header alone is fldigi's sounder.
                Some((call, body)) if usable(call.trim()) && body.trim().is_empty() => {
                    (call.trim().to_ascii_lowercase(), " ")
                }
                // A repeated message keeps the space that says it is text.
                Some((call, body)) if usable(call.trim()) => {
                    let body = body.strip_prefix(' ').unwrap_or(body);
                    (call.trim().to_ascii_lowercase(), body)
                }
                _ => {
                    return Err(ModuleError("Start with your callsign and a colon, then the message.".into()))
                }
            }
        } else {
            (String::new(), message)
        };
        let samples = mode.transmit(
            audio_hz,
            sample_rate,
            &body.replace('\n', "\r\n"),
            mode.speed(settings),
            &call,
            None,
            settings.get("rsid").is_some_and(|&v| v >= 0.5),
        )?;
        Ok(mode.prepared(message.to_string(), samples, sample_rate, audio_hz))
    }

    fn assistant(&self) -> Option<Box<dyn shackstack_domain::operating::Assistant>> {
        self.0
            .family_is("FSQ")
            .then(|| Box::new(fsq::Station::default()) as Box<dyn shackstack_domain::operating::Assistant>)
    }

    fn prepare_image(&self, picture: &Picture) -> Result<Prepared, ModuleError> {
        let mode = self.0;
        if !mode.sends_pictures() {
            return Err(ModuleError("This mode does not send pictures.".into()));
        }
        let size = (picture.width as usize).saturating_mul(picture.height as usize).saturating_mul(3);
        if size == 0 || size != picture.rgb.len() || picture.width.max(picture.height) > 4096 {
            return Err(ModuleError("That is not a usable picture.".into()));
        }
        let landscape = picture.width >= picture.height;
        let (scaled, audio_hz) = match mode.family {
            "Weather fax" => {
                // One transmitted line per picture row; black and white only.
                let width: u32 = if mode.id == "wefax576" { 1809 } else { 904 };
                let tall = u64::from(width) * u64::from(picture.height) / u64::from(picture.width);
                let mut fax = fit(picture, width, tall.clamp(1, u64::from(FAX_LINES)) as u32);
                for p in fax.rgb.as_chunks_mut::<3>().0.iter_mut() {
                    let grey = (31 * u32::from(p[0]) + 61 * u32::from(p[1]) + 8 * u32::from(p[2])) / 100;
                    p.fill(grey as u8);
                }
                (fax, FAX_HZ)
            }
            // MFSK states the size in its header, so only the picture itself is sent.
            "MFSK" => {
                let (w, h) = if landscape { (160, 120) } else { (120, 150) };
                let scale = (w as f64 / f64::from(picture.width)).min(h as f64 / f64::from(picture.height));
                let fit_w = ((f64::from(picture.width) * scale).round() as u32).clamp(1, w);
                let fit_h = ((f64::from(picture.height) * scale).round() as u32).clamp(1, h);
                (fit(picture, fit_w, fit_h), PICTURE_HZ)
            }
            // THOR and IFKP name one of fixed sizes.
            _ => {
                let (w, h) = if landscape { (160, 120) } else { (120, 150) };
                (fit(picture, w, h), PICTURE_HZ)
            }
        };
        let speed = mode.speed(&BTreeMap::new());
        let samples = mode.transmit(audio_hz, TRANSMIT_RATE, "", speed, "", Some(&scaled), false)?;
        let message = format!("{}x{} picture", scaled.width, scaled.height);
        Ok(mode.prepared(message, samples, TRANSMIT_RATE, audio_hz))
    }
}

/// Rate of picture audio, the station's transmit rate.
const TRANSMIT_RATE: u32 = 48_000;

struct Session {
    mode: Mode,
    /// Owned by this value; only touched under the fldigi lock.
    handle: *mut c_void,
    resampler: Resampler,
    pending: Vec<f64>,
    squelch: f64,
    speed: f64,
    manual: bool,
    center_hz: f64,
    secondary: String,
    /// Picture numbers already used, so a retuned session starts new ones.
    images_before: u32,
    last_image: u32,
    pictures: Option<PictureReceiver>,
    /// Set for FSQ: directed messages, and fldigi's estimate for the last one.
    directed: Option<fsq::Parser>,
    directed_db: Option<f32>,
    sink: Sink,
}

// SAFETY: the pointer is used by one thread at a time, under the fldigi lock.
unsafe impl Send for Session {}

/// Samples handed to a modem at a time, as fldigi does.
const BLOCK: usize = 512;

impl Session {
    fn new(mode: Mode, config: &SessionConfig, sink: Sink) -> Self {
        let cutoff = 0.45 * f64::from(mode.sample_rate.min(config.sample_rate));
        let mut session = Self {
            mode,
            handle: std::ptr::null_mut(),
            resampler: Resampler::new(config.sample_rate, mode.sample_rate, cutoff),
            pending: Vec::new(),
            squelch: config.settings.get("squelch").copied().unwrap_or(5.0),
            speed: mode.speed(&config.settings),
            manual: config.settings.get("manual").is_some_and(|&v| v >= 0.5),
            center_hz: if mode.family_is("Weather fax") { FAX_HZ } else { config.analysis_hz },
            secondary: String::new(),
            images_before: 0,
            last_image: 0,
            pictures: mode.picture_receiver(),
            directed: mode.family_is("FSQ").then(fsq::Parser::default),
            directed_db: None,
            sink,
        };
        let _guard = fldigi();
        session.open();
        session
    }

    /// Call with the fldigi lock held and no modem open.
    fn open(&mut self) {
        // SAFETY: the index comes from the table.
        self.handle = unsafe {
            shackstack_fl_open(
                self.mode.index,
                self.center_hz,
                self.squelch,
                self.speed,
                c_int::from(self.manual),
            )
        };
    }

    /// A directed FSQ transmission: the station heard, then what it sent.
    fn announce(&mut self, message: fsq::Directed, at_s: f64) {
        let fsq::Directed { from, to, body } = message;
        self.sink.emit(
            at_s,
            Output::Decode {
                utc: None,
                dt_s: 0.0,
                freq_hz: self.center_hz as f32,
                score: 0,
                snr_db: self.directed_db.take(),
                caller: Some(from.clone()),
                message: format!("{from}: {to} {body}"),
            },
        );
        self.sink.emit(at_s, Output::Message { from, to, body, transport: "fsq".into(), number: None });
    }

    /// Follows a THOR or FSQ picture. Call with the fldigi lock held, after
    /// the modem has had `block`.
    fn picture(&mut self, block: &[f64], at_s: f64) {
        let Some(pictures) = &mut self.pictures else { return };
        pictures.push(block);
        let (mut info, mut center) = ([0 as c_int; 3], 0.0);
        // SAFETY: the handle is open and the buffers have the stated lengths.
        if unsafe { shackstack_fl_announced(self.handle, info.as_mut_ptr(), &mut center) } != 0 {
            let [width, height, grey] = info;
            let announced = Announced { width: width as u32, height: height as u32, grey: grey != 0 };
            pictures.announce(announced, center);
            self.images_before += 1;
        }
        for row in pictures.rows() {
            self.last_image = self.images_before;
            self.sink.emit(
                at_s,
                Output::ImageRow {
                    image: self.last_image,
                    width: row.width,
                    height: row.height,
                    y: row.y,
                    rgb: base64(&row.rgb),
                },
            );
        }
    }

    /// Emits the picture rows that are ready. Call with the fldigi lock held.
    fn rows(&mut self, at_s: f64) {
        let mut rgb = vec![0u8; 4096 * 3];
        loop {
            let mut info: [c_int; 4] = [0; 4];
            // SAFETY: the handle is open and the buffers have the stated lengths.
            let n = unsafe {
                shackstack_fl_row(self.handle, info.as_mut_ptr(), rgb.as_mut_ptr(), rgb.len() as c_int)
            };
            if n <= 0 {
                break;
            }
            let [image, width, height, y] = info.map(|v| v as u32);
            self.last_image = self.images_before + image;
            self.sink.emit(
                at_s,
                Output::ImageRow {
                    image: self.last_image,
                    width,
                    height,
                    y,
                    rgb: base64(&rgb[..n as usize]),
                },
            );
        }
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.pending.extend(self.resampler.push(samples).into_iter().map(f64::from));
        let whole = self.pending.len() / BLOCK * BLOCK;
        let pending = std::mem::take(&mut self.pending);
        let mut text = Vec::new();
        let secondary = {
            let _guard = fldigi();
            for block in pending[..whole].chunks(BLOCK) {
                let mut out = [0u8; 1024];
                // SAFETY: the handle is open and both buffers have the stated lengths.
                let n = unsafe {
                    shackstack_fl_receive(
                        self.handle,
                        block.as_ptr(),
                        BLOCK as c_int,
                        self.squelch,
                        out.as_mut_ptr().cast(),
                        out.len() as c_int,
                    )
                };
                text.extend_from_slice(&out[..n.max(0) as usize]);
                self.rows(start_s);
                self.picture(block, start_s);
                let mut db = 0.0;
                // SAFETY: the handle is open and `db` is a valid place to write.
                if self.directed.is_some() && unsafe { shackstack_fl_fsq_db(self.handle, &mut db) } != 0 {
                    self.directed_db = Some(db as f32);
                }
            }
            let mut out = [0u8; 64];
            // SAFETY: the handle is open and the buffer has the stated length.
            let n =
                unsafe { shackstack_fl_secondary(self.handle, out.as_mut_ptr().cast(), out.len() as c_int) };
            String::from_utf8_lossy(&out[..n.max(0) as usize]).into_owned()
        };
        self.pending = pending[whole..].to_vec();
        let text = printable(&text);
        if !text.is_empty() {
            let directed = self.directed.as_mut().map(|p| p.push(&text)).unwrap_or_default();
            self.sink.emit(start_s, Output::Text { text });
            for message in directed {
                self.announce(message, start_s);
            }
        }
        if secondary != self.secondary {
            self.secondary = secondary;
            let field = Field { label: "Secondary text".into(), value: self.secondary.clone() };
            self.sink.emit(start_s, Output::Measurements { fields: vec![field] });
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        if hz == self.center_hz || self.mode.family_is("Weather fax") {
            return;
        }
        self.center_hz = hz;
        let _guard = fldigi();
        // SAFETY: the old handle is closed exactly once and replaced.
        unsafe { shackstack_fl_close(self.handle) }
        self.images_before = self.last_image;
        self.open();
        self.pending.clear();
        if let Some(pictures) = &mut self.pictures {
            pictures.abandon();
        }
    }

    fn source_ended(&mut self, at_s: f64) {
        let _guard = fldigi();
        // SAFETY: the handle is open.
        unsafe { shackstack_fl_flush(self.handle) }
        self.rows(at_s);
    }

    fn gap(&mut self) {
        self.pending.clear();
        if let Some(pictures) = &mut self.pictures {
            pictures.abandon();
        }
    }
}

fn printable(bytes: &[u8]) -> String {
    bytes
        .iter()
        .copied()
        .filter(|&b| b == b'\n' || (b' '..=b'~').contains(&b) || b >= 160)
        .map(char::from)
        .collect()
}

impl Drop for Session {
    fn drop(&mut self) {
        let _guard = fldigi();
        // SAFETY: closed exactly once.
        unsafe { shackstack_fl_close(self.handle) }
    }
}

/// fldigi's Reed-Solomon identifier: names the mode and frequency of signals
/// that announce themselves. It never changes mode or retunes.
pub struct RsidProvider;

impl ModeProvider for RsidProvider {
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::receive(
            "shackstack.mode.rsid",
            "RSID identifier",
            "RSID",
            "Names the mode and audio frequency of signals that send fldigi's mode identifier.",
            ViewKind::Transcript,
        )
        .tuned("data-usb", &DIALS)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        let cutoff = 0.45 * f64::from(RSID_RATE.min(config.sample_rate));
        let _guard = fldigi();
        // SAFETY: no preconditions.
        let handle = unsafe { shackstack_fl_rsid_open(config.analysis_hz) };
        Ok(Box::new(RsidSession {
            handle,
            resampler: Resampler::new(config.sample_rate, RSID_RATE, cutoff),
            sink,
        }))
    }
}

const RSID_RATE: u32 = 11_025;

struct RsidSession {
    handle: *mut c_void,
    resampler: Resampler,
    sink: Sink,
}

// SAFETY: the pointer is used by one thread at a time, under the fldigi lock.
unsafe impl Send for RsidSession {}

impl ModeSession for RsidSession {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let audio = self.resampler.push(samples);
        let mut text = Vec::new();
        {
            let _guard = fldigi();
            for block in audio.chunks(BLOCK) {
                let mut out = [0u8; 256];
                // SAFETY: the handle is open and both buffers have the stated lengths.
                let n = unsafe {
                    shackstack_fl_rsid_receive(
                        self.handle,
                        block.as_ptr(),
                        block.len() as c_int,
                        out.as_mut_ptr().cast(),
                        out.len() as c_int,
                    )
                };
                text.extend_from_slice(&out[..n.max(0) as usize]);
            }
        }
        let text = printable(&text);
        if !text.is_empty() {
            self.sink.emit(start_s, Output::Text { text });
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}
}

impl Drop for RsidSession {
    fn drop(&mut self) {
        let _guard = fldigi();
        // SAFETY: closed exactly once.
        unsafe { shackstack_fl_rsid_close(self.handle) }
    }
}

#[cfg(test)]
mod tests;
