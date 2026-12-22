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

#[test]
fn live_export_has_every_part() {
    let out = std::path::Path::new(env!("OUT_DIR")).join(format!("live-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    let demo = concat!(env!("OUT_DIR"), "/DEMO.IT");
    let export = || {
        let r = Command::new(env!("CARGO_BIN_EXE_it-player-mac"))
            .args(["--export-live", demo])
            .arg(&out)
            .output()
            .unwrap();
        assert!(r.status.success(), "{r:?}");
        std::path::PathBuf::from(String::from_utf8(r.stdout).unwrap().trim())
    };
    let first = export();
    assert!(first.ends_with("Low Orbit for Live"));
    let samples = |p: std::path::PathBuf| -> Vec<i32> {
        std::fs::read(p).unwrap()[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b) as i32)
            .collect()
    };
    let mix = samples(first.join("Full mix.wav"));
    let mut sum = vec![0; mix.len()];
    let mut stems = 0;
    for f in std::fs::read_dir(first.join("Stems")).unwrap() {
        let stem = samples(f.unwrap().path());
        assert_eq!(stem.len(), mix.len());
        sum.iter_mut().zip(stem).for_each(|(a, b)| *a += b);
        stems += 1;
    }
    assert_eq!(stems, 3);
    assert!(mix.iter().any(|v| v.abs() > 1000));
    assert!(mix.iter().zip(&sum).all(|(a, b)| (a - b).abs() <= 8));
    let midi = std::fs::read(first.join("Notes.mid")).unwrap();
    assert!(midi.starts_with(b"MThd"));
    assert_eq!(std::fs::read_dir(first.join("Samples")).unwrap().count(), 1);
    // A second export never touches the first.
    assert!(export().ends_with("Low Orbit for Live 2"));
    std::fs::remove_dir_all(out).unwrap();
}
