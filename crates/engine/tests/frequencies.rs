//! Saved frequencies: kept, edited and refused when they cannot be honoured.
//! Recalling on a simulated radio is covered in `radio.rs`.

use shackstack_domain::frequency::SavedFrequency;
use shackstack_domain::protocol::{Command, Reply};
use shackstack_engine::{Registry, Station};

fn list(reply: Reply) -> Vec<SavedFrequency> {
    let Reply::Frequencies(list) = reply else { panic!() };
    list
}

#[test]
fn saved_frequencies_are_kept_edited_and_checked() {
    let dir = std::env::temp_dir().join(format!("shackstack-freq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || {
        let registry = Registry::new(shackstack_builtins::providers()).unwrap();
        Station::new(registry, dir.clone(), dir.join("none")).unwrap()
    };
    let mut s = open();
    let repeater = SavedFrequency {
        name: " Club ".into(),
        rx_hz: 146_940_000,
        mode: "fm".into(),
        tx_hz: Some(146_340_000),
        tone: "encode".into(),
        tone_dhz: 1000,
        ..Default::default()
    };
    let save = |s: &mut Station, entry| s.handle(Command::SaveFrequency { entry });
    let kept = list(save(&mut s, repeater.clone()).unwrap());
    assert_eq!((kept[0].id, kept[0].name.as_str()), (1, "Club"));

    let simplex = SavedFrequency {
        name: "Calling".into(),
        rx_hz: 146_520_000,
        tx_hz: Some(146_520_000),
        tone: "off".into(),
        ..repeater.clone()
    };
    let kept = list(save(&mut s, simplex).unwrap());
    assert_eq!((kept.len(), kept[0].tx_hz), (2, None), "sorted by frequency; same transmit is simplex");

    let edited = SavedFrequency { id: 1, name: "Club 2".into(), ..repeater.clone() };
    assert_eq!(list(save(&mut s, edited).unwrap())[1].name, "Club 2");

    for bad in [
        SavedFrequency { name: String::new(), ..repeater.clone() },
        SavedFrequency { tx_hz: Some(446_000_000), ..repeater.clone() },
        SavedFrequency { mode: "usb".into(), ..repeater.clone() },
        SavedFrequency { tone: "loud".into(), ..repeater.clone() },
        SavedFrequency { id: 99, ..repeater.clone() },
    ] {
        assert!(save(&mut s, bad.clone()).is_err(), "{bad:?}");
    }
    assert!(s.handle(Command::RecallFrequency { id: 1 }).unwrap_err().message.contains("Connect"));

    // They are still there after a restart.
    drop(s);
    let mut s = open();
    assert_eq!(list(s.handle(Command::ListFrequencies).unwrap()).len(), 2);
    assert_eq!(list(s.handle(Command::DeleteFrequency { id: 1 }).unwrap()).len(), 1);
    std::fs::remove_dir_all(dir).ok();
}
