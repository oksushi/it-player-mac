use crate::{
    app::{App, View, command},
    browser::{Browser, Kind, PAGE, Want},
    fields::note,
    song::{Cell, Song},
};
use font8x8::legacy::BASIC_LEGACY;
pub const W: usize = 640;
pub const H: usize = 400;
// IT_S.ASM PaletteDefs: camouflage, scaled from six-bit VGA primaries.
pub const COLORS: [u32; 16] = [
    0x000000, 0x7d5945, 0xb69679, 0xebebca, 0xb20055, 0xffff55, 0x459a49, 0x4d0c18, 0x205500,
    0x18752d, 0x399e75, 0xdfebe3, 0xa2a2a2, 0x8e1455, 0x59413d, 0x35312d,
];
pub struct Screen(pub Vec<u32>);
fn cell(c: Cell) -> String {
    let n = c.note.map(note).unwrap_or_else(|| "...".into());
    let ins = if c.instrument > 0 {
        format!("{:02}", c.instrument)
    } else {
        "..".into()
    };
    let fx = if (1..=26).contains(&c.effect) {
        format!("{}{:02X}", (64 + c.effect) as char, c.param)
    } else {
        "...".into()
    };
    format!("{n}{ins}{fx}")
}
// Continue the visible strip into neighbouring orders so an ordinary
// pattern boundary doesn't empty half the viewport and then refill it.
fn locate(song: &Song, mut order: usize, mut row: i32) -> Option<(usize, usize)> {
    loop {
        let pat = *song.orders.get(order)? as usize;
        let len = if pat == 254 { 0 } else { song.rows(pat) as i32 };
        if row < 0 {
            order = order.checked_sub(1)?;
            let prev = song.orders[order] as usize;
            if prev != 254 {
                row += song.rows(prev) as i32;
            }
        } else if row >= len {
            order += 1;
            row -= len;
        } else {
            return Some((pat, row as usize));
        }
    }
}
impl Screen {
    pub fn new() -> Self {
        Self(vec![0; W * H])
    }
    pub fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: usize) {
        for row in y..y + h {
            self.0[row * W + x..row * W + x + w].fill(COLORS[c])
        }
    }
    pub fn text(&mut self, x: usize, y: usize, c: usize, t: &str) {
        self.text_at(x, y * 8, c, t);
    }
    pub fn text_at(&mut self, x: usize, py: usize, c: usize, t: &str) {
        for (i, ch) in t.chars().take(80usize.saturating_sub(x)).enumerate() {
            let glyph = BASIC_LEGACY[if ch.is_ascii() { ch as usize } else { 63 }];
            for (dy, line) in glyph.into_iter().enumerate() {
                for dx in 0..8 {
                    if line & (1 << dx) != 0 {
                        self.0[(py + dy) * W + (x + i) * 8 + dx] = COLORS[c];
                    }
                }
            }
        }
    }
    pub fn panel(&mut self, x: usize, y: usize, w: usize, h: usize, bg: usize) {
        let (x, y, w, h) = (x * 8, y * 8, w * 8, h * 8);
        let (a, b) = if bg == 2 { (3, 1) } else { (1, 3) };
        self.rect(x, y, w, h, bg);
        self.rect(x, y, w, 1, a);
        self.rect(x, y, 1, h, a);
        self.rect(x + w - 1, y, 1, h, b);
        self.rect(x, y + h - 1, w, 1, b);
    }
    pub fn value(&mut self, x: usize, y: usize, width: usize, t: &str) {
        self.rect(x * 8 - 2, y * 8 - 1, width * 8 + 4, 10, 0);
        self.rect(x * 8 - 3, y * 8 - 2, width * 8 + 6, 1, 1);
        self.rect(x * 8 - 3, y * 8 - 2, 1, 12, 1);
        self.rect(x * 8 - 3, y * 8 + 9, width * 8 + 6, 1, 3);
        self.rect(x * 8 + width * 8 + 2, y * 8 - 2, 1, 12, 3);
        self.text(x, y, 5, &t.chars().take(width).collect::<String>());
    }
    pub fn draw(&mut self, a: &App) {
        let f = &a.frame;
        let s = &f.status;
        let song = &a.song;
        self.panel(0, 0, 80, 50, 2);
        self.text(
            12,
            0,
            0,
            "IT Player for Mac  /  Unofficial .IT player and tracker",
        );
        self.text(1, 2, 0, "Song Name");
        self.value(11, 2, 25, &song.title());
        self.text(1, 4, 0, "File Name");
        let mark = if a.modified() { "*" } else { "" };
        self.value(11, 4, 25, &format!("{mark}{}", song.file));
        // The editor shows its own place in the song, playback shows the sound's.
        let (order, pattern, row) = if a.view == View::Pattern && a.browser.is_none() {
            let e = &a.editor;
            (a.order_of(e.pattern), e.pattern, e.row)
        } else {
            (Some(s.order as usize), s.pattern as usize, s.row as usize)
        };
        let rows = song.rows(pattern);
        self.text(1, 6, 0, "    Order");
        let order = order.map_or("---".into(), |v| format!("{v:03}"));
        self.value(11, 6, 7, &format!("{order}/{:03}", song.orders.len()));
        self.text(20, 6, 0, "Pattern");
        self.value(
            28,
            6,
            7,
            &format!("{pattern:03}/{:03}", song.patterns.len()),
        );
        self.text(38, 6, 0, "Row");
        self.value(42, 6, 7, &format!("{row:03}/{rows:03}"));
        self.text(38, 2, 0, "Speed/Tempo");
        self.value(50, 2, 7, &format!("{:03}/{:03}", s.speed, s.tempo));
        self.text(38, 4, 0, "     Octave");
        self.value(50, 4, 1, &a.editor.octave.to_string());
        self.text(53, 4, 0, if song.instrument_mode() { "Ins" } else { "Smp" });
        self.value(57, 4, 2, &format!("{:02}", a.current()));
        self.text(51, 6, 0, "Time");
        self.value(
            56,
            6,
            6,
            &format!("{:03}:{:02}", f.seconds / 60, f.seconds % 60),
        );
        self.panel(63, 1, 17, 7, 0);
        for j in 0..2 {
            let mut last = 0;
            for i in 0..128 {
                let y = (22i32 + j as i32 * 26 - f.scope[j * 128 + i] as i32 * 12 / 32768) as usize;
                if i == 0 {
                    last = y
                }
                self.rect(
                    508 + i,
                    y.min(last),
                    1,
                    y.abs_diff(last) + 1,
                    if j == 0 { 5 } else { 10 },
                );
                last = y;
            }
        }
        self.rect(2, 65, 636, 10, 1);
        let msg = if !a.message.is_empty() {
            a.message.clone()
        } else if a.radio.on && (a.radio.waiting || a.view == View::Info) {
            a.radio.status()
        } else if let Some(w) = &song.warning {
            w.clone()
        } else if a.playing() {
            format!(
                "Playing, Order: {}/{}, Pattern: {}, Row: {}/{}, {} voices",
                s.order,
                song.orders.len(),
                s.pattern,
                s.row,
                song.rows(s.pattern as usize),
                s.voices
            )
        } else if a.view == View::Info {
            "Stopped.  F5 or Space plays the song.  F2 edits.  F9 loads.  R is radio.".into()
        } else {
            "Stopped.  F1 shows the keys for this screen.".into()
        };
        self.text(
            1,
            8,
            if a.message.is_empty() && song.warning.is_none() {
                3
            } else {
                5
            },
            &msg,
        );
        if let Some(b) = &a.browser {
            self.files(b)
        } else {
            match a.view {
                View::Info => self.playback(a),
                View::Pattern => self.pattern(a),
                View::Samples => self.samples(a),
                View::Instruments => self.instruments(a),
                View::Orders => self.orders(a),
                View::Vars => self.vars(a),
                View::Message => self.words(a),
                View::Midi => self.midi(a),
            }
        }
        for (i, (label, id)) in TABS.into_iter().enumerate() {
            let here = match a.view {
                View::Pattern => 2,
                View::Samples => 3,
                View::Instruments => 4,
                View::Orders => 11,
                View::Vars => 12,
                _ => 0,
            };
            let on = id == command::FUNCTION + here && a.browser.is_none();
            self.text(i * 8 + 1, 48, if on { 4 } else { 1 }, &label[..3]);
            self.text(i * 8 + 4, 48, if on { 4 } else { 0 }, &label[3..])
        }
        if a.help {
            self.panel(5, 10, 70, 37, 2);
            self.panel(6, 11, 68, 35, 0);
            let (title, lines) = crate::help::page(a.view);
            self.text(8, 12, 5, title);
            for (i, t) in lines.iter().enumerate() {
                self.text(8, 14 + i, 3, t)
            }
            if lines.len() < 20 {
                let y = 15 + lines.len();
                self.text(8, y, 5, "Everywhere");
                for (i, t) in crate::help::GENERAL.iter().enumerate() {
                    self.text(8, y + 2 + i, 3, t)
                }
            } else {
                self.text(8, 37, 5, "Everywhere");
                for (i, t) in crate::help::GENERAL.iter().take(7).enumerate() {
                    self.text(8, 38 + i, 3, t)
                }
            }
        }
        if let Some(d) = &a.dialog {
            let width = d.title.len().max(34) + 6;
            let x = (80 - width) / 2;
            self.panel(x, 21, width, 9, 2);
            self.panel(x + 1, 22, width - 2, 7, 2);
            self.text(x + 3, 24, 0, &d.title);
            if let Some(t) = &d.text {
                self.value(x + 3, 26, 10, t);
                if !d.fresh {
                    self.rect((x + 3 + t.len()) * 8, 26 * 8, 7, 8, 3)
                }
                self.text(x + 16, 26, 0, "Return    Esc");
            } else {
                self.text(x + 3, 26, 4, "Y  Yes     N  No     Esc  Cancel");
            }
        }
    }
    fn playback(&mut self, a: &App) {
        let s = &a.frame.status;
        self.text(
            1,
            10,
            0,
            "Chn  Note  Smp  Sample Name                Vol  Pan      Channel Volume",
        );
        self.panel(0, 11, 80, 18, 0);
        let mask = a.mask();
        for row in 0..16 {
            let i = a.selected / 16 * 16 + row;
            let ch = s.channel[i];
            let y = row + 12;
            let sel = i == a.selected;
            if sel {
                self.rect(2, y * 8, 636, 8, 4)
            }
            let muted = mask & (1 << i) != 0;
            let fg = if sel {
                5
            } else if muted {
                1
            } else if ch.sample == 0 {
                2
            } else {
                3
            };
            self.text(1, y, fg, &format!("{:02}", i + 1));
            if ch.sample > 0 {
                self.text(6, y, fg, &note(ch.note));
                self.text(11, y, fg, &format!("{:02}", ch.sample));
                let ins = s.instruments[i] as usize;
                let name = if a.song.instrument_mode() && ins != 0 {
                    a.song.instrument_name(ins)
                } else {
                    a.song.sample_name(ch.sample as usize)
                };
                self.text(16, y, fg, &name);
                self.text(43, y, fg, &format!("{:03}", ch.volume));
                self.text(
                    48,
                    y,
                    fg,
                    &if ch.pan == 100 {
                        "Sur".into()
                    } else {
                        format!("{:3}", ch.pan)
                    },
                );
            } else {
                self.text(
                    6,
                    y,
                    if sel { 3 } else { 14 },
                    "...  ..   --------------------------  ...  ...",
                )
            }
            if muted {
                self.text(55, y, if sel { 5 } else { 13 }, "-- Muted --")
            } else {
                let lit = (a.motion.level(i) * 42. / 128.).round() as usize;
                for k in 0..42 {
                    let color = if k < lit {
                        match k {
                            0..=26 => 10,
                            27..=34 => 5,
                            _ => 13,
                        }
                    } else {
                        15
                    };
                    self.rect(448 + k * 4, y * 8 + 1, 3, 6, color);
                }
                if a.solo == Some(i) {
                    self.text(52, y, 5, "Solo")
                }
            }
        }
        let start = a.selected / 8 * 8;
        for i in 0..8 {
            self.text(
                5 + i * 9,
                29,
                if start + i == a.selected { 4 } else { 0 },
                &format!("Chan {:02}", start + i + 1),
            );
        }
        self.panel(0, 30, 80, 18, 0);
        // Draw extra rows on each side and clip to the inside of the
        // recessed panel. The playhead stays still as the text passes it.
        for relative in -9..=9 {
            let Some((pat, idx)) = locate(&a.song, s.order as usize, s.row as i32 + relative)
            else {
                continue;
            };
            let py = ((38 + relative) * 8 - a.motion.pixels()) as usize;
            if !(30 * 8..=47 * 8).contains(&py) {
                continue;
            }
            if idx % 16 == 0 {
                self.rect(2, py, 636, 8, 14)
            } else if idx % 4 == 0 {
                self.rect(2, py, 636, 8, 15)
            }
            let label = format!("{idx:03}");
            self.text_at(0, py, 2, &label);
            self.text_at(76, py, 2, &label);
            for k in 0..8 {
                let ch = start + k;
                let c = a.song.cell(pat, idx, ch);
                let fg = if mask & (1 << ch) != 0 {
                    1
                } else if c.note.is_some() {
                    3
                } else if c.effect != 0 || c.instrument != 0 {
                    10
                } else {
                    12
                };
                if c.note.is_none() && c.effect == 0 && c.instrument == 0 {
                    self.text_at(4 + 9 * k, py, fg, "........");
                } else {
                    self.text_at(4 + 9 * k, py, fg, &cell(c));
                }
            }
        }
        self.rect(1, 30 * 8 + 1, W - 2, 7, 0);
        self.rect(1, 47 * 8, W - 2, 7, 0);
        self.rect(0, 30 * 8, W, 1, 1);
        self.rect(0, 48 * 8 - 1, W, 1, 3);
        for y in 38 * 8..39 * 8 {
            for px in &mut self.0[y * W + 2..(y + 1) * W - 2] {
                *px = if [COLORS[0], COLORS[14], COLORS[15]].contains(px) {
                    COLORS[4]
                } else {
                    COLORS[5]
                };
            }
        }
    }
    fn files(&mut self, b: &Browser) {
        self.text(
            1,
            10,
            0,
            match b.want {
                Want::Module => "Load Module (F9)",
                Want::Sample => "Load Sample",
                Want::Instrument => "Load Instrument",
            },
        );
        self.text(
            60,
            10,
            0,
            &format!(
                "{:4} files",
                b.list.iter().filter(|e| e.kind != Kind::Dir).count()
            ),
        );
        let path = b.dir.to_string_lossy();
        self.value(
            2,
            12,
            76,
            &path
                .chars()
                .skip(path.chars().count().saturating_sub(76))
                .collect::<String>(),
        );
        self.panel(0, 13, 80, 33, 0);
        for (i, e) in b.list.iter().enumerate().skip(b.top).take(PAGE) {
            let y = i - b.top + 14;
            let sel = b.index == i;
            if sel {
                self.rect(2, y * 8, 636, 8, 4)
            }
            let c = if sel {
                5
            } else if e.kind == Kind::Dir {
                10
            } else {
                3
            };
            self.text(2, y, c, &format!("{:>3}  {:.56}", i + 1, e.name));
            self.text(
                66,
                y,
                c,
                &if e.kind == Kind::Dir {
                    "     <DIR>".into()
                } else {
                    format!("{:7} KiB", e.size.div_ceil(1024))
                },
            );
        }
        self.text(1, 46, 0, "Find:");
        self.text(7, 46, 4, &b.search);
        self.text(
            14,
            46,
            1,
            if b.want == Want::Module {
                "Return Load   Backspace Parent   Cmd+O Finder   Esc Cancel"
            } else {
                "Return Load   Space Listen   Backspace Parent   Esc Cancel"
            },
        );
    }
}
/// The bar along the bottom, eight characters for each entry.
const TABS: [(&str, i32); 10] = [
    ("F1 Help", 101),
    ("F2 Edit", 102),
    ("F3 Smpl", 103),
    ("F4 Inst", 104),
    ("F5 Play", 105),
    ("F8 Stop", 108),
    ("F9 Load", 109),
    ("F10Save", 110),
    ("F11Ordr", 111),
    ("F12Vars", 112),
];
pub fn tab_at(x: usize) -> Option<i32> {
    TABS.get(x / 8).map(|t| t.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neighbouring_rows_cross_order_separators() {
        let mut a = App::new();
        a.song.orders = vec![0, 254, 1];
        let row = [crate::song::Cell::default(); 64];
        a.song.patterns = vec![vec![row; 64].into(), vec![row; 32].into()];
        let last = a.song.patterns[0].len() as i32;
        assert_eq!(locate(&a.song, 0, last), Some((1, 0)));
        assert_eq!(locate(&a.song, 2, -1), Some((0, last as usize - 1)));
        assert_eq!(locate(&a.song, 0, -1), None);
        assert_eq!(locate(&a.song, 2, a.song.patterns[1].len() as i32), None);
    }
}
