use crate::{
    app::{App, Browser, PAGE},
    song::{Cell, Song},
};
use font8x8::legacy::BASIC_LEGACY;
pub const W: usize = 640;
pub const H: usize = 400;
// IT_S.ASM PaletteDefs: camouflage, scaled from six-bit VGA primaries.
const COLORS: [u32; 16] = [
    0x000000, 0x7d5945, 0xb69679, 0xebebca, 0xb20055, 0xffff55, 0x459a49, 0x4d0c18, 0x205500,
    0x18752d, 0x399e75, 0xdfebe3, 0xa2a2a2, 0x8e1455, 0x59413d, 0x35312d,
];
pub struct Screen(pub Vec<u32>);
fn note(n: u8) -> String {
    match n {
        0..=119 => format!(
            "{}{}",
            [
                "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"
            ][n as usize % 12],
            n / 12
        ),
        254 => "^^^".into(),
        255 => "===".into(),
        _ => "~~~".into(),
    }
}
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
        let len = if pat == 254 {
            0
        } else {
            song.patterns.get(pat).map_or(64, Vec::len) as i32
        };
        if row < 0 {
            order = order.checked_sub(1)?;
            let prev = song.orders[order] as usize;
            if prev != 254 {
                row += song.patterns.get(prev).map_or(64, Vec::len) as i32;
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
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: usize) {
        for row in y..y + h {
            self.0[row * W + x..row * W + x + w].fill(COLORS[c])
        }
    }
    fn text(&mut self, x: usize, y: usize, c: usize, t: &str) {
        self.text_at(x, y * 8, c, t);
    }
    fn text_at(&mut self, x: usize, py: usize, c: usize, t: &str) {
        for (i, ch) in t.chars().take(80 - x).enumerate() {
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
    fn panel(&mut self, x: usize, y: usize, w: usize, h: usize, bg: usize) {
        let (x, y, w, h) = (x * 8, y * 8, w * 8, h * 8);
        let (a, b) = if bg == 2 { (3, 1) } else { (1, 3) };
        self.rect(x, y, w, h, bg);
        self.rect(x, y, w, 1, a);
        self.rect(x, y, 1, h, a);
        self.rect(x + w - 1, y, 1, h, b);
        self.rect(x, y + h - 1, w, 1, b);
    }
    fn value(&mut self, x: usize, y: usize, width: usize, t: &str) {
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
        let pat = song.patterns.get(s.pattern as usize);
        let rows = pat.map_or(64, Vec::len);
        self.panel(0, 0, 80, 50, 2);
        self.text(
            13,
            0,
            0,
            "IT Player for Mac  /  Unofficial .IT module player",
        );
        self.text(1, 2, 0, "Song Name");
        self.value(11, 2, 25, &song.title);
        self.text(1, 4, 0, "File Name");
        self.value(11, 4, 25, &song.file);
        self.text(1, 6, 0, "    Order");
        self.value(
            11,
            6,
            7,
            &format!("{:03}/{:03}", s.order, song.orders.len()),
        );
        self.text(20, 6, 0, "Pattern");
        self.value(
            28,
            6,
            7,
            &format!("{:03}/{:03}", s.pattern, song.patterns.len()),
        );
        self.text(38, 6, 0, "Row");
        self.value(42, 6, 7, &format!("{:03}/{:03}", s.row, rows));
        self.text(38, 2, 0, "Speed/Tempo");
        self.value(50, 2, 7, &format!("{:03}/{:03}", s.speed, s.tempo));
        self.text(38, 4, 0, "    Samples");
        self.value(50, 4, 3, &format!("{:03}", song.samples.len() - 1));
        self.text(55, 4, 0, "Ins");
        self.value(59, 4, 3, &format!("{:03}", song.instruments));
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
        } else if let Some(w) = &song.warning {
            w.clone()
        } else if a.player.is_some() {
            format!(
                "Playing, Order: {}/{}, Pattern: {}, Row: {}/{}, {} voices",
                s.order,
                song.orders.len(),
                s.pattern,
                s.row,
                rows,
                s.voices
            )
        } else {
            "Stopped.  F5 or Space plays the song.  F9 loads a module.".into()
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
            self.playback(a)
        }
        if a.help {
            self.panel(11, 13, 58, 26, 2);
            self.panel(12, 14, 56, 24, 0);
            for (i, t) in [
                "IT Player for Mac   /   Playback keys",
                "",
                " F9           Load module     Cmd+O   Finder",
                " F5           Play from start",
                " F8           Stop            Space   Play / stop",
                " Arrows       Select channel  PgUp/Dn Change bank",
                " M or Alt+F9  Mute channel    S or Alt+F10  Solo",
                " Double-click a channel to toggle mute.",
                " Type in the file list to find a song by name.",
                " Hold fn with F-keys on a Mac media keyboard.",
                " Esc          Close this window",
            ]
            .iter()
            .enumerate()
            {
                self.text(14, 16 + i * 2, if i == 0 { 5 } else { 3 }, t)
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
                if let Some(name) = a.song.samples.get(ch.sample as usize) {
                    self.text(16, y, fg, name)
                }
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
            let pattern = a.song.patterns.get(pat);
            for k in 0..8 {
                let ch = start + k;
                let c = pattern.map(|p| p[idx][ch]).unwrap_or_default();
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
        for (x, t) in [
            (1, "F9 Load"),
            (11, "F5 Play"),
            (21, "F8 Stop"),
            (31, "M Mute"),
            (41, "S Solo"),
            (51, "F1 Help"),
        ] {
            self.text(x, 48, 0, t)
        }
        self.text(62, 48, 1, "SB16 / CoreAudio");
    }
    fn files(&mut self, b: &Browser) {
        self.text(1, 10, 0, "Load Module (F9)");
        self.text(
            53,
            10,
            0,
            &format!("{:4} IT files", b.list.iter().filter(|e| !e.dir).count()),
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
            } else if e.dir {
                10
            } else {
                3
            };
            self.text(2, y, c, &format!("{:>3}  {:.56}", i + 1, e.name));
            self.text(
                66,
                y,
                c,
                &if e.dir {
                    "     <DIR>".into()
                } else {
                    format!("{:7} KiB", e.size.div_ceil(1024))
                },
            );
        }
        self.text(1, 46, 0, "Find:");
        self.text(7, 46, 4, &b.search);
        self.text(
            1,
            48,
            0,
            "Enter Load    Backspace Parent    Cmd+O Finder    Esc Cancel",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neighbouring_rows_cross_order_separators() {
        let mut a = App::new();
        a.song.orders = vec![0, 254, 1];
        let row = [crate::song::Cell::default(); 64];
        a.song.patterns = vec![vec![row; 64], vec![row; 32]];
        let last = a.song.patterns[0].len() as i32;
        assert_eq!(locate(&a.song, 0, last), Some((1, 0)));
        assert_eq!(locate(&a.song, 2, -1), Some((0, last as usize - 1)));
        assert_eq!(locate(&a.song, 0, -1), None);
        assert_eq!(locate(&a.song, 2, a.song.patterns[1].len() as i32), None);
    }
}
