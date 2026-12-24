// Drawing for every editing screen.
use crate::{
    app::App,
    fields::{Field, Form, Kind, MIDI, SAMPLE, SONG, note},
    lists::{
        ENVELOPES, GRAPH, MACRO_ROWS, MACROS, ROWS, TOP, first, level, macros, message_lines,
        nodes, span, tick,
    },
    pattern::{LINES, Template, VIEWS},
    screen::Screen,
    song::{Cell, long, name},
};

fn group(column: usize) -> usize {
    [0, 0, 1, 1, 2, 2, 3, 3, 3][column]
}
const START: [usize; 4] = [0, 2, 4, 6];
/// Where a cursor column is drawn inside its channel. The narrow views show
/// only the kind of column that the cursor is in.
pub fn offset(view: usize, column: usize, active: usize) -> Option<usize> {
    let g = group(column);
    let within = if g == 0 {
        column * 2
    } else {
        column - START[g]
    };
    match view {
        0 => Some([0, 4, 7, 10][g] + within),
        1 => Some([0, 3, 5, 7][g] + within),
        2 if g == 0 => Some(within),
        2 => (g == group(active).max(1)).then_some(4 + within),
        _ => (g == group(active)).then_some(within),
    }
}
fn volume(v: Option<u8>) -> String {
    match v {
        None => "..".into(),
        Some(v @ 0..=64) => format!("{v:02}"),
        Some(v @ 128..=192) => format!("{:02}", v - 128),
        Some(v @ 65..=124) => format!("{}{}", (b'A' + (v - 65) / 10) as char, (v - 65) % 10),
        Some(v @ 193..=212) => format!("{}{}", (b'G' + (v - 193) / 10) as char, (v - 193) % 10),
        _ => "??".into(),
    }
}
fn part(c: Cell, g: usize) -> (String, usize) {
    match g {
        0 => match c.note {
            Some(n) => (note(n), 3),
            None => ("...".into(), 12),
        },
        1 if c.instrument == 0 => ("..".into(), 12),
        1 => (format!("{:02}", c.instrument), 3),
        2 => (
            volume(c.volume),
            match c.volume {
                None => 12,
                Some(0..=64) => 5,
                Some(128..=192) => 10,
                _ => 13,
            },
        ),
        _ if c.effect == 0 && c.param == 0 => ("...".into(), 12),
        _ => (
            format!(
                "{}{:02X}",
                if (1..=26).contains(&c.effect) {
                    (64 + c.effect) as char
                } else {
                    '.'
                },
                c.param
            ),
            11,
        ),
    }
}

impl Screen {
    pub fn form(&mut self, x: usize, gap: usize, all: &[Field], b: &[u8], form: &Form) {
        for (i, f) in all.iter().enumerate() {
            let on = form.focus == Some(i);
            self.text(x, f.y, if on { 4 } else { 0 }, f.label);
            let shown = if on && !form.typed.is_empty() && f.kind != Kind::Text {
                form.typed.clone()
            } else {
                f.show(b)
            };
            let width = match f.kind {
                Kind::Text => f.size.min(25),
                _ => 16,
            };
            // Rows touch, so unlike `value` these have no border of their own.
            let left = (x + gap) * 8;
            self.rect(left - 3, f.y * 8 - 1, width * 8 + 6, 10, 0);
            self.rect(left - 3, f.y * 8 + 8, width * 8 + 6, 1, 15);
            if on {
                self.rect(left - 3, f.y * 8 - 1, width * 8 + 6, 9, 4);
            }
            self.text(x + gap, f.y, 5, &shown);
            if on && f.kind == Kind::Text {
                let end = shown.len() + form.typed.len();
                self.rect(left + end.min(width - 1) * 8, f.y * 8, 7, 8, 3)
            }
        }
    }

    pub fn pattern(&mut self, a: &App) {
        let e = &a.editor;
        let (width, fit) = VIEWS[e.view];
        let rows = a.song.rows(e.pattern);
        let (minor, major) = (a.song.head[30] as usize, a.song.head[31] as usize);
        let mask = a.mask();
        let mut status = format!("Pattern {:03}   Skip {}", e.pattern, e.skip);
        if e.template != Template::Off {
            status += if e.template == Template::Mix {
                "   Template: mix"
            } else {
                "   Template: overwrite"
            }
        }
        if e.panning {
            status += "   Panning entry"
        }
        if !e.follow {
            status += "   Not following"
        }
        self.text(1, 10, 0, &status);
        let kept = ["Ins", "Vol", "Fx"]
            .iter()
            .enumerate()
            .map(|(i, t)| if e.mask >> i & 1 != 0 { *t } else { "---" })
            .collect::<Vec<_>>()
            .join(" ");
        self.text(62, 10, 0, &format!("Fill {kept}"));
        self.panel(0, 12, 80, LINES + 2, 0);
        self.rect(0, 12 * 8, 640, 8, 2);
        for k in 0..fit {
            let ch = e.left + k;
            let here = ch == e.channel;
            let star = if e.multi >> ch & 1 != 0 { "*" } else { "" };
            let label = match width {
                4 => format!("{:02}", ch + 1),
                8 => format!("Ch {:02}{star}", ch + 1),
                _ => format!("Channel {:02}{star}", ch + 1),
            };
            let color = if mask >> ch & 1 != 0 {
                1
            } else if here {
                4
            } else {
                0
            };
            self.text(4 + k * width, 12, color, &label);
        }
        let block = e.block();
        let playing = a.playing() && a.frame.status.pattern as usize == e.pattern;
        for (line, row) in (e.top..rows).take(LINES).enumerate() {
            let y = 13 + line;
            if major != 0 && row % major == 0 {
                self.rect(2, y * 8, 636, 8, 14)
            } else if minor != 0 && row % minor == 0 {
                self.rect(2, y * 8, 636, 8, 15)
            }
            if row == e.row {
                self.rect(2, y * 8, 636, 8, 7)
            }
            if playing && row == a.frame.status.row as usize {
                self.rect(1, y * 8, 26, 8, 4)
            }
            let marked = e.play_mark == Some((e.pattern, row));
            self.text(0, y, if marked { 5 } else { 2 }, &format!("{row:03}"));
            for k in 0..fit {
                let ch = e.left + k;
                let x = 4 + k * width;
                let cell = a.song.cell(e.pattern, row, ch);
                if block.is_some_and(|b| b.contains(row, ch)) {
                    self.rect(x * 8 - 2, y * 8, width * 8, 8, 8)
                }
                for (g, first) in [0, 2, 4, 6].into_iter().enumerate() {
                    let Some(at) = offset(e.view, first, e.column) else {
                        continue;
                    };
                    let (text, color) = part(cell, g);
                    let color = if mask >> ch & 1 != 0 { 1 } else { color };
                    self.text(x + at, y, color, &text);
                    if row != e.row || ch != e.channel || group(e.column) != g {
                        continue;
                    }
                    let within = offset(e.view, e.column, e.column).unwrap() - at;
                    let cx = x + at + within;
                    self.rect(cx * 8, y * 8, 8, 8, 5);
                    self.text(cx, y, 0, text.get(within..within + 1).unwrap_or(" "));
                    // The first cursor place covers the note and its sharp.
                    if e.column == 0 {
                        self.rect((cx + 1) * 8, y * 8, 8, 8, 5);
                        self.text(cx + 1, y, 0, &text[1..2]);
                    }
                }
            }
        }
    }

    fn names(&mut self, a: &App, samples: bool) {
        let (index, count) = if samples {
            (a.sample, a.song.samples.len())
        } else {
            (a.instrument, a.song.instruments.len())
        };
        self.text(
            1,
            11,
            0,
            if samples {
                "Samples (F3)"
            } else {
                "Instruments (F4)"
            },
        );
        self.panel(0, 12, 32, ROWS + 2, 0);
        let top = first(index, ROWS, 99);
        let status = &a.frame.status;
        for i in top..top + ROWS {
            let y = TOP + i - top;
            let on = i == index;
            if on {
                let color = if a.form.focus.is_none() && !a.lower {
                    4
                } else {
                    7
                };
                self.rect(2, y * 8, 252, 8, color)
            }
            let sounding = status.channel.iter().enumerate().any(|(c, s)| {
                let n = if samples {
                    s.sample as usize
                } else {
                    status.instruments[c] as usize
                };
                n == i + 1 && s.volume > 0
            });
            let there = if samples {
                a.song.samples.get(i).is_some_and(|s| s.has_data())
            } else {
                i < count
            };
            let color = if on {
                5
            } else if sounding {
                10
            } else if there {
                3
            } else {
                1
            };
            let name = if samples {
                a.song.sample_name(i + 1)
            } else {
                a.song.instrument_name(i + 1)
            };
            self.text(1, y, color, &format!("{:02}  {name:.26}", i + 1));
        }
    }
    /// A waveform around the line `middle`, `half` pixels each way.
    pub fn wave(&mut self, v: &[i16], left: usize, middle: usize, width: usize, half: usize) {
        for x in 0..width {
            let from = x * v.len() / width;
            let to = ((x + 1) * v.len() / width).max(from + 1);
            // Look at up to 64 places in each column, enough for the shape.
            let step = ((to - from) / 64).max(1);
            let (mut low, mut high) = (i16::MAX, i16::MIN);
            for &v in v[from..to.min(v.len())].iter().step_by(step) {
                low = low.min(v);
                high = high.max(v);
            }
            let top = middle as i32 - high as i32 * half as i32 / 32768;
            let bottom = middle as i32 - low as i32 * half as i32 / 32768;
            self.rect(left + x, top as usize, 1, (bottom - top + 1) as usize, 10);
        }
    }
    pub fn samples(&mut self, a: &App) {
        if let Some(c) = a.chop.as_ref().filter(|c| c.fits(a)) {
            return self.chop(a, c);
        }
        if a.synth.open {
            return self.synth(a);
        }
        self.names(a, true);
        let head = a.head();
        self.form(33, 18, SAMPLE, &head, &a.form);
        self.panel(33, 35, 47, 12, 0);
        let sample = a.song.samples.get(a.sample).filter(|s| s.has_data());
        let Some(s) = sample else {
            self.text(33, 33, 1, "Empty.  Return loads a sample.");
            return;
        };
        let len = s.pcm.left.len();
        self.text(
            33,
            33,
            0,
            &format!(
                "{} bit {}, {len} samples, {:.2} s at C-5",
                if s.wide() { 16 } else { 8 },
                if s.pcm.right.is_some() {
                    "stereo"
                } else {
                    "mono"
                },
                len as f64 / long(&head, 60).max(1) as f64
            ),
        );
        const X: usize = 268;
        const W: usize = 368;
        let sides = [Some(&s.pcm.left), s.pcm.right.as_ref()];
        let half = if s.pcm.right.is_some() { 21 } else { 43 };
        for (n, side) in sides.into_iter().flatten().enumerate() {
            self.wave(side, X, 36 * 8 + half + n * 44, W, half);
        }
        for (flag, at, color) in [(16, 52, 5), (32, 64, 13)] {
            if head[18] & flag != 0 {
                for p in [long(&head, at), long(&head, at + 4)] {
                    let x = X + (p as u64 * (W - 1) as u64 / len as u64) as usize;
                    self.rect(x.min(X + W - 1), 36 * 8, 1, 80, color)
                }
            }
        }
    }

    pub fn instruments(&mut self, a: &App) {
        if a.synth.open {
            return self.synth(a);
        }
        self.names(a, false);
        for (i, t) in ["General", "Volume", "Panning", "Pitch"].iter().enumerate() {
            self.text(33 + i * 10, 10, if a.tab == i { 4 } else { 0 }, t)
        }
        if !a.song.instrument_mode() {
            self.text(18, 10, 1, "Off, see F12")
        }
        let b = a.ins();
        self.form(33, 18, a.tab_fields(), &b[..], &a.form);
        if a.tab == 0 {
            self.panel(33, 36, 47, 12, 0);
            let top = first(a.map_row, 10, 120);
            for i in top..top + 10 {
                let y = 37 + i - top;
                let on = i == a.map_row;
                if on {
                    self.rect(33 * 8 + 2, y * 8, 372, 8, if a.lower { 7 } else { 15 })
                }
                let n = b[0x41 + i * 2];
                self.text(35, y, 2, &note(i as u8));
                let color = |sample| {
                    if on && a.lower && a.map_sample == sample {
                        5
                    } else {
                        3
                    }
                };
                self.text(42, y, color(false), &note(b[0x40 + i * 2]));
                self.text(48, y, color(true), &format!("{n:02}"));
                self.text(52, y, 12, &a.song.sample_name(n as usize));
            }
            return;
        }
        let (gx, gy, gw, gh) = GRAPH;
        let env = ENVELOPES[a.tab - 1];
        self.panel(33, 22, 47, 24, 0);
        let count = nodes(&b[..], env);
        if count == 0 {
            return;
        }
        let wide = span(&b[..], env);
        let (low, high) = if a.tab == 1 { (0, 64) } else { (-32, 32) };
        let place = |n: usize| {
            let v = level(&b[..], env, n).clamp(low, high);
            (
                gx + tick(&b[..], env, n).min(wide) * gw / wide,
                gy + (high - v) as usize * gh / 64,
            )
        };
        for v in 0..=4 {
            self.rect(gx, gy + v * gh / 4, gw, 1, 15)
        }
        let flags = b[env];
        for (bit, at, color) in [(2, 2, 5), (4, 4, 13)] {
            if flags & bit != 0 {
                for k in 0..2 {
                    let (x, _) = place((b[env + at + k] as usize).min(count - 1));
                    self.rect(x, gy, 1, gh, color)
                }
            }
        }
        let line = if flags & 1 != 0 { 10 } else { 1 };
        for n in 1..count {
            let ((x0, y0), (x1, y1)) = (place(n - 1), place(n));
            let steps = (x1 - x0).max(y0.abs_diff(y1)).max(1);
            for k in 0..=steps {
                let y = (y0 * (steps - k) + y1 * k) / steps;
                self.rect(x0 + (x1 - x0) * k / steps, y, 1, 1, line)
            }
        }
        for n in 0..count {
            let (x, y) = place(n);
            let on = n == a.node && a.lower;
            let size = if on { 7 } else { 5 };
            self.rect(
                x - size / 2,
                y - size / 2,
                size,
                size,
                if on { 5 } else { 3 },
            )
        }
        let n = a.node.min(count - 1);
        self.text(
            35,
            44,
            2,
            &format!(
                "Point {n} of {}   Tick {}   Value {}",
                count - 1,
                tick(&b[..], env, n),
                level(&b[..], env, n)
            ),
        );
    }

    pub fn orders(&mut self, a: &App) {
        self.text(1, 11, 0, "Order List (F11)");
        self.panel(0, 12, 18, ROWS + 2, 0);
        let top = first(a.order, ROWS, 256);
        for i in top..top + ROWS {
            let y = TOP + i - top;
            let on = i == a.order;
            if on {
                self.rect(2, y * 8, 140, 8, if a.on_channels { 7 } else { 4 })
            }
            let v = a.song.orders.get(i).copied().unwrap_or(255);
            let text = match v {
                254 => "+++".into(),
                255 => "---".into(),
                _ => format!("{v:03}"),
            };
            let live = a.playing() && a.frame.status.order as usize == i;
            let color = if on || live {
                5
            } else if v < 200 {
                3
            } else {
                1
            };
            self.text(1, y, 2, &format!("{i:03}"));
            self.text(7, y, color, &text);
            if live {
                self.text(12, y, 5, "<")
            }
        }
        self.text(
            20,
            11,
            0,
            if a.channel_volume {
                "Channel Volume"
            } else {
                "Channel Panning"
            },
        );
        self.panel(19, 12, 61, ROWS + 1, 0);
        let mask = a.mask();
        for ch in 0..64 {
            let (x, y) = (20 + ch / 32 * 30, TOP + ch % 32);
            let on = a.on_channels && ch == a.selected;
            if on {
                self.rect(x * 8, y * 8, 28 * 8, 8, 4)
            }
            let v = a.song.head[if a.channel_volume { 128 } else { 64 } + ch] & 127;
            let muted = mask >> ch & 1 != 0;
            let color = if on {
                5
            } else if muted {
                1
            } else {
                3
            };
            self.text(x + 1, y, color, &format!("{:02}", ch + 1));
            let text = if v == 100 && !a.channel_volume {
                "Sur".into()
            } else {
                format!("{v:3}")
            };
            self.text(x + 4, y, color, &text);
            let left = (x + 8) * 8;
            self.rect(left, y * 8 + 3, 130, 1, if on { 5 } else { 1 });
            if a.channel_volume {
                self.rect(left, y * 8 + 2, v.min(64) as usize * 2, 3, color)
            } else if v <= 64 {
                self.rect(
                    left + v as usize * 2 - usize::from(v > 0),
                    y * 8 + 1,
                    3,
                    6,
                    color,
                )
            }
            if muted {
                self.text(x + 25, y, color, "off")
            }
        }
    }

    pub fn vars(&mut self, a: &App) {
        self.text(1, 10, 0, "Song Variables (F12)");
        self.form(3, 20, SONG, &a.song.head, &a.form);
        let bytes: usize = a
            .song
            .samples
            .iter()
            .map(|s| {
                let sides = if s.pcm.right.is_some() { 2 } else { 1 };
                s.pcm.left.len() * sides * if s.wide() { 2 } else { 1 }
            })
            .sum();
        let samples = a.song.samples.iter().filter(|s| s.has_data()).count();
        for (i, t) in [
            format!("Patterns      {}", a.song.patterns.len()),
            format!("Samples       {samples}"),
            format!("Instruments   {}", a.song.instruments.len()),
            format!("Sample data   {} KiB", bytes.div_ceil(1024)),
        ]
        .iter()
        .enumerate()
        {
            self.text(3, 33 + i, 0, t)
        }
        if let Some(p) = &a.path {
            let p = p.to_string_lossy();
            let skip = p.chars().count().saturating_sub(74);
            self.text(3, 39, 1, &p.chars().skip(skip).collect::<String>())
        }
    }

    pub fn words(&mut self, a: &App) {
        self.text(1, 10, 0, "Song Message (Shift-F9)");
        self.panel(0, 11, 80, 37, 0);
        let b = &a.song.message;
        let lines = message_lines(b);
        let caret = a.caret.min(b.len());
        let here = lines.iter().rposition(|l| l.0 <= caret).unwrap_or(0);
        let top = first(here, 35, lines.len());
        for (i, &(start, end)) in lines.iter().enumerate().skip(top).take(35) {
            let y = 12 + i - top;
            self.text(2, y, 3, &name_at(&b[start..end]));
            if i == here {
                let x = 2 + (caret - start).min(77);
                self.rect(x * 8, y * 8 + 7, 8, 1, 5);
                self.rect(x * 8, y * 8, 1, 8, 5)
            }
        }
    }

    pub fn midi(&mut self, a: &App) {
        self.text(1, 10, 0, "MIDI and Ableton Live (Shift-F1)");
        self.form(3, 20, MIDI, &a.settings, &a.form);
        self.text(
            42,
            12,
            0,
            if a.midi_ok {
                "Port: Impulse Tracker"
            } else {
                "MIDI is not available."
            },
        );
        self.text(42, 14, 1, "In Live, look for this name");
        self.text(42, 15, 1, "in Settings, Link Tempo MIDI.");
        self.text(42, 17, 1, "Set the same bend range in");
        self.text(42, 18, 1, "the instrument that plays.");
        if a.midi_ok && a.settings[8] != 0 {
            self.text(42, 20, 0, "Port: Impulse Tracker MPE");
        }
        self.text(3, 22, 4, "Cmd-E        Export for Ableton Live ...");
        self.text(3, 23, 4, "Shift-Cmd-E  Export one WAV file ...");
        self.text(
            3,
            25,
            0,
            "The Live export makes a new folder with the full mix, a stem for",
        );
        self.text(
            3,
            26,
            0,
            "each channel, a MIDI file and the samples, all from the same start.",
        );
        self.text(3, 28, 0, "Zxx macros");
        self.panel(2, 29, 44, MACRO_ROWS + 2, 0);
        let focus = a.form.focus.and_then(|f| f.checked_sub(MIDI.len()));
        let top = first(focus.unwrap_or(0), MACRO_ROWS, MACROS);
        let all = macros(&a.song);
        for i in top..top + MACRO_ROWS {
            let y = 30 + i - top;
            let text = name(&all[(9 + i) * 32..(10 + i) * 32]);
            let label = if i < 16 {
                format!("SF{i:X}")
            } else {
                format!("Z{:02X}", 112 + i)
            };
            let on = focus == Some(i);
            if on {
                self.rect(2 * 8 + 2, y * 8, 348, 8, 4)
            }
            self.text(4, y, if on { 5 } else { 2 }, &label);
            self.text(10, y, if on { 5 } else { 3 }, &text);
            if on {
                let end = 10 + text.len() + a.form.typed.len();
                self.rect(end * 8, y * 8, 7, 8, 3)
            }
        }
    }
}
fn name_at(b: &[u8]) -> String {
    b.iter()
        .map(|&v| {
            if (32..127).contains(&v) {
                v as char
            } else {
                ' '
            }
        })
        .collect()
}
pub fn instrument_tab_at(x: usize) -> Option<usize> {
    x.checked_sub(33).map(|v| v / 10).filter(|&v| v < 4)
}
