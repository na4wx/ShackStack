//! Against a running `shackstack-stationd`. Ignored by default:
//! `SHACKSTACK_TEST_STATION=127.0.0.1:14747 SHACKSTACK_TEST_TOKEN=... cargo test -p shackstack-remote --test live -- --ignored`

use shackstack_domain::protocol::{Command, Reply};
use shackstack_remote::Remote;

fn station() -> (String, String) {
    let get = |name| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    (get("SHACKSTACK_TEST_STATION"), get("SHACKSTACK_TEST_TOKEN"))
}

#[test]
#[ignore = "needs a running station service"]
fn the_client_works_against_the_real_service() {
    let (address, token) = station();
    let remote = Remote::new(&address, &token).unwrap();
    remote.verify().unwrap();

    let Reply::Snapshot(snapshot) = remote.command(&Command::Snapshot { after: 0, modules_rev: 0 }).unwrap()
    else {
        panic!("not a snapshot");
    };
    assert!(snapshot.modules.len() > 100, "{} modules", snapshot.modules.len());

    // A change goes through, and the service checks the request id: a second client call is not a replay.
    let id = snapshot
        .modules
        .iter()
        .find(|m| m.manifest.id == "shackstack.mode.psk31")
        .unwrap()
        .manifest
        .id
        .clone();
    remote.command(&Command::SelectModule { id: id.clone() }).unwrap();
    remote.command(&Command::SelectModule { id }).unwrap();

    let frame = remote.spectrum(0).unwrap();
    assert!(frame.len() >= 16, "waterfall frame of {} bytes", frame.len());

    // Without the right token the service refuses, and says so.
    let wrong = Remote::new(&address, "not-the-token").unwrap();
    assert_eq!(
        wrong.command(&Command::Snapshot { after: 0, modules_rev: 0 }).unwrap_err().code,
        "unauthorized"
    );
    assert!(wrong.verify().is_err());

    // A radio cannot be keyed through the service: it is receive only.
    let error = remote
        .command(&Command::ArmRadioTransmit { output_id: "x".into(), level: 0.1, minutes: 1 })
        .unwrap_err();
    println!("arming over the network: {} / {}", error.code, error.message);

    // Nothing listening at that address.
    assert_eq!(
        Remote::new("127.0.0.1:1", &token).unwrap().command(&Command::StopTx).unwrap_err().code,
        "unreachable"
    );
}
