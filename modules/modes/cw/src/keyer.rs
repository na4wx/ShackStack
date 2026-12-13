//! Morse audio: a keyed tone with shaped edges so it does not click.

/// Rise and fall time of each element.
const EDGE_S: f64 = 0.005;

/// Seconds per dit for the standard "PARIS" word.
fn dit_s(wpm: f64) -> f64 {
    1.2 / wpm
}

/// `None` if the text holds a character with no Morse code here.
pub fn synthesize(text: &str, tone_hz: f64, wpm: f64, rate: u32) -> Option<Vec<f32>> {
    // (keyed, length in dits)
    let mut elements: Vec<(bool, u32)> = Vec::new();
    for word in text.split_whitespace() {
        if !elements.is_empty() {
            elements.push((false, 7));
        }
        for (i, c) in word.chars().enumerate() {
            if i > 0 {
                elements.push((false, 3));
            }
            for (j, mark) in crate::encode(c.to_ascii_uppercase())?.chars().enumerate() {
                if j > 0 {
                    elements.push((false, 1));
                }
                elements.push((true, if mark == '-' { 3 } else { 1 }));
            }
        }
    }
    if elements.is_empty() {
        return None;
    }
    let rate_f = f64::from(rate);
    let edge = (EDGE_S * rate_f).max(1.0);
    let step = std::f64::consts::TAU * tone_hz / rate_f;
    let mut out = Vec::new();
    for (keyed, dits) in elements {
        let len = (f64::from(dits) * dit_s(wpm) * rate_f).round() as usize;
        for i in 0..len {
            let level = if keyed {
                let ramp = (i.min(len - 1 - i) as f64 / edge).min(1.0);
                0.25 - 0.25 * (std::f64::consts::PI * ramp).cos()
            } else {
                0.0
            };
            out.push((level * (step * out.len() as f64).sin()) as f32);
        }
    }
    Some(out)
}
