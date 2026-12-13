//! NOAA SWPC JSON. Values are reported with their own time stamps so stale data
//! can be labelled. There is deliberately no MUF estimate: a defensible one
//! needs the ITU-R F2-layer coefficient maps or ionosonde data, not solar flux.

use chrono::NaiveDateTime;
use serde_json::Value;

use crate::{Error, Result};

pub const KP_URL: &str = "https://services.swpc.noaa.gov/products/noaa-planetary-k-index.json";
pub const FLUX_URL: &str = "https://services.swpc.noaa.gov/json/f107_cm_flux.json";
pub const XRAY_URL: &str = "https://services.swpc.noaa.gov/json/goes/primary/xrays-1-day.json";
pub const ATTRIBUTION: &str = "NOAA Space Weather Prediction Center";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Unix seconds, UTC.
    pub at: i64,
    pub value: f64,
}

fn time(v: &Value) -> Option<i64> {
    let text = v.as_str()?.trim_end_matches('Z').replace('T', " ");
    let text = text.split('.').next()?;
    Some(NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok()?.and_utc().timestamp())
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

/// Rows as objects, whether the feed sends objects or a header row and arrays.
fn rows(json: &str) -> Result<Vec<serde_json::Map<String, Value>>> {
    let value: Value = serde_json::from_str(json).map_err(|e| Error::Protocol(e.to_string()))?;
    let Value::Array(items) = value else { return Err(Error::Protocol("Expected a list.".into())) };
    let header: Option<Vec<String>> = items
        .first()
        .and_then(Value::as_array)
        .map(|h| h.iter().filter_map(|c| c.as_str().map(str::to_string)).collect());
    Ok(match header {
        Some(header) => items[1..]
            .iter()
            .filter_map(Value::as_array)
            .map(|row| header.iter().cloned().zip(row.iter().cloned()).collect())
            .collect(),
        None => items.into_iter().filter_map(|i| i.as_object().cloned()).collect(),
    })
}

fn series(
    json: &str,
    field: &str,
    keep: impl Fn(&serde_json::Map<String, Value>) -> bool,
) -> Result<Vec<Reading>> {
    let mut out: Vec<Reading> = rows(json)?
        .iter()
        .filter(|r| keep(r))
        .filter_map(|r| Some(Reading { at: time(r.get("time_tag")?)?, value: number(r.get(field)?)? }))
        .filter(|r| r.value >= 0.0)
        .collect();
    out.sort_by_key(|r| r.at);
    Ok(out)
}

/// Planetary K index, oldest first.
pub fn kp(json: &str) -> Result<Vec<Reading>> {
    series(json, "Kp", |_| true)
}

/// 10.7 cm solar radio flux (2800 MHz) in solar flux units.
pub fn flux(json: &str) -> Result<Vec<Reading>> {
    series(json, "flux", |r| r.get("frequency").and_then(number).is_none_or(|f| f == 2800.0))
}

/// GOES long-wavelength X-ray flux, W/m².
pub fn xray(json: &str) -> Result<Vec<Reading>> {
    series(json, "flux", |r| r.get("energy").and_then(Value::as_str) == Some("0.1-0.8nm"))
}

/// Flare class such as `M2.5` for a long-wavelength X-ray flux.
pub fn flare_class(watts_per_m2: f64) -> String {
    let (letter, base) = match watts_per_m2 {
        f if f >= 1e-4 => ('X', 1e-4),
        f if f >= 1e-5 => ('M', 1e-5),
        f if f >= 1e-6 => ('C', 1e-6),
        f if f >= 1e-7 => ('B', 1e-7),
        _ => ('A', 1e-8),
    };
    format!("{letter}{:.1}", watts_per_m2 / base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_shapes() {
        let arrays = r#"[["time_tag","Kp","a_running"],["2026-12-13 03:00:00.000","2.33","9"],["2026-12-13 00:00:00.000",null,"1"]]"#;
        let k = kp(arrays).unwrap();
        assert_eq!((k.len(), k[0].value), (1, 2.33));
        let objects = r#"[{"time_tag":"2026-12-13T03:00:00","Kp":3.0}]"#;
        assert_eq!(kp(objects).unwrap()[0].at, k[0].at);
        let f = flux(r#"[{"time_tag":"2026-12-13T20:00:00","frequency":2800,"flux":151},{"time_tag":"2026-12-13T20:00:00","frequency":1415,"flux":80}]"#).unwrap();
        assert_eq!((f.len(), f[0].value), (1, 151.0));
        let x = xray(r#"[{"time_tag":"2026-12-13T20:00:00Z","flux":2.5e-5,"energy":"0.1-0.8nm"},{"time_tag":"2026-12-13T20:00:00Z","flux":1e-6,"energy":"0.05-0.4nm"}]"#).unwrap();
        assert_eq!((x.len(), flare_class(x[0].value).as_str()), (1, "M2.5"));
        assert!(kp("{}").is_err());
    }
}
