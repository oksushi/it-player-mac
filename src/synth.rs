// A one-voice synthesizer. It renders to ordinary samples, one per octave, so
// the song plays anywhere an .IT does. The Minimoog Model D is here, with what
// it shares with the other engines in `voices`. `patches` has the presets.
//
// Component values come from the schematics in Moog's Model D service manual
// (serial numbers below 10175). Reference numbers such as R30 are theirs. The
// ladder follows the differential equations in D'Angelo and Välimäki,
// "Generalized Moog Ladder Filter", IEEE/ACM TASLP 22(12), 2014.
use crate::sample::{Pcm, Sample};
use crate::song::{Instrument, put_name, put16, put32};
use crate::voices;
use std::f64::consts::{LN_2, PI, TAU};

pub const RATE: usize = 44100;
/// The oscillators and filter run this many times faster.
pub const OVER: usize = 4;
/// One sample for each of these notes. Each covers the keys around it.
pub const ROOTS: [u8; 6] = [24, 36, 48, 60, 72, 84];

/// Settings as bytes, described by `fields::synth`. Every engine has its own
/// part, so changing the engine and back loses nothing.
pub type Patch = [u8; 112];
/// Where each part of a patch begins
pub mod at {
    /// Wave, octave, semitones, cents and level for each oscillator
    pub const OSC: [usize; 3] = [26, 31, 36];
    pub const NOISE: usize = 41;
    pub const CUTOFF: usize = 42;
    pub const EMPHASIS: usize = 43;
    pub const AMOUNT: usize = 44;
    pub const TRACK: usize = 45;
    /// Attack and decay in milliseconds, then sustain
    pub const FILTER: usize = 46;
    pub const LOUDNESS: usize = 51;
    pub const RELEASE: usize = 56;
    pub const SWEEP: usize = 57;
    /// The Gxx value for a note played while another is held, or 0
    pub const GLIDE: usize = 58;
    pub const ENGINE: usize = 59;
    /// Carrier, modulator, depth and the depth's contour
    pub const PAIR_A: usize = 60;
    /// Level, carrier, cents, modulator, depth and the depth's contour
    pub const PAIR_B: usize = 68;
    pub const FEEDBACK: usize = 78;
    pub const PLUCK: usize = 80;
    pub const HARD: usize = 81;
    pub const BRIGHT: usize = 82;
    pub const RING: usize = 83;
    /// Level and cents
    pub const SECOND: usize = 85;
    pub const BODY: usize = 87;
    pub const STRING_DRIVE: usize = 88;
    pub const BARS: usize = 90;
    /// Which harmonic, then its decay in milliseconds
    pub const PERCUSSION: usize = 99;
    pub const CLICK: usize = 102;
    pub const CHORUS: usize = 103;
    pub const ORGAN_DRIVE: usize = 104;
}
pub const MOOG: u8 = 0;
pub const FM: u8 = 1;
pub const STRING: u8 = 2;
pub const ORGAN: u8 = 3;

/// A contour generator: C5 or C2, 10 uF, charged towards +9.3 V through the
/// attack control until a comparator hands over to the decay control.
pub struct Contour {
    attack: f64,
    decay: f64,
    pub sustain: f64,
    /// How far towards 9.3 V the attack gets, so how straight its rise is
    turn: f64,
}
/// The decay is taken to be over after this many time constants.
const SETTLED: f64 = 7.;
/// Where the comparator's feedback divider reaches the 0.9 V that turns on
/// its germanium diode and transistor. R29 is 16.9k, the other leg R33 or R24.
fn turn(leg: f64) -> f64 {
    ((0.9 * (16.9 + leg) + 10. * leg) / 16.9) / 9.3
}
impl Contour {
    pub fn new(p: &Patch, at: usize, leg: f64) -> Self {
        Self {
            attack: word(p, at) / 1000.,
            // The setting is the time to come within 5%, or three constants.
            decay: word(p, at + 2) / 3000.,
            sustain: p[at + 4] as f64 / 100.,
            turn: turn(leg),
        }
    }
    pub fn at(&self, t: f64) -> f64 {
        if t < self.attack {
            return (1. - (1. - self.turn).powf(t / self.attack)) / self.turn;
        }
        let x = (t - self.attack) / self.decay;
        let rest = (-SETTLED).exp();
        let fall = ((-x).exp() - rest).max(0.) / (1. - rest);
        self.sustain + (1. - self.sustain) * fall
    }
    pub fn end(&self) -> f64 {
        self.attack
            + if self.sustain < 1. {
                self.decay * SETTLED
            } else {
                0.
            }
    }
}
fn word(p: &Patch, i: usize) -> f64 {
    crate::song::word(p, i) as f64
}

/// Peak voltages at the oscillator board. The sawtooth is 4 V behind R34/R33.
const TRIANGLE: f64 = 1.7;
const SAW: f64 = 4. * 4700. / (4300. + 4700.);
const RECTANGLE: f64 = 3.5 / 2.;
/// The fraction of a cycle for which Q11 conducts, about 48, 67 and 79%. The
/// waveform switch taps 0, -1.5 or -2.5 V from R32-R34. That and the 4 V
/// sawtooth meet at Q11 through 43k each, with 390k to -10 V, and Q11 turns on
/// when they pull it below -0.6 V.
fn width(tap: f64) -> f64 {
    let level = 43. * (10. / 390. - 0.6 * (2. / 43. + 1. / 390.));
    (4. - tap + level) / 8.
}
/// Smooths a step of the wave over the two steps around it.
fn blep(phase: f64, step: f64) -> f64 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        t * t + t + t + 1.
    } else {
        0.
    }
}
/// The third oscillator has a reversed sawtooth in place of the mixture.
fn wave(kind: u8, third: bool, phase: f64, step: f64) -> f64 {
    let saw = 1. - 2. * phase + blep(phase, step);
    let triangle = 2. * (1. - 2. * phase).abs() - 1.;
    match kind {
        0 => TRIANGLE * triangle,
        1 if third => -TRIANGLE * saw,
        // R30 47k from the sawtooth, R31 10k from the triangle
        1 => (10. * SAW * saw + 47. * TRIANGLE * triangle) / 57.,
        2 => SAW * saw,
        _ => {
            let w = width([0., -1.5, -2.5][(kind as usize - 3).min(2)]);
            let high = if phase < w { 1. } else { -1. };
            RECTANGLE * (high + blep(phase, step) - blep((phase - w).rem_euclid(1.), step))
        }
    }
}

/// Close to tanh, and never beyond 1.
pub fn bend(x: f64) -> f64 {
    let x = x.clamp(-3., 3.);
    x * (27. + x * x) / (27. + 9. * x * x)
}
/// 47k after 0.22 uF, C1 and C5 at the top of the ladder
const COUPLING: f64 = 1. / (TAU * 47e3 * 0.22e-6);
/// The mixer and R54 into 10 uF, C27
const INPUT: f64 = 1. / (TAU * 897. * 10e-6);
/// Each oscillator reaches the ladder through 33k and noise through 11k, into
/// about 427 ohms. The ladder works in units of twice the thermal voltage.
const OSC_GAIN: f64 = 427. / 33e3 / 0.052;
const NOISE_GAIN: f64 = 427. / 11e3 / 0.052;
/// The four 0.068 uF stages. The current through them sets the cutoff.
#[derive(Default)]
struct Ladder {
    stage: [f64; 4],
    input: f64,
    output: f64,
}
impl Ladder {
    fn step(&mut self, x: f64, hz: f64, feedback: f64, dt: f64) -> f64 {
        self.input += (x - self.input) * TAU * INPUT * dt;
        let x = x - self.input;
        let held = self.output;
        let w = TAU * hz * dt;
        let slope = |v: &[f64; 4]| {
            let first = x - feedback * (v[3] - held);
            let s = [first, v[0], v[1], v[2], v[3]].map(bend);
            std::array::from_fn(|i| (s[i] - s[i + 1]) * w)
        };
        // Fourth order Runge-Kutta keeps the feedback in tune.
        let v = self.stage;
        let add = |k: &[f64; 4], by: f64| std::array::from_fn(|i| v[i] + k[i] * by);
        let a = slope(&v);
        let b = slope(&add(&a, 0.5));
        let c = slope(&add(&b, 0.5));
        let d = slope(&add(&c, 1.));
        self.stage = std::array::from_fn(|i| v[i] + (a[i] + 2. * (b[i] + c[i]) + d[i]) / 6.);
        self.output += (self.stage[3] - self.output) * TAU * COUPLING * dt;
        self.stage[3] - self.output
    }
}

/// Go back to `RATE`, leaving room for keys above the root before they fold.
fn decimate(v: &[f32]) -> Vec<f64> {
    const HALF: isize = 48;
    let cut = 16000. / (RATE * OVER) as f64;
    let taps: Vec<f64> = (-HALF..=HALF)
        .map(|i| {
            let x = i as f64;
            let sinc = if i == 0 {
                2. * cut
            } else {
                (TAU * cut * x).sin() / (PI * x)
            };
            let t = PI * x / (HALF + 1) as f64;
            sinc * (0.42 + 0.5 * t.cos() + 0.08 * (2. * t).cos())
        })
        .collect();
    (0..v.len() / OVER)
        .map(|n| {
            let first = (n * OVER) as isize - HALF;
            taps.iter()
                .enumerate()
                .map(|(i, t)| {
                    let k = first + i as isize;
                    v.get(k as usize).map_or(0., |&x| x as f64 * t)
                })
                .sum()
        })
        .collect()
}

struct Osc {
    kind: u8,
    gain: f64,
    phase: f64,
}
fn cents(ratio: f64) -> f64 {
    1200. * ratio.log2()
}
/// A loop length and how many cycles of each oscillator to fit in it. The
/// shortest that is within a cent, or else the closest. Detuned oscillators
/// always stay apart, since a loop without their beating sounds dead.
fn fit(ratios: &[f64], hz: f64, least: f64) -> (usize, Vec<f64>) {
    let mut order: Vec<usize> = (0..ratios.len()).collect();
    order.sort_by(|&a, &b| ratios[a].total_cmp(&ratios[b]));
    let mut best = (f64::MAX, 0, vec![]);
    for n in (least * hz).ceil() as usize..=(4. * hz) as usize {
        let mut cycles: Vec<f64> = ratios.iter().map(|r| (n as f64 * r).round()).collect();
        if cycles.contains(&0.) {
            continue;
        }
        // From the lowest up, so that raising one cannot land it on another.
        for pair in order.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if cents(ratios[high] / ratios[low]) > 0.5 {
                cycles[high] = cycles[high].max(cycles[low] + 1.);
            } else {
                cycles[high] = cycles[high].max(cycles[low]);
            }
        }
        let off = cycles
            .iter()
            .zip(ratios)
            .map(|(c, r)| cents(c / (n as f64 * r)).abs())
            .fold(0., f64::max);
        if off < best.0 {
            best = (off, n, cycles);
        }
        if best.0 < 1. {
            break;
        }
    }
    let (_, n, cycles) = best;
    ((n as f64 * RATE as f64 / hz).round() as usize, cycles)
}

/// How many samples the end of a loop is faded into what came before it
const JOIN: usize = 2048;
/// How much sooner to end, up to `most`, for the last `join` samples to look
/// the most like those before `lead`
fn in_step(v: &[f64], lead: usize, join: usize, most: usize) -> usize {
    let before = &v[lead - join..lead];
    let like = |early: usize| {
        let end = &v[v.len() - early - join..v.len() - early];
        let (mut both, mut power) = (0., 1e-30);
        for (a, b) in before.iter().zip(end) {
            both += a * b;
            power += b * b;
        }
        both / f64::sqrt(power)
    };
    (0..=most)
        .map(|early| (early, like(early)))
        .fold((0, f64::MIN), |m, x| if x.1 > m.1 { x } else { m })
        .0
}

/// As loud as it goes with some room for the mixer
pub fn finish(v: &[f64]) -> Vec<i16> {
    let peak = v.iter().fold(1e-9, |m: f64, v| m.max(v.abs()));
    v.iter().map(|v| (v * 26000. / peak) as i16).collect()
}
/// Run a sound through the loudness contour and loop it if it is held. `ratios`
/// are the pitches in it and `rest` is when everything but the loudness has
/// settled. `run` gets the time, some noise and how far each pitch moves in a
/// step at `RATE`, and adds `OVER` values.
pub fn held(
    p: &Patch,
    hz: f64,
    ratios: &[f64],
    rest: f64,
    mut run: impl FnMut(usize, f64, &[f64], &mut Vec<f32>),
) -> (Vec<i16>, Option<usize>) {
    let loudness = Contour::new(p, at::LOUDNESS, 6.8);
    let held = loudness.sustain > 0.;
    let noisy = p[at::ENGINE] == MOOG && p[at::NOISE] > 0;
    // A held note loops once every contour has come to rest.
    let (lead, length, steps) = if held {
        let least = if noisy || ratios.is_empty() { 1. } else { 0.25 };
        let (length, cycles) = fit(ratios, hz, least);
        let steps: Vec<f64> = cycles.iter().map(|c| c / length as f64).collect();
        let rest = rest.max(loudness.end()) + 0.1;
        ((rest * RATE as f64) as usize, length, steps)
    } else {
        let steps = ratios.iter().map(|r| hz * r / RATE as f64).collect();
        ((loudness.end() * RATE as f64) as usize, 0, steps)
    };
    let mut seed = 0x2545_F491u32;
    // The loop ends on the same noise that led up to it, so that the two match
    // where they are joined. The first half is for the filter to settle.
    let again = (2 * JOIN).min(lead).min(length);
    let mut kept = seed;
    let mut fast = Vec::with_capacity((lead + length) * OVER);
    for i in 0..lead + length {
        if held && i == lead - again {
            kept = seed;
        }
        if held && i == lead + length - again {
            seed = kept;
        }
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        run(i, seed as f64 / 2f64.powi(31) - 1., &steps, &mut fast);
    }
    let mut out = decimate(&fast);
    for (i, v) in out.iter_mut().enumerate() {
        *v *= loudness.at(i as f64 / RATE as f64);
    }
    if held {
        // The oscillators and noise already meet. A filter singing by itself
        // is free to loop wherever its own wave does.
        let join = JOIN.min(length).min(lead);
        if ratios.is_empty() {
            let early = in_step(&out, lead, join, (RATE / 20).min(length - join));
            out.truncate(out.len() - early);
        }
        let length = out.len() - lead;
        for i in 0..join {
            let k = (i + 1) as f64 / join as f64;
            let (end, before) = (lead + length - join + i, lead - join + i);
            out[end] = out[end] * (1. - k) + out[before] * k;
        }
    }
    (finish(&out), held.then_some(lead))
}

/// The sound at one note, and where it loops if it is held.
pub fn render(p: &Patch, root: u8) -> (Vec<i16>, Option<usize>) {
    let hz = 440. * 2f64.powf((root as f64 - 69.) / 12.);
    match p[at::ENGINE] {
        FM => voices::fm(p, root, hz),
        STRING => voices::plucked(p, hz),
        ORGAN => voices::organ(p, hz),
        _ => minimoog(p, root, hz),
    }
}
fn minimoog(p: &Patch, root: u8, hz: f64) -> (Vec<i16>, Option<usize>) {
    let mut ratios = vec![];
    let mut osc = vec![];
    for (i, at) in at::OSC.into_iter().enumerate() {
        if p[at + 4] == 0 {
            continue;
        }
        let semis = p[at + 2] as i8 as f64 + p[at + 3] as i8 as f64 / 100.;
        ratios.push(2f64.powf(p[at + 1] as f64 - 2. + semis / 12.));
        osc.push(Osc {
            // Out of the way of the other kinds
            kind: p[at] | if i == 2 { 128 } else { 0 },
            gain: OSC_GAIN * p[at + 4] as f64 / 100.,
            phase: 0.,
        });
    }
    let noise = NOISE_GAIN * p[at::NOISE] as f64 / 100.;
    let filter = Contour::new(p, at::FILTER, 5.6);
    let track = [0., 1. / 3., 2. / 3., 1.][(p[at::TRACK] as usize).min(3)];
    let octaves = p[at::CUTOFF] as f64 / 10. + track * (root as f64 - 60.) / 12.;
    let amount = p[at::AMOUNT] as f64 / 20.;
    // R73 is set so that the filter starts to sing near the end of the range.
    let feedback = p[at::EMPHASIS] as f64 * 0.043;
    let sweep = p[at::SWEEP] as i8 as f64 / 12.;
    let dt = 1. / (RATE * OVER) as f64;
    let mut ladder = Ladder::default();
    held(p, hz, &ratios, filter.end(), |i, random, steps, fast| {
        let e = filter.at(i as f64 / RATE as f64);
        let cutoff = (20. * ((octaves + amount * e) * LN_2).exp()).clamp(10., 18000.);
        // The sweep ends in tune, wherever the contour comes to rest.
        let bend = ((e - filter.sustain) * sweep * LN_2).exp() / OVER as f64;
        // A little always leaks through, which is what starts it singing.
        let hiss = random * (noise + 1e-4);
        for _ in 0..OVER {
            let mut x = hiss;
            for (o, step) in osc.iter_mut().zip(steps) {
                let step = step * bend;
                x += o.gain * wave(o.kind & 127, o.kind > 127, o.phase, step.min(0.5));
                o.phase = (o.phase + step).fract();
            }
            fast.push(ladder.step(x, cutoff, feedback, dt) as f32);
        }
    })
}

pub fn name(p: &Patch) -> String {
    crate::song::name(&p[..26])
}
/// One rendered note as a sample that sounds right at every key.
pub fn sample(p: &Patch, root: u8) -> Sample {
    let (pcm, start) = render(p, root);
    let mut head = Sample::default().head;
    let len = pcm.len();
    head[18] = 2 | if start.is_some() { 16 } else { 0 };
    put32(&mut head, 52, start.unwrap_or(0));
    put32(&mut head, 56, start.map_or(0, |_| len));
    let speed = RATE as f64 * 2f64.powf((60. - root as f64) / 12.);
    put32(&mut head, 60, speed.round() as usize);
    let title: String = name(p).chars().take(21).collect();
    put_name(
        &mut head[20..46],
        format!("{} {}", title.trim_end(), crate::fields::note(root)).trim_start(),
    );
    Sample::with(
        head,
        Pcm {
            left: pcm,
            right: None,
        },
    )
}
/// The sample for every root, made at the same time.
pub fn samples(p: &Patch) -> Vec<Sample> {
    std::thread::scope(|s| {
        ROOTS
            .map(|root| s.spawn(move || sample(p, root)))
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect()
    })
}
/// Which of `ROOTS` plays a key
pub fn zone(key: u8) -> usize {
    ((key as usize + 6) / 12).clamp(2, 7) - 2
}
/// Whether two patches make the same samples. The name and glide do not matter.
pub fn alike(a: &Patch, b: &Patch) -> bool {
    a[26..at::GLIDE] == b[26..at::GLIDE] && a[at::ENGINE..] == b[at::ENGINE..]
}
/// Lay out one sample for each root, by slot, and give the notes an end.
/// `tempo` is the song's, since envelopes count its ticks.
pub fn fill(v: &mut [u8; 554], p: &Patch, slots: &[usize], tempo: u8) {
    v[0x20..0x3A].copy_from_slice(&p[..26]);
    for key in 0..120 {
        let slot = slots[zone(key).min(slots.len() - 1)];
        v[0x40 + key as usize * 2] = key;
        v[0x41 + key as usize * 2] = slot as u8 + 1;
    }
    let (decay, sustain) = if p[at::ENGINE] == STRING {
        (word(p, at::RING) / 3000., 0.)
    } else {
        let c = Contour::new(p, at::LOUDNESS, 6.8);
        (c.decay, c.sustain)
    };
    // With the Decay switch on, a released note dies at the decay setting. A
    // note without sustain is doing that already.
    let long = p[at::RELEASE] != 0;
    if long && sustain == 0. {
        return;
    }
    let ticks = decay * tempo as f64 * 0.4;
    const TIMES: [f64; 10] = [0.25, 0.5, 0.75, 1., 1.4, 1.8, 2.3, 3., 4., 5.];
    let mut points = vec![(64, 0)];
    for t in if long { &TIMES[..] } else { &[] } {
        let tick = (t * ticks).round() as usize;
        if tick > points[points.len() - 1].1 {
            points.push(((64. * (-t).exp()).round() as u8, tick));
        }
    }
    let last = points[points.len() - 1].1;
    match points.last_mut() {
        Some(p) if last > 0 => p.0 = 0,
        _ => points.push((0, 1)),
    }
    // On, with a sustain loop that waits at the first point
    v[0x130] = 1 | 4;
    v[0x131] = points.len() as u8;
    v[0x132..0x136].fill(0);
    for (i, (level, tick)) in points.into_iter().enumerate() {
        v[0x136 + i * 3] = level;
        put16(v, 0x137 + i * 3, tick);
    }
}
/// The same, for hearing one sample from the slot past the end of the list.
pub fn trial(p: &Patch, tempo: u8) -> Instrument {
    let mut v = crate::song::blank_instrument();
    fill(std::sync::Arc::make_mut(&mut v), p, &[99], tempo);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patches::{preset, presets};

    /// How strong one frequency is, as the peak of a sine wave
    fn tone(v: &[f64], hz: f64, rate: f64) -> f64 {
        let (mut a, mut b, mut sum) = (0., 0., 0.);
        for (i, x) in v.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / v.len() as f64).cos();
            let t = TAU * hz * i as f64 / rate;
            a += x * w * t.cos();
            b += x * w * t.sin();
            sum += w;
        }
        2. * f64::hypot(a, b) / sum
    }
    fn plain() -> Patch {
        let mut p = [0; 112];
        p[at::OSC[0]..at::OSC[0] + 5].copy_from_slice(&[2, 2, 0, 0, 100]);
        p[at::CUTOFF] = 100;
        for at in [at::FILTER, at::LOUDNESS] {
            put16(&mut p, at, 1);
            put16(&mut p, at + 2, 10);
            p[at + 4] = 100;
        }
        p
    }
    #[test]
    fn the_circuit_gives_the_expected_shapes() {
        for (tap, on) in [(0., 0.48), (-1.5, 0.667), (-2.5, 0.792)] {
            assert!((width(tap) - on).abs() < 0.002, "{tap}: {}", width(tap));
        }
        // The attack turns round about half way to the supply.
        assert!((turn(5.6) - 0.485).abs() < 0.001);
        let mut p = plain();
        put16(&mut p, at::FILTER, 100);
        put16(&mut p, at::FILTER + 2, 300);
        p[at::FILTER + 4] = 40;
        let c = Contour::new(&p, at::FILTER, 5.6);
        assert_eq!(c.at(0.), 0.);
        assert!((c.at(0.1) - 1.).abs() < 1e-9 && c.at(0.05) > 0.5);
        // Within 5% of the way after the decay setting
        assert!((c.at(0.4) - 0.43).abs() < 0.002);
        assert_eq!(c.at(c.end() + 0.001), 0.4);
    }
    #[test]
    fn the_ladder_has_four_poles_and_sings_above_a_gain_of_four() {
        let rate = (RATE * OVER) as f64;
        let run = |hz: f64, k: f64, input: &dyn Fn(usize) -> f64| -> Vec<f64> {
            let mut l = Ladder::default();
            (0..60000)
                .map(|i| l.step(input(i), hz, k, 1. / rate))
                .collect()
        };
        for hz in [1000., 5000.] {
            let quiet = |at: f64| move |i: usize| 1e-3 * (TAU * at * i as f64 / rate).sin();
            let gain = |at: f64| {
                let v = run(hz, 0., &quiet(at));
                20. * (tone(&v[20000..], at, rate) / 1e-3).log10()
            };
            assert!((gain(hz) + 12.04).abs() < 0.3, "{}", gain(hz));
            // 24 dB for an octave, once well above the cutoff
            let slope = gain(hz * 4.) - gain(hz * 8.);
            assert!((22.0..24.5).contains(&slope), "{slope}");
            let click = |i: usize| if i < 9 { 0.1 } else { 0. };
            let peak = |v: Vec<f64>| v[50000..].iter().fold(0f64, |m, x| m.max(x.abs()));
            assert!(peak(run(hz, 3.8, &click)) < 1e-3);
            let v = run(hz, 4.3, &click);
            let cycles = v[42360..]
                .windows(2)
                .filter(|w| w[0] < 0. && w[1] >= 0.)
                .count();
            let sung = cycles as f64 * rate / 17640.;
            assert!((sung / hz - 1.).abs() < 0.03, "{sung}");
            assert!((0.05..0.5).contains(&peak(v)));
        }
    }
    #[test]
    fn samples_are_in_tune_and_loop_without_a_click() {
        for (i, detune) in [(0, 0), (1, 6), (2, 0)] {
            let mut p = plain();
            p[at::OSC[1]..at::OSC[1] + 5].copy_from_slice(&[i, 2, 0, detune, 60]);
            for root in [36, 60] {
                let (v, start) = render(&p, root);
                let start = start.unwrap();
                let hz = 440. * 2f64.powf((root as f64 - 69.) / 12.);
                // A whole number of cycles, so the loop is in tune.
                let cycles = (v.len() - start) as f64 * hz / RATE as f64;
                assert!(cents(cycles.round() / cycles).abs() < 0.5, "{cycles}");
                let steps =
                    |v: &[i16]| v.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap_or(0);
                let join = [v[v.len() - 1], v[start]];
                assert!(steps(&join) <= steps(&v[start..]));
                // Running on through the join looks the same as the first pass.
                let n = 200;
                assert!(
                    (0..n).all(|k| v[start - n + k].abs_diff(v[v.len() - n + k]) < 40),
                    "wave {i} at {root}"
                );
            }
        }
    }
    #[test]
    fn held_noise_and_a_singing_filter_loop_at_a_steady_level() {
        let mut noise = plain();
        noise[at::OSC[0] + 4] = 0;
        noise[at::NOISE] = 100;
        let mut sing = plain();
        sing[at::OSC[0] + 4] = 0;
        (sing[at::CUTOFF], sing[at::EMPHASIS]) = (60, 100);
        // A decay before the loop gives it time to build up to its full level.
        put16(&mut sing, at::FILTER + 2, 1000);
        sing[at::FILTER + 4] = 99;
        for (p, cutoffs) in [(noise, [60, 100]), (sing, [57, 63])] {
            for cutoff in cutoffs {
                let mut p = p;
                p[at::CUTOFF] = cutoff;
                let (v, start) = render(&p, 60);
                let v = &v[start.unwrap()..];
                let level = |v: &[i16]| {
                    let sum: f64 = v.iter().map(|&x| (x as f64).powi(2)).sum();
                    10. * (sum / v.len() as f64).log10()
                };
                let join = level(&v[v.len() - JOIN * 3 / 4..v.len() - JOIN / 4]);
                assert!((join - level(v)).abs() < 1.5, "{cutoff}: {join}");
            }
        }
    }
    #[test]
    fn the_other_engines_are_in_tune_and_loop_cleanly() {
        let mut fm = plain();
        fm[at::ENGINE] = FM;
        fm[at::PAIR_A..at::PAIR_A + 3].copy_from_slice(&[1, 3, 60]);
        fm[at::PAIR_B..at::PAIR_B + 5].copy_from_slice(&[60, 3, 6, 5, 40]);
        for at in [at::PAIR_A + 3, at::PAIR_B + 5] {
            put16(&mut fm, at + 2, 20);
            fm[at + 4] = 50;
        }
        fm[at::FEEDBACK] = 60;
        let mut organ = plain();
        organ[at::ENGINE] = ORGAN;
        organ[at::BARS..at::BARS + 9].copy_from_slice(&[0, 3, 8, 7, 5, 6, 3, 4, 6]);
        (organ[at::CHORUS], organ[at::ORGAN_DRIVE]) = (6, 60);
        let mut string = plain();
        string[at::ENGINE] = STRING;
        string[at::PLUCK..at::PLUCK + 3].copy_from_slice(&[20, 70, 80]);
        put16(&mut string, at::RING, 3000);
        for (name, p) in [("fm", fm), ("organ", organ), ("string", string)] {
            for root in [36, 60, 84] {
                let (v, start) = render(&p, root);
                let hz = 440. * 2f64.powf((root as f64 - 69.) / 12.);
                let wave: Vec<f64> = v.iter().map(|&x| x as f64).collect();
                // The start is quiet, or has the attack, in every engine.
                let part = &wave[2000..wave.len().min(24000)];
                let power = |c: f64| tone(part, hz * 2f64.powf(c / 1200.), RATE as f64);
                assert!(power(0.) > 200., "{name} {root}");
                assert!(
                    power(0.) > power(-12.) && power(0.) > power(12.),
                    "{name} is out of tune at {root}"
                );
                assert_eq!(start.is_some(), name != "string");
                if let Some(start) = start {
                    let (n, end) = (200, v.len());
                    let off = (0..n).map(|k| v[start - n + k].abs_diff(v[end - n + k]));
                    let off = off.max().unwrap();
                    assert!(off < 300, "{name} at {root}: {off}");
                }
            }
        }
    }
    #[test]
    fn detuned_oscillators_never_merge() {
        for root in ROOTS {
            let hz = 440. * 2f64.powf((root as f64 - 69.) / 12.);
            let near = 2f64.powf(5. / 1200.);
            let (length, cycles) = fit(&[1., near, 0.5], hz, 0.25);
            assert!(length <= 4 * RATE + 1000);
            assert!(cycles[0] != cycles[1] && cycles[2] > 0.);
        }
        // Whichever order they come in
        let near = |c: f64| 2f64.powf(c / 1200.);
        for c in [[6., 3., 0.], [-12., -6., -7.], [3., 0., 6.]] {
            let (_, cycles) = fit(&c.map(near), 32.7, 0.25);
            for (i, j) in [(0, 1), (0, 2), (1, 2)] {
                assert_eq!(c[i] > c[j], cycles[i] > cycles[j], "{c:?} {cycles:?}");
                assert!(cycles[i] != cycles[j], "{c:?} {cycles:?}");
            }
        }
        // An octave needs no long loop.
        assert!(fit(&[1., 0.5], 261.6, 0.25).0 < RATE / 2);
    }
    fn all_render(all: &[Patch], root: u8) {
        std::thread::scope(|s| {
            for some in all.chunks(all.len().div_ceil(8)) {
                s.spawn(move || {
                    for p in some {
                        let (v, start) = render(p, root);
                        let name = name(p);
                        assert!(v.len() > 400 && start.is_none_or(|s| s < v.len()));
                        // Even silence with emphasis is only as loud as the rest.
                        let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap();
                        assert!(peak <= 26000, "{name}");
                    }
                });
            }
        });
    }
    #[test]
    fn every_preset_renders() {
        let all: Vec<Patch> = (0..presets()).map(preset).collect();
        all_render(&all, 60);
        // The same patch always gives the same sound.
        let snare = preset(7);
        assert_eq!(name(&snare), "Noise Snare");
        assert!(render(&snare, 60) == render(&snare, 60));
    }
    #[test]
    fn every_extreme_renders() {
        // Everything at its lowest and highest
        let mut all = vec![];
        for engine in MOOG..=ORGAN {
            for high in [false, true] {
                let mut p = [0; 112];
                p[at::ENGINE] = engine;
                for f in crate::fields::synth(&p) {
                    let (a, b) = f.range();
                    f.set(&mut p, if high { b.min(200) } else { a })
                }
                p[at::ENGINE] = engine;
                all.push(p);
            }
        }
        all_render(&all, 36);
        all_render(&all, 84);
    }
    #[test]
    fn released_notes_fade_unless_they_already_do() {
        let mut p = plain();
        p[at::LOUDNESS + 4] = 50;
        p[at::RELEASE] = 1;
        for (decay, tempo) in [(10, 31), (300, 125), (3000, 255)] {
            put16(&mut p, at::LOUDNESS + 2, decay);
            let v = trial(&p, tempo);
            let n = v[0x131] as usize;
            assert_eq!((v[0x130], v[0x136], v[0x136 + (n - 1) * 3]), (5, 64, 0));
            let tick = |i: usize| crate::song::word(&v[..], 0x137 + i * 3);
            assert!((1..n).all(|i| tick(i) > tick(i - 1)));
        }
        p[at::LOUDNESS + 4] = 0;
        assert_eq!(trial(&p, 125)[0x130], 0);
        assert_eq!([0, 29, 30, 65, 66, 119].map(zone), [0, 0, 1, 3, 4, 5]);
    }
}
