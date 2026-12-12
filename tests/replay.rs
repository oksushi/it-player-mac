use std::process::Command;

#[test]
fn replay_demo_mute_and_resume() {
    let result = Command::new(env!("CARGO_BIN_EXE_it-player-mac"))
        .args(["--check", concat!(env!("OUT_DIR"), "/DEMO.IT")])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("Low Orbit") && output.contains("tempo 120"));
}
