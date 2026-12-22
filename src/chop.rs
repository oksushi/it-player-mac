// Cut a sample into slices (Alt-K on the sample screen). The slices become
// ordinary samples, and can be laid out in a new pattern that plays the
// original in time with the song.
use crate::{
    app::{App, Ask, View},
    fields::note,
    input::{Key, code},
    sample::{Pcm, Sample},
    screen::Screen,
    song::{Cell, Song, long, name, put_name, put32},
};

pub struct Chop {
    pub sample: usize,
    /// Where each slice begins. The first is always 0.
    pub points: Vec<usize>,
    pub at: usize,
    /// 1 finds only the loudest hits, 9 the faintest
    pub sense: usize,
    len: usize,
    /// The mouse went down on a line and can drag it
    held: bool,
}
impl Chop {
    /// Whether the sample it was opened on is still there.
    pub fn fits(&self, a: &App) -> bool {
        self.sample == a.sample
            && a.song
                .samples
                .get(self.sample)
                .is_some_and(|s| s.pcm.left.len() == self.len)
    }
}
const LEFT: usize = 8;
const WIDTH: usize = 624;
const TOP: usize = 13 * 8;
const HEIGHT: usize = 200;

/// The nearest earlier place where the wave crosses zero, within `reach`.
fn settle(v: &[i16], at: usize, reach: usize) -> usize {
    (at.saturating_sub(reach).max(1)..=at)
        .rev()
        .find(|&i| i < v.len() && v[i - 1].signum() != v[i].signum())
        .unwrap_or(at)
}
/// The sound split at these frequencies, so that a bass note that rings on
/// does not hide the drums above it.
const SPLITS: [f32; 3] = [150., 900., 4500.];
fn bands(v: &[i16], rate: usize) -> [Vec<f32>; 4] {
    let mut rest: Vec<f32> = v.iter().map(|&x| x as f32).collect();
    let mut low = |hz: f32| {
        let k = 1. - (-std::f32::consts::TAU * hz / rate as f32).exp();
        // Two passes make the split steep enough.
        let (mut a, mut b) = (0., 0.);
        let band: Vec<f32> = rest
            .iter_mut()
            .map(|x| {
                a += (*x - a) * k;
                b += (*x - a - b) * k;
                *x -= a + b;
                a + b
            })
            .collect();
        band
    };
    let [a, b, c] = SPLITS.map(&mut low);
    [a, b, c, rest]
}
/// Places where one or more bands jump above what came just before.
pub fn hits(v: &[i16], rate: usize, sense: usize) -> Vec<usize> {
    let hop = (rate / 200).max(8);
    let bands = bands(v, rate.max(1));
    let levels = bands.each_ref().map(|b| -> Vec<f32> {
        b.chunks(hop)
            .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
            .collect()
    });
    let top = |l: &[f32]| l.iter().copied().fold(0., f32::max);
    let loudest = levels.iter().map(|l| top(l)).fold(0., f32::max);
    // How many times louder each step is than the 25 ms before it, in
    // doublings. Sounds near the floor count for little.
    let rises = levels.each_ref().map(|l| -> Vec<f32> {
        let floor = (top(l) * 0.05).max(loudest * 0.004) + 1.;
        (0..l.len())
            .map(|i| {
                let before = top(&l[i.saturating_sub(5)..i]);
                let now = top(&l[i..(i + 2).min(l.len())]);
                ((now + floor) / (before + floor)).log2().max(0.)
            })
            .collect()
    });
    let rise: Vec<f32> = (0..rises[0].len())
        .map(|i| rises.iter().map(|r| r[i]).sum::<f32>() / 4.)
        .collect();
    let least = 0.19 * 1.3f32.powi(9 - sense.clamp(1, 9) as i32);
    let mut points = vec![0];
    let mut last = 0;
    for i in 1..rise.len() {
        // Sixty milliseconds keeps one drum from being found twice.
        let around = &rise[i.saturating_sub(6)..(i + 7).min(rise.len())];
        if rise[i] < least || rise[i] < top(around) || i - last < 12 {
            continue;
        }
        last = i;
        // The hit starts where the band that jumped most first gets loud.
        let band = (0..4)
            .max_by(|&a, &b| rises[a][i].total_cmp(&rises[b][i]))
            .unwrap();
        let peak =
            |r: std::ops::Range<usize>| bands[band][r].iter().fold(0f32, |m, x| m.max(x.abs()));
        let from = i * hop;
        let to = (from + 2 * hop).min(v.len());
        let before = peak(from.saturating_sub(5 * hop)..from);
        let loud = before + (peak(from..to) - before) * 0.25;
        let first = bands[band][from..to].iter().position(|x| x.abs() > loud);
        let at = settle(v, from + first.unwrap_or(0), hop / 2);
        points.push(at.max(points[points.len() - 1] + 1));
    }
    points
}
pub fn equal(v: &[i16], count: usize) -> Vec<usize> {
    let mut points: Vec<usize> = (0..count.max(1)).map(|i| i * v.len() / count).collect();
    points.dedup();
    points
}
/// One slice as a sample of its own, without loops.
fn slice(s: &Sample, from: usize, to: usize, number: usize) -> Sample {
    let cut = |v: &Vec<i16>| v[from..to].to_vec();
    let mut new = Sample::with(
        s.head,
        Pcm {
            left: cut(&s.pcm.left),
            right: s.pcm.right.as_ref().map(cut),
        },
    );
    new.head[18] &= !(16 | 32 | 64 | 128);
    for at in [52, 56, 64, 68] {
        put32(&mut new.head, at, 0)
    }
    let title: String = name(&s.head[20..46]).chars().take(22).collect();
    put_name(
        &mut new.head[20..46],
        format!("{} {number:02}", title.trim_end()).trim_start(),
    );
    new
}

/// Rows and delays that spread the slices over `rows` in their old rhythm.
fn layout(points: &[usize], len: usize, rows: usize, speed: usize) -> Vec<Option<(usize, u8)>> {
    let mut taken = vec![false; rows];
    points
        .iter()
        .map(|&p| {
            let ticks = (p as u128 * (rows * speed) as u128 + len as u128 / 2) / len as u128;
            let (row, delay) = (ticks as usize / speed, ticks as usize % speed);
            // A row holds one note, so of two hits in it the first stays.
            if row >= rows || std::mem::replace(&mut taken[row], true) {
                return None;
            }
            // A delay has one hex digit.
            Some((row, delay.min(15) as u8))
        })
        .collect()
}

impl App {
    /// Whether a chop is open. Undo or a new sample can end it.
    pub fn chop_ok(&mut self) -> bool {
        if self.chop.as_ref().is_some_and(|c| !c.fits(self)) {
            self.chop = None
        }
        self.chop.is_some()
    }
    pub fn start_chop(&mut self) {
        let Some(s) = self.song.samples.get(self.sample).filter(|s| s.has_data()) else {
            return self.say("This slot has no sample to chop. Return loads one.");
        };
        self.chop = Some(Chop {
            sample: self.sample,
            points: hits(&s.pcm.left, long(&s.head, 60), 5),
            at: 0,
            sense: 5,
            len: s.pcm.left.len(),
            held: false,
        });
        self.form.off();
        self.said_slices()
    }
    fn said_slices(&mut self) {
        if let Some(c) = &self.chop {
            let text = format!("{} slices.", c.points.len());
            self.say(text)
        }
    }
    fn hear_slice(&mut self, index: usize) {
        let Some(c) = &mut self.chop else { return };
        if index >= c.points.len() {
            return;
        }
        c.at = index;
        let (from, to) = (
            c.points[index],
            c.points.get(index + 1).copied().unwrap_or(c.len),
        );
        let s = slice(&self.song.samples[c.sample], from, to, index + 1);
        self.hear(&s);
    }
    /// Move the selected point without passing its neighbours.
    fn move_point(&mut self, to: i64) {
        if let Some(c) = &mut self.chop
            && c.at > 0
        {
            let low = c.points[c.at - 1] as i64 + 1;
            let high = c.points.get(c.at + 1).copied().unwrap_or(c.len) as i64 - 1;
            c.points[c.at] = to.clamp(low, high.max(low)) as usize;
        }
    }
    fn add_point(&mut self, at: usize) {
        if let Some(c) = &mut self.chop
            && at > 0
            && at < c.len
            && let Err(i) = c.points.binary_search(&at)
        {
            c.points.insert(i, at);
            c.at = i;
        }
    }
    pub fn chop_key(&mut self, k: &Key) {
        if !self.chop_ok() {
            return;
        }
        let c = self.chop.as_mut().unwrap();
        let point = c.points[c.at];
        let end = c.points.get(c.at + 1).copied().unwrap_or(c.len);
        let pixel = (c.len / WIDTH).max(1) as i64;
        match (k.code, k.lower()) {
            (code::ESCAPE, _) => {
                self.chop = None;
            }
            (code::LEFT, _) if k.shift() => self.move_point(point as i64 - pixel),
            (code::RIGHT, _) if k.shift() => self.move_point(point as i64 + pixel),
            (code::LEFT, _) if k.alt() => self.move_point(point as i64 - 1),
            (code::RIGHT, _) if k.alt() => self.move_point(point as i64 + 1),
            (code::LEFT, _) => c.at = c.at.saturating_sub(1),
            (code::RIGHT, _) => c.at = (c.at + 1).min(c.points.len() - 1),
            (code::HOME, _) => c.at = 0,
            (code::END, _) => c.at = c.points.len() - 1,
            (code::SPACE, _) => {
                let at = c.at;
                self.hear_slice(at)
            }
            (code::BACKSPACE | code::DELETE, _) => {
                if c.at > 0 {
                    c.points.remove(c.at);
                    c.at -= 1
                }
                self.said_slices()
            }
            _ if k.enter() => {
                let middle = settle(
                    &self.song.samples[self.sample].pcm.left,
                    (point + end) / 2,
                    64,
                );
                self.add_point(middle);
                self.said_slices()
            }
            (_, b'-' | b'=' | b'+') if k.plain() => {
                c.sense = if k.ch == b'-' {
                    (c.sense - 1).max(1)
                } else {
                    (c.sense + 1).min(9)
                };
                self.find_hits()
            }
            (_, b'h') if k.alt() => self.find_hits(),
            (_, b'e') if k.alt() => self.number("Equal slices (1-99)", "8", Ask::Slices),
            (_, b'k') if k.alt() => {
                if let Some(slots) = self.keep_slices() {
                    let (a, b) = (slots[0] + 1, slots[slots.len() - 1] + 1);
                    self.say(format!("Made {} samples, {a:02} to {b:02}.", slots.len()))
                }
            }
            (_, b'p') if k.alt() => {
                // Offer the length that is nearest to the original speed.
                let s = &self.song.samples[self.sample];
                let seconds = c.len as f64 / long(&s.head, 60).max(1) as f64;
                let row = self.song.speed() as f64 * 2.5 / self.song.tempo() as f64;
                let near = |r: &usize| ((seconds / row).max(1.).log2() - (*r as f64).log2()).abs();
                let rows = [4, 8, 16, 32, 64, 128]
                    .into_iter()
                    .min_by(|a, b| near(a).total_cmp(&near(b)))
                    .unwrap();
                self.number(
                    "Rows for the whole loop (1-200)",
                    &rows.to_string(),
                    Ask::SliceRows,
                )
            }
            _ => {
                if let Some(n) = k.note(0)
                    && !k.repeat
                {
                    self.hear_slice(n as usize)
                }
            }
        }
    }
    fn find_hits(&mut self) {
        if let Some(c) = &mut self.chop {
            let s = &self.song.samples[c.sample];
            c.points = hits(&s.pcm.left, long(&s.head, 60), c.sense);
            c.at = 0;
        }
        self.said_slices()
    }
    pub fn chop_answer(&mut self, ask: Ask, value: i64) {
        if !self.chop_ok() {
            return;
        }
        if let Ask::Slices = ask {
            if !(1..=99).contains(&value) {
                return self.say("Choose 1 to 99 slices.");
            }
            let c = self.chop.as_mut().unwrap();
            c.points = equal(&self.song.samples[c.sample].pcm.left, value as usize);
            c.at = 0;
            return self.said_slices();
        }
        if !(1..=200).contains(&value) {
            return self.say("A pattern can have 1 to 200 rows.");
        }
        self.slice_pattern(value as usize)
    }
    /// Put the slices in empty sample slots, as one change with `more`.
    fn keep(&mut self, more: impl FnOnce(&mut Song, &[usize], u8)) -> Option<Vec<usize>> {
        let c = self.chop.as_ref()?;
        let count = c.points.len();
        let free: Vec<usize> = (0..99)
            .filter(|&i| {
                self.song
                    .samples
                    .get(i)
                    .is_none_or(|s| !s.has_data() && self.song.sample_name(i + 1).is_empty())
            })
            .take(count)
            .collect();
        if free.len() < count {
            self.say(format!(
                "{count} slices need {count} empty sample slots, but only {} are left.",
                free.len()
            ));
            return None;
        }
        let instruments = self.song.instrument_mode();
        let blank = crate::song::blank_instrument();
        let instrument =
            (0..99).find(|&i| self.song.instruments.get(i).is_none_or(|v| *v == blank));
        if instruments && instrument.is_none() {
            self.say("All 99 instruments are in use.");
            return None;
        }
        let source = self.song.samples[c.sample].clone();
        let slices: Vec<Sample> = (0..count)
            .map(|i| {
                let to = c.points.get(i + 1).copied().unwrap_or(c.len);
                slice(&source, c.points[i], to, i + 1)
            })
            .collect();
        let at = instrument.unwrap_or(0);
        self.edit(0, |song| {
            for (s, &i) in slices.into_iter().zip(&free) {
                *song.sample_mut(i) = s
            }
            if instruments {
                // One key for each slice, all sounding at their own pitch.
                let v = song.instrument_mut(at);
                *v = *blank;
                v[0x20..0x3A].copy_from_slice(&source.head[20..46]);
                for (n, &i) in free.iter().enumerate() {
                    let key = slice_key(n) as usize;
                    v[0x40 + key * 2] = 60;
                    v[0x41 + key * 2] = i as u8 + 1;
                }
            }
            more(song, &free, at as u8 + 1)
        });
        if instruments {
            self.instrument = at
        }
        Some(free)
    }
    fn keep_slices(&mut self) -> Option<Vec<usize>> {
        self.keep(|_, _, _| {})
    }
    fn slice_pattern(&mut self, rows: usize) {
        let Some(c) = &self.chop else { return };
        let places = layout(&c.points, c.len, rows, self.song.speed() as usize);
        // The first pattern that is neither used nor written in.
        let Some(to) = (0..200).find(|&p| {
            !self.song.orders.contains(&(p as u8))
                && self
                    .song
                    .patterns
                    .get(p)
                    .is_none_or(|p| p.iter().flatten().all(Cell::is_empty))
        }) else {
            return self.say("There is no empty pattern left.");
        };
        let instruments = self.song.instrument_mode();
        let left_out = places.iter().filter(|p| p.is_none()).count();
        let channel = self.editor.channel;
        let kept = self.keep(|song, slots, instrument| {
            let p = song.pattern_mut(to);
            crate::block::set_rows(p, rows);
            for (n, place) in places.iter().enumerate() {
                let Some((row, delay)) = *place else { continue };
                p[row][channel] = Cell {
                    note: Some(if instruments { slice_key(n) } else { 60 }),
                    instrument: if instruments {
                        instrument
                    } else {
                        slots[n] as u8 + 1
                    },
                    volume: None,
                    // SDx starts the note a few ticks into the row.
                    effect: if delay > 0 { 19 } else { 0 },
                    param: if delay > 0 { 0xD0 | delay } else { 0 },
                };
            }
        });
        if kept.is_none() {
            return;
        }
        self.show(View::Pattern);
        self.editor.row = 0;
        self.show_pattern(to);
        self.say(if left_out > 0 {
            format!("Pattern {to:03} plays the slices. {left_out} shared a row and were left out.")
        } else {
            format!("Pattern {to:03} plays the slices. F6 plays it.")
        });
    }
    pub fn chop_click(&mut self, px: usize, py: usize, double: bool) {
        if !self.chop_ok()
            || !(TOP..TOP + HEIGHT).contains(&py)
            || !(LEFT..LEFT + WIDTH).contains(&px)
        {
            return;
        }
        let c = self.chop.as_mut().unwrap();
        let at = (px - LEFT) * c.len / WIDTH;
        if double {
            let at = settle(&self.song.samples[self.sample].pcm.left, at, 64);
            self.add_point(at);
            return self.said_slices();
        }
        // Near a line take that line, otherwise the slice under the mouse.
        let near = (4 * c.len / WIDTH).max(1);
        let line = (0..c.points.len()).find(|&i| c.points[i].abs_diff(at) <= near);
        c.at = line.unwrap_or(c.points.partition_point(|&p| p <= at) - 1);
        c.held = line.is_some_and(|i| i > 0);
    }
    pub fn chop_drag(&mut self, px: usize) {
        if self.chop_ok() && self.chop.as_ref().unwrap().held {
            let len = self.chop.as_ref().unwrap().len;
            let at = px.saturating_sub(LEFT).min(WIDTH) * len / WIDTH;
            self.move_point(at as i64)
        }
    }
}
/// Slices start at C-5 and carry on from C-0 when they reach the top.
fn slice_key(n: usize) -> u8 {
    ((60 + n) % 120) as u8
}

impl Screen {
    pub fn chop(&mut self, a: &App, c: &Chop) {
        let Some(s) = a.song.samples.get(c.sample).filter(|s| s.has_data()) else {
            return;
        };
        let rate = long(&s.head, 60).max(1);
        self.text(
            1,
            10,
            0,
            &format!(
                "Chop sample {:02}  {}",
                c.sample + 1,
                a.song.sample_name(c.sample + 1)
            ),
        );
        self.text(60, 10, 0, &format!("Sensitivity {}", c.sense));
        self.panel(0, 12, 80, 27, 0);
        let v = &s.pcm.left;
        let from = c.points[c.at];
        let to = c.points.get(c.at + 1).copied().unwrap_or(v.len());
        let place = |p: usize| LEFT + (p as u64 * WIDTH as u64 / v.len() as u64) as usize;
        let (x0, x1) = (place(from), place(to));
        self.rect(x0, TOP, (x1 - x0).max(1), HEIGHT, 7);
        self.wave(v, LEFT, TOP + HEIGHT / 2, WIDTH, HEIGHT / 2);
        for (i, &p) in c.points.iter().enumerate() {
            let on = i == c.at;
            let x = place(p).min(LEFT + WIDTH - 1);
            self.rect(x, TOP, 1, HEIGHT, if on { 5 } else { 13 });
            // Leave out numbers that would run into the next line.
            let next = c.points.get(i + 1).map_or(LEFT + WIDTH, |&p| place(p));
            if next >= x + 18 && x / 8 < 78 {
                self.text(x / 8 + 1, 12, if on { 5 } else { 2 }, &format!("{}", i + 1))
            }
        }
        self.text(
            1,
            40,
            0,
            &format!(
                "Slice {} of {}   {:.3} s long, from {:.3} s   Key {}",
                c.at + 1,
                c.points.len(),
                (to - from) as f64 / rate as f64,
                from as f64 / rate as f64,
                note(slice_key(c.at))
            ),
        );
        for (i, t) in [
            "Space or Z-M Q-P  Listen        Left Right    Choose a slice",
            "Return Backspace  Add, remove   Shift-Left..  Move its start, Alt for fine",
            "- +  Alt-E        Find hits less or more easily, or cut equal slices",
            "Alt-K             Make samples  Alt-P         Make samples and a pattern",
        ]
        .iter()
        .enumerate()
        {
            self.text(1, 42 + i, 0, t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four decaying bursts at uneven times, like a slow drum loop.
    fn drums() -> (Vec<i16>, Vec<usize>) {
        let starts = vec![0, 5000, 11000, 16500];
        let mut v = vec![0i16; 22050];
        for &s in &starts {
            for i in 0..3500 {
                let wave = if i / 40 % 2 == 0 { 1. } else { -1. };
                v[s + i] = (wave * 20000. * (-(i as f32) / 700.).exp()) as i16;
            }
        }
        (v, starts)
    }
    #[test]
    fn finds_each_drum_once_and_close() {
        let (v, starts) = drums();
        for sense in 2..=8 {
            let found = hits(&v, 22050, sense);
            assert_eq!(found.len(), 4, "sense {sense}: {found:?}");
            for (a, b) in found.iter().zip(&starts) {
                assert!(a.abs_diff(*b) < 60, "{found:?}");
            }
        }
        assert_eq!(hits(&[0; 5000], 8363, 9), [0]);
        assert_eq!(hits(&[1], 8363, 9), [0]);
        assert_eq!(equal(&v, 4), [0, 5512, 11025, 16537]);
        assert_eq!(equal(&[1, 2], 5), [0, 1]);
    }
    #[test]
    fn finds_quiet_drums_over_a_loud_bass_note() {
        let (drums, starts) = drums();
        let v: Vec<i16> = drums
            .iter()
            .enumerate()
            .map(|(i, &x)| (x as f32 / 8. + 18000. * (i as f32 * 0.0085).sin()) as i16)
            .collect();
        let found = hits(&v, 22050, 5);
        assert_eq!(found.len(), 4, "{found:?}");
        for (a, b) in found.iter().zip(&starts) {
            assert!(a.abs_diff(*b) < 60, "{found:?}");
        }
    }
    #[test]
    fn layout_keeps_the_rhythm_with_delays() {
        // 0, exactly row 4, then a third of the way into row 9 at speed 6
        let at = layout(&[0, 400, 933, 935], 1600, 16, 6);
        assert_eq!(at, [Some((0, 0)), Some((4, 0)), Some((9, 2)), None]);
    }
}
