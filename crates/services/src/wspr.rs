//! WSPRnet spot upload. Form fields follow WSJT-X `Network/wsprnet.cpp`
//! (GPL-3.0-or-later; see `vendor/cty/VENDORED.md`). WSPRnet is plain HTTP, so
//! [`crate::http::PlainHttp`] can carry it.

use chrono::{DateTime, Utc};

use crate::http::{Request, Response};
use crate::queue::Outcome;

pub const URL: &str = "http://wsprnet.org/post/";

#[derive(Debug, Clone)]
pub struct Station {
    pub call: String,
    pub grid: String,
    /// Dial frequency of the receiver.
    pub dial_hz: u64,
    /// Transmit power as configured, dBm.
    pub power_dbm: i32,
    /// Percentage of slots this station transmits in.
    pub tx_percent: u8,
}

/// One decoded WSPR-2 spot.
#[derive(Debug, Clone)]
pub struct Spot {
    /// Unix seconds at the start of the slot.
    pub at: i64,
    pub snr_db: i32,
    pub dt_s: f32,
    pub drift: i32,
    pub frequency_hz: u64,
    pub call: String,
    /// Empty for message types that carry none.
    pub grid: String,
    pub power_dbm: i32,
}

fn mhz(hz: u64) -> String {
    format!("{:.6}", hz as f64 / 1e6)
}

pub fn spot(station: &Station, s: &Spot) -> Option<Request> {
    let at = DateTime::<Utc>::from_timestamp(s.at, 0)?;
    Some(Request::post_form(
        URL,
        &[
            ("function", "wspr"),
            ("date", &at.format("%y%m%d").to_string()),
            ("time", &at.format("%H%M").to_string()),
            ("sig", &s.snr_db.to_string()),
            ("dt", &format!("{:.1}", s.dt_s)),
            ("drift", &s.drift.to_string()),
            ("tqrg", &mhz(s.frequency_hz)),
            ("tcall", &s.call),
            ("tgrid", &s.grid),
            ("dbm", &s.power_dbm.to_string()),
            ("version", "ShackStack"),
            ("rcall", &station.call),
            ("rgrid", &station.grid),
            ("rqrg", &mhz(station.dial_hz)),
            ("mode", "2"),
        ],
    ))
}

/// Status for a receive slot in which nothing was decoded.
pub fn no_spot(station: &Station) -> Request {
    Request::post_form(
        URL,
        &[
            ("function", "wsprstat"),
            ("rcall", &station.call),
            ("rgrid", &station.grid),
            ("rqrg", &mhz(station.dial_hz)),
            ("tpct", &station.tx_percent.to_string()),
            ("tqrg", &mhz(station.dial_hz + 1500)),
            ("dbm", &station.power_dbm.to_string()),
            ("version", "ShackStack"),
            ("mode", "2"),
        ],
    )
}

pub fn outcome(is_spot: bool, response: &Response) -> Outcome {
    match response.status {
        200 if !is_spot || response.body.contains("spot(s) added") => Outcome::Done,
        200 => Outcome::Refused("WSPRnet did not accept the spot.".into()),
        429 | 500..=599 => Outcome::Retry,
        other => Outcome::Refused(format!("WSPRnet answered {other}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{PlainHttp, Transport};
    use crate::testing::http_once;

    #[test]
    fn posts_a_spot_to_a_fake_server() {
        let station = Station {
            call: "N0CALL".into(),
            grid: "EM48".into(),
            dial_hz: 14_095_600,
            power_dbm: 37,
            tx_percent: 0,
        };
        let s = Spot {
            at: 1_795_880_520,
            snr_db: -21,
            dt_s: -0.3,
            drift: 0,
            frequency_hz: 14_097_090,
            call: "N0CALL/1".into(),
            grid: "FN31".into(),
            power_dbm: 23,
        };
        let mut request = spot(&station, &s).unwrap();
        let (address, server) = http_once("200 OK", "1 spot(s) added");
        request.url = format!("http://{address}/post/");
        let reply = PlainHttp::default().send(&request).unwrap();
        assert!(matches!(outcome(true, &reply), Outcome::Done));
        let seen = server.join().unwrap();
        assert!(seen.contains("tqrg=14.097090&tcall=N0CALL%2F1&tgrid=FN31&dbm=23"), "{seen}");
        assert!(String::from_utf8(no_spot(&station).body)
            .unwrap()
            .starts_with("function=wsprstat&rcall=N0CALL"));
        assert!(matches!(outcome(true, &Response { status: 503, body: String::new() }), Outcome::Retry));
    }
}
