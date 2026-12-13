use super::*;
use std::sync::mpsc::sync_channel;

/// fldigi's settings are global: one test drives it at a time.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

const TEXT: &str = "CQ CQ de N0CALL N0CALL pse K";

fn find(id: &str) -> Mode {
    *modes().iter().find(|m| m.id == id).unwrap()
}

/// Seeded noise of the given peak amplitude.
fn noise(level: f32, mut seed: u32) -> impl FnMut() -> f32 {
    move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((seed >> 16) as f32 / 32_768.0 - 1.0) * level
    }
}

#[derive(Default)]
struct Heard {
    text: String,
    secondary: String,
    /// Width, height and RGB of each picture, rows placed by number.
    pictures: std::collections::BTreeMap<u32, (usize, usize, Vec<u8>)>,
}

impl Heard {
    fn biggest(&self) -> &(usize, usize, Vec<u8>) {
        self.pictures.values().max_by_key(|p| p.2.iter().filter(|&&v| v != 0).count()).expect("a picture")
    }
}

pub(crate) fn decode_base64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = Vec::new();
    for c in text.as_bytes().chunks(4) {
        let n = c.iter().fold(0u32, |n, &c| (n << 6) | u32::from(if c == b'=' { 0 } else { value(c) }));
        let pad = c.iter().filter(|&&c| c == b'=').count();
        out.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

/// Plays `audio` with noise before, under and after it into a new session.
fn hear(
    provider: &dyn ModeProvider,
    audio: &[f32],
    rate: u32,
    settings: &[(&str, f64)],
    after_s: usize,
) -> Heard {
    hear_in_noise(provider, audio, rate, settings, after_s, (1, 0.01))
}

/// As `hear`, choosing the noise's seed and peak amplitude.
fn hear_in_noise(
    provider: &dyn ModeProvider,
    audio: &[f32],
    rate: u32,
    settings: &[(&str, f64)],
    after_s: usize,
    (seed, level): (u32, f32),
) -> Heard {
    let (tx, rx) = sync_channel(1 << 20);
    let mut config = SessionConfig::new(rate, 1500.0);
    config.settings = settings.iter().map(|&(k, v)| (k.to_string(), v)).collect();
    let mut session = provider.create(config, Sink::new(0, tx)).unwrap();
    let mut hiss = noise(level, seed);
    let second = rate as usize;
    let mut all: Vec<f32> = (0..second).map(|_| hiss()).collect();
    all.extend(audio.iter().map(|v| v + hiss()));
    all.extend((0..second * after_s).map(|_| hiss()));
    let mut heard = Heard::default();
    for block in all.chunks(4096) {
        session.process(block, 0.0);
    }
    session.source_ended(0.0);
    for t in rx.try_iter() {
        match t.output {
            Output::Text { text } => heard.text.push_str(&text),
            Output::Measurements { fields } => heard.secondary = fields[0].value.clone(),
            Output::ImageRow { image, width, height, y, rgb } => {
                let (w, h) = (width as usize, height as usize);
                let entry = heard.pictures.entry(image).or_insert_with(|| (w, h, vec![0; w * h * 3]));
                let row = decode_base64(&rgb);
                assert_eq!(row.len(), w * 3);
                entry.2[y as usize * w * 3..][..w * 3].copy_from_slice(&row);
            }
            _ => {}
        }
    }
    heard
}

/// The mode's own transmission with faint noise around and under it: some of
/// fldigi's decoders never synchronise on perfectly silent audio. This proves
/// the port is wired up, not that it works over the air.
#[test]
fn every_text_mode_reads_what_it_sends() {
    let _alone = alone();
    let mut failed = Vec::new();
    for &mode in modes() {
        if matches!(mode.family, "Hellschreiber" | "Weather fax") {
            continue;
        }
        let provider = FldigiProvider(mode);
        let message = if mode.family == "FSQ" { format!("N0CALL: {TEXT}") } else { TEXT.to_string() };
        let sent = provider.prepare(&message, 1500.0, 12_000, &BTreeMap::new()).unwrap();
        // Long interleavers hold text back for many seconds.
        let got = hear(&provider, &sent.samples, 12_000, &[], 40).text;
        if !got.to_ascii_uppercase().contains("N0CALL") {
            println!("{}: {got:?}", mode.name);
            failed.push(mode.name);
        }
    }
    assert!(failed.is_empty(), "did not read back: {failed:?}");
}

/// The SCAMP speeds offered must read through more than one noise. SCAMP OOK,
/// FSK fast and OFDM-3500 are left out of the mode table because they did not.
#[test]
fn scamp_reads_through_several_noises() {
    let _alone = alone();
    for &mode in modes().iter().filter(|m| m.family == "SCAMP") {
        let provider = FldigiProvider(mode);
        let sent = provider.prepare(TEXT, 1500.0, 12_000, &BTreeMap::new()).unwrap();
        for noise in [(7, 0.01), (99, 0.05), (3, 0.2)] {
            let got = hear_in_noise(&provider, &sent.samples, 12_000, &[], 15, noise).text;
            assert!(got.contains("N0CALL N0CALL"), "{} {noise:?}: {got:?}", mode.name);
        }
    }
}

#[test]
fn speed_settings_round_trip() {
    let _alone = alone();
    for (id, speeds) in [("ifkp", &[0.5, 2.0][..]), ("fsq", &[2.0, 4.5, 6.0][..])] {
        let provider = FldigiProvider(find(id));
        for &speed in speeds {
            let settings = BTreeMap::from([("speed".to_string(), speed)]);
            let message = if id == "fsq" { "N0CALL: hello world" } else { "hello world de n0call" };
            let sent = provider.prepare(message, 1500.0, 12_000, &settings).unwrap();
            let got = hear(&provider, &sent.samples, 12_000, &[("speed", speed)], 10).text;
            assert!(got.to_ascii_lowercase().contains("hello world"), "{id} {speed}: {got:?}");
        }
    }
}

fn write_ppm(name: &str, (w, h, rgb): &(usize, usize, Vec<u8>)) {
    if let Ok(dir) = std::env::var("FLDIGI_PICTURES") {
        let mut file = format!("P6 {w} {h} 255\n").into_bytes();
        file.extend_from_slice(rgb);
        std::fs::write(format!("{dir}/{name}.ppm"), file).unwrap();
    }
}

/// Normalised correlation of the dark pixels of two grey strips.
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma) * (x - ma);
        bb += (y - mb) * (y - mb);
    }
    ab / (aa * bb).sqrt().max(1e-9)
}

/// Columns that look like lettering: mostly white paper with some solid ink.
/// Noise is grey all the way down, and silence has no ink.
fn lettered_columns((w, h, rgb): &(usize, usize, Vec<u8>)) -> usize {
    const STRIP: usize = 40;
    let mut count = 0;
    for top in (0..h / STRIP).map(|i| i * STRIP) {
        for x in 0..*w {
            let column = (top..top + STRIP).map(|y| rgb[(y * w + x) * 3]);
            let white = column.clone().filter(|&v| v > 220).count();
            let black = column.filter(|&v| v < 40).count();
            if white >= STRIP / 2 && black >= 3 {
                count += 1;
            }
        }
    }
    count
}

/// Hellschreiber has no decoder to ask: the picture of one transmission must
/// look much more like the same text than like other text.
#[test]
fn hellschreiber_paints_what_it_sends() {
    let _alone = alone();
    let none = BTreeMap::new();
    for mode in modes().iter().filter(|m| m.family == "Hellschreiber") {
        let provider = FldigiProvider(*mode);
        let paint = |text: &str| {
            let sent = provider.prepare(text, 1500.0, 12_000, &none).unwrap();
            let heard = hear(&provider, &sent.samples, 12_000, &[("squelch", 0.0)], 3);
            let (w, _, rgb) = heard.pictures.values().next().expect("a picture").clone();
            let line: Vec<f64> = rgb.chunks(3).take(w * 40).map(|p| f64::from(p[0])).collect();
            write_ppm(mode.id, heard.pictures.values().next().unwrap());
            line
        };
        let sent = provider.prepare("N0CALL TEST", 1500.0, 12_000, &none).unwrap();
        let heard = hear(&provider, &sent.samples, 12_000, &[("squelch", 0.0)], 3);
        let lettered = lettered_columns(heard.pictures.values().next().expect("a picture"));
        println!("{}: {lettered} lettered columns", mode.name);
        assert!(lettered >= 40, "{}: the text cannot be read ({lettered})", mode.name);
        let (first, again, other) = (paint("N0CALL TEST"), paint("N0CALL TEST"), paint("WXYZ 87654"));
        let (same, different) = (correlation(&first, &again), correlation(&first, &other));
        println!("{}: same {same:.2} different {different:.2}", mode.name);
        assert!(same > 0.6 && same > different + 0.2, "{}: {same} {different}", mode.name);
    }
}

/// Smooth colour bands with a bright square, so misplaced rows, planes or a
/// slant show up.
fn test_picture(width: u32, height: u32) -> Picture {
    let mut rgb = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let square = x > width / 4 && x < width / 2 && y > height / 4 && y < height / 2;
            rgb.extend_from_slice(&if square {
                [255, 255, 255]
            } else {
                [(x * 200 / width) as u8, (y * 200 / height) as u8, 60]
            });
        }
    }
    Picture { width, height, rgb }
}

fn mean_error(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(&x, &y)| f64::from(x.abs_diff(y))).sum::<f64>() / a.len() as f64
}

/// The smallest error over small horizontal shifts: analog pictures arrive a
/// pixel or so late.
fn picture_error(sent: &Picture, got: &(usize, usize, Vec<u8>)) -> f64 {
    assert_eq!((got.0, got.1), (sent.width as usize, sent.height as usize));
    let n = sent.rgb.len();
    (-6isize..=6)
        .map(|shift| {
            let d = shift.unsigned_abs() * 3;
            if shift >= 0 {
                mean_error(&sent.rgb[..n - d], &got.2[d..])
            } else {
                mean_error(&sent.rgb[d..], &got.2[..n - d])
            }
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn pictures_cross_the_keyboard_modes() {
    let _alone = alone();
    let picture = test_picture(160, 120);
    let mut failed = Vec::new();
    for &mode in modes().iter().filter(|m| m.sends_pictures() && m.family != "Weather fax") {
        let provider = FldigiProvider(mode);
        let sent = provider.prepare_image(&picture).unwrap();
        let seconds = sent.samples.len() as f64 / 48_000.0;
        assert!(seconds < 300.0, "{}: {seconds}", mode.name);
        // THOR's pictures are lined up here, not by fldigi: several noises.
        let noises: &[(u32, f32)] =
            if mode.family == "THOR" { &[(1, 0.01), (7, 0.05), (99, 0.2)] } else { &[(1, 0.01)] };
        for &(seed, level) in noises {
            let heard = hear_in_noise(&provider, &sent.samples, 48_000, &[], 15, (seed, level));
            if heard.pictures.is_empty() {
                println!("{}: {seconds:.0} s, no picture, {:?}", mode.name, heard.text);
                failed.push(mode.name);
                continue;
            }
            let got = heard.biggest();
            write_ppm(mode.id, got);
            let error = picture_error(&picture, got);
            println!("{}: {seconds:.0} s, seed {seed}, mean error {error:.1}", mode.name);
            if error > 20.0 {
                failed.push(mode.name);
            }
        }
    }
    assert!(failed.is_empty(), "no usable picture: {failed:?}");
}

/// FSQ's picture command needs the sender's callsign, which `prepare_image`
/// is not given, so only reception is offered; this drives fldigi's sender.
#[test]
fn fsq_receives_a_picture_sent_to_all() {
    let _alone = alone();
    let mode = find("fsq");
    let picture = test_picture(160, 120);
    for (speed, call, seed) in
        [(3.0, "n0call", 1), (6.0, "n0call/p", 5), (2.0, "n0c", 23), (4.5, "n0call", 77)]
    {
        let samples =
            mode.transmit(1500.0, 12_000, "allcall% S", speed, call, Some(&picture), false).unwrap();
        let settings = [("speed", speed)];
        let heard = hear_in_noise(&FldigiProvider(mode), &samples, 12_000, &settings, 10, (seed, 0.03));
        assert!(!heard.pictures.is_empty(), "{speed}: {:?}", heard.text);
        let got = heard.biggest();
        write_ppm("fsq", got);
        let error = picture_error(&picture, got);
        println!("FSQ picture at {speed} baud: mean error {error:.1}");
        assert!(error < 20.0, "{error} {:?}", heard.text);
    }
}

#[test]
fn weather_fax_crosses_itself() {
    let _alone = alone();
    for id in ["wefax576", "wefax288"] {
        let provider = FldigiProvider(find(id));
        // Short, to keep the test quick: 100 lines at the chart's own width.
        let width = if id == "wefax576" { 1809 } else { 904 };
        let picture = test_picture(width, 100);
        let sent = provider.prepare_image(&picture).unwrap();
        let seconds = sent.samples.len() as f64 / 48_000.0;
        let heard = hear(&provider, &sent.samples, 48_000, &[], 10);
        assert!(!heard.pictures.is_empty(), "{id}: no chart ({seconds:.0} s)");
        let got = heard.biggest();
        write_ppm(id, got);
        assert_eq!(got.0, width as usize);
        // The chart starts where phasing left it, so match the sent lines
        // wherever they landed.
        let grey: Vec<u8> = picture
            .rgb
            .chunks(3)
            .map(|p| ((31 * u32::from(p[0]) + 61 * u32::from(p[1]) + 8 * u32::from(p[2])) / 100) as u8)
            .collect();
        let got_grey: Vec<u8> = got.2.chunks(3).map(|p| p[0]).collect();
        let w = width as usize;
        let want = &grey[20 * w..80 * w];
        let best = (0..got_grey.len() - want.len())
            .step_by((w / 181).max(1))
            .map(|at| mean_error(want, &got_grey[at..at + want.len()]))
            .fold(f64::MAX, f64::min);
        println!("{id}: {seconds:.0} s, mean error {best:.1}");
        assert!(best < 25.0, "{id}: {best}");
    }
}

#[test]
fn identifiers_are_sent_and_recognised() {
    let _alone = alone();
    let identify = BTreeMap::from([("rsid".to_string(), 1.0)]);
    for (id, name) in [("mfsk16", "MFSK16"), ("olivia-8-500", "OLIVIA"), ("thor-22", "DOMX")] {
        let provider = FldigiProvider(find(id));
        let sent = provider.prepare("test", 1200.0, 12_000, &identify).unwrap();
        let plain = provider.prepare("test", 1200.0, 12_000, &BTreeMap::new()).unwrap();
        assert!(sent.samples.len() > plain.samples.len(), "{id}");
        let got = hear(&RsidProvider, &sent.samples, 12_000, &[], 3).text;
        println!("{id} ({name}): {got:?}");
        assert!(got.starts_with("RSID: ") && got.contains("at 120"), "{id}: {got:?}");
        assert!(hear(&RsidProvider, &plain.samples, 12_000, &[], 3).text.is_empty(), "{id}");
    }
}

extern "C" {
    fn shackstack_fl_test_secondary(text: *const c_char);
}

#[test]
fn secondary_text_is_reported_apart_from_the_message() {
    let _alone = alone();
    for id in ["dominoex-11", "thor-16"] {
        let mode = find(id);
        let secondary = std::ffi::CString::new("SECONDARY N0CALL SECONDARY N0CALL ").unwrap();
        unsafe { shackstack_fl_test_secondary(secondary.as_ptr()) };
        let samples = mode.transmit(1500.0, 12_000, "main text", 0.0, "", None, false);
        unsafe { shackstack_fl_test_secondary(std::ptr::null()) };
        let samples = samples.unwrap();
        let heard = hear(&FldigiProvider(mode), &samples, 12_000, &[], 20);
        assert!(heard.secondary.contains("N0CALL"), "{id}: {:?} {:?}", heard.secondary, heard.text);
        assert!(heard.text.contains("main text"), "{id}: {:?}", heard.text);
    }
}

#[test]
fn transmit_limits_are_enforced() {
    let _alone = alone();
    let provider = |name: &str| FldigiProvider(*modes().iter().find(|m| m.name == name).unwrap());
    let none = BTreeMap::new();
    assert!(provider("MFSK16").prepare("", 1500.0, 12_000, &none).is_err());
    assert!(provider("MFSK16").prepare("é", 1500.0, 12_000, &none).is_err());
    assert!(provider("MFSK16").prepare("test", 50.0, 12_000, &none).is_err());
    // Too wide to fit anywhere but the middle of the passband.
    assert!(provider("THOR 100").prepare("test", 1000.0, 12_000, &none).is_ok());
    let mt63 = provider("MT63-1000 long").prepare("test", 2400.0, 12_000, &none).unwrap();
    assert_eq!(mt63.occupied_hz, Some((500.0, 1500.0)));
    // FSQ needs to know who is sending.
    assert!(provider("FSQ").prepare("hello", 1500.0, 12_000, &none).is_err());
    assert!(provider("WEFAX 576").prepare("hello", 1900.0, 12_000, &none).is_err());
    assert!(provider("Slow Hell").prepare(&"W".repeat(500), 1500.0, 12_000, &none).is_err());
    assert_eq!(provider("Feld Hell").max_transmit_s(), Some(300.0));
    assert_eq!(provider("Olivia 8/500").max_transmit_s(), None);
    assert!(provider("Feld Hell").prepare_image(&test_picture(8, 8)).is_err());
    let empty = Picture { width: 0, height: 0, rgb: Vec::new() };
    assert!(provider("MFSK16").prepare_image(&empty).is_err());
}

#[test]
fn fsq_directed_messages_are_read_through_several_noises() {
    let _alone = alone();
    let provider = FldigiProvider(find("fsq"));
    assert!(provider.assistant().is_some() && FldigiProvider(find("mfsk16")).assistant().is_none());
    for (line, to, body) in
        [("N0CALL: k1abc?", "K1ABC", "?"), ("N0CALL: allcall hello there", "@ALLCALL", "hello there")]
    {
        let sent = provider.prepare(line, 1500.0, 12_000, &BTreeMap::new()).unwrap();
        for noise in [(1, 0.01), (7, 0.05), (99, 0.1)] {
            let (tx, rx) = sync_channel(1 << 16);
            let mut session = provider.create(SessionConfig::new(12_000, 1500.0), Sink::new(0, tx)).unwrap();
            let mut hiss = self::noise(noise.1, noise.0);
            let mut audio: Vec<f32> = (0..12_000).map(|_| hiss()).collect();
            audio.extend(sent.samples.iter().map(|v| v + hiss()));
            audio.extend((0..120_000).map(|_| hiss()));
            audio.chunks(4096).for_each(|block| session.process(block, 0.0));
            let messages: Vec<Output> =
                rx.try_iter().map(|t| t.output).filter(|o| matches!(o, Output::Message { .. })).collect();
            let expected = Output::Message {
                from: "N0CALL".into(),
                to: to.into(),
                body: body.into(),
                transport: "fsq".into(),
                number: None,
            };
            assert_eq!(messages, [expected], "{line} {noise:?}");
        }
    }
    // The sounder is the header alone.
    assert!(provider.prepare("N0CALL:", 1500.0, 12_000, &BTreeMap::new()).is_ok());
}
