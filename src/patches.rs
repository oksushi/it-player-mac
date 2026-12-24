// Ready-made patches for each of the synthesizer's engines, and ways to come
// up with new ones.
use crate::song::{put_name, put16};
use crate::synth::{FM, MOOG, ORGAN, Patch, STRING, at};

/// Attack and decay in milliseconds, then sustain
type Shape = (u16, u16, u8);
/// (wave, octave, semitones, cents, level), then the filter's cutoff,
/// emphasis, contour amount and keyboard tracking.
struct Moog {
    name: &'static str,
    osc: [(u8, u8, i8, i8, u8); 3],
    noise: u8,
    filter: [u8; 4],
    contour: Shape,
    loudness: Shape,
    release: bool,
    sweep: i8,
}
const OFF: (u8, u8, i8, i8, u8) = (2, 2, 0, 0, 0);
/// Pair `a` is (carrier, modulator, depth, contour). `b` is (level, carrier,
/// cents, modulator, depth, contour). Pitches are places in `voices::RATIOS`.
struct Fm {
    name: &'static str,
    feedback: u8,
    a: (u8, u8, u8, Shape),
    b: (u8, u8, i8, u8, u8, Shape),
    loudness: Shape,
    release: bool,
    sweep: i8,
}
struct Pluck {
    name: &'static str,
    /// Position, hardness and brightness
    set: [u8; 3],
    ring: u16,
    second: (u8, i8),
    body: u8,
    drive: u8,
    release: bool,
}
struct Bars {
    name: &'static str,
    bars: [u8; 9],
    percussion: (u8, u16),
    click: u8,
    chorus: u8,
    drive: u8,
}
const MOOGS: &[Moog] = &[
    Moog {
        name: "Three Saw Bass",
        osc: [(2, 1, 0, 0, 90), (2, 1, 0, 7, 80), (3, 0, 0, -5, 70)],
        noise: 0,
        filter: [28, 35, 65, 1],
        contour: (2, 450, 15),
        loudness: (2, 900, 75),
        release: false,
        sweep: 0,
    },
    Moog {
        name: "Rubber Bass",
        osc: [(3, 1, 0, 0, 100), (0, 0, 0, 0, 70), OFF],
        noise: 0,
        filter: [22, 72, 75, 1],
        contour: (2, 260, 0),
        loudness: (2, 500, 60),
        release: false,
        sweep: 0,
    },
    Moog {
        name: "Singing Lead",
        osc: [(2, 2, 0, 0, 90), (2, 2, 0, 8, 80), (4, 1, 0, -6, 45)],
        noise: 0,
        filter: [58, 40, 35, 2],
        contour: (30, 700, 55),
        loudness: (8, 600, 85),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Fifths Lead",
        osc: [(3, 2, 0, 0, 90), (3, 2, 7, 0, 75), (3, 1, 0, 0, 40)],
        noise: 0,
        filter: [50, 55, 45, 2],
        contour: (5, 500, 40),
        loudness: (3, 500, 80),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Soft Brass",
        osc: [(2, 2, 0, 0, 80), (2, 2, 0, 5, 80), (2, 1, 0, -6, 50)],
        noise: 0,
        filter: [35, 15, 65, 2],
        contour: (90, 700, 50),
        loudness: (45, 600, 85),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Whistle",
        osc: [(0, 3, 0, 0, 12), OFF, OFF],
        noise: 5,
        filter: [47, 100, 0, 3],
        contour: (5, 100, 0),
        loudness: (40, 400, 90),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Kick",
        osc: [(0, 0, 0, 0, 100), OFF, OFF],
        noise: 3,
        filter: [35, 30, 60, 0],
        contour: (1, 90, 0),
        loudness: (1, 450, 0),
        release: true,
        sweep: 36,
    },
    Moog {
        name: "Noise Snare",
        osc: [(0, 1, 0, 0, 80), OFF, OFF],
        noise: 90,
        filter: [70, 25, 45, 0],
        contour: (1, 120, 0),
        loudness: (1, 260, 0),
        release: true,
        sweep: 12,
    },
    Moog {
        name: "Sub Bass",
        osc: [(0, 1, 0, 0, 100), (3, 1, 0, 0, 12), OFF],
        noise: 0,
        filter: [30, 10, 30, 1],
        contour: (2, 300, 20),
        loudness: (3, 600, 85),
        release: false,
        sweep: 0,
    },
    Moog {
        name: "Acid Line",
        osc: [(2, 1, 0, 0, 100), OFF, OFF],
        noise: 0,
        filter: [24, 88, 72, 1],
        contour: (2, 220, 0),
        loudness: (2, 700, 60),
        release: false,
        sweep: 0,
    },
    Moog {
        name: "Hoover",
        osc: [(2, 1, 0, -14, 90), (5, 2, 0, 14, 90), (2, 0, 0, 0, 80)],
        noise: 0,
        filter: [62, 20, 25, 2],
        contour: (40, 600, 60),
        loudness: (12, 800, 90),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Warm Pad",
        osc: [(2, 2, 0, -6, 80), (2, 2, 0, 7, 80), (3, 1, 0, 0, 45)],
        noise: 3,
        filter: [36, 12, 30, 2],
        contour: (700, 1500, 60),
        loudness: (450, 1500, 90),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Hollow Reed",
        osc: [(3, 2, 0, 0, 100), (0, 2, 12, 0, 20), OFF],
        noise: 2,
        filter: [50, 22, 20, 3],
        contour: (25, 400, 60),
        loudness: (30, 400, 90),
        release: false,
        sweep: 0,
    },
    Moog {
        name: "Pulse Pluck",
        osc: [(5, 2, 0, 0, 90), (4, 2, 0, 6, 70), OFF],
        noise: 0,
        filter: [34, 45, 70, 2],
        contour: (1, 180, 0),
        loudness: (1, 600, 0),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Octave Stab",
        osc: [(2, 2, 0, 0, 90), (2, 3, 0, 5, 60), (2, 1, 0, -5, 80)],
        noise: 0,
        filter: [38, 30, 60, 2],
        contour: (2, 240, 10),
        loudness: (2, 420, 0),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Low Tom",
        osc: [(0, 1, 0, 0, 100), (0, 1, 7, 0, 30), OFF],
        noise: 8,
        filter: [45, 30, 40, 0],
        contour: (1, 160, 0),
        loudness: (1, 600, 0),
        release: true,
        sweep: 14,
    },
    Moog {
        name: "Closed Hat",
        osc: [OFF, OFF, OFF],
        noise: 100,
        filter: [92, 55, 20, 0],
        contour: (1, 30, 0),
        loudness: (1, 70, 0),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Open Hat",
        osc: [OFF, OFF, OFF],
        noise: 100,
        filter: [92, 55, 20, 0],
        contour: (1, 300, 0),
        loudness: (1, 600, 0),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Wind",
        osc: [OFF, OFF, OFF],
        noise: 100,
        filter: [48, 78, 18, 2],
        contour: (900, 2500, 30),
        loudness: (600, 1500, 85),
        release: true,
        sweep: 0,
    },
    Moog {
        name: "Laser",
        osc: [(2, 3, 0, 0, 100), OFF, OFF],
        noise: 0,
        filter: [60, 60, 50, 2],
        contour: (1, 260, 0),
        loudness: (1, 420, 0),
        release: true,
        sweep: 36,
    },
];
const FMS: &[Fm] = &[
    Fm {
        name: "Electric Piano",
        feedback: 0,
        a: (1, 1, 34, (1, 1100, 12)),
        b: (55, 1, 4, 15, 26, (1, 200, 0)),
        loudness: (1, 2600, 0),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Glass Bells",
        feedback: 0,
        a: (1, 5, 48, (1, 2400, 0)),
        b: (50, 6, 5, 2, 34, (1, 1200, 0)),
        loudness: (1, 3000, 0),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Tubular Bells",
        feedback: 0,
        a: (1, 2, 60, (1, 2600, 0)),
        b: (80, 3, -4, 5, 42, (1, 1600, 0)),
        loudness: (1, 3000, 0),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Solid FM Bass",
        feedback: 35,
        a: (1, 1, 56, (1, 260, 18)),
        b: (70, 0, 0, 1, 38, (1, 500, 15)),
        loudness: (1, 900, 60),
        release: false,
        sweep: 0,
    },
    Fm {
        name: "Wooden Bass",
        feedback: 10,
        a: (1, 4, 36, (1, 90, 0)),
        b: (80, 0, 0, 0, 45, (1, 400, 10)),
        loudness: (1, 1200, 0),
        release: false,
        sweep: 0,
    },
    Fm {
        name: "FM Brass",
        feedback: 45,
        a: (1, 1, 50, (70, 500, 65)),
        b: (90, 1, 7, 1, 44, (95, 600, 60)),
        loudness: (35, 500, 88),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Marimba",
        feedback: 0,
        a: (1, 6, 30, (1, 70, 0)),
        b: (25, 6, 0, 12, 35, (1, 40, 0)),
        loudness: (1, 380, 0),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Clavinet",
        feedback: 40,
        a: (1, 4, 52, (1, 500, 20)),
        b: (60, 1, 3, 7, 38, (1, 260, 5)),
        loudness: (1, 900, 0),
        release: false,
        sweep: 0,
    },
    Fm {
        name: "Reed Organ",
        feedback: 15,
        a: (1, 3, 34, (20, 300, 80)),
        b: (60, 3, 5, 3, 24, (20, 300, 80)),
        loudness: (25, 300, 95),
        release: false,
        sweep: 0,
    },
    Fm {
        name: "Icy Pad",
        feedback: 10,
        a: (1, 3, 30, (900, 2500, 60)),
        b: (70, 3, 9, 9, 22, (1200, 2500, 45)),
        loudness: (500, 1500, 90),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "Metal Clang",
        feedback: 60,
        a: (2, 5, 74, (1, 700, 0)),
        b: (90, 1, 20, 2, 70, (1, 900, 0)),
        loudness: (1, 1400, 0),
        release: true,
        sweep: 0,
    },
    Fm {
        name: "FM Kick",
        feedback: 0,
        a: (0, 0, 30, (1, 70, 0)),
        b: (0, 1, 0, 1, 0, (1, 10, 0)),
        loudness: (1, 420, 0),
        release: true,
        sweep: 40,
    },
];
const PLUCKS: &[Pluck] = &[
    Pluck {
        name: "Nylon Guitar",
        set: [28, 48, 62],
        ring: 2600,
        second: (0, 0),
        body: 55,
        drive: 0,
        release: true,
    },
    Pluck {
        name: "Steel Guitar",
        set: [16, 74, 84],
        ring: 3600,
        second: (0, 0),
        body: 40,
        drive: 0,
        release: true,
    },
    Pluck {
        name: "Twelve String",
        set: [14, 78, 86],
        ring: 3600,
        second: (80, 6),
        body: 40,
        drive: 0,
        release: true,
    },
    Pluck {
        name: "Harp",
        set: [42, 46, 80],
        ring: 4200,
        second: (0, 0),
        body: 25,
        drive: 0,
        release: true,
    },
    Pluck {
        name: "Picked Bass",
        set: [12, 60, 66],
        ring: 3200,
        second: (0, 0),
        body: 15,
        drive: 18,
        release: false,
    },
    Pluck {
        name: "Muted Pick",
        set: [10, 55, 36],
        ring: 500,
        second: (0, 0),
        body: 30,
        drive: 0,
        release: false,
    },
    Pluck {
        name: "Koto",
        set: [8, 88, 78],
        ring: 2200,
        second: (25, -7),
        body: 50,
        drive: 0,
        release: true,
    },
    Pluck {
        name: "Overdriven String",
        set: [20, 72, 84],
        ring: 5000,
        second: (45, 4),
        body: 0,
        drive: 78,
        release: false,
    },
];
const ORGANS: &[Bars] = &[
    Bars {
        name: "Jazz Organ",
        bars: [8, 8, 8, 0, 0, 0, 0, 0, 0],
        percussion: (2, 250),
        click: 45,
        chorus: 4,
        drive: 12,
    },
    Bars {
        name: "Gospel Organ",
        bars: [8, 8, 8, 8, 8, 8, 8, 8, 8],
        percussion: (0, 250),
        click: 30,
        chorus: 6,
        drive: 30,
    },
    Bars {
        name: "Soft Flutes",
        bars: [0, 0, 8, 4, 0, 2, 0, 0, 0],
        percussion: (0, 250),
        click: 10,
        chorus: 3,
        drive: 0,
    },
    Bars {
        name: "Rock Organ",
        bars: [8, 8, 8, 6, 0, 0, 0, 0, 4],
        percussion: (2, 300),
        click: 55,
        chorus: 5,
        drive: 72,
    },
    Bars {
        name: "Cathedral",
        bars: [8, 3, 8, 7, 5, 6, 3, 4, 6],
        percussion: (0, 250),
        click: 0,
        chorus: 9,
        drive: 0,
    },
    Bars {
        name: "Whistling Bars",
        bars: [8, 0, 0, 0, 0, 0, 0, 0, 8],
        percussion: (1, 180),
        click: 25,
        chorus: 5,
        drive: 5,
    },
];

fn shape(b: &mut Patch, at: usize, c: Shape) {
    put16(b, at, c.0 as usize);
    put16(b, at + 2, c.1 as usize);
    b[at + 4] = c.2;
}
impl Moog {
    fn put(&self, b: &mut Patch) {
        put_name(&mut b[..26], self.name);
        for (at, o) in at::OSC.into_iter().zip(self.osc) {
            b[at..at + 5].copy_from_slice(&[o.0, o.1, o.2 as u8, o.3 as u8, o.4]);
        }
        b[at::NOISE] = self.noise;
        b[at::CUTOFF..at::CUTOFF + 4].copy_from_slice(&self.filter);
        shape(b, at::FILTER, self.contour);
        shape(b, at::LOUDNESS, self.loudness);
        b[at::RELEASE] = self.release as u8;
        b[at::SWEEP] = self.sweep as u8;
        b[at::ENGINE] = MOOG;
    }
}
impl Fm {
    fn put(&self, b: &mut Patch) {
        put_name(&mut b[..26], self.name);
        let (carrier, modulator, depth, contour) = self.a;
        b[at::PAIR_A..at::PAIR_A + 3].copy_from_slice(&[carrier, modulator, depth]);
        shape(b, at::PAIR_A + 3, contour);
        let (level, carrier, cents, modulator, depth, contour) = self.b;
        b[at::PAIR_B..at::PAIR_B + 5].copy_from_slice(&[
            level,
            carrier,
            cents as u8,
            modulator,
            depth,
        ]);
        shape(b, at::PAIR_B + 5, contour);
        b[at::FEEDBACK] = self.feedback;
        shape(b, at::LOUDNESS, self.loudness);
        b[at::RELEASE] = self.release as u8;
        b[at::SWEEP] = self.sweep as u8;
        b[at::ENGINE] = FM;
    }
}
impl Pluck {
    fn put(&self, b: &mut Patch) {
        put_name(&mut b[..26], self.name);
        b[at::PLUCK..at::PLUCK + 3].copy_from_slice(&self.set);
        put16(b, at::RING, self.ring as usize);
        b[at::SECOND] = self.second.0;
        b[at::SECOND + 1] = self.second.1 as u8;
        b[at::BODY] = self.body;
        b[at::STRING_DRIVE] = self.drive;
        b[at::RELEASE] = self.release as u8;
        b[at::ENGINE] = STRING;
    }
}
impl Bars {
    fn put(&self, b: &mut Patch) {
        put_name(&mut b[..26], self.name);
        b[at::BARS..at::BARS + 9].copy_from_slice(&self.bars);
        b[at::PERCUSSION] = self.percussion.0;
        put16(b, at::PERCUSSION + 1, self.percussion.1 as usize);
        b[at::CLICK] = self.click;
        b[at::CHORUS] = self.chorus;
        b[at::ORGAN_DRIVE] = self.drive;
        shape(b, at::LOUDNESS, (4, 100, 100));
        b[at::RELEASE] = 0;
        b[at::ENGINE] = ORGAN;
    }
}

pub fn presets() -> usize {
    MOOGS.len() + FMS.len() + PLUCKS.len() + ORGANS.len()
}
pub fn preset(i: usize) -> Patch {
    let mut b = [0; 112];
    // The other engines start from their first preset, so that turning to one
    // of them by its setting makes a sound.
    ORGANS[0].put(&mut b);
    PLUCKS[0].put(&mut b);
    FMS[0].put(&mut b);
    MOOGS[0].put(&mut b);
    let mut i = i;
    if i < MOOGS.len() {
        MOOGS[i].put(&mut b);
        return b;
    }
    i -= MOOGS.len();
    if i < FMS.len() {
        FMS[i].put(&mut b);
        return b;
    }
    i -= FMS.len();
    match PLUCKS.get(i) {
        Some(p) => p.put(&mut b),
        None => ORGANS[i - PLUCKS.len()].put(&mut b),
    }
    b
}

/// Numbers that are the same for the same seed
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn chance(&mut self, p: f64) -> bool {
        self.next() < p
    }
    /// Both ends included
    fn range(&mut self, a: i64, b: i64) -> i64 {
        a + (self.next() * (b - a + 1) as f64) as i64
    }
    fn byte(&mut self, a: i64, b: i64) -> u8 {
        self.range(a, b) as u8
    }
    /// A time, with short ones as likely as long ones
    fn time(&mut self, a: f64, b: f64) -> u16 {
        (a * (b / a).powf(self.next())).round() as u16
    }
    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.range(0, all.len() as i64 - 1) as usize]
    }
}
/// A new sound for this engine. The ranges keep it in tune and audible.
pub fn random(from: &Patch, seed: u64) -> Patch {
    let d = &mut Dice(seed);
    let mut b = *from;
    b[at::RELEASE] = d.chance(0.6) as u8;
    b[at::SWEEP] = 0;
    // Struck, or held with a slow or quick start
    let struck = d.chance(0.35);
    let slow = !struck && d.chance(0.25);
    let start = if slow {
        d.time(100., 900.)
    } else {
        d.time(1., 40.)
    };
    let sustain = if struck { 0 } else { d.byte(45, 100) };
    shape(&mut b, at::LOUDNESS, (start, d.time(250., 2500.), sustain));
    match b[at::ENGINE] {
        FM => {
            // Mostly simple ratios. The rest ring like bells.
            const PLAIN: [u8; 6] = [1, 1, 3, 3, 4, 6];
            const ODD: [u8; 8] = [2, 5, 5, 7, 9, 11, 13, 15];
            let ringing = d.chance(0.3);
            for (pair, base) in [(0, at::PAIR_A), (1, at::PAIR_B + 1)] {
                let modulator = if ringing || (pair == 1 && d.chance(0.4)) {
                    d.pick(&ODD)
                } else {
                    d.pick(&PLAIN)
                };
                let carrier = if pair == 0 {
                    1
                } else {
                    d.pick(&[0, 1, 1, 3, 6])
                };
                b[base] = carrier;
                let next = if pair == 0 {
                    base + 1
                } else {
                    b[base + 1] = d.byte(-9, 9);
                    base + 2
                };
                b[next] = modulator;
                b[next + 1] = d.byte(15, 65);
                let sustain = if struck { 0 } else { d.byte(0, 70) };
                shape(&mut b, next + 2, (start, d.time(60., 2500.), sustain));
            }
            b[at::PAIR_B] = if d.chance(0.2) { 0 } else { d.byte(30, 100) };
            b[at::FEEDBACK] = if d.chance(0.5) { 0 } else { d.byte(5, 60) };
        }
        STRING => {
            b[at::PLUCK] = d.byte(5, 50);
            b[at::HARD] = d.byte(35, 100);
            b[at::BRIGHT] = d.byte(30, 95);
            put16(&mut b, at::RING, d.time(400., 5500.) as usize);
            b[at::SECOND] = if d.chance(0.6) { 0 } else { d.byte(25, 90) };
            b[at::SECOND + 1] = d.byte(-9, 9);
            b[at::BODY] = d.byte(0, 80);
            b[at::STRING_DRIVE] = if d.chance(0.7) { 0 } else { d.byte(15, 90) };
        }
        ORGAN => {
            shape(&mut b, at::LOUDNESS, (start, 100, 100));
            for bar in &mut b[at::BARS..at::BARS + 9] {
                *bar = if d.chance(0.45) { 0 } else { d.byte(2, 8) }
            }
            // Something has to be at the pitch that is played.
            b[at::BARS + 2] = d.byte(5, 8);
            b[at::PERCUSSION] = d.pick(&[0, 0, 1, 2]);
            put16(&mut b, at::PERCUSSION + 1, d.time(120., 800.) as usize);
            b[at::CLICK] = d.byte(0, 60);
            b[at::CHORUS] = d.byte(0, 10);
            b[at::ORGAN_DRIVE] = if d.chance(0.5) { 0 } else { d.byte(10, 80) };
        }
        _ => {
            let octave = d.byte(1, 2);
            let detune = d.byte(3, 14);
            for (i, at) in at::OSC.into_iter().enumerate() {
                let level = match i {
                    0 => 100,
                    _ if d.chance(0.3) => 0,
                    _ => d.byte(40, 100),
                };
                let apart = if i == 0 {
                    0
                } else {
                    d.pick(&[0, 0, 0, 0, 7, -5, 12])
                };
                let cents = [0, detune, detune.wrapping_neg()][i];
                let octave = if i == 0 {
                    octave
                } else {
                    octave - 1 + d.byte(0, 2)
                };
                let set = [d.byte(0, 5), octave, apart as i8 as u8, cents, level];
                b[at..at + 5].copy_from_slice(&set);
            }
            b[at::NOISE] = if d.chance(0.75) { 0 } else { d.byte(2, 35) };
            b[at::CUTOFF] = d.byte(28, 72);
            b[at::EMPHASIS] = (d.next().powf(1.4) * 85.) as u8;
            b[at::AMOUNT] = d.byte(10, 75);
            b[at::TRACK] = d.byte(1, 3);
            let sustain = if struck { 0 } else { d.byte(5, 70) };
            shape(&mut b, at::FILTER, (start, d.time(80., 2000.), sustain));
        }
    }
    put_name(&mut b[..26], &format!("Random {:04X}", seed & 0xFFFF));
    b
}
/// The same sound with some of its settings moved a little.
pub fn vary(from: &Patch, seed: u64) -> Patch {
    use crate::fields::Kind;
    let d = &mut Dice(seed);
    let mut b = *from;
    // Only what shapes the sound, so it stays in tune.
    let fields: Vec<_> = crate::fields::synth(from)
        .iter()
        .filter(|f| matches!(f.kind, Kind::Num(..)))
        .filter(|f| f.get(from) != 0)
        .collect();
    let sure = d.range(0, fields.len() as i64 - 1) as usize;
    for (i, f) in fields.iter().enumerate() {
        if i != sure && !d.chance(0.45) {
            continue;
        }
        let v = f.get(&b);
        let by = if f.size == 2 {
            // Times change by a ratio.
            (v as f64 * (2f64.powf(d.next() * 1.6 - 0.8) - 1.)) as i64
        } else {
            let reach = (f.range().1 / 8).max(1);
            d.range(-reach, reach)
        };
        let by = if by == 0 {
            if v > f.range().0 { -1 } else { 1 }
        } else {
            by
        };
        // Nothing falls silent, or starts to ring for ever.
        f.set(&mut b, (v + by).max(1));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{name, render};

    #[test]
    fn presets_have_their_own_names_and_fit_their_settings() {
        let mut names = std::collections::HashSet::new();
        for i in 0..presets() {
            let p = preset(i);
            assert!(names.insert(name(&p)), "{} is there twice", name(&p));
            // The sample for an octave adds its note to the name.
            assert!(name(&p).len() <= 21, "{}", name(&p));
            for f in &crate::fields::synth(&p)[1..] {
                let (low, high) = f.range();
                assert!(
                    (low..=high).contains(&f.get(&p)),
                    "{}: {}",
                    name(&p),
                    f.label
                );
            }
        }
    }
    #[test]
    fn random_sounds_are_audible_and_stay_in_range() {
        let start = [0, MOOGS.len(), MOOGS.len() + FMS.len(), presets() - 1];
        std::thread::scope(|s| {
            for i in start {
                s.spawn(move || {
                    let from = preset(i);
                    for seed in 0..200 {
                        let p = random(&from, seed);
                        let q = vary(&p, seed);
                        assert!(p == random(&from, seed) && p != from);
                        assert_ne!(p[26..], q[26..], "seed {seed}");
                        for p in [p, q] {
                            assert_eq!(p[at::ENGINE], from[at::ENGINE]);
                            for f in &crate::fields::synth(&p)[1..] {
                                let (low, high) = f.range();
                                assert!((low..=high).contains(&f.get(&p)), "{}", f.label);
                            }
                        }
                        if seed < 3 {
                            let (v, _) = render(&p, 60);
                            let sum: f64 = v.iter().map(|&x| (x as f64).powi(2)).sum();
                            // More than a click at the start
                            assert!((sum / v.len() as f64).sqrt() > 300., "{i} {seed}");
                        }
                    }
                });
            }
        });
    }
}
