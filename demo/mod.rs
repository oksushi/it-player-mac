// Generate "Low Orbit" entirely from note data and a synthesized pluck.
// The IT file exists only in Cargo's output directory.
use std::f64::consts::TAU;

pub fn module() -> Vec<u8> {
    let mut pattern = Vec::new();
    let melody = [
        63, 70, 74, 65, 67, 62, 70, 74, 72, 67, 62, 70, 65, 69, 60, 62,
    ];
    for row in 0..64 {
        if row % 4 == 0 {
            // Channel mask 7 emits a note, sample number and volume.
            pattern.extend([0x81, 7, melody[row / 4], 1, 42]);
        }
        if row % 8 == 0 {
            pattern.extend([0x82, 7, [39, 39, 43, 46, 36, 43, 41, 38][row / 8], 1, 50]);
        }
        if row % 4 == 2 {
            pattern.extend([0x83, 7, melody[row / 4] + 12, 1, 15]);
        }
        pattern.push(0);
    }

    // A 192-byte header, two orders, two pointers and an empty history.
    const SAMPLE: usize = 204;
    const PATTERN: usize = SAMPLE + 80;
    const FRAMES: usize = 8192;
    let mut data = vec![0u8; PATTERN + 8];
    data[..13].copy_from_slice(b"IMPMLow Orbit");
    data[32..48].copy_from_slice(&[2, 0, 0, 0, 1, 0, 1, 0, 0x14, 2, 0x14, 2, 9, 0, 0, 0]);
    data[48..53].copy_from_slice(&[128, 64, 6, 120, 128]);
    data[64..128].fill(32);
    data[64..67].copy_from_slice(&[22, 32, 44]);
    data[128..192].fill(64);
    data[193] = 255;
    data[194..198].copy_from_slice(&(SAMPLE as u32).to_le_bytes());
    data[198..202].copy_from_slice(&(PATTERN as u32).to_le_bytes());

    let sample = &mut data[SAMPLE..PATTERN];
    sample[..4].copy_from_slice(b"IMPS");
    sample[17..20].copy_from_slice(&[64, 1, 64]);
    sample[20..25].copy_from_slice(b"Pluck");
    sample[46] = 1; // signed 8-bit PCM
    sample[48..52].copy_from_slice(&(FRAMES as u32).to_le_bytes());
    sample[60..64].copy_from_slice(&8363u32.to_le_bytes());
    let pcm = PATTERN + 8 + pattern.len();
    sample[72..76].copy_from_slice(&(pcm as u32).to_le_bytes());
    data[PATTERN..PATTERN + 2].copy_from_slice(&(pattern.len() as u16).to_le_bytes());
    data[PATTERN + 2] = 64;
    data.extend(pattern);
    for frame in 0..FRAMES {
        let time = frame as f64 / 8363.0;
        let phase = TAU * 261.626 * time;
        let wave = phase.sin() + 0.3 * (phase * 2.0).sin() + 0.1 * (phase * 3.0).sin();
        let envelope = (time * 200.0).min(1.0) * (-6.0 * time).exp();
        data.push((88.0 * wave * envelope) as i8 as u8);
    }
    data
}
