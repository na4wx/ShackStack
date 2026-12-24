//! Station inbox and automatic replies, APRS acknowledgement and contest
//! operating, all through the engine into test files.

mod common;

use common::Sim;
use shackstack_domain::operating::{AssistantSettings, ContestSetting};
use shackstack_domain::protocol::*;
use std::time::Duration;

const JS8: &str = "shackstack.mode.js8-normal";

/// The audio another station's JS8 would put out for one line.
fn js8_audio(line: &str) -> (Vec<f32>, f64) {
    let providers = shackstack_builtins::providers();
    let js8 = providers.iter().find(|p| p.manifest().id == JS8).unwrap();
    let prepared = js8.prepare(line, 1200.0, 12_000, &Default::default()).unwrap();
    (prepared.samples, prepared.start_offset_s)
}

/// Runs until `done`, playing `audio` from the next period boundary. Returns
/// what was transmitted meanwhile, decoded back to text by the JS8 decoder.
fn on_air(sim: &mut Sim, audio: Option<&str>, seconds: f64) -> Vec<Vec<f32>> {
    let start = sim.now();
    let mut queue: Vec<f32> = Vec::new();
    let mut waiting = audio.map(js8_audio);
    let mut sent = Vec::new();
    while sim.now() < start + seconds {
        let now = sim.now();
        if waiting.is_some() && now.rem_euclid(15.0) < 0.1 {
            let (samples, offset) = waiting.take().unwrap();
            queue = vec![0.0; ((offset - now.rem_euclid(15.0)) * 12_000.0) as usize];
            queue.extend(samples);
        }
        let mut chunk = sim.hiss(1200, 0.02);
        for (out, s) in chunk.iter_mut().zip(queue.drain(..1200.min(queue.len()))) {
            *out += s * 0.2;
        }
        sim.step(&chunk);
        sent.extend(sim.transmitted());
        // The decoder runs on its own thread in real time.
        std::thread::sleep(Duration::from_millis(3));
    }
    sent
}

/// What a JS8 receiver reads in a transmission.
fn read_js8(samples: &[f32]) -> String {
    let mut other = Sim::new(&format!("reader-{}", samples.len()));
    other.listen(JS8);
    let mut audio = vec![0.0; 6000];
    audio.extend(samples.iter().map(|s| s * 0.2));
    audio.resize((audio.len() / 180_000 + 2) * 180_000, 0.0);
    while other.now().rem_euclid(15.0) > 0.01 {
        let n = ((15.0 - other.now().rem_euclid(15.0)) * 12_000.0).round().min(1200.0) as usize;
        let quiet = other.hiss(n.max(1), 0.02);
        other.step(&quiet);
    }
    for chunk in audio.chunks(1200) {
        let mut heard = other.hiss(chunk.len(), 0.02);
        heard.iter_mut().zip(chunk).for_each(|(h, s)| *h += s);
        other.step(&heard);
        std::thread::sleep(Duration::from_millis(3));
    }
    for _ in 0..50 {
        other.idle();
        std::thread::sleep(Duration::from_millis(20));
    }
    let lines: Vec<String> = other
        .snap()
        .events
        .into_iter()
        .filter_map(|e| match e.output {
            shackstack_domain::module::Output::Decode { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    let _ = std::fs::remove_dir_all(&other.dir);
    lines.join("\n")
}

fn automatic(auto_reply: bool) -> Command {
    Command::SetAssistant {
        settings: AssistantSettings {
            auto_reply,
            store_forward: true,
            audio_hz: 1500.0,
            ..Default::default()
        },
    }
}

#[test]
fn js8_messages_are_held_answered_only_when_switched_on_and_armed_and_stop_ends_it() {
    let mut sim = Sim::new("js8-auto");
    sim.listen(JS8);
    let arm = Command::ArmTestTransmit { dial_hz: 7_078_000, minutes: 15 };
    sim.run(arm.clone());
    sim.check_clock();

    // Switched off: the message reaches the inbox and nothing is sent.
    let sent = on_air(&mut sim, Some("N1BBB: N0AAA MSG HELLO"), 45.0);
    assert!(sent.is_empty());
    let inbox = sim.messages();
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!((inbox[0].from.as_str(), inbox[0].body.as_str()), ("N1BBB", "MSG HELLO"));

    // Switched on: a message for a third station is held and acknowledged.
    sim.run(automatic(true));
    let sent = on_air(&mut sim, Some("N1BBB: N0AAA MSG TO:N2CCC CALL HOME"), 90.0);
    assert_eq!(sent.len(), 1);
    assert!(read_js8(&sent[0]).contains("N0AAA: N1BBB ACK"));
    let held: Vec<Message> = sim.messages().into_iter().filter(|m| m.state == MessageState::Held).collect();
    assert_eq!(held.len(), 1, "{:?}", sim.messages());
    assert_eq!((held[0].from.as_str(), held[0].to.as_str()), ("N1BBB", "N2CCC"));

    // Its recipient collects it, and it is marked delivered once sent.
    let line = format!("N2CCC: N0AAA QUERY MSG {}", held[0].id);
    let sent = on_air(&mut sim, Some(&line), 150.0);
    assert_eq!(sent.len(), 1, "{:?}", sim.snap().notice);
    let heard = read_js8(&sent[0]);
    assert!(heard.contains("MSG CALL HOME FROM N1BBB"), "{heard}");
    let state = sim.messages().into_iter().find(|m| m.id == held[0].id).unwrap().state;
    assert_eq!(state, MessageState::Delivered);

    // STOP switches the automation off; arming again does not bring it back.
    let Reply::Tx(_) = sim.run(Command::StopTx) else { panic!() };
    assert!(!sim.snap().operating.assistant.auto_reply);
    sim.run(arm);
    assert!(on_air(&mut sim, Some("N3DDD: N0AAA SNR?"), 45.0).is_empty());

    // Switched on but not armed: nothing is sent, and nothing is kept for later.
    sim.run(automatic(true));
    sim.run(Command::StopExchange);
    sim.run(Command::SelectModule { id: JS8.into() });
    assert!(on_air(&mut sim, Some("N4EEE: N0AAA SNR?"), 45.0).is_empty());
    assert_eq!(sim.snap().operating.queued, None);
    let _ = std::fs::remove_dir_all(&sim.dir);
}

#[test]
fn heartbeats_go_out_only_when_switched_on() {
    let mut sim = Sim::new("js8-heartbeat");
    sim.listen(JS8);
    sim.run(Command::ArmTestTransmit { dial_hz: 7_078_000, minutes: 15 });
    sim.check_clock();
    assert!(on_air(&mut sim, None, 400.0).is_empty());
    let settings = AssistantSettings { heartbeat_minutes: 5, audio_hz: 700.0, ..Default::default() };
    sim.run(Command::SetAssistant { settings });
    let sent = on_air(&mut sim, None, 330.0);
    assert_eq!(sent.len(), 1);
    assert!(read_js8(&sent[0]).contains("HEARTBEAT"));
    let _ = std::fs::remove_dir_all(&sim.dir);
}

#[test]
fn an_aprs_message_is_acknowledged_only_when_asked() {
    use shackstack_mode_packet::{ax25, compose, synthesize, Demodulator};
    let mut sim = Sim::new("aprs-ack");
    sim.listen("shackstack.mode.packet1200");
    let frame = compose("N1BBB-7 @N0AAA meet at noon{42", &[]).unwrap();
    let mut audio = vec![0.0; 1200];
    audio.extend(synthesize(&ax25::encode(&frame).unwrap(), 12_000));
    audio.resize(audio.len() + 6000, 0.0);
    for chunk in audio.chunks(1200) {
        sim.step(chunk);
    }
    // The decoder runs on its own thread, which a busy computer can hold up.
    for _ in 0..500 {
        if !sim.messages().is_empty() {
            break;
        }
        sim.idle();
        std::thread::sleep(Duration::from_millis(20));
    }
    let inbox = sim.messages();
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!(inbox[0].number.as_deref(), Some("42"), "{inbox:?}");

    let ask = |sim: &mut Sim| {
        let generation = sim.generation();
        sim.station.handle(Command::AcknowledgeMessage { id: inbox[0].id, audio_hz: 1700.0, generation })
    };
    assert_eq!(ask(&mut sim).unwrap_err().code, "tx_unavailable");
    assert!(sim.transmitted().is_empty());
    sim.run(Command::ArmTestTransmit { dial_hz: 144_390_000, minutes: 5 });
    ask(&mut sim).unwrap();
    sim.step(&[0.0; 240]);
    let sent = sim.transmitted();
    let mut modem = Demodulator::new(12_000);
    let body = sent[0].iter().find_map(|&s| modem.push(s)).unwrap();
    let text = ax25::monitor(&ax25::parse(&body).unwrap());
    assert!(text.starts_with("N0AAA>") && text.ends_with("::N1BBB-7  :ack42"), "{text}");
    let _ = std::fs::remove_dir_all(&sim.dir);
}

fn contest(name: &str, exchange: &str, next_serial: u32) -> Command {
    let setting = ContestSetting { contest: name.into(), exchange: exchange.into(), next_serial };
    Command::SetContest { setting }
}

fn cabrillo(sim: &mut Sim, name: &str, practice: bool) -> String {
    let command = Command::ExportCabrillo {
        contest: name.into(),
        since: "2000-01-01T00:00".into(),
        my_exchange: String::new(),
        tags: vec![],
        practice,
    };
    let Reply::Export { text, .. } = sim.run(command) else { panic!() };
    text
}

#[test]
fn contest_serials_and_exchanges_are_logged_and_exported() {
    let mut sim = Sim::new("contest-serial");
    sim.run(contest("cq-wpx-cw", "#", 7));
    let expanded = sim.run(Command::ExpandMacro {
        template: "<CALL> <RST> <EXCH> <SERIAL>".into(),
        call: "N1BBB".into(),
        rst: "599".into(),
    });
    assert!(matches!(expanded, Reply::Text(t) if t == "N1BBB 599 007 007"));
    for (minute, call, received) in [(0, "N1BBB", "12"), (1, "N2CCC", "345")] {
        let contact = NewContact {
            call: call.into(),
            start_utc: format!("2026-05-30T12:0{minute}"),
            band: "20m".into(),
            freq_hz: 14_025_000,
            mode: "CW".into(),
            rst_sent: "599".into(),
            rst_rcvd: "599".into(),
            grid: String::new(),
            notes: String::new(),
        };
        sim.run(Command::LogContestContact { contact, received: received.into(), practice: false });
    }
    assert_eq!(sim.snap().operating.contest.next_serial, 9);
    let text = cabrillo(&mut sim, "CQ-WPX-CW", false);
    let lines: Vec<Vec<&str>> =
        text.lines().filter(|l| l.starts_with("QSO:")).map(|l| l.split_whitespace().collect()).collect();
    assert_eq!(lines[0][5..], ["N0AAA", "599", "007", "N1BBB", "599", "12"], "{text}");
    assert_eq!(lines[1][5..], ["N0AAA", "599", "008", "N2CCC", "599", "345"], "{text}");
    let _ = std::fs::remove_dir_all(&sim.dir);
}

fn ft8_slot(message: &str) -> Vec<f32> {
    let (_, tones) = shackstack_mode_ft8::encode(message, false).unwrap();
    let signal = shackstack_mode_ft8::synthesize(&tones, false, 1500.0, 12_000);
    let mut slot = vec![0.0; 180_000];
    for (i, s) in signal.iter().enumerate() {
        slot[6000 + i] = s * 0.2;
    }
    slot
}

#[test]
fn an_ft8_grid_contest_exchange_runs_and_logs_the_grids() {
    let mut sim = Sim::new("contest-ft8");
    sim.run(contest("ARRL-VHF-JUN", "AA00", 1));
    sim.listen("shackstack.mode.ft8");
    sim.run(Command::ArmTestTransmit { dial_hz: 144_174_000, minutes: 10 });
    sim.check_clock();
    let generation = sim.generation();
    sim.run(Command::StartExchange { partner: None, audio_hz: 1200.0, parity: 0, generation });

    let replies = ["N0AAA N1BBB BB11", "N0AAA N1BBB RR73"];
    let (mut queue, mut slot, mut step, mut sent) = (Vec::new(), i64::MIN, 0, Vec::new());
    let start = sim.now();
    while sim.now() < start + 100.0 {
        let now = sim.now() + 0.1;
        let current = (now / 15.0).floor() as i64;
        if current != slot {
            slot = current;
            queue = match replies.get(step) {
                Some(reply) if current.rem_euclid(2) == 1 && !sent.is_empty() => {
                    step += 1;
                    ft8_slot(reply)
                }
                _ => vec![0.0; 180_000],
            };
        }
        let mut chunk = sim.hiss(1200, 0.05);
        for (out, s) in chunk.iter_mut().zip(queue.drain(..1200.min(queue.len()))) {
            *out += s;
        }
        sim.step(&chunk);
        let tx = sim.snap().tx;
        if tx.state == TxState::Transmitting {
            let message = tx.pending.unwrap();
            if sent.last() != Some(&message) {
                sent.push(message);
            }
        }
    }
    assert_eq!(sent, ["CQ TEST N0AAA AA00", "N1BBB N0AAA R AA00", "N1BBB N0AAA 73"]);
    let text = cabrillo(&mut sim, "ARRL-VHF-JUN", true);
    let line = text.lines().find(|l| l.starts_with("QSO:")).unwrap();
    assert_eq!(line.split_whitespace().collect::<Vec<_>>()[5..], ["N0AAA", "AA00", "N1BBB", "BB11"]);

    // A contest this mode cannot send is refused rather than run as a normal QSO.
    sim.run(contest("ARRL-FIELD-DAY", "1D EMA", 1));
    let generation = sim.generation();
    let refused = sim
        .station
        .handle(Command::StartExchange { partner: None, audio_hz: 1200.0, parity: 0, generation })
        .unwrap_err();
    assert!(refused.message.contains("grid-exchange"), "{refused}");
    let _ = std::fs::remove_dir_all(&sim.dir);
}

const FSQ: &str = "shackstack.mode.fsq";

/// FSQ sits at 1500 Hz; the station starts at another tone.
fn listen_fsq(sim: &mut Sim) {
    sim.listen(FSQ);
    let generation = sim.generation();
    sim.run(Command::SelectAudioFrequency { hz: 1500.0, generation });
}

/// Plays one FSQ line from another station and returns what was transmitted.
fn fsq_on_air(sim: &mut Sim, line: &str) -> Vec<Vec<f32>> {
    let providers = shackstack_builtins::providers();
    let fsq = providers.iter().find(|p| p.manifest().id == FSQ).unwrap();
    let mut audio = fsq.prepare(line, 1500.0, 12_000, &Default::default()).unwrap().samples;
    audio.iter_mut().for_each(|s| *s *= 0.4);
    audio.splice(0..0, std::iter::repeat_n(0.0, 12_000));
    audio.resize(audio.len() + 12_000 * 45, 0.0);
    let mut sent = Vec::new();
    for chunk in audio.chunks(1200) {
        let mut heard = sim.hiss(chunk.len(), 0.01);
        heard.iter_mut().zip(chunk).for_each(|(h, s)| *h += s);
        sim.step(&heard);
        sent.extend(sim.transmitted());
        // The decoder runs on its own thread.
        std::thread::sleep(Duration::from_millis(3));
    }
    sent
}

/// What another FSQ receiver shows for a transmission.
fn read_fsq(samples: &[f32]) -> String {
    let mut other = Sim::new(&format!("fsq-reader-{}", samples.len()));
    listen_fsq(&mut other);
    let mut audio = vec![0.0; 12_000];
    audio.extend(samples.iter().map(|s| s * 0.4));
    audio.resize(audio.len() + 12_000 * 10, 0.0);
    for chunk in audio.chunks(1200) {
        let mut heard = other.hiss(chunk.len(), 0.01);
        heard.iter_mut().zip(chunk).for_each(|(h, s)| *h += s);
        other.step(&heard);
        std::thread::sleep(Duration::from_millis(3));
    }
    for _ in 0..50 {
        other.idle();
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = other
        .snap()
        .events
        .into_iter()
        .filter_map(|e| match e.output {
            shackstack_domain::module::Output::Text { text } => Some(text),
            _ => None,
        })
        .collect();
    let _ = std::fs::remove_dir_all(&other.dir);
    text
}

#[test]
fn fsq_commands_are_answered_only_when_switched_on_and_stop_ends_it() {
    let mut sim = Sim::new("fsq-auto");
    listen_fsq(&mut sim);
    sim.run(Command::ArmTestTransmit { dial_hz: 7_104_000, minutes: 15 });
    sim.check_clock();
    assert!(fsq_on_air(&mut sim, "N1BBB: n0aaa?").is_empty());
    assert_eq!(sim.messages().len(), 1, "{:?}", sim.messages());

    sim.run(automatic(true));
    let sent = fsq_on_air(&mut sim, "N1BBB: n0aaa?");
    assert_eq!(sent.len(), 1, "{:?}", sim.snap().notice);
    let heard = read_fsq(&sent[0]);
    assert!(heard.contains("n0aaa:") && heard.contains("n1bbb snr="), "{heard}");

    // Relaying is its own switch.
    assert!(fsq_on_air(&mut sim, "N2CCC: n0aaa;n3ddd hello").is_empty());

    let Reply::Tx(_) = sim.run(Command::StopTx) else { panic!() };
    assert!(!sim.snap().operating.assistant.auto_reply);
    sim.run(Command::ArmTestTransmit { dial_hz: 7_104_000, minutes: 15 });
    assert!(fsq_on_air(&mut sim, "N4EEE: n0aaa?").is_empty());
    let _ = std::fs::remove_dir_all(&sim.dir);
}

#[test]
fn js8_relays_and_acknowledges_heartbeats_only_when_switched_on() {
    let mut sim = Sim::new("js8-relay");
    sim.listen(JS8);
    let arm = Command::ArmTestTransmit { dial_hz: 7_078_000, minutes: 15 };
    sim.run(arm.clone());
    sim.check_clock();

    // Replies alone neither relay nor acknowledge a heartbeat.
    sim.run(automatic(true));
    assert!(on_air(&mut sim, Some("N1BBB: N0AAA>N2CCC HELLO"), 60.0).is_empty());
    assert!(on_air(&mut sim, Some("N3DDD: @HB HEARTBEAT FN31"), 45.0).is_empty());

    let settings = AssistantSettings {
        auto_reply: true,
        relay: true,
        heartbeat_minutes: 60,
        audio_hz: 1500.0,
        ..Default::default()
    };
    sim.run(Command::SetAssistant { settings });
    let sent = on_air(&mut sim, Some("N4EEE: N0AAA>N2CCC HELLO"), 90.0);
    assert_eq!(sent.len(), 1, "{:?}", sim.snap().notice);
    let heard = read_js8(&sent[0]);
    assert!(heard.contains("N2CCC> HELLO *DE* N4EEE") || heard.contains("N2CCC>HELLO *DE* N4EEE"), "{heard}");

    let sent = on_air(&mut sim, Some("N5FFF: @HB HEARTBEAT FN31"), 90.0);
    assert_eq!(sent.len(), 1, "{:?}", sim.snap().notice);
    let heard = read_js8(&sent[0]);
    assert!(heard.contains("N5FFF HEARTBEAT SNR"), "{heard}");

    let Reply::Tx(_) = sim.run(Command::StopTx) else { panic!() };
    assert!(!sim.snap().operating.assistant.relay);
    sim.run(arm);
    assert!(on_air(&mut sim, Some("N6GGG: N0AAA>N2CCC HELLO"), 60.0).is_empty());
    let _ = std::fs::remove_dir_all(&sim.dir);
}
