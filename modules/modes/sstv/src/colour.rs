//! The luminance and colour-difference equations given in the Dayton paper.

pub fn to_yc([r, g, b]: [u8; 3]) -> [f64; 3] {
    let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
    [
        16.0 + 0.003906 * (65.738 * r + 129.057 * g + 25.064 * b),
        128.0 + 0.003906 * (112.439 * r - 94.154 * g - 18.285 * b),
        128.0 + 0.003906 * (-37.945 * r - 74.494 * g + 112.439 * b),
    ]
}

/// From luminance, R-Y and B-Y.
pub fn to_rgb(y: f64, ry: f64, by: f64) -> [u8; 3] {
    let (y, ry, by) = (y - 16.0, ry - 128.0, by - 128.0);
    let clip = |v: f64| (0.003906 * v).round().clamp(0.0, 255.0) as u8;
    [
        clip(298.082 * y + 408.583 * ry),
        clip(298.082 * y - 100.291 * by - 208.12 * ry),
        clip(298.082 * y + 516.411 * by),
    ]
}
