// Every numeric or text setting is a described byte range in one of the raw
// IT headers, so the lists, drawing and editing need no code per setting.
use crate::input::{Key, code, moved};
use crate::song::{name, put_name};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Num(i64, i64),
    /// Low seven bits, leaving the top bit to a separate switch
    Low(i64, i64),
    Signed(i64, i64),
    /// On when any of the bits is set
    Flag(u8),
    /// On when the bit is clear
    Clear(u8),
    Choice(&'static [&'static str]),
    /// Off, forwards or ping-pong, from a use bit and the bit two above it
    Loop(u8),
    Note,
}
use Kind::*;
#[derive(Clone, Copy)]
pub struct Field {
    pub label: &'static str,
    pub y: usize,
    pub at: usize,
    pub size: usize,
    pub kind: Kind,
}
const fn f(label: &'static str, y: usize, at: usize, size: usize, kind: Kind) -> Field {
    Field {
        label,
        y,
        at,
        size,
        kind,
    }
}

pub const SONG: &[Field] = &[
    f("Song name", 12, 4, 26, Text),
    f("Initial tempo", 14, 51, 1, Num(31, 255)),
    f("Initial speed", 15, 50, 1, Num(1, 255)),
    f("Global volume", 17, 48, 1, Num(0, 128)),
    f("Mixing volume", 18, 49, 1, Num(0, 128)),
    f("Separation", 19, 52, 1, Num(0, 128)),
    f("Pitch wheel depth", 20, 53, 1, Num(0, 48)),
    f("Rows per beat", 22, 30, 1, Num(1, 64)),
    f("Rows per bar", 23, 31, 1, Num(1, 128)),
    f("Control", 25, 44, 1, Kind::Flag(4)),
    f("Playback", 26, 44, 1, Kind::Flag(1)),
    f("Pitch slides", 27, 44, 1, Kind::Flag(8)),
    f("Old effects", 28, 44, 1, Kind::Flag(16)),
    f("Compatible Gxx", 29, 44, 1, Kind::Flag(32)),
];
pub const SAMPLE: &[Field] = &[
    f("Sample name", 12, 20, 26, Text),
    f("DOS filename", 13, 4, 13, Text),
    f("Default volume", 15, 19, 1, Num(0, 64)),
    f("Global volume", 16, 17, 1, Num(0, 64)),
    f("Use default pan", 17, 47, 1, Kind::Flag(128)),
    f("Default pan", 18, 47, 1, Low(0, 64)),
    f("Speed of C-5", 20, 60, 4, Num(1, 9_999_999)),
    f("Loop", 21, 18, 1, Loop(16)),
    f("Loop begin", 22, 52, 4, Num(0, 99_999_999)),
    f("Loop end", 23, 56, 4, Num(0, 99_999_999)),
    f("Sustain loop", 24, 18, 1, Loop(32)),
    f("Sustain begin", 25, 64, 4, Num(0, 99_999_999)),
    f("Sustain end", 26, 68, 4, Num(0, 99_999_999)),
    f("Vibrato speed", 28, 76, 1, Num(0, 64)),
    f("Vibrato depth", 29, 77, 1, Num(0, 64)),
    f("Vibrato rate", 30, 78, 1, Num(0, 255)),
    f(
        "Vibrato wave",
        31,
        79,
        1,
        Choice(&["Sine", "Ramp down", "Square", "Random"]),
    ),
];
pub const INSTRUMENT: &[Field] = &[
    f("Instrument name", 12, 0x20, 26, Text),
    f(
        "New note action",
        14,
        0x11,
        1,
        Choice(&["Cut", "Continue", "Note off", "Note fade"]),
    ),
    f(
        "Duplicate check",
        15,
        0x12,
        1,
        Choice(&["Off", "Note", "Sample", "Instrument"]),
    ),
    f(
        "Duplicate action",
        16,
        0x13,
        1,
        Choice(&["Cut", "Note off", "Note fade"]),
    ),
    f("Fadeout", 18, 0x14, 2, Num(0, 256)),
    f("Global volume", 19, 0x18, 1, Num(0, 128)),
    f("Use default pan", 20, 0x19, 1, Clear(128)),
    f("Default pan", 21, 0x19, 1, Low(0, 64)),
    f("Pitch-pan amount", 22, 0x16, 1, Signed(-32, 32)),
    f("Pitch-pan centre", 23, 0x17, 1, Note),
    f("Random volume %", 24, 0x1A, 1, Num(0, 100)),
    f("Random pan", 25, 0x1B, 1, Num(0, 64)),
    f("Use filter cutoff", 27, 0x3A, 1, Kind::Flag(128)),
    f("Filter cutoff", 28, 0x3A, 1, Low(0, 127)),
    f("Use resonance", 29, 0x3B, 1, Kind::Flag(128)),
    f("Resonance", 30, 0x3B, 1, Low(0, 127)),
    f("MIDI channel", 32, 0x3C, 1, Num(0, 17)),
    f("MIDI program", 33, 0x3D, 1, Num(0, 255)),
    f("MIDI bank", 34, 0x3E, 2, Num(0, 65535)),
];
macro_rules! envelope {
    ($base:expr, $label:expr $(, $extra:expr)?) => {
        &[
            f($label, 12, $base, 1, Kind::Flag(1)),
            f("Carry", 13, $base, 1, Kind::Flag(8)),
            f("Envelope loop", 14, $base, 1, Kind::Flag(2)),
            f("Loop begin", 15, $base + 2, 1, Num(0, 24)),
            f("Loop end", 16, $base + 3, 1, Num(0, 24)),
            f("Sustain loop", 17, $base, 1, Kind::Flag(4)),
            f("Sustain begin", 18, $base + 4, 1, Num(0, 24)),
            f("Sustain end", 19, $base + 5, 1, Num(0, 24)),
            $($extra)?
        ]
    };
}
pub const VOLUME_ENV: &[Field] = envelope!(0x130, "Volume envelope");
pub const PAN_ENV: &[Field] = envelope!(0x182, "Panning envelope");
pub const PITCH_ENV: &[Field] = envelope!(
    0x1D4,
    "Pitch envelope",
    f("Controls filter", 20, 0x1D4, 1, Kind::Flag(128))
);
/// These bytes are the app's own settings, not part of a song.
pub const MIDI: &[Field] = &[
    f(
        "Notes to MIDI",
        12,
        0,
        1,
        Choice(&["Off", "MIDI instruments", "All channels"]),
    ),
    f("Send clock", 13, 1, 1, Kind::Flag(1)),
    f("MIDI keyboard in", 14, 2, 1, Kind::Flag(1)),
    f("Follow start/stop", 15, 3, 1, Kind::Flag(1)),
];

const OCTAVES: Kind = Choice(&["32'", "16'", "8'", "4'", "2'"]);
/// A synthesizer patch. The layout is in `synth::at`.
pub const SYNTH: &[Field] = &[
    f("Name", 12, 0, 26, Text),
    f(
        "Oscillator 1",
        13,
        26,
        1,
        Choice(&[
            "Triangle",
            "Saw-triangle",
            "Sawtooth",
            "Square",
            "Wide pulse",
            "Narrow pulse",
        ]),
    ),
    f("  Range", 14, 27, 1, OCTAVES),
    f("  Level", 15, 30, 1, Num(0, 100)),
    f(
        "Oscillator 2",
        16,
        31,
        1,
        Choice(&[
            "Triangle",
            "Saw-triangle",
            "Sawtooth",
            "Square",
            "Wide pulse",
            "Narrow pulse",
        ]),
    ),
    f("  Range", 17, 32, 1, OCTAVES),
    f("  Semitones", 18, 33, 1, Signed(-12, 12)),
    f("  Cents", 19, 34, 1, Signed(-50, 50)),
    f("  Level", 20, 35, 1, Num(0, 100)),
    f(
        "Oscillator 3",
        21,
        36,
        1,
        Choice(&[
            "Triangle",
            "Reverse saw",
            "Sawtooth",
            "Square",
            "Wide pulse",
            "Narrow pulse",
        ]),
    ),
    f("  Range", 22, 37, 1, OCTAVES),
    f("  Semitones", 23, 38, 1, Signed(-12, 12)),
    f("  Cents", 24, 39, 1, Signed(-50, 50)),
    f("  Level", 25, 40, 1, Num(0, 100)),
    f("Noise level", 26, 41, 1, Num(0, 100)),
    f("Filter cutoff", 28, 42, 1, Num(0, 100)),
    f("  Emphasis", 29, 43, 1, Num(0, 100)),
    f("  Contour amount", 30, 44, 1, Num(0, 100)),
    f(
        "  Keyboard",
        31,
        45,
        1,
        Choice(&["Off", "One third", "Two thirds", "Full"]),
    ),
    f("  Attack ms", 32, 46, 2, Num(1, 3000)),
    f("  Decay ms", 33, 48, 2, Num(10, 3000)),
    f("  Sustain", 34, 50, 1, Num(0, 100)),
    f("Loudness attack ms", 36, 51, 2, Num(1, 3000)),
    f("  Decay ms", 37, 53, 2, Num(10, 3000)),
    f("  Sustain", 38, 55, 1, Num(0, 100)),
    f("  Release", 39, 56, 1, Choice(&["Short", "As the decay"])),
    f("Pitch sweep", 41, 57, 1, Signed(-48, 48)),
];

const NOTES: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];
pub fn note(n: u8) -> String {
    match n {
        0..=119 => format!("{}{}", NOTES[n as usize % 12], n / 12),
        254 => "^^^".into(),
        255 => "===".into(),
        _ => "~~~".into(),
    }
}
pub fn pan(v: i64) -> String {
    match v {
        100 => "Surround".into(),
        0 => "0 Left".into(),
        32 => "32 Middle".into(),
        64 => "64 Right".into(),
        _ => v.to_string(),
    }
}

impl Field {
    fn raw(&self, b: &[u8]) -> i64 {
        b[self.at..self.at + self.size]
            .iter()
            .rev()
            .fold(0, |v, &x| v << 8 | x as i64)
    }
    pub fn get(&self, b: &[u8]) -> i64 {
        let v = self.raw(b);
        match self.kind {
            Text => 0,
            Num(..) | Choice(_) | Note => v,
            Low(..) => v & 127,
            Signed(..) => v as u8 as i8 as i64,
            Kind::Flag(m) => i64::from(v as u8 & m != 0),
            Clear(m) => i64::from(v as u8 & m == 0),
            Loop(m) => match (v as u8 & m != 0, v as u8 & (m << 2) != 0) {
                (false, _) => 0,
                (_, false) => 1,
                _ => 2,
            },
        }
    }
    pub fn range(&self) -> (i64, i64) {
        match self.kind {
            Text => (0, 0),
            Num(a, b) | Low(a, b) | Signed(a, b) => (a, b),
            Kind::Flag(_) | Clear(_) => (0, 1),
            Choice(c) => (0, c.len() as i64 - 1),
            Loop(_) => (0, 2),
            Note => (0, 119),
        }
    }
    pub fn set(&self, b: &mut [u8], v: i64) {
        let (low, high) = self.range();
        let v = v.clamp(low, high);
        let old = b[self.at];
        let bit = |m: u8, on: bool| old & !m | if on { m } else { 0 };
        match self.kind {
            Text => {}
            Low(..) => b[self.at] = old & 128 | v as u8,
            Kind::Flag(m) => b[self.at] = bit(m, v != 0),
            Clear(m) => b[self.at] = bit(m, v == 0),
            Loop(m) => {
                b[self.at] =
                    old & !(m | m << 2) | if v > 0 { m } else { 0 } | if v > 1 { m << 2 } else { 0 }
            }
            _ => {
                for (i, x) in b[self.at..self.at + self.size].iter_mut().enumerate() {
                    *x = (v >> (8 * i)) as u8
                }
            }
        }
    }
    /// Whether space and return step through the values.
    pub fn cycles(&self) -> bool {
        matches!(self.kind, Kind::Flag(_) | Clear(_) | Choice(_) | Loop(_))
    }
    pub fn text(&self, b: &[u8]) -> String {
        name(&b[self.at..self.at + self.size])
    }
    pub fn set_text(&self, b: &mut [u8], text: &str) {
        put_name(&mut b[self.at..self.at + self.size], text)
    }
    pub fn show(&self, b: &[u8]) -> String {
        let v = self.get(b);
        match self.kind {
            Text => self.text(b),
            Kind::Flag(m) if self.at == 44 && self.y >= 25 => match (m, v != 0) {
                (4, true) => "Instruments",
                (4, false) => "Samples",
                (1, true) => "Stereo",
                (1, false) => "Mono",
                (8, true) => "Linear",
                (8, false) => "Amiga",
                (_, true) => "On",
                _ => "Off",
            }
            .into(),
            Kind::Flag(_) | Clear(_) => if v != 0 { "On" } else { "Off" }.into(),
            Choice(c) => c.get(v as usize).copied().unwrap_or("?").into(),
            Loop(_) => ["Off", "On forwards", "On ping-pong"][v as usize].into(),
            Note => note(v as u8),
            Low(0, 64) => pan(v),
            Num(0, 17) => match v {
                0 => "Off".into(),
                17 => "Mapped".into(),
                _ => v.to_string(),
            },
            Num(0, 255) if self.at == 0x3D && v > 127 => "Off".into(),
            Num(0, 65535) if v == 65535 => "Off".into(),
            _ => v.to_string(),
        }
    }
}

/// Which field has the keyboard, and a number that is still being typed.
#[derive(Default)]
pub struct Form {
    pub focus: Option<usize>,
    pub typed: String,
}
#[derive(PartialEq, Debug)]
pub enum Act {
    None,
    Done,
    Set(usize, i64),
    Text(usize, String),
}
impl Form {
    pub fn on(&mut self, index: usize) {
        self.focus = Some(index);
        self.typed.clear();
    }
    pub fn off(&mut self) {
        self.focus = None;
        self.typed.clear();
    }
    /// Values apply as they change. A typed number that is still out of range
    /// waits, so 1 2 5 can pass through 1 and 12 on its way to a tempo.
    pub fn key(&mut self, fields: &[Field], b: &[u8], k: &Key) -> Act {
        let Some(i) = self.focus else {
            return Act::None;
        };
        let f = fields[i];
        if let Some(by) = k.step(6) {
            let typed = std::mem::take(&mut self.typed);
            self.focus = Some(moved(i, by, fields.len()));
            return match typed.parse() {
                Ok(v) => Act::Set(i, v),
                _ => Act::Done,
            };
        }
        if matches!(k.code, code::TAB | code::ESCAPE) || k.enter() {
            let typed = std::mem::take(&mut self.typed).parse();
            if k.enter() && f.cycles() {
                return Act::Set(i, (f.get(b) + 1) % (f.range().1 + 1));
            }
            self.focus = k.enter().then(|| moved(i, 1, fields.len()));
            return match typed {
                Ok(v) => Act::Set(i, v),
                _ => Act::Done,
            };
        }
        if f.kind == Text {
            let mut text = f.text(b);
            // The stored name is trimmed, so a space at the end is kept here.
            if !self.typed.is_empty() {
                text.push_str(&self.typed)
            }
            if k.code == code::BACKSPACE {
                if k.ctrl() || k.mods & crate::input::CMD != 0 {
                    text.clear()
                } else {
                    text.pop();
                }
            } else if let Some(c) = k.text() {
                if text.len() + 1 < f.size {
                    text.push(c as char)
                }
            } else {
                return Act::None;
            }
            self.typed = " ".repeat(text.len() - text.trim_end().len());
            return Act::Text(i, text);
        }
        let (low, high) = f.range();
        if matches!(k.code, code::LEFT | code::RIGHT) {
            self.typed.clear();
            let big = high - low > 10_000;
            let step = match (k.shift() || k.alt(), k.ctrl(), big) {
                (false, false, _) => 1,
                (true, _, false) => 8,
                (_, _, false) => 4,
                (true, _, true) => 256,
                (_, _, true) => 16,
            };
            let by = if k.code == code::LEFT { -step } else { step };
            return Act::Set(i, f.get(b) + by);
        }
        if f.cycles() {
            return if k.code == code::SPACE {
                Act::Set(i, (f.get(b) + 1) % (high + 1))
            } else {
                Act::None
            };
        }
        if k.code == code::BACKSPACE {
            self.typed.pop();
            return Act::Done;
        }
        if let Some(c) = k.text()
            && (c.is_ascii_digit() || (c == b'-' && low < 0 && self.typed.is_empty()))
        {
            if self.typed.len() >= high.to_string().len() + usize::from(self.typed.starts_with('-'))
            {
                self.typed.clear()
            }
            self.typed.push(c as char);
            return match self.typed.parse::<i64>() {
                Ok(v) if (low..=high).contains(&v) => Act::Set(i, v),
                _ => Act::Done,
            };
        }
        Act::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_passes_through_values_below_the_range() {
        let song = crate::song::Song::blank();
        let mut head = song.head;
        let mut form = Form::default();
        let i = SONG
            .iter()
            .position(|f| f.label == "Initial tempo")
            .unwrap();
        form.on(i);
        for (c, value) in [(b'1', 125), (b'4', 125), (b'0', 140)] {
            let k = Key {
                ch: c,
                ..Default::default()
            };
            if let Act::Set(i, v) = form.key(SONG, &head, &k) {
                SONG[i].set(&mut head, v)
            }
            assert_eq!(head[51], value);
        }
        form.on(0);
        for c in b"A B" {
            let k = Key {
                ch: *c,
                ..Default::default()
            };
            let Act::Text(i, t) = form.key(SONG, &head, &k) else {
                panic!()
            };
            SONG[i].set_text(&mut head, &t);
        }
        assert_eq!(SONG[0].text(&head), "A B");
    }

    #[test]
    fn fields_share_bytes_without_disturbing_each_other() {
        let mut h = crate::sample::Sample::default().head;
        let by = |l: &str| *SAMPLE.iter().find(|f| f.label == l).unwrap();
        by("Loop").set(&mut h, 2);
        by("Sustain loop").set(&mut h, 1);
        assert_eq!(h[18], 16 | 64 | 32);
        by("Loop").set(&mut h, 0);
        assert_eq!((h[18], by("Sustain loop").get(&h)), (32, 1));
        by("Use default pan").set(&mut h, 1);
        by("Default pan").set(&mut h, 99);
        assert_eq!((h[47], by("Default pan").get(&h)), (128 | 64, 64));
        by("Speed of C-5").set(&mut h, 44100);
        assert_eq!(by("Speed of C-5").show(&h), "44100");
        let i = INSTRUMENT
            .iter()
            .find(|f| f.label.contains("amount"))
            .unwrap();
        let mut b = *crate::song::blank_instrument();
        i.set(&mut b, -9);
        assert_eq!(i.show(&b), "-9");
    }
    #[test]
    fn every_field_fits_its_header() {
        for (fields, size) in [
            (SONG, 192),
            (SAMPLE, 80),
            (INSTRUMENT, 554),
            (VOLUME_ENV, 554),
            (PAN_ENV, 554),
            (PITCH_ENV, 554),
            (MIDI, 8),
            (SYNTH, 60),
        ] {
            for f in fields {
                assert!(f.at + f.size <= size && f.y < 47, "{}", f.label);
            }
        }
    }
}
