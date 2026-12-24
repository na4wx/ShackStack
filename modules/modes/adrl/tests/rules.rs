//! What the driver refuses to transmit.

use shackstack_domain::net::*;
use shackstack_mode_adrl::NetStation;

fn settings(license: &str) -> NetSettings {
    NetSettings { license: license.into(), host: true, relay: true, repeater: false, listen: false }
}

fn on(dial_hz: u64) -> RadioFacts {
    RadioFacts { dial_hz: Some(dial_hz), usable: true, ..RadioFacts::default() }
}

/// Runs the clock and counts transmissions.
fn run(station: &mut NetStation, facts: RadioFacts, from: f64, seconds: u32) -> usize {
    (0..seconds)
        .filter(|&s| {
            let now = from + f64::from(s);
            station.radio(now, facts);
            station.poll(now).is_some()
        })
        .count()
}

#[test]
fn switching_on_needs_a_license_that_may_send_data_there() {
    for (license, facts, why) in [
        ("", on(7_101_000), "license"),
        ("technician", on(7_101_000), "not a data segment"),
        ("extra", on(7_250_000), "not a data segment"),
        ("general", on(14_010_000), "not a data segment"),
        ("extra", RadioFacts::default(), "frequency is not known"),
        ("extra", RadioFacts { dial_hz: Some(7_101_000), ..RadioFacts::default() }, "USB or FM"),
    ] {
        let mut station = NetStation::new("N0CALL").unwrap();
        station.radio(0.0, facts);
        let refused = station.switch_on(1.0, settings(license)).unwrap_err();
        assert!(refused.contains(why), "{license}: {refused}");
        assert_eq!(run(&mut station, facts, 2.0, 200), 0);
    }
    assert!(NetStation::new("not a call").is_none());
}

#[test]
fn moving_the_radio_somewhere_forbidden_stops_transmitting() {
    let mut station = NetStation::new("N0CALL").unwrap();
    station.radio(0.0, on(7_101_000));
    station.switch_on(0.0, settings("extra")).unwrap();
    assert!(run(&mut station, on(7_101_000), 1.0, 200) > 0);
    assert_eq!(run(&mut station, on(7_200_000), 201.0, 300), 0);
    assert!(station.status(501.0).blocked.is_some());
    assert!(run(&mut station, on(7_101_000), 501.0, 200) > 0, "and resumes when moved back");
}

#[test]
fn outside_the_automatic_segments_it_needs_an_operator() {
    // 7.070 MHz: data is allowed, automatic control is not.
    let mut station = NetStation::new("N0CALL").unwrap();
    station.radio(0.0, on(7_070_000));
    station.switch_on(0.0, settings("extra")).unwrap();
    let status = station.status(1.0);
    assert!(!status.unattended && status.minutes_left == Some(30));
    assert!(run(&mut station, on(7_070_000), 1.0, 1700) > 0);
    station.operator_present(1700.0);
    assert!(run(&mut station, on(7_070_000), 1701.0, 1700) > 0, "still attended");
    run(&mut station, on(7_070_000), 3401.0, 200);
    assert!(!station.status(3600.0).on, "switched itself off");
    assert_eq!(run(&mut station, on(7_070_000), 3601.0, 600), 0);
}

#[test]
fn inside_them_it_may_run_alone() {
    let mut station = NetStation::new("N0CALL").unwrap();
    station.radio(0.0, on(7_101_000));
    station.switch_on(0.0, settings("extra")).unwrap();
    run(&mut station, on(7_101_000), 1.0, 4000);
    assert!(station.status(4001.0).on && station.status(4001.0).unattended);
}

#[test]
fn halt_is_final_and_switching_off_says_goodbye_once() {
    let mut station = NetStation::new("N0CALL").unwrap();
    station.radio(0.0, on(7_101_000));
    station.switch_on(0.0, settings("extra")).unwrap();
    run(&mut station, on(7_101_000), 1.0, 200);
    station.switch_off(201.0);
    assert_eq!(run(&mut station, on(7_101_000), 202.0, 100), 1);
    assert!(station.finished());
    station.switch_on(400.0, settings("extra")).unwrap();
    station.halt("STOP TX was pressed.");
    assert_eq!(run(&mut station, on(7_101_000), 401.0, 300), 0);
    assert!(station.status(700.0).state.contains("STOP TX"));
}

/// A repeater takes a moment to key up, so the signal waits for it.
#[test]
fn on_a_repeater_each_transmission_starts_with_silence() {
    let mut station = NetStation::new("N0CALL").unwrap();
    let facts =
        RadioFacts { dial_hz: Some(146_940_000), usable: true, fm: true, lower_sideband: false, meter: None };
    station.radio(0.0, facts);
    station.switch_on(0.0, NetSettings { repeater: true, ..settings("technician") }).unwrap();
    let burst = (1..100).find_map(|s| station.poll(f64::from(s))).expect("calls");
    assert!(burst.samples[..6000].iter().all(|&v| v == 0.0));
}

/// A message whose end never comes is shown as incomplete, not as still arriving.
#[test]
fn a_listener_gives_up_on_a_message_that_stops() {
    use shackstack_mode_adrl::modem::{modulate, Burst, Mask};
    use shackstack_mode_adrl::wire::{Body, Frame, ALL};
    let mut station = NetStation::new("N0CALL").unwrap();
    station.radio(0.0, on(7_101_000));
    station.switch_on(0.0, NetSettings { listen: true, ..NetSettings::default() }).unwrap();
    let body = Body::Data { author: "N1CALL".into(), to: String::new(), number: 3, total: 4, left: 3 };
    let frame =
        Frame { net: 9, repeater: false, source: 2, dest: ALL, call: "N1CALL".into(), origin: None, body };
    let block = [&[0, 0][..], &[7; 128]].concat();
    let burst = Burst { control: frame.encode(), level: 2, mask: Mask::narrow(), blocks: vec![block] };
    let mut audio = modulate(&burst);
    audio.resize(audio.len() + 12_000, 0.0);
    station.feed(5.0, &audio, 12_000);
    assert_eq!(station.messages()[0].state, "receiving");
    for s in 6..400 {
        station.feed(f64::from(s), &[0.0; 1200], 12_000);
        assert!(station.poll(f64::from(s)).is_none());
    }
    assert_eq!(station.messages()[0].state, "incomplete");
}
