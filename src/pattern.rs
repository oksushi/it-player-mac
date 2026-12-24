// The pattern editor (F2). Keys follow IT.TXT section 2.2.
use crate::{
    app::{App, Ask},
    block::{self, Block, Clip, Paste},
    input::{Key, SHIFT, code},
    song::{Cell, Pattern},
};
use std::sync::Arc;

pub const LINES: usize = 34;
/// Width of a channel and how many fit, from the fullest view to the narrowest.
pub const VIEWS: [(usize, usize); 4] = [(14, 5), (11, 6), (8, 9), (4, 18)];
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Off,
    Overwrite,
    Mix,
}
pub struct Editor {
    pub pattern: usize,
    pub row: usize,
    pub channel: usize,
    /// note, octave, instrument x2, volume x2, effect, value x2
    pub column: usize,
    pub top: usize,
    pub left: usize,
    pub octave: u8,
    pub skip: usize,
    /// What a new note is filled in with
    pub last: Cell,
    pub mask: u8,
    pub panning: bool,
    pub mark: Option<[(usize, usize); 2]>,
    pub anchor: Option<(usize, usize)>,
    pub clip: Clip,
    pub view: usize,
    pub follow: bool,
    pub template: Template,
    pub multi: u64,
    pub play_mark: Option<(usize, usize)>,
    pub stored: Option<Arc<Pattern>>,
    /// The last Alt key, for commands that do more when pressed twice
    pub again: u8,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            pattern: 0,
            row: 0,
            channel: 0,
            column: 0,
            top: 0,
            left: 0,
            octave: 4,
            skip: 1,
            last: Cell::default(),
            mask: 7,
            panning: false,
            mark: None,
            anchor: None,
            clip: vec![],
            view: 0,
            follow: true,
            template: Template::Off,
            multi: 0,
            play_mark: None,
            stored: None,
            again: 0,
        }
    }
}
impl Editor {
    pub fn block(&self) -> Option<Block> {
        self.mark.map(|[a, b]| Block::new(a, b))
    }
    /// Keep the cursor inside the pattern and on the screen.
    pub fn settle(&mut self, rows: usize, centre: bool) {
        self.row = self.row.min(rows - 1);
        self.channel = self.channel.min(63);
        let last = rows.saturating_sub(LINES);
        self.top = if centre {
            self.row.saturating_sub(LINES / 2).min(last)
        } else {
            self.top
                .clamp(self.row.saturating_sub(LINES - 1), self.row)
                .min(last)
        };
        let fit = VIEWS[self.view].1;
        self.left = self
            .left
            .clamp(self.channel.saturating_sub(fit - 1), self.channel)
            .min(64 - fit);
    }
}
fn tens(v: u8, first: bool, d: u8) -> u8 {
    if first {
        d * 10 + v % 10
    } else {
        v / 10 * 10 + d
    }
}

impl App {
    fn cell(&self) -> Cell {
        let e = &self.editor;
        self.song.cell(e.pattern, e.row, e.channel)
    }
    fn put(&mut self, f: impl FnOnce(&mut Cell)) {
        let (p, r, c) = (self.editor.pattern, self.editor.row, self.editor.channel);
        self.edit(0, |s| f(&mut s.pattern_mut(p)[r][c]));
    }
    fn on_pattern(&mut self, f: impl FnOnce(&mut Pattern)) {
        let p = self.editor.pattern;
        self.edit(0, |s| f(s.pattern_mut(p)));
    }
    fn on_block(&mut self, f: impl FnOnce(&Block, &mut Pattern)) {
        match self.editor.block() {
            Some(b) if b.top < self.song.rows(self.editor.pattern) => self.on_pattern(|p| f(&b, p)),
            _ => self.say("No block is marked. Use Alt-B and Alt-E, Shift-arrows or drag."),
        }
    }
    /// The marked block, or just the cell under the cursor.
    fn on_block_or_cell(&mut self, f: impl FnOnce(&Block, &mut Pattern)) {
        let e = &self.editor;
        let b = e
            .block()
            .unwrap_or(Block::new((e.row, e.channel), (e.row, e.channel)));
        self.on_pattern(|p| f(&b, p));
    }
    fn advance(&mut self) {
        if self.following() {
            return;
        }
        let e = &mut self.editor;
        let by = if e.skip == 0 && e.template != Template::Off {
            e.clip.len()
        } else {
            e.skip
        };
        e.row = (e.row + by).min(self.song.rows(e.pattern) - 1);
    }
    /// The song is playing and the cursor is moving with it.
    pub fn following(&self) -> bool {
        self.editor.follow && self.playing()
    }
    pub fn show_pattern(&mut self, pattern: usize) {
        self.editor.pattern = pattern.min(199);
        self.settle();
    }
    pub fn settle(&mut self) {
        let centre = self.following();
        let rows = self.song.rows(self.editor.pattern);
        self.editor.settle(rows, centre);
    }
    pub fn enter_note(&mut self, note: u8, velocity: Option<u8>, code: u16) {
        let number = self.current();
        let e = &self.editor;
        let (mask, last, row, channel) = (e.mask, e.last, e.row, e.channel);
        let first = e.clip.first().and_then(|r| r[0].note).filter(|&n| n < 120);
        if note < 120
            && e.template != Template::Off
            && let Some(first) = first
        {
            let mut clip = e.clip.clone();
            for c in clip.iter_mut().flatten() {
                c.note = c.note.map(|n| block::shift(n, note as i32 - first as i32));
            }
            let mode = if e.template == Template::Mix {
                Paste::MixFields
            } else {
                Paste::Overwrite
            };
            self.on_pattern(|p| block::paste(p, &clip, row, channel, mode));
        } else {
            self.put(|c| {
                c.note = Some(note);
                if note < 120 {
                    if mask & 1 != 0 {
                        c.instrument = number
                    }
                    if velocity.is_some() {
                        c.volume = velocity
                    } else if mask & 2 != 0 {
                        c.volume = last.volume
                    }
                    if mask & 4 != 0 {
                        (c.effect, c.param) = (last.effect, last.param)
                    }
                }
            });
        }
        self.editor.last.note = Some(note);
        self.play_cell(row, channel, code);
        let e = &mut self.editor;
        if e.multi >> channel & 1 != 0 {
            let next = (channel + 1..64).chain(0..=channel);
            e.channel = next
                .into_iter()
                .find(|&c| e.multi >> c & 1 != 0)
                .unwrap_or(channel);
            if e.channel <= channel {
                self.advance()
            }
        } else {
            self.advance()
        }
    }
    /// Until the key with this code comes up again.
    fn play_cell(&mut self, row: usize, channel: usize, code: u16) {
        let c = self.song.cell(self.editor.pattern, row, channel);
        if let Some(note) = c.note {
            let number = if c.instrument != 0 {
                c.instrument
            } else {
                self.current()
            };
            let volume = c.volume.filter(|&v| v <= 64).unwrap_or(255);
            let n = crate::player::Note {
                channel: channel as u8,
                note,
                number,
                volume,
                sample: false,
                glide: 0,
            };
            if note < 120 {
                self.hold(code, n)
            } else {
                self.sound(n)
            }
        }
    }

    pub fn pattern_key(&mut self, k: &Key) {
        let again = std::mem::replace(&mut self.editor.again, 0);
        if k.alt() && self.pattern_alt(k, again) || k.ctrl() && self.pattern_ctrl(k) {
            self.settle();
            return;
        }
        if k.alt() || k.ctrl() {
            return;
        }
        if !self.pattern_move(k) {
            self.pattern_type(k);
        }
        self.settle();
    }
    fn pattern_ctrl(&mut self, k: &Key) -> bool {
        let rows = self.song.rows(self.editor.pattern);
        match k.code {
            code::PAGE_UP => self.editor.row = 0,
            code::PAGE_DOWN => self.editor.row = rows - 1,
            code::HOME => self.editor.row = self.editor.row.saturating_sub(1),
            code::END => self.editor.row += 1,
            code::PAD_PLUS | code::PAD_MINUS => self.next_order(k.code == code::PAD_PLUS),
            _ => match k.lower() {
                b'f' => {
                    self.editor.follow ^= true;
                    let on = self.editor.follow;
                    self.say(if on {
                        "The cursor follows playback. Notes are recorded as you play."
                    } else {
                        "The cursor stays where you put it."
                    });
                }
                b'=' | b'+' => self.next_order(true),
                b'-' => self.next_order(false),
                _ => return false,
            },
        }
        true
    }
    fn next_order(&mut self, forward: bool) {
        let here = self.order_of(self.editor.pattern).unwrap_or(self.order);
        let found = if forward {
            (here + 1..self.song.orders.len()).find(|&i| self.song.orders[i] < 200)
        } else {
            (0..here).rev().find(|&i| self.song.orders[i] < 200)
        };
        if let Some(i) = found {
            self.order = i;
            self.show_pattern(self.song.orders[i] as usize);
        }
    }
    fn pattern_move(&mut self, k: &Key) -> bool {
        let rows = self.song.rows(self.editor.pattern);
        let page = (self.song.head[31] as usize).clamp(1, 64);
        let start = (self.editor.row, self.editor.channel);
        let e = &mut self.editor;
        let shift = k.shift();
        let step = e.skip.max(1);
        match k.code {
            code::UP => e.row = e.row.saturating_sub(step),
            code::DOWN => e.row = (e.row + step).min(rows - 1),
            code::PAGE_UP => {
                e.row = if e.row + 1 == rows && !rows.is_multiple_of(page) {
                    e.row / page * page
                } else {
                    e.row.saturating_sub(page)
                }
            }
            code::PAGE_DOWN => e.row = (e.row + page).min(rows - 1),
            code::HOME => match (e.column, e.channel) {
                (0, 0) => e.row = 0,
                (0, _) => e.channel = 0,
                _ => e.column = 0,
            },
            code::END => match (e.column, e.channel) {
                (8, 63) => e.row = rows - 1,
                (8, _) => e.channel = 63,
                _ => e.column = 8,
            },
            code::LEFT if shift => e.channel = e.channel.saturating_sub(1),
            code::RIGHT if shift => e.channel = (e.channel + 1).min(63),
            code::LEFT => {
                if e.column > 0 {
                    e.column -= 1
                } else if e.channel > 0 {
                    (e.channel, e.column) = (e.channel - 1, 8)
                }
            }
            code::RIGHT => {
                if e.column < 8 {
                    e.column += 1
                } else if e.channel < 63 {
                    (e.channel, e.column) = (e.channel + 1, 0)
                }
            }
            code::TAB => {
                if !shift {
                    e.channel = (e.channel + 1).min(63)
                } else if e.column == 0 {
                    e.channel = e.channel.saturating_sub(1)
                }
                e.column = 0;
                return true;
            }
            _ => return false,
        }
        if shift {
            let a = *e.anchor.get_or_insert(start);
            e.mark = Some([a, (e.row, e.channel)]);
        } else {
            e.anchor = None
        }
        true
    }
    fn pattern_type(&mut self, k: &Key) {
        let (row, channel, column) = (self.editor.row, self.editor.channel, self.editor.column);
        let pattern = self.editor.pattern;
        match k.code {
            code::BACKSPACE if k.shift() => {
                self.on_pattern(|p| block::insert(p, row, channel, channel));
                return;
            }
            code::INSERT => {
                self.on_pattern(|p| block::insert(p, row, channel, channel));
                return;
            }
            code::BACKSPACE | code::DELETE => {
                self.on_pattern(|p| block::delete(p, row, channel, channel));
                return;
            }
            code::PAD_PLUS | code::PAD_MINUS => {
                let by = if k.shift() { 4 } else { 1 };
                let to = if k.code == code::PAD_PLUS {
                    (pattern + by).min(199)
                } else {
                    pattern.saturating_sub(by)
                };
                self.show_pattern(to);
                return;
            }
            code::PAD_TIMES => {
                self.editor.octave = (self.editor.octave + 1).min(8);
                return;
            }
            code::PAD_DIVIDE => {
                self.editor.octave = self.editor.octave.saturating_sub(1);
                return;
            }
            _ if k.enter() => {
                let c = self.cell();
                if c.note.is_some_and(|n| n < 120) {
                    self.editor.last.note = c.note
                }
                if c.instrument != 0 {
                    self.set_current(c.instrument)
                }
                self.editor.last.volume = c.volume;
                (self.editor.last.effect, self.editor.last.param) = (c.effect, c.param);
                self.say("Picked up the values under the cursor.");
                return;
            }
            _ => {}
        }
        // Characters that mean the same in every column
        match k.ch {
            b'=' | b'+' => {
                let by = if k.shift() { 4 } else { 1 };
                return self.show_pattern(pattern + by);
            }
            b'-' | b'_' => {
                let by = if k.shift() { 4 } else { 1 };
                return self.show_pattern(pattern.saturating_sub(by));
            }
            b'[' => {
                self.editor.octave = self.editor.octave.saturating_sub(1);
                return;
            }
            b']' => {
                self.editor.octave = (self.editor.octave + 1).min(8);
                return;
            }
            b'<' => return self.set_current(self.current().saturating_sub(1).max(1)),
            b'>' => return self.set_current((self.current() + 1).min(99)),
            b',' => {
                let bit = match column {
                    2 | 3 => 1,
                    4 | 5 => 2,
                    6.. => 4,
                    _ => 0,
                };
                self.editor.mask ^= bit;
                return;
            }
            _ => {}
        }
        if k.repeat && column == 0 && k.code != code::SPACE && k.ch != b'.' {
            return;
        }
        let last = self.editor.last;
        let mask = self.editor.mask;
        let number = self.current();
        let c = self.cell();
        match column {
            0 => {
                if let Some(n) = k.note(self.editor.octave) {
                    return self.enter_note(n, None, k.code);
                }
                match k.ch {
                    b'1' => self.enter_note(254, None, k.code),
                    b'`' => self.enter_note(255, None, k.code),
                    b'~' => self.enter_note(253, None, k.code),
                    b' ' => {
                        if let Some(n) = last.note {
                            self.enter_note(n, None, k.code)
                        } else {
                            self.advance()
                        }
                    }
                    b'.' => {
                        self.put(|c| {
                            c.note = None;
                            if mask & 1 != 0 {
                                c.instrument = 0
                            }
                            if mask & 2 != 0 {
                                c.volume = None
                            }
                            if mask & 4 != 0 {
                                (c.effect, c.param) = (0, 0)
                            }
                        });
                        self.advance()
                    }
                    b'4' => {
                        self.play_cell(row, channel, k.code);
                        self.advance()
                    }
                    b'8' => {
                        for ch in 0..64 {
                            if self.mask() >> ch & 1 == 0 {
                                self.play_cell(row, ch, k.code)
                            }
                        }
                        self.advance()
                    }
                    _ => {}
                }
            }
            1 => {
                if let Some(d) = k.digit()
                    && let Some(n) = c.note.filter(|&n| n < 120)
                {
                    self.put(|c| c.note = Some(d * 12 + n % 12));
                    self.play_cell(row, channel, k.code);
                    self.advance()
                } else if k.ch == b'.' {
                    self.put(|c| c.note = None);
                    self.advance()
                }
            }
            2 | 3 => {
                if let Some(d) = k.digit() {
                    let v = tens(c.instrument.min(99), column == 2, d);
                    self.put(|c| c.instrument = v);
                    if v != 0 {
                        self.set_current(v)
                    }
                    self.pair(2)
                } else if k.ch == b'.' || k.ch == b' ' {
                    let v = if k.ch == b' ' { number } else { 0 };
                    self.put(|c| c.instrument = v);
                    self.advance()
                }
            }
            4 | 5 => self.type_volume(k, c, last),
            6 => {
                let v = match k.lower() {
                    a @ b'a'..=b'z' => (a - b'a' + 1, c.param),
                    b'.' => (0, 0),
                    b' ' => (last.effect, last.param),
                    _ => return,
                };
                self.put(|c| (c.effect, c.param) = v);
                self.editor.last.effect = v.0;
                self.editor.last.param = v.1;
                self.advance()
            }
            _ => {
                if let Some(d) = k.hex() {
                    let v = if column == 7 {
                        d << 4 | c.param & 15
                    } else {
                        c.param & 0xF0 | d
                    };
                    self.put(|c| c.param = v);
                    (self.editor.last.effect, self.editor.last.param) = (c.effect, v);
                    self.pair(7)
                } else if k.ch == b'.' || k.ch == b' ' {
                    let v = if k.ch == b' ' { last.param } else { 0 };
                    self.put(|c| c.param = v);
                    self.advance()
                }
            }
        }
    }
    /// After the first digit go to the second, and after that to the next row.
    fn pair(&mut self, first: usize) {
        if self.editor.column == first {
            self.editor.column += 1
        } else {
            self.editor.column = first;
            self.advance()
        }
    }
    fn type_volume(&mut self, k: &Key, c: Cell, last: Cell) {
        // Effects in this column are ten values each, A to H.
        const EFFECT: [u8; 8] = [65, 75, 85, 95, 105, 115, 193, 203];
        let first = self.editor.column == 4;
        let old = c.volume.unwrap_or(0);
        if k.ch == b'`' {
            self.editor.panning ^= true;
            let on = self.editor.panning;
            return self.say(if on {
                "The volume column now takes panning, 0 to 64."
            } else {
                "The volume column now takes volumes, 0 to 64."
            });
        }
        let v = if let Some(d) = k.digit() {
            let group = EFFECT.iter().find(|&&b| (b..b + 10).contains(&old));
            if !first && let Some(b) = group {
                Some(b + d)
            } else {
                let panning = if first || c.volume.is_none() {
                    self.editor.panning
                } else {
                    old >= 128
                };
                let level = if group.is_some() { 0 } else { old & 127 };
                Some(tens(level.min(99), first, d).min(64) + if panning { 128 } else { 0 })
            }
        } else if first && let a @ b'a'..=b'h' = k.lower() {
            let digit = EFFECT
                .iter()
                .find(|&&b| (b..b + 10).contains(&old))
                .map_or(0, |b| old - b);
            Some(EFFECT[(a - b'a') as usize] + digit)
        } else {
            match k.ch {
                b'.' => {
                    self.put(|c| c.volume = None);
                    self.editor.last.volume = None;
                }
                b' ' => self.put(|c| c.volume = last.volume),
                _ => return,
            }
            return self.advance();
        };
        self.put(|c| c.volume = v);
        self.editor.last.volume = v;
        self.pair(4)
    }

    fn pattern_alt(&mut self, k: &Key, again: u8) -> bool {
        let (row, channel, pattern) = (self.editor.row, self.editor.channel, self.editor.pattern);
        let rows = self.song.rows(pattern);
        let number = self.current();
        let volume = self.editor.last.volume;
        let octave = if k.mods & SHIFT != 0 { 12 } else { 1 };
        match k.code {
            code::LEFT => self.editor.channel = channel.saturating_sub(1),
            code::RIGHT => self.editor.channel = (channel + 1).min(63),
            code::UP | code::DOWN => {
                let e = &mut self.editor;
                e.top = if k.code == code::UP {
                    e.top.saturating_sub(1)
                } else {
                    (e.top + 1).min(rows.saturating_sub(LINES))
                };
                e.row = e.row.clamp(e.top, e.top + LINES - 1);
            }
            code::INSERT => self.on_pattern(|p| block::insert(p, row, 0, 63)),
            code::DELETE => self.on_pattern(|p| block::delete(p, row, 0, 63)),
            code::BACKSPACE if k.shift() => self.on_pattern(|p| block::insert(p, row, 0, 63)),
            code::BACKSPACE => match self.editor.stored.clone() {
                Some(stored) => {
                    self.on_pattern(|p| *p = stored.to_vec());
                    self.say("Restored the stored pattern.")
                }
                None => self.say("No pattern is stored. Alt-Enter stores one."),
            },
            _ if k.enter() => {
                let mut song = self.song.clone();
                song.pattern_mut(pattern);
                self.editor.stored = Some(song.patterns[pattern].clone());
                self.say("Stored this pattern. Alt-Backspace restores it.")
            }
            _ => {
                let ch = k.lower();
                self.editor.again = ch;
                let twice = again == ch;
                match ch {
                    b'0'..=b'9' => {
                        self.editor.skip = (ch - b'0') as usize;
                        let text = format!("The cursor moves {} rows after each entry.", ch - b'0');
                        self.say(text)
                    }
                    b'b' => {
                        let end = self.editor.mark.map_or((row, channel), |[_, b]| b);
                        self.editor.mark =
                            Some([(row, channel), (end.0.max(row), end.1.max(channel))]);
                    }
                    b'e' => {
                        let start = self.editor.mark.map_or((row, channel), |[a, _]| a);
                        self.editor.mark =
                            Some([(start.0.min(row), start.1.min(channel)), (row, channel)]);
                    }
                    b'l' => {
                        self.editor.mark = Some(if twice {
                            [(0, 0), (rows - 1, 63)]
                        } else {
                            [(0, channel), (rows - 1, channel)]
                        })
                    }
                    b'd' => {
                        let size = match self.editor.block() {
                            Some(b) if twice => (b.bottom + 1 - b.top) * 2,
                            _ => (self.song.head[31] as usize).clamp(1, 64),
                        };
                        let start = row / size.min(rows).max(1) * size;
                        let start = if twice {
                            self.editor.block().map_or(start, |b| b.top)
                        } else {
                            start
                        };
                        self.editor.mark = Some([
                            (start, channel),
                            ((start + size - 1).min(rows - 1), channel),
                        ]);
                    }
                    b'u' => {
                        if self.editor.mark.take().is_none() {
                            self.editor.clip = vec![]
                        }
                    }
                    b'c' => self.copy_block(false),
                    b'z' => self.copy_block(true),
                    b'p' => self.paste_block(Paste::Insert),
                    b'o' => self.paste_block(Paste::Overwrite),
                    b'm' if twice => self.paste_block(Paste::MixFields),
                    b'm' => self.paste_block(Paste::Mix),
                    b'q' => self.on_block_or_cell(|b, p| b.transpose(p, octave)),
                    b'a' => self.on_block_or_cell(|b, p| b.transpose(p, -octave)),
                    b's' => self.on_block_or_cell(|b, p| {
                        b.each(p, |c| {
                            if c.instrument != 0 {
                                c.instrument = number
                            }
                        })
                    }),
                    b'v' => {
                        self.on_block_or_cell(|b, p| {
                            b.each(p, |c| {
                                if c.note.is_some() || c.instrument != 0 || c.volume.is_some() {
                                    c.volume = volume
                                }
                            })
                        });
                    }
                    b'w' => self.on_block(|b, p| {
                        b.each(p, |c| {
                            if c.note.is_none() && c.instrument == 0 {
                                c.volume = None
                            }
                        })
                    }),
                    b'k' if twice => self.on_block(|b, p| b.each(p, |c| c.volume = None)),
                    b'k' => self.on_block(|b, p| b.slide_volume(p)),
                    b'x' if twice => {
                        self.on_block(|b, p| b.each(p, |c| (c.effect, c.param) = (0, 0)))
                    }
                    b'x' => self.on_block(|b, p| b.slide_effect(p)),
                    b'j' => {
                        if self.editor.mark.is_some() {
                            self.number("Block volume, percent (0-200)", "100", Ask::BlockVolume)
                        } else {
                            self.say("Mark a block first.")
                        }
                    }
                    b'f' => self.on_block(|b, p| b.double(p)),
                    b'g' => self.on_block(|b, p| b.halve(p)),
                    b'y' => {
                        let mut ok = true;
                        self.on_block(|b, p| ok = b.swap(p, row, channel));
                        if !ok {
                            self.say("The two blocks must fit and may not overlap.")
                        }
                    }
                    b'i' => {
                        self.editor.template = match self.editor.template {
                            Template::Off => Template::Overwrite,
                            Template::Overwrite => Template::Mix,
                            Template::Mix => Template::Off,
                        };
                        self.say(match self.editor.template {
                            Template::Off => "Template off.",
                            Template::Overwrite => {
                                "Template: each note places the clipboard, transposed to match."
                            }
                            Template::Mix => {
                                "Template: the clipboard fills only what is still empty."
                            }
                        })
                    }
                    b'n' => {
                        self.editor.multi ^= 1 << channel;
                        let on = self.editor.multi >> channel & 1 != 0;
                        self.say(if on {
                            "Notes now move on through the channels marked with a star."
                        } else {
                            "This channel is out of the multichannel group."
                        })
                    }
                    b'h' => self.glide_notes(),
                    b't' => self.editor.view = (self.editor.view + 1) % VIEWS.len(),
                    b'r' => self.editor.view = 0,
                    _ => return false,
                }
            }
        }
        true
    }
    /// Join the marked notes with Gxx, at the synthesizer's speed if it has one.
    fn glide_notes(&mut self) {
        let param = match self.synth.patch[crate::synth::at::GLIDE] {
            0 => 16,
            v => v,
        };
        let speed = self.song.head[50];
        let mut count = 0;
        self.on_block_or_cell(|b, p| count = b.glide(p, param, speed));
        self.say(match count {
            0 => "Mark notes that follow one another in a channel, then press Alt-H.".into(),
            1 => format!("One note now glides, with G{param:02X}."),
            n => format!("{n} notes now glide, with G{param:02X}."),
        })
    }
    pub fn copy_block(&mut self, cut: bool) {
        let p = self.editor.pattern;
        let Some(b) = self.editor.block() else {
            return self.say("No block is marked. Use Alt-B and Alt-E, Shift-arrows or drag.");
        };
        let mut song = self.song.clone();
        self.editor.clip = b.copy(song.pattern_mut(p));
        if cut {
            self.on_pattern(|p| b.clear(p))
        } else {
            self.say("Copied. Alt-P pastes, Alt-O overwrites and Alt-M mixes.")
        }
    }
    pub fn paste_block(&mut self, mode: Paste) {
        if self.editor.clip.is_empty() {
            return self.say("The clipboard is empty. Mark a block and press Alt-C.");
        }
        let clip = std::mem::take(&mut self.editor.clip);
        let (row, channel) = (self.editor.row, self.editor.channel);
        self.on_pattern(|p| block::paste(p, &clip, row, channel, mode));
        self.editor.clip = clip;
    }
    pub fn amplify_block(&mut self, percent: i64) {
        let song = self.song.clone();
        let instruments = song.instrument_mode();
        self.on_block(|b, p| {
            b.each(p, |c| {
                let level = match c.volume {
                    Some(v) if v <= 64 => v,
                    // A bare note plays at its sample's default volume.
                    None if c.instrument != 0 => {
                        let mut n = c.instrument as usize;
                        if instruments {
                            let note = c.note.filter(|&n| n < 120).unwrap_or(60) as usize;
                            n = song
                                .instruments
                                .get(n - 1)
                                .map_or(0, |v| v[0x41 + note * 2] as usize);
                        }
                        n.checked_sub(1)
                            .and_then(|i| song.samples.get(i))
                            .map_or(64, |s| s.head[19].min(64))
                    }
                    _ => return,
                };
                c.volume = Some((level as i64 * percent / 100).clamp(0, 64) as u8);
            })
        })
    }

    /// Which row, channel and column are under the mouse.
    pub fn pattern_at(&self, px: usize, py: usize) -> Option<(usize, usize, usize)> {
        let (x, y) = (px / 8, py / 8);
        let e = &self.editor;
        let (width, fit) = VIEWS[e.view];
        if x < 4 || !(13..13 + LINES).contains(&y) {
            return None;
        }
        let row = e.top + y - 13;
        let channel = (x - 4) / width;
        if row >= self.song.rows(e.pattern) || channel >= fit {
            return None;
        }
        let within = (x - 4) % width;
        let column = (0..9)
            .rev()
            .find(|&c| crate::views::offset(e.view, c, e.column).is_some_and(|o| o <= within))
            .unwrap_or(0);
        Some((row, e.left + channel, column))
    }
    pub fn pattern_click(&mut self, px: usize, py: usize, drag: bool) {
        let Some((row, channel, column)) = self.pattern_at(px, py) else {
            return;
        };
        let e = &mut self.editor;
        let start = (e.row, e.channel);
        (e.row, e.channel) = (row, channel);
        if !drag {
            e.column = column;
            e.anchor = None;
        } else if e.anchor.is_some() || start != (row, channel) {
            let a = *e.anchor.get_or_insert(start);
            e.mark = Some([a, (row, channel)]);
        }
        self.settle();
    }
}
