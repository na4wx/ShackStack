//! MOD-03: hostile and broken plugins are contained.

use shackstack_domain::protocol::*;
use shackstack_engine::{Registry, Station};
use shackstack_plugins::{discover, PluginProvider};
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shackstack-plugin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn plugin(root: &Path, name: &str, wat: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let json = format!(
        r#"{{"id":"test.plugin.{name}","name":"{name}","version":"1.0.0","host_api":"^0.1",
            "license":"CC0-1.0","description":"t","entry":"m.wat"}}"#
    );
    std::fs::write(dir.join("plugin.json"), json).unwrap();
    std::fs::write(dir.join("m.wat"), wat).unwrap();
    dir
}

fn with_body(body: &str) -> String {
    format!(
        r#"(module (memory (export "memory") 1)
            (func (export "shackstack_output") (result i32) (i32.const 0))
            (func (export "shackstack_input") (result i32) (i32.const 64))
            (func (export "shackstack_capacity") (result i32) (i32.const 256))
            (func (export "shackstack_process") (param i32 i32) (result i32) {body}))"#
    )
}

#[test]
fn sample_works_and_bad_plugins_are_stopped_without_stopping_receive() {
    let root = temp("run");
    plugin(&root, "hang", &with_body("(loop $l (br $l)) (i32.const 0)"));
    plugin(&root, "trap", &with_body("(unreachable)"));
    plugin(&root, "hog", &with_body("(drop (memory.grow (i32.const 1000))) (i32.store (i32.const 9000000) (i32.const 1)) (i32.const 0)"));
    let (mut found, errors) = discover(&root);
    assert!(errors.is_empty(), "{errors:?}");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/sample-peak");
    found.push(PluginProvider::load(&sample).unwrap());

    let providers =
        found.into_iter().map(|p| Box::new(p) as Box<dyn shackstack_domain::module::ModeProvider>).collect();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut s = Station::new(Registry::new(providers).unwrap(), root.join("data"), fixtures).unwrap();
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();

    for id in ["test.plugin.hang", "test.plugin.trap", "test.plugin.hog"] {
        s.handle(Command::SelectModule { id: id.into() }).unwrap();
        s.handle(Command::Play).unwrap();
        let before = s.snapshot(0).position_s;
        s.tick(0.1);
        let snap = s.snapshot(0);
        let status = snap.modules.iter().find(|m| m.manifest.id == id).unwrap();
        assert!(!status.enabled && status.fault.is_some(), "{id}");
        s.tick(0.1);
        assert!(s.snapshot(0).position_s > before + 0.1, "receive stopped after {id}");
    }

    s.handle(Command::SelectModule { id: "example.plugin.peak".into() }).unwrap();
    s.handle(Command::Seek { seconds: 0.0 }).unwrap();
    s.handle(Command::Play).unwrap();
    for _ in 0..40 {
        s.tick(0.05);
    }
    let text: Vec<_> = s.snapshot(0).events;
    assert_eq!(text.len(), 1, "one rising edge");
}

#[test]
fn imports_and_path_escapes_are_refused() {
    let root = temp("load");
    let importing =
        plugin(&root, "imp", r#"(module (import "env" "open" (func)) (memory (export "memory") 1))"#);
    assert!(PluginProvider::load(&importing).err().unwrap().contains("import"));
    let escaping = plugin(&root, "esc", "(module)");
    let text = std::fs::read_to_string(escaping.join("plugin.json")).unwrap().replace("m.wat", "../x.wasm");
    std::fs::write(escaping.join("plugin.json"), text).unwrap();
    assert!(PluginProvider::load(&escaping).err().unwrap().contains("file name"));
    assert_eq!(discover(&root).1.len(), 2);
}
