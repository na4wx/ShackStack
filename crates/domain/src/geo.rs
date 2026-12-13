//! Maidenhead locators, great-circle geometry and the solar terminator.
//! Spherical Earth (mean radius); distances are good to about 0.5 %.

const EARTH_KM: f64 = 6371.0088;

/// Centre of a 4, 6 or 8 character locator as (latitude, longitude) in degrees.
pub fn grid_center(grid: &str) -> Option<(f64, f64)> {
    let g = grid.trim().to_ascii_uppercase().into_bytes();
    if !matches!(g.len(), 4 | 6 | 8) {
        return None;
    }
    let letter = |c: u8, last: u8| (b'A'..=last).contains(&c).then(|| f64::from(c - b'A'));
    let digit = |c: u8| c.is_ascii_digit().then(|| f64::from(c - b'0'));
    let mut lon = letter(g[0], b'R')? * 20.0 - 180.0 + digit(g[2])? * 2.0;
    let mut lat = letter(g[1], b'R')? * 10.0 - 90.0 + digit(g[3])?;
    let (mut w, mut h) = (2.0, 1.0);
    if g.len() >= 6 {
        w /= 24.0;
        h /= 24.0;
        lon += letter(g[4], b'X')? * w;
        lat += letter(g[5], b'X')? * h;
    }
    if g.len() == 8 {
        w /= 10.0;
        h /= 10.0;
        lon += digit(g[6])? * w;
        lat += digit(g[7])? * h;
    }
    Some((lat + h / 2.0, lon + w / 2.0))
}

/// (distance km, initial true bearing degrees) along the short path.
pub fn distance_bearing(from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let (p1, p2) = (from.0.to_radians(), to.0.to_radians());
    let dl = (to.1 - from.1).to_radians();
    let a = ((p2 - p1) / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let km = 2.0 * EARTH_KM * a.sqrt().min(1.0).asin();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    (km, y.atan2(x).to_degrees().rem_euclid(360.0))
}

pub fn long_path(short: (f64, f64)) -> (f64, f64) {
    (std::f64::consts::TAU * EARTH_KM - short.0, (short.1 + 180.0).rem_euclid(360.0))
}

/// Points along the great circle, for drawing.
pub fn path(from: (f64, f64), to: (f64, f64), steps: u32) -> Vec<(f64, f64)> {
    let vector = |(lat, lon): (f64, f64)| {
        let (lat, lon) = (lat.to_radians(), lon.to_radians());
        [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
    };
    let (a, b) = (vector(from), vector(to));
    let omega = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos();
    (0..=steps)
        .map(|i| {
            let t = f64::from(i) / f64::from(steps.max(1));
            if omega.sin().abs() < 1e-9 {
                return if t < 0.5 { from } else { to };
            }
            let (ka, kb) = (((1.0 - t) * omega).sin() / omega.sin(), (t * omega).sin() / omega.sin());
            let v = [ka * a[0] + kb * b[0], ka * a[1] + kb * b[1], ka * a[2] + kb * b[2]];
            (v[2].atan2(v[0].hypot(v[1])).to_degrees(), v[1].atan2(v[0]).to_degrees())
        })
        .collect()
}

/// Subsolar point (latitude, longitude). NOAA low-precision formulae, about 0.5 degree.
pub fn subsolar(unix_s: f64) -> (f64, f64) {
    let d = unix_s / 86_400.0 - 10_957.5; // days since J2000.0
    let g = (357.529 + 0.985_600_28 * d).rem_euclid(360.0).to_radians();
    let q = (280.459 + 0.985_647_36 * d).rem_euclid(360.0);
    let l = (q + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let e = (23.439 - 0.000_000_36 * d).to_radians();
    let declination = (e.sin() * l.sin()).asin();
    let right_ascension = (e.cos() * l.sin()).atan2(l.cos()).to_degrees();
    let gmst = (280.460_618_37 + 360.985_647_366_29 * d).rem_euclid(360.0);
    let lon = (right_ascension - gmst + 540.0).rem_euclid(360.0) - 180.0;
    (declination.to_degrees(), lon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locators_and_great_circles() {
        let near = |a: f64, b: f64, tol: f64| assert!((a - b).abs() < tol, "{a} vs {b}");
        // FN31pr contains ARRL headquarters (41.7148 N, 72.7272 W).
        let (lat, lon) = grid_center("FN31pr").unwrap();
        near(lat, 41.7148, 0.03);
        near(lon, -72.7272, 0.05);
        assert!(grid_center("ZZ00").is_none() && grid_center("FN3").is_none());
        // London to New York: about 5570 km on a bearing of 288.
        let d = distance_bearing((51.5074, -0.1278), (40.7128, -74.0060));
        near(d.0, 5570.0, 15.0);
        near(d.1, 288.3, 1.0);
        near(long_path(d).0 + d.0, 40_030.0, 2.0);
        // Across the antimeridian the short way, not around the world.
        near(distance_bearing((0.0, 179.0), (0.0, -179.0)).0, 222.4, 1.0);
        let mid = path((0.0, 170.0), (0.0, -170.0), 2)[1];
        near(mid.1.abs(), 180.0, 0.01);
        near(distance_bearing((89.0, 0.0), (89.0, 180.0)).0, 222.4, 1.0);
    }

    #[test]
    fn subsolar_point_at_solstice_and_equinox() {
        // 2026-06-21 12:00 UTC and 2026-03-20 14:46 UTC (equinox).
        let june = subsolar(1_782_043_200.0);
        assert!((june.0 - 23.43).abs() < 0.1 && june.1.abs() < 1.0, "{june:?}");
        let march = subsolar(1_774_017_960.0);
        assert!(march.0.abs() < 0.1, "{march:?}");
    }
}
