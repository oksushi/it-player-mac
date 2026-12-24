// The synthesizer screen (Alt-Y on the sample and instrument screens). It
// edits a patch and turns it into samples and an instrument.
use crate::{
    app::{App, View},
    fields::{Act, Kind, SYNTH, note},
    input::{Key, code, moved},
    player::Note,
    sample::Sample,
    screen::Screen,
    song::long,
    synth::{self, Patch, ROOTS},
};

pub struct Synth {
    pub open: bool,
    pub patch: Patch,
    preset: usize,
    /// The note last played, by its place in `ROOTS`
    zone: usize,
    /// What the notes in `made` were rendered from
    from: Patch,
    /// The sample for each of `ROOTS`, once it has been needed
    made: [Option<Sample>; ROOTS.len()],
}
impl Default for Synth {
    fn default() -> Self {
        Self {
            open: false,
            patch: synth::preset(0),
            preset: 0,
            zone: 3,
            from: synth::preset(0),
            made: Default::default(),
        }
    }
}
impl Synth {
    /// The sample for the note that is shown
    fn shown(&self) -> Option<&Sample> {
        self.made[self.zone].as_ref()
    }
}
/// The slot past the end of the list, for sounds that are not in the song
pub const TRIAL: u8 = 100;

impl App {
    pub fn start_synth(&mut self) {
        self.chop = None;
        self.form.off();
        self.synth.open = true;
        self.render_synth()
    }
    /// Render the note that is shown, unless it is up to date.
    pub fn render_synth(&mut self) {
        let s = &mut self.synth;
        if !s.open {
            return;
        }
        // The name makes no difference to the sound.
        if s.from[26..] != s.patch[26..] {
            s.made = Default::default();
            s.from = s.patch;
        }
        if s.shown().is_some() {
            return;
        }
        s.made[s.zone] = Some(synth::sample(&s.patch, ROOTS[s.zone]));
        self.dirty = true;
    }
    /// Play the patch while a key is down. It has one voice.
    pub fn press_synth(&mut self, code: u16, key: u8, volume: u8) {
        self.release(code);
        self.synth.zone = synth::zone(key);
        self.render_synth();
        if !self.ensure() {
            return;
        }
        let (Some(p), Some(sample)) = (&self.player, self.synth.shown()) else {
            return;
        };
        p.lend(sample, &synth::trial(&self.synth.from, self.song.tempo()));
        let n = Note {
            channel: self.spare(),
            note: key,
            number: TRIAL,
            volume,
            sample: !self.song.instrument_mode(),
        };
        self.hold(code, n)
    }
    /// The note that ends a trial note, if it needs one.
    pub fn end_synth(&self) -> Option<u8> {
        let s = self.synth.shown()?;
        if self.song.instrument_mode() {
            Some(255)
        } else {
            (s.head[18] & 16 != 0).then_some(254)
        }
    }
    fn step_preset(&mut self, by: isize) {
        let s = &mut self.synth;
        s.preset = moved(s.preset, by, synth::presets());
        s.patch = synth::preset(s.preset);
        self.form.off();
    }
    pub fn synth_key(&mut self, k: &Key) {
        if k.alt() && k.lower() == b'y' {
            return self.keep_synth();
        }
        let act = self.form.key(SYNTH, &self.synth.patch, k);
        let typing = self.form.focus.is_some_and(|i| SYNTH[i].kind == Kind::Text);
        let focused = self.form.focus.is_some();
        match act {
            Act::Set(n, v) => SYNTH[n].set(&mut self.synth.patch, v),
            Act::Text(n, t) => SYNTH[n].set_text(&mut self.synth.patch, &t),
            Act::None if !typing => match k.code {
                code::ESCAPE => self.synth.open = false,
                code::TAB => self.form.on(1),
                code::UP if !focused => self.step_preset(-1),
                code::DOWN if !focused => self.step_preset(1),
                _ if k.enter() => self.keep_synth(),
                _ if k.plain() && matches!(k.ch, b'[' | b']') => {
                    let o = self.editor.octave as isize;
                    let by = if k.ch == b'[' { -1 } else { 1 };
                    self.editor.octave = (o + by).clamp(0, 8) as u8
                }
                _ => {
                    if let Some(n) = k.note(self.editor.octave)
                        && !k.repeat
                    {
                        self.press_synth(k.code, n, 255)
                    }
                }
            },
            _ => {}
        }
        // While an arrow is held down, wait for it to come up.
        if !k.repeat {
            self.render_synth()
        }
    }
    fn keep_synth(&mut self) {
        let patch = self.synth.patch;
        if !self.song.instrument_mode() {
            // Without instruments there is one sample for every key.
            let made = vec![synth::sample(&patch, 60)];
            if let Some(slots) = self.place(made, "sounds", |_, _| {}, |_, _, _| {}) {
                self.show(View::Samples);
                self.synth.open = false;
                self.sample = slots[0];
                self.form.off();
                self.say(format!(
                    "Made sample {:02}. Turn instruments on with Control on F12 for one per octave.",
                    slots[0] + 1
                ))
            }
            return;
        }
        let tempo = self.song.tempo();
        let made = synth::samples(&patch);
        let kept = self.place(
            made,
            "sounds",
            |v, slots| synth::fill(v, &patch, slots, tempo),
            |_, _, _| {},
        );
        if let Some(slots) = kept {
            self.show(View::Instruments);
            self.synth.open = false;
            self.form.off();
            self.set_tab(0);
            self.say(format!(
                "Made instrument {:02} from samples {:02} to {:02}.",
                self.instrument + 1,
                slots[0] + 1,
                slots[slots.len() - 1] + 1
            ))
        }
    }
    #[cfg(test)]
    pub fn synth_made(&self) -> [bool; ROOTS.len()] {
        self.synth.made.each_ref().map(Option::is_some)
    }
    pub fn synth_click(&mut self, px: usize, py: usize) {
        let (x, y) = (px / 8, py / 8);
        if x < FIELDS {
            if let Some(i) = SYNTH.iter().position(|f| f.y == y) {
                self.form.on(i)
            }
        } else if (LIST..LIST + synth::presets()).contains(&y) {
            self.synth.preset = y - LIST;
            self.step_preset(0);
            self.render_synth()
        }
    }
}

/// The settings end at this column. The presets start at this row.
const FIELDS: usize = 40;
const LIST: usize = 15;

impl Screen {
    pub fn synth(&mut self, a: &App) {
        let s = &a.synth;
        self.text(1, 10, 0, "Synthesizer, after the Minimoog Model D");
        self.form(1, 20, SYNTH, &s.patch, &a.form);
        self.text(43, LIST - 2, 0, "Presets");
        self.panel(42, LIST - 1, 37, synth::presets() + 2, 0);
        for i in 0..synth::presets() {
            let on = i == s.preset;
            if on {
                self.rect(42 * 8 + 2, (LIST + i) * 8, 292, 8, 4)
            }
            let name = synth::name(&synth::preset(i));
            self.text(44, LIST + i, if on { 5 } else { 3 }, &name)
        }
        if let Some(sample) = s.shown() {
            let v = &sample.pcm.left;
            self.text(
                43,
                25,
                0,
                &format!(
                    "{}   {:.2} s{}",
                    note(ROOTS[s.zone]),
                    v.len() as f64 / synth::RATE as f64,
                    if sample.head[18] & 16 != 0 {
                        ", loops from the line"
                    } else {
                        ""
                    }
                ),
            );
            self.panel(42, 26, 37, 12, 0);
            const X: usize = 42 * 8 + 4;
            const W: usize = 37 * 8 - 8;
            self.wave(v, X, 32 * 8, W, 44);
            if sample.head[18] & 16 != 0 {
                let at = long(&sample.head, 52) * W / v.len();
                self.rect(X + at, 26 * 8 + 2, 1, 92, 5)
            }
        }
        for (i, t) in [
            "Z-M Q-P   Play it.  [ ] octave",
            "Up Down   Choose a preset",
            "Tab       Edit the settings",
            "Arrows    Change one.  Shift by 8",
            "Alt-Y     Make the instrument",
            "Esc       Close",
        ]
        .iter()
        .enumerate()
        {
            self.text(43, 40 + i, 0, t)
        }
    }
}
