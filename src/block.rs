// Block operations from the pattern editor. All bounds are inclusive.
use crate::song::{Cell, MAX_ROWS, Pattern};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Block {
    pub top: usize,
    pub bottom: usize,
    pub left: usize,
    pub right: usize,
}
pub type Clip = Vec<Vec<Cell>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Paste {
    Insert,
    Overwrite,
    /// Only where the whole cell is empty
    Mix,
    /// Only where each field is empty
    MixFields,
}

impl Block {
    pub fn new(a: (usize, usize), b: (usize, usize)) -> Self {
        Self {
            top: a.0.min(b.0),
            bottom: a.0.max(b.0),
            left: a.1.min(b.1),
            right: a.1.max(b.1),
        }
    }
    pub fn contains(&self, row: usize, channel: usize) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&channel)
    }
    pub fn copy(&self, p: &Pattern) -> Clip {
        p.iter()
            .take(self.bottom + 1)
            .skip(self.top)
            .map(|r| r[self.left..=self.right].to_vec())
            .collect()
    }
    pub fn each(&self, p: &mut Pattern, mut f: impl FnMut(&mut Cell)) {
        for row in p.iter_mut().take(self.bottom + 1).skip(self.top) {
            row[self.left..=self.right].iter_mut().for_each(&mut f);
        }
    }
    pub fn clear(&self, p: &mut Pattern) {
        self.each(p, |c| *c = Cell::default());
    }
    pub fn transpose(&self, p: &mut Pattern, by: i32) {
        self.each(p, |c| c.note = c.note.map(|n| shift(n, by)));
    }
    /// Interpolate between the first and last value in each channel.
    fn slide(
        &self,
        p: &mut Pattern,
        get: impl Fn(&Cell) -> Option<i32>,
        set: impl Fn(&mut Cell, i32),
    ) {
        let bottom = self.bottom.min(p.len() - 1);
        for ch in self.left..=self.right {
            let (Some(a), Some(b)) = (get(&p[self.top][ch]), get(&p[bottom][ch])) else {
                continue;
            };
            let span = (bottom - self.top).max(1) as i32;
            for (i, row) in p[self.top..=bottom].iter_mut().enumerate() {
                set(&mut row[ch], a + (b - a) * i as i32 / span);
            }
        }
    }
    pub fn slide_volume(&self, p: &mut Pattern) {
        // Volumes and pannings each slide among themselves.
        for base in [0, 128] {
            self.slide(
                p,
                |c| {
                    c.volume
                        .map(|v| v as i32 - base)
                        .filter(|v| (0..=64).contains(v))
                },
                |c, v| c.volume = Some((v + base) as u8),
            );
        }
    }
    pub fn slide_effect(&self, p: &mut Pattern) {
        for ch in self.left..=self.right {
            let effect = p[self.top][ch].effect;
            let one = Self {
                left: ch,
                right: ch,
                ..*self
            };
            if effect != 0 {
                one.slide(
                    p,
                    |c| (c.effect == effect).then_some(c.param as i32),
                    |c, v| (c.effect, c.param) = (effect, v as u8),
                );
            }
        }
    }
    /// Slide to each note from the one before it, unless its instrument changes
    /// or it has another effect. One row is taken to follow a note. A slide
    /// goes on over the empty rows below for as long as it needs, at `speed`
    /// ticks a row. Returns how many notes slide.
    pub fn glide(&self, p: &mut Pattern, param: u8, speed: u8) -> usize {
        let mut count = 0;
        let rows = p.len();
        let played = |c: &Cell| c.note.filter(|&n| n < 120);
        for ch in self.left..=self.right {
            // The last note and its instrument, where 0 is not known
            let mut before = None;
            if self.top == self.bottom {
                let above = p[..self.top].iter().rev().find_map(|r| played(&r[ch]));
                before = Some((above.unwrap_or(60), 0));
            }
            for row in self.top..=self.bottom.min(rows - 1) {
                let c = &mut p[row][ch];
                let Some(note) = c.note else { continue };
                if note >= 120 {
                    before = None;
                    continue;
                }
                let last = before;
                let old = last.map_or(0, |(_, i)| i);
                let number = c.instrument;
                before = Some((note, if number != 0 { number } else { old }));
                let same = old == 0 || number == 0 || old == number;
                let Some((from, _)) = last.filter(|_| same && matches!(c.effect, 0 | 7)) else {
                    continue;
                };
                // An instrument here would change to the new octave's own
                // sample, and start it again at the wrong pitch.
                c.instrument = 0;
                (c.effect, c.param) = (7, param);
                count += 1;
                // A tick moves by sixteenths of a semitone, except the first.
                let ticks = (from.abs_diff(note) as usize * 16).div_ceil(param.max(1) as usize);
                let more = ticks.div_ceil(speed.max(2) as usize - 1).max(1) - 1;
                for r in p.iter_mut().skip(row + 1).take(more) {
                    if r[ch].note.is_some() {
                        break;
                    }
                    if matches!(r[ch].effect, 0 | 7) {
                        (r[ch].effect, r[ch].param) = (7, param)
                    }
                }
            }
        }
        count
    }
    pub fn double(&self, p: &mut Pattern) {
        let clip = self.copy(p);
        self.clear(p);
        for (i, row) in clip.iter().enumerate() {
            if self.top + i * 2 <= self.bottom.min(p.len() - 1) {
                p[self.top + i * 2][self.left..=self.right].copy_from_slice(row);
            }
        }
    }
    pub fn halve(&self, p: &mut Pattern) {
        let clip = self.copy(p);
        self.clear(p);
        for (i, row) in clip.iter().step_by(2).enumerate() {
            p[self.top + i][self.left..=self.right].copy_from_slice(row);
        }
    }
    /// Exchange with an equal block. They may not overlap or leave the pattern.
    pub fn swap(&self, p: &mut Pattern, row: usize, channel: usize) -> bool {
        let (h, w) = (self.bottom - self.top, self.right - self.left);
        let to = Self {
            top: row,
            bottom: row + h,
            left: channel,
            right: channel + w,
        };
        let apart = to.top > self.bottom
            || to.bottom < self.top
            || to.left > self.right
            || to.right < self.left;
        if !apart || to.bottom >= p.len() || self.bottom >= p.len() || to.right > 63 {
            return false;
        }
        let (a, b) = (self.copy(p), to.copy(p));
        paste(p, &b, self.top, self.left, Paste::Overwrite);
        paste(p, &a, row, channel, Paste::Overwrite);
        true
    }
}

pub fn shift(note: u8, by: i32) -> u8 {
    if note < 120 {
        (note as i32 + by).clamp(0, 119) as u8
    } else {
        note
    }
}

pub fn paste(p: &mut Pattern, clip: &Clip, row: usize, channel: usize, mode: Paste) {
    if mode == Paste::Insert
        && let Some(width) = clip.first().map(Vec::len)
    {
        for _ in 0..clip.len().min(p.len() - row) {
            insert(p, row, channel, (channel + width - 1).min(63));
        }
    }
    for (dst, src) in p.iter_mut().skip(row).zip(clip) {
        for (d, s) in dst[channel..].iter_mut().zip(src) {
            match mode {
                Paste::Insert | Paste::Overwrite => *d = *s,
                Paste::Mix => {
                    if d.is_empty() {
                        *d = *s
                    }
                }
                Paste::MixFields => {
                    d.note = d.note.or(s.note);
                    d.volume = d.volume.or(s.volume);
                    if d.instrument == 0 {
                        d.instrument = s.instrument
                    }
                    if d.effect == 0 && d.param == 0 {
                        (d.effect, d.param) = (s.effect, s.param)
                    }
                }
            }
        }
    }
}
pub fn insert(p: &mut Pattern, row: usize, left: usize, right: usize) {
    for r in (row + 1..p.len()).rev() {
        let above = p[r - 1];
        p[r][left..=right].copy_from_slice(&above[left..=right]);
    }
    p[row][left..=right].fill(Cell::default());
}
pub fn delete(p: &mut Pattern, row: usize, left: usize, right: usize) {
    for r in row + 1..p.len() {
        let below = p[r];
        p[r - 1][left..=right].copy_from_slice(&below[left..=right]);
    }
    p.last_mut().unwrap()[left..=right].fill(Cell::default());
}
pub fn set_rows(p: &mut Pattern, rows: usize) {
    p.resize(rows.clamp(1, MAX_ROWS), [Cell::default(); 64]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(n: u8) -> Cell {
        Cell {
            note: Some(n),
            ..Default::default()
        }
    }
    fn column(p: &Pattern, ch: usize) -> Vec<u8> {
        p.iter().map(|r| r[ch].note.unwrap_or(200)).collect()
    }
    fn pattern() -> Pattern {
        (0..8)
            .map(|r| {
                let mut row = [Cell::default(); 64];
                row[1] = note(r + 10);
                row
            })
            .collect()
    }
    const B: Block = Block {
        top: 2,
        bottom: 5,
        left: 1,
        right: 1,
    };

    #[test]
    fn glides_join_notes_of_one_instrument() {
        let mut p = pattern();
        let set = [(1, 0), (1, 0), (2, 0), (2, 4), (0, 0)];
        for (row, (instrument, effect)) in p.iter_mut().zip(set) {
            (row[1].instrument, row[1].effect) = (instrument, effect);
        }
        p[5][1].note = Some(255);
        let all = Block::new((0, 1), (7, 1));
        // Not the first, a new instrument, another effect or after a note off
        assert_eq!(all.glide(&mut p, 9, 6), 3);
        let effects: Vec<_> = p.iter().map(|r| (r[1].effect, r[1].instrument)).collect();
        let expected = [
            (0, 1),
            (7, 0),
            (0, 2),
            (4, 2),
            (7, 0),
            (0, 0),
            (0, 0),
            (7, 0),
        ];
        assert_eq!(effects, expected);
        assert_eq!(p[1][1].param, 9);
        assert_eq!(Block::new((6, 1), (6, 1)).glide(&mut p, 9, 6), 1);
        // An octave at a semitone a tick takes three rows of five ticks. It
        // leaves other effects alone and stops at the next note.
        let mut p = vec![[Cell::default(); 64]; 9];
        for (row, n) in [(0, 60), (1, 72), (6, 60), (8, 62)] {
            p[row][0].note = Some(n)
        }
        p[3][0].effect = 4;
        assert_eq!(Block::new((0, 0), (8, 0)).glide(&mut p, 16, 6), 3);
        let effects: Vec<_> = p.iter().map(|r| r[0].effect).collect();
        assert_eq!(effects, [0, 7, 7, 4, 0, 0, 7, 7, 7]);
    }
    #[test]
    fn lengths_double_halve_and_swap() {
        let mut p = pattern();
        B.double(&mut p);
        assert_eq!(column(&p, 1), [10, 11, 12, 200, 13, 200, 16, 17]);
        B.halve(&mut p);
        assert_eq!(column(&p, 1), [10, 11, 12, 13, 200, 200, 16, 17]);
        assert!(!B.swap(&mut p, 4, 1));
        assert!(!B.swap(&mut p, 5, 3));
        assert!(B.swap(&mut p, 0, 63));
        assert_eq!(column(&p, 63)[..4], [12, 13, 200, 200]);
        assert_eq!(column(&p, 1)[2..6], [200; 4]);
    }
    #[test]
    fn paste_modes() {
        let clip = B.copy(&pattern());
        let mut p = pattern();
        paste(&mut p, &clip, 6, 1, Paste::Overwrite);
        assert_eq!(column(&p, 1), [10, 11, 12, 13, 14, 15, 12, 13]);
        let mut p = pattern();
        paste(&mut p, &clip, 1, 1, Paste::Insert);
        assert_eq!(column(&p, 1), [10, 12, 13, 14, 15, 11, 12, 13]);
        let mut p = pattern();
        p[0][1] = Cell {
            effect: 4,
            ..Default::default()
        };
        paste(&mut p, &clip, 0, 1, Paste::Mix);
        assert_eq!(column(&p, 1)[..2], [200, 11]);
        paste(&mut p, &clip, 0, 1, Paste::MixFields);
        assert_eq!((p[0][1].note, p[0][1].effect), (Some(12), 4));
        delete(&mut p, 0, 1, 1);
        assert_eq!(column(&p, 1), [11, 12, 13, 14, 15, 16, 17, 200]);
    }
    #[test]
    fn slides_and_transposition() {
        let mut p = pattern();
        p[2][1].volume = Some(0);
        p[5][1].volume = Some(60);
        p[2][1].effect = 24;
        (p[5][1].effect, p[5][1].param) = (24, 255);
        B.slide_volume(&mut p);
        B.slide_effect(&mut p);
        assert_eq!((p[3][1].volume, p[4][1].volume), (Some(20), Some(40)));
        assert_eq!((p[3][1].effect, p[3][1].param), (24, 85));
        p[2][1].note = Some(255);
        p[3][1].note = Some(119);
        B.transpose(&mut p, 12);
        assert_eq!(column(&p, 1)[2..5], [255, 119, 26]);
    }
}
