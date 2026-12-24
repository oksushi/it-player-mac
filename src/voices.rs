// The synthesizer's other ways of making a sound: frequency modulation, a
// plucked string and drawbars. `synth` has the Minimoog and what they share.
use crate::song::word;
use crate::synth::{Contour, OVER, Patch, RATE, at, bend, finish, held};
use std::f64::consts::{PI, TAU};

/// What `fields::RATIO` lists
pub const RATIOS: [f64; 16] = [
    0.5, 1., 1.41, 2., 3., 3.5, 4., 5., 6., 7., 8., 9., 10., 11., 12., 14.,
];
fn ratio(i: u8) -> f64 {
    RATIOS[(i as usize).min(RATIOS.len() - 1)]
}
fn percent(v: u8) -> f64 {
    v as f64 / 100.
}

/// Two pairs of sine waves. In each, one bends the phase of the other.
pub fn fm(p: &Patch, root: u8, hz: f64) -> (Vec<i16>, Option<usize>) {
    let tune = 2f64.powf(p[at::PAIR_B + 2] as i8 as f64 / 1200.);
    let level = [1., percent(p[at::PAIR_B])];
    let ratios = [
        ratio(p[at::PAIR_A]),
        ratio(p[at::PAIR_A + 1]),
        ratio(p[at::PAIR_B + 1]) * tune,
        ratio(p[at::PAIR_B + 3]) * tune,
    ];
    let used = if level[1] > 0. { 4 } else { 2 };
    // Up to eight radians, with finer steps at the bottom. High notes get
    // less, as on the originals, or they turn harsh.
    let scale = 2f64.powf((60. - root as f64) / 36.).clamp(0.5, 1.5) * 8. / TAU;
    let depth = [p[at::PAIR_A + 2], p[at::PAIR_B + 4]].map(|d| percent(d).powi(2) * scale);
    let contour = [at::PAIR_A + 3, at::PAIR_B + 5].map(|at| Contour::new(p, at, 5.6));
    let feedback = percent(p[at::FEEDBACK]) * 1.2 / TAU;
    let sweep = p[at::SWEEP] as i8 as f64 / 12.;
    let rest = contour[0].end().max(contour[1].end());
    let block = TAU * 8. / (RATE * OVER) as f64;
    let mut phase = [0f64; 4];
    let (mut last, mut before, mut still) = (0., 0., 0.);
    held(p, hz, &ratios[..used], rest, |i, _, steps, out| {
        let t = i as f64 / RATE as f64;
        let e = [contour[0].at(t), contour[1].at(t)];
        let bend = ((e[0] - contour[0].sustain) * sweep).exp2() / OVER as f64;
        for _ in 0..OVER {
            let mut x = 0.;
            for pair in 0..used / 2 {
                let (carrier, modulator) = (pair * 2, pair * 2 + 1);
                let mut m = phase[modulator];
                if pair == 0 {
                    // The mean of two steps keeps strong feedback from ringing.
                    m += feedback * (last + before) / 2.;
                }
                let m = (TAU * m).sin();
                if pair == 0 {
                    (before, last) = (last, m);
                }
                x += level[pair] * (TAU * (phase[carrier] + depth[pair] * e[pair] * m)).sin();
            }
            for (p, s) in phase.iter_mut().zip(steps) {
                *p = (*p + s * bend).fract();
            }
            // Equal ratios can leave the wave off centre.
            still += (x - still) * block;
            out.push((x - still) as f32);
        }
    })
}

/// The pitch of each drawbar as a multiple of the note: 16', 5 1/3', 8', 4',
/// 2 2/3', 2', 1 3/5', 1 1/3' and 1'
const BARS: [f64; 9] = [0.5, 1.5, 1., 2., 3., 4., 5., 6., 8.];

/// Nine sine waves, with percussion, a click at the start and an overdriven
/// amplifier. Each step of a drawbar is 3 dB.
pub fn organ(p: &Patch, hz: f64) -> (Vec<i16>, Option<usize>) {
    let mut ratios = vec![];
    let mut levels = vec![];
    let apart = 2f64.powf(p[at::CHORUS] as f64 / 1200.);
    for (i, r) in BARS.into_iter().enumerate() {
        let bar = p[at::BARS + i].min(8);
        if bar == 0 {
            continue;
        }
        let level = 10f64.powf((bar as f64 - 8.) * 3. / 20.);
        ratios.push(r);
        levels.push(level);
        if apart > 1. {
            ratios.push(r * apart);
            levels.push(level * 0.35);
        }
    }
    // A touched percussion key sounds even with every drawbar in.
    let hit = [0., 2., 3.][(p[at::PERCUSSION] as usize).min(2)];
    let bars = ratios.len();
    if hit > 0. {
        ratios.push(hit);
    }
    let total = levels.iter().sum::<f64>() + if hit > 0. { 1. } else { 0. };
    let fade = word(p, at::PERCUSSION + 1) as f64 / 3000.;
    let click = percent(p[at::CLICK]);
    let drive = percent(p[at::ORGAN_DRIVE]);
    let gain = (1. + 12. * drive * drive) / total.max(1.);
    let rest = if hit > 0. { fade * 7. } else { 0. };
    let mut phase = vec![0f64; ratios.len()];
    held(p, hz, &ratios, rest, |i, noise, steps, out| {
        let t = i as f64 / RATE as f64;
        let hit = 1.2 * ((-t / fade).exp() - (-7f64).exp()).max(0.);
        let tick = click * noise * (-t / 0.002).exp() * total * 0.7;
        for _ in 0..OVER {
            let mut x = tick;
            for (n, (p, s)) in phase.iter_mut().zip(steps).enumerate() {
                x += (TAU * *p).sin() * if n < bars { levels[n] } else { hit };
                *p = (*p + s / OVER as f64).fract();
            }
            out.push(if drive > 0. {
                bend(x * gain) as f32
            } else {
                x as f32
            });
        }
    })
}

/// One string as a delay line that its own end feeds, after Karplus and
/// Strong. Each trip round loses a little, and more of the high harmonics.
fn string(p: &Patch, hz: f64, length: usize) -> Vec<f64> {
    let period = RATE as f64 / hz;
    let dull = 0.5 * (1. - percent(p[at::BRIGHT])).powi(2) * 0.8 + 0.001;
    let ring = word(p, at::RING) as f64 / 1000.;
    let gain = 10f64.powf(-3. / (hz * ring));
    // The three taps of the loss are one sample late.
    let delay = period - 1.;
    let whole = delay.floor() as usize;
    let part = delay - whole as f64;
    let mut v = vec![0f64; length + whole + 4];
    // A pluck pulls the string to a corner, so one side pushes on the bridge
    // for as long as the wave takes to get there, and the other pulls back. It
    // leaves out the harmonics that have a node where it was plucked.
    let place = percent(p[at::PLUCK]).clamp(0.01, 0.5);
    let corner = place * period;
    let pull = place / (1. - place);
    let within = |n: f64, a: f64, b: f64| ((n + 1.).min(b) - n.max(a)).max(0.);
    let cut = 200. * 2f64.powf(percent(p[at::HARD]) * 6.3);
    let k = 1. - (-TAU * cut.min(16000.) / RATE as f64).exp();
    let (mut a, mut b) = (0., 0.);
    let from = whole + 3;
    for n in 0..length {
        let i = from + n;
        let t = n as f64;
        let x = within(t, 0., corner) - pull * within(t, corner, period);
        a += (x - a) * k;
        b += (a - b) * k;
        let tap = |d: usize| if i >= d { v[i - d] } else { 0. };
        // Between two samples, so that the string is in tune
        let at = |d: usize| tap(d) * (1. - part) + tap(d + 1) * part;
        let loss = at(whole) * dull + at(whole + 1) * (1. - 2. * dull) + at(whole + 2) * dull;
        v[i] = b + gain * loss;
    }
    v.drain(..from);
    v.truncate(length);
    v
}
/// A resonance of the body, as a two-pole filter with a peak of about one
fn resonate(v: &[f64], hz: f64, width: f64) -> Vec<f64> {
    let r = (-PI * width / RATE as f64).exp();
    let w = TAU * hz / RATE as f64;
    let (a, b, gain) = (2. * r * w.cos(), -r * r, (1. - r * r) * w.sin());
    let (mut y, mut z) = (0., 0.);
    v.iter()
        .map(|x| {
            let next = gain * x + a * y + b * z;
            (z, y) = (y, next);
            next
        })
        .collect()
}
/// A plucked string, or a pair of them. It rings out, so it has no loop.
pub fn plucked(p: &Patch, hz: f64) -> (Vec<i16>, Option<usize>) {
    let ring = word(p, at::RING) as f64 / 1000.;
    let length = (ring.min(6.) * RATE as f64) as usize;
    let mut v = string(p, hz, length);
    let second = percent(p[at::SECOND]);
    if second > 0. {
        let apart = 2f64.powf(p[at::SECOND + 1] as i8 as f64 / 1200.);
        for (x, y) in v.iter_mut().zip(string(p, hz * apart, length)) {
            *x += second * y
        }
    }
    let body = percent(p[at::BODY]);
    if body > 0. {
        let parts = [(105., 25.), (205., 40.), (410., 80.)].map(|(f, w)| resonate(&v, f, w));
        for (i, x) in v.iter_mut().enumerate() {
            *x += body * 4. * parts.iter().map(|part| part[i]).sum::<f64>()
        }
    }
    let peak = |v: &[f64]| v.iter().fold(1e-9, |m: f64, x| m.max(x.abs()));
    let drive = percent(p[at::STRING_DRIVE]);
    if drive > 0. {
        let gain = (1. + 15. * drive * drive) / peak(&v);
        // Bending a lopsided wave moves its middle, which this takes out.
        let mut still = 0.;
        for x in &mut v {
            let bent = bend(*x * gain);
            still += (bent - still) * TAU * 15. / RATE as f64;
            *x = bent - still
        }
    }
    // High strings die long before the time that is set.
    let quiet = peak(&v) / 2000.;
    let end = v.iter().rposition(|x| x.abs() > quiet).unwrap_or(0) + 1;
    v.truncate(end.max(RATE / 50));
    let n = v.len();
    let fade = (RATE / 50).min(n);
    for (i, x) in v[n - fade..].iter_mut().enumerate() {
        *x *= 1. - (i + 1) as f64 / fade as f64
    }
    (finish(&v), None)
}
