// The sample, instrument, order, variable, message and MIDI screens.
use crate::{
    app::{App, Ask, Request, View},
    browser::Want,
    fields::{self, Act, Field, INSTRUMENT, Kind, MIDI, PAN_ENV, PITCH_ENV, SAMPLE, SONG},
    input::{Key, code, moved},
    sample::Sample,
    song::{MESSAGE_MAX, MIDI_SIZE, Song, blank_instrument, long, put16, put32, word},
};
use std::sync::Arc;

pub const TOP: usize = 13;
pub const ROWS: usize = 33;
pub const MACROS: usize = 144;
pub const MACRO_ROWS: usize = 16;
/// The first list row on screen, keeping the selection near the middle.
pub fn first(index: usize, rows: usize, len: usize) -> usize {
    index.saturating_sub(rows / 2).min(len.saturating_sub(rows))
}
/// Where the envelope is drawn, in pixels.
pub const GRAPH: (usize, usize, usize, usize) = (280, 192, 340, 160);
pub const ENVELOPES: [usize; 3] = [0x130, 0x182, 0x1D4];

pub fn tick(b: &[u8], env: usize, node: usize) -> usize {
    word(b, env + 7 + node * 3)
}
pub fn level(b: &[u8], env: usize, node: usize) -> i32 {
    b[env + 6 + node * 3] as i8 as i32
}
pub fn nodes(b: &[u8], env: usize) -> usize {
    (b[env + 1] as usize).min(25)
}
pub fn span(b: &[u8], env: usize) -> usize {
    let last = tick(b, env, nodes(b, env).max(1) - 1);
    (last + 1).next_power_of_two().max(32)
}
fn bounds(env: usize) -> (i32, i32) {
    if env == ENVELOPES[0] {
        (0, 64)
    } else {
        (-32, 32)
    }
}
fn set_node(b: &mut [u8], env: usize, node: usize, at: i64, value: i32) {
    if node >= nodes(b, env) {
        return;
    }
    let last = nodes(b, env) - 1;
    let low = if node == 0 {
        0
    } else {
        tick(b, env, node - 1) as i64 + 1
    };
    let high = if node == 0 {
        0
    } else if node == last {
        9999
    } else {
        tick(b, env, node + 1) as i64 - 1
    };
    let (min, max) = bounds(env);
    put16(b, env + 7 + node * 3, at.clamp(low, high.max(low)) as usize);
    b[env + 6 + node * 3] = value.clamp(min, max) as i8 as u8;
}
/// Move the loop points that follow an added or removed node.
fn shift_loops(b: &mut [u8], env: usize, from: usize, by: i32) {
    let last = nodes(b, env) as i32 - 1;
    for p in &mut b[env + 2..env + 6] {
        if *p as usize >= from {
            *p = (*p as i32 + by).clamp(0, last) as u8
        }
    }
}
fn add_node(b: &mut [u8], env: usize, node: usize) -> bool {
    let n = nodes(b, env);
    if n >= 25 || n == 0 {
        return false;
    }
    let (at, value) = if node + 1 < n {
        let (a, c) = (tick(b, env, node), tick(b, env, node + 1));
        if c - a < 2 {
            return false;
        }
        (
            (a + c) / 2,
            (level(b, env, node) + level(b, env, node + 1)) / 2,
        )
    } else {
        (tick(b, env, node) + 10, level(b, env, node))
    };
    if at > 9999 {
        return false;
    }
    let from = env + 6 + (node + 1) * 3;
    b.copy_within(from..env + 6 + n * 3, from + 3);
    b[env + 1] = n as u8 + 1;
    shift_loops(b, env, node + 1, 1);
    b[from] = value as i8 as u8;
    put16(b, from + 1, at);
    true
}
fn remove_node(b: &mut [u8], env: usize, node: usize) -> bool {
    let n = nodes(b, env);
    if n <= 2 || node == 0 {
        return false;
    }
    let from = env + 6 + (node + 1) * 3;
    b.copy_within(from..env + 6 + n * 3, from - 3);
    b[env + 1] = n as u8 - 1;
    shift_loops(b, env, node + 1, -1);
    true
}
fn set_loop(s: &mut Sample, f: &Field, v: i64) {
    let len = s.pcm.left.len();
    let v = v.max(0) as usize;
    let h = &mut s.head;
    match f.kind {
        Kind::Loop(_) => {
            let at = if f.at == 18 && f.label == "Loop" {
                52
            } else {
                64
            };
            if v > 0 {
                if len == 0 {
                    return;
                }
                if long(h, at + 4) == 0 || long(h, at + 4) > len {
                    put32(h, at + 4, len)
                }
                if long(h, at) >= long(h, at + 4) {
                    put32(h, at, 0)
                }
            }
            f.set(h, v as i64)
        }
        _ if matches!(f.at, 52 | 64) => {
            let end = long(h, f.at + 4);
            put32(h, f.at, v.min(end.saturating_sub(1)))
        }
        _ => {
            let begin = long(h, f.at - 4);
            put32(h, f.at, v.clamp((begin + 1).min(len), len))
        }
    }
}
fn is_loop(f: &Field) -> bool {
    matches!(f.at, 52 | 56 | 64 | 68) || matches!(f.kind, Kind::Loop(_))
}
/// The macros in use, filling in IT's defaults for a song without any.
pub fn macros(song: &Song) -> Vec<u8> {
    if song.midi.len() == MIDI_SIZE {
        return song.midi.to_vec();
    }
    let mut b = vec![0; MIDI_SIZE];
    let mut put = |i: usize, t: &str| b[i * 32..i * 32 + t.len()].copy_from_slice(t.as_bytes());
    for (i, t) in [
        (0, "FF"),
        (1, "FC"),
        (3, "9c n v"),
        (4, "9c n 0"),
        (7, "Bc 0 a 20 b"),
        (8, "Cc p"),
        (9, "F0F000z"),
    ] {
        put(i, t)
    }
    for i in 0..16 {
        put(25 + i, &format!("F0F001{:02X}", i * 8));
    }
    b
}
pub fn midi_fields() -> Vec<Field> {
    let mut all = MIDI.to_vec();
    all.extend((0..MACROS).map(|i| Field {
        label: "",
        y: 0,
        at: (9 + i) * 32,
        size: 32,
        kind: Kind::Text,
    }));
    all
}
pub fn message_lines(b: &[u8]) -> Vec<(usize, usize)> {
    let mut lines = vec![];
    let mut start = 0;
    for (i, &c) in b.iter().enumerate() {
        if c == 13 {
            lines.push((start, i));
            start = i + 1;
        } else if i - start == 76 {
            // Break a long line for display at its last space.
            let cut = b[start..i]
                .iter()
                .rposition(|&c| c == b' ')
                .map_or(i, |p| start + p + 1);
            lines.push((start, cut));
            start = cut;
        }
    }
    lines.push((start, b.len()));
    lines
}

impl App {
    pub fn head(&self) -> [u8; 80] {
        self.song
            .samples
            .get(self.sample)
            .map_or_else(|| Sample::default().head, |s| s.head)
    }
    pub fn ins(&self) -> Arc<[u8; 554]> {
        self.song
            .instruments
            .get(self.instrument)
            .cloned()
            .unwrap_or_else(blank_instrument)
    }
    fn merging(&self, index: usize, field: usize) -> u64 {
        ((self.view as u64 + 1) << 32) | ((index as u64) << 16) | (field as u64 + 1)
    }
    pub fn set_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.node = 0;
        self.form.off();
    }
    /// Swap two slots, or shift them to open or close a gap.
    fn slots(&mut self, samples: bool, f: impl FnOnce(&mut Song)) {
        self.edit(0, |s| {
            if samples {
                s.sample_mut(98);
            } else {
                s.instrument_mut(98);
            }
            f(s);
            // Drop the blank slots at the end again.
            if samples {
                while s
                    .samples
                    .last()
                    .is_some_and(|v| !v.has_data() && v.head == Sample::default().head)
                {
                    s.samples.pop();
                }
            } else {
                while s
                    .instruments
                    .last()
                    .is_some_and(|v| *v == blank_instrument())
                {
                    s.instruments.pop();
                }
            }
        });
    }
    fn insert_slot(&mut self, samples: bool) {
        let i = if samples {
            self.sample
        } else {
            self.instrument
        };
        let full = if samples {
            self.song.samples.get(98).is_some_and(Sample::has_data)
        } else {
            self.song
                .instruments
                .get(98)
                .is_some_and(|v| *v != blank_instrument())
        };
        if full {
            return self.say("Slot 99 is in use, so there is no room.");
        }
        self.slots(samples, |s| {
            if samples {
                s.samples.pop();
                s.samples.insert(i, Sample::default());
            } else {
                s.instruments.pop();
                s.instruments.insert(i, blank_instrument());
            }
            s.renumber(
                samples,
                |n| {
                    if n as usize > i && n < 99 { n + 1 } else { n }
                },
            );
        });
    }
    fn remove_slot(&mut self, samples: bool) {
        let i = if samples {
            self.sample
        } else {
            self.instrument
        };
        let used = if samples {
            self.song.samples.get(i).is_some_and(Sample::has_data)
        } else {
            self.song
                .instruments
                .get(i)
                .is_some_and(|v| *v != blank_instrument())
        };
        if used {
            return self.say("This slot is in use. Clear it with Alt-D first.");
        }
        self.slots(samples, |s| {
            if samples {
                s.samples.remove(i);
            } else {
                s.instruments.remove(i);
            }
            s.renumber(samples, |n| if n as usize > i + 1 { n - 1 } else { n });
        });
    }
    /// Keys shared by both lists. Returns whether it was one of them.
    fn list_key(&mut self, k: &Key) -> bool {
        let samples = self.view == View::Samples;
        let index = if samples {
            &mut self.sample
        } else {
            &mut self.instrument
        };
        if k.plain()
            && let Some(by) = k.step(16)
        {
            *index = moved(*index, by, 99);
            self.node = 0;
            return true;
        }
        match k.code {
            _ if k.enter() && k.plain() => self.browse_for(if samples {
                Want::Sample
            } else {
                Want::Instrument
            }),
            code::TAB => self.form.on(0),
            code::INSERT if k.alt() => self.insert_slot(samples),
            code::BACKSPACE if k.alt() && k.shift() => self.insert_slot(samples),
            code::DELETE | code::BACKSPACE if k.alt() => self.remove_slot(samples),
            _ => {
                if k.plain() && (k.ch == b'[' || k.ch == b']') {
                    let o = self.editor.octave;
                    self.editor.octave = if k.ch == b'[' {
                        o.saturating_sub(1)
                    } else {
                        (o + 1).min(8)
                    };
                    return true;
                }
                let Some(n) = k.note(self.editor.octave) else {
                    return false;
                };
                if !k.repeat {
                    self.press(k.code, n, 255, samples)
                }
            }
        }
        true
    }

    // Samples (F3)
    pub fn samples_key(&mut self, k: &Key) {
        if self.chop_ok() {
            return self.chop_key(k);
        }
        if self.synth.open {
            return self.synth_key(k);
        }
        let i = self.sample;
        if k.alt() && k.lower() != 0 && self.sample_command(k) {
            return;
        }
        let act = self.form.key(SAMPLE, &self.head(), k);
        match act {
            Act::None if self.form.focus.is_none() => {
                self.list_key(k);
            }
            Act::Set(n, v) => {
                self.edit(self.merging(i, n), |s| {
                    let (f, s) = (&SAMPLE[n], s.sample_mut(i));
                    if is_loop(f) {
                        set_loop(s, f, v)
                    } else {
                        f.set(&mut s.head, v)
                    }
                });
            }
            Act::Text(n, t) => {
                self.edit(self.merging(i, n), |s| {
                    SAMPLE[n].set_text(&mut s.sample_mut(i).head, &t)
                });
            }
            _ => {}
        }
    }
    fn on_sample(&mut self, f: impl FnOnce(&mut Sample) -> bool) {
        let i = self.sample;
        if !self.song.samples.get(i).is_some_and(Sample::has_data) {
            return self.say("This slot has no sample. Return loads one.");
        }
        let mut ok = true;
        self.edit(0, |s| ok = f(s.sample_mut(i)));
        self.say(if ok {
            "Done."
        } else {
            "There is no loop to cut to."
        });
    }
    fn sample_command(&mut self, k: &Key) -> bool {
        let i = self.sample;
        let some = self.song.samples.get(i).filter(|s| s.has_data());
        let tune = |s: &mut Sample, by: f64| {
            let v = (long(&s.head, 60) as f64 * by).round();
            put32(&mut s.head, 60, v.clamp(1., 9_999_999.) as usize);
            true
        };
        let title = |s: &Sample, song: &Song| {
            let name = song.sample_name(i + 1);
            if name.is_empty() {
                format!("Sample {:02}", i + 1)
            } else {
                name.replace(['/', ':'], "-")
            }
            .trim()
            .to_string()
                + if s.has_data() { ".wav" } else { "" }
        };
        match k.lower() {
            b'a' => self.on_sample(|s| {
                s.toggle_sign();
                true
            }),
            b'b' => self.on_sample(Sample::cut_before_loop),
            b'l' => self.on_sample(Sample::cut_after_loop),
            b'c' => {
                self.edit(0, |s| s.sample_mut(i).head[20..46].fill(0));
            }
            b'd' => {
                self.edit(0, |s| *s.sample_mut(i) = Sample::default());
                self.say("Deleted. Ctrl-Backspace or Cmd-Z brings it back.")
            }
            b'e' | b'f' => {
                if let Some(s) = some {
                    let len = s.pcm.left.len().to_string();
                    let smooth = k.lower() == b'e';
                    self.number(
                        if smooth {
                            "New length in samples, interpolated"
                        } else {
                            "New length in samples, not interpolated"
                        },
                        &len,
                        Ask::Resize(smooth),
                    )
                }
            }
            b'k' => self.start_chop(),
            b'y' => self.start_synth(),
            b'g' => self.on_sample(|s| {
                s.reverse();
                true
            }),
            b'h' => self.on_sample(|s| {
                s.centre();
                true
            }),
            b'i' => self.on_sample(|s| {
                s.invert();
                true
            }),
            b'm' => {
                if let Some(s) = some {
                    // Offer the most that does not clip, as IT does.
                    let most = (3_276_700 / s.peak().max(1)).clamp(1, 400);
                    self.number("Amplify, percent (0-400)", &most.to_string(), Ask::Amplify)
                }
            }
            b'q' => self.on_sample(|s| {
                s.set_wide(!s.wide());
                true
            }),
            b'o' | b'w' => match some {
                Some(s) => {
                    let mut name = title(s, &self.song);
                    if k.lower() == b'o' {
                        name.truncate(name.len() - 4);
                        name.push_str(".its")
                    }
                    self.request = Some(Request::SaveSample(name))
                }
                None => self.say("This slot has no sample to save."),
            },
            b'r' => self.number("Use another sample here in its place", "1", Ask::Replace),
            b's' => self.number(
                "Swap with sample, keeping the song the same",
                "1",
                Ask::Swap,
            ),
            b'x' => self.number("Exchange with sample, in the list only", "1", Ask::Exchange),
            b'=' | b'+' => self.on_sample(|s| tune(s, 2.)),
            b'-' | b'_' => self.on_sample(|s| tune(s, 0.5)),
            b'.' | b'>' => self.on_sample(|s| tune(s, 2f64.powf(1. / 12.))),
            b',' | b'<' => self.on_sample(|s| tune(s, 2f64.powf(-1. / 12.))),
            b'n' => match some {
                Some(_) => self.host_sample(i),
                None => self.say("This slot has no sample."),
            },
            _ => return false,
        }
        true
    }
    pub fn sample_answer(&mut self, ask: Ask, value: i64) {
        let samples = self.view != View::Instruments;
        match ask {
            Ask::Amplify => {
                return self.on_sample(|s| {
                    s.amplify(value.min(400) as usize);
                    true
                });
            }
            Ask::Resize(smooth) => {
                if !(1..=16_000_000).contains(&value) {
                    return self.say("The length can be 1 to 16,000,000 samples.");
                }
                return self.on_sample(|s| {
                    s.resize(value as usize, smooth);
                    true
                });
            }
            _ => {}
        }
        if !(1..=99).contains(&value) {
            return self.say("Slots are numbered 1 to 99.");
        }
        let a = if samples {
            self.sample
        } else {
            self.instrument
        };
        let b = value as usize - 1;
        let (x, y) = (a as u8 + 1, value as u8);
        match ask {
            Ask::Swap | Ask::Exchange => self.slots(samples, |s| {
                if samples {
                    s.samples.swap(a, b)
                } else {
                    s.instruments.swap(a, b)
                }
                if matches!(ask, Ask::Swap) {
                    s.renumber(samples, |n| {
                        if n == x {
                            y
                        } else if n == y {
                            x
                        } else {
                            n
                        }
                    })
                }
            }),
            Ask::Replace => {
                self.edit(0, |s| s.renumber(samples, |n| if n == x { y } else { n }));
                self.say(format!("The song now uses {y:02} wherever it used {x:02}."))
            }
            Ask::CopyInstrument => {
                let from = self.song.instruments.get(b).cloned();
                self.edit(0, |s| {
                    *s.instrument_mut(a) = *from.unwrap_or_else(blank_instrument)
                });
            }
            _ => {}
        }
    }
    /// Give a sample an instrument of its own, in the first free slot.
    pub fn host_sample(&mut self, sample: usize) {
        let free = (0..99).find(|&i| {
            self.song
                .instruments
                .get(i)
                .is_none_or(|v| *v == blank_instrument())
        });
        let Some(i) = free else {
            return self.say("All 99 instruments are in use.");
        };
        self.edit(0, |s| host(s, i, sample));
        self.instrument = i;
        self.say(format!("Created instrument {:02}.", i + 1));
    }
    /// Put new samples in empty slots and, when the song uses instruments, lay
    /// them out in an empty one with `fill`. It is one change with `more`,
    /// which also gets the instrument's number.
    pub fn place(
        &mut self,
        made: Vec<Sample>,
        what: &str,
        fill: impl FnOnce(&mut [u8; 554], &[usize]),
        more: impl FnOnce(&mut Song, &[usize], u8),
    ) -> Option<Vec<usize>> {
        let count = made.len();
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
                "{count} {what} need {count} empty sample slots, but only {} are left.",
                free.len()
            ));
            return None;
        }
        let instruments = self.song.instrument_mode();
        let blank = blank_instrument();
        let instrument =
            (0..99).find(|&i| self.song.instruments.get(i).is_none_or(|v| *v == blank));
        if instruments && instrument.is_none() {
            self.say("All 99 instruments are in use.");
            return None;
        }
        let at = instrument.unwrap_or(0);
        self.edit(0, |song| {
            for (s, &i) in made.into_iter().zip(&free) {
                *song.sample_mut(i) = s
            }
            if instruments {
                let v = song.instrument_mut(at);
                *v = *blank;
                fill(v, &free);
            }
            more(song, &free, at as u8 + 1)
        });
        if instruments {
            self.instrument = at
        }
        Some(free)
    }
    pub fn enable_instruments(&mut self, fill: bool) {
        self.edit(0, |s| {
            let flags = s.flags() | 4;
            put16(&mut s.head, 44, flags);
            if fill {
                for i in 0..s.samples.len() {
                    if s.samples[i].has_data() {
                        host(s, i, i)
                    }
                }
            }
        });
        self.instrument = self.sample;
    }

    // Instruments (F4)
    pub fn tab_fields(&self) -> &'static [Field] {
        [INSTRUMENT, fields::VOLUME_ENV, PAN_ENV, PITCH_ENV][self.tab]
    }
    pub fn instruments_key(&mut self, k: &Key) {
        if self.synth.open {
            return self.synth_key(k);
        }
        let i = self.instrument;
        if k.alt() && !self.lower && self.instrument_command(k) {
            return;
        }
        if self.lower {
            if matches!(k.code, code::TAB | code::ESCAPE) {
                self.lower = false;
            } else if self.tab == 0 {
                self.map_key(k)
            } else {
                self.envelope_key(k)
            }
            return;
        }
        let all = self.tab_fields();
        let tab = self.tab;
        let focused = self.form.focus.is_some();
        let act = self.form.key(all, &*self.ins(), k);
        self.lower = focused && self.form.focus.is_none() && k.code == code::TAB;
        match act {
            Act::None if self.form.focus.is_none() => {
                self.list_key(k);
            }
            Act::Set(n, v) => {
                self.edit(self.merging(i, n + tab * 100), |s| {
                    let b = s.instrument_mut(i);
                    let f = &all[n];
                    let point = tab > 0 && f.kind == Kind::Num(0, 24);
                    if !point {
                        return f.set(b, v);
                    }
                    let env = ENVELOPES[tab - 1];
                    let last = nodes(b, env) as i64 - 1;
                    f.set(b, v.min(last));
                    // Keep each loop's beginning before its end.
                    let begin = (f.at - env) & !1;
                    if b[env + begin] > b[env + begin + 1] {
                        let v = b[f.at];
                        b[env + begin] = v;
                        b[env + begin + 1] = v;
                    }
                });
            }
            Act::Text(n, t) => {
                self.edit(self.merging(i, n), |s| {
                    all[n].set_text(s.instrument_mut(i), &t)
                });
            }
            _ => {}
        }
    }
    fn instrument_command(&mut self, k: &Key) -> bool {
        let i = self.instrument;
        match k.lower() {
            b'c' => {
                self.edit(0, |s| s.instrument_mut(i)[0x20..0x3A].fill(0));
            }
            b'd' => {
                self.edit(0, |s| *s.instrument_mut(i) = *blank_instrument());
                self.say("Cleared. Ctrl-Backspace or Cmd-Z brings it back.")
            }
            b'o' => {
                if self.song.instruments.get(i).is_none() {
                    self.say("This instrument is empty.")
                } else {
                    let name = self.song.instrument_name(i + 1).replace(['/', ':'], "-");
                    let name = if name.trim().is_empty() {
                        format!("Instrument {:02}", i + 1)
                    } else {
                        name.trim().into()
                    };
                    self.request = Some(Request::SaveInstrument(name + ".iti"))
                }
            }
            b'y' => self.start_synth(),
            b'p' => self.number("Copy settings from instrument", "1", Ask::CopyInstrument),
            b'r' => self.number("Use another instrument in its place", "1", Ask::Replace),
            b's' => self.number(
                "Swap with instrument, keeping the song the same",
                "1",
                Ask::Swap,
            ),
            b'x' => self.number(
                "Exchange with instrument, in the list only",
                "1",
                Ask::Exchange,
            ),
            _ => return false,
        }
        true
    }
    fn map_key(&mut self, k: &Key) {
        let (i, row) = (self.instrument, self.map_row);
        if k.alt() {
            let by = match k.code {
                code::UP => 1,
                code::DOWN => -1,
                _ if k.lower() == b'a' => {
                    let n = self.ins()[0x41 + row * 2];
                    self.edit(0, |s| {
                        let b = s.instrument_mut(i);
                        (0..120).for_each(|k| b[0x41 + k * 2] = n)
                    });
                    return self.say(format!("Every note now plays sample {n:02}."));
                }
                _ => return,
            };
            self.edit(0, |s| {
                let b = s.instrument_mut(i);
                (0..120).for_each(|k| b[0x40 + k * 2] = crate::block::shift(b[0x40 + k * 2], by))
            });
            return;
        }
        if let Some(by) = k.step(12) {
            self.typed.clear();
            self.map_row = moved(row, by, 120);
            return;
        }
        match k.code {
            code::LEFT => self.map_sample = false,
            code::RIGHT => self.map_sample = true,
            _ if self.map_sample => {
                if let Some(d) = k.digit() {
                    let old = self.ins()[0x41 + row * 2];
                    let v = if self.typed.is_empty() {
                        d
                    } else {
                        old % 10 * 10 + d
                    };
                    self.edit(0, |s| s.instrument_mut(i)[0x41 + row * 2] = v);
                    self.typed.push('0');
                    if self.typed.len() == 2 {
                        self.typed.clear();
                        self.map_row = (row + 1).min(119)
                    }
                } else if k.ch == b'.' {
                    self.edit(0, |s| s.instrument_mut(i)[0x41 + row * 2] = 0);
                    self.map_row = (row + 1).min(119)
                }
            }
            _ => {
                if let Some(n) = k.note(self.editor.octave) {
                    self.edit(0, |s| s.instrument_mut(i)[0x40 + row * 2] = n);
                    self.map_row = (row + 1).min(119)
                }
            }
        }
    }
    fn envelope_key(&mut self, k: &Key) {
        let i = self.instrument;
        let env = ENVELOPES[self.tab - 1];
        if nodes(&*self.ins(), env) == 0 {
            // Some files leave unused envelopes empty.
            self.edit(0, |s| {
                s.instrument_mut(i)[env + 1..env + 82]
                    .copy_from_slice(&blank_instrument()[env + 1..env + 82])
            });
        }
        let b = self.ins();
        self.node = self.node.min(nodes(&*b, env).max(1) - 1);
        let node = self.node;
        let (at, value) = (tick(&*b, env, node) as i64, level(&*b, env, node));
        let (right, up) = match (k.code, k.alt(), k.shift()) {
            (code::LEFT, false, false) => {
                self.node = node.saturating_sub(1);
                return;
            }
            (code::RIGHT, false, false) => {
                self.node = (node + 1).min(nodes(&*b, env) - 1);
                return;
            }
            (code::LEFT, true, _) => (-8, 0),
            (code::RIGHT, true, _) => (8, 0),
            (code::LEFT, ..) => (-1, 0),
            (code::RIGHT, ..) => (1, 0),
            (code::UP, false, false) => (0, 1),
            (code::DOWN, false, false) => (0, -1),
            (code::UP, ..) => (0, 8),
            (code::DOWN, ..) => (0, -8),
            (code::HOME, ..) => {
                self.node = 0;
                return;
            }
            (code::END, ..) => {
                self.node = nodes(&*b, env) - 1;
                return;
            }
            (code::INSERT | code::RETURN | code::ENTER, ..) => {
                let mut ok = false;
                self.edit(0, |s| ok = add_node(s.instrument_mut(i), env, node));
                if ok {
                    self.node += 1
                } else {
                    self.say("There is no room for another point here.")
                }
                return;
            }
            (code::DELETE | code::BACKSPACE, ..) => {
                let mut ok = false;
                self.edit(0, |s| ok = remove_node(s.instrument_mut(i), env, node));
                self.node = node.min(nodes(&*self.ins(), env) - 1);
                if !ok {
                    self.say("An envelope keeps its first point and at least one more.")
                }
                return;
            }
            (code::SPACE, ..) => {
                self.edit(0, |s| s.instrument_mut(i)[env] ^= 1);
                return;
            }
            _ => {
                self.list_key(k);
                return;
            }
        };
        self.edit(self.merging(i, 1000 + self.tab * 100 + node), |s| {
            set_node(s.instrument_mut(i), env, node, at + right, value + up)
        });
    }
    fn envelope_at(&self, px: usize, py: usize) -> Option<(i64, i32)> {
        let (x, y, w, h) = GRAPH;
        if self.tab == 0 || px + 8 < x || px > x + w + 8 || py + 8 < y || py > y + h + 8 {
            return None;
        }
        let env = ENVELOPES[self.tab - 1];
        let b = self.ins();
        let (low, high) = bounds(env);
        let at = px.saturating_sub(x).min(w) * span(&*b, env) / w;
        let up = h - py.saturating_sub(y).min(h);
        Some((
            at as i64,
            low + ((up as i32 * (high - low)) as f32 / h as f32).round() as i32,
        ))
    }
    pub fn envelope_drag(&mut self, px: usize, py: usize) {
        if !self.lower {
            return;
        }
        if let Some((at, value)) = self.envelope_at(px, py) {
            let (i, node) = (self.instrument, self.node);
            let env = ENVELOPES[self.tab - 1];
            self.edit(self.merging(i, 1000 + self.tab * 100 + node), |s| {
                set_node(s.instrument_mut(i), env, node, at, value)
            });
        }
    }

    // Orders and channels (F11)
    fn set_order(&mut self, v: u8, merge: bool) {
        let at = self.order;
        let id = if merge { self.merging(at, 0) } else { 0 };
        self.edit(id, |s| {
            while s.orders.len() <= at {
                s.orders.push(255)
            }
            s.orders[at] = v;
            trim(&mut s.orders);
        });
    }
    pub fn orders_key(&mut self, k: &Key) {
        if self.on_channels {
            return self.channel_key(k);
        }
        if let Some(by) = k.step(16) {
            self.typed.clear();
            self.order = moved(self.order, by, 256);
            return;
        }
        let at = self.order;
        if let Some(d) = k.digit() {
            self.typed.push((b'0' + d) as char);
            let v = self.typed.parse::<u16>().unwrap_or(0);
            if v > 199 {
                self.typed.clear();
                return self.say("Patterns are numbered 0 to 199.");
            }
            self.set_order(v as u8, self.typed.len() > 1);
            if self.typed.len() == 3 {
                self.typed.clear();
                self.order = (at + 1).min(255)
            }
            return;
        }
        if !k.plain() {
            return;
        }
        self.typed.clear();
        let old = self.song.orders.get(at).copied().unwrap_or(255);
        match (k.code, k.lower()) {
            (code::TAB | code::RIGHT, _) => self.on_channels = true,
            (code::INSERT, _) => {
                self.edit(0, |s| {
                    if at < s.orders.len() {
                        s.orders.insert(at, 255);
                        s.orders.truncate(256)
                    }
                });
            }
            (code::BACKSPACE, _) if k.shift() => {
                self.orders_key(&Key {
                    code: code::INSERT,
                    ..Default::default()
                });
            }
            (code::DELETE | code::BACKSPACE, _) => {
                self.edit(0, |s| {
                    if at < s.orders.len() {
                        s.orders.remove(at);
                        trim(&mut s.orders)
                    }
                });
            }
            (_, b'+' | b'=') | (code::PAD_PLUS, _) => {
                self.set_order(254, false);
                self.order = (at + 1).min(255)
            }
            (_, b'-' | b'.') | (code::PAD_MINUS, _) => {
                self.set_order(255, false);
                self.order = (at + 1).min(255)
            }
            (_, b'n') => {
                // Continue with the pattern after the one above.
                let before = self.song.orders[..at.min(self.song.orders.len())]
                    .iter()
                    .rev()
                    .find(|&&v| v < 200)
                    .map_or(0, |&v| (v + 1).min(199));
                self.edit(0, |s| {
                    while s.orders.len() < at {
                        s.orders.push(255)
                    }
                    if s.orders.get(at) == Some(&255) {
                        s.orders[at] = before
                    } else {
                        s.orders.insert(at, before)
                    }
                    s.orders.truncate(256);
                });
                self.order = (at + 1).min(255)
            }
            (_, b'g') if old < 200 => self.open_order(old),
            _ if k.enter() && old < 200 => self.open_order(old),
            _ => {}
        }
    }
    fn open_order(&mut self, pattern: u8) {
        self.show(View::Pattern);
        self.editor.row = 0;
        self.show_pattern(pattern as usize)
    }
    fn channel_key(&mut self, k: &Key) {
        let ch = self.selected;
        if let Some(by) = k.step(32) {
            self.typed.clear();
            self.selected = moved(ch, by, 64);
            return;
        }
        let at = if self.channel_volume { 128 } else { 64 } + ch;
        let top = self.song.head[at] & 128;
        let old = (self.song.head[at] & 127) as i64;
        let surround = !self.channel_volume && old == 100;
        let v = match (k.code, k.lower()) {
            (code::TAB | code::ESCAPE, _) => {
                self.on_channels = false;
                self.typed.clear();
                return;
            }
            (code::SPACE, _) => return self.mix(false),
            (code::LEFT, _) if surround => 64,
            (code::LEFT, _) => old - if k.plain() && !k.shift() { 1 } else { 8 },
            (code::RIGHT, _) if surround => 64,
            (code::RIGHT, _) => old + if k.plain() && !k.shift() { 1 } else { 8 },
            (_, b'l') if !self.channel_volume => 0,
            (_, b'm') if !self.channel_volume => 32,
            (_, b'r') if !self.channel_volume => 64,
            (_, b's') if !self.channel_volume => 100,
            _ => {
                let Some(d) = k.digit() else { return };
                if self.typed.len() >= 2 {
                    self.typed.clear()
                }
                self.typed.push((b'0' + d) as char);
                self.typed.parse().unwrap_or(0)
            }
        };
        let v = if v == 100 && !self.channel_volume {
            100
        } else {
            v.clamp(0, 64)
        };
        self.edit(self.merging(ch, at), |s| s.head[at] = top | v as u8);
    }

    // Song variables (F12)
    pub fn vars_key(&mut self, k: &Key) {
        if self.form.focus.is_none() {
            self.form.on(0);
            if k.code == code::TAB {
                return;
            }
        }
        match self.form.key(SONG, &self.song.head, k) {
            Act::Set(n, v) => {
                let f = &SONG[n];
                if f.label == "Control"
                    && v == 1
                    && !self.song.instrument_mode()
                    && self
                        .song
                        .instruments
                        .iter()
                        .all(|v| *v == blank_instrument())
                    && self.song.samples.iter().any(Sample::has_data)
                {
                    return self.confirm("Create an instrument for each sample?", Ask::Instruments);
                }
                self.edit(self.merging(0, n), |s| f.set(&mut s.head, v));
            }
            Act::Text(n, t) => {
                self.edit(self.merging(0, n), |s| SONG[n].set_text(&mut s.head, &t));
            }
            _ => {}
        }
    }

    // Song message (Shift-F9)
    pub fn message_key(&mut self, k: &Key) {
        let text = self.song.message.clone();
        self.caret = self.caret.min(text.len());
        let at = self.caret;
        let lines = message_lines(&text);
        let line = lines.iter().rposition(|l| l.0 <= at).unwrap_or(0);
        let column = at - lines[line].0;
        if let code::UP | code::DOWN | code::PAGE_UP | code::PAGE_DOWN = k.code {
            let to = moved(line, k.step(30).unwrap(), lines.len());
            let (start, end) = lines[to];
            let end = if to + 1 < lines.len() && lines[to + 1].0 == end {
                end - 1
            } else {
                end
            };
            self.caret = (start + column).min(end);
            return;
        }
        self.caret = match k.code {
            code::LEFT => at.saturating_sub(1),
            code::RIGHT => (at + 1).min(text.len()),
            code::HOME => lines[line].0,
            code::END => lines[line].1,
            code::BACKSPACE if at > 0 => {
                self.edit(self.merging(0, 1), |s| {
                    Arc::make_mut(&mut s.message).remove(at - 1);
                });
                at - 1
            }
            code::DELETE if at < text.len() => {
                self.edit(self.merging(0, 2), |s| {
                    Arc::make_mut(&mut s.message).remove(at);
                });
                at
            }
            _ => {
                let c = if k.enter() { Some(13) } else { k.text() };
                let Some(c) = c else { return };
                if text.len() >= MESSAGE_MAX {
                    return self.say("The message is full.");
                }
                self.edit(self.merging(0, 1), |s| {
                    Arc::make_mut(&mut s.message).insert(at, c)
                });
                at + 1
            }
        };
    }

    // MIDI, Ableton Live and filter macros (Shift-F1)
    pub fn midi_key(&mut self, k: &Key) {
        if self.form.focus.is_none() {
            self.form.on(0);
            if k.code == code::TAB {
                return;
            }
        }
        let all = midi_fields();
        let focus = self.form.focus.unwrap();
        let bytes = if focus < MIDI.len() {
            self.settings.to_vec()
        } else {
            macros(&self.song)
        };
        match self.form.key(&all, &bytes, k) {
            Act::Set(n, v) if n < MIDI.len() => {
                let mut settings = self.settings;
                MIDI[n].set(&mut settings, v);
                self.change_settings(settings)
            }
            Act::Text(n, t) => {
                let mut bytes = bytes;
                all[n].set_text(&mut bytes, &t);
                self.edit(self.merging(0, n), |s| s.midi = Arc::new(bytes));
            }
            _ => {}
        }
    }

    pub fn list_click(&mut self, px: usize, py: usize, double: bool) {
        if self.view == View::Samples && self.chop_ok() {
            return self.chop_click(px, py, double);
        }
        if self.synth.open && matches!(self.view, View::Samples | View::Instruments) {
            return self.synth_click(px, py);
        }
        let (x, y) = (px / 8, py / 8);
        let row = y.wrapping_sub(TOP);
        let fields = match self.view {
            View::Samples => SAMPLE,
            View::Instruments => self.tab_fields(),
            View::Vars => SONG,
            View::Midi => MIDI,
            _ => &[],
        };
        let left = if matches!(self.view, View::Samples | View::Instruments) {
            32
        } else {
            0
        };
        if x >= left
            && let Some(i) = fields.iter().position(|f| f.y == y)
        {
            self.lower = false;
            self.form.on(i);
            if double && fields[i].cycles() {
                self.press_key(Key {
                    code: code::SPACE,
                    ..Default::default()
                })
            }
            return;
        }
        match self.view {
            View::Samples | View::Instruments if x < 32 && row < ROWS => {
                self.form.off();
                self.lower = false;
                let samples = self.view == View::Samples;
                let index = if samples {
                    &mut self.sample
                } else {
                    &mut self.instrument
                };
                if double {
                    self.browse_for(if samples {
                        Want::Sample
                    } else {
                        Want::Instrument
                    })
                } else {
                    *index = (first(*index, ROWS, 99) + row).min(98);
                    self.node = 0
                }
            }
            View::Instruments if y == 10 && x >= 33 => {
                if let Some(t) = crate::views::instrument_tab_at(x) {
                    self.set_tab(t)
                }
            }
            View::Instruments if self.tab == 0 && (37..47).contains(&y) => {
                self.form.off();
                self.lower = true;
                self.typed.clear();
                self.map_row = first(self.map_row, 10, 120) + y - 37;
                self.map_sample = x >= 48;
            }
            View::Instruments => {
                let Some((at, value)) = self.envelope_at(px, py) else {
                    return;
                };
                self.form.off();
                self.lower = true;
                let (b, env) = (self.ins(), ENVELOPES[self.tab - 1]);
                let far = |n: &usize| {
                    let dx =
                        (tick(&*b, env, *n) as i64 - at) * GRAPH.2 as i64 / span(&*b, env) as i64;
                    let dy = (level(&*b, env, *n) - value) as i64 * GRAPH.3 as i64 / 64;
                    dx * dx + dy * dy
                };
                let node = (0..nodes(&*b, env)).min_by_key(far).unwrap_or(0);
                self.node = node;
                if double && far(&node) > 100 {
                    // Add a point to the left or right of the nearest one.
                    let i = self.instrument;
                    let after = if (tick(&*b, env, node) as i64) < at {
                        node
                    } else {
                        node.saturating_sub(1)
                    };
                    let mut ok = false;
                    self.edit(0, |s| {
                        let b = s.instrument_mut(i);
                        ok = add_node(b, env, after);
                        if ok {
                            set_node(b, env, after + 1, at, value)
                        }
                    });
                    if ok {
                        self.node = after + 1
                    }
                }
            }
            View::Orders if x < 18 && row < ROWS => {
                self.on_channels = false;
                self.typed.clear();
                if double {
                    self.orders_key(&Key {
                        code: code::RETURN,
                        ..Default::default()
                    })
                } else {
                    self.order = (first(self.order, ROWS, 256) + row).min(255)
                }
            }
            View::Orders if row < 32 => {
                self.on_channels = true;
                self.typed.clear();
                self.selected = row + if x < 50 { 0 } else { 32 };
                if double {
                    self.mix(false)
                }
            }
            View::Message if (12..47).contains(&y) => {
                let lines = message_lines(&self.song.message);
                let line = lines.iter().rposition(|l| l.0 <= self.caret).unwrap_or(0);
                let to = (first(line, 35, lines.len()) + y - 12).min(lines.len() - 1);
                self.caret = (lines[to].0 + x.saturating_sub(2)).min(lines[to].1);
            }
            View::Midi if (30..30 + MACRO_ROWS).contains(&y) => {
                let at = self.form.focus.unwrap_or(0).saturating_sub(MIDI.len());
                self.form
                    .on(MIDI.len() + first(at, MACRO_ROWS, MACROS) + y - 30)
            }
            View::Midi if (22..24).contains(&y) => self.command(if y == 22 {
                crate::app::command::EXPORT_LIVE
            } else {
                crate::app::command::EXPORT_WAV
            }),
            _ => {}
        }
    }
}
fn trim(orders: &mut Vec<u8>) {
    while orders.last() == Some(&255) {
        orders.pop();
    }
}
fn host(s: &mut Song, instrument: usize, sample: usize) {
    let name = s.samples[sample].head[20..46].to_vec();
    let v = s.instrument_mut(instrument);
    *v = *blank_instrument();
    v[0x20..0x3A].copy_from_slice(&name);
    (0..120).for_each(|k| v[0x41 + k * 2] = sample as u8 + 1);
}
